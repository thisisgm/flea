from copy import deepcopy
from datetime import datetime, timezone
from pathlib import Path
import unittest

from tests.pr_policy_fixture import HEAD, Fixture, pull


POST_CUTOFF = datetime(2026, 12, 10, 1, 0, tzinfo=timezone.utc).isoformat()
PRE_CUTOFF = datetime(2026, 12, 9, 21, 14, 25, tzinfo=timezone.utc).isoformat()
WORKFLOW = Path(__file__).resolve().parents[1] / ".github" / "workflows" / "pr-policy.yml"


def serve_all_open(fixture):
    base = fixture.request
    by_number = {item["number"]: item for item in fixture.open}

    def request(path, method="GET", data=None):
        rel = path.removeprefix("/repos/owner/flea").split("?")[0]
        if method == "GET" and rel == "/pulls":
            return deepcopy([p for p in fixture.open if p["state"] == "open"]), {}
        if method == "GET" and rel.startswith("/pulls/"):
            parts = rel.split("/")
            pr_num = int(parts[2])
            if pr_num in by_number and pr_num != fixture.pr["number"]:
                if len(parts) == 3:
                    return deepcopy(by_number[pr_num]), {}
                if parts[3] in {"reviews", "comments"}:
                    return [], {}
                if parts[3] == "files":
                    return [{"filename": "README.md"}], {}
        if method == "GET" and rel.startswith("/issues/") and rel.endswith("/comments"):
            pr_num = int(rel.split("/")[2])
            if pr_num in by_number and pr_num != fixture.pr["number"]:
                return [], {}
        if method == "PATCH" and rel.startswith("/pulls/"):
            pr_num = int(rel.split("/")[2])
            if pr_num in by_number and pr_num != fixture.pr["number"]:
                fixture.writes.append((method, path, data))
                by_number[pr_num]["state"] = "closed"
                return deepcopy(by_number[pr_num]), {}
        if method == "POST" and rel.startswith("/issues/") and rel.endswith("/comments"):
            pr_num = int(rel.split("/")[2])
            if pr_num in by_number and pr_num != fixture.pr["number"]:
                fixture.writes.append((method, path, data))
                return {"id": 100 + pr_num}, {}
        return base(path, method, data)

    fixture.request = request


class SweepPolicyTests(unittest.TestCase):
    def test_owner_unlimited_open_prs_exempt_in_sweep(self):
        fixture = Fixture(draft=False, number=10)
        fixture.pr.update(
            user={"login": "owner", "type": "User"},
            author_association="OWNER",
            created_at=POST_CUTOFF,
        )
        fixture.open = [fixture.pr] + [
            dict(
                pull(n, draft=n % 2 == 0, login="owner"),
                author_association="OWNER",
                created_at=POST_CUTOFF,
            )
            for n in (11, 12, 13, 14)
        ]
        fixture.checks[HEAD] = []
        fixture.reviews = []
        self.assertEqual(fixture.run(None), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_enforces_three_pr_cap_for_non_exempt_contributor(self):
        fixture = Fixture(draft=True, number=4)
        fixture.open = [
            pull(1, draft=True),
            pull(2, draft=False),
            pull(3, draft=True),
            fixture.pr,
        ]
        fixture.checks[HEAD] = []
        fixture.reviews = []
        serve_all_open(fixture)
        self.assertEqual(fixture.run(None), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        comment, close = fixture.writes
        self.assertEqual(comment[:2], ("POST", "/repos/owner/flea/issues/4/comments"))
        self.assertIn("3 open PRs per person", comment[2]["body"])
        self.assertEqual(close, ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_closes_post_cutoff_ready_pr_missing_requirements(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = POST_CUTOFF
        fixture.reviews = []
        self.assertEqual(fixture.run(None), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        comment, close = fixture.writes
        self.assertIn("Draft PR first", comment[2]["body"])
        self.assertIn("Greptile 5/5", comment[2]["body"])
        self.assertEqual(close, ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_grandfathers_pre_cutoff_ready_pr(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = PRE_CUTOFF
        fixture.checks[HEAD] = []
        fixture.reviews = []
        self.assertEqual(fixture.run(None), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_keeps_post_cutoff_ready_pr_meeting_bar(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = POST_CUTOFF
        self.assertEqual(fixture.run(None), 0)
        self.assertEqual(fixture.writes, [])

    def test_workflow_uses_schedule_without_pull_request_target(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertNotIn("pull_request_target", text)
        self.assertIn("schedule:", text)
        self.assertIn("workflow_dispatch:", text)
