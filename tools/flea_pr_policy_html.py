"""Extract visible text and blockquote boundaries from comment HTML."""

from html.parser import HTMLParser
from itertools import chain, groupby
import re


RAW_HTML_TAGS = ("pre", "script", "style", "textarea")
RAW_HTML_END = re.compile(r"</(?:pre|script|style|textarea)>", re.IGNORECASE | re.ASCII)
HTML_END = {"!--": re.compile(r"-->"), "?": re.compile(r"\?>"), "![CDATA[": re.compile(r"\]\]>")}
HTML_DECLARATION_END = re.compile(r">")
VOID_TAGS = {
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
}
BREAK_TAGS = {
    "address", "article", "aside", "blockquote", "br", "caption", "center", "dd", "details",
    "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form",
    "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "legend", "li", "main",
    "menu", "nav", "ol", "optgroup", "option", "p", "pre", "search", "section", "summary", "table",
    "tbody", "td", "tfoot", "th", "thead", "tr", "ul",
}
REFERENCE = r"(?:[a-zA-Z][-.a-zA-Z0-9]*|#(?:[0-9]+|[xX][0-9a-fA-F]+));"
BLOCK_TOKEN = re.compile(r"<|&(?=" + REFERENCE + ")")
INLINE_TOKEN = re.compile(
    r"(?P<escape>\\[\\<`])|(?P<ticks>`+)|(?P<reference>&" + REFERENCE + r")|<(?=/?[a-zA-Z]|!--|\?|!)",
)
SPECIAL_OPEN = re.compile(r"<(!--|\?|!\[CDATA\[|![A-Z])")
TAG_NAME = re.compile(r"[a-zA-Z][a-zA-Z0-9-]*")
TAG_ATTRIBUTE = re.compile(
    r"""\s+[a-zA-Z_:][a-zA-Z0-9_.:-]*(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`\x00]+))?""",
    re.ASCII,
)
START_TAG_END = re.compile(r"\s*/?>", re.ASCII)
END_TAG_END = re.compile(r"\s*>", re.ASCII)
BACKTICK_RUN = re.compile(r"`+")
PARAGRAPH_BREAK = re.compile(r"\n(?:[ \t]*\n)+")
MASK = "\x00"
CODE_END = "\x01"


def abrupt_comment_end(text, start):
    if text.startswith("<!-->", start):
        return start + 5
    if text.startswith("<!--->", start):
        return start + 6


def inert_end(text, start, terminator, misses):
    # A failed search rules out this terminator for the rest of the input.
    if terminator not in misses:
        if match := terminator.search(text, start):
            return match.end()
        misses.add(terminator)


class VisibleHTML(HTMLParser):
    CDATA_CONTENT_ELEMENTS = RAW_HTML_TAGS

    def __init__(self, visible):
        self.visible = visible
        self.in_raw = False
        self.misses = set()
        super().__init__(convert_charrefs=False)
        self.interesting = BLOCK_TOKEN

    def clear_cdata_mode(self):
        super().clear_cdata_mode()
        self.interesting = BLOCK_TOKEN

    def handle_entityref(self, name):
        self.handle_data(MASK)

    handle_charref = handle_entityref

    def handle_data(self, data):
        if data and not self.in_raw:
            self.visible.write(data)

    def handle_starttag(self, tag, attrs):
        if self.in_raw:
            return
        self.in_raw = tag in RAW_HTML_TAGS
        if self.in_raw:
            self.visible.write("\n")
        elif TAG_NAME.fullmatch(tag):
            self.visible.start_tag(tag)

    def handle_endtag(self, tag):
        if self.in_raw:
            if tag not in RAW_HTML_TAGS:
                return
            self.in_raw = False
            self.visible.write("\n")
        elif tag == "pre":
            self.visible.write("\n")
        elif tag not in RAW_HTML_TAGS and TAG_NAME.fullmatch(tag):
            self.visible.end_tag(tag)

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if self.in_raw and tag in RAW_HTML_TAGS:
            self.set_cdata_mode(tag)

    def parse_inert(self, i, opener_length, terminator):
        if self.rawdata.startswith("<!--", i) and (end := abrupt_comment_end(self.rawdata, i)):
            return end
        return inert_end(self.rawdata, i + opener_length, terminator, self.misses) or -1

    def parse_comment(self, i, report=1):
        return self.parse_inert(i, 4, HTML_END["!--"])

    def parse_pi(self, i):
        return self.parse_inert(i, 2, HTML_END["?"])

    def parse_html_declaration(self, i):
        if self.rawdata.startswith("<![CDATA[", i):
            return self.parse_inert(i, 9, HTML_END["![CDATA["])
        return self.parse_inert(i, 2, HTML_DECLARATION_END)


def scan_html_block(block, visible):
    parser = VisibleHTML(visible)
    parser.feed(block)
    # An incomplete tag stays buffered. A lone angle bracket remains visible.
    if parser.rawdata == "<":
        parser.handle_data(parser.rawdata)


def code_span_ends(text):
    ends = {}
    next_run = {}
    for run in reversed(list(BACKTICK_RUN.finditer(text))):
        start, end = run.span()
        width = end - start
        if width in next_run:
            ends[start] = next_run[width]
        # An escaped first tick can leave a shorter opening run.
        if width > 1 and width - 1 in next_run:
            ends[start + 1] = next_run[width - 1]
        next_run[width] = end
    return ends


def start_tag_end(text, pos, misses):
    # Failed attribute suffixes can be shared by tags encountered inside quoted values.
    checked = []
    while pos not in misses:
        if end := START_TAG_END.match(text, pos):
            return end.end()
        checked.append(pos)
        attr = TAG_ATTRIBUTE.match(text, pos)
        if not attr:
            break
        pos = attr.end()
    misses.update(checked)


class VisibleText:
    def __init__(self):
        self.parts = self.output = []
        self.quoted = []
        self.quote_starts = []
        self.open_tags = []
        self.tag_positions = {}
        self.next_tag = 0

    def write(self, text):
        self.output.append(text)

    def start_tag(self, tag):
        if tag in BREAK_TAGS:
            self.output.append("\n")
        if tag not in VOID_TAGS:
            previous = self.tag_positions.get(tag)
            self.tag_positions[tag] = len(self.open_tags)
            self.open_tags.append((tag, previous, self.next_tag))
            self.next_tag += 1
        if tag == "blockquote":
            self.quote_starts.append(len(self.quoted))
            self.output = self.quoted

    def end_tag(self, tag):
        if (position := self.tag_positions.get(tag)) is not None:
            self.unwind(self.open_tags[position][2])
        if tag in BREAK_TAGS:
            self.output.append("\n")

    def unwind(self, first_tag):
        # Tag numbers survive explicit closes that cross a Markdown container boundary.
        while self.open_tags and self.open_tags[-1][2] >= first_tag:
            opened, previous, _ = self.open_tags.pop()
            if previous is None:
                del self.tag_positions[opened]
            else:
                self.tag_positions[opened] = previous
            if opened == "blockquote":
                del self.quoted[self.quote_starts.pop():]
        if not self.quote_starts:
            self.output = self.parts

    def scan_inline(self, text):
        for fragment in without_paired_pre(inline_tokens(text)):
            if isinstance(fragment, str):
                self.output.append(fragment)
            else:
                tag, closing = fragment
                if closing:
                    self.end_tag(tag)
                else:
                    self.start_tag(tag)

    def paragraphs(self):
        for visible, parts in groupby(chain(self.parts, self.quoted), key=bool):
            if visible:
                yield PARAGRAPH_BREAK.sub("\n", "".join(parts))


def inline_tokens(text):
    code_ends = code_span_ends(text) if "`" in text else {}
    inert_misses = set()
    tag_misses = set()
    pos = 0
    while token := INLINE_TOKEN.search(text, pos):
        start, end = token.span()
        if pos < start:
            yield text[pos:start]
        if token["ticks"] and (close := code_ends.get(start)):
            yield CODE_END
            end = close
        elif token["escape"]:
            yield token[0].replace("<", MASK)
        elif token["reference"]:
            yield MASK
        elif token[0] == "<":
            end, fragment = inline_tag(text, start, inert_misses, tag_misses)
            if fragment is not None:
                yield fragment
        else:
            yield token[0]
        pos = end
    if pos < len(text):
        yield text[pos:]


def inline_tag(text, start, inert_misses, tag_misses):
    if special := SPECIAL_OPEN.match(text, start):
        terminator = HTML_END.get(special[1], HTML_DECLARATION_END)
        end = abrupt_comment_end(text, start) or inert_end(text, special.end(), terminator, inert_misses)
        if end:
            return end, None
    else:
        closing = text.startswith("</", start)
        if name := TAG_NAME.match(text, start + 1 + closing):
            tag = name[0].lower()
            if closing:
                if end := END_TAG_END.match(text, name.end()):
                    return end.end(), (tag, True)
            elif end := start_tag_end(text, name.end(), tag_misses):
                return end, (tag, False)
    return start + 1, "<"


def without_paired_pre(tokens):
    pending = []
    starts = []
    for fragment in tokens:
        if fragment == ("pre", False):
            starts.append(len(pending))
            pending.append("\n")
        elif fragment == ("pre", True) and starts:
            del pending[starts.pop() + 1:]
            pending.append("\n")
            if not starts:
                yield from pending
                pending.clear()
        elif starts:
            pending.append(fragment)
        else:
            yield fragment
    yield from pending
