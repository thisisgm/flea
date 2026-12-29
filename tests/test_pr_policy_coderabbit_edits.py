from contextlib import redirect_stderr
from datetime import timedelta
from io import StringIO
from itertools import product

from tests.pr_policy_fixture import CODERABBIT, OLD, REPORT, CodeRabbitPolicyCase, review, score


class CodeRabbitCommentCommandTests(CodeRabbitPolicyCase):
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

    def test_either_command_timestamp_can_fall_in_approval_window(self):
        before = REPORT - timedelta(minutes=2)
        previous = REPORT - timedelta(minutes=1)
        within = REPORT - timedelta(seconds=30)
        after = REPORT + timedelta(seconds=1)
        for lane in ("comments", "inline", "reviews"):
            for posted, updated, disqualified in (
                (before, within, True), (before, REPORT, True), (within, after, True),
                (before, previous, False), (before, after, False),
                (before, None, False), (within, None, True),
            ):
                with self.subTest(lane=lane, posted=posted, updated=updated):
                    fixture = self.command_fixture(lane, posted, updated.isoformat() if updated else None)
                    if disqualified:
                        self.assert_closed(fixture, "CodeRabbit approval disqualified by non-maintainer bot command")
                    else:
                        self.assert_stamped(fixture)

    def test_malformed_command_edit_timestamp_fails_closed(self):
        for lane in ("comments", "inline", "reviews"):
            for malformed in ("invalid date", 0, "2026-12-11T19:00:00"):
                with self.subTest(lane=lane, updated_at=malformed):
                    fixture = self.command_fixture(lane, REPORT, malformed)
                    with redirect_stderr(StringIO()) as error:
                        self.assertEqual(fixture.run(), 1)
                    self.assertIn("Could not enforce policy", error.getvalue())
                    self.assertEqual(fixture.writes, [])

    def assert_html_command_cases(self, cases):
        for body, is_command in cases:
            for lane in ("comments", "inline", "reviews"):
                with self.subTest(lane=lane, body=body):
                    fixture = self.command_fixture(lane, REPORT, body=body)
                    if is_command:
                        self.assert_closed(fixture, "CodeRabbit approval disqualified by non-maintainer bot command")
                    else:
                        self.assert_stamped(fixture)

    def test_search_tag_preserves_quoted_paragraph(self):
        self.assert_html_command_cases((
            ("> Example:\n> <search>\n@coderabbitai approve", False),
            ("> Example: <search>\n> </search>\n@coderabbitai approve", False),
            ("> <search>\n@coderabbitai approve", True),
            ("> Example:\n> <hr>\n@coderabbitai approve", True),
        ))

    def test_raw_html_accepts_any_raw_closing_tag(self):
        raw_tags = ("pre", "script", "style", "textarea")
        self.assert_html_command_cases((
            ("> <pre><script></script>\n> Example:\n@coderabbitai approve", False),
            *((f"> <{opening}>\n> </{closing}>\n> Example:\n@coderabbitai approve", False)
              for opening, closing in product(raw_tags, repeat=2)),
            *((f"> <{opening}></{closing.upper()}>\n> Example:\n@coderabbitai approve", False)
              for opening, closing in product(raw_tags, repeat=2)),
        ))

    def test_quoted_html_terminator_controls(self):
        self.assert_html_command_cases((
            ("> <pre>\n> @coderabbitai approve\n> </pre>", False),
            ("> <!--\n> </style>\n> -->\n@coderabbitai approve", True),
            ("> <!--\n> </style>\n> Example:\n@coderabbitai approve", True),
            ("> <pre>\n> </style>\n@coderabbitai approve", True),
            ("> <!-- comment -->\n@coderabbitai approve", True),
            ("> <?pi?>\n@coderabbitai approve", True),
            ("> <![CDATA[x]]>\n@coderabbitai approve", True),
            ("> <!DOCTYPE html>\n@coderabbitai approve", True),
        ))

    def test_unquoted_html_ends_lazy_quote(self):
        self.assert_html_command_cases((
            ("> Example:\n<!-- example -->\n@coderabbitai approve", True),
            ("> Example:\n<!--\nexample\n-->\n@coderabbitai approve", True),
            ("> Example:\n<hr>\n@coderabbitai approve", True),
            ("> Example:\n</details>\n@coderabbitai approve", True),
            ("> Example:\n<pre>x</pre>\n@coderabbitai approve", True),
            ("- > Example:\n  <!-- example -->\n  @coderabbitai approve", True),
            ("- > Example:\n<!-- example -->\n@coderabbitai approve", True),
            ("> Example:\n<img src=x>\n@coderabbitai approve", True),
            ("> Example:\n<search>\n@coderabbitai approve", True),
            ("> <!-- example -->\n@coderabbitai approve", True),
            ("> Example:\n> <!-- example -->\n@coderabbitai approve", True),
            ("> Example:\n> <search>\n@coderabbitai approve", False),
            ("> <pre>\n> </style>\n> Example:\n@coderabbitai approve", False),
        ))

    def test_unquoted_html_masks_only_inert_blocks(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"<!--\n{command}\n-->", False),
            (f"<!-- {command} -->", False),
            (f"<!-- example --> {command}", False),
            (f"<!-- example -->\n{command}", True),
            (f"> Example:\n<!--\n{command}\n-->", False),
            (f"<div>\n{command}\n</div>", True),
            (f"<details>\n{command}\n</details>", True),
            (f"<details>\n    {command}\n</details>", True),
            (f"<div>\n<!-- example -->\n    {command}\n</div>", True),
            (f"<div>\n\n    {command}\n</div>", False),
            *((f"{opening}\n{command}\n{closing}", False)
              for opening, closing in (("<?pi", "?>"), ("<![CDATA[", "]]>"), ("<!DOCTYPE", ">"))),
            *((body, is_command) for tag in ("pre", "script", "style", "textarea")
              for body, is_command in (
                  (f"<{tag}>\n{command}\n</{tag}>", False),
                  (f"<{tag}>\nexample\n</{tag}>\n{command}", True),
              )),
        ))
