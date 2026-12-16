"""GitHub API transport and field validation for the PR policy."""

from datetime import datetime
import json
import re
from urllib.request import HTTPRedirectHandler, Request, build_opener


CHECK_APPS = {"ci-ok": "github-actions", "CI": "github-actions", "Greptile Review": "greptile-apps"}
# Sample input: {"isResolved":false,"comments":{"nodes":[{"createdAt":"2026-12-10T20:00:04Z"}]}}.
THREADS = "reviewThreads(first:100, after:$cursor) { nodes { isResolved comments(first:1) { nodes { createdAt } } }"
COMMITS = "commits(first:100, after:$cursor) { nodes { commit { oid } }"
# Sample input: {"__typename":"LabeledEvent","createdAt":"2026-12-10T21:30:00Z","label":{"name":"policy:ready-passed"}}.
TIMELINE = """timelineItems(first:100, after:$cursor, itemTypes:[READY_FOR_REVIEW_EVENT, REOPENED_EVENT, HEAD_REF_FORCE_PUSHED_EVENT, LABELED_EVENT]) {
  nodes { __typename ... on ReadyForReviewEvent { createdAt } ... on ReopenedEvent { createdAt }
    ... on HeadRefForcePushedEvent { beforeCommit { oid } afterCommit { oid } }
    ... on LabeledEvent { createdAt label { name } } }"""


def typed(value, kind):
    if type(value) is not kind:
        raise ValueError(f"expected {kind.__name__}")
    return value


def number(value):
    if typed(value, int) < 1:
        raise ValueError("expected positive GitHub ID")
    return value


# Sample input: "63625e6243a2e225e12776b77a69ca40d1506b8e".
def sha(value):
    if not re.fullmatch(r"[0-9a-f]{40}", typed(value, str)):
        raise ValueError("invalid commit SHA")
    return value


# Sample input: "2026-12-09T18:30:00Z".
def timestamp(value):
    parsed = datetime.fromisoformat(typed(value, str))
    if parsed.utcoffset() is None:
        raise ValueError("timestamp lacks time zone")
    return parsed


def login(user):
    handle = typed(user["login"], str)
    if not handle:
        raise ValueError("missing GitHub login")
    return handle.lower()


def author(pr):
    return login(pr["user"])


def optional_text(value):
    return "" if value is None else typed(value, str)


def completed(check):
    status = typed(check["status"], str)
    if status not in {"completed", "in_progress", "queued", "waiting", "requested", "pending"}:
        raise ValueError("invalid check run status")
    return status == "completed"


def check_runs(api, pr_number, head):
    # Sample input: {"name":"ci-ok","app":{"slug":"github-actions"},"head_sha":"..."}.
    for check in api.pages(f"/commits/{sha(head)}/check-runs?filter=all", "check_runs"):
        name = typed(check["name"], str)
        if name not in CHECK_APPS:
            continue
        if typed(check["app"]["slug"], str) != CHECK_APPS[name]:
            continue
        if sha(check["head_sha"]) != head:
            raise ValueError("check run head does not match requested SHA")
        requests = {number(p["number"]) for p in typed(check["pull_requests"], list)}
        if not requests or pr_number in requests:
            yield check


# Sample input: {"__typename":"ReadyForReviewEvent","createdAt":"2026-12-10T21:29:59Z"}.
def timeline_info(api, pr):
    ready, reopened, force_pushes, labeled = [], [], [], []
    for event in api.pr_nodes(pr, "timelineItems", TIMELINE):
        kind = typed(event["__typename"], str)
        if kind == "ReadyForReviewEvent":
            ready.append(timestamp(event["createdAt"]))
        elif kind == "ReopenedEvent":
            reopened.append(timestamp(event["createdAt"]))
        elif kind == "HeadRefForcePushedEvent":
            force_pushes.append(event)
        elif kind == "LabeledEvent":
            labeled.append((timestamp(event["createdAt"]), typed(event["label"]["name"], str)))
        else:
            raise ValueError("unexpected timeline event")
    return ready, reopened, force_pushes, labeled


# Sample input: {"isResolved":false,"comments":{"nodes":[{"createdAt":"2026-12-10T20:00:04Z"}]}}.
def thread_created_at(thread):
    comments = typed(thread["comments"]["nodes"], list)
    return timestamp(comments[0]["createdAt"]) if comments else None


def same_snapshot(pr, live):
    return (
        live["state"] == "open" and live["draft"] == pr["draft"]
        and live["head"]["sha"] == pr["head"]["sha"]
        and sha(live["base"]["sha"]) == sha(pr["base"]["sha"])
        and author(live) == author(pr)
        and live["author_association"] == pr["author_association"]
        and live["user"]["type"] == pr["user"]["type"]
    )


def last_opened_at(api, item, opened_cache):
    pr_number = number(item["number"])
    updated = timestamp(item["updated_at"])
    cached = opened_cache.get(pr_number)
    if cached is not None and cached[0] == updated:
        return cached[1]
    created = timestamp(item["created_at"])
    _, reopened, _, _ = timeline_info(api, item)
    opened = max([created, *reopened])
    opened_cache[pr_number] = (updated, opened)
    return opened


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, request, fp, code, message, headers, newurl):
        return None


class GitHub:
    def __init__(self, repo, token):
        if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9_.-]+", repo) or not token:
            raise ValueError("invalid GitHub repository or absent API token")
        self.owner, self.name = repo.split("/")
        self.root = f"/repos/{repo}"
        self.opener = build_opener(NoRedirect())
        self.headers = {
            "Accept": "application/vnd.github+json", "Authorization": f"Bearer {token}",
            "Content-Type": "application/json", "X-GitHub-Api-Version": "2022-11-28",
        }

    # Sample input: GET /repos/thisisgm/flea/pulls/580 returns a JSON object.
    def request(self, path, method="GET", data=None):
        body = None if data is None else json.dumps(data).encode("utf-8")
        request = Request("https://api.github.com" + path, body, self.headers, method=method)
        with self.opener.open(request, timeout=20) as response:
            raw = response.read()
            return (json.loads(raw) if raw else None), response.headers

    # Sample input: [{"number":580,...}] or {"check_runs":[...]} and Link: <...>; rel="next".
    def pages(self, path, key=None):
        separator = "&" if "?" in path else "?"
        page = 1
        while True:
            payload, headers = self.request(f"{self.root}{path}{separator}per_page=100&page={page}")
            yield from typed(payload if key is None else payload[key], list)
            if 'rel="next"' not in headers.get("Link", ""):
                return
            page += 1

    # Sample input: {"nodes":[{"isResolved":false}],"pageInfo":{"hasNextPage":false,"endCursor":null}}.
    def pr_nodes(self, pr, field, selection):
        query = (
            "query($owner:String!, $name:String!, $number:Int!, $cursor:String) {"
            " repository(owner:$owner,name:$name) { pullRequest(number:$number) {"
            " headRefOid state isDraft " + selection + " pageInfo { hasNextPage endCursor } } } } }"
        )
        variables = {"owner": self.owner, "name": self.name, "number": pr["number"], "cursor": None}
        seen = set()
        while True:
            payload, _ = self.request("/graphql", "POST", {"query": query, "variables": variables})
            if payload.get("errors"):
                raise ValueError("GraphQL returned errors")
            live = payload["data"]["repository"]["pullRequest"]
            if (sha(live["headRefOid"]), live["state"], typed(live["isDraft"], bool)) != (
                pr["head"]["sha"], "OPEN", pr["draft"]
            ):
                raise ValueError("PR changed during GraphQL read")
            connection = live[field]
            yield from typed(connection["nodes"], list)
            page = connection["pageInfo"]
            if not typed(page["hasNextPage"], bool):
                return
            cursor = typed(page["endCursor"], str)
            if not cursor or cursor in seen:
                raise ValueError("invalid pagination cursor")
            seen.add(cursor)
            variables["cursor"] = cursor

    def pull(self, pr_number):
        pr, _ = self.request(f"{self.root}/pulls/{number(pr_number)}")
        if number(pr["number"]) != pr_number or pr["state"] not in {"open", "closed"}:
            raise ValueError("invalid pull request")
        typed(pr["draft"], bool)
        sha(pr["head"]["sha"])
        return pr
