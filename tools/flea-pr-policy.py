#!/usr/bin/env python3
"""Enforce Flea's automated CONTRIBUTING.md rules using GitHub's live PR state."""

from datetime import datetime, timedelta, timezone
import json
import os
import sys
from urllib.parse import quote, urlencode

from flea_pr_policy_github import (
    COMMITS, MAINTAINER_ASSOCIATIONS, THREADS, GitHub, author, check_runs, completed, last_opened_at, login, number,
    optional_text, review_passes, review_reports, same_snapshot, sha, thread_created_at,
    timeline_info, timestamp, typed,
)


# Restore "greptile" and update CONTRIBUTING.md, the PR template and the default smoke test at handback.
ACTIVE_REVIEW_PROVIDER = "coderabbit"
MAX_OPEN_PRS = 3
DRAFT_HOURS = 24
READY_PENDING_HOURS = 2
READY_SWEEP_SINCE = datetime(2026, 12, 10, 0, 0, tzinfo=timezone.utc)
READY_PASSED_LABEL = "policy:ready-passed"
WORKFLOW_RUN_STATUSES = {"completed", "in_progress", "queued", "waiting", "requested", "pending", "action_required"}
ACTIVE_RUN_STATUSES = {"in_progress", "queued", "waiting", "requested", "pending"}
POLICY = "Policy notice under [CONTRIBUTING.md](https://github.com/thisisgm/flea/blob/main/CONTRIBUTING.md): "
READY_NOTICE = (
    "Keep PRs in Draft until CI and review pass and review threads are resolved. Outstanding: "
)
ASSOCIATIONS = MAINTAINER_ASSOCIATIONS | {"CONTRIBUTOR", "FIRST_TIMER", "FIRST_TIME_CONTRIBUTOR", "NONE", "MANNEQUIN"}
CI_WORKFLOW = ".github/workflows/ci.yml"
# Only pull_request runs ci.yml as PR CI for the head SHA.
CI_EVENTS = {"pull_request"}
WORKFLOW_DIR = ".github/workflows"
REVIEW_POLICY_FILES = {
    ".coderabbit.yaml", ".coderabbit.yml", ".coderabbit.config.ts", ".github/.coderabbit.yaml",
    ".github/.coderabbit.yml", "greptile.json", "tools/flea-pr-policy.py", "tools/flea_pr_policy_github.py",
}
REVIEW_REQUIREMENTS = {"coderabbit": "CodeRabbit approval or maintainer approval", "greptile": "Greptile 5/5"}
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
    return (handle == owner.lower() or association in MAINTAINER_ASSOCIATIONS
            or kind == "Bot" or handle.endswith("[bot]"))


def self_verification_issue(api, pr):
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
        if any(name in REVIEW_POLICY_FILES or name == ".greptile" or name.startswith(".greptile/")
               for name in filenames):
            return "review policy changes cannot self-verify approval (remove the review policy edits)"
    if count != expected:
        raise PolicyError("PR file list does not match changed_files")
    return None


def ci_ok_passes(api, pr_number, head):
    candidates = list(check_runs(api, pr_number, head, {"ci-ok"}))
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


def unresolved_count(threads, ready_at=None):
    count = 0
    for thread in threads:
        if typed(thread["isResolved"], bool):
            continue
        if ready_at is None:
            count += 1
        else:
            created = thread_created_at(thread)
            if created is None or created <= ready_at:
                count += 1
    return count


# Sample input: {"path":".github/workflows/ci.yml","event":"pull_request","head_sha":"...","status":"in_progress"}.
def ci_in_progress(api, head):
    query = urlencode({"head_sha": sha(head)})
    for run in api.pages(f"/actions/workflows/ci.yml/runs?{query}", "workflow_runs"):
        if typed(run["path"], str) == CI_WORKFLOW and typed(run["event"], str) in CI_EVENTS:
            if sha(run["head_sha"]) != head:
                continue
            status = typed(run["status"], str)
            if status not in WORKFLOW_RUN_STATUSES:
                raise ValueError("invalid workflow run status")
            if status in ACTIVE_RUN_STATUSES:
                return True
    return False


def missing_requirements(api, pr, ready_at=None):
    pr_number = pr["number"]
    safety_issue = self_verification_issue(api, pr)
    if safety_issue:
        return [safety_issue], False
    head = pr["head"]["sha"]
    missing = []
    if not ci_ok_passes(api, pr_number, head):
        missing.append("CI ci-ok")
    if not review_passes(ACTIVE_REVIEW_PROVIDER, api, pr):
        missing.append(REVIEW_REQUIREMENTS[ACTIVE_REVIEW_PROVIDER])
    threads = api.pr_nodes(pr, "reviewThreads", THREADS)
    if unresolved_count(threads, ready_at):
        missing.append("unresolved review threads")
    return missing, True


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
    provider_reports = []
    names = {"ci-ok", "CI"}
    if ACTIVE_REVIEW_PROVIDER == "greptile":
        names.add("Greptile Review")
    for commit in sorted(heads):
        for check in check_runs(api, pr_number, commit, names):
            if not completed(check) or check["conclusion"] in NON_REPORT_CONCLUSIONS:
                continue
            at = timestamp(check["completed_at"])
            if at >= created:
                reports = provider_reports if check["name"] == "Greptile Review" else ci_reports
                reports.append(at)

    provider_reports.extend(review_reports(ACTIVE_REVIEW_PROVIDER, api, pr_number))
    first_review = min(provider_reports, default=None)
    if first_review is None or first_review > deadline:
        return None
    if not ci_reports or min(ci_reports) > deadline:
        ci_reports.extend(ci_workflow_reports(api, pr, heads, created))
    return max(min(ci_reports), first_review) if ci_reports else None


def has_ready_label(pr):
    return any(typed(item["name"], str) == READY_PASSED_LABEL for item in typed(pr["labels"], list))


def clear_ready_label(api, pr):
    pr_number = pr["number"]
    if not same_snapshot(pr, api.pull(pr_number)):
        raise PolicyError("PR changed before policy label")
    encoded = quote(READY_PASSED_LABEL, safe="")
    api.request(f"{api.root}/issues/{pr_number}/labels/{encoded}", "DELETE")


def stamp_ready_label(api, pr, had_stale):
    pr_number = pr["number"]
    if had_stale:
        clear_ready_label(api, pr)
    if not same_snapshot(pr, api.pull(pr_number)):
        raise PolicyError("PR changed before policy label")
    api.request(f"{api.root}/issues/{pr_number}/labels", "POST", {"labels": [READY_PASSED_LABEL]})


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


def cap_excess_numbers(api, pr, open_prs, opened_cache):
    handle = author(pr)
    same_author = [p for p in open_prs.values() if author(p) == handle]
    if len(same_author) <= MAX_OPEN_PRS:
        return set()
    active = []
    for item in same_author:
        num = number(item["number"])
        live = pr if num == pr["number"] else api.pull(num)
        if live["state"] != "open" or author(live) != handle:
            open_prs.pop(num, None)
            continue
        open_prs[num] = live
        active.append((last_opened_at(api, live, opened_cache), num))
    if len(active) <= MAX_OPEN_PRS:
        return set()
    active.sort()
    return {num for _, num in active[MAX_OPEN_PRS:]}


def enforce_pr(api, pr, now, open_prs, opened_cache):
    if pr["number"] in cap_excess_numbers(api, pr, open_prs, opened_cache):
        close(api, pr, (
            f"{MAX_OPEN_PRS} open PRs per person. "
            "Open a new draft PR after one of your other PRs merges or closes."
        ))
        return True
    is_draft = typed(pr["draft"], bool)
    ready_events, _, force_pushes, labeled = timeline_info(api, pr)
    labeled_now = has_ready_label(pr)
    if is_draft:
        if labeled_now:
            clear_ready_label(api, pr)
        deadline = now - timedelta(hours=DRAFT_HOURS)
        start = draft_clock(api, pr, deadline, force_pushes)
        if start is None or start > deadline:
            return False
        missing, _ = missing_requirements(api, pr)
        if missing:
            close(api, pr, f"{DRAFT_HOURS}-hour draft window expired. Outstanding: " + ", ".join(missing) + ".")
            return True
        return False
    ready_at = max(ready_events) if ready_events else timestamp(pr["created_at"])
    if ready_at < READY_SWEEP_SINCE:
        return False
    label_times = [at for at, name in labeled if name == READY_PASSED_LABEL]
    if labeled_now and label_times and max(label_times) >= ready_at:
        safety_issue = self_verification_issue(api, pr)
        if safety_issue is None:
            return False
        clear_ready_label(api, pr)
        close(api, pr, f"{READY_NOTICE}{safety_issue}.")
        return True
    # Opened-as-Ready PRs have no threads before created_at; pass None so unresolved threads count.
    missing, safe_to_verify = missing_requirements(api, pr, max(ready_events) if ready_events else None)
    if not missing:
        stamp_ready_label(api, pr, labeled_now)
        return False
    if (
        safe_to_verify
        and now - ready_at < timedelta(hours=READY_PENDING_HOURS)
        and ci_in_progress(api, pr["head"]["sha"])
    ):
        return False
    close(api, pr, READY_NOTICE + ", ".join(missing) + ".")
    return True


API_ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError)


def run(api, event, payload, now):
    # Sample input: {} from GITHUB_EVENT_PATH on schedule or workflow_dispatch.
    del payload
    try:
        if ACTIVE_REVIEW_PROVIDER not in REVIEW_REQUIREMENTS:
            raise PolicyError("unknown automated review provider")
        if event not in {"schedule", "workflow_dispatch"}:
            raise ValueError("unexpected workflow event")
        open_prs = {number(pr["number"]): pr for pr in api.pages("/pulls?state=open")}
        candidates = sorted(n for n, pr in open_prs.items() if not exempt(pr, api.owner))
    except API_ERRORS as error:
        print(f"Cannot enumerate PRs: {error!a}", file=sys.stderr)
        return 1

    failed = False
    opened_cache = {}
    for pr_number in candidates:
        try:
            pr = api.pull(pr_number)
            if pr["state"] != "open":
                open_prs.pop(pr_number, None)
                continue
            open_prs[pr_number] = pr
            if exempt(pr, api.owner):
                continue
            if enforce_pr(api, pr, now, open_prs, opened_cache):
                open_prs.pop(pr_number, None)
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
