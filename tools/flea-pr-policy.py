#!/usr/bin/env python3
"""Enforce Flea's automated CONTRIBUTING.md rules using GitHub's live PR state."""

from datetime import datetime, timedelta, timezone
import json
import os
import re
import sys
from urllib.parse import urlencode

from flea_pr_policy_github import (
    COMMITS, THREADS, GitHub, author, check_runs, completed, login, number,
    optional_text, sha, thread_created_at, timeline_info, timestamp, typed,
)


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
CI_WORKFLOW = ".github/workflows/ci.yml"
# Only pull_request runs ci.yml as PR CI for the head SHA.
CI_EVENTS = {"pull_request"}
WORKFLOW_DIR = ".github/workflows"
MAX_LISTED_FILES = 3000
NON_REPORT_CONCLUSIONS = (None, "action_required", "skipped", "cancelled", "stale")


class PolicyError(ValueError):
    """The policy cannot safely act on the current PR."""


def exempt(pr, owner):
    association = typed(pr["author_association"], str)
    kind = typed(pr["user"]["type"], str)
    if association not in ASSOCIATIONS or kind not in {"User", "Bot"}:
        raise ValueError("invalid PR author metadata")
    handle = author(pr)
    return handle == owner.lower() or association in EXEMPT or kind == "Bot" or handle.endswith("[bot]")


def is_greptile(item):
    user = item["user"]
    if user is None:
        return False
    handle = login(user)
    return handle == "greptile-apps[bot]" or (handle == "greptile-apps" and user.get("type") == "Bot")


def greptile_verdicts(head, reviews, comments, before=None):
    verdicts = []
    for review in reviews:
        if not is_greptile(review):
            continue
        state = typed(review["state"], str)
        if state == "PENDING" or sha(review["commit_id"]) != head:
            continue
        at = timestamp(review["submitted_at"])
        if before is not None and at > before:
            continue
        score = GREPTILE_SCORE.search(optional_text(review["body"]))
        if score is None and state == "COMMENTED":
            continue
        passes = state in {"APPROVED", "COMMENTED"} and (
            (score[1] or score[2]) == "5" if score else state == "APPROVED"
        )
        verdicts.append((at, True, number(review["id"]), passes))
    for comment in comments:
        if not is_greptile(comment):
            continue
        body = optional_text(comment["body"])
        score = GREPTILE_SCORE.search(body)
        if score and head[:7] in body:
            created = timestamp(comment["created_at"])
            if before is not None and created > before:
                continue
            at = created if before is not None else timestamp(comment.get("updated_at", comment["created_at"]))
            verdicts.append((at, False, number(comment["id"]), (score[1] or score[2]) == "5"))
    return verdicts


def greptile_passes(head, reviews, comments, before=None):
    # At equal timestamps, use the review tied to GitHub's full commit ID.
    return max(greptile_verdicts(head, reviews, comments, before), default=(None, False, 0, False))[-1]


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


def ci_ok_passes(api, pr_number, head, before=None):
    candidates = [check for check in check_runs(api, pr_number, head) if check["name"] == "ci-ok"]
    if before is not None:
        candidates = [c for c in candidates if completed(c) and timestamp(c["completed_at"]) <= before]
    if not candidates:
        return False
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
    return conclusion == "success"


# Sample input: {"path":".github/workflows/ci.yml","event":"pull_request","head_sha":"...","status":"in_progress"}.
def ci_in_progress(api, head):
    query = urlencode({"head_sha": sha(head)})
    for run in api.pages(f"/actions/workflows/ci.yml/runs?{query}", "workflow_runs"):
        if typed(run["path"], str) == CI_WORKFLOW and typed(run["event"], str) in CI_EVENTS:
            if sha(run["head_sha"]) == head and not completed(run):
                return True
    return False


def passed_at_ready(api, pr, ready_at, reviews, comments, threads, force_pushes, head_ci_ok):
    for thread in threads:
        if not typed(thread["isResolved"], bool):
            created = thread_created_at(thread)
            if created is None or created <= ready_at:
                return False
    head = pr["head"]["sha"]
    if ci_ok_passes(api, pr["number"], head, ready_at) and greptile_passes(head, reviews, comments, ready_at):
        return True
    head_pending = ci_in_progress(api, head) or (head_ci_ok and not greptile_verdicts(head, reviews, comments))
    if not head_pending:
        return False
    commits = [sha(node["commit"]["oid"]) for node in api.pr_nodes(pr, "commits", COMMITS)]
    candidates = list(dict.fromkeys(commits))
    for event in force_pushes:
        for field in ("beforeCommit", "afterCommit"):
            if event[field] is not None:
                oid = sha(event[field]["oid"])
                if oid not in candidates:
                    candidates.append(oid)
    for commit in candidates:
        if commit == head:
            continue
        if any(
            e["beforeCommit"] is not None and sha(e["beforeCommit"]["oid"]) == commit
            and timestamp(e["createdAt"]) <= ready_at
            for e in force_pushes
        ):
            continue
        if ci_ok_passes(api, pr["number"], commit, ready_at) and greptile_passes(commit, reviews, comments, ready_at):
            return True
    return False


def missing_requirements(api, pr, ready_at=None, force_pushes=()):
    pr_number = pr["number"]
    workflow_issue = workflow_safety_issue(api, pr)
    head_ci_ok = workflow_issue is None and ci_ok_passes(api, pr_number, pr["head"]["sha"])
    ci_issue = workflow_issue or (None if head_ci_ok else "CI ci-ok")
    reviews = list(api.pages(f"/pulls/{pr_number}/reviews"))
    comments = list(api.pages(f"/issues/{pr_number}/comments"))
    threads = list(api.pr_nodes(pr, "reviewThreads", THREADS))
    unresolved = sum(not typed(thread["isResolved"], bool) for thread in threads)
    missing = []
    if ci_issue:
        missing.append(ci_issue)
    if not greptile_passes(pr["head"]["sha"], reviews, comments):
        missing.append("Greptile 5/5")
    if unresolved:
        missing.append("unresolved review threads")
    if missing and ready_at is not None and workflow_issue is None:
        if passed_at_ready(api, pr, ready_at, reviews, comments, threads, force_pushes, head_ci_ok):
            return []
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


def draft_clock(api, pr, deadline, force_pushes):
    pr_number = pr["number"]
    head = pr["head"]["sha"]
    created = timestamp(pr["created_at"])
    heads = {head}
    heads.update(sha(node["commit"]["oid"]) for node in api.pr_nodes(pr, "commits", COMMITS))
    for event in force_pushes:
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


def last_opened_at(api, item):
    created = timestamp(item["created_at"])
    _, reopened, _ = timeline_info(api, item)
    return max([created, *reopened])


def cap_excess_numbers(api, handle):
    same_author = [p for p in api.pages("/pulls?state=open") if author(p) == handle]
    if len(same_author) <= MAX_OPEN_PRS:
        return set()
    ordered = sorted(same_author, key=lambda p: (last_opened_at(api, p), number(p["number"])))
    return {number(p["number"]) for p in ordered[MAX_OPEN_PRS:]}


def reason_to_close(api, pr, now):
    if pr["number"] in cap_excess_numbers(api, author(pr)):
        return (f"{MAX_OPEN_PRS} open PRs per person. "
                "Open a new draft PR after one of your other PRs merges or closes.")
    is_draft = typed(pr["draft"], bool)
    ready_events, _, force_pushes = timeline_info(api, pr)
    if is_draft:
        deadline = now - timedelta(hours=DRAFT_HOURS)
        start = draft_clock(api, pr, deadline, force_pushes)
        if start is None or start > deadline:
            return None
        missing = missing_requirements(api, pr)
    else:
        created = timestamp(pr["created_at"])
        ready_at = max(ready_events) if ready_events else created
        if ready_at < READY_SWEEP_SINCE:
            return None
        missing = missing_requirements(api, pr, max(ready_events) if ready_events else None, force_pushes)
    if not missing:
        return None
    rule = (f"{DRAFT_HOURS}-hour draft window expired." if is_draft
            else "Open as a Draft PR first and meet the review requirements before marking Ready.")
    return rule + " Outstanding: " + ", ".join(missing) + "."


API_ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError)


def run(api, event, payload, now):
    # Sample input: {} from GITHUB_EVENT_PATH on schedule or workflow_dispatch.
    del payload
    try:
        if event not in {"schedule", "workflow_dispatch"}:
            raise ValueError("unexpected workflow event")
        candidates = sorted(
            number(pr["number"]) for pr in api.pages("/pulls?state=open")
            if not exempt(pr, api.owner)
        )
    except API_ERRORS as error:
        print(f"Cannot enumerate PRs: {error!a}", file=sys.stderr)
        return 1

    failed = False
    for pr_number in candidates:
        try:
            pr = api.pull(pr_number)
            if pr["state"] != "open" or exempt(pr, api.owner):
                continue
            reason = reason_to_close(api, pr, now)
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
