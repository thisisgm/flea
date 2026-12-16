# shellcheck shell=bash
# Sourced by offscreen suites: OEM tokens stay real; only the compositor reload source is inert in the marked fixture.
headless_commons() {
    local root=$1 target=${2:-$1/config/Commons} source
    sandbox_require "$root" || return 1
    root=$SANDBOX_PATH
    sandbox_owned "$SANDBOX_PATH" || { printf 'FAIL headless Commons needs a marked fixture\n'; return 1; }
    sandbox_require "$target" || return 1
    target=$SANDBOX_PATH
    sandbox_under "$target" "$root" && [ "$target" != "$root" ] || { printf 'FAIL headless Commons target must be inside its fixture\n'; return 1; }
    source=$(readlink -f ui/boot/Commons) || return 1
    mkdir -p "$target" || return 1
    cp -a "$source/." "$target/" || return 1
    python3 -B - "$target/Style.qml" <<'PY'
from pathlib import Path
import sys


# Sample input: x = "a//b" // 'c...' keeps the literals and drops the tail.
def without_line_comment(line, quote=None):
    # A // tail is a comment only outside a string literal, so a URI keeps its slashes.
    if quote != '`':
        quote = None
    out = ['`'] if quote == '`' else []
    i = 0
    while i < len(line):
        char = line[i]
        if quote is not None:
            out.append(char)
            if char == '\\':
                out.append(line[i + 1:i + 2])
                i += 2
                continue
            if char == quote:
                quote = None
        elif char in '"\'`':
            quote = char
            out.append(char)
        elif char == '/' and line[i + 1:i + 2] == '/':
            break
        else:
            out.append(char)
        i += 1
    # A template still open at the line end closes here so the pattern sees its tail.
    return ''.join(out) + ('`' if quote == '`' else ''), quote


# Sample input: /* "Saving..." */ keeps code; "//" keeps tails and "'" keeps quotes.
def without_block_comments(text):
    # Blank block comments keeping newlines; // and quotes end at newline, backticks span.
    out = []
    quote = None
    blocked = False
    lined = False
    i = 0
    while i < len(text):
        char = text[i]
        pair = text[i:i + 2]
        if quote is not None:
            out.append(char)
            if char == '\\':
                nxt = text[i + 1:i + 2]
                out.append(nxt)
                if nxt == '\n' and quote != '`':
                    quote = None
                i += 2
                continue
            if (char == '\n' and quote != '`') or char == quote:
                quote = None
        elif blocked:
            if pair == '*/':
                blocked = False
                out.append('  ')
                i += 2
                continue
            out.append('\n' if char == '\n' else ' ')
        elif lined:
            out.append(char)
            if char == '\n':
                lined = False
        elif pair == '//':
            lined = True
            out.append(pair)
            i += 2
            continue
        elif pair == '/*':
            blocked = True
            out.append('  ')
            i += 2
            continue
        elif char in '"\'`':
            quote = char
            out.append(char)
        else:
            out.append(char)
        i += 1
    return ''.join(out)


path = Path(sys.argv[1])
if path.is_symlink() or not path.is_file():
    raise SystemExit('FAIL headless Commons: Style.qml must be a copied regular file')
source = path.read_text()
import_line = 'import Quickshell.Hyprland\n'
target_line = '    target: Hyprland\n'
root_line = '  id: root\n'
guarded = source.count(target_line)
if import_line in source or guarded:
    if source.count(import_line) != 1 or guarded != 1 or source.count(root_line) != 1:
        raise SystemExit('FAIL headless Commons: the OEM Hyprland reader changed; update the fixture contract')
    source = source.replace(import_line, '')
    source = source.replace(root_line, root_line + '  property QtObject headlessEvents: QtObject { signal rawEvent(var event) }\n')
    source = source.replace(target_line, '    target: root.headlessEvents\n')
# Sample input: `http://example`; Hyprland is live code, while // Hyprland is documentation; template interpolations stay visible.
quote = None
active = []
for line in without_block_comments(source).splitlines():
    code, quote = without_line_comment(line, quote)
    active.append(code)
if 'Hyprland' in '\n'.join(active):
    raise SystemExit('FAIL headless Commons: the OEM Hyprland reader changed; update the fixture contract')
if guarded:
    path.write_text(source)
print(f'HEADLESS_COMMONS inert_reload_sources={guarded}')
PY
}
