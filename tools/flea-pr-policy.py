#!/usr/bin/env python3
"""Enforce Flea's automated CONTRIBUTING.md rules using GitHub's live PR state."""

from datetime import datetime, timedelta, timezone
import json
import os
import re
import sys
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, Request, build_opener


# Sample input: "<!-- greptile_confidence_score:5 -->" or "Confidence Score: 5/5".
GREPTILE_SCORE = re.compile(
    r"Confidence Score:[ \t]*(\d+)/5\b|<!--\s*greptile_confidence_score:\s*(\d+)\s*-->"
)
MAX_OPEN_PRS = 3
DRAFT_HOURS = 24
POLICY = "Policy notice under [CONTRIBUTING.md](https://github.com/thisisgm/flea/blob/main/CONTRIBUTING.md): "
EXEMPT = {"OWNER", "MEMBER", "COLLABORATOR"}
ASSOCIATIONS = EXEMPT | {"CONTRIBUTOR", "FIRST_TIMER", "FIRST_TIME_CONTRIBUTOR", "NONE", "MANNEQUIN"}
CHECK_APPS = {"ci-ok": "github-actions", "CI": "github-actions", "Greptile Review": "greptile-apps"}
NON_REPORT_CONCLUSIONS = (None, "action_required", "skipped", "cancelled", "stale")
THREADS = "reviewThreads(first:100, after:$cursor) { nodes { isResolved }"
COMMITS = "commits(first:100, after:$cursor) { nodes { commit { oid } }"
FORCE_PUSHES = """timelineItems(first:100, after:$cursor, itemTypes:[HEAD_REF_FORCE_PUSHED_EVENT]) {
  nodes { ... on HeadRefForcePushedEvent { beforeCommit { oid } afterCommit { oid } } }"""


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


def exempt(pr, owner):
    association = typed(pr["author_association"], str)
    kind = typed(pr["user"]["type"], str)
    if association not in ASSOCIATIONS or kind not in {"User", "Bot"}:
        raise ValueError("invalid PR author metadata")
    handle = author(pr)
    return handle == owner.lower() or association in EXEMPT or kind == "Bot" or handle.endswith("[bot]")


def optional_text(value):
    return "" if value is None else typed(value, str)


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
            return json.load(response), response.headers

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


def is_greptile(item):
    user = item["user"]
    if user is None:
        return False
    handle = login(user)
    return handle == "greptile-apps[bot]" or (handle == "greptile-apps" and user.get("type") == "Bot")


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


def completed(check):
    status = typed(check["status"], str)
    if status not in {"completed", "in_progress", "queued", "waiting", "requested", "pending"}:
        raise ValueError("invalid check run status")
    return status == "completed"


def greptile_passes(head, reviews, comments):
    verdicts = []
    for review in reviews:
        if not is_greptile(review):
            continue
        state = typed(review["state"], str)
        if state == "PENDING" or sha(review["commit_id"]) != head:
            continue
        score = GREPTILE_SCORE.search(optional_text(review["body"]))
        if score is None and state == "COMMENTED":
            continue
        passes = state in {"APPROVED", "COMMENTED"} and (
            (score[1] or score[2]) == "5" if score else state == "APPROVED"
        )
        verdicts.append((timestamp(review["submitted_at"]), True, number(review["id"]), passes))
    for comment in comments:
        if not is_greptile(comment):
            continue
        body = optional_text(comment["body"])
        score = GREPTILE_SCORE.search(body)
        if score and head[:7] in body:
            at = timestamp(comment.get("updated_at", comment["created_at"]))
            verdicts.append((at, False, number(comment["id"]), (score[1] or score[2]) == "5"))
    # At equal timestamps, use the review tied to GitHub's full commit ID.
    return max(verdicts, default=(None, False, 0, False))[-1]


def missing_requirements(api, pr, checks, reviews, comments):
    head = pr["head"]["sha"]
    ci = max((c for c in checks if c["name"] == "ci-ok"), key=lambda c: number(c["id"]), default=None)
    conclusion = typed(ci["conclusion"], str) if ci is not None and completed(ci) else None
    if conclusion not in {None, "success", "failure", "skipped", "neutral", "cancelled", "timed_out",
                          "action_required", "stale", "startup_failure"}:
        raise ValueError("invalid check run conclusion")
    unresolved = sum(
        not typed(thread["isResolved"], bool)
        for thread in api.pr_nodes(pr, "reviewThreads", THREADS)
    )
    return [label for ok, label in (
        (conclusion == "success", "CI ci-ok"), (greptile_passes(head, reviews, comments), "Greptile 5/5"),
        (unresolved == 0, "unresolved review threads"),
    ) if not ok]


def ci_workflow_reports(api, pr, heads, created):
    # Sample input: a completed CI run with event "pull_request" and matching fork, branch and SHA.
    head = pr["head"]
    if head["repo"] is None:
        return
    source = number(head["repo"]["id"])
    query = urlencode({"branch": typed(head["ref"], str), "event": "pull_request", "status": "completed",
                       "created": ">=" + created.isoformat()})
    for run in api.pages(f"/actions/workflows/ci.yml/runs?{query}", "workflow_runs"):
        if sha(run["head_sha"]) not in heads or run["head_repository"] is None:
            continue
        if number(run["head_repository"]["id"]) != source:
            continue
        if (run["status"], run["event"], run["head_branch"]) != ("completed", "pull_request", head["ref"]):
            raise ValueError("workflow run does not match requested filters")
        if run["conclusion"] in NON_REPORT_CONCLUSIONS:
            continue
        typed(run["conclusion"], str)
        requests = {number(p["number"]) for p in typed(run["pull_requests"], list)}
        at = timestamp(run["updated_at"])
        if at >= created and (not requests or pr["number"] in requests):
            yield at


def draft_clock(api, pr, checks, reviews, comments, deadline):
    pr_number = pr["number"]
    head = pr["head"]["sha"]
    created = timestamp(pr["created_at"])
    heads = {head}
    heads.update(sha(node["commit"]["oid"]) for node in api.pr_nodes(pr, "commits", COMMITS))
    for event in api.pr_nodes(pr, "timelineItems", FORCE_PUSHES):
        for field in ("beforeCommit", "afterCommit"):
            if event[field] is not None:
                heads.add(sha(event[field]["oid"]))

    ci_reports = []
    greptile_reports = []
    for commit in sorted(heads):
        runs = checks if commit == head else check_runs(api, pr_number, commit)
        for check in runs:
            if not completed(check) or check["conclusion"] in NON_REPORT_CONCLUSIONS:
                continue
            at = timestamp(check["completed_at"])
            if at >= created:
                reports = greptile_reports if check["name"] == "Greptile Review" else ci_reports
                reports.append(at)

    greptile_reports.extend(
        timestamp(r["submitted_at"]) for r in reviews
        if is_greptile(r) and typed(r["state"], str) != "PENDING"
    )
    inline = api.pages(f"/pulls/{pr_number}/comments")
    for items in (comments, inline):
        greptile_reports.extend(timestamp(item["created_at"]) for item in items if is_greptile(item))
    if not greptile_reports or min(greptile_reports) > deadline:
        return None
    if not ci_reports or min(ci_reports) > deadline:
        ci_reports.extend(ci_workflow_reports(api, pr, heads, created))
    return max(min(ci_reports), min(greptile_reports)) if ci_reports else None


def same_snapshot(pr, live):
    return (
        live["state"] == "open" and live["draft"] == pr["draft"]
        and live["head"]["sha"] == pr["head"]["sha"]
        and sha(live["base"]["sha"]) == sha(pr["base"]["sha"])
        and author(live) == author(pr)
        and live["author_association"] == pr["author_association"]
        and live["user"]["type"] == pr["user"]["type"]
    )


def close(api, pr, comments, reason):
    pr_number = pr["number"]
    if not same_snapshot(pr, api.pull(pr_number)):
        return
    body = POLICY + reason
    if not any(
        c["user"] is not None and login(c["user"]) == "github-actions[bot]"
        and optional_text(c["body"]) == body
        for c in comments
    ):
        comment, _ = api.request(
            f"{api.root}/issues/{pr_number}/comments", "POST", {"body": body},
        )
        number(comment["id"])
        if not same_snapshot(pr, api.pull(pr_number)):
            return
    closed, _ = api.request(f"{api.root}/pulls/{pr_number}", "PATCH", {"state": "closed"})
    if number(closed["number"]) != pr_number or closed["state"] != "closed":
        raise ValueError("GitHub did not confirm PR closure")
    print(f"Closed PR #{pr_number} under CONTRIBUTING.md")


def reason_to_close(api, pr, action, now, comments):
    pr_number = pr["number"]
    if action in {"opened", "reopened"}:
        handle = author(pr)
        numbers = {number(p["number"]) for p in api.pages("/pulls?state=open") if author(p) == handle}
        excess = sorted(numbers)[MAX_OPEN_PRS:]
        if excess and (action == "reopened" or pr_number in excess):
            return (f"{MAX_OPEN_PRS} open PRs per person. "
                    "Open a new draft PR after one of your other PRs merges or closes.")
    if pr["draft"] != (action == "sweep"):
        return None

    reviews = list(api.pages(f"/pulls/{pr_number}/reviews"))
    checks = list(check_runs(api, pr_number, pr["head"]["sha"]))
    if action == "sweep":
        deadline = now - timedelta(hours=DRAFT_HOURS)
        start = draft_clock(api, pr, checks, reviews, comments, deadline)
        if start is None or start > deadline:
            return None
    missing = missing_requirements(api, pr, checks, reviews, comments)
    if not missing:
        return None
    rule = (f"{DRAFT_HOURS}-hour draft window expired." if action == "sweep"
            else "Open as a Draft PR first and meet the review requirements before marking Ready.")
    return rule + " Outstanding: " + ", ".join(missing) + "."


API_ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError)


def run(api, event, payload, now):
    # Sample input: {"action":"ready_for_review","number":580} from GITHUB_EVENT_PATH.
    try:
        if event == "pull_request_target":
            action = payload["action"]
            if action not in {"opened", "reopened", "ready_for_review"}:
                return 0
            candidates = [number(payload["number"])]
        elif event in {"schedule", "workflow_dispatch"}:
            action = "sweep"
            candidates = [
                number(pr["number"]) for pr in api.pages("/pulls?state=open")
                if typed(pr["draft"], bool) and not exempt(pr, api.owner)
            ]
        else:
            raise ValueError("unexpected workflow event")
    except API_ERRORS as error:
        print(f"Cannot enumerate PRs: {error!a}", file=sys.stderr)
        return 1

    failed = False
    for pr_number in candidates:
        try:
            pr = api.pull(pr_number)
            if pr["state"] != "open" or exempt(pr, api.owner):
                continue
            comments = list(api.pages(f"/issues/{pr_number}/comments"))
            reason = reason_to_close(api, pr, action, now, comments)
            if reason:
                close(api, pr, comments, reason)
        except API_ERRORS as error:
            print(f"Could not enforce policy for PR #{pr_number}: {error!a}", file=sys.stderr)
            failed = True
    return int(failed)


def main():
    try:
        api = GitHub(os.environ["POLICY_REPOSITORY"], os.environ["POLICY_TOKEN"])
        with open(os.environ["POLICY_EVENT_PATH"], encoding="utf-8") as event:
            payload = json.load(event)
        return run(api, os.environ["POLICY_EVENT_NAME"], payload, datetime.now(timezone.utc))
    except API_ERRORS as error:
        print(f"Cannot start PR policy: {error!a}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
