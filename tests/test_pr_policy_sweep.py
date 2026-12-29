from datetime import datetime, timedelta, timezone
from io import StringIO
from pathlib import Path
from unittest.mock import patch

from tests.pr_policy_fixture import (
    HEAD, NOW, OLD, READY_LABEL, REPORT, Fixture, GreptilePolicyTests, check,
    labeled_event, pull, ready_event, reopened_event, review, score, thread, workflow_run,
)


POST_CUTOFF = datetime(2026, 12, 10, 1, 0, tzinfo=timezone.utc)
PRE_CUTOFF = datetime(2026, 12, 9, 21, 14, 25, tzinfo=timezone.utc)
WORKFLOW = Path(__file__).resolve().parents[1] / ".github" / "workflows" / "pr-policy.yml"


class SweepPolicyTests(GreptilePolicyTests):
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
            pull(2, draft=False, created_at=PRE_CUTOFF.isoformat()),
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
        self.assertIn("Keep PRs in Draft", comment[2]["body"])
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

    def test_sweep_stamps_passed_ready_pr_and_keeps_open_on_later_activity(self):
        ready_at = REPORT + timedelta(minutes=5)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(
            fixture.writes,
            [("POST", "/repos/owner/flea/issues/4/labels", {"labels": [READY_LABEL]})],
        )

        # Later human review threads, follow-up commits, in-progress/failing CI, and edited comments never close it.
        fixture.writes.clear()
        fixture.pr["head"]["sha"] = OLD
        fixture.checks[OLD] = [check(at=NOW, conclusion="failure", sha=OLD)]
        fixture.reviews = []
        fixture.comments = [score(f"Confidence Score: 4/5 {OLD[:7]}", at=NOW)]
        fixture.threads = [thread(False, NOW)]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_stamps_compliant_ready_pr_when_human_opens_thread_before_first_sweep(self):
        ready_at = REPORT + timedelta(minutes=5)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.threads = [thread(True, REPORT), thread(False, ready_at + timedelta(minutes=30))]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(
            fixture.writes,
            [("POST", "/repos/owner/flea/issues/4/labels", {"labels": [READY_LABEL]})],
        )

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

    def test_sweep_clears_ready_label_when_converted_back_to_draft(self):
        fixture = Fixture(draft=True, number=4)
        fixture.pr["labels"] = [{"name": READY_LABEL}]
        fixture.timeline = [ready_event(REPORT), labeled_event(REPORT + timedelta(minutes=10))]
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(
            fixture.writes,
            [("DELETE", "/repos/owner/flea/issues/4/labels/policy%3Aready-passed", None)],
        )
        self.assertEqual(fixture.pr["labels"], [])

    def test_sweep_rechecks_stale_label_after_new_ready_transition(self):
        first_ready = REPORT
        first_label = REPORT + timedelta(minutes=10)
        second_ready = REPORT + timedelta(hours=2)
        for passes in (False, True):
            with self.subTest(passes=passes):
                fixture = Fixture(draft=False, number=4)
                fixture.pr["labels"] = [{"name": READY_LABEL}]
                fixture.timeline = [
                    ready_event(first_ready),
                    labeled_event(first_label),
                    ready_event(second_ready),
                ]
                if not passes:
                    fixture.checks[HEAD] = []
                self.assertEqual(fixture.run(), 0)
                if passes:
                    self.assertEqual(
                        fixture.writes,
                        [
                            ("DELETE", "/repos/owner/flea/issues/4/labels/policy%3Aready-passed", None),
                            ("POST", "/repos/owner/flea/issues/4/labels", {"labels": [READY_LABEL]}),
                        ],
                    )
                else:
                    self.assertEqual(len(fixture.writes), 2, fixture.writes)
                    self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_ignores_older_passing_commit_when_current_head_fails_or_skips_ci(self):
        ready_at = REPORT + timedelta(minutes=5)
        for mode in ("skip_ci", "failing_head"):
            with self.subTest(mode=mode):
                fixture = Fixture(draft=False, number=4)
                fixture.timeline = [ready_event(ready_at)]
                fixture.commits = [OLD, HEAD]
                fixture.reviews = [review(at=REPORT, commit_id=OLD)]
                if mode == "skip_ci":
                    fixture.checks = {OLD: [check(at=REPORT, sha=OLD)], HEAD: []}
                    fixture.workflows = [workflow_run(head_sha=OLD)]
                else:
                    fixture.checks = {
                        OLD: [check(at=REPORT, sha=OLD)],
                        HEAD: [check(at=NOW, conclusion="failure", sha=HEAD)],
                    }
                    fixture.workflows = [workflow_run(head_sha=OLD), workflow_run(head_sha=HEAD, conclusion="failure")]
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(len(fixture.writes), 2, fixture.writes)
                self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_defers_ready_pr_while_ci_is_in_progress_within_window(self):
        ready_at = NOW - timedelta(minutes=30)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.checks[HEAD] = [dict(check(at=NOW, sha=HEAD), status="in_progress", conclusion=None)]
        fixture.workflows = [workflow_run(head_sha=HEAD, status="in_progress", conclusion=None)]
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_sweep_closes_ready_pr_when_pending_ci_exceeds_window_or_needs_approval(self):
        for case, ready_at, status in (
            ("expired_window", NOW - timedelta(hours=2), "in_progress"),
            ("action_required", NOW - timedelta(minutes=30), "action_required"),
        ):
            with self.subTest(case=case):
                fixture = Fixture(draft=False, number=4)
                fixture.timeline = [ready_event(ready_at)]
                fixture.checks[HEAD] = []
                fixture.workflows = [workflow_run(head_sha=HEAD, status=status, conclusion=None)]
                fixture.reviews = []
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(len(fixture.writes), 2, fixture.writes)
                self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_closes_ready_pr_with_workflow_edit_even_while_ci_runs(self):
        ready_at = NOW - timedelta(minutes=30)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.files = [{"filename": ".github/workflows/ci.yml"}]
        fixture.checks[HEAD] = [dict(check(at=NOW, sha=HEAD), status="in_progress", conclusion=None)]
        fixture.workflows = [workflow_run(head_sha=HEAD, status="in_progress", conclusion=None)]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        self.assertIn("workflow changes cannot self-verify CI", fixture.writes[0][2]["body"])
        self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_stamps_ready_pr_when_checks_finish_before_first_sweep(self):
        ready_at = NOW - timedelta(minutes=40)
        fixture = Fixture(draft=False, number=4)
        fixture.timeline = [ready_event(ready_at)]
        fixture.checks[HEAD] = [check(at=ready_at + timedelta(minutes=20))]
        fixture.reviews = [review(at=ready_at + timedelta(minutes=25))]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(
            fixture.writes,
            [("POST", "/repos/owner/flea/issues/4/labels", {"labels": [READY_LABEL]})],
        )

    def test_head_change_before_ready_label_fails_without_writing(self):
        fixture = Fixture(draft=False, number=4)
        request = fixture.request

        def changed(path, method="GET", data=None):
            response = request(path, method, data)
            if path == "/graphql" and "reviewThreads(" in data["query"]:
                fixture.pr["head"]["sha"] = OLD
            return response

        fixture.request = changed
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run(), 1)
        self.assertIn("PR changed before policy label", stderr.getvalue())
        self.assertEqual(fixture.writes, [])

    def test_pull_request_target_event_rejected(self):
        fixture = Fixture(draft=False, number=4)
        fixture.reviews = []
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run("pull_request_target", {"action": "opened", "number": 4}), 1)
        self.assertIn("unexpected workflow event", stderr.getvalue())
        self.assertEqual(fixture.writes, [])

    def test_sweep_closes_stamped_ready_pr_that_later_edits_workflow(self):
        ready_at = REPORT + timedelta(minutes=5)
        fixture = Fixture(draft=False, number=4)
        fixture.pr["labels"] = [{"name": READY_LABEL}]
        fixture.timeline = [ready_event(ready_at), labeled_event(ready_at + timedelta(minutes=10))]
        fixture.files = [{"filename": ".github/workflows/release.yml"}]
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(len(fixture.writes), 3, fixture.writes)
        self.assertEqual(
            fixture.writes[0],
            ("DELETE", "/repos/owner/flea/issues/4/labels/policy%3Aready-passed", None),
        )
        self.assertIn("workflow changes cannot self-verify CI", fixture.writes[1][2]["body"])
        self.assertEqual(fixture.writes[2], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_sweep_reuses_open_list_and_updates_after_closure(self):
        fixture = Fixture(draft=False, number=1)
        fixture.pr["created_at"] = POST_CUTOFF.isoformat()
        fixture.reviews = []
        fixture.open = [
            fixture.pr,
            pull(2, draft=True, created_at=(POST_CUTOFF + timedelta(hours=1)).isoformat()),
            pull(3, draft=True, created_at=(POST_CUTOFF + timedelta(hours=2)).isoformat()),
            pull(4, draft=True, created_at=(POST_CUTOFF + timedelta(hours=3)).isoformat()),
        ]
        pulls_list_calls = 0
        base_request = fixture.request

        def counting(path, method="GET", data=None):
            nonlocal pulls_list_calls
            if method == "GET" and path.startswith("/repos/owner/flea/pulls?state=open"):
                pulls_list_calls += 1
            return base_request(path, method, data)

        fixture.request = counting
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(pulls_list_calls, 1)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/1", {"state": "closed"}))
        self.assertEqual([p["number"] for p in fixture.open if p["state"] == "open"], [2, 3, 4])

    def test_sweep_drops_sibling_closed_mid_sweep_before_cap_check(self):
        fixture = Fixture(draft=True, number=4)
        sibling = pull(2, draft=True, created_at=(POST_CUTOFF + timedelta(hours=1)).isoformat())
        fixture.open = [
            pull(1, draft=True, created_at=POST_CUTOFF.isoformat()),
            sibling,
            pull(3, draft=True, created_at=(POST_CUTOFF + timedelta(hours=2)).isoformat()),
            fixture.pr,
        ]
        sibling_timelines = 0
        base_request = fixture.request

        def close_sibling_after_turn(path, method="GET", data=None):
            nonlocal sibling_timelines
            if sibling_timelines == 2 and method == "GET" and path == "/repos/owner/flea/pulls/3":
                sibling["state"] = "closed"
            response = base_request(path, method, data)
            if path == "/graphql" and "timelineItems(" in data["query"] and data["variables"]["number"] == 2:
                sibling_timelines += 1
            return response

        fixture.request = close_sibling_after_turn
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(sibling_timelines, 2)
        self.assertEqual(fixture.writes, [])
        self.assertEqual([p["number"] for p in fixture.open if p["state"] == "open"], [1, 3, 4])

    def test_sweep_caches_cap_timelines_across_excess_author_prs(self):
        fixture = Fixture(draft=True, number=4)
        fixture.open = [
            pull(1, draft=True, created_at=POST_CUTOFF.isoformat()),
            pull(2, draft=True, created_at=(POST_CUTOFF + timedelta(hours=1)).isoformat()),
            pull(3, draft=True, created_at=(POST_CUTOFF + timedelta(hours=2)).isoformat()),
            fixture.pr,
        ]
        pulls_list_calls = 0
        timeline_calls = 0
        base_request = fixture.request

        def counting(path, method="GET", data=None):
            nonlocal pulls_list_calls, timeline_calls
            if method == "GET" and path.startswith("/repos/owner/flea/pulls?state=open"):
                pulls_list_calls += 1
            if path == "/graphql" and "timelineItems(" in data["query"]:
                timeline_calls += 1
            return base_request(path, method, data)

        fixture.request = counting
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(pulls_list_calls, 1)
        # 4 PR timelines cached on #1 cap check + 3 enforce_pr timelines on #1..#3 (#4 closes on cap).
        self.assertEqual(timeline_calls, 7)
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        self.assertEqual(fixture.writes[1], ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_workflow_uses_schedule_without_pull_request_target(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertNotIn("pull_request_target", text)
        self.assertIn("schedule:", text)
        self.assertIn("workflow_dispatch:", text)
        self.assertIn("issues: write", text)
