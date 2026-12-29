"""Extract visible text and blockquote boundaries from comment HTML."""

from html.parser import HTMLParser
from itertools import chain, groupby
import re


RAW_HTML_TAGS = ("pre", "script", "style", "textarea")
RAW_HTML_END = re.compile(r"</(?:pre|script|style|textarea)>", re.IGNORECASE | re.ASCII)
INLINE_PRE_END = re.compile(r"</pre\s*>", re.IGNORECASE | re.ASCII)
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

    def __init__(self):
        self.parts = []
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
            self.parts.append(data.replace("`", MASK).replace("<", MASK))

    def handle_starttag(self, tag, attrs):
        if self.in_raw:
            return
        self.in_raw = tag in RAW_HTML_TAGS
        if self.in_raw or (tag in VOID_TAGS and tag in BREAK_TAGS):
            self.parts.append("\n")
        elif tag not in VOID_TAGS and TAG_NAME.fullmatch(tag):
            # Preserve structural tags for the quote stack shared by blocks and paragraphs.
            self.parts.append(f"<{tag}>")

    def handle_endtag(self, tag):
        if self.in_raw:
            if tag not in RAW_HTML_TAGS:
                return
            self.in_raw = False
            self.parts.append("\n")
        elif tag == "pre" or (tag in VOID_TAGS and tag in BREAK_TAGS):
            self.parts.append("\n")
        elif tag not in VOID_TAGS and tag not in RAW_HTML_TAGS and TAG_NAME.fullmatch(tag):
            self.parts.append(f"</{tag}>")

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag in VOID_TAGS:
            self.handle_endtag(tag)
        elif self.in_raw:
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


def html_block_text(block):
    parser = VisibleHTML()
    parser.feed(block)
    # An incomplete tag stays buffered. A lone angle bracket remains visible.
    if parser.rawdata == "<":
        parser.handle_data(parser.rawdata)
    return PARAGRAPH_BREAK.sub("\n", "".join(parser.parts))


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


class InlineHTML:
    def __init__(self):
        self.parts = self.output = []
        self.quoted = []
        self.quote_starts = []
        self.open_tags = []
        self.tag_positions = {}

    def start_tag(self, tag):
        if tag in BREAK_TAGS:
            self.output.append("\n")
        if tag not in VOID_TAGS:
            previous = self.tag_positions.get(tag)
            self.tag_positions[tag] = len(self.open_tags)
            self.open_tags.append((tag, previous))
        if tag == "blockquote":
            self.quote_starts.append(len(self.quoted))
            self.output = self.quoted

    def end_tag(self, tag):
        if (position := self.tag_positions.get(tag)) is not None:
            while len(self.open_tags) > position:
                opened, previous = self.open_tags.pop()
                if previous is None:
                    del self.tag_positions[opened]
                else:
                    self.tag_positions[opened] = previous
                if opened == "blockquote":
                    del self.quoted[self.quote_starts.pop():]
            if not self.quote_starts:
                self.output = self.parts
        if tag in BREAK_TAGS:
            self.output.append("\n")

    def scan(self, text):
        code_ends = code_span_ends(text) if "`" in text else {}
        inert_misses = set()
        tag_misses = set()
        pos = 0
        while token := INLINE_TOKEN.search(text, pos):
            start, end = token.span()
            if pos < start:
                self.output.append(text[pos:start])
            if token["ticks"] and (close := code_ends.get(start)):
                self.output.append((MASK + "\n") * text.count("\n", start, close) + CODE_END)
                end = close
            elif token["escape"]:
                self.output.append(token[0].replace("<", MASK))
            elif token["reference"]:
                self.output.append(MASK)
            elif token[0] == "<":
                end = self.scan_tag(text, start, inert_misses, tag_misses)
            else:
                self.output.append(token[0])
            pos = end
        if pos < len(text):
            self.output.append(text[pos:])

    def scan_tag(self, text, start, inert_misses, tag_misses):
        if special := SPECIAL_OPEN.match(text, start):
            terminator = HTML_END.get(special[1], HTML_DECLARATION_END)
            end = abrupt_comment_end(text, start) or inert_end(text, special.end(), terminator, inert_misses)
            if end:
                return end
        else:
            closing = text.startswith("</", start)
            if name := TAG_NAME.match(text, start + 1 + closing):
                tag = name[0].lower()
                if closing:
                    if end := END_TAG_END.match(text, name.end()):
                        self.end_tag(tag)
                        return end.end()
                elif end := start_tag_end(text, name.end(), tag_misses):
                    if tag == "pre" and (close := inert_end(text, end, INLINE_PRE_END, inert_misses)):
                        self.output.append("\n")
                        return close
                    self.start_tag(tag)
                    return end
        self.output.append("<")
        return start + 1

    def paragraphs(self, text):
        for paragraph in PARAGRAPH_BREAK.split(text):
            self.scan(paragraph.strip("\n"))
            # An empty part separates paragraphs, even when a quote spans them.
            self.output.append("")
        for visible, parts in groupby(chain(self.parts, self.quoted), key=bool):
            if visible:
                yield PARAGRAPH_BREAK.sub("\n", "".join(parts))
