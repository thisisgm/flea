"""Extract visible paragraphs from GitHub comment bodies."""

from bisect import bisect_left
import re


from flea_pr_policy_html import (
    CODE_END, HTML_DECLARATION_END, HTML_END, MASK, RAW_HTML_END,
    VisibleText, abrupt_comment_end, scan_html_block,
)


FENCE_RUN = re.compile(r"`+|~+")
LIST_MARKER = re.compile(r"(?:[-+*]|([0-9]{1,9})[.)])(?= |$)")
QUOTE = re.compile(r" {0,3}> ?")
NONSPACE = re.compile(r"[^ ]")
THEMATIC_BREAK = re.compile(r"(?:-(?: *-){2,}|\*(?: *\*){2,}|_(?: *_){2,}) *")
ATX_HEADING = re.compile(r"#{1,6}(?: |$)")
SETEXT_UNDERLINE = re.compile(r"(?:-+|=+) *")
HTML_BLOCK = re.compile(
    r"<(?:(?P<special>!--|\?|(?-i:!\[CDATA\[)|(?-i:![A-Z]))|"
    r"(?P<raw>pre|script|style|textarea)(?=[ >]|$)|"
    r"/?(?:address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|"
    r"dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|"
    r"hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|"
    r"section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul)(?= |/?>|$)|"
    r"(?P<standalone>/[a-z][a-z0-9-]* *> *$|[a-z][a-z0-9-]*"
    r"""(?: +[a-z_:][a-z0-9_.:-]*(?: *= *(?:"[^"]*"|'[^']*'|[^ "'=<>`]+))?)* */?> *$))""",
    re.IGNORECASE | re.ASCII,
)


class MarkdownText:
    def __init__(self):
        self.visible = VisibleText()
        self.lines = []
        self.list_scopes = []

    def break_paragraph(self, heading=False):
        if self.lines:
            first_tag = self.visible.next_tag
            self.visible.scan_inline("\n".join(self.lines))
            self.lines.clear()
            if heading:
                self.visible.unwind(first_tag)
        self.visible.write("")

    def html_block(self, block):
        scan_html_block("\n".join(block), self.visible)
        self.break_paragraph()

    def html_tail(self, columns, end):
        tail = columns[end:].strip()
        if not tail:
            return False
        parts = self.visible.output
        start = len(parts)
        scan_html_block(tail, self.visible)
        if self.visible.output is parts and not any(part.strip("\n " + MASK) for part in parts[start:]):
            del parts[start:]
            return False
        self.visible.write("\n")
        return True

    def open_list_item(self, depth):
        self.break_paragraph()
        self.list_scopes.append((depth, self.visible.next_tag))

    def close_list_items(self, depth):
        if self.list_scopes and self.list_scopes[-1][0] >= depth:
            self.break_paragraph()
            while self.list_scopes and self.list_scopes[-1][0] >= depth:
                _, first_tag = self.list_scopes.pop()
            self.visible.unwind(first_tag)


def content_start(columns, start):
    match = NONSPACE.search(columns, start)
    return match.start() if match else len(columns)


def close_containers(containers, quote_levels, matched, output):
    output.close_list_items(matched)
    del containers[matched:]
    while quote_levels and quote_levels[-1] >= matched:
        quote_levels.pop()


def visible_paragraphs(body):
    output = MarkdownText()
    # List entries hold the content offset. Quote entries require a fresh marker.
    containers = []
    quote_levels = []
    fence = ""
    html_end = None
    html_block = None
    paragraph = empty_item = quoted = html_tail = False
    body = body.replace(CODE_END, MASK).replace("\r\n", "\n").replace("\r", "\n")
    for line in body.split("\n"):
        columns = line.expandtabs(4)
        end = len(columns)
        start = matched = 0
        indent = content_start(columns, start) if columns.startswith(" ") else 0
        in_quote = False
        for width in containers:
            if indent == end:
                # Blank lines can skip list indentation, but still need every quote prefix.
                next_quote = bisect_left(quote_levels, matched)
                matched = quote_levels[next_quote] if next_quote < len(quote_levels) else len(containers)
                break
            if width is None:
                quote = QUOTE.match(columns, start)
                if not quote:
                    break
                start = quote.end()
                indent = content_start(columns, start)
                in_quote = True
            elif start + width <= indent:
                start += width
            else:
                break
            matched += 1

        all_matched = matched == len(containers)
        join_html_tail = all_matched and html_tail
        html_tail = False
        if html_block is not None:
            if all_matched and indent < end:
                html_block.append(columns[start:])
                continue
            output.html_block(html_block)
            html_block = None

        if html_end is not None:
            if all_matched and (html_end or indent < end):
                if html_end and (match := html_end.search(columns, indent)):
                    html_end = None
                    if not in_quote:
                        html_tail = output.html_tail(columns, match.end())
                continue
            html_end = None

        if fence:
            if all_matched and indent - start <= 3 and columns.startswith(fence[0], indent):
                run = FENCE_RUN.match(columns, indent)
                rest = content_start(columns, run.end())
                if rest == end and run[0].startswith(fence):
                    fence = ""
            if all_matched:
                continue
            fence = ""

        if indent == end:
            close_containers(containers, quote_levels, matched, output)
            if all_matched and empty_item:
                containers.pop()
                output.close_list_items(len(containers))
            paragraph = empty_item = False
            output.break_paragraph()
            continue

        empty_item = False
        rule_start = None
        visible = True
        lazy = False
        while indent < end:
            leading = columns[indent]
            marker = None
            if indent - start <= 3:
                if all_matched and paragraph and leading in "-=" and SETEXT_UNDERLINE.fullmatch(columns, indent):
                    output.break_paragraph(heading=True)
                    paragraph = visible = False
                    break
                if leading in "-*_":
                    # Only the trailing run of one marker type can form a thematic break.
                    if rule_start is None:
                        last = columns.rstrip(" ")[-1]
                        rule_start = len(columns.rstrip(last + " ")) if last in "-*_" else end
                    if indent >= rule_start and THEMATIC_BREAK.fullmatch(columns, indent):
                        paragraph = visible = False
                        output.break_paragraph()
                        break
                if leading == "#" and ATX_HEADING.match(columns, indent):
                    if not all_matched:
                        close_containers(containers, quote_levels, matched, output)
                        all_matched = True
                    output.break_paragraph()
                    if not in_quote:
                        output.lines.append(line)
                        output.break_paragraph(heading=True)
                    paragraph = visible = False
                    break
                # Standalone tags cannot interrupt a paragraph in a matched container.
                if (leading == "<" and (html := HTML_BLOCK.match(columns, indent))
                        and (not (all_matched and paragraph) or not html["standalone"])):
                    if not all_matched:
                        close_containers(containers, quote_levels, matched, output)
                        all_matched = True
                    output.break_paragraph()
                    if special := html["special"]:
                        html_end = HTML_END.get(special, HTML_DECLARATION_END)
                    elif html["raw"]:
                        html_end = RAW_HTML_END
                    elif in_quote:
                        html_end = ""
                    else:
                        html_block = [columns[indent:]]
                    close = abrupt_comment_end(columns, indent) if special == "!--" else None
                    if html_end and (close or (match := html_end.search(columns, indent))):
                        html_end = None
                        if not in_quote:
                            html_tail = output.html_tail(columns, close or match.end())
                    paragraph = visible = False
                    break
                if leading in "`~":
                    run = FENCE_RUN.match(columns, indent)
                    if run.end() - indent >= 3 and (leading == "~" or columns.find("`", run.end()) == -1):
                        fence = run[0]
                        paragraph = visible = False
                        output.break_paragraph()
                        break
                if leading in "-+*0123456789":
                    marker = LIST_MARKER.match(columns, indent)
                if leading == ">":
                    close_containers(containers, quote_levels, matched, output)
                    output.break_paragraph()
                    quote_levels.append(matched)
                    containers.append(None)
                    matched += 1
                    in_quote = all_matched = True
                    paragraph = join_html_tail = False
                    start = indent + 1 + columns.startswith(" ", indent + 1)
                    indent = content_start(columns, start)
                    continue

            if marker and (not all_matched or not paragraph
                           or (marker.end() < end and (marker[1] is None or int(marker[1]) == 1))):
                if not all_matched:
                    close_containers(containers, quote_levels, matched, output)
                marker_end = marker.end()
                indent = content_start(columns, marker_end)
                empty_item = indent == end
                padding = indent - marker_end
                child_start = marker_end + (padding if not empty_item and padding <= 4 else 1)
                output.open_list_item(matched)
                containers.append(child_start - start)
                matched += 1
                all_matched = True
                paragraph = join_html_tail = False
                start = child_start
                continue

            # Lazy continuation can omit a quote or indentation, but cannot start a block.
            lazy = paragraph and not all_matched
            visible = paragraph or indent - start < 4
            if visible and not paragraph and not join_html_tail:
                output.break_paragraph()
            paragraph = visible
            break
        else:
            visible = False

        if not lazy:
            if not all_matched:
                close_containers(containers, quote_levels, matched, output)
            quoted = in_quote
        if visible and not quoted:
            output.lines.append(line)

    if html_block is not None:
        output.html_block(html_block)
    output.close_list_items(0)
    output.break_paragraph()
    yield from output.visible.paragraphs()
