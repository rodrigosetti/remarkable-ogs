"""Drive the real writer with fresh Git refs and a loopback-only release API."""

import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
from collections.abc import Callable
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import TypedDict, Unpack
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/release-draft.py"
API_PATH = "/repos/example/goban/releases"
PACKAGE_FILES = (
    "manifest.json",
    "icon.png",
    "resources.rcc",
    "backend/entry",
    "backend/gnugo",
    "gnugo-3.8/gnugo-3.8.tar.gz",
    "gnugo-3.8/COPYING",
    "gnugo-3.8/AUTHORS",
    "gnugo-3.8/gnugo.sh",
    "gnugo-3.8/zig-LICENSE",
    "gnugo-3.8/musl-COPYRIGHT",
)


class Release(TypedDict):
    id: int
    tag_name: str
    target_commitish: str
    draft: bool
    prerelease: bool
    body: str


class WriterArgs(TypedDict, total=False):
    tag: str
    oid: str
    event: str
    ref: str
    after: str
    created: bool
    deleted: bool
    forced: bool


class ReleaseServer(ThreadingHTTPServer):
    def __init__(self) -> None:
        super().__init__(("127.0.0.1", 0), ReleaseAPI)
        self.inventory_reads = 0
        self.inventory_hook: Callable[[int], None] | None = None
        self.releases: list[Release] = []
        self.assets: dict[str, dict[str, str]] = {}
        self.writes: list[tuple[str, str | None]] = []
        self.fail_upload: str | None = None
        self.lose_response: str | None = None


class ReleaseAPI(BaseHTTPRequestHandler):
    def respond(
        self, code: int, data: Release | list[Release] | dict[str, str] | list[dict[str, str]]
    ) -> None:
        self.send_response(code)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_GET(self) -> None:
        assert isinstance(self.server, ReleaseServer)
        route = urlsplit(self.path).path
        if self.headers.get("Authorization") != "Bearer fixture-token":
            return self.respond(401, {})
        if route == API_PATH:
            self.server.inventory_reads += 1
            if hook := self.server.inventory_hook:
                hook(self.server.inventory_reads)
            return self.respond(200, self.server.releases)
        if route == f"{API_PATH}/1" and self.server.releases:
            return self.respond(200, self.server.releases[0])
        if route == f"{API_PATH}/1/assets" and self.server.releases:
            return self.respond(200, list(self.server.assets.values()))
        self.respond(404, {})

    def do_POST(self) -> None:
        assert isinstance(self.server, ReleaseServer)
        if self.headers.get("Authorization") != "Bearer fixture-token":
            return self.respond(401, {})
        url = urlsplit(self.path)
        payload = self.rfile.read(int(self.headers["Content-Length"]))
        names = parse_qs(url.query).get("name")
        name = names[0] if names else None
        self.server.writes.append((url.path, name))
        if url.path == API_PATH:
            if self.server.releases:
                return self.respond(422, {})
            record: Release = json.loads(payload) | {"id": 1}
            self.server.releases.append(record)
            return self.respond(201, record)
        if (
            url.path != f"{API_PATH}/1/assets"
            or name is None
            or not self.server.releases
            or not self.server.releases[0]["draft"]
            or name in self.server.assets
        ):
            return self.respond(422, {})
        if name == self.server.fail_upload:
            return self.respond(502, {})
        value = dict(
            name=name, state="uploaded", digest="sha256:" + hashlib.sha256(payload).hexdigest()
        )
        self.server.assets[name] = value
        if name == self.server.lose_response:
            return self.respond(502, {})
        self.respond(201, value)

    def log_message(self, format: str, *args: object) -> None:
        pass


class DraftTest(unittest.TestCase):
    def setUp(self) -> None:
        work = ROOT / ".work"
        work.mkdir(exist_ok=True)
        self.directory = Path(self.enterContext(tempfile.TemporaryDirectory(dir=work)))
        self.repo = self.directory / "checkout"
        self.remote = self.directory / "origin"
        self.git("init", "-q", "--bare", self.remote)
        self.git("init", "-q", "-b", "main", self.repo)
        self.git("config", "user.name", "Release Test")
        self.git("config", "user.email", "release-test@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "tag.gpgsign", "false")
        self.git("commit", "-qm", "Initial app", "--allow-empty")
        self.old = self.git("rev-parse", "HEAD")
        self.git("commit", "-qm", "Improve offline play", "--allow-empty")
        self.sha = self.git("rev-parse", "HEAD")
        self.git("remote", "add", "origin", str(self.remote))
        self.git("push", "-q", "origin", "main")
        self.tag = "v1.0.0-beta.1"
        self.git("tag", "-am", "beta", self.tag)
        self.oid = self.git("rev-parse", f"refs/tags/{self.tag}")
        self.git("push", "-q", "origin", f"refs/tags/{self.tag}")
        self.assets = self.directory / "assets"
        self.assets.mkdir()
        self.package()
        self.server = self.enterContext(ReleaseServer())
        thread = threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.01})
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(self.server.shutdown)

    def git(self, *args: str | Path, cwd: Path | None = None) -> str:
        return subprocess.check_output(
            ["git", *args],
            cwd=cwd or (self.repo if self.repo.exists() else self.directory),
            text=True,
        ).strip()

    def package(
        self, contents: bytes = b"package fixture", names: tuple[str, ...] = PACKAGE_FILES
    ) -> None:
        with tarfile.open(self.assets / "goban.tar.gz", "w:gz") as archive:
            for name in names:
                member = tarfile.TarInfo(f"goban/{name}")
                member.size = len(contents)
                archive.addfile(member, io.BytesIO(contents))
        self.write_checksum()

    def write_checksum(self) -> None:
        digest = hashlib.sha256((self.assets / "goban.tar.gz").read_bytes()).hexdigest()
        (self.assets / "SHA256SUMS").write_text(f"{digest}  goban.tar.gz\n")

    def run_writer(self, event_fields: WriterArgs) -> subprocess.CompletedProcess[str]:
        tag = event_fields.pop("tag", self.tag)
        oid = event_fields.pop("oid", self.oid)
        event = event_fields.pop("event", "push")
        push = self.directory / "event.json"
        push.write_text(
            json.dumps(
                dict(
                    ref=f"refs/tags/{tag}",
                    after=oid,
                    before="0" * 40,
                    created=True,
                    forced=False,
                    deleted=False,
                )
                | event_fields
            )
        )
        env = dict(
            os.environ,
            GITHUB_EVENT_NAME=event,
            GITHUB_EVENT_PATH=str(push),
            BUILT_SHA=self.sha,
            BUILT_TAG_OID=oid,
            GITHUB_API_URL=f"http://127.0.0.1:{self.server.server_port}",
            GITHUB_REPOSITORY="example/goban",
            GH_TOKEN="fixture-token",
        )
        return subprocess.run(
            [sys.executable, "-I", str(SCRIPT), self.assets],
            cwd=self.repo,
            env=env,
            capture_output=True,
            text=True,
            timeout=10,
        )

    def assert_success(self, **kwargs: Unpack[WriterArgs]) -> str:
        run = self.run_writer(kwargs)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stdout

    def assert_stopped(self, reason: str, **kwargs: Unpack[WriterArgs]) -> None:
        run = self.run_writer(kwargs)
        self.assertNotEqual(run.returncode, 0)
        self.assertIn(reason, run.stderr)

    def assert_verified_assets(self) -> None:
        self.assertEqual(set(self.server.assets), {"goban.tar.gz", "SHA256SUMS"})
        for name, asset in self.server.assets.items():
            digest = hashlib.sha256((self.assets / name).read_bytes()).hexdigest()
            self.assertEqual(asset["digest"], f"sha256:{digest}")

    def test_first_beta_then_reruns_and_alias_do_not_write_twice(self) -> None:
        self.assert_success()
        self.assert_verified_assets()
        [release] = self.server.releases
        self.assertEqual((release["tag_name"], release["target_commitish"]), (self.tag, self.sha))
        self.assertTrue(release["draft"])
        self.assertTrue(release["prerelease"])
        for text in (
            self.sha,
            "Improve offline play",
            "shasum -a 256 -c SHA256SUMS",
            "/home/root/xovi/exthome/appload/goban/",
            "3.29.1.0",
            "Wi-Fi continuity",
        ):
            self.assertIn(text, release["body"])
        writes = self.server.writes.copy()
        self.assert_success()
        self.package(b"different rerun bytes")
        self.assert_success()
        self.git("push", "-q", "origin", f"{self.sha}:refs/tags/v1.0.0")
        self.assertIn(
            "commit_already_released_or_drafted", self.assert_success(tag="v1.0.0", oid=self.sha)
        )
        release["draft"] = False  # Human publication, not an operation offered by the writer.
        self.assertIn("commit_already_released_or_drafted", self.assert_success())
        self.assertEqual(self.server.writes, writes)

    def test_stable_tag_is_not_a_prerelease_even_with_hyphenated_build_metadata(self) -> None:
        self.git("push", "-q", "origin", f"{self.sha}:refs/tags/v1.0.0+arm-v7")
        self.assert_success(tag="v1.0.0+arm-v7", oid=self.sha)
        [release] = self.server.releases
        self.assertIs(release["prerelease"], False)

    def test_interrupted_upload_resumes_only_missing_asset(self) -> None:
        self.server.fail_upload = "SHA256SUMS"
        self.assert_stopped("HTTP 502")
        self.assertEqual(set(self.server.assets), {"goban.tar.gz"})
        self.server.fail_upload = None
        before = len(self.server.writes)
        self.assert_success()
        self.assert_verified_assets()
        self.assertEqual(self.server.writes[before:], [(f"{API_PATH}/1/assets", "SHA256SUMS")])
        self.assertEqual(len(self.server.releases), 1)

    def test_lost_success_response_does_not_overwrite_uploaded_asset(self) -> None:
        self.server.lose_response = "goban.tar.gz"
        self.assert_stopped("HTTP 502")
        before = len(self.server.writes)
        self.assert_success()
        self.assert_verified_assets()
        self.assertEqual(self.server.writes[before:], [(f"{API_PATH}/1/assets", "SHA256SUMS")])

    def test_partial_draft_rejects_a_different_build_and_incomplete_asset(self) -> None:
        self.server.fail_upload = "SHA256SUMS"
        self.assert_stopped("HTTP 502")
        before = self.server.writes.copy()
        self.package(b"different rerun bytes")
        self.assert_stopped("original artifact")
        self.server.assets["goban.tar.gz"]["state"] = "starter"
        self.assert_stopped("incomplete or mismatched draft asset")
        self.assertEqual(self.server.writes, before)

    def test_human_draft_is_never_adopted(self) -> None:
        self.server.releases.append(
            Release(
                id=1,
                tag_name=self.tag,
                target_commitish=self.sha,
                draft=True,
                prerelease=True,
                body="Human notes",
            )
        )
        self.assert_stopped("no automation checksum marker")
        self.assertEqual(self.server.writes, [])

    def test_tag_moved_to_other_commit_during_inventory_scan(self) -> None:
        def move_tag(reads: int) -> None:
            if reads == 2:
                self.git("update-ref", f"refs/tags/{self.tag}", self.old, cwd=self.remote)

        self.server.inventory_hook = move_tag
        self.assert_stopped("Remote refs changed")
        self.assertEqual(self.server.writes, [])

    def test_replaced_annotated_tag_rejected_even_if_event_uses_peeled_sha(self) -> None:
        self.git("tag", "-fam", "Replacement annotation", self.tag)
        self.git("push", "-qf", "origin", f"refs/tags/{self.tag}")
        self.assert_stopped("no longer identifies", after=self.sha)
        self.assertEqual(self.server.writes, [])

    def test_deleted_tag_and_rewound_main_are_not_eligible(self) -> None:
        self.git("update-ref", "refs/heads/main", self.old, cwd=self.remote)
        self.assertIn("candidate_off_main", self.assert_success())
        self.git("update-ref", "-d", f"refs/tags/{self.tag}", cwd=self.remote)
        self.assert_stopped("missing_candidate_tag")
        self.assertEqual(self.server.writes, [])

    def test_publication_between_uploads_stops_further_writes(self) -> None:
        def publish(reads: int) -> None:
            if reads == 4:
                self.server.releases[0]["draft"] = False

        self.server.inventory_hook = publish
        self.assert_stopped("Eligibility changed")
        self.assertEqual(
            self.server.writes, [(API_PATH, None), (f"{API_PATH}/1/assets", "goban.tar.gz")]
        )

    def test_non_creation_events_never_write(self) -> None:
        overrides = (
            WriterArgs(event="pull_request"),
            WriterArgs(event="schedule"),
            WriterArgs(ref="refs/heads/main"),
            WriterArgs(created=False),
            WriterArgs(deleted=True),
            WriterArgs(forced=True),
        )
        for override in overrides:
            with self.subTest(override=override):
                self.assertIn("Skipped", self.assert_success(**override))
        self.assertEqual(self.server.writes, [])

    def test_bad_assets_fail_before_any_api_write(self) -> None:
        extra = self.assets / "extra"
        extra.touch()
        self.assert_stopped("Expected exactly")
        extra.unlink()
        (self.assets / "SHA256SUMS").write_text("not the checksum")
        self.assert_stopped("does not match")
        (self.assets / "goban.tar.gz").write_bytes(b"not a gzip archive")
        self.write_checksum()
        self.assert_stopped("Not a gzipped file")
        self.package(names=(*PACKAGE_FILES, "../outside"))
        self.assert_stopped("Unexpected path")
        self.package(names=PACKAGE_FILES[:-1])
        self.assert_stopped("Missing required files")
        self.assertEqual(self.server.writes, [])


if __name__ == "__main__":
    unittest.main()
