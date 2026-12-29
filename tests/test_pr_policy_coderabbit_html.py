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
