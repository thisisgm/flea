import importlib.util
from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
import sys
from unittest.mock import patch


TOOLS = Path(__file__).resolve().parents[1] / "tools"
spec = importlib.util.spec_from_file_location(
    "flea_pr_policy", TOOLS / "flea-pr-policy.py"
)
policy = importlib.util.module_from_spec(spec)
with patch.object(sys, "path", [str(TOOLS), *sys.path]):
    spec.loader.exec_module(policy)

HEAD = "a" * 40
OLD = "b" * 40
NOW = datetime(2026, 12, 9, 20, tzinfo=timezone.utc)
REPORT = NOW - timedelta(hours=25)
GREPTILE = {"login": "greptile-apps[bot]", "type": "Bot"}
BOT = {"login": "github-actions[bot]", "type": "Bot"}
CI_SUITE = 42


def pull(number=4, draft=False, login="contributor"):
    return dict(
        number=number, state="open", draft=draft, body=None,
        user={"login": login, "type": "User"}, author_association="CONTRIBUTOR",
        head={"sha": HEAD, "ref": "topic", "repo": {"id": 7}}, base={"sha": OLD},
        created_at=(NOW - timedelta(days=3)).isoformat(), changed_files=1,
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
        head_repository={"id": 7}, pull_requests=[], updated_at=REPORT.isoformat(),
        conclusion="success", path=".github/workflows/ci.yml", check_suite_id=CI_SUITE,
    )
    run.update(fields)
    return run


def score(text=None, user=GREPTILE, at=REPORT):
    return dict(id=1, user=user, body=text, created_at=at.isoformat())


def review(state="APPROVED", text=None, at=REPORT):
    return dict(id=1, user=GREPTILE, state=state, body=text, commit_id=HEAD,
                submitted_at=at.isoformat().replace("+00:00", "Z"))


class Fixture:
    def __init__(self, draft=False, number=4):
        self.pr = pull(number=number, draft=draft)
        self.open = [self.pr]
        self.checks = {HEAD: [check()]}
        self.comments = []
        self.reviews = [review()]
        self.inline = []
        self.threads = [{"isResolved": True}]
        self.commits = [HEAD]
        self.force_pushes = []
        self.workflows = [workflow_run()]
        self.files = [{"filename": "README.md"}]
        self.writes = []
        self.api = policy.GitHub("owner/flea", "test-token")

    def request(self, path, method="GET", data=None):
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
        elif route == "/actions/workflows/ci.yml/runs":
            payload = {"workflow_runs": self.workflows}
        else:
            number = self.pr["number"]
            payload = {
                "/pulls": self.open, f"/pulls/{number}": self.pr, f"/issues/{number}/comments": self.comments,
                f"/pulls/{number}/reviews": self.reviews, f"/pulls/{number}/comments": self.inline,
                f"/pulls/{number}/files": self.files,
            }[route]
        return deepcopy(payload), {}

    def run(self, action="ready_for_review"):
        event = "schedule" if action is None else "pull_request_target"
        payload = {} if action is None else {"action": action, "number": self.pr["number"]}
        with patch.object(self.api, "request", side_effect=self.request), patch("sys.stdout"):
            return policy.run(self.api, event, payload, NOW)
