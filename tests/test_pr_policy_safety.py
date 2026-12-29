from datetime import timedelta
from io import StringIO
from unittest.mock import patch

from tests.pr_policy_fixture import (
    HEAD, NOW, OLD, READY_LABEL, Fixture, GreptilePolicyTests, check, pull,
    reopened_event, review, score, thread, workflow_run,
)


class DraftSweepTests(GreptilePolicyTests):
    def test_expired_draft_uses_readiness_refreshed_after_clock(self):
        for field, initial, fresh in (
            ("checks", {HEAD: [check(conclusion="failure")]}, {HEAD: [check(at=NOW)]}),
            ("reviews", [review("COMMENTED", "Confidence Score: 4/5")], [review(at=NOW)]),
            ("comments", [score(f"Confidence Score: 4/5 {HEAD[:7]}")],
             [score(f"Confidence Score: 5/5 {HEAD[:7]}", at=NOW)]),
            ("threads", [thread(False)], [thread(True)]),
        ):
            with self.subTest(field=field):
                fixture = Fixture(draft=True)
                if field == "comments":
                    fixture.reviews = []
                setattr(fixture, field, initial)
                request = fixture.request

                def updated(path, method="GET", data=None):
                    response = request(path, method, data)
                    if "/pulls/4/comments?" in path:
                        setattr(fixture, field, fresh)
                    return response

                fixture.request = updated
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(fixture.writes, [])


class SnapshotTests(GreptilePolicyTests):
    def test_head_change_before_notice_fails_without_writing(self):
        fixture = Fixture()
        fixture.reviews = []
        request = fixture.request

        def changed(path, method="GET", data=None):
            response = request(path, method, data)
            if path == "/graphql" and "reviewThreads(" in data["query"]:
                fixture.pr["head"]["sha"] = OLD
            return response

        fixture.request = changed
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run(), 1)
        self.assertIn("PR changed before policy notice", stderr.getvalue())
        self.assertEqual(fixture.writes, [])

    def test_head_change_before_closure_with_existing_notice_fails_without_writing(self):
        fixture = Fixture()
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        fixture.pr["state"] = "open"
        fixture.writes.clear()
        request = fixture.request
        pulls = 0

        def changed(path, method="GET", data=None):
            nonlocal pulls
            if method == "GET" and path.endswith("/pulls/4"):
                pulls += 1
                if pulls == 3:
                    fixture.pr["head"]["sha"] = OLD
            return request(path, method, data)

        fixture.request = changed
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run(), 1)
        self.assertIn("PR changed before closure", stderr.getvalue())
        self.assertEqual(fixture.writes, [])

    def test_head_change_after_new_notice_fails_and_leaves_pr_open(self):
        fixture = Fixture()
        fixture.reviews = []
        request = fixture.request

        def changed(path, method="GET", data=None):
            response = request(path, method, data)
            if method == "POST" and path.endswith("/issues/4/comments"):
                fixture.pr["head"]["sha"] = OLD
            return response

        fixture.request = changed
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run(), 1)
        self.assertIn("PR changed before closure", stderr.getvalue())
        self.assertEqual([method for method, _, _ in fixture.writes], ["POST"])
        self.assertTrue(fixture.comments[-1]["body"].startswith("Policy notice under "))
        self.assertEqual(fixture.pr["state"], "open")


class CIProvenanceTests(GreptilePolicyTests):
    def assert_missing_ci(self, fixture, reason="CI ci-ok"):
        self.assertEqual(fixture.run(), 0)
        self.assertEqual([method for method, _, _ in fixture.writes], ["POST", "PATCH"])
        self.assertEqual(fixture.comments[-1]["body"].split("Outstanding: ")[-1], reason + ".")

    def test_unrelated_check_suite_cannot_satisfy_ci(self):
        fixture = Fixture()
        fixture.checks[HEAD] = [dict(check(), check_suite={"id": 43})]
        fixture.workflows.append(workflow_run(path=".github/workflows/other.yml", check_suite_id=43))
        self.assert_missing_ci(fixture)

    def test_workflow_run_must_match_head_and_pr_event(self):
        for fields in (
            {"head_sha": OLD}, {"event": "push"}, {"event": "pull_request_target"}, {"event": "merge_group"},
        ):
            with self.subTest(fields=fields):
                fixture = Fixture()
                fixture.workflows = [workflow_run(**fields)]
                self.assert_missing_ci(fixture)

    def test_trusted_ci_passes_even_with_newer_unrelated_check(self):
        fixture = Fixture()
        fixture.checks[HEAD].append(dict(check(conclusion="failure"), id=2, check_suite={"id": 43}))
        request = fixture.request

        def run_for_head(path, method="GET", data=None):
            if "/actions/workflows/ci.yml/runs?" in path:
                self.assertIn(f"?head_sha={HEAD}&", path)
            return request(path, method, data)

        fixture.request = run_for_head
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(
            fixture.writes,
            [("POST", "/repos/owner/flea/issues/4/labels", {"labels": [READY_LABEL]})],
        )

    def test_workflow_edits_cannot_satisfy_ci(self):
        for entry in (
            {"filename": ".github/workflows/ci.yml"},
            {"filename": ".github/workflows/extra.yml"},
            {"filename": ".github/workflows"},
            {"filename": "ci.yml", "previous_filename": ".github/workflows/ci.yml"},
        ):
            with self.subTest(entry=entry):
                fixture = Fixture()
                fixture.files = [entry]
                self.assert_missing_ci(
                    fixture, "workflow changes cannot self-verify CI (remove .github/workflows edits)"
                )

    def test_workflow_changes_on_later_files_page_cannot_satisfy_ci(self):
        fixture = Fixture()
        fixture.pr["changed_files"] = 2
        request = fixture.request

        def paged(path, method="GET", data=None):
            if "/pulls/4/files?" in path:
                if path.endswith("page=1"):
                    return fixture.files, {"Link": '<https://api.github.com/next>; rel="next"'}
                self.assertTrue(path.endswith("page=2"))
                return [{"filename": ".github/workflows/ci.yml"}], {}
            return request(path, method, data)

        fixture.request = paged
        self.assert_missing_ci(fixture, "workflow changes cannot self-verify CI (remove .github/workflows edits)")

    def test_pr_beyond_file_listing_limit_cannot_satisfy_ci(self):
        fixture = Fixture()
        fixture.pr["changed_files"] = 3001
        self.assert_missing_ci(fixture, "PR exceeds 3,000 changed files so workflow safety cannot be verified")

    def test_incomplete_changed_file_list_fails_without_writing(self):
        fixture = Fixture()
        fixture.pr["changed_files"] = 2
        with patch("sys.stderr", new_callable=StringIO) as stderr:
            self.assertEqual(fixture.run(), 1)
        self.assertIn("PR file list does not match changed_files", stderr.getvalue())
        self.assertEqual(fixture.writes, [])

    def test_reopened_cached_sibling_invalidates_open_time_and_spares_fourth_pr(self):
        base = NOW - timedelta(hours=10)
        reopened_at = NOW - timedelta(hours=1)
        fixture = Fixture(draft=True, number=4)
        fixture.pr["created_at"] = (base + timedelta(hours=3)).isoformat()
        fixture.pr["updated_at"] = fixture.pr["created_at"]
        sibling = pull(2, draft=True, created_at=(base + timedelta(hours=1)).isoformat())
        fixture.open = [
            pull(1, draft=True, created_at=base.isoformat()),
            sibling,
            pull(3, draft=True, created_at=(base + timedelta(hours=2)).isoformat()),
            fixture.pr,
        ]
        sibling_timelines = 0
        base_request = fixture.request

        def reopen_sibling_after_turn(path, method="GET", data=None):
            nonlocal sibling_timelines
            if sibling_timelines == 2 and method == "GET" and path == "/repos/owner/flea/pulls/3":
                sibling["updated_at"] = reopened_at.isoformat()
                fixture.timeline_by_pr[2] = [reopened_event(reopened_at)]
            response = base_request(path, method, data)
            if path == "/graphql" and "timelineItems(" in data["query"] and data["variables"]["number"] == 2:
                sibling_timelines += 1
            return response

        fixture.request = reopen_sibling_after_turn
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(sibling_timelines, 3)
        self.assertEqual(fixture.writes, [])
