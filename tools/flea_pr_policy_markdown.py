"""Extract plain-text CodeRabbit commands from GitHub comment bodies."""

from bisect import bisect_left
from html.parser import HTMLParser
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
HTML_END = {"!--": re.compile(r"-->"), "?": re.compile(r"\?>"), "![CDATA[": re.compile(r"\]\]>")}
HTML_DECLARATION_END = re.compile(r">")
RAW_HTML_TAGS = ("pre", "script", "style", "textarea")
HTML_BREAK_TAGS = {
    "article", "aside", "blockquote", "br", "caption", "dd", "details", "div", "dl", "dt",
    "figcaption", "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "li",
    "main", "nav", "ol", "p", "section", "summary", "table", "td", "th", "tr", "ul",
}
HTML_REFERENCE = r"&(?=[a-zA-Z][-.a-zA-Z0-9]*;|#(?:[0-9]+|[xX][0-9a-fA-F]+);)"
HTML_TOKEN_START = re.compile(r"<|" + HTML_REFERENCE)
# Inline Markdown only passes complete tags to HTMLParser, whose tag syntax is more permissive.
INLINE_HTML_TOKEN_START = re.compile(
    r"<(?=!--|\?|!\[CDATA\[|![A-Z]|/[a-zA-Z][a-zA-Z0-9-]*\s*>|[a-zA-Z][a-zA-Z0-9-]*"
    r"""(?:\s+[a-zA-Z_:][a-zA-Z0-9_.:-]*(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`\x00\x01]+))?)*"""
    r"\s*/?>)|" + HTML_REFERENCE,
    re.ASCII,
)
ESCAPED_ANGLE = re.compile(r"\\\\|\\<")
MASK = "\x00"
INERT_MARKUP_MASK = "\x01"
RIGHT_BOUNDARY = rf"(?=\s|{INERT_MARKUP_MASK}|$)"
PARAGRAPH_BREAK = re.compile(r"\n(?:[ \t]*\n)+")
SENTENCE = re.compile(rf"(?=\S).*?(?:[.!?]{RIGHT_BOUNDARY}|\Z)", re.DOTALL)
BACKTICK_RUN = re.compile(r"`+")
CODERABBIT_COMMAND = re.compile(
    r"(?:^|[:;])[ \t]*(?:please[ \t]+)?@coderabbit(?:ai)?(?:[ \t]+|[ \t]*\n[ \t]*)"
    rf"(?:approve|resolve(?![ \t]+merge[ \t]+conflict\b)){RIGHT_BOUNDARY}", re.IGNORECASE | re.MULTILINE,
)


class VisibleHTML(HTMLParser):
    CDATA_CONTENT_ELEMENTS = RAW_HTML_TAGS

    def __init__(self, *, inline=False):
        self.token_start = INLINE_HTML_TOKEN_START if inline else HTML_TOKEN_START
        super().__init__(convert_charrefs=False)

    def reset(self):
        super().reset()
        self.parts = []
        self.in_raw = False
        self.interesting = self.token_start

    def clear_cdata_mode(self):
        super().clear_cdata_mode()
        # Incomplete character references are literal prose, even mid-block.
        self.interesting = self.token_start

    def mask(self, data):
        self.parts.append(INERT_MARKUP_MASK + ("\n" + INERT_MARKUP_MASK) * data.count("\n"))

    handle_comment = handle_pi = handle_decl = unknown_decl = mask

    def handle_entityref(self, name):
        self.parts.append(MASK)

    handle_charref = handle_entityref

    def handle_data(self, data):
        if self.in_raw:
            self.parts.append(("\n" + MASK) * data.count("\n"))
        else:
            self.parts.append(data)

    def handle_starttag(self, tag, attrs):
        if tag in RAW_HTML_TAGS:
            self.in_raw = True
            self.mask(self.get_starttag_text())
        elif not self.in_raw and tag in HTML_BREAK_TAGS:
            self.parts.append("\n")

    def handle_endtag(self, tag):
        if tag in RAW_HTML_TAGS:
            self.in_raw = False
        elif not self.in_raw and tag in HTML_BREAK_TAGS:
            self.parts.append("\n")

    def parse_endtag(self, i):
        was_raw = self.in_raw
        end = super().parse_endtag(i)
        if was_raw and not self.in_raw:
            self.parts.append(("\n" + MASK) * self.rawdata.count("\n", i, end))
        return end

    # Use the Markdown delimiters for inert constructs, including on Python
    # versions whose HTMLParser accepts a bare '>' to end a PI.
    def parse_inert(self, start, end_pattern, handler):
        match = end_pattern.search(self.rawdata, start)
        if not match:
            return -1
        handler(self.rawdata[start:match.start()])
        return match.end()

    def parse_comment(self, i, report=1):
        return self.parse_inert(i + 4, HTML_END["!--"], self.handle_comment)

    def parse_pi(self, i):
        return self.parse_inert(i + 2, HTML_END["?"], self.handle_pi)

    def parse_html_declaration(self, i):
        if self.rawdata[i:i + 9] == "<![CDATA[":
            return self.parse_inert(i + 9, HTML_END["![CDATA["], self.unknown_decl)
        return self.parse_inert(i + 2, HTML_DECLARATION_END, self.handle_decl)


def extract_html_text(block, *, inline=False):
    parser = VisibleHTML(inline=inline)
    parser.feed(block)
    # Incomplete inline markup is prose. A raw HTML block keeps masking it through EOF.
    if not parser.in_raw and (inline or parser.rawdata == "<"):
        parser.handle_data(parser.rawdata)
    elif parser.rawdata:
        parser.mask(parser.rawdata)
    return "".join(parser.parts)


def html_block_text(block):
    # Tag-only lines do not split the prose. Protect literal angles and backticks
    # from inline Markdown parsing after HTML extraction.
    text = PARAGRAPH_BREAK.sub("\n", extract_html_text(block))
    return text.replace("`", MASK).replace("<", MASK)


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
                        html_tail = bool(part.strip("\n " + MASK + INERT_MARKUP_MASK))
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
                            html_tail = bool(part.strip("\n " + MASK + INERT_MARKUP_MASK))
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


def has_coderabbit_command(body):
    text = "\n".join(command_text(body))
    for paragraph in PARAGRAPH_BREAK.split(text):
        plain = mask_inline_code(paragraph.strip("\n"))
        if "<" in plain:
            if "\\<" in plain:
                plain = ESCAPED_ANGLE.sub(lambda match: match[0].replace("<", MASK), plain)
            plain = PARAGRAPH_BREAK.sub("\n", extract_html_text(plain, inline=True))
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
