"""Exercise the eligibility CLI against real Git history and a local HTTP API."""

import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/release-eligibility.py"
ZERO = "0" * 40


class ReleaseAPI(BaseHTTPRequestHandler):
    def do_GET(self):
        url = urlsplit(self.path)
        query = parse_qs(url.query)
        if (url.path != "/repos/example/goban/releases" or query.get("per_page") != ["100"]
                or self.headers.get("Authorization") != "Bearer fixture-token"):
            self.send_error(400)
            return
        page = int(query["page"][0])
        self.server.requests.append(page)
        response = self.server.pages.get(page, [])
        if isinstance(response, int):
            self.send_error(response)
            return
        self.send_response(200)
        if page + 1 in self.server.pages:
            next_url = f"{url.path}?per_page=100&page={page + 1}"
            self.send_header("Link", f'<{next_url}>; rel="next"')
        self.end_headers()
        self.wfile.write(json.dumps(response).encode())

    def log_message(self, *_):
        pass


class EligibilityTest(unittest.TestCase):
    def setUp(self):
        work = ROOT / ".work"
        work.mkdir(exist_ok=True)
        self.repo = Path(self.enterContext(tempfile.TemporaryDirectory(dir=work)))
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "Release Test")
        self.git("config", "user.email", "release-test@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "tag.gpgsign", "false")
        self.first = self.new_commit("first")
        self.second = self.new_commit("second")
        self.git("update-ref", "refs/remotes/origin/main", self.second)
        self.server = self.enterContext(ThreadingHTTPServer(("127.0.0.1", 0), ReleaseAPI))
        self.server.pages = {}
        self.server.requests = []
        thread = threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.01})
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(self.server.shutdown)

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.repo, text=True).strip()

    def new_commit(self, message):
        self.git("commit", "-qm", message, "--allow-empty")
        return self.git("rev-parse", "HEAD")

    def release(self, tag, target, *, draft=False, prerelease=False, immutable=False, id=1):
        return dict(id=id, tag_name=tag, target_commitish=target,
                    draft=draft, prerelease=prerelease, immutable=immutable)

    def check(self, tag="v0.1.0", sha=None, *, event_name="push", **overrides):
        payload = self.repo / "push.json"
        payload.write_text(json.dumps(dict({
            "ref": f"refs/tags/{tag}", "after": sha or self.second, "before": ZERO,
            "created": True, "deleted": False, "forced": False,
        }, **overrides)))
        outputs = self.repo / "outputs"
        outputs.write_text("")
        env = dict(os.environ, GITHUB_EVENT_NAME=event_name, GITHUB_EVENT_PATH=str(payload),
                   GITHUB_API_URL=f"http://127.0.0.1:{self.server.server_port}",
                   GITHUB_REPOSITORY="example/goban", GH_TOKEN="fixture-token",
                   GITHUB_OUTPUT=str(outputs))
        run = subprocess.run([sys.executable, str(SCRIPT)], cwd=self.repo, env=env,
                             capture_output=True, text=True, timeout=5)
        result = json.loads(run.stdout)
        self.assertEqual(run.returncode, int(result["decision"] == "error"), run.stderr)
        self.assertEqual(dict(line.split("=", 1) for line in outputs.read_text().splitlines()),
                         result)
        return result

    def assert_decision(self, decision, reason, *args, **kwargs):
        result = self.check(*args, **kwargs)
        self.assertEqual((result["decision"], result["reason"]), (decision, reason))
        return result

    def test_first_lightweight_tag_and_newer_descendant(self):
        self.git("tag", "v0.1.0", self.first)
        self.assertEqual(self.assert_decision("eligible", "new_mainline_commit", sha=self.first)
                         ["sha"], self.first)
        self.git("tag", "v0.1.1", self.second)
        self.server.pages[1] = [self.release("v0.1.0", self.first)]
        self.assertEqual(self.assert_decision("eligible", "new_mainline_commit", "v0.1.1")
                         ["sha"], self.second)

    def test_retry_and_alias_on_published_commit(self):
        self.git("tag", "v0.1.0")
        self.git("tag", "v0.1.1")
        self.server.pages[1] = [self.release("v0.1.0", self.second)]
        for tag in ("v0.1.0", "v0.1.1"):
            with self.subTest(tag=tag):
                result = self.assert_decision("skip", "commit_already_released_or_drafted", tag)
                self.assertEqual(result["draft_id"], "")

    def test_matching_draft_recovery_but_not_draft_alias(self):
        self.git("tag", "v0.1.0")
        self.git("tag", "v0.1.1")
        self.server.pages[1] = [self.release("v0.1.0", self.second, draft=True, id=123)]
        result = self.assert_decision("recover", "matching_draft")
        self.assertEqual((result["sha"], result["draft_id"]), (self.second, "123"))
        self.assert_decision("skip", "commit_already_released_or_drafted", "v0.1.1")
        self.server.pages[1].append(self.release("v0.1.1", self.second, draft=True, id=124))
        self.assert_decision("skip", "commit_already_released_or_drafted")

    def test_untagged_draft_uses_only_an_exact_commit_pin(self):
        self.git("tag", "v0.1.0")
        self.server.pages[1] = [self.release("v0.1.1", self.second, draft=True)]
        self.assert_decision("skip", "commit_already_released_or_drafted")
        self.server.pages[1][0]["target_commitish"] = "main"
        self.assert_decision("error", "missing_release_tag")

    def test_older_tag_blocked_by_prerelease_or_draft_on_second_page(self):
        self.git("tag", "v1.0.0", self.first)
        self.git("tag", "v0.1.0-beta.1", self.second)
        self.server.pages[1] = [self.release("v1.0.0", self.first)]
        for draft in (False, True):
            with self.subTest(draft=draft):
                self.server.requests.clear()
                self.server.pages[2] = [self.release("v0.1.0-beta.1", self.second,
                                                     draft=draft, prerelease=True, id=2)]
                self.assert_decision("skip", "not_ahead_of_mainline_release", "v1.0.0",
                                     sha=self.first)
                self.assertEqual(self.server.requests, [1, 2])

    def test_off_main_and_divergent_merged_commit(self):
        self.git("tag", "v0.1.0")
        self.git("switch", "-qc", "side", self.first)
        side = self.new_commit("side")
        self.git("tag", "v0.1.1")
        self.assert_decision("skip", "candidate_off_main", "v0.1.1", sha=side)
        self.server.pages[1] = [self.release("v0.1.1", side)]
        self.assert_decision("eligible", "new_mainline_commit")
        self.git("switch", "-q", "main")
        self.git("merge", "-qm", "merge", "side")
        main = self.git("rev-parse", "HEAD")
        self.git("update-ref", "refs/remotes/origin/main", main)
        self.assert_decision("skip", "not_ahead_of_mainline_release")
        self.git("tag", "v0.1.2", main)
        self.assert_decision("eligible", "new_mainline_commit", "v0.1.2", sha=main)

    def test_invalid_non_tag_and_non_creation_events_do_not_query_api(self):
        for tag in ("latest", "v1.0", "v01.0.0", "v1.0.0-beta.01", "v1.0.0+", "v1.0.0\n"):
            with self.subTest(tag=tag):
                self.assert_decision("skip", "invalid_version_tag", tag)
        self.assert_decision("skip", "not_tag_push", event_name="workflow_dispatch")
        self.assert_decision("skip", "not_tag_push", ref="refs/heads/v0.1.0")
        self.assert_decision("skip", "invalid_push_event", ref=None)
        self.assert_decision("skip", "invalid_push_event", after="HEAD")
        self.assert_decision("skip", "not_new_tag_push", created=False)
        self.assert_decision("skip", "not_new_tag_push", deleted=True)
        self.assert_decision("skip", "not_new_tag_push", forced=True)
        self.assert_decision("skip", "not_new_tag_push", before=self.first)
        self.assertEqual(self.server.requests, [])

    def test_annotated_tag_objects_are_peeled_in_event_and_inventory(self):
        beta = "v0.1.0-beta.1"
        self.git("tag", "-am", "beta", beta, self.first)
        oid = self.git("rev-parse", f"refs/tags/{beta}")
        self.assertNotEqual(oid, self.first)
        result = self.assert_decision("eligible", "new_mainline_commit", beta, sha=oid)
        self.assertEqual(result["sha"], self.first)
        self.git("tag", "v0.1.0")
        self.server.pages[1] = [self.release(beta, "main", immutable=True, prerelease=True)]
        self.assert_decision("eligible", "new_mainline_commit")
        self.assert_decision("skip", "commit_already_released_or_drafted", beta, sha=self.first)

    def test_missing_moved_or_unpinned_refs(self):
        self.assert_decision("error", "missing_candidate_tag")
        self.git("tag", "v0.1.0")
        self.assert_decision("error", "candidate_tag_moved", sha=self.first)
        self.server.pages[1] = [self.release("v0.0.1", self.first)]
        self.assert_decision("error", "missing_release_tag")
        self.git("tag", "v0.0.1", self.second)
        self.assert_decision("error", "release_tag_moved_or_target_mismatch")
        self.server.pages[1][0]["target_commitish"] = "main"
        self.assert_decision("error", "unpinned_release_tag")
        self.git("update-ref", "-d", "refs/remotes/origin/main")
        self.assert_decision("error", "missing_main_ref")

    def test_shallow_checkout_does_not_treat_missing_ancestry_as_off_main(self):
        self.git("update-ref", "refs/tags/v0.1.0", self.second)
        (self.repo / ".git/shallow").write_text(f"{self.second}\n")
        self.assert_decision("error", "shallow_history")

    def test_api_failure_or_malformed_later_page_cannot_recover_draft(self):
        self.git("tag", "v0.1.0")
        self.server.pages[1] = [self.release("v0.1.0", self.second, draft=True)]
        for response, reason in ((503, "release_api_failed"),
                                 ({"message": "unexpected"}, "invalid_release_inventory"),
                                 (self.server.pages[1], "invalid_release_inventory")):
            with self.subTest(response=response):
                self.server.pages[2] = response
                result = self.assert_decision("error", reason)
                self.assertEqual((result["sha"], result["draft_id"]), (self.second, ""))


if __name__ == "__main__":
    unittest.main()
