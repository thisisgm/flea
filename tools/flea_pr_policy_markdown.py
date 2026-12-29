"""Extract visible paragraphs from GitHub comment bodies."""

from bisect import bisect_left
import re


from flea_pr_policy_html import (
    CODE_END, HTML_DECLARATION_END, HTML_END, MASK, RAW_HTML_END,
    InlineHTML, abrupt_comment_end, html_block_text,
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
                    close = abrupt_comment_end(columns, indent) if special == "!--" else None
                    if html_end and (close or (match := html_end.search(columns, indent))):
                        html_end = None
                        if not in_quote:
                            part = html_closing_text(columns, close or match.end())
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


def visible_paragraphs(body):
    return InlineHTML().paragraphs("\n".join(command_text(body.replace(CODE_END, MASK))))
