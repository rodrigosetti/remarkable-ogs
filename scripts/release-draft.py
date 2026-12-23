#!/usr/bin/env python3
"""Stage verified assets on a draft under the workflow's repository-wide lock."""

import gzip
import hashlib
import json
import os
import re
import subprocess
import sys
import tarfile
from http.client import HTTPException, HTTPMessage
from pathlib import Path, PurePosixPath
from typing import IO
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, Request, build_opener

ARCHIVE = "goban.tar.gz"
SUMS = "SHA256SUMS"
FILES = {
    "goban/manifest.json",
    "goban/icon.png",
    "goban/resources.rcc",
    "goban/backend/entry",
    "goban/backend/gnugo",
    "goban/gnugo-3.8/gnugo-3.8.tar.gz",
    "goban/gnugo-3.8/COPYING",
    "goban/gnugo-3.8/AUTHORS",
    "goban/gnugo-3.8/gnugo.sh",
    "goban/gnugo-3.8/zig-LICENSE",
    "goban/gnugo-3.8/musl-COPYRIGHT",
}
MARKER = re.compile(r"<!-- goban-draft-v1: ([0-9a-f]{64}) -->\Z")


JsonValue = str | int | float | None | list["JsonValue"] | dict[str, "JsonValue"]


class ReleaseFailure(Exception):
    pass


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(
        self, req: Request, fp: IO[bytes], code: int, msg: str, headers: HTTPMessage, newurl: str
    ) -> None:
        return None


def checksum(archive_digest: str) -> bytes:
    return f"{archive_digest}  {ARCHIVE}\n".encode("ascii")


def expected_digests(archive_digest: str) -> dict[str, str]:
    return {ARCHIVE: archive_digest, SUMS: hashlib.sha256(checksum(archive_digest)).hexdigest()}


def verify_package(directory: Path) -> str:
    if {file.name for file in directory.iterdir()} != {ARCHIVE, SUMS}:
        raise ReleaseFailure("Expected exactly goban.tar.gz and SHA256SUMS")
    archive, sums = directory / ARCHIVE, directory / SUMS
    if any(path.is_symlink() or not path.is_file() for path in (archive, sums)):
        raise ReleaseFailure("Expected regular release files")
    with archive.open("rb") as file:
        digest = hashlib.file_digest(file, "sha256").hexdigest()
    with sums.open("rb") as file:
        if file.read(128) != checksum(digest):
            raise ReleaseFailure("SHA256SUMS does not match goban.tar.gz")
    seen: set[PurePosixPath] = set()
    with gzip.GzipFile(archive, "rb") as file:
        with tarfile.open(fileobj=file, mode="r|") as package:
            for member in package:
                path = PurePosixPath(member.name)
                if (
                    not path.parts
                    or path.parts[0] != "goban"
                    or ".." in path.parts
                    or path in seen
                    or not (member.isfile() or member.isdir())
                ):
                    raise ReleaseFailure("Unexpected path or member type in package")
                if str(path) in FILES and (not member.isfile() or not member.size):
                    raise ReleaseFailure("Missing or empty required package file")
                seen.add(path)
        # A tar reader may stop at the tar end marker before gzip checks its footer.
        while file.read(65536):
            pass
    if any(PurePosixPath(name) not in seen for name in FILES):
        raise ReleaseFailure("Missing required files in package")
    return digest


def git(*args: str) -> str:
    return subprocess.check_output(["git", "--no-replace-objects", *args], text=True).strip()


def eligibility() -> dict[str, str]:
    # Fresh refs including tag deletions. This public repository needs no Git credentials.
    git(
        "fetch",
        "--quiet",
        "--prune",
        "--no-recurse-submodules",
        "origin",
        "+refs/heads/main:refs/remotes/origin/main",
        "+refs/tags/*:refs/tags/*",
    )
    env = os.environ.copy()
    env.pop("GITHUB_OUTPUT", None)
    run = subprocess.run(
        [sys.executable, "-I", str(Path(__file__).with_name("release-eligibility.py"))],
        env=env,
        stdout=subprocess.PIPE,
        text=True,
    )
    result: dict[str, str] = json.loads(run.stdout)
    if run.returncode or result["decision"] not in {"eligible", "recover", "skip"}:
        raise ReleaseFailure(f"Eligibility failed: {result['reason']}")
    if result["decision"] != "skip" and (
        result["sha"] != os.environ["BUILT_SHA"] or result["tag_oid"] != os.environ["BUILT_TAG_OID"]
    ):
        raise ReleaseFailure("Tag no longer identifies the verified build")
    return result


def before_write(expected: dict[str, str]) -> None:
    if eligibility() != expected:
        raise ReleaseFailure("Eligibility changed before draft write")
    # Probe after scanning the release inventory, in case refs moved during that scan.
    ref = f"refs/tags/{expected['tag']}"
    main = "refs/heads/main"
    local_main = git("rev-parse", "refs/remotes/origin/main")
    if set(git("ls-remote", "--refs", "origin", main, ref).splitlines()) != {
        f"{local_main}\t{main}",
        f"{expected['tag_oid']}\t{ref}",
    }:
        raise ReleaseFailure("Remote refs changed before draft write")


class GitHub:
    def __init__(self) -> None:
        self.api = os.environ["GITHUB_API_URL"].rstrip("/")
        self.uploads = (
            "https://uploads.github.com" if self.api == "https://api.github.com" else self.api
        )
        repository = os.environ["GITHUB_REPOSITORY"]
        if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repository):
            raise ReleaseFailure("Invalid repository")
        self.releases = f"/repos/{repository}/releases"
        self.opener = build_opener(NoRedirect())
        self.headers = {
            "Authorization": f"Bearer {os.environ['GH_TOKEN']}",
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
        }

    def request(self, url: str, data: bytes | IO[bytes] | None = None, **headers: str) -> JsonValue:
        request = Request(url, data=data, headers=self.headers | headers)
        try:
            with self.opener.open(request, timeout=60) as response:
                return json.load(response)
        except HTTPError as exc:
            raise ReleaseFailure(f"GitHub {request.get_method()} failed (HTTP {exc.code})") from exc

    def create(self, fields: dict[str, str | bool]) -> JsonValue:
        return self.request(
            self.api + self.releases,
            json.dumps(fields).encode(),
            **{"Content-Type": "application/json"},
        )

    def release(self, release_id: int) -> JsonValue:
        return self.request(f"{self.api}{self.releases}/{release_id}")

    def assets(self, release_id: int) -> list[JsonValue]:
        assets = self.request(f"{self.api}{self.releases}/{release_id}/assets?per_page=100")
        if not isinstance(assets, list) or len(assets) > 2:
            raise ReleaseFailure("Unexpected draft assets; inspect the draft")
        return assets

    def upload(self, release_id: int, file: Path) -> JsonValue:
        url = f"{self.uploads}{self.releases}/{release_id}/assets?{urlencode({'name': file.name})}"
        with file.open("rb") as payload:
            return self.request(
                url,
                payload,
                **{
                    "Content-Type": "application/gzip" if file.name == ARCHIVE else "text/plain",
                    "Content-Length": str(os.fstat(payload.fileno()).st_size),
                },
            )


def notes(sha: str, digest: str) -> str:
    changes = git("log", "-20", "--format=%h %s", sha)
    return f"""## Goban for reMarkable 2

Verified package from commit `{sha}`.

### Recent changes (up to 20 commits)

```
{changes}
```

### Verify and install

Download `goban.tar.gz` and `SHA256SUMS` together. In that directory, run:

```sh
shasum -a 256 -c SHA256SUMS
tar -xzf goban.tar.gz
```

Extract only after the checksum passes. On a reMarkable 2 already set up
with XOVI and AppLoad, copy the extracted `goban/` folder to
`/home/root/xovi/exthome/appload/goban/`, then launch Goban from AppLoad.
No firmware changes are made by this package.

### Compatibility and limitations

- reMarkable 2 (ARMv7 hard-float), with XOVI and AppLoad. An earlier offline
  build launched on firmware 3.29.1.0 with AppLoad 0.6.0; other combinations
  and this exact build have not been verified on the tablet by CI.
- Includes offline GNU Go. OGS is for human play and requires an account
  and phone pairing on trusted Wi-Fi. CI does not validate live sign-in,
  matchmaking, Wi-Fi continuity, or physical E Ink behavior.
- Remote engines use unauthenticated, unencrypted GTP on a trusted network.

<!-- goban-draft-v1: {digest} -->"""


def verified_draft(record: JsonValue, result: dict[str, str], prerelease: bool) -> tuple[int, str]:
    if (
        not isinstance(record, dict)
        or type(release_id := record.get("id")) is not int
        or release_id <= 0
        or record.get("draft") is not True
        or record.get("tag_name") != result["tag"]
        or record.get("target_commitish") != result["sha"]
        or record.get("prerelease") is not prerelease
    ):
        raise ReleaseFailure("Release is not the expected pinned draft")
    body = record.get("body")
    marker = MARKER.search(body.rstrip()) if isinstance(body, str) else None
    if not marker:
        raise ReleaseFailure("Draft has no automation checksum marker; inspect it manually")
    return release_id, marker[1]


def verified_assets(assets: list[JsonValue], expected: dict[str, str]) -> set[str]:
    present: set[str] = set()
    for asset in assets:
        if (
            not isinstance(asset, dict)
            or not isinstance(name := asset.get("name"), str)
            or name not in expected
            or name in present
            or asset.get("state") != "uploaded"
            or asset.get("digest") != f"sha256:{expected[name]}"
        ):
            raise ReleaseFailure(
                "Unexpected, incomplete or mismatched draft asset; inspect it manually"
            )
        present.add(name)
    return present


def stage(directory: Path) -> None:
    digest = verify_package(directory)
    result = eligibility()
    decision = result["decision"]
    if decision == "skip":
        print(f"Skipped: {result['reason']}")
        return

    api = GitHub()
    tag, sha = result["tag"], result["sha"]
    prerelease = "-" in tag.split("+", 1)[0]
    if decision == "eligible":
        fields: dict[str, str | bool] = dict(
            tag_name=tag,
            target_commitish=sha,
            name=f"Goban {tag}",
            draft=True,
            prerelease=prerelease,
            body=notes(sha, digest),
        )
        before_write(result)
        release = api.create(fields)
    else:
        release = api.release(int(result["draft_id"]))

    release_id, pinned = verified_draft(release, result, prerelease)
    if decision == "eligible":
        result.update(decision="recover", reason="matching_draft", draft_id=str(release_id))
    elif release_id != int(result["draft_id"]):
        raise ReleaseFailure("Draft ID changed")
    expected = expected_digests(pinned)
    present = verified_assets(api.assets(release_id), expected)
    missing = expected.keys() - present
    if missing and pinned != digest:
        raise ReleaseFailure(
            "Package differs from the pinned draft; retry with the original artifact"
        )
    # Never delete or overwrite assets, even on a draft. An interrupted POST
    # may have succeeded; the next run verifies it and uploads only what is missing.
    for name in expected:
        if name in missing:
            before_write(result)
            verified_assets([api.upload(release_id, directory / name)], expected)
    if verified_assets(api.assets(release_id), expected) != expected.keys():
        raise ReleaseFailure("Draft is missing verified assets")
    print(f"Draft {release_id} has both verified assets for {tag} at {sha}")


if __name__ == "__main__":
    try:
        stage(Path(sys.argv[1]))
    except (
        ReleaseFailure,
        OSError,
        EOFError,
        ValueError,
        KeyError,
        HTTPException,
        subprocess.CalledProcessError,
        tarfile.TarError,
    ) as error:
        print(f"Draft release stopped: {error}", file=sys.stderr)
        sys.exit(1)
