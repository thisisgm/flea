"""Extract visible paragraphs from GitHub comment bodies."""

from bisect import bisect_left
from html.parser import HTMLParser
from itertools import chain, groupby
import re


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
RAW_HTML_END = re.compile(r"</(?:pre|script|style|textarea)>", re.IGNORECASE | re.ASCII)
INLINE_PRE_END = re.compile(r"</pre\s*>", re.IGNORECASE | re.ASCII)
HTML_END = {"!--": re.compile(r"-->"), "?": re.compile(r"\?>"), "![CDATA[": re.compile(r"\]\]>")}
HTML_DECLARATION_END = re.compile(r">")
RAW_HTML_TAGS = ("pre", "script", "style", "textarea")
HTML_BREAK_TAGS = {
    "address", "article", "aside", "blockquote", "br", "caption", "center", "dd", "details",
    "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form",
    "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "legend", "li", "main",
    "menu", "nav", "ol", "optgroup", "option", "p", "pre", "search", "section", "summary", "table",
    "tbody", "td", "tfoot", "th", "thead", "tr", "ul",
}
HTML_REFERENCE = r"&(?=[a-zA-Z][-.a-zA-Z0-9]*;|#(?:[0-9]+|[xX][0-9a-fA-F]+);)"
HTML_TOKEN_START = re.compile(r"<|" + HTML_REFERENCE)
# Inline Markdown only passes complete tags to HTMLParser, whose tag syntax is more permissive.
INLINE_HTML_TOKEN_START = re.compile(
    r"<(?=!--|\?|!\[CDATA\[|![A-Z]|/[a-zA-Z][a-zA-Z0-9-]*\s*>|[a-zA-Z][a-zA-Z0-9-]*"
    r"""(?:\s+[a-zA-Z_:][a-zA-Z0-9_.:-]*(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`\x00]+))?)*"""
    r"\s*/?>)|" + HTML_REFERENCE,
    re.ASCII,
)
ESCAPED_ANGLE = re.compile(r"\\\\|\\<")
MASK = "\x00"
PARAGRAPH_BREAK = re.compile(r"\n(?:[ \t]*\n)+")
BACKTICK_RUN = re.compile(r"`+")


class VisibleHTML(HTMLParser):
    CDATA_CONTENT_ELEMENTS = RAW_HTML_TAGS

    def __init__(self, *, inline=False):
        self.inline = inline
        self.output = self.parts = []
        self.quoted = []
        self.quote_depth = 0
        if inline:
            self.CDATA_CONTENT_ELEMENTS = self.RCDATA_CONTENT_ELEMENTS = ()
        self.token_start = INLINE_HTML_TOKEN_START if inline else HTML_TOKEN_START
        super().__init__(convert_charrefs=False)

    def reset(self):
        super().reset()
        self.in_raw = False
        self.missing_inert_ends = set()
        self.interesting = self.token_start

    def clear_cdata_mode(self):
        super().clear_cdata_mode()
        # Incomplete character references are literal prose, even mid-block.
        self.interesting = self.token_start

    def handle_entityref(self, name):
        self.handle_data(MASK)

    handle_charref = handle_entityref

    def handle_data(self, data):
        if data and not self.in_raw:
            self.output.append(data if self.inline else data.replace("`", MASK).replace("<", MASK))

    def handle_starttag(self, tag, attrs):
        if self.in_raw:
            return
        self.in_raw = tag in self.CDATA_CONTENT_ELEMENTS
        if tag == "blockquote":
            self.handle_blockquote(closing=False)
        elif self.in_raw or tag in HTML_BREAK_TAGS:
            self.output.append("\n")

    def handle_endtag(self, tag):
        if self.in_raw:
            if tag not in self.CDATA_CONTENT_ELEMENTS:
                return
            self.in_raw = False
        elif tag == "blockquote":
            self.handle_blockquote(closing=True)
            return
        elif tag not in HTML_BREAK_TAGS:
            return
        self.output.append("\n")

    def handle_blockquote(self, *, closing):
        # Pass raw HTML quote tags through to the paragraph scanner in source order.
        if not self.inline:
            self.parts.append("\n</blockquote>" if closing else "\n<blockquote>")
            return
        if closing:
            self.quote_depth = max(0, self.quote_depth - 1)
            if not self.quote_depth:
                self.quoted.clear()
                self.output = self.parts
        self.output.append("\n")
        if not closing:
            self.quote_depth += 1
            self.output = self.quoted

    def parse_starttag(self, i):
        end = super().parse_starttag(i)
        if self.inline and end > i and self.lasttag == "pre" and self.rawdata[end - 2:end] != "/>":
            if match := self.inert_end(end, INLINE_PRE_END):
                self.output.append("\n")
                return match.end()
        return end

    def inert_end(self, start, end_pattern):
        # Each parser receives one complete block or paragraph in a single feed.
        if end_pattern not in self.missing_inert_ends:
            if match := end_pattern.search(self.rawdata, start):
                return match
            self.missing_inert_ends.add(end_pattern)

    def parse_inert(self, i, opener_length, end_pattern):
        if match := self.inert_end(i + opener_length, end_pattern):
            return match.end()
        if not self.inline:
            return -1
        self.handle_data("<")
        return i + 1

    def parse_comment(self, i, report=1):
        return self.parse_inert(i, 4, HTML_END["!--"])

    def parse_pi(self, i):
        return self.parse_inert(i, 2, HTML_END["?"])

    def parse_html_declaration(self, i):
        if self.rawdata[i:i + 9] == "<![CDATA[":
            return self.parse_inert(i, 9, HTML_END["![CDATA["])
        return self.parse_inert(i, 2, HTML_DECLARATION_END)

    def scan(self, block):
        self.reset()
        self.feed(block)
        # The parser can leave incomplete markup buffered after the single feed.
        if self.inline or self.rawdata == "<":
            self.handle_data(self.rawdata)


def html_block_text(block):
    parser = VisibleHTML()
    parser.scan(block)
    return PARAGRAPH_BREAK.sub("\n", "".join(parser.parts))


def html_closing_text(columns, end):
    tail = columns[end:]
    text = html_block_text(tail).strip(" \n") if tail.strip() else ""
    return "\n" + text if text else ""


def content_start(columns, start):
    match = NONSPACE.search(columns, start)
    return match.start() if match else len(columns)


def close_containers(containers, quote_levels, matched):
    del containers[matched:]
    while quote_levels and quote_levels[-1] >= matched:
        quote_levels.pop()


def command_text(body):
    # List entries hold the content offset. Quote entries require a fresh marker.
    containers = []
    quote_levels = []
    fence = ""
    html_end = None
    html_block = None
    paragraph = empty_item = quoted = html_tail = False
    for line in body.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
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
            yield html_block_text("\n".join(html_block))
            yield ""
            html_block = None

        if html_end is not None:
            if all_matched and (html_end or indent < end):
                part = ""
                if html_end and (match := html_end.search(columns, indent)):
                    html_end = None
                    if not in_quote:
                        part = html_closing_text(columns, match.end())
                        html_tail = bool(part.strip("\n " + MASK))
                yield part
                continue
            html_end = None

        if fence:
            if all_matched and indent - start <= 3 and columns.startswith(fence[0], indent):
                run = FENCE_RUN.match(columns, indent)
                rest = content_start(columns, run.end())
                if rest == end and run[0].startswith(fence):
                    fence = ""
            if all_matched:
                yield ""
                continue
            fence = ""

        if indent == end:
            close_containers(containers, quote_levels, matched)
            if all_matched and empty_item:
                containers.pop()
            paragraph = empty_item = False
            yield ""
            continue

        empty_item = False
        rule_start = None
        visible = True
        lazy = False
        part = ""
        while indent < end:
            leading = columns[indent]
            marker = None
            if indent - start <= 3:
                if all_matched and paragraph and leading in "-=" and SETEXT_UNDERLINE.fullmatch(columns, indent):
                    paragraph = False
                    break
                if leading in "-*_":
                    # Only the trailing run of one marker type can form a thematic break.
                    if rule_start is None:
                        last = columns.rstrip(" ")[-1]
                        rule_start = len(columns.rstrip(last + " ")) if last in "-*_" else end
                    if indent >= rule_start and THEMATIC_BREAK.fullmatch(columns, indent):
                        paragraph = False
                        break
                if leading == "#" and ATX_HEADING.match(columns, indent):
                    paragraph = False
                    yield ""
                    break
                # Standalone tags cannot interrupt a paragraph in a matched container.
                if (leading == "<" and (html := HTML_BLOCK.match(columns, indent))
                        and (not (all_matched and paragraph) or not html["standalone"])):
                    if special := html["special"]:
                        html_end = HTML_END.get(special, HTML_DECLARATION_END)
                    elif html["raw"]:
                        html_end = RAW_HTML_END
                    elif in_quote:
                        html_end = ""
                    else:
                        html_block = [columns[indent:]]
                    if not in_quote:
                        yield ""
                    if html_end and (match := html_end.search(columns, indent)):
                        html_end = None
                        if not in_quote:
                            part = html_closing_text(columns, match.end())
                            html_tail = bool(part.strip("\n " + MASK))
                    paragraph = visible = False
                    break
                if leading in "`~":
                    run = FENCE_RUN.match(columns, indent)
                    if run.end() - indent >= 3 and (leading == "~" or columns.find("`", run.end()) == -1):
                        fence = run[0]
                        paragraph = visible = False
                        break
                if leading in "-+*0123456789":
                    marker = LIST_MARKER.match(columns, indent)
                if leading == ">":
                    close_containers(containers, quote_levels, matched)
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
                    close_containers(containers, quote_levels, matched)
                marker_end = marker.end()
                indent = content_start(columns, marker_end)
                empty_item = indent == end
                padding = indent - marker_end
                child_start = marker_end + (padding if not empty_item and padding <= 4 else 1)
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
                yield ""
            paragraph = visible
            break
        else:
            visible = False

        if not lazy:
            if not all_matched:
                close_containers(containers, quote_levels, matched)
            quoted = in_quote
        yield part or (line if visible and not quoted else "")

    if html_block is not None:
        yield html_block_text("\n".join(html_block))


def mask_inline_code(paragraph):
    runs = list(BACKTICK_RUN.finditer(paragraph))
    next_run = {}
    closers = {}
    for run in reversed(runs):
        width = run.end() - run.start()
        if width in next_run:
            closers[run.start()] = next_run[width]
        next_run[width] = run.end()

    # Equal-length runs pair in order, without backtracking through unmatched delimiters.
    parts = []
    pos = 0
    for run in runs:
        start = run.start()
        if start >= pos and start in closers:
            end = closers[start]
            parts.extend((paragraph[pos:start], MASK + ("\n" + MASK) * paragraph.count("\n", start, end)))
            pos = end
    parts.append(paragraph[pos:])
    return "".join(parts)


def visible_paragraphs(body):
    parser = VisibleHTML(inline=True)
    for paragraph in PARAGRAPH_BREAK.split("\n".join(command_text(body))):
        plain = mask_inline_code(paragraph.strip("\n"))
        if "<" in plain:
            if "\\<" in plain:
                plain = ESCAPED_ANGLE.sub(lambda match: match[0].replace("<", MASK), plain)
            parser.scan(plain)
        else:
            parser.handle_data(plain)
        # An empty part separates paragraphs, even when a quote spans them.
        parser.output.append("")
    for visible, parts in groupby(chain(parser.parts, parser.quoted), key=bool):
        if visible:
            yield PARAGRAPH_BREAK.sub("\n", "".join(parts))
