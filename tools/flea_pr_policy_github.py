"""GitHub API transport and review evidence for the PR policy."""

from datetime import datetime
from itertools import chain
import json
import re
from urllib.request import HTTPRedirectHandler, Request, build_opener

from flea_pr_policy_html import CODE_END
from flea_pr_policy_markdown import visible_paragraphs


CHECK_APPS = {"ci-ok": "github-actions", "CI": "github-actions", "Greptile Review": "greptile-apps"}
# Sample input: {"isResolved":false,"comments":{"nodes":[{"createdAt":"2026-12-10T20:00:04Z"}]}}.
THREADS = "reviewThreads(first:100, after:$cursor) { nodes { isResolved comments(first:1) { nodes { createdAt } } }"
COMMITS = "commits(first:100, after:$cursor) { nodes { commit { oid } }"
# Sample input: {"__typename":"LabeledEvent","createdAt":"2026-12-10T21:30:00Z","label":{"name":"policy:ready-passed"}}.
TIMELINE = """timelineItems(first:100, after:$cursor, itemTypes:[READY_FOR_REVIEW_EVENT, REOPENED_EVENT, HEAD_REF_FORCE_PUSHED_EVENT, LABELED_EVENT]) {
  nodes { __typename ... on ReadyForReviewEvent { createdAt } ... on ReopenedEvent { createdAt }
    ... on HeadRefForcePushedEvent { beforeCommit { oid } afterCommit { oid } }
    ... on LabeledEvent { createdAt label { name } } }"""


# Sample input: "<!-- greptile_confidence_score:5 -->" or "Confidence Score: 5/5".
GREPTILE_SCORE = re.compile(
    r"Confidence Score:[ \t]*(\d+)/5\b|<!--\s*greptile_confidence_score:\s*(\d+)\s*-->"
)
DECISIVE_REVIEW_STATES = {"APPROVED", "CHANGES_REQUESTED"}
SUBMITTED_REVIEW_STATES = DECISIVE_REVIEW_STATES | {"COMMENTED", "DISMISSED"}
MAINTAINER_ASSOCIATIONS = {"OWNER", "MEMBER", "COLLABORATOR"}
REVIEW_REQUIREMENTS = {"coderabbit": "CodeRabbit approval or maintainer approval", "greptile": "Greptile 5/5"}
SENTENCE = re.compile(r"(?=\S).*?(?:[.!?](?=\s|$)|\Z)", re.DOTALL)
# Whitespace after a closed code span can introduce a visible command.
CODERABBIT_COMMAND = re.compile(
    rf"(?:^|[:;])[ \t]*(?:{CODE_END}[ \t]+)*(?:please[ \t]+)?@coderabbit(?:ai)?(?:[ \t]+|[ \t]*\n[ \t]*)"
    r"(?:approve|resolve(?![ \t]+merge[ \t]+conflict\b))(?=\s|$)", re.IGNORECASE | re.MULTILINE,
)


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


def is_greptile(item):
    user = item["user"]
    if user is None:
        return False
    handle = login(user)
    return handle == "greptile-apps[bot]" or (handle == "greptile-apps" and user.get("type") == "Bot")


def greptile_passes(head, reviews, comments):
    verdicts = []
    for review in reviews:
        if not is_greptile(review):
            continue
        state = typed(review["state"], str)
        if state == "PENDING" or review["commit_id"] is None or sha(review["commit_id"]) != head:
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
            updated = comment.get("updated_at")
            at = timestamp(comment["created_at"] if updated is None else updated)
            verdicts.append((at, False, number(comment["id"]), (score[1] or score[2]) == "5"))
    # At equal timestamps, use the review tied to GitHub's full commit ID.
    return max(verdicts, default=(None, False, 0, False))[-1]


def is_coderabbit(item):
    user = item["user"]
    return user is not None and login(user) == "coderabbitai[bot]" and user.get("type") == "Bot"


def latest_decisive_verdict(head, reviews):
    verdicts = (
        (timestamp(review["submitted_at"]), number(review["id"]), review["state"] == "APPROVED")
        for review in reviews
        if typed(review["state"], str) in DECISIVE_REVIEW_STATES and review.get("commit_id") is not None
        and sha(review["commit_id"]) == head
    )
    return max(verdicts, default=(None, 0, False))


def has_coderabbit_command(body):
    for plain in visible_paragraphs(body):
        sentences = SENTENCE.finditer(plain)
        sentence = None
        for match in CODERABBIT_COMMAND.finditer(plain):
            start = match.start()
            if start == 0:
                return True
            while sentence is None or sentence.end() <= start:
                sentence = next(sentences)
            # A colon or soft break can leave the command inside a question.
            if sentence.start() >= start or plain[sentence.end() - 1] != "?":
                return True
    return False


def untrusted_command_times(items, time_key, pr_author):
    for item in items:
        if item.get("author_association") in MAINTAINER_ASSOCIATIONS or is_coderabbit(item):
            continue
        user = item["user"]
        if user is not None and login(user) == pr_author:
            continue
        if has_coderabbit_command(optional_text(item.get("body"))):
            posted_at = timestamp(item[time_key])
            # Validate the current body's edit time before the window check can short-circuit.
            updated = item.get("updated_at")
            if updated is not None:
                yield timestamp(updated)
            yield posted_at


def missing_coderabbit_review(head, reviews, comments, pr_author):
    submitted = [review for review in reviews if typed(review["state"], str) in SUBMITTED_REVIEW_STATES]
    bot_reviews = [review for review in submitted if is_coderabbit(review)]
    approved_at, approval_id, approved = latest_decisive_verdict(head, bot_reviews)
    if not approved:
        return REVIEW_REQUIREMENTS["coderabbit"]
    # GitHub also emits COMMENTED reviews for replies inside a thread.
    submissions = ((timestamp(review["submitted_at"]), number(review["id"])) for review in bot_reviews
                   if review["state"] != "COMMENTED")
    previous_at = max((at for at, ident in submissions if (at, ident) < (approved_at, approval_id)), default=None)
    commands = chain(untrusted_command_times(comments, "created_at", pr_author),
                     untrusted_command_times(submitted, "submitted_at", pr_author))
    if any((previous_at is None or previous_at < at) and at <= approved_at for at in commands):
        return "CodeRabbit approval disqualified by non-maintainer bot command"
    return None


def maintainer_review(review, pr_author):
    user = review["user"]
    return (review.get("author_association") in MAINTAINER_ASSOCIATIONS
            and user is not None and user.get("type") == "User" and login(user) != pr_author)


def missing_review(provider, api, pr):
    pr_number = pr["number"]
    head = pr["head"]["sha"]
    pull = f"/pulls/{pr_number}"
    reviews = api.pages(f"{pull}/reviews")
    comments = api.pages(f"/issues/{pr_number}/comments")
    if provider == "coderabbit":
        reviews = list(reviews)
        pr_author = author(pr)
        maintainer_reviews = (review for review in reviews if maintainer_review(review, pr_author))
        _, _, approved = latest_decisive_verdict(head, maintainer_reviews)
        if approved:
            return None
        return missing_coderabbit_review(head, reviews, chain(comments, api.pages(f"{pull}/comments")), pr_author)
    return None if greptile_passes(head, reviews, comments) else REVIEW_REQUIREMENTS["greptile"]


def review_reports(provider, api, pr_number):
    coderabbit = provider == "coderabbit"
    is_reviewer = is_coderabbit if coderabbit else is_greptile
    pull = f"/pulls/{pr_number}"
    reported = False
    empty_reviews = {}
    for review in api.pages(f"{pull}/reviews"):
        if is_reviewer(review):
            state = typed(review["state"], str)
            if coderabbit and state == "COMMENTED" and not optional_text(review.get("body")).strip():
                # Count an empty review only when a top-level finding refers to it.
                empty_reviews[number(review["id"])] = review
                continue
            if state in SUBMITTED_REVIEW_STATES or (not coderabbit and state != "PENDING"):
                reported = True
                yield timestamp(review["submitted_at"])
    for comment in api.pages(f"{pull}/comments"):
        if not is_reviewer(comment):
            continue
        if coderabbit and (comment.get("in_reply_to_id") is not None or not optional_text(comment["body"]).strip()):
            continue
        reported = True
        if empty_reviews and (linked_review := empty_reviews.pop(comment.get("pull_request_review_id"), None)):
            yield timestamp(linked_review["submitted_at"])
        yield timestamp(comment["created_at"])
    if coderabbit and reported:
        return
    for comment in api.pages(f"/issues/{pr_number}/comments"):
        if not is_reviewer(comment):
            continue
        if coderabbit:
            body = optional_text(comment["body"])
            _, start, rest = body.partition("<!-- walkthrough_start -->")
            walkthrough, end, _ = rest.partition("<!-- walkthrough_end -->")
            if start and end and walkthrough.strip():
                # Once completed, anchor the walkthrough to its original comment.
                yield timestamp(comment["created_at"])
        else:
            yield timestamp(comment["created_at"])


def completed(check):
    status = typed(check["status"], str)
    if status not in {"completed", "in_progress", "queued", "waiting", "requested", "pending"}:
        raise ValueError("invalid check run status")
    return status == "completed"


def check_runs(api, pr_number, head, names):
    # Sample input: {"name":"ci-ok","app":{"slug":"github-actions"},"head_sha":"..."}.
    for check in api.pages(f"/commits/{sha(head)}/check-runs?filter=all", "check_runs"):
        name = typed(check["name"], str)
        if name not in names:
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
