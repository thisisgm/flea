#!/usr/bin/env python3
"""Enforce Flea's automated CONTRIBUTING.md rules using GitHub's live PR state."""

from datetime import datetime, timedelta, timezone
import json
import os
import re
import sys
from urllib.parse import urlencode

from flea_pr_policy_github import GitHub, number, sha, timestamp, typed


# Sample input: "<!-- greptile_confidence_score:5 -->" or "Confidence Score: 5/5".
GREPTILE_SCORE = re.compile(
    r"Confidence Score:[ \t]*(\d+)/5\b|<!--\s*greptile_confidence_score:\s*(\d+)\s*-->"
)
MAX_OPEN_PRS = 3
DRAFT_HOURS = 24
READY_SWEEP_SINCE = datetime(2026, 12, 10, 0, 0, tzinfo=timezone.utc)
POLICY = "Policy notice under [CONTRIBUTING.md](https://github.com/thisisgm/flea/blob/main/CONTRIBUTING.md): "
EXEMPT = {"OWNER", "MEMBER", "COLLABORATOR"}
ASSOCIATIONS = EXEMPT | {"CONTRIBUTOR", "FIRST_TIMER", "FIRST_TIME_CONTRIBUTOR", "NONE", "MANNEQUIN"}
CHECK_APPS = {"ci-ok": "github-actions", "CI": "github-actions", "Greptile Review": "greptile-apps"}
CI_WORKFLOW = ".github/workflows/ci.yml"
# Only pull_request runs ci.yml as PR CI for the head SHA.
CI_EVENTS = {"pull_request"}
WORKFLOW_DIR = ".github/workflows"
MAX_LISTED_FILES = 3000
NON_REPORT_CONCLUSIONS = (None, "action_required", "skipped", "cancelled", "stale")
THREADS = "reviewThreads(first:100, after:$cursor) { nodes { isResolved }"
COMMITS = "commits(first:100, after:$cursor) { nodes { commit { oid } }"
FORCE_PUSHES = """timelineItems(first:100, after:$cursor, itemTypes:[HEAD_REF_FORCE_PUSHED_EVENT]) {
  nodes { ... on HeadRefForcePushedEvent { beforeCommit { oid } afterCommit { oid } } }"""


class PolicyError(ValueError):
    """The policy cannot safely act on the current PR."""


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


def workflow_safety_issue(api, pr):
    expected = typed(pr["changed_files"], int)
    if expected > MAX_LISTED_FILES:
        return "PR exceeds 3,000 changed files so workflow safety cannot be verified"
    count = 0
    for entry in api.pages(f"/pulls/{pr['number']}/files"):
        count += 1
        filenames = (typed(entry["filename"], str), optional_text(entry.get("previous_filename")))
        # pull_request runs ci.yml from the PR merge commit, where edited workflows could fabricate ci-ok.
        if any(name == WORKFLOW_DIR or name.startswith(WORKFLOW_DIR + "/") for name in filenames):
            return "workflow changes cannot self-verify CI (remove .github/workflows edits)"
    if count != expected:
        raise PolicyError("PR file list does not match changed_files")
    return None


def missing_ci_requirement(api, pr):
    workflow_issue = workflow_safety_issue(api, pr)
    if workflow_issue:
        return workflow_issue
    head = pr["head"]["sha"]
    candidates = [check for check in check_runs(api, pr["number"], head) if check["name"] == "ci-ok"]
    if not candidates:
        return "CI ci-ok"
    query = urlencode({"head_sha": sha(head)})
    suites = {
        number(run["check_suite_id"])
        for run in api.pages(f"/actions/workflows/ci.yml/runs?{query}", "workflow_runs")
        if typed(run["path"], str) == CI_WORKFLOW and typed(run["event"], str) in CI_EVENTS
        and sha(run["head_sha"]) == head
    }
    trusted = (check for check in candidates if number(check["check_suite"]["id"]) in suites)
    ci = max(trusted, key=lambda c: number(c["id"]), default=None)
    conclusion = typed(ci["conclusion"], str) if ci is not None and completed(ci) else None
    if conclusion not in {None, "success", "failure", "skipped", "neutral", "cancelled", "timed_out",
                          "action_required", "stale", "startup_failure"}:
        raise ValueError("invalid check run conclusion")
    return None if conclusion == "success" else "CI ci-ok"


def missing_requirements(api, pr):
    pr_number = pr["number"]
    ci_issue = missing_ci_requirement(api, pr)
    reviews = list(api.pages(f"/pulls/{pr_number}/reviews"))
    comments = list(api.pages(f"/issues/{pr_number}/comments"))
    unresolved = sum(
        not typed(thread["isResolved"], bool)
        for thread in api.pr_nodes(pr, "reviewThreads", THREADS)
    )
    missing = []
    if ci_issue:
        missing.append(ci_issue)
    if not greptile_passes(pr["head"]["sha"], reviews, comments):
        missing.append("Greptile 5/5")
    if unresolved:
        missing.append("unresolved review threads")
    return missing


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


def draft_clock(api, pr, deadline):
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
        for check in check_runs(api, pr_number, commit):
            if not completed(check) or check["conclusion"] in NON_REPORT_CONCLUSIONS:
                continue
            at = timestamp(check["completed_at"])
            if at >= created:
                reports = greptile_reports if check["name"] == "Greptile Review" else ci_reports
                reports.append(at)

    greptile_reports.extend(
        timestamp(r["submitted_at"]) for r in api.pages(f"/pulls/{pr_number}/reviews")
        if is_greptile(r) and typed(r["state"], str) != "PENDING"
    )
    for path in (f"/issues/{pr_number}/comments", f"/pulls/{pr_number}/comments"):
        greptile_reports.extend(
            timestamp(item["created_at"]) for item in api.pages(path) if is_greptile(item)
        )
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


def close(api, pr, reason):
    pr_number = pr["number"]
    comments = list(api.pages(f"/issues/{pr_number}/comments"))
    if not same_snapshot(pr, api.pull(pr_number)):
        raise PolicyError("PR changed before policy notice")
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
        raise PolicyError("PR changed before closure")
    closed, _ = api.request(f"{api.root}/pulls/{pr_number}", "PATCH", {"state": "closed"})
    if number(closed["number"]) != pr_number or closed["state"] != "closed":
        raise ValueError("GitHub did not confirm PR closure")
    print(f"Closed PR #{pr_number} under CONTRIBUTING.md")


def reason_to_close(api, pr, action, now):
    pr_number = pr["number"]
    if action in {"opened", "reopened", "sweep"}:
        handle = author(pr)
        numbers = {number(p["number"]) for p in api.pages("/pulls?state=open") if author(p) == handle}
        excess = sorted(numbers)[MAX_OPEN_PRS:]
        if excess and (action == "reopened" or pr_number in excess):
            return (f"{MAX_OPEN_PRS} open PRs per person. "
                    "Open a new draft PR after one of your other PRs merges or closes.")
    is_draft = typed(pr["draft"], bool)
    if action != "sweep" and is_draft:
        return None
    if action == "sweep":
        if is_draft:
            deadline = now - timedelta(hours=DRAFT_HOURS)
            start = draft_clock(api, pr, deadline)
            if start is None or start > deadline:
                return None
        else:
            created = timestamp(pr["created_at"])
            if created is None or created < READY_SWEEP_SINCE:
                return None
    missing = missing_requirements(api, pr)
    if not missing:
        return None
    rule = (f"{DRAFT_HOURS}-hour draft window expired." if is_draft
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
            candidates = sorted(
                number(pr["number"]) for pr in api.pages("/pulls?state=open")
                if not exempt(pr, api.owner)
            )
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
            reason = reason_to_close(api, pr, action, now)
            if reason:
                close(api, pr, reason)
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
