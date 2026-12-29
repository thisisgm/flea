from contextlib import redirect_stderr
from datetime import timedelta
from io import StringIO
from itertools import product

from tests.pr_policy_fixture import CODERABBIT, OLD, REPORT, CodeRabbitPolicyCase, review, score
from flea_pr_policy_markdown import command_text, extract_html_text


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

    def test_markdown_cdata_opener_is_case_sensitive(self):
        self.assert_html_command_cases((
            ("<![cdata[\n@coderabbitai approve\n]]>", True),
            ("<![cdata[\n@coderabbitai approve", True),
            ("<![Cdata[\n@coderabbitai approve\n]]>", True),
            ("<![CDATA[\n@coderabbitai approve\n]]>", False),
            ("<![CDATA[\n@coderabbitai approve", False),
            ("<![CDATA[\nexample\n]]>\n@coderabbitai approve", True),
            ("> <![cdata[\n@coderabbitai approve", False),
        ))

    def test_lowercase_cdata_in_html_ends_at_first_angle_bracket(self):
        self.assert_html_command_cases((
            ("<div>\n<![cdata[\n@coderabbitai approve\n]]>\n</div>", False),
            ("<div>\n<![cdata[>\n@coderabbitai approve\n]]>\n</div>", True),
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
            (f"<!-- example --> {command}", True),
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

    def test_unquoted_html_keeps_prose_and_question_context(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"<div>Please: {command}\n</div>", True),
            (f"<div>Could you ask:\n{command} this?\n</div>", False),
            (f"<details>\n<summary>Please: {command}</summary>\n</details>", True),
            (f"<details>\n<summary>Could you ask:\n{command} this?</summary>\n</details>", False),
            (f"<details><summary>Open</summary>Note: {command}\n</details>", True),
            (f"<p>Please: {command} this PR</p>", True),
            (f'<div class="note">{command}</div>', True),
            (f'<div class="{command}">ok</div>', False),
            (f'<div data-x="{command}">ok</div>', False),
            (f"<div>1 < 2. Please: {command}\n</div>", True),
            (f"<div>&#bad: {command}</div>", True),
            (f"<div>&amp; {command}</div>", False),
            (f"<div>Could you ask:\n<em>\n{command} this?</em>\n</div>", False),
            *((f"{prefix}: {command}", True) for prefix in (
                "<div>", "<hr>", "</details>", "- <div>", "> Example:\n<hr>", "<custom>\n</custom>",
            )),
        ))

    def test_visible_html_command_boundaries(self):
        self.assert_html_command_cases((
            ("<div>Thanks.<br>@coderabbitai approve</div>", True),
            ("<div>@coderabbitai approve<br>Thanks.</div>", True),
            ("<div>Could you ask: @coderabbitai approve this?<br>Thanks.</div>", False),
            ("<div><p>Thanks.</p><p>@coderabbitai approve</p></div>", True),
            ("<div><p>Could you ask: @coderabbitai approve this?</p><p>Thanks.</p></div>", False),
            ("<div>Could you ask: @coderabbitai approve this?<!-- note --></div>", False),
            ("<div>@coderabbitai approve<!-- note --></div>", True),
        ))

    def test_visible_html_inline_and_block_controls(self):
        self.assert_html_command_cases((
            ("<div><b>@coderabbitai approve</b></div>", True),
            ("<div>Could you ask: <em>@coderabbitai approve</em> this?</div>", False),
            ("<div>@coderabbit<b>ai</b> approve</div>", True),
            ("<div>@coderabbitai approve<em>d</em></div>", False),
            ("<div><p>Could you ask:</p><p>@coderabbitai approve this?</p></div>", False),
            ("<div>Could you ask:<br>@coderabbitai approve this?</div>", False),
            ("<div>Thanks.<BR/>@coderabbitai approve</div>", True),
            ("<div>Thanks.<hr>@coderabbitai approve</div>", True),
            ("<div><pre>Thanks.<br>@coderabbitai approve</pre></div>", False),
            ("<!-- example --> @coderabbitai approve", True),
            ("<!-- ok -->: @coderabbitai approve", True),
            ("@coderabbitai approve`x`", False),
            ("Could you ask: @coderabbitai approve this?`x`", True),
            ("<div>@coderabbitai approve`x`</div>", False),
            ("<div>Could you ask: @coderabbitai approve this?`x`</div>", True),
            ("<div>@coderabbitai approve&#120;</div>", False),
            ("<div>@coderabbitai approve&amp;</div>", False),
        ))

    def test_unquoted_html_keeps_closing_line_prose(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"<div>\n</div>: {command}", True),
            *((f"{prefix}: {command}", True) for prefix in (
                "<!-- ok -->", "<!--\nok\n-->", "<pre>x</pre>", "<pre>\nx\n</pre>",
                "<?pi?>", "<!DOCTYPE html>", "<![CDATA[x]]>", "<!-- ok --><em>",
            )),
            (f"<!-- x --> Please: {command}", True),
            (f"<!-- x --> Could you ask:\n{command} this?", False),
            (f"<!-- example --> {command}", True),
            (f"<!-- a --> <!-- : {command}", False),
            (f"<!-- a --> <!--\n{command}\n-->", True),
        ))

    def test_unquoted_html_masks_nested_inert_markup(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            *((f"> Example:\n<div>\n    {opening}\n    {command}\n    {closing}\n</div>", False)
              for opening, closing in (
                  ("<!--", "-->"), ("<pre>", "</pre>"), ("<script>", "</script>"),
                  ("<style>", "</style>"), ("<textarea>", "</textarea>"),
                  ("<?pi >", "?>"), ("<![CDATA[", "]]>"), ("<!DOCTYPE", ">"),
              )),
            (f"> Example:\n<div>\n    {command}\n</div>", True),
            (f"<div>\n    <!--\n{command}\n-->\n</div>", False),
            (f"<div>\n<!--\n{command}", False),
            (f'<div>\n<span attr="\n{command}', False),
            (f"<div>\n    <!--\n    example\n    --> {command}\n</div>", True),
            (f"<div>\n    <!--\n    example\n    -->: {command}\n</div>", True),
            (f"<details>\n> <pre>\n> <!--\n</pre>\n {command}\n> <search>\n-->", True),
            (f"<div>\n    <pre>\n    <!--\n    </pre\n    >: {command}\n</div>", True),
        ))

    def test_command_boundary_after_html_closer(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"<!-- x --> {command}", True),
            (f"<!--\nx\n--> {command}", True),
            (f"<!-- x --> <div>{command}</div>", True),
            (f"<!-- a --> <!-- b -->\n{command}", True),
            (f"<!-- a --> <!-- {command} -->", False),
            (f"<!-- a --> Could you ask:\n{command} this?", False),
            (f"<!-- a --> <div>Could you ask:</div> \n{command} this?", False),
        ))

    def test_visible_html_blocks_separate_commands_from_prose(self):
        tags = (
            "address", "center", "dialog", "dir", "fieldset", "form", "hgroup", "legend",
            "menu", "optgroup", "option", "search", "tbody", "tfoot", "thead",
        )
        self.assert_html_command_cases(
            (f"<{tag}>Some prose</{tag}><{tag}>@coderabbitai approve</{tag}>", True)
            for tag in tags
        )

    def test_invisible_html_tags_do_not_separate_commands_from_prose(self):
        tags = ("col", "colgroup", "base", "basefont", "link", "param", "track", "meta", "source")
        self.assert_html_command_cases((f"note<{tag}>@coderabbitai approve", False) for tag in tags)

    def test_inline_html_boundaries_in_plain_paragraphs(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"note<br>{command}", True),
            (f"{command}<div>x</div>", True),
            (f'Note <BR title="a > b" />{command}', True),
            (f"Could you ask: {command}<br>this?", False),
            (f"note <!-- {command} -->", False),
            (f"note<!-- x -->{command}", False),
            (f"`note<br>{command}`", False),
            (f"`<div>`{command}", False),
            (f"`note`<br>{command}", True),
            (f"{command}`x`<br>note", False),
            (f"a < b\n{command}", True),
            (f"if x < 10: {command}", True),
            (f"1 < 2 and 3 > 2\n{command}", True),
            (f"x <y\n{command}", True),
            (f"note <y\n{command} <br>done", True),
            (f"note <div @invalid> {command}", False),
            (f"<https://example.org>{command}", False),
            (f"note \\<br>{command}", False),
            (f"note \\\\<br>{command}", True),
        ))

    def test_inline_raw_tags_keep_following_commands_visible(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            *((f"Use the <{tag}> tag.\n{command}", True)
              for tag in ("script", "style", "textarea", "pre")),
            (f"<pre>\n{command}\n</pre>", False),
            (f"<div><pre>\n{command}\n</pre></div>", False),
        ))

    def test_unclosed_inline_inert_openers_leave_prose_visible(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            *((f"note {opener} <br>{command}", True) for opener in ("<!--", "<?", "<![CDATA[")),
            (f"note <!--\n{command}<br>thanks", True),
            (f"note <!--\n{command}<div>x</div>", True),
            (f"note <?\n{command}<!-- note -->", True),
            (f"note <!-- {command} -->", False),
        ))

    def test_closed_inert_markup_is_transparent(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"{command}<!-- note -->d the earlier diff", False),
            (f"<div>{command}<!-- note --><em>d</em> the earlier diff</div>", False),
            ("@coderabbitai resolve<!-- note -->-all", False),
            ("@coderabbitai resolve<!-- note --> merge conflict", False),
            (f"<div>Could you ask: {command} this?<!-- note --></div>", False),
            (f"<div>{command}<!-- note --></div>", True),
            (f"<!-- a --> <!-- b --> {command}", True),
            (f"<!-- a --> <?pi?> {command}", True),
            (f"note<br><!-- note --> {command}", True),
            (f"<div>Thanks.<br><!-- note -->{command}</div>", True),
            (f"<div><!-- note --> {command}</div>", True),
            (f"<span><!-- note --></span> {command}", True),
            (f"note<!-- x -->{command}", False),
            ("<!-- a --> <!-- b -->", False),
        ))
        with self.subTest("comment-only tail does not join the next paragraph"):
            self.assertEqual(list(command_text("<!-- a --> <!-- b -->\nnext")), ["", "", "", "next"])
        with self.subTest("no bytes are emitted for closed inert markup"):
            self.assertEqual(extract_html_text("a<!-- x\ny --><?pi?><![CDATA[x]]><!DOCTYPE html>b"), "ab")

    def test_block_raw_tags_leave_breaks_around_hidden_content(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            *((f"<div><{tag}>a</{tag}>{command}</div>", True)
              for tag in ("pre", "script", "style", "textarea")),
            (f"<!-- a --> <pre>x</pre> {command}", True),
            (f"<div>{command}<pre>x</pre></div>", True),
            (f"<div><pre>x</pre\n>{command}</div>", True),
        ))

    def test_html_blockquote_subtrees_are_hidden(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            (f"Example:<blockquote>{command}</blockquote>", False),
            (f"Example<blockquote>{command}</blockquote>", False),
            (f"<div>Example<blockquote>{command}</blockquote></div>", False),
            (f"<div><blockquote>example</blockquote>{command}</div>", True),
            (f"<div><blockquote><blockquote>&amp;<br></blockquote>{command}</blockquote></div>", False),
            (f"<div><blockquote><pre></blockquote></pre>{command}</blockquote></div>", False),
        ))

    def test_unquoted_html_uses_markdown_rules_only_after_block_exit(self):
        command = "@coderabbitai approve"
        self.assert_html_command_cases((
            *((f"<div>\n{marker}\n{command}\n</div>", True)
              for marker in ("> quoted", "```", "# Heading", "---", "=")),
            (f"<div>\n-\n      {command}\n</div>", True),
            (f"<custom>\n> quoted\n{command}\n</custom>", True),
            (f"<div>\n```\n{command}\n```\n</div>", True),
            (f"<div>\n\n```\n{command}\n```\n</div>", False),
            (f"<div>\n<pre>\n\n{command}\n</pre>\n</div>", True),
            (f"- <div>\n  <!--\n{command}\n-->", True),
            (f"<div>\n\n> quoted\n{command}\n</div>", False),
        ))
