#!/usr/bin/env python3
# Regression checks exercise the static gates without changing the real tree.
import ast
import contextlib
import inspect
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

import staticgates as gates

# A function expression stays indented here; the column-0 house style keeps column 0 for declarations.
class StaticGateTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix='staticgates-tests-')
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        (self.root / '.flea-test-sandbox').touch()

    def write(self, file, source):
        path = self.root / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(source)
        return path

    def syntax(self, function):
        # Sample input: for _ in range(ALIAS_FIXPOINT_CAP): pass
        return ast.parse(inspect.getsource(function))

    def test_F3_alias_caps_are_named(self):
        for function in (gates.del_printable,):
            with self.subTest(function=function.__name__):
                ranges = [node for node in ast.walk(self.syntax(function))
                          if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)
                          and node.func.id == 'range']
                self.assertEqual(len(ranges), 1)
                self.assertIsInstance(ranges[0].args[0], ast.Name, 'alias cap is a bare literal')
                self.assertEqual(ranges[0].args[0].id, 'ALIAS_FIXPOINT_CAP')
                self.assertEqual(gates.ALIAS_FIXPOINT_CAP, 8)

    def test_F5_archive_inventory_without_git(self):
        archive = self.root / 'tree.tar'
        with tarfile.open(archive, 'w') as source:
            member = tarfile.TarInfo('sample.txt')
            source.addfile(member, io.BytesIO())
        empty_path = self.root / 'empty-path'
        empty_path.mkdir()
        program = ('import json, sys; from pathlib import Path; '
                   'sys.path.insert(0, sys.argv[1]); from staticgates import inventory; '
                   'print(json.dumps(inventory(Path(sys.argv[2]))))')
        result = subprocess.run([sys.executable, '-B', '-c', program, str(Path(gates.__file__).parent), str(self.root)],
                                env={**os.environ, 'PATH': str(empty_path), 'FLEA_SOURCE_ARCHIVE': str(archive)},
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), '["sample.txt"]')

    def test_F8_shell_single_quote_closes_after_literal_backslash(self):
        source = "printf 'a\\' ; x    y\n"
        file = self.write('sample.sh', source)
        syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
        self.assertEqual(syntax.returncode, 0, syntax.stderr)
        self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                         (1, ['sample.sh:1: fused code gap (4 spaces)']))

    def test_F8_other_quotes_keep_escape_handling(self):
        for suffix, source in (('.sh', 'printf "a\\"    b" ; x    y\n'),
                               ('.sh', 'printf `a\\`    b` ; x    y\n'),
                               ('.js', "var text = 'a\\'    b'; x    y\n")):
            with self.subTest(suffix=suffix, source=source):
                file = 'control' + suffix
                self.write(file, source)
                self.assertEqual(gates.fused_line(self.root, [file]),
                                 (1, [f'{file}:1: fused code gap (4 spaces)']))

    def test_ellipsis_rejects_three_stops_in_string_literals(self):
        self.write('ui/Busy.qml', 'Item {\n'
                   '    property string saving: "Saving..."\n'
                   '    property string fixed: "Saving\u2026"\n'
                   '    // "Saving..." is a comment\n'
                   '    property string uri: "smb://x..."\n'
                   '    property string tail: "Saving\u2026" // "Saving..." tail\n'
                   '    property string dots: "..."\n'
                   '}\n')
        self.write('ui/js/Busy.js', 'function label() { return "Working..." }\n')
        self.write('shelf/Busy.qml', 'Item { property string s: "Saving..." }\n')
        files = ['ui/Busy.qml', 'ui/Missing.qml', 'ui/js/Busy.js', 'shelf/Busy.qml']
        stops = ': three full stops after a letter, use the ellipsis character'
        self.assertEqual(gates.ellipsis(self.root, files),
                         (2, ['ui/Busy.qml:2' + stops, 'ui/Busy.qml:5' + stops, 'ui/js/Busy.js:1' + stops]))

    def test_ellipsis_reads_all_string_kinds_and_skips_block_comments(self):
        self.write('ui/Kinds.qml', 'Item {\n'
                   "    property string single: 'Working...'\n"
                   '    property string mixed: \'smb://h\' + "Loading..."\n'
                   '    property string escaped: "a\\"//b..."\n'
                   '    property string fixed: "Saving\u2026"\n'
                   '}\n')
        self.write('ui/js/Ticks.js', 'function label() { return `Saving...` }\n')
        self.write('ui/Block.qml', '/* "Saving..." */\n'
                   '/* open\n'
                   ' * "Saving..."\n'
                   ' close */\n'
                   'Item { property string ok: "fine" }\n')
        files = ['ui/Kinds.qml', 'ui/js/Ticks.js', 'ui/Block.qml']
        stops = ': three full stops after a letter, use the ellipsis character'
        self.assertEqual(gates.ellipsis(self.root, files),
                         (3, ['ui/Kinds.qml:2' + stops, 'ui/Kinds.qml:3' + stops,
                               'ui/Kinds.qml:4' + stops, 'ui/js/Ticks.js:1' + stops]))

    def test_ellipsis_skips_line_comments_before_blocks_and_code(self):
        self.write('ui/LineApostrophe.qml', "// it's here\n"
                   '/* "Saving..." */\n'
                   'Item { property string saving: "Saving..." }\n'
                   'Item { property string ok: "fine" }\n')
        self.write('ui/LineBlock.qml', '// see /* note\n'
                   'Item { property string saving: "Saving..." }\n'
                   'Item { property string ok: "fine" }\n')
        files = ['ui/LineApostrophe.qml', 'ui/LineBlock.qml']
        stops = ': three full stops after a letter, use the ellipsis character'
        self.assertEqual(gates.ellipsis(self.root, files),
                         (2, ['ui/LineApostrophe.qml:3' + stops, 'ui/LineBlock.qml:2' + stops]))

    def test_ellipsis_checks_template_continuation_lines(self):
        self.write('ui/js/Spanning.js', 'function label(n) {\n'
                   '    return `Copied ${n}\n'
                   '    files, Saving...`\n'
                   '}\n')
        self.write('ui/js/Middle.js', 'function label() {\n'
                   '    return `first\n'
                   '    Saving... more\n'
                   '    last`\n'
                   '}\n')
        self.write('ui/js/Closed.js', 'function label() {\n'
                   '    return `done`\n'
                   '    // "Saving..." noted after the closed template\n'
                   '}\n')
        files = ['ui/js/Spanning.js', 'ui/js/Middle.js', 'ui/js/Closed.js']
        stops = ': three full stops after a letter, use the ellipsis character'
        self.assertEqual(gates.ellipsis(self.root, files),
                         (3, ['ui/js/Middle.js:3' + stops, 'ui/js/Spanning.js:3' + stops]))

    def test_variadic_scan_runs_once_under_one_gate_name(self):
        self.write('src/a.rs', 'extern "C" {\n    fn syscall(number: i64) -> i64;\n    fn fcntl(fd: i32, cmd: i32, ...) -> i32;\n}\nfn open(path: i32) {}\n')
        (self.root / 'src/link.rs').symlink_to('a.rs')
        tail = ': fn syscall declared without its C variadic ... tail'
        self.assertEqual(gates.extern_variadic(self.root, ['src/a.rs', 'src/link.rs']), (1, ['src/a.rs:2' + tail]))
        self.assertEqual(gates.GATES.count('extern-variadic'), 1)
        self.assertNotIn('variadic-libc', gates.GATES)
        output = io.StringIO()
        with mock.patch.object(sys, 'argv', ['staticgates.py', '--gate', 'extern-variadic', '--root', str(self.root)]):
            with mock.patch.object(gates, 'inventory', return_value=['src/a.rs']):
                with contextlib.redirect_stdout(output):
                    result = gates.main()
        self.assertEqual(result, 1)
        self.assertEqual(output.getvalue(), f'STATICGATE extern-variadic FAIL src/a.rs:2{tail}\nSTATICGATES FAIL gates=1\n')

    def test_worker_report_rejects_each_branch_and_root_name(self):
        for file in ('RESULT.md', 'REPORT-1.md', 'STUDY-1.md', 'RUN.md', 'PREMISE-1.txt',
                     '.superpowers/hyg1/NOTES.md'):
            self.write(file, 'run notes\n')
        self.write('docs/notes.md', 'run notes\n')
        files = ['RESULT.md', 'REPORT-1.md', 'STUDY-1.md', 'RUN.md', 'PREMISE-1.txt',
                 '.superpowers/hyg1/NOTES.md', 'docs/notes.md']
        self.assertEqual(gates.worker_report(self.root, files),
                         (7, ['RESULT.md:1: worker report at root',
                              'REPORT-1.md:1: worker report at root',
                              'STUDY-1.md:1: worker report at root',
                              'RUN.md:1: worker report at root',
                              'PREMISE-1.txt:1: worker report at root',
                              '.superpowers/hyg1/NOTES.md:1: worker report at .superpowers']))

    @unittest.skipUnless(shutil.which('git'), 'Git inventory requires git')
    def test_F18_worker_report_names_untracked_file_accurately(self):
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        self.write('RESULT.md', 'run notes\n')
        result = subprocess.run(
            [sys.executable, '-B', gates.__file__, '--gate', 'worker-report', '--root', str(self.root)],
            capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertEqual(result.stdout, 'STATICGATE worker-report FAIL RESULT.md:1: worker report at root\n'
                                        'STATICGATES FAIL gates=1\n')

    def test_F20_utf8_errors_name_the_file_and_keep_scanning(self):
        cases = (
            ('fused-line', 'bad.sh', 'later.sh', 'x    y\n', 'fused code gap (4 spaces)'),
            ('del-printable', 'ui/bad.js', 'ui/later.js', 'if (event.text.length === 1) accept()\n',
             'printable event.text decision bypasses Input.isPrintable'),
            ('ellipsis', 'ui/bad.js', 'ui/later.js', 'const label = "Saving..."\n',
             'three full stops after a letter, use the ellipsis character'),
            ('extern-variadic', 'src/bad.rs', 'src/later.rs', 'extern "C" { fn syscall(number: i64) -> i64; }\n',
             'fn syscall declared without its C variadic ... tail'),
        )
        for gate, bad, later, source, diagnostic in cases:
            with self.subTest(gate=gate):
                self.write(bad, '').write_bytes(b'\xe9\n')
                self.write(later, source)
                result = subprocess.run(
                    [sys.executable, '-B', gates.__file__, '--gate', gate, '--sample', str(self.root)],
                    capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertEqual(result.stderr, '')
                self.assertEqual(result.stdout, f'STATICGATE {gate} FAIL {bad}:1: not UTF-8\n'
                                                f'STATICGATE {gate} FAIL {later}:1: {diagnostic}\n'
                                                'STATICGATES FAIL gates=1\n')

    def test_F11_del_printable_skips_missing_inventory_entry_and_checks_live_file(self):
        self.write('ui/js/Live.js', 'function key(event) { return event.text.length === 1 }\n')
        self.assertEqual(gates.del_printable(self.root, ['ui/js/Old.js', 'ui/js/Live.js']),
                         (1, ['ui/js/Live.js:1: printable event.text decision bypasses Input.isPrintable']))

    def test_F12_markdown_setext_heading_passes(self):
        self.write('README.md', 'Install\n=======\n')
        self.assertEqual(gates.conflict_marker(self.root, ['README.md']), (1, []))

    def test_F12_conflict_separator_inside_span_is_rejected(self):
        self.write('README.md', '<<<<<<< left\nInstall\n=======\nSetup\n>>>>>>> right\n')
        self.assertEqual(gates.conflict_marker(self.root, ['README.md']),
                         (1, [f'README.md:{line}: unresolved conflict marker' for line in (1, 3, 5)]))

    def test_F12_separator_requires_complete_span_in_same_file(self):
        self.write('left.txt', '<<<<<<< left\n=======\n')
        self.write('README.md', 'Install\n=======\n>>>>>>> right\n')
        self.assertEqual(gates.conflict_marker(self.root, ['left.txt', 'README.md']),
                         (2, ['left.txt:1: unresolved conflict marker', 'README.md:3: unresolved conflict marker']))

    def test_F13_shell_ansi_c_and_plain_single_quotes(self):
        for source in ("printf $'it\\'s'; x    y\n", "printf 'a\\' ; x    y\n"):
            with self.subTest(source=source):
                file = self.write('sample.sh', source)
                syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
                self.assertEqual(syntax.returncode, 0, syntax.stderr)
                self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                                 (1, ['sample.sh:1: fused code gap (4 spaces)']))

    def test_F14_shell_unquoted_escapes_do_not_hide_code(self):
        for source in (r"printf \$'a\' ; x    y", r"echo \' ; x    y",
                       r"printf \\$'it\'s'; x    y", r"printf \\\$'a\' ; x    y"):
            with self.subTest(source=source):
                file = self.write('sample.sh', source + '\n')
                syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
                self.assertEqual(syntax.returncode, 0, syntax.stderr)
                self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                                 (1, ['sample.sh:1: fused code gap (4 spaces)']))

    def test_F15_shell_non_heredoc_openers_do_not_hide_code(self):
        for opener in ('echo "<<EOF"', '# <<EOF', '(( a << 2 ))', 'x=$(( a << 2 ))', 'cat <<<EOF'):
            with self.subTest(opener=opener):
                file = self.write('sample.sh', opener + '\nx    y\n')
                syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
                self.assertEqual(syntax.returncode, 0, syntax.stderr)
                self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                                 (1, ['sample.sh:2: fused code gap (4 spaces)']))

    def test_F15_shell_nested_and_multiline_arithmetic_keeps_code_visible(self):
        for arithmetic in ('(( (a + 1) << 2 ))', 'x=$(( (a + 1) << 2 ))',
                           '((\n a << 2\n))', 'x=$((\n a << 2\n))'):
            with self.subTest(arithmetic=arithmetic):
                source = arithmetic + '\nx    y\n'
                file = self.write('sample.sh', source)
                syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
                self.assertEqual(syntax.returncode, 0, syntax.stderr)
                self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                                 (1, [f'sample.sh:{source.count(chr(10))}: fused code gap (4 spaces)']))

    def test_F15_shell_real_heredoc_masks_only_its_body(self):
        for opener in ('cat <<EOF', "cat <<'EOF'", 'cat <<"EOF"', 'cat <<-EOF', "cat <<<EOF <<'EOF'",
                       "(( a << 2 )); cat <<'EOF'"):
            with self.subTest(opener=opener):
                file = self.write('sample.sh', opener + '\nx    y\nEOF\nx    y\n')
                syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
                self.assertEqual(syntax.returncode, 0, syntax.stderr)
                self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                                 (1, ['sample.sh:4: fused code gap (4 spaces)']))

    def test_F16_shell_heredoc_body_quotes_leave_following_code_visible(self):
        for body in ("it's    here", 'an unbalanced "    quote'):
            with self.subTest(body=body):
                file = self.write('sample.sh', f'cat <<EOF\n{body}\nEOF\nx    y\n')
                syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
                self.assertEqual(syntax.returncode, 0, syntax.stderr)
                self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                                 (1, ['sample.sh:4: fused code gap (4 spaces)']))

    def test_F16_shell_masks_consecutive_heredocs_with_exact_delimiters(self):
        source = "cat <<FIRST <<-'SECOND'\nFIRST \nit's    here\nFIRST\n\t\"also    here\n\tSECOND\nx    y\n"
        file = self.write('sample.sh', source)
        syntax = subprocess.run(['/bin/bash', '-n', str(file)], capture_output=True, text=True)
        self.assertEqual(syntax.returncode, 0, syntax.stderr)
        self.assertEqual(gates.fused_line(self.root, ['sample.sh']),
                         (1, ['sample.sh:7: fused code gap (4 spaces)']))


if __name__ == '__main__':
    unittest.main()
