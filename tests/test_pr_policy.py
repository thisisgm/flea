import importlib.util
from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location(
    "flea_pr_policy", Path(__file__).resolve().parents[1] / "tools/flea-pr-policy.py"
)
policy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(policy)

HEAD = "a" * 40
OLD = "b" * 40
NOW = datetime(2026, 12, 9, 20, tzinfo=timezone.utc)
REPORT = NOW - timedelta(hours=25)
GREPTILE = {"login": "greptile-apps[bot]", "type": "Bot"}
BOT = {"login": "github-actions[bot]", "type": "Bot"}


def pull(number=4, draft=False, login="contributor"):
    return dict(
        number=number, state="open", draft=draft, body=None,
        user={"login": login, "type": "User"}, author_association="CONTRIBUTOR",
        head={"sha": HEAD, "ref": "topic", "repo": {"id": 7}}, base={"sha": OLD},
        created_at=(NOW - timedelta(days=3)).isoformat(),
    )


def check(name="ci-ok", app="github-actions", at=REPORT, conclusion="success", sha=HEAD):
    return dict(
        id=1, name=name, app={"slug": app}, head_sha=sha, status="completed",
        conclusion=conclusion, completed_at=at.isoformat(), pull_requests=[],
    )


def score(text=None, user=GREPTILE, at=REPORT):
    return dict(user=user, body=text, created_at=at.isoformat())


class Fixture:
    def __init__(self, draft=False):
        self.pr = pull(draft=draft)
        self.open = [self.pr]
        self.checks = {HEAD: [check()]}
        self.comments = []
        self.reviews = [
            dict(user=GREPTILE, state="APPROVED", commit_id=HEAD, submitted_at=REPORT.isoformat())
        ]
        self.inline = []
        self.threads = [{"isResolved": True}]
        self.commits = [HEAD]
        self.force_pushes = []
        self.workflows = []
        self.writes = []
        self.api = policy.GitHub("owner/flea", "test-token")

    def request(self, path, method="GET", data=None, *, public=False):
        if path == "/graphql":
            connection = next(
                field for field in ("reviewThreads", "commits", "timelineItems")
                if field + "(" in data["query"]
            )
            nodes = {
                "reviewThreads": self.threads,
                "commits": [{"commit": {"oid": sha}} for sha in self.commits],
                "timelineItems": self.force_pushes,
            }[connection]
            pr = {
                "state": self.pr["state"].upper(),
                "isDraft": self.pr["draft"], "headRefOid": self.pr["head"]["sha"],
                connection: {"nodes": nodes, "pageInfo": {"hasNextPage": False, "endCursor": None}},
            }
            return {"data": {"repository": {"pullRequest": pr}}}, {}
        if method != "GET":
            self.writes.append((method, path, data))
            if method == "POST":
                self.comments.append(score(data["body"], user=BOT))
                return {"id": 100}, {}
            self.pr["state"] = "closed"
            return deepcopy(self.pr), {}
        path = path.removeprefix("/repos/owner/flea")
        route = path.split("?")[0]
        if route.startswith("/commits/"):
            payload = {"check_runs": self.checks[route.split("/")[2]]}
        elif route == "/actions/workflows/ci.yml/runs" and public:
            payload = {"workflow_runs": self.workflows}
        else:
            payload = {
                "/pulls": self.open, "/pulls/4": self.pr, "/issues/4/comments": self.comments,
                "/pulls/4/reviews": self.reviews, "/pulls/4/comments": self.inline,
            }[route]
        return deepcopy(payload), {}

    def run(self, action="ready_for_review"):
        event = "schedule" if action is None else "pull_request_target"
        payload = {} if action is None else {"action": action, "number": 4}
        with patch.object(self.api, "request", side_effect=self.request), patch("sys.stdout"):
            return policy.run(self.api, event, payload, NOW)


class PolicyTests(unittest.TestCase):
    def assert_closed(self, fixture, reason):
        comment, close = fixture.writes
        self.assertEqual(comment[:2], ("POST", "/repos/owner/flea/issues/4/comments"))
        body = comment[2]["body"]
        self.assertTrue(body.isascii() and len(body.splitlines()) == 1)
        self.assertIn("CONTRIBUTING.md", body)
        self.assertIn(reason, body)
        self.assertEqual(close, ("PATCH", "/repos/owner/flea/pulls/4", {"state": "closed"}))

    def test_exemptions(self):
        for login, association, user_type in [
            ("owner", "NONE", "User"), ("a", "OWNER", "User"), ("a", "MEMBER", "User"),
            ("a", "COLLABORATOR", "User"), ("a", "NONE", "Bot"), ("a[bot]", "NONE", "User"),
        ]:
            with self.subTest(login=login, association=association, user_type=user_type):
                fixture = Fixture()
                fixture.pr.update(user={"login": login, "type": user_type}, author_association=association)
                fixture.checks.clear()
                self.assertEqual(fixture.run("opened"), 0)
                self.assertEqual(fixture.writes, [])

    def test_cap_at_three_and_four(self):
        for count in (3, 4):
            with self.subTest(count=count):
                fixture = Fixture(draft=True)
                fixture.open += [pull(n, draft=n % 2 == 0) for n in range(1, count)]
                fixture.open.append(pull(9, login="someone-else"))
                self.assertEqual(fixture.run("opened"), 0)
                if count == 4:
                    self.assert_closed(fixture, "3 open PRs per person")
                else:
                    self.assertEqual(fixture.writes, [])

    def test_open_and_reopen_ready_without_bar(self):
        for action in ("opened", "reopened"):
            with self.subTest(action=action):
                fixture = Fixture()
                fixture.checks[HEAD] = []
                fixture.reviews = []
                self.assertEqual(fixture.run(action), 0)
                self.assert_closed(fixture, "Draft PR first")

    def test_ready_with_each_requirement_missing(self):
        for change, reason in [
            (lambda f: f.checks.update({HEAD: []}), "ci-ok"),
            (lambda f: f.checks.update({HEAD: [check(app="other")]}), "ci-ok"),
            (lambda f: f.reviews[0].update(commit_id=OLD), "Greptile 5/5"),
            (lambda f: f.threads.append({"isResolved": False}), "unresolved review threads"),
        ]:
            with self.subTest(reason=reason):
                fixture = Fixture()
                change(fixture)
                self.assertEqual(fixture.run(), 0)
                self.assert_closed(fixture, reason)

    def test_approved_or_current_head_score_passes(self):
        for source in ("review", "marker", "comment", "body"):
            with self.subTest(source=source):
                fixture = Fixture()
                if source != "review":
                    fixture.reviews = []
                    text = ("<!-- greptile_confidence_score:5 -->" if source == "marker"
                            else "Confidence Score: 5/5")
                    text += " for " + HEAD[:7]
                    if source == "body":
                        fixture.pr["body"] = text
                    else:
                        fixture.comments = [score(text)]
                self.assertEqual(fixture.run(), 0)
                self.assertEqual(fixture.writes, [])

    def test_untrusted_comment_and_old_head_score_do_not_pass(self):
        fixture = Fixture()
        fixture.reviews = []
        fixture.comments = [
            score("Confidence Score: 5/5 " + OLD[:7]),
            score("Confidence Score: 5/5 " + HEAD[:7], user=fixture.pr["user"]),
        ]
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "Greptile 5/5")

    def test_draft_without_both_reports_stays_open(self):
        for missing in ("ci", "greptile"):
            with self.subTest(missing=missing):
                fixture = Fixture(draft=True)
                fixture.reviews = []
                if missing == "ci":
                    fixture.checks[HEAD] = []
                    fixture.comments = [score("Review", at=REPORT)]
                self.assertEqual(fixture.run(None), 0)
                self.assertEqual(fixture.writes, [])

    def test_later_first_report_starts_draft_clock(self):
        for minutes, passes in [(1439, False), (1440, False), (1441, False), (1441, True)]:
            with self.subTest(minutes=minutes, passes=passes):
                fixture = Fixture(draft=True)
                first_review = NOW - timedelta(minutes=minutes)
                fixture.reviews[0].update(
                    submitted_at=first_review.isoformat(), state="APPROVED" if passes else "COMMENTED"
                )
                self.assertEqual(fixture.run(None), 0)
                if minutes >= 1440 and not passes:
                    self.assert_closed(fixture, "24-hour draft window")
                else:
                    self.assertEqual(fixture.writes, [])

    def test_old_head_checks_start_clock_but_do_not_pass_live_bar(self):
        fixture = Fixture(draft=True)
        fixture.force_pushes = [{"beforeCommit": {"oid": OLD}, "afterCommit": {"oid": HEAD}}]
        fixture.checks.update({
            OLD: [check(sha=OLD), check("Greptile Review", "greptile-apps", sha=OLD)],
            HEAD: [],
        })
        fixture.reviews = []
        self.assertEqual(fixture.run(None), 0)
        self.assert_closed(fixture, "24-hour draft window")

    def test_earliest_completed_ci_and_inline_report_start_clock(self):
        fixture = Fixture(draft=True)
        fixture.checks[HEAD] = [
            check("CI", at=REPORT, conclusion="failure"), check(at=NOW),
        ]
        fixture.reviews = []
        fixture.inline = [score("Review finding")]
        self.assertEqual(fixture.run(None), 0)
        self.assert_closed(fixture, "24-hour draft window")

    def test_retry_reuses_existing_policy_comment(self):
        fixture = Fixture()
        fixture.reviews = []
        self.assertEqual(fixture.run(), 0)
        fixture.pr["state"] = "open"
        fixture.writes.clear()
        self.assertEqual(fixture.run(), 0)
        self.assertEqual([item[0] for item in fixture.writes], ["PATCH"])

    def test_completed_ci_workflow_starts_clock_without_aggregate_job(self):
        for conclusion in ("cancelled", "action_required"):
            with self.subTest(conclusion=conclusion):
                fixture = Fixture(draft=True)
                fixture.checks[HEAD] = []
                fixture.workflows = [
                    dict(status="completed", event="pull_request", head_branch="topic", head_sha=HEAD,
                         head_repository={"id": 7}, pull_requests=[], updated_at=REPORT.isoformat(),
                         conclusion=conclusion)
                ]
                self.assertEqual(fixture.run(None), 0)
                if conclusion == "cancelled":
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
        fixture.threads = [{"isResolved": "false"}]
        with patch("sys.stderr"):
            self.assertEqual(fixture.run(), 1)
        self.assertEqual(fixture.writes, [])

    def test_cap_counts_authors_across_rest_pages(self):
        fixture = Fixture(draft=True)
        request = fixture.request

        def paged(path, method="GET", data=None, **kwargs):
            if path.startswith("/repos/owner/flea/pulls?"):
                if path.endswith("page=1"):
                    return [fixture.pr, pull(1)], {"Link": '<https://api.github.com/next>; rel="next"'}
                self.assertTrue(path.endswith("page=2"))
                return [pull(2), pull(3)], {}
            return request(path, method, data, **kwargs)

        fixture.request = paged
        self.assertEqual(fixture.run("opened"), 0)
        self.assert_closed(fixture, "3 open PRs per person")

    def test_unresolved_thread_on_next_graphql_page_closes_pr(self):
        fixture = Fixture()
        request = fixture.request

        def paged(path, method="GET", data=None, **kwargs):
            payload, headers = request(path, method, data, **kwargs)
            if path == "/graphql":
                threads = payload["data"]["repository"]["pullRequest"]["reviewThreads"]
                if data["variables"]["cursor"] is None:
                    threads["pageInfo"].update(hasNextPage=True, endCursor="next")
                else:
                    self.assertEqual(data["variables"]["cursor"], "next")
                    threads["nodes"] = [{"isResolved": False, "isOutdated": True}]
            return payload, headers

        fixture.request = paged
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "unresolved review threads")

    def test_newer_failed_ci_run_supersedes_success(self):
        fixture = Fixture()
        fixture.checks[HEAD].append(dict(check(conclusion="failure"), id=2))
        self.assertEqual(fixture.run(), 0)
        self.assert_closed(fixture, "CI ci-ok")

    def test_head_change_before_write_aborts_closure(self):
        fixture = Fixture()
        fixture.reviews = []
        request = fixture.request

        def changed(path, method="GET", data=None, **kwargs):
            payload, headers = request(path, method, data, **kwargs)
            if path == "/graphql":
                fixture.pr["head"]["sha"] = OLD
            return payload, headers

        fixture.request = changed
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.writes, [])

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
