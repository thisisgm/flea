"""Extract plain-text CodeRabbit commands from GitHub comment bodies."""

from bisect import bisect_left
import re


FENCE_RUN = re.compile(r"`+|~+")
LIST_MARKER = re.compile(r"(?:[-+*]|([0-9]{1,9})[.)])(?= |$)")
QUOTE = re.compile(r" {0,3}> ?")
NONSPACE = re.compile(r"[^ ]")
THEMATIC_BREAK = re.compile(r"(?:-(?: *-){2,}|\*(?: *\*){2,}|_(?: *_){2,}) *")
ATX_HEADING = re.compile(r"#{1,6}(?: |$)")
SETEXT_UNDERLINE = re.compile(r"(?:-+|=+) *")
HTML_BLOCK = re.compile(
    r"<(?:(?P<special>!--|\?|!\[CDATA\[|(?-i:![A-Z]))|(?P<raw>pre|script|style|textarea)(?=[ >]|$)|"
    r"/?(?:address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|"
    r"dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|"
    r"hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|"
    r"section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul)(?= |/?>|$)|"
    r"(?P<standalone>/[a-z][a-z0-9-]* *> *$|[a-z][a-z0-9-]*"
    r"""(?: +[a-z_:][a-z0-9_.:-]*(?: *= *(?:"[^"]*"|'[^']*'|[^ "'=<>`]+))?)* */?> *$))""",
    re.IGNORECASE | re.ASCII,
)
RAW_HTML_END = re.compile(r"</(?:pre|script|style|textarea)>", re.IGNORECASE | re.ASCII)
HTML_END = {"!--": re.compile(r"-->"), "?": re.compile(r"\?>"), "![cdata[": re.compile(r"\]\]>")}
HTML_DECLARATION_END = re.compile(r">")
PARAGRAPH_BREAK = re.compile(r"\n(?:[ \t]*\n)+")
SENTENCE = re.compile(r"(?=\S).*?(?:[.!?](?=\s|$)|\Z)", re.DOTALL)
BACKTICK_RUN = re.compile(r"`+")
CODERABBIT_COMMAND = re.compile(
    r"(?:^|[:;])[ \t]*(?:please[ \t]+)?@coderabbit(?:ai)?(?:[ \t]+|[ \t]*\n[ \t]*)"
    r"(?:approve|resolve(?![ \t]+merge[ \t]+conflict\b))(?=\s|$)", re.IGNORECASE | re.MULTILINE,
)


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
    paragraph = empty_item = quoted = html_prose = False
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
        if not all_matched or indent == end:
            html_prose = False
        if html_end is not None:
            if all_matched and (html_end or indent < end):
                if html_end and html_end.search(columns, indent):
                    html_end = None
                yield ""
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
                        html_end = HTML_END.get(special.lower(), HTML_DECLARATION_END)
                    elif html["raw"]:
                        html_end = RAW_HTML_END
                    elif in_quote:
                        html_end = ""
                    else:
                        # Type 6 and 7 blocks can contain visible prose until a blank line.
                        html_prose = True
                    if html_end and html_end.search(columns, indent):
                        html_end = None
                    paragraph = visible = False
                    break
                if leading in "`~":
                    run = FENCE_RUN.match(columns, indent)
                    if run.end() - indent >= 3 and (leading == "~" or columns.find("`", run.end()) == -1):
                        fence = run[0]
                        paragraph = visible = html_prose = False
                        break
                if leading in "-+*0123456789":
                    marker = LIST_MARKER.match(columns, indent)
                if leading == ">":
                    close_containers(containers, quote_levels, matched)
                    quote_levels.append(matched)
                    containers.append(None)
                    matched += 1
                    in_quote = all_matched = True
                    paragraph = html_prose = False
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
                paragraph = html_prose = False
                start = child_start
                continue

            # Lazy continuation can omit a quote or indentation, but cannot start a block.
            lazy = paragraph and not all_matched
            visible = paragraph or html_prose or indent - start < 4
            if visible and not paragraph:
                yield ""
            paragraph = visible
            break
        else:
            visible = False

        if not lazy:
            if not all_matched:
                close_containers(containers, quote_levels, matched)
            quoted = in_quote
        yield "" if quoted or not visible else line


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
            parts.extend((paragraph[pos:start], "\x00" + "\n\x00" * paragraph.count("\n", start, end)))
            pos = end
    parts.append(paragraph[pos:])
    return "".join(parts)


def has_coderabbit_command(body):
    text = "\n".join(command_text(body))
    for paragraph in PARAGRAPH_BREAK.split(text):
        plain = mask_inline_code(paragraph.strip("\n"))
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
