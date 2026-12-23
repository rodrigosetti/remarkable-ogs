#!/usr/bin/env python3
"""Read a tag-push event, a full Git checkout and GitHub's release inventory."""

import json
import os
import re
import subprocess
import sys
from collections.abc import Iterator
from http.client import HTTPException, HTTPMessage, HTTPResponse
from pathlib import Path
from typing import IO, NamedTuple
from urllib.request import HTTPRedirectHandler, Request, build_opener

NUMBER = r"(?:0|[1-9][0-9]*)"
PRERELEASE = rf"(?:{NUMBER}|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
BUILD = r"[0-9A-Za-z-]+"
VERSION_REF = re.compile(
    rf"refs/tags/v{NUMBER}\.{NUMBER}\.{NUMBER}"
    rf"(?:-{PRERELEASE}(?:\.{PRERELEASE})*)?(?:\+{BUILD}(?:\.{BUILD})*)?"
)
SHA = re.compile(r"[0-9a-f]{40}")
ZERO = "0" * 40


JsonValue = str | int | float | None | list["JsonValue"] | dict[str, "JsonValue"]


class Release(NamedTuple):
    id: int
    tag: str
    draft: bool
    sha: str


class LookupFailure(Exception):
    def __init__(self, reason: str):
        self.reason = reason


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(
        self, req: Request, fp: IO[bytes], code: int, msg: str, headers: HTTPMessage, newurl: str
    ) -> None:
        return None


def git(*args: str, allow_missing: bool = False) -> str | None:
    result = subprocess.run(["git", "--no-replace-objects", *args], capture_output=True, text=True)
    if result.returncode == 0:
        return result.stdout.strip()
    if allow_missing and result.returncode == 1:
        return None
    raise LookupFailure("git_lookup_failed")


def resolve(ref: str) -> str | None:
    return git("rev-parse", "--verify", "--quiet", "--end-of-options", ref, allow_missing=True)


def commit(oid: str) -> str | None:
    return resolve(f"{oid}^{{commit}}")


def ancestor(older: str, newer: str) -> bool:
    return git("merge-base", "--is-ancestor", older, newer, allow_missing=True) is not None


def push_ref() -> tuple[str, str] | str:
    """Return the pushed ref and object ID, or a reason to skip."""
    if os.environ.get("GITHUB_EVENT_NAME") != "push":
        return "not_tag_push"
    try:
        event: JsonValue = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    except (KeyError, OSError, ValueError) as exc:
        raise LookupFailure("event_lookup_failed") from exc
    if not isinstance(event, dict) or not isinstance(ref := event.get("ref"), str):
        return "invalid_push_event"
    if not ref.startswith("refs/tags/"):
        return "not_tag_push"
    if not VERSION_REF.fullmatch(ref):
        return "invalid_version_tag"
    if (
        event.get("created") is not True
        or event.get("deleted") is not False
        or event.get("forced") is not False
        or event.get("before") != ZERO
    ):
        return "not_new_tag_push"
    after = event.get("after")
    if not isinstance(after, str) or not SHA.fullmatch(after) or after == ZERO:
        return "invalid_push_event"
    return ref, after


def releases() -> Iterator[Release]:
    repository = os.environ.get("GITHUB_REPOSITORY", "")
    token = os.environ.get("GH_TOKEN")
    if not token or not re.fullmatch(r"[\w.-]+/[\w.-]+", repository, re.ASCII):
        raise LookupFailure("missing_release_api_configuration")
    url = os.environ.get("GITHUB_API_URL", "https://api.github.com").rstrip("/")
    opener = build_opener(NoRedirect())
    seen: set[int] = set()
    page = 1
    while True:
        request = Request(
            f"{url}/repos/{repository}/releases?per_page=100&page={page}",
            headers={
                "Authorization": f"Bearer {token}",
                "Accept": "application/vnd.github+json",
                "X-GitHub-Api-Version": "2022-11-28",
            },
        )
        try:
            response: HTTPResponse
            with opener.open(request, timeout=15) as response:
                records: JsonValue = json.load(response)
                next_page = any(
                    'rel="next"' in link for link in response.headers.get_all("Link", [])
                )
        except (OSError, HTTPException, ValueError) as exc:
            raise LookupFailure("release_api_failed") from exc
        if not isinstance(records, list) or (next_page and not records):
            raise LookupFailure("invalid_release_inventory")
        for record in records:
            if not isinstance(record, dict):
                raise LookupFailure("invalid_release_record")
            release_id = record.get("id")
            if type(release_id) is not int or release_id <= 0 or release_id in seen:
                raise LookupFailure("invalid_release_inventory")
            seen.add(release_id)
            yield parse_release(release_id, record)
        if not next_page and len(records) < 100:
            return
        page += 1


def parse_release(release_id: int, record: dict[str, JsonValue]) -> Release:
    tag = record.get("tag_name")
    target = record.get("target_commitish")
    draft = record.get("draft")
    immutable = record.get("immutable", False)
    if (
        not isinstance(tag, str)
        or not tag
        or not isinstance(target, str)
        or type(draft) is not bool
        or type(immutable) is not bool
    ):
        raise LookupFailure("invalid_release_record")
    ref = f"refs/tags/{tag}"
    if git("check-ref-format", ref, allow_missing=True) is None:
        raise LookupFailure("invalid_release_record")
    oid = resolve(ref)
    pinned = target if SHA.fullmatch(target) else None
    if oid is None:
        # A draft can exist before its tag is created. A published release cannot
        # be recovered from target_commitish if its tag has disappeared.
        if draft and pinned and commit(pinned) == pinned:
            return Release(release_id, tag, draft, pinned)
        raise LookupFailure("missing_release_tag")
    sha = commit(oid)
    if sha is None:
        raise LookupFailure("invalid_release_tag")
    if pinned and pinned != sha:
        raise LookupFailure("release_tag_moved_or_target_mismatch")
    if not pinned and not immutable:
        # A mutable tag alone cannot show where an earlier release was cut.
        raise LookupFailure("unpinned_release_tag")
    return Release(release_id, tag, draft, sha)


def check(result: dict[str, str]) -> tuple[str, str]:
    push = push_ref()
    if isinstance(push, str):
        return "skip", push
    ref, pushed = push
    result["tag"] = ref.removeprefix("refs/tags/")
    if git("rev-parse", "--is-shallow-repository") != "false":
        raise LookupFailure("shallow_history")
    oid = resolve(ref)
    if oid is None:
        raise LookupFailure("missing_candidate_tag")
    result["tag_oid"] = oid
    sha = commit(oid)
    if sha is None:
        raise LookupFailure("invalid_candidate_tag")
    result["sha"] = sha
    # GitHub can identify an annotated push by its tag object or peeled commit.
    if pushed not in (oid, sha):
        raise LookupFailure("candidate_tag_moved")
    main = resolve("refs/remotes/origin/main^{commit}")
    if main is None:
        raise LookupFailure("missing_main_ref")
    if not ancestor(sha, main):
        return "skip", "candidate_off_main"

    same_commit = 0
    matching_draft = None
    blocked = False
    for release in releases():
        if release.sha == sha:
            same_commit += 1
            if release.draft and release.tag == result["tag"]:
                matching_draft = release.id
        elif ancestor(release.sha, main) and not ancestor(release.sha, sha):
            # API order, tag names and dates cannot order a Git DAG.
            blocked = True

    if blocked:
        return "skip", "not_ahead_of_mainline_release"
    if same_commit == 1 and matching_draft is not None:
        result["draft_id"] = str(matching_draft)
        return "recover", "matching_draft"
    if same_commit:
        return "skip", "commit_already_released_or_drafted"
    return "eligible", "new_mainline_commit"


def main() -> int:
    result = dict(decision="", reason="", sha="", tag="", tag_oid="", draft_id="")
    try:
        result["decision"], result["reason"] = check(result)
    except LookupFailure as exc:
        result.update(decision="error", reason=exc.reason)
    except OSError:
        result.update(decision="error", reason="local_io_failed")
    print(json.dumps(result))
    if output := os.environ.get("GITHUB_OUTPUT"):
        try:
            with open(output, "a") as file:
                for key, value in result.items():
                    file.write(f"{key}={value}\n")
        except OSError:
            print("Could not write GITHUB_OUTPUT", file=sys.stderr)
            return 1
    return int(result["decision"] == "error")


if __name__ == "__main__":
    sys.exit(main())
