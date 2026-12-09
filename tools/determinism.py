"""Read-only input helpers for the determinism checks."""
from dataclasses import dataclass
from pathlib import Path
import re
import shlex


@dataclass(frozen=True)
class Input:
    path: Path
    line: int = 1

    def fail(self, rule, hint):
        return f"FAIL {rule} {self.path}:{self.line} {hint}"


class InputError(ValueError):
    def __init__(self, source, hint):
        self.source = source
        super().__init__(hint)


CI = Path(".github/workflows/ci.yml")
ROOT_PACKAGE = Path("PKGBUILD")
BIN_PACKAGE = Path("packaging/flea-bin/PKGBUILD")


def read(path):
    try:
        return path.read_text(encoding="utf-8")
    except (OSError, UnicodeError) as error:
        raise InputError(Input(path), f"cannot read input ({error})") from error


def line_at(text, offset):
    return text.count("\n", 0, offset) + 1


def rust_files(*directories):
    for directory in directories:
        for path in sorted(Path(directory).rglob("*.rs")):
            if not any(part.startswith(".") or part == "target" for part in path.parts):
                yield path


def job(workflow, name):
    # Sample input: a two-space job key under jobs, followed by four-space job fields.
    pattern = rf"(?m)^  {re.escape(name)}:[ \t]*\n((?:[^\n]*\n)*?)(?=^  \S|\Z)"
    match = re.search(pattern, workflow)
    if not match:
        raise InputError(Input(CI), f"restore the {name} job")
    return match[1], line_at(workflow, match.start(1))


def package_array(path, text, name):
    # Sample input: depends=('glib2' 'glibc') or the same array split across lines.
    variable = re.escape(name)
    match = re.search(rf"(?m)^{variable}=[ \t]*\(", text)
    if not match:
        raise InputError(Input(path), f"declare a literal {name} array")
    source = Input(path, line_at(text, match.start()))
    # Sample input: depends+=('x'), depends[${#depends[@]}]=x, or # depends=('old').
    write = re.compile(rf"(^|[^\w.-]){variable}(\[.*\])?\+?=")
    quote = None
    # Sample input: pkgdesc="depends=example # literal" # depends=('old')
    for line_number, line in enumerate(text.splitlines(), start=1):
        code = []
        escaped = False
        for column, char in enumerate(line):
            if escaped:
                escaped = False
            elif char == "\\" and quote != "'":
                escaped = True
            elif quote:
                if char == quote:
                    quote = None
            elif char == "#" and (column == 0 or line[column - 1] in " \t;&|()"):
                break
            elif char in "'\"":
                quote = char
            else:
                code.append(char)
                continue
            code.append(" ")
        start = match.end() - match.start() if line_number == source.line else 0
        if write.search("".join(code[start:])):
            raise InputError(Input(path, line_number), f"keep {name} in one literal array without reassignment")
    lexer = shlex.shlex(text[match.end():], posix=True, punctuation_chars="()")
    lexer.whitespace_split = True
    items = []
    try:
        for token in lexer:
            if token == ")":
                return source, items
            if "$" in token or "`" in token or token in ("(", "()", "))"):
                break
            items.append(token)
    except ValueError as error:
        raise InputError(source, f"repair the {name} array ({error})") from error
    raise InputError(source, f"close {name} and use literal package entries")
