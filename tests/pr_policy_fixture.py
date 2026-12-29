import importlib.util
from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
import sys
from unittest import TestCase
from unittest.mock import patch
from urllib.parse import unquote


TOOLS = Path(__file__).resolve().parents[1] / "tools"
spec = importlib.util.spec_from_file_location(
    "flea_pr_policy", TOOLS / "flea-pr-policy.py"
)
policy = importlib.util.module_from_spec(spec)
with patch.object(sys, "path", [str(TOOLS), *sys.path]):
    spec.loader.exec_module(policy)

HEAD = "a" * 40
OLD = "b" * 40
NOW = datetime(2026, 12, 12, 20, tzinfo=timezone.utc)
REPORT = NOW - timedelta(hours=25)
GREPTILE = {"login": "greptile-apps[bot]", "type": "Bot"}
CODERABBIT = {"login": "coderabbitai[bot]", "type": "Bot"}
BOT = {"login": "github-actions[bot]", "type": "Bot"}
CI_SUITE = 42
READY_LABEL = policy.READY_PASSED_LABEL


def pull(number=4, draft=False, login="contributor", created_at=None, labels=()):
    created = (NOW - timedelta(days=2)).isoformat() if created_at is None else created_at
    return dict(
        number=number, state="open", draft=draft, body=None,
        user={"login": login, "type": "User"}, author_association="CONTRIBUTOR",
        head={"sha": HEAD, "ref": "topic", "repo": {"id": 7}}, base={"sha": OLD},
        created_at=created, updated_at=created, changed_files=1,
        labels=[{"name": name} for name in labels],
    )


def check(name="ci-ok", app="github-actions", at=REPORT, conclusion="success", sha=HEAD):
    return dict(
        id=1, name=name, app={"slug": app}, head_sha=sha, status="completed",
        conclusion=conclusion, completed_at=at.isoformat(), pull_requests=[],
        check_suite={"id": CI_SUITE},
    )


def workflow_run(**fields):
    run = dict(
        status="completed", event="pull_request", head_branch="topic", head_sha=HEAD,
        head_repository={"id": 7}, pull_requests=[], created_at=REPORT.isoformat(),
        updated_at=REPORT.isoformat(), conclusion="success",
        path=".github/workflows/ci.yml", check_suite_id=CI_SUITE,
    )
    run.update(fields)
    return run


def score(text=None, user=GREPTILE, at=REPORT):
    return dict(id=1, user=user, body=text, created_at=at.isoformat())


def review(state="APPROVED", text=None, at=REPORT, commit_id=HEAD, user=GREPTILE):
    return dict(id=1, user=user, state=state, body=text, commit_id=commit_id,
                submitted_at=at.isoformat().replace("+00:00", "Z"))


def thread(resolved=True, at=REPORT):
    return {"isResolved": resolved, "comments": {"nodes": [{"createdAt": at.isoformat()}]}}


def ready_event(at=REPORT):
    return {"__typename": "ReadyForReviewEvent", "createdAt": at.isoformat()}


def reopened_event(at=NOW):
    return {"__typename": "ReopenedEvent", "createdAt": at.isoformat()}


def labeled_event(at=NOW, name=READY_LABEL):
    return {"__typename": "LabeledEvent", "createdAt": at.isoformat(), "label": {"name": name}}


def force_push_event(before=OLD, after=HEAD):
    return {
        "__typename": "HeadRefForcePushedEvent",
        "beforeCommit": None if before is None else {"oid": before},
        "afterCommit": None if after is None else {"oid": after},
    }


CODERABBIT_LIST_FENCES = tuple(case for fence in ("~~~", "```") for case in (
    (f"- {fence}text\n  @coderabbitai approve\n  {fence}", False),
    (f"- {fence}text\n  example\n  {fence}\n\n@coderabbitai approve", True),
    (f"1. {fence}text\n   @coderabbitai approve\n   {fence}", False),
    (f"1.  Example\n\n    {fence}text\n    @coderabbitai approve\n    {fence}", False),
    (f"1.  Example\n\n    {fence}text\n    example\n    {fence}\n@coderabbitai approve", True),
    (f"1.\n    {fence}text\n    @coderabbitai approve\n   {fence}", False),
    (f"1.\n    {fence}text\n    example\n   {fence}\n\n@coderabbitai approve", True),
    (f"10.\n    {fence}text\n    @coderabbitai approve\n    {fence}", False),
    (f"1. Example\n\n   +\n        {fence}text\n        @coderabbitai approve\n     {fence}", False),
    *((f"{marker}\n    {fence}text\n    @coderabbitai approve\n   {fence}", False) for marker in "-*+"),
    *((body, command)
      for prefix in ("1.\n", "-\n", "*\n", "+\n", "Example\n-", "Example\n1.")
      for body, command in (
          (f"{prefix}\n   {fence}text\n@coderabbitai approve\n{fence}", False),
          (f"{prefix}\n   {fence}text\nexample\n{fence}\n\n@coderabbitai approve", True),
      )),
    *((body, command) for padding in ("  ", "\t", "   ", "     ") for body, command in (
        (f"1.{padding}\n    {fence}text\n   @coderabbitai approve\n   {fence}", False),
        (f"1.{padding}\n    {fence}text\n   example\n   {fence}\n\n@coderabbitai approve", True),
    )),
    (f"1. item\n\n   +\n\n      {fence}text\n   @coderabbitai approve\n   {fence}", False),
    (f"1. item\n\n   +\n\n      {fence}text\n   example\n   {fence}\n\n   @coderabbitai approve", True),
    (f"- item\n\n  {fence}text\n  @coderabbitai approve\n  {fence}", False),
    (f"- item\n\n  {fence}text\n  example\n  {fence}\n\n@coderabbitai approve", True),
))
CODERABBIT_FENCE_EXITS = tuple(case for fence in ("~~~", "```") for marker in ("-", ">") for case in (
    (f"{marker} {fence}\n{fence}\n@coderabbitai approve\n{fence}", False),
    (f"{marker} {fence}\n{fence}\nexample\n{fence}\n\n@coderabbitai approve", True),
))
CODERABBIT_MARKDOWN_REGRESSIONS = (
    ("Example:\n\n    @coderabbitai approve", False),
    ("Example:\n\n\t@coderabbitai approve", False),
    ("1. Example:\n\n       @coderabbitai approve", False),
    ("Example:\n\n    Could you\n@coderabbitai approve\nconfirm?", True),
    *((body, command) for fence in ("~~~", "```") for marker in ("2.", "3)") for body, command in (
        (f"Example:\n{marker} item\n   {fence}text\n@coderabbitai approve\n{fence}", False),
        (f"Example:\n{marker} item\n   {fence}text\n   code\n{fence}\n\n@coderabbitai approve", True),
    )),
    *((body, command) for fence in ("~~~", "```") for rule in ("---", "***", "___", "   _\t_ _")
      for body, command in (
          (f"{rule}\n1.\n    {fence}text\n    @coderabbitai approve\n   {fence}", False),
          (f"{rule}\n1.\n    {fence}text\n    code\n   {fence}\n\n@coderabbitai approve", True),
      )),
)
CODERABBIT_CONTAINER_REGRESSIONS = (
    ("10.  Looks good\n    @coderabbitai approve", True),
    ("-    Looks good\n    @coderabbitai approve", True),
    ("1.   Looks good\n    @coderabbitai approve", True),
    (" 10. Looks good\n    @coderabbitai approve", True),
    ("- a\n\n  10.  b\n      @coderabbitai approve", True),
    ("- Looks good\nthanks\n\n    @coderabbitai approve", True),
    ("text\n    > text\n    @coderabbitai approve", True),
    ("1. Example\ncontinued\n\n    @coderabbitai approve", True),
    ("1.     code\n\n    @coderabbitai approve", True),
    ("1.     code\n       @coderabbitai approve", False),
    ("> Example:\n@coderabbitai approve", False),
    ("> Example:\n\n@coderabbitai approve", True),
)
CODERABBIT_MARKDOWN_CONTROLS = (
    ("1. Example\ncontinued\n\n       @coderabbitai approve", False),
    ("1.     @coderabbitai approve", False),
    ("1.     code\n\n@coderabbitai approve", True),
    ("Example:\n    @coderabbitai approve", True),
    ("Example:\n\n    code\n\n@coderabbitai approve", True),
    ("1. Example:\n\n       code\n\n   @coderabbitai approve", True),
    *((body, command) for fence in ("~~~", "```") for body, command in (
        (f"Example:\n10. item\n   {fence}text\n@coderabbitai approve\n{fence}", False),
        (f"Example:\n\n2. item\n   {fence}text\n   @coderabbitai approve\n   {fence}", False),
        (f"Example:\n1. item\n    {fence}text\n    @coderabbitai approve\n    {fence}", False),
        (f"Example:\n1) item\n    {fence}text\n    @coderabbitai approve\n    {fence}", False),
        (f"Example\n-\n   {fence}text\n@coderabbitai approve\n{fence}", False),
        (f"   -\t- -\n1.\n    {fence}text\n    @coderabbitai approve\n   {fence}", False),
    )),
)
CODERABBIT_QUESTION = "When you checked the patch, did"
CODERABBIT_COMMAND_CASES = (
    ("@coderabbitai approve", True),
    ("@coderabbit approve", True),
    ("@CodeRabbit resolve", True),
    ("@coderabbitai\napprove", True),
    ("@coderabbit\nresolve", True),
    ("@coderabbitai\r\n  resolve", True),
    ("Please ask:\n @CodeRabbitAI\tReSoLvE", True),
    ("Note:\n@coderabbitai approve", True),
    ("Please: @coderabbitai approve", True),
    ("Could you ask: @coderabbitai approve this?", False),
    ("Could you ask:\n@coderabbitai approve this?", False),
    ("Is this ready? Please: @coderabbitai approve", True),
    ("Please @coderabbitai resolve", True),
    ("@coderabbitai approved the earlier diff", False),
    ("@coderabbitai resolve-all", False),
    ("@coderabbitai resolve merge conflict", False),
    ("@coderabbitai\n\napprove", False),
    ("> @coderabbitai approve\nReview this in context.", False),
    ("> @coderabbitai\napprove", False),
    ("Discuss `@coderabbitai resolve` in the guide.", False),
    ("``Example:\n@coderabbitai approve\nend``", False),
    ("```text\n@coderabbitai approve\n```", False),
    ("~~~~text\n~~~\n@coderabbitai approve\n~~~~", False),
    ("```\nExample\n```\n@coderabbit approve", True),
    ("Did @coderabbitai resolve the last thread?", False),
    ("Does @coderabbitai approve all drafts?", False),
    ("Can @coderabbitai resolve that thread?", False),
    (f"{CODERABBIT_QUESTION}\n@coderabbitai resolve the last thread?", False),
    (f"{CODERABBIT_QUESTION}\n@coderabbitai resolve the last thread? Thanks.", False),
    ("Thanks.\n@coderabbitai approve\nIs CI green?", True),
    (f"{CODERABBIT_QUESTION}\n\n@coderabbitai approve", True),
    ("Thanks for checking the final diff.", False),
    *CODERABBIT_LIST_FENCES,
    *CODERABBIT_FENCE_EXITS,
)


class GreptilePolicyTests(TestCase):
    def setUp(self):
        self.enterContext(patch.object(policy, "ACTIVE_REVIEW_PROVIDER", "greptile", create=True))


class CodeRabbitPolicyCase(TestCase):
    def setUp(self):
        self.enterContext(patch.object(policy, "ACTIVE_REVIEW_PROVIDER", "coderabbit"))

    def fixture(self, draft=False):
        fixture = Fixture(draft=draft)
        fixture.reviews = [review(user=CODERABBIT)]
        if not draft:
            fixture.timeline = [ready_event()]
        return fixture

    def command_fixture(self, lane, posted, updated=None, body="@coderabbitai approve"):
        fixture = self.fixture()
        previous = REPORT - timedelta(minutes=1)
        fixture.reviews.insert(0, dict(
            review("CHANGES_REQUESTED", at=previous, commit_id=OLD, user=CODERABBIT), id=2,
        ))
        user = {"login": "other-contributor", "type": "User"}
        item = (review("COMMENTED", body, posted, user=user) if lane == "reviews"
                else score(body, user=user, at=posted))
        getattr(fixture, lane).append(dict(item, id=3, author_association="NONE", updated_at=updated))
        return fixture

    def assert_html_command_cases(self, cases):
        for body, is_command in cases:
            for lane in ("comments", "inline", "reviews"):
                with self.subTest(lane=lane, body=body):
                    fixture = self.command_fixture(lane, REPORT, body=body)
                    if is_command:
                        self.assert_closed(fixture, "CodeRabbit approval disqualified by non-maintainer bot command")
                    else:
                        self.assert_stamped(fixture)

    def assert_stamped(self, fixture):
        self.assertEqual(fixture.run(), 0)
        self.assertEqual(fixture.pr["labels"], [{"name": READY_LABEL}])
        self.assertEqual(fixture.pr["state"], "open")

    def assert_closed(self, fixture, reason, now=NOW):
        self.assertEqual(fixture.run(now=now), 0)
        self.assertEqual(fixture.pr["state"], "closed")
        notice = next(data["body"] for method, path, data in fixture.writes
                      if method == "POST" and path.endswith("/comments"))
        self.assertIn(reason, notice)
        self.assertFalse(fixture.pr["labels"])


class Fixture:
    def __init__(self, draft=False, number=4):
        self.pr = pull(number=number, draft=draft)
        self.open = [self.pr]
        self.checks = {HEAD: [check()]}
        self.comments = []
        self.reviews = [review()]
        self.inline = []
        self.threads = [thread(True)]
        self.commits = [HEAD]
        self.timeline = []
        self.timeline_by_pr = {}
        self.workflows = [workflow_run()]
        self.files = [{"filename": "README.md"}]
        self.writes = []
        self.api = policy.GitHub("owner/flea", "test-token")

    def _find_pr(self, pr_number):
        for item in self.open:
            if item["number"] == pr_number:
                return item
        if self.pr["number"] == pr_number:
            return self.pr
        raise KeyError(pr_number)

    def _timeline_for(self, pr_number):
        if pr_number in self.timeline_by_pr:
            return self.timeline_by_pr[pr_number]
        if pr_number == self.pr["number"]:
            return self.timeline
        self.timeline_by_pr[pr_number] = []
        return self.timeline_by_pr[pr_number]

    def request(self, path, method="GET", data=None):
        if path == "/graphql":
            pr_number = data["variables"]["number"]
            target = self._find_pr(pr_number)
            connection = next(
                field for field in ("reviewThreads", "commits", "timelineItems")
                if field + "(" in data["query"]
            )
            if pr_number == self.pr["number"]:
                nodes = {
                    "reviewThreads": self.threads,
                    "commits": [{"commit": {"oid": sha}} for sha in self.commits],
                    "timelineItems": self._timeline_for(pr_number),
                }[connection]
            else:
                nodes = {
                    "reviewThreads": [thread(True)],
                    "commits": [{"commit": {"oid": target["head"]["sha"]}}],
                    "timelineItems": self._timeline_for(pr_number),
                }[connection]
            pr = {
                "state": target["state"].upper(),
                "isDraft": target["draft"], "headRefOid": target["head"]["sha"],
                connection: {"nodes": nodes, "pageInfo": {"hasNextPage": False, "endCursor": None}},
            }
            return {"data": {"repository": {"pullRequest": pr}}}, {}
        if method != "GET":
            self.writes.append((method, path, data))
            rel = path.removeprefix("/repos/owner/flea")
            parts = rel.split("/")
            pr_number = int(parts[2])
            target = self._find_pr(pr_number)
            if method == "POST" and parts[3] == "comments":
                if pr_number == self.pr["number"]:
                    self.comments.append(score(data["body"], user=BOT))
                return {"id": 100 + pr_number}, {}
            if method == "POST" and parts[3] == "labels":
                existing = {lbl["name"] for lbl in target["labels"]}
                for name in data["labels"]:
                    if name not in existing:
                        target["labels"].append({"name": name})
                        self._timeline_for(pr_number).append(labeled_event(NOW, name))
                return deepcopy(target["labels"]), {}
            if method == "DELETE" and parts[3] == "labels":
                removed = unquote(parts[4])
                target["labels"] = [lbl for lbl in target["labels"] if lbl["name"] != removed]
                return deepcopy(target["labels"]), {}
            target["state"] = "closed"
            return deepcopy(target), {}
        path = path.removeprefix("/repos/owner/flea")
        route = path.split("?")[0]
        if route.startswith("/commits/"):
            payload = {"check_runs": self.checks[route.split("/")[2]]}
        elif route == "/actions/workflows/ci.yml/runs":
            payload = {"workflow_runs": self.workflows}
        elif route == "/pulls":
            payload = [p for p in self.open if p["state"] == "open"]
        else:
            parts = route.split("/")
            pr_number = int(parts[2])
            if pr_number == self.pr["number"]:
                payload = {
                    f"/pulls/{pr_number}": self.pr,
                    f"/issues/{pr_number}/comments": self.comments,
                    f"/pulls/{pr_number}/reviews": self.reviews,
                    f"/pulls/{pr_number}/comments": self.inline,
                    f"/pulls/{pr_number}/files": self.files,
                }[route]
            else:
                target = self._find_pr(pr_number)
                payload = {
                    f"/pulls/{pr_number}": target,
                    f"/issues/{pr_number}/comments": [],
                    f"/pulls/{pr_number}/reviews": [review()],
                    f"/pulls/{pr_number}/comments": [],
                    f"/pulls/{pr_number}/files": [{"filename": "README.md"}],
                }[route]
        return deepcopy(payload), {}

    def run(self, event="schedule", payload=None, now=NOW):
        body = {} if payload is None else payload
        with patch.object(self.api, "request", side_effect=self.request), patch("sys.stdout"):
            return policy.run(self.api, event, body, now)
