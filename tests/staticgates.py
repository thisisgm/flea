#!/usr/bin/env python3
# Source-level checks use only Python's standard library.
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile

SUFFIXES = {'.rs', '.qml', '.js', '.sh'}
# Bound alias propagation so pathological chains cannot keep a source gate running.
ALIAS_FIXPOINT_CAP = 8

# Sample input: cat <<-'EOF' queues EOF as a delimiter that can be indented with tabs.
SHELL_HEREDOC = re.compile(r'''<<(?!<)(-?)[ \t]*(?:'([\w-]+)'|"([\w-]+)"|([\w-]+))(?=$|[ \t\n;&|<>()])''')


# Sample input: README.md\0tests/staticgates.py\0 from git ls-files -z.
def inventory(root, tracked=False):
    args = ['git', '-C', str(root), 'ls-files', '-z']
    if not tracked:
        args += ['--cached', '--others', '--exclude-standard']
    try:
        result = subprocess.run(args, capture_output=True)
    except FileNotFoundError:
        result = None
    if result is not None and result.returncode == 0:
        return sorted(set(p for p in result.stdout.decode().split('\0') if p))
    # The CI lane exports Git's tree to /work/flea and mounts its authoritative tar at /in/tree.tar.
    archive = Path(os.environ.get('FLEA_SOURCE_ARCHIVE', '/in/tree.tar'))
    if not archive.is_file():
        raise ValueError('source inventory requires Git or FLEA_SOURCE_ARCHIVE (CI uses /in/tree.tar)')
    with tarfile.open(archive) as source:
        paths = {member.name for member in source.getmembers() if member.isfile() or member.issym()}
    if any(Path(path).is_absolute() or '..' in Path(path).parts for path in paths):
        raise ValueError('source archive contains a path outside its root')
    return sorted(paths)


# Sample input: var text = "quoted"; /* comment */ run()
def masked(source, suffix, fill='~'):
    # Keep offsets and newlines so diagnostics always point at the original source.
    out = list(source)
    heredocs = []
    arithmetic_depth = 0
    i = 0
    while i < len(source):
        start = i
        raw = re.match(r'r(\#*)"', source[i:]) if suffix == '.rs' else None
        if raw:
            end = source.find('"' + raw[1], i + len(raw[0]))
            i = len(source) if end < 0 else end + 1 + len(raw[1])
        elif heredocs and source[i] == '\n':
            # Consume each queued body before any of its quotes can affect shell code.
            for delimiter, strip_tabs in heredocs:
                while i < len(source):
                    end = source.find('\n', i + 1)
                    if end < 0:
                        end = len(source)
                    line = source[i + 1:end]
                    i = end
                    if (line.lstrip('\t') if strip_tabs else line) == delimiter:
                        break
            heredocs.clear()
        elif source.startswith('//', i) and suffix != '.sh' or source[i] == '#' and suffix == '.sh' and (i == 0 or source[i - 1].isspace()):
            i = source.find('\n', i)
            if i < 0:
                i = len(source)
        elif source.startswith('/*', i) and suffix != '.sh':
            depth = 1
            i += 2
            while i < len(source) and depth:
                if suffix == '.rs' and source.startswith('/*', i):
                    depth += 1
                    i += 2
                elif source.startswith('*/', i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
        elif suffix == '.sh' and source[i] == '\\':
            # Sample input: echo \' ; x    y keeps the quote literal and the following code visible.
            i += 2
        elif suffix == '.sh' and source.startswith('((', i):
            arithmetic_depth += 2
            i += 2
            continue
        elif arithmetic_depth and source[i] in '()':
            arithmetic_depth += 1 if source[i] == '(' else -1
            i += 1
            continue
        elif suffix == '.sh' and not arithmetic_depth and source.startswith('<<', i):
            match = SHELL_HEREDOC.match(source, i)
            if match:
                tabs, single, double, bare = match.groups()
                heredocs.append((single or double or bare, bool(tabs)))
            i += 3 if source.startswith('<<<', i) else 2
            continue
        elif source[i] in '"\'`' and not (suffix == '.rs' and source[i] == "'" and not re.match(r"'(?:\\.|[^'\\\n])'", source[i:])):
            quote = source[i]
            # Sample input: $'it\'s' is ANSI-C; \$'a\' keeps its backslash literal.
            literal_backslash = suffix == '.sh' and quote == "'"
            if literal_backslash and i > 0 and source[i - 1] == '$':
                backslashes = 0
                at = i - 2
                while at >= 0 and source[at] == '\\':
                    backslashes += 1
                    at -= 1
                literal_backslash = backslashes % 2 != 0
            i += 1
            while i < len(source):
                if source[i] == '\\' and not literal_backslash:
                    i += 2
                elif source[i] == quote:
                    i += 1
                    break
                else:
                    i += 1
        elif (source[i] == '/' and suffix in ('.js', '.qml')
              and re.search(r'(?:^|[=(,:!\[{};?]|\breturn)\s*$', source[:i])):
            # A regex literal is data, including its character classes and escaped slashes.
            i += 1
            bracket = False
            while i < len(source) and source[i] != '\n':
                if source[i] == '\\':
                    i += 2
                elif source[i] == '/' and not bracket:
                    i += 1
                    while i < len(source) and source[i].isalpha():
                        i += 1
                    break
                else:
                    if source[i] == '[':
                        bracket = True
                    elif source[i] == ']':
                        bracket = False
                    i += 1
        else:
            i += 1
            continue
        for at in range(start, min(i, len(source))):
            if source[at] != '\n':
                out[at] = fill
    return ''.join(out)


def location(file, text, at):
    return f'{file}:{text.count(chr(10), 0, at) + 1}'


def read_source(path, file, errors):
    try:
        return path.read_text(encoding='utf-8')
    except UnicodeDecodeError:
        errors.append(f'{file}:1: not UTF-8')
        return None


# Sample input: <<<<<<< left\nold\n=======\nnew\n>>>>>>> right.
def conflict_marker(root, files):
    errors = []
    scanned = 0
    for file in files:
        path = root / file
        if not path.is_file() or path.is_symlink():
            continue
        data = path.read_bytes()
        if b'\0' in data:
            continue
        try:
            source = data.decode('utf-8', errors='replace')
        except UnicodeDecodeError:
            continue
        scanned += 1
        markers, separators = [], None
        for n, line in enumerate(source.splitlines(), 1):
            if re.fullmatch(r'(?:<<<<<<< .*|>>>>>>> .*|\|\|\|\|\|\|\| .*)', line):
                markers.append(n)
                if line.startswith('<<<<<<< '):
                    separators = []
                elif line.startswith('>>>>>>> ') and separators is not None:
                    markers.extend(separators)
                    separators = None
            elif line == '=======' and separators is not None:
                separators.append(n)
        errors.extend(f'{file}:{n}: unresolved conflict marker' for n in sorted(markers))
    return scanned, errors


def fused_line(root, files):
    errors = []
    scanned = 0
    for file in files:
        path = root / file
        if path.suffix not in SUFFIXES or not path.is_file():
            continue
        scanned += 1
        source = read_source(path, file, errors)
        if source is None:
            continue
        code = masked(source, path.suffix)
        for m in re.finditer(r'(?<=[^\s~]) {4,}(?=[^\s~])', code):
            errors.append(f'{location(file, code, m.start())}: fused code gap ({len(m[0])} spaces)')
    return scanned, errors


# Sample input: RESULT.md at the tree root is rejected; docs/notes.md passes.
def worker_report(root, files):
    errors = []
    scanned = 0
    for file in files:
        if not (root / file).is_file():
            continue
        scanned += 1
        if '.superpowers' in Path(file).parts:
            errors.append(f'{file}:1: worker report at .superpowers')
        elif '/' not in file and (re.fullmatch(r'RESULT.*\.md', file) or re.fullmatch(r'REPORT.*\.md', file)
                                  or re.fullmatch(r'STUDY.*\.md', file) or file == 'RUN.md'
                                  or re.fullmatch(r'PREMISE.*\.txt', file)):
            errors.append(f'{file}:1: worker report at root')
    return scanned, errors


def closing(code, start, left, right):
    depth = 0
    for i in range(start, len(code)):
        if code[i] == left:
            depth += 1
        elif code[i] == right:
            depth -= 1
            if depth == 0:
                return i
    return len(code)


def del_printable(root, files):
    errors = []
    scanned = 0
    for file in files:
        path = root / file
        if path.suffix not in ('.qml', '.js') or not file.startswith('ui/') or not path.is_file():
            continue
        scanned += 1
        source = read_source(path, file, errors)
        if source is None:
            continue
        code = masked(source, path.suffix)
        aliases = {'event.text'}
        for _ in range(ALIAS_FIXPOINT_CAP):
            before = set(aliases)
            for m in re.finditer(r'\b(?:var|let|const)\s+(\w+)\s*=\s*([\w.]+)\b', code):
                if m[2] in aliases:
                    aliases.add(m[1])
            if aliases == before:
                break
        for alias in aliases:
            pattern = r'\b' + re.escape(alias) + r'(?:\.length\s*(?:===?|!==?|>=|<=|>|<)|\.(?:charCodeAt|codePointAt)\s*\(|\s*(?:>=|<=|>|<)(?!=))'
            for m in re.finditer(pattern, code):
                errors.append(f'{location(file, code, m.start())}: printable event.text decision bypasses Input.isPrintable')
        if 'Input.isPrintable' in code:
            imports = re.findall(r'import\s+"([^"\n]+)"\s+as\s+Input\b', source)
            if not any((path.parent / name).resolve() == root / 'ui/js/Input.js' for name in imports):
                errors.append(f'{file}: Input.isPrintable does not import the shared Input.js')
        for m in re.finditer(r'\b(?:[\w.]*\.)?isPrintable\s*\(\s*event\.text', code):
            if not m[0].startswith('Input.isPrintable'):
                errors.append(f'{location(file, code, m.start())}: printable decision uses a second helper')
    return scanned, sorted(set(errors))


# Sample input: "smb://share" // comment retains the URI and drops the trailing comment.
def ellipsis_code(line, quote=None):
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
def ellipsis_blocks(text):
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


# Sample input: label: 'Saving...' is rejected, while U+2026 and comments pass.
def ellipsis(root, files):
    errors = []
    scanned = 0
    for file in files:
        path = root / file
        if path.suffix not in ('.qml', '.js') or not file.startswith('ui/') or not path.is_file():
            continue
        scanned += 1
        source = read_source(path, file, errors)
        if source is None:
            continue
        quote = None
        for n, line in enumerate(ellipsis_blocks(source).splitlines(), 1):
            code, quote = ellipsis_code(line, quote)
            for m in re.finditer(r'["\'`][^"\'`\n]*[A-Za-z]\.\.\.[^"\'`\n]*["\'`]', code):
                errors.append(f'{file}:{n}: three full stops after a letter, use the ellipsis character')
    return scanned, sorted(set(errors))


# Sample input: extern "C" { fn fcntl(fd: c_int, cmd: c_int, arg: c_int) -> c_int; } is rejected; the same declaration with a ... tail passes.
def extern_variadic(root, files):
    errors = []
    scanned = 0
    declarations = re.compile(r'\bfn\s+(fcntl|prctl|ioctl|open|openat|syscall|execl|execle|execlp|printf|fprintf|sprintf|snprintf|dprintf)\b\s*\(([^)]*)\)')
    for file in files:
        path = root / file
        if path.suffix != '.rs' or not path.is_file() or path.is_symlink():
            continue
        scanned += 1
        source = read_source(path, file, errors)
        if source is None:
            continue
        code = masked(source, '.rs')
        # The "C" literal masks to tildes, so an extern block opens as extern ~~~ {.
        for block in re.finditer(r'\bextern\s*~+\s*\{', code):
            end = closing(code, block.end() - 1, '{', '}')
            for m in declarations.finditer(code, block.end(), end):
                if '...' in m[2]:
                    continue
                errors.append(f'{location(file, code, m.start())}: fn {m[1]} declared without its C variadic ... tail')
    return scanned, errors


CHECKS = {
    'conflict-marker': conflict_marker,
    'fused-line': fused_line,
    'del-printable': del_printable,
    'extern-variadic': extern_variadic,
    'ellipsis': ellipsis,
    'worker-report': worker_report,
}
GATES = tuple(CHECKS)


def negative_controls():
    samples = [
        ('conflict-marker', 'sample.txt', '<<<<<<< left\n', 'unresolved conflict marker'),
        ('fused-line', 'sample.sh', 'x    y\n', 'fused code gap'),
        ('del-printable', 'ui/js/Sample.js', 'function key(event) { return event.text.length === 1 }\n',
         'printable event.text decision'),
        ('extern-variadic', 'src/Sample.rs', 'extern "C" { fn fcntl(fd: i32, cmd: i32, arg: i32) -> i32; }\n',
         'declared without its C variadic'),
        ('extern-variadic', 'src/Other.rs', 'extern "C" { fn prctl(option: i32, arg: u64) -> i32; }\n',
         'declared without its C variadic'),
        ('ellipsis', 'ui/Sample.qml', 'Item { property string busy: "Saving..." }\n', 'three full stops'),
    ]
    samples += [('worker-report', file, 'run notes\n', 'worker report at') for file in
                ('RESULT.md', 'REPORT-1.md', 'STUDY-1.md', 'RUN.md', 'PREMISE-1.txt', '.superpowers/hyg1/NOTES.md')]
    errors = []
    script = Path(__file__).resolve()
    with tempfile.TemporaryDirectory(prefix='staticgates-controls-') as scratch:
        (Path(scratch) / '.flea-test-sandbox').touch()
        for gate, file, text, expected in samples:
            sample = Path(scratch) / gate / Path(file).stem
            path = sample / file
            path.parent.mkdir(parents=True)
            path.write_text(text)
            result = subprocess.run([sys.executable, '-B', str(script), '--gate', gate, '--sample', str(sample)],
                                    capture_output=True, text=True)
            prefix = f'STATICGATE {gate} FAIL '
            diagnostic = next((line.removeprefix(prefix) for line in result.stdout.splitlines() if line.startswith(prefix)), '')
            if (result.returncode != 1 or expected not in diagnostic or not diagnostic.startswith(file + ':')
                    or 'STATICGATES FAIL gates=1' not in result.stdout):
                errors.append(f'{gate}: planted defect was not rejected: {result.stdout} {result.stderr}')
            else:
                print(f'STATICGATE {gate} RED exit=1 rejected={diagnostic}')
    return errors


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--gate', choices=GATES)
    parser.add_argument('--root', type=Path, default=Path.cwd())
    parser.add_argument('--sample', type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    root = (args.sample or args.root).resolve()
    try:
        files = sorted(str(p.relative_to(root)) for p in root.rglob('*') if p.is_file()) if args.sample else inventory(root)
    except (OSError, ValueError, tarfile.TarError) as error:
        print(f'STATICGATE inventory FAIL {error}')
        print(f'STATICGATES FAIL gates={1 if args.gate else len(GATES)}')
        return 1
    controls = [] if args.gate or args.sample else negative_controls()
    for error in controls:
        print(f'STATICGATE negative-control FAIL {error}')
    failed = len(controls)
    for name in ((args.gate,) if args.gate else GATES):
        try:
            selected = inventory(root, tracked=True) if name == 'conflict-marker' and not args.sample else files
            count, errors = CHECKS[name](root, selected)
        except (OSError, ValueError, tarfile.TarError, subprocess.SubprocessError) as error:
            count, errors = 0, [str(error)]
        for error in errors:
            print(f'STATICGATE {name} FAIL {error}')
        if not errors:
            print(f'STATICGATE {name} PASS files={count}')
        failed += bool(errors)
    print(f'STATICGATES {"FAIL" if failed else "PASS"} gates={1 if args.gate else len(GATES)}')
    return int(bool(failed))


if __name__ == '__main__':
    raise SystemExit(main())
