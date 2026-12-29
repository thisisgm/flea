from datetime import timedelta
from unittest.mock import patch

from tests.pr_policy_fixture import (
    GREPTILE, HEAD, NOW, OLD, READY_LABEL, REPORT, Fixture, GreptilePolicyTests, check,
    force_push_event, pull, reopened_event, review, score, thread,
)


class PolicyTests(GreptilePolicyTests):
    def assert_stamped(self, fixture, pr_number=None):
        number = fixture.pr["number"] if pr_number is None else pr_number
        self.assertEqual(
            fixture.writes,
            [("POST", f"/repos/owner/flea/issues/{number}/labels", {"labels": [READY_LABEL]})],
        )

    def assert_closed(self, fixture, reason, pr_number=None):
        number = fixture.pr["number"] if pr_number is None else pr_number
        self.assertEqual(len(fixture.writes), 2, fixture.writes)
        comment, close = fixture.writes
        self.assertEqual(comment[:2], ("POST", f"/repos/owner/flea/issues/{number}/comments"))
        body = comment[2]["body"]
        self.assertTrue(body.isascii() and len(body.splitlines()) == 1)
        self.assertIn("CONTRIBUTING.md", body)
        self.assertIn(reason, body)
        self.assertEqual(close, ("PATCH", f"/repos/owner/flea/pulls/{number}", {"state": "closed"}))

    def test_exemptions(self):
        for login, association, user_type in [
            ("owner", "NONE", "User"), ("a", "OWNER", "User"), ("a", "MEMBER", "User"),
            ("a", "COLLABORATOR", "User"), ("a", "NONE", "Bot"), ("a[bot]", "NONE", "User"),
        ]:
            with self.subTest(login=login, association=association, user_type=user_type):
                fixture = Fixture()
                fixture.pr.update(user={"login": login, "type": user_type}, author_association=association)
                fixture.checks.clear()
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(fixture.writes, [])

    def test_cap_at_three_and_four(self):
        for count in (3, 4):
            with self.subTest(count=count):
                fixture = Fixture(draft=True)
                fixture.open = [pull(n, draft=True) for n in range(1, count)] + [fixture.pr]
                fixture.open.append(pull(9, draft=True, login="someone-else"))
                self.assertEqual(fixture.run(), 0)
                if count == 4:
                    self.assert_closed(fixture, "3 open PRs per person")
                else:
                    self.assertEqual(fixture.writes, [])

    def test_cap_preserves_oldest_and_closes_newest(self):
        fixture = Fixture(draft=True, number=7)
        fixture.open = [fixture.pr if n == 7 else pull(n, draft=True) for n in (7, 6, 5, 4)]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "Open a new draft PR after one of your other PRs merges or closes.", pr_number=7)
        self.assertEqual([p["number"] for p in fixture.open if p["state"] == "open"], [6, 5, 4])

    def test_cap_closes_reopened_pr_even_when_oldest(self):
        fixture = Fixture(draft=True, number=2)
        fixture.open = [fixture.pr] + [pull(n, draft=True) for n in (5, 6, 7)]
        fixture.timeline_by_pr[2] = [reopened_event(NOW - timedelta(hours=1))]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "3 open PRs per person", pr_number=2)
        self.assertEqual([p["number"] for p in fixture.open if p["state"] == "open"], [5, 6, 7])

    def test_ready_without_bar_closes_in_sweep(self):
        for event in ("schedule", "workflow_dispatch"):
            with self.subTest(event=event):
                fixture = Fixture()
                fixture.checks[HEAD] = []
                fixture.reviews = []
                self.assertEqual(fixture.run(event), 0)
                self.assert_closed(fixture, "Keep PRs in Draft")

    def test_ready_with_each_requirement_missing(self):
        for change, reason in [
            (lambda f: f.checks.update({HEAD: []}), "ci-ok"),
            (lambda f: f.checks.update({HEAD: [check(app="other")]}), "ci-ok"),
            (lambda f: f.reviews[0].update(commit_id=OLD), "Greptile 5/5"),
            (lambda f: f.threads.append(thread(False)), "unresolved review threads"),
        ]:
            with self.subTest(reason=reason):
                fixture = Fixture()
                change(fixture)
                self.assertEqual(fixture.run(), 0)
                self.assert_closed(fixture, reason)

    def test_approved_or_current_head_score_passes(self):
        for source in ("approval", "marker", "issue comment", "commented review"):
            with self.subTest(source=source):
                fixture = Fixture()
                if source != "approval":
                    fixture.reviews = []
                    text = ("<!-- greptile_confidence_score:5 -->" if source == "marker"
                            else "Confidence Score: 5/5")
                    if source == "commented review":
                        fixture.reviews = [review("COMMENTED", text)]
                    else:
                        fixture.comments = [score(text + " for " + HEAD[:7])]
                self.assertEqual(fixture.run(), 0)
                self.assert_stamped(fixture)

    def test_author_score_in_pr_body_does_not_pass(self):
        for text in ("Confidence Score: 5/5", "<!-- greptile_confidence_score:5 -->"):
            with self.subTest(text=text):
                fixture = Fixture()
                fixture.reviews = []
                fixture.pr["body"] = text + " " + HEAD[:7]
                self.assertEqual(fixture.run(), 0)
                self.assert_closed(fixture, "Outstanding: Greptile 5/5.")

    def test_latest_greptile_verdict_wins_across_reviews_and_issue_comments(self):
        for source in ("review", "edited issue comment", "changes requested", "new approval",
                       "tied issue comment", "scoreless review"):
            with self.subTest(source=source):
                fixture = Fixture()
                fixture.reviews = [review("COMMENTED", "Confidence Score: 5/5")]
                if source == "review":
                    fixture.reviews.insert(0, dict(review("COMMENTED", "Confidence Score: 4/5", NOW), id=2))
                elif source == "edited issue comment":
                    app = {**GREPTILE, "login": "greptile-apps"}
                    fixture.comments = [dict(
                        score(f"<!-- greptile_confidence_score:3 --> {HEAD[:7]}",
                              user=app, at=REPORT - timedelta(minutes=1)),
                        updated_at=NOW.isoformat(),
                    )]
                elif source == "changes requested":
                    fixture.reviews.append(dict(review("CHANGES_REQUESTED", at=NOW), id=2))
                elif source == "tied issue comment":
                    fixture.comments = [dict(score(f"Confidence Score: 4/5 {HEAD[:7]}"), id=2)]
                elif source == "scoreless review":
                    fixture.reviews.append(dict(review("COMMENTED", at=NOW), id=2))
                else:
                    fixture.comments = [score(f"Confidence Score: 4/5 {HEAD[:7]}")]
                    fixture.reviews = [review(at=NOW)]
                self.assertEqual(fixture.run(), 0)
                if source in {"new approval", "tied issue comment", "scoreless review"}:
                    self.assert_stamped(fixture)
                else:
                    self.assert_closed(fixture, "Outstanding: Greptile 5/5.")

    def test_pending_and_old_head_reviews_do_not_supersede_verdict(self):
        fixture = Fixture()
        fixture.reviews += [
            dict(review("PENDING", "Confidence Score: 4/5", NOW), id=2, submitted_at=None, commit_id=None),
            dict(review("CHANGES_REQUESTED", at=NOW), id=3, commit_id=OLD),
        ]
        self.assertEqual(fixture.run(), 0)
        self.assert_stamped(fixture)

    def test_nullable_greptile_verdict_fields(self):
        for field, value, status in (("commit_id", None, 0), ("updated_at", None, 0),
                                     ("commit_id", "", 1), ("updated_at", "", 1)):
            with self.subTest(field=field, value=value), patch("sys.stderr"):
                fixture = Fixture()
                if field == "commit_id":
                    fixture.reviews.insert(0, dict(review("CHANGES_REQUESTED", commit_id=value), id=2))
                else:
                    fixture.reviews = []
                    fixture.comments = [dict(score(f"Confidence Score: 5/5 {HEAD[:7]}"), updated_at=value)]
                self.assertEqual(fixture.run(), status)
                if status == 0:
                    self.assert_stamped(fixture)
                else:
                    self.assertEqual(fixture.writes, [])

    def test_untrusted_comment_and_old_head_score_do_not_pass(self):
        fixture = Fixture()
        fixture.checks[HEAD] = []
        fixture.reviews = []
        fixture.comments = [
            score("Confidence Score: 5/5 " + OLD[:7]),
            score("Confidence Score: 5/5 " + HEAD[:7], user=fixture.pr["user"]),
        ]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "Outstanding: CI ci-ok, Greptile 5/5.")

    def test_greptile_login_on_user_account_does_not_pass(self):
        fixture = Fixture()
        fixture.reviews = []
        user = {"login": "greptile-apps", "type": "User"}
        fixture.comments = [score(f"Confidence Score: 5/5 {HEAD[:7]}", user=user)]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "Outstanding: Greptile 5/5.")

    def test_draft_without_both_reports_stays_open(self):
        for missing in ("ci", "greptile"):
            with self.subTest(missing=missing):
                fixture = Fixture(draft=True)
                fixture.reviews = []
                if missing == "ci":
                    fixture.checks[HEAD] = []
                    fixture.workflows = []
                    fixture.comments = [score("Review", at=REPORT)]
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(fixture.writes, [])

    def test_later_first_report_starts_draft_clock(self):
        for minutes, passes in [(1439, False), (1440, False), (1441, False), (1441, True)]:
            with self.subTest(minutes=minutes, passes=passes):
                fixture = Fixture(draft=True)
                first_review = NOW - timedelta(minutes=minutes)
                fixture.reviews[0].update(
                    submitted_at=first_review.isoformat(), state="APPROVED" if passes else "COMMENTED"
                )
                self.assertEqual(fixture.run(), 0)
                if minutes >= 1440 and not passes:
                    self.assert_closed(fixture, "24-hour draft window")
                else:
                    self.assertEqual(fixture.writes, [])

    def test_old_head_checks_start_clock_but_do_not_pass_live_bar(self):
        fixture = Fixture(draft=True)
        fixture.timeline = [force_push_event(OLD, HEAD)]
        fixture.checks.update({
            OLD: [check(sha=OLD), check("Greptile Review", "greptile-apps", sha=OLD)],
            HEAD: [],
        })
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "24-hour draft window expired. Outstanding: CI ci-ok.")

    def test_late_ci_report_controls_draft_clock(self):
        fixture = Fixture(draft=True)
        fixture.reviews = [review("COMMENTED", at=NOW - timedelta(hours=30))]
        fixture.checks[HEAD] = [check(at=NOW - timedelta(hours=10), conclusion="failure")]
        fixture.workflows = []
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

    def test_ci_or_greptile_checks_that_did_not_run_do_not_start_clock(self):
        for conclusion in ("action_required", "skipped", "cancelled", "stale", None):
            for name, app in (("CI", "github-actions"), ("Greptile Review", "greptile-apps")):
                with self.subTest(check=name, conclusion=conclusion):
                    fixture = Fixture(draft=True)
                    fixture.checks[HEAD] = [check(name, app, conclusion=conclusion)]
                    fixture.workflows = []
                    if name == "Greptile Review":
                        fixture.reviews = []
                        fixture.checks[HEAD].append(check())
                    self.assertEqual(fixture.run(), 0)
                    self.assertEqual(fixture.writes, [])

    def test_greptile_issue_comment_starts_clock_without_a_check(self):
        fixture = Fixture(draft=True)
        fixture.reviews = []
        fixture.comments = [score("Review finding")]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "24-hour draft window expired. Outstanding: Greptile 5/5.")

    def test_greptile_check_starts_clock_without_comments_or_reviews(self):
        fixture = Fixture(draft=True)
        fixture.reviews = []
        fixture.checks[HEAD].append(check("Greptile Review", "greptile-apps"))
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "24-hour draft window expired. Outstanding: Greptile 5/5.")

    def test_earliest_completed_ci_and_inline_report_start_clock(self):
        fixture = Fixture(draft=True)
        fixture.checks[HEAD] = [
            check("CI", at=REPORT, conclusion="failure"), check(at=NOW),
        ]
        fixture.reviews = []
        fixture.inline = [score("Review finding")]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "24-hour draft window")

    def test_retry_reuses_existing_policy_comment(self):
        fixture = Fixture()
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        fixture.pr["state"] = "open"
        fixture.writes.clear()
        self.assertEqual(fixture.run(), 0)
        self.assertEqual([item[0] for item in fixture.writes], ["PATCH"])

    def test_reopen_with_different_reason_posts_new_policy_comment(self):
        fixture = Fixture(draft=True)
        fixture.open = [pull(n, draft=True) for n in (1, 2, 3)] + [fixture.pr]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "Open a new draft PR")
        fixture.pr.update(state="open", draft=False)
        fixture.pr["head"]["sha"] = OLD
        fixture.checks[OLD] = []
        fixture.reviews = [review(commit_id=OLD)]
        fixture.open = [pull(1, draft=True), pull(2, draft=True), fixture.pr]
        fixture.writes.clear()
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "Outstanding: CI ci-ok.")

    def test_completed_ci_workflow_starts_clock_without_aggregate_job(self):
        for conclusion in ("failure", None, "action_required", "skipped", "cancelled", "stale"):
            with self.subTest(conclusion=conclusion):
                fixture = Fixture(draft=True)
                fixture.checks[HEAD] = []
                fixture.workflows = [
                    dict(status="completed", event="pull_request", head_branch="topic", head_sha=HEAD,
                         head_repository={"id": 7}, pull_requests=[], updated_at=REPORT.isoformat(),
                         conclusion=conclusion)
                ]
                self.assertEqual(fixture.run(), 0)
                if conclusion == "failure":
                    self.assert_closed(fixture, "24-hour draft window")
                else:
                    self.assertEqual(fixture.writes, [])

    def test_api_errors_and_malformed_data_prevent_closure(self):
        for faulty in (OSError("offline"), {"check_runs": None}, {"check_runs": [{"name": "ci-ok"}]}):
            with self.subTest(faulty=faulty):
                fixture = Fixture()
                fixture.reviews = []
                request = fixture.request

                def broken(path, method="GET", data=None, **kwargs):
                    if "/check-runs" in path:
                        if isinstance(faulty, OSError):
                            raise faulty
                        return faulty, {}
                    return request(path, method, data, **kwargs)

                fixture.request = broken
                with patch("sys.stderr"):
                    self.assertEqual(fixture.run(), 1)
                self.assertEqual(fixture.writes, [])

    def test_malformed_graphql_thread_prevents_closure(self):
        fixture = Fixture()
        fixture.reviews = []
        fixture.threads = [{"isResolved": "false", "comments": {"nodes": []}}]
        with patch("sys.stderr"):
            self.assertEqual(fixture.run(), 1)
        self.assertEqual(fixture.writes, [])

    def test_cap_counts_authors_across_rest_pages(self):
        fixture = Fixture(draft=True)
        other = [pull(1, draft=True), pull(2, draft=True), pull(3, draft=True)]
        fixture.open = other + [fixture.pr]
        request = fixture.request

        def paged(path, method="GET", data=None, **kwargs):
            if path.startswith("/repos/owner/flea/pulls?"):
                open_prs = [p for p in fixture.open if p["state"] == "open"]
                if path.endswith("page=1"):
                    return open_prs[:2], {"Link": '<https://api.github.com/next>; rel="next"'}
                self.assertTrue(path.endswith("page=2"))
                return open_prs[2:], {}
            return request(path, method, data, **kwargs)

        fixture.request = paged
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "3 open PRs per person")

    def test_unresolved_thread_on_next_graphql_page_closes_pr(self):
        fixture = Fixture()
        request = fixture.request

        def paged(path, method="GET", data=None, **kwargs):
            payload, headers = request(path, method, data, **kwargs)
            if path == "/graphql" and "reviewThreads(" in data["query"]:
                threads = payload["data"]["repository"]["pullRequest"]["reviewThreads"]
                if data["variables"]["cursor"] is None:
                    threads["pageInfo"].update(hasNextPage=True, endCursor="next")
                else:
                    self.assertEqual(data["variables"]["cursor"], "next")
                    threads["nodes"] = [thread(False)]
            return payload, headers

        fixture.request = paged
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "unresolved review threads")

    def test_newer_failed_ci_run_supersedes_success(self):
        fixture = Fixture()
        fixture.checks[HEAD].append(dict(check(at=NOW, conclusion="failure"), id=2))
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "CI ci-ok")

    def test_newer_successful_ci_run_supersedes_failure(self):
        fixture = Fixture()
        # Run IDs decide recency even when the older run finished later.
        fixture.checks[HEAD] = [dict(check(), id=2), check(at=NOW, conclusion="failure")]
        self.assertEqual(fixture.run(), 0)
        self.assert_stamped(fixture)

    def test_comment_write_error_prevents_closure(self):
        fixture = Fixture()
        fixture.reviews = []
        request = fixture.request

        def unavailable(path, method="GET", data=None, **kwargs):
            if path.endswith("/issues/4/comments") and method == "POST":
                raise OSError("comment write failed")
            return request(path, method, data, **kwargs)

        fixture.request = unavailable
        with patch("sys.stderr"):
            self.assertEqual(fixture.run(), 1)
        self.assertEqual(fixture.writes, [])
