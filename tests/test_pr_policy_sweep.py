from datetime import datetime, timedelta, timezone
from io import StringIO
from pathlib import Path
import unittest
from unittest.mock import patch

from tests.pr_policy_fixture import (
    HEAD, OLD, NOW, REPORT, Fixture, check, pull, ready_event, reopened_event, review, score, thread, workflow_run,
)


POST_CUTOFF = datetime(2026, 12, 10, 1, 0, tzinfo=timezone.utc)
PRE_CUTOFF = datetime(2026, 12, 9, 21, 14, 25, tzinfo=timezone.utc)
WORKFLOW = Path(__file__).resolve().parents[1] / ".github" / "workflows" / "pr-policy.yml"


class SweepPolicyTests(unittest.TestCase):
    def test_owner_login_alone_exempt_in_sweep(self):
        fixture = Fixture(draft=False, number=10)
        fixture.pr.update(
            user={"login": "owner", "type": "User"},
            author_association="NONE",
            created_at=POST_CUTOFF.isoformat(),
        )
        fixture.open = [fixture.pr] + [
            dict(
                pull(n, draft=n % 2 == 0, login="owner", created_at=POST_CUTOFF.isoformat()),
                author_association="NONE",
            )
            for n in (11, 12, 13, 14)
        ]
        fixture.checks.clear()
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_owner_association_alone_exempt_in_sweep(self):
        fixture = Fixture(draft=False, number=10)
        fixture.pr.update(
            user={"login": "someone", "type": "User"},
            author_association="OWNER",
            created_at=POST_CUTOFF.isoformat(),
        )
        fixture.open = [fixture.pr] + [
            dict(
                pull(n, draft=n % 2 == 0, login="someone", created_at=POST_CUTOFF.isoformat()),
                author_association="OWNER",
            )
            for n in (11, 12, 13, 14)
        ]
        fixture.checks.clear()
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_enforces_three_pr_cap_for_non_exempt_contributor(self):
        fixture = Fixture(draft=True, number=4)
        fixture.open = [
            pull(1, draft=True),
            pull(2, draft=False),
            pull(3, draft=True),
            fixture.pr,
        ]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        comment, close = fixture.writes
        self.assertEqual(comment[:2], ("POST", "/repos/owner/flea/issues/4/comments"))
        self.assertIn("3 open PRs per person", comment[2]["body"])
        self.assertEqual(close, ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_closes_reopened_old_pr_instead_of_newer_open_pr(self):
        fixture = Fixture(draft=True, number=10)
        fixture.pr["created_at"] = PRE_CUTOFF.isoformat()
        fixture.open = [
            fixture.pr,
            pull(50, draft=True, created_at=(POST_CUTOFF + timedelta(hours=1)).isoformat()),
            pull(51, draft=True, created_at=(POST_CUTOFF + timedelta(hours=2)).isoformat()),
            pull(52, draft=True, created_at=(POST_CUTOFF + timedelta(hours=3)).isoformat()),
        ]
        fixture.timeline_by_pr[10] = [reopened_event(POST_CUTOFF + timedelta(hours=5))]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        comment, close = fixture.writes
        self.assertEqual(comment[:2], ("POST", "/repos/owner/flea/issues/10/comments"))
        self.assertIn("3 open PRs per person", comment[2]["body"])
        self.assertEqual(close, ("PATCH", "/repos/owner/flea/pulls/10", {"state": "closed"}))
        self.assertEqual([p["number"] for p in fixture.open if p["state"] == "open"], [50, 51, 52])

    def test_sweep_closes_post_cutoff_ready_pr_missing_requirements(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = POST_CUTOFF.isoformat()
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        comment, close = fixture.writes
        self.assertIn("Draft PR first", comment[2]["body"])
        self.assertIn("Greptile 5/5", comment[2]["body"])
        self.assertEqual(close, ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_grandfathers_pre_cutoff_ready_pr(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = PRE_CUTOFF.isoformat()
        fixture.checks[HEAD] = []
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_closes_pre_cutoff_draft_marked_ready_after_cutoff(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = PRE_CUTOFF.isoformat()
        fixture.timeline = [ready_event(POST_CUTOFF)]
        fixture.checks[HEAD] = []
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_keeps_post_cutoff_ready_pr_meeting_bar(self):
        fixture = Fixture(draft=False, number=4)
        fixture.pr["created_at"] = POST_CUTOFF.isoformat()
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_keeps_compliant_ready_pr_after_human_opens_thread(self):
        ready_at = REPORT + timedelta(minutes=5)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.threads = [thread(True, REPORT), thread(False, ready_at + timedelta(minutes=30))]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_keeps_compliant_ready_pr_during_followup_push_ci(self):
        ready_at = REPORT + timedelta(minutes=5)
        push_at = ready_at + timedelta(minutes=30)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.commits = [OLD, HEAD]
        fixture.checks = {
            OLD: [check(at=REPORT, sha=OLD)],
            HEAD: [dict(check(at=push_at, sha=HEAD), status="in_progress", conclusion=None)],
        }
        fixture.workflows = [
            workflow_run(head_sha=OLD, created_at=REPORT.isoformat(), updated_at=REPORT.isoformat()),
            workflow_run(head_sha=HEAD, status="in_progress", conclusion=None,
                         created_at=push_at.isoformat(), updated_at=push_at.isoformat()),
        ]
        fixture.reviews = [review(at=REPORT, commit_id=OLD)]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_closes_draft_broken_after_passing_commit_before_ready(self):
        broken_at = REPORT + timedelta(minutes=10)
        ready_at = REPORT + timedelta(minutes=20)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.commits = [OLD, HEAD]
        fixture.checks = {
            OLD: [check(at=REPORT, sha=OLD)],
            HEAD: [check(at=broken_at, conclusion="failure", sha=HEAD)],
        }
        fixture.workflows = [
            workflow_run(head_sha=OLD, created_at=REPORT.isoformat(), updated_at=REPORT.isoformat()),
            workflow_run(head_sha=HEAD, conclusion="failure",
                         created_at=broken_at.isoformat(), updated_at=broken_at.isoformat()),
        ]
        fixture.reviews = [review(at=REPORT, commit_id=OLD)]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_keeps_comment_scored_ready_pr_after_comment_edited_post_ready(self):
        ready_at = REPORT + timedelta(minutes=5)
        push_at = ready_at + timedelta(minutes=30)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.commits = [OLD, HEAD]
        fixture.checks = {
            OLD: [check(at=REPORT, sha=OLD)],
            HEAD: [dict(check(at=push_at, sha=HEAD), status="in_progress", conclusion=None)],
        }
        fixture.workflows = [
            workflow_run(head_sha=OLD, created_at=REPORT.isoformat(), updated_at=REPORT.isoformat()),
            workflow_run(head_sha=HEAD, status="in_progress", conclusion=None,
                         created_at=push_at.isoformat(), updated_at=push_at.isoformat()),
        ]
        fixture.reviews = []
        fixture.comments = [dict(
            score(f"Confidence Score: 5/5 {OLD[:7]}", at=REPORT),
            updated_at=push_at.isoformat(),
        )]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_keeps_ready_pr_while_followup_head_awaits_greptile(self):
        ready_at = REPORT + timedelta(minutes=5)
        push_at = ready_at + timedelta(minutes=30)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.commits = [OLD, HEAD]
        fixture.checks = {
            OLD: [check(at=REPORT, sha=OLD)],
            HEAD: [check(at=push_at, sha=HEAD)],
        }
        fixture.workflows = [
            workflow_run(head_sha=OLD, created_at=REPORT.isoformat(), updated_at=REPORT.isoformat()),
            workflow_run(head_sha=HEAD, created_at=push_at.isoformat(), updated_at=push_at.isoformat()),
        ]
        fixture.reviews = [review(at=REPORT, commit_id=OLD)]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_closes_ready_pr_when_followup_head_skips_or_fails_checks(self):
        ready_at = REPORT + timedelta(minutes=5)
        after_ready = ready_at + timedelta(seconds=30)
        for mode in ("skip_ci", "delayed_failure", "greptile_fail"):
            with self.subTest(mode=mode):
                fixture = Fixture(draft=False, number=4)
                fixture.timeline = [ready_event(ready_at)]
                fixture.commits = [OLD, HEAD]
                fixture.reviews = [review(at=REPORT, commit_id=OLD)]
                if mode == "skip_ci":
                    fixture.checks = {OLD: [check(at=REPORT, sha=OLD)], HEAD: []}
                    fixture.workflows = [workflow_run(head_sha=OLD)]
                elif mode == "delayed_failure":
                    fixture.checks = {
                        OLD: [check(at=REPORT, sha=OLD)],
                        HEAD: [check(at=after_ready, conclusion="failure", sha=HEAD)],
                    }
                    fixture.workflows = [
                        workflow_run(head_sha=OLD),
                        workflow_run(head_sha=HEAD, conclusion="failure",
                                     created_at=after_ready.isoformat(), updated_at=after_ready.isoformat()),
                    ]
                else:
                    fixture.checks = {OLD: [check(at=REPORT, sha=OLD)], HEAD: [check(at=after_ready, sha=HEAD)]}
                    fixture.workflows = [workflow_run(head_sha=OLD), workflow_run(head_sha=HEAD)]
                    fixture.reviews.append(dict(
                        review("COMMENTED", "Confidence Score: 3/5", at=after_ready, commit_id=HEAD), id=2,
                    ))
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(len(fixture.writes), 2, fixture.writes)
                self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_closes_ready_pr_with_pre_ready_or_empty_unresolved_thread(self):
        ready_at = REPORT + timedelta(minutes=5)
        for bad_thread in (thread(False, REPORT), {"isResolved": False, "comments": {"nodes": []}}):
            with self.subTest(bad_thread=bad_thread):
                fixture = Fixture(draft=False, number=4)
                fixture.timeline = [ready_event(ready_at)]
                fixture.threads = [bad_thread]
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(len(fixture.writes), 2, fixture.writes)
                self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_rejects_checks_or_greptile_completed_after_ready_at(self):
        ready_at = REPORT + timedelta(minutes=5)
        late = ready_at + timedelta(minutes=1)
        human_thread = thread(False, ready_at + timedelta(minutes=30))
        for case in ("late_ci", "late_review", "late_comment"):
            with self.subTest(case=case):
                fixture = Fixture(draft=False, number=4)
                fixture.timeline = [ready_event(ready_at)]
                fixture.threads = [human_thread]
                if case == "late_ci":
                    fixture.checks[HEAD] = [check(at=late)]
                elif case == "late_review":
                    fixture.reviews = [review(at=late)]
                else:
                    fixture.reviews = []
                    fixture.comments = [score(f"Confidence Score: 5/5 {HEAD[:7]}", at=late)]
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(len(fixture.writes), 2, fixture.writes)
                self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_pull_request_target_event_rejected(self):
        fixture = Fixture(draft=False, number=4)
        fixture.reviews = []
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run("pull_request_target", {"action": "opened", "number": 4}), 1)
        self.assertIn("unexpected workflow event", stderr.getvalue())
        self.assertEqual(fixture.writes, [])

    def test_workflow_uses_schedule_without_pull_request_target(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertNotIn("pull_request_target", text)
        self.assertIn("schedule:", text)
        self.assertIn("workflow_dispatch:", text)
