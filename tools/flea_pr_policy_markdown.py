"""Extract plain-text CodeRabbit commands from GitHub comment bodies."""

import re


FENCE = re.compile(r" {0,3}(`{3,}|~{3,})(.*)")
LIST_MARKER = re.compile(r" {0,3}(?:[-+*]|([0-9]{1,9})[.)])(?:( {1,4})(?=[^ ])|(?= *$))")
THEMATIC_BREAK = re.compile(r" {0,3}(?:-(?: *-){2,}|\*(?: *\*){2,}|_(?: *_){2,}) *")
ATX_HEADING = re.compile(r" {0,3}#{1,6}(?: |$)")
SETEXT_UNDERLINE = re.compile(r" {0,3}(?:-+|=+) *$")
PARAGRAPH_BREAK = re.compile(r"\n(?:[ \t]*\n)+")
SENTENCE = re.compile(r"(?=\S).*?(?:[.!?](?=\s|$)|\Z)", re.DOTALL)
BACKTICK_RUN = re.compile(r"`+")
CODERABBIT_COMMAND = re.compile(
    r"(?:^|[:;])[ \t]*(?:please[ \t]+)?@coderabbit(?:ai)?(?:[ \t]+|[ \t]*\n[ \t]*)"
    r"(?:approve|resolve(?![ \t]+merge[ \t]+conflict\b))(?=\s|$)", re.IGNORECASE | re.MULTILINE,
)


def command_text(body):
    list_indents = [0]
    fence = ""
    paragraph = empty_item = False
    for line in body.replace("\r\n", "\n").split("\n"):
        columns = line.expandtabs(4)
        content = columns.lstrip(" ")
        if not content:
            if empty_item:
                list_indents.pop()
            paragraph = empty_item = False
            yield ""
            continue
        empty_item = False
        indent = len(columns) - len(content)
        while indent < list_indents[-1]:
            list_indents.pop()
            fence = ""
            paragraph = False

        start = list_indents[-1]
        if fence:
            match = FENCE.fullmatch(columns, start)
            if match and match[1].startswith(fence) and not match[2].strip(" "):
                fence = ""
            yield ""
            continue

        # A thematic break can only start within the trailing run of one marker type.
        last = content.rstrip(" ")[-1]
        rule_start = len(columns.rstrip(last + " ")) if last in "-*_" else len(columns)
        while not (thematic := start >= rule_start and THEMATIC_BREAK.fullmatch(columns, start)):
            marker = LIST_MARKER.match(columns, start)
            if not marker:
                break
            number, padding = marker.groups()
            if paragraph and (padding is None or (number is not None and int(number) != 1)):
                break
            empty_item = padding is None
            start = marker.end() + (1 if empty_item else 0)
            list_indents.append(start)
            paragraph = False
        match = FENCE.fullmatch(columns, start)
        if match and (match[1][0] == "~" or "`" not in match[2]):
            fence = match[1]
            paragraph = False
            yield ""
        elif not paragraph and columns.startswith("    ", start):
            yield ""
        else:
            content = columns[start:].lstrip(" ")
            quoted = content.startswith(">")
            paragraph = (bool(content) and not quoted and not thematic
                         and not ATX_HEADING.match(columns, start)
                         and not (paragraph and SETEXT_UNDERLINE.match(columns, start)))
            yield "" if quoted else line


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
            if start == 0 or plain[start - 1] != "\n":
                return True
            while sentence is None or sentence.end() <= start:
                sentence = next(sentences)
            # A soft break preserves preceding prose in the same question.
            if sentence.start() >= start or plain[sentence.end() - 1] != "?":
                return True
    return False
