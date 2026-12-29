from tests.pr_policy_fixture import CodeRabbitPolicyCase


APPROVE = "@coderabbitai approve"


class CodeRabbitHTMLCommandTests(CodeRabbitPolicyCase):
    def test_inline_pre_masks_paired_content(self):
        self.assert_html_command_cases((
            (f"Example: <pre>{APPROVE}</pre>", False),
            (f"Example: <pre><code>{APPROVE}</code></pre>", False),
            (f"Example <pre>\n{APPROVE}\n</pre>", False),
            (f'Example: <PRE class="sample">{APPROVE}</pRe>', False),
            (f"Could you ask: {APPROVE} this?<pre>x</pre>", False),
        ))

    def test_inline_pre_keeps_commands_at_boundaries(self):
        self.assert_html_command_cases((
            (f"note <pre>x</pre>{APPROVE}", True),
            (f"note<pre>x</pre>{APPROVE}", True),
            (f"note<pre></pre>{APPROVE}", True),
            (f"<span>note</span><pre>x</pre>{APPROVE}", True),
            (f"{APPROVE}<pre>x</pre>", True),
            (f"{APPROVE}<pre>d</pre>", True),
            ("@coderabbitai resolve<pre> merge conflict</pre>", True),
            (f"{APPROVE}<pre>x", True),
            (f"Use the <pre> tag.\n{APPROVE}", True),
            (f"Fix <title> tag\n{APPROVE}", True),
        ))

    def test_closed_blockquotes_mask_content_across_blocks(self):
        self.assert_html_command_cases((
            (f"<blockquote>\n\n{APPROVE}\n\n</blockquote>", False),
            (f"Example: <blockquote>\n<p>{APPROVE}</p>\n</blockquote>", False),
            (f"<blockquote>Example\n\n<!-- note --> {APPROVE}\n\n</blockquote>", False),
            (f"Example:<blockquote>{APPROVE}</blockquote>", False),
            (f"<div>Example<blockquote>{APPROVE}</blockquote></div>", False),
            (f"<blockquote>\n\n<blockquote>\n\n</blockquote>\n\n{APPROVE}\n\n</blockquote>", False),
            (f"<blockquote>\n\n`</blockquote>`\n\n{APPROVE}\n\n</blockquote>", False),
            (f"<blockquote>\n\n```\n</blockquote>\n```\n\n{APPROVE}\n\n</blockquote>", False),
            (f"<div>Example\\<blockquote>{APPROVE}</blockquote></div>", False),
        ))

    def test_unclosed_blockquotes_keep_visible_commands(self):
        self.assert_html_command_cases((
            (f"<h3>The <blockquote> tag</h3>\n{APPROVE}", True),
            (f"<div>Use the <blockquote> tag.</div>\n{APPROVE}", True),
            (f"<div><blockquote>example</div>\n{APPROVE}", True),
            (f"<ul><li>Fix <blockquote> padding</li></ul>\n{APPROVE}", True),
            (f"<details>\n<summary>Fix <blockquote> padding</summary>\n{APPROVE}\n</details>", True),
            (f"<details>\n<summary>Fix `<blockquote>` padding</summary>\n{APPROVE}\n</details>", True),
            (f"<blockquote>\n\n{APPROVE}\n\n</blockquote>\n{APPROVE}", True),
            (f"<blockquote>\nold\n</blockquote>\n<div>Use <blockquote> tag</div>\n{APPROVE}", True),
            (f"<blockquote>{APPROVE}</blockquote>\n\nUse a <blockquote> tag.", False),
        ))

    def test_nonvoid_slash_does_not_end_blockquote(self):
        self.assert_html_command_cases((
            (f"<div><blockquote/>\n{APPROVE}\n</blockquote></div>", False),
            (f"note <blockquote />\n{APPROVE}\n</blockquote>", False),
        ))

    def test_abrupt_comments_leave_following_commands_visible(self):
        self.assert_html_command_cases((
            *((f"<div>\n{opener}\n{APPROVE}\n</div>", True) for opener in ("<!-->", "<!--->")),
            *((f"note {opener}\n{APPROVE}\n-->", True) for opener in ("<!-->", "<!--->")),
        ))

    def test_html_tokens_open_before_backtick_runs(self):
        self.assert_html_command_cases((
            *((f"note {token}\n{APPROVE}\nnote {token}", True)
              for token in ('<!-- ` -->', '<a title="`">', '<?pi ` ?>', '<![CDATA[`]]>', '<!EXAMPLE `>')),
            (f"`<!--` {APPROVE} `-->`", True),
        ))

    def test_ancestor_close_unwinds_nested_blockquotes(self):
        self.assert_html_command_cases((
            *((f"<{tag}><blockquote>example</{tag}>\n<blockquote>\n{APPROVE}\n</blockquote>", False)
              for tag in ("div", "h3", "li", "summary", "details")),
            (f"note <div><blockquote>example</div>\n{APPROVE}\n</blockquote>", True),
            (f"<div><blockquote>example\n\n</div>\n{APPROVE}\n</blockquote>", True),
            (f"<div><blockquote></span>\n{APPROVE}\n</div>", False),
        ))

    def test_html_precedence_and_blockquote_controls(self):
        self.assert_html_command_cases((
            (f"<div>note<br/>{APPROVE}</div>", True),
            (f"<div>note<hr/>{APPROVE}</div>", True),
            (f"<div>\n<!-- x\n{APPROVE}\n-->\n</div>", False),
            (f"note <!-- x\n{APPROVE}\n-->", False),
            (f"`<!--`\n{APPROVE}\nnote `-->`", True),
            (f"`<div>{APPROVE}</div>`", False),
            (f"`<!-- {APPROVE} -->`", False),
            (f"`{APPROVE}`", False),
            (f"<div><blockquote>\n\n{APPROVE}\n</blockquote></div>", False),
            (f"<div><blockquote>example</div>\n{APPROVE}\n<blockquote>other</blockquote>", True),
        ))

    def test_block_html_treats_backslashes_as_text(self):
        self.assert_html_command_cases((
            (f"<div>Example\\<blockquote>\n{APPROVE}\n</blockquote></div>", False),
            (f"<div>Example\\<blockquote><p>{APPROVE}</p></blockquote></div>", False),
            (f"<div><blockquote>Example\\</blockquote>\n{APPROVE}\n</div>", True),
            (f"<div>Example\\<p>{APPROVE}</p></div>", True),
            (f"<div>a\\<p>{APPROVE}</p></div>", True),
            (f"<!-- a --> a\\<p>{APPROVE}</p>", True),
            (f"<div><blockquote>example\\</div>\n{APPROVE}\n</blockquote>", True),
            (f"<summary>Logs in C:\\Users\\</summary>{APPROVE}", True),
        ))

    def test_inline_html_keeps_markdown_escapes(self):
        self.assert_html_command_cases((
            (f"Example\\<blockquote>\n{APPROVE}\n</blockquote>", True),
            (f"Example\\<p>{APPROVE}</p>", False),
        ))

    def test_multiline_code_span_keeps_command_on_same_line(self):
        self.assert_html_command_cases((
            (f"note `a\nb` {APPROVE}", False),
            (f"`a\nb` {APPROVE}", True),
            (f"`x` {APPROVE}", True),
        ))

    def test_inline_pre_ignores_embedded_closers(self):
        self.assert_html_command_cases((
            (f"Example: <pre>`</pre>`\n{APPROVE}\n</pre>", False),
            (f"Example: <pre><!-- </pre> -->\n{APPROVE}\n</pre>", False),
            (f"x <pre><!-- </pre>\n{APPROVE}\n--></pre>", False),
            (f'Example: <pre><span title="</pre>">\n{APPROVE}\n</span></pre>', False),
            (f"Example: <pre>\\</pre>\n{APPROVE}\n</pre>", False),
            (f"Example: <pre><pre>x</pre>\n{APPROVE}\n</pre>", False),
        ))

    def test_inline_pre_flushes_unpaired_content(self):
        self.assert_html_command_cases((
            (f"Example: <pre>`</pre>`</pre>\n{APPROVE}\nUse `x`.", True),
            (f"Use the <pre> tag.\n{APPROVE}\nClose it with `</pre>`.", True),
            (f"Use the <pre> tag.\n{APPROVE}\nClose it with <!-- </pre> -->.", True),
            (f'Use the <pre> tag.\n{APPROVE}\n<a title="</pre>">link</a>', True),
            (f"Use the <pre> tag.\n{APPROVE}\n\\</pre>", True),
            (f"x <pre>a</pre>\n{APPROVE}", True),
            (f"Example: <pre><pre>x</pre>\n{APPROVE}", True),
        ))

    def test_markdown_container_exit_unwinds_blockquotes(self):
        self.assert_html_command_cases((
            (f"# <blockquote> tag\n{APPROVE}\n\nClose with </blockquote>", True),
            (f"The <blockquote> tag\n===\n{APPROVE}\n\nClose with </blockquote>", True),
            (f"- Open with <blockquote>\n\n{APPROVE}\n\n- Close with </blockquote>", True),
            (f"- Open with <blockquote>\n- Review:\n  {APPROVE}\n\nClose with </blockquote>", True),
            (f"- <div><blockquote>\n\n{APPROVE}\n\nClose with </blockquote>", True),
            (f"<div><blockquote>\n\n- Example:\n  {APPROVE}\n\n</blockquote></div>", False),
            (f"- Example: <blockquote>\n  {APPROVE}\n\n  </blockquote>", False),
        ))

    def test_unclosed_blockquote_flushes_at_eof(self):
        self.assert_html_command_cases(((f"<blockquote>\n{APPROVE}", True),))
