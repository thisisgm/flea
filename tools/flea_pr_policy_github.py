"""GitHub API transport and field validation for the PR policy."""

from datetime import datetime
import json
import re
from urllib.request import HTTPRedirectHandler, Request, build_opener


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
