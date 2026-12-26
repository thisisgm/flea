#!/usr/bin/python3
"""Replay rclone 1.75 JSON stats and check logs without a network remote."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

root = Path(os.environ['RCLONE_CONFIG']).parent
assert root.is_absolute() and (root / '.flea-test-sandbox').is_file()
control = json.loads((root / 'control.json').read_text())
args = sys.argv[1:]
with (root / 'argv.jsonl').open('a') as log:
    log.write(json.dumps(args) + '\n')
# Debian packages rclone 1.60.1, which ends at once on switches that came later.
for later in ('--local-links', '--skip-specials'):
    if not control.get('real') and not control.get('current') and any(arg.split('=')[0] == later for arg in args):
        sys.stderr.write('Fatal error: unknown flag: %s\n' % later)
        sys.exit(1)


def read_list():
    if '--files-from-raw' not in args:
        return None
    assert args[args.index('--files-from-raw') + 1] == '-'
    return sys.stdin.buffer.read()


if control.get('real'):
    stdin_bytes = None
    if args[0] == 'mkdir':
        destination = args[args.index('--') + 1]
        target_root = Path(destination.split(':', 1)[1])
        assert str(target_root) and target_root.is_absolute() and target_root.resolve().is_relative_to(root)
    if args[0] in ('copy', 'copyto', 'check'):
        source, destination = args[args.index('--') + 1:]
        source_path = Path(source).resolve(strict=True)
        target_root = Path(destination.split(':', 1)[1]).resolve()
        assert Path(destination.split(':', 1)[1]).is_absolute(), 'real remote destination must be absolute'
        assert source_path.is_relative_to(root) and target_root.is_relative_to(root)
        if args[0] == 'copy' and control.get('late_link'):
            link = source_path / 'outside-link'
            outside = root / 'unselected.txt'
            assert link.is_absolute() and source_path.is_relative_to(root)
            assert outside.resolve(strict=True).is_relative_to(root)
            link.symlink_to(outside)
        if args[0] == 'copy' and control.get('transient_skip'):
            omitted = source_path / 'transient-fifo'
            assert omitted.is_absolute() and omitted.parent.resolve().is_relative_to(root)
            os.mkfifo(omitted)
            result = subprocess.run([control['real'], *args], check=False)
            assert str(omitted) and omitted.is_absolute() and omitted.parent.resolve().is_relative_to(root)
            assert (root / '.flea-test-sandbox').is_file()
            omitted.unlink()
            sys.exit(result.returncode)
    if args[0] == 'check' and control.get('mismatch'):
        source, destination = args[args.index('--') + 1:]
        stdin_bytes = read_list()
        if stdin_bytes is not None:
            listed = [line for line in stdin_bytes.decode().splitlines() if line]
            matched_source = (Path(source) / control['mismatch']) if control['mismatch'] in listed else None
        else:
            matched_source = Path(source) if Path(source).name == control['mismatch'] else None
        if matched_source is not None:
            target = Path(destination.split(':', 1)[1]) / matched_source.name
            assert str(target) and target.is_absolute() and target.is_relative_to(root)
            assert target.resolve(strict=True).is_relative_to(root)
            before = target.stat()
            target.write_bytes(b'X' * before.st_size)
            os.utime(target, ns=(before.st_atime_ns, before.st_mtime_ns))
            after = target.stat()
            assert after.st_size == before.st_size and after.st_mtime_ns == before.st_mtime_ns
            assert target.read_bytes() != matched_source.read_bytes()
            (root / 'injected.json').write_text(json.dumps(dict(source=str(matched_source), target=str(target),
                size=before.st_size, mtime_ns=before.st_mtime_ns)))
    if stdin_bytes is not None:
        result = subprocess.run([control['real'], *args], input=stdin_bytes, check=False)
        sys.exit(result.returncode)
    os.execv(control['real'], [control['real'], *args])
if args[0] == 'version':
    sys.exit(0)
failure = control.get({'listremotes': 'list_error', 'backend': 'features_error', 'mkdir': 'mkdir_error'}.get(args[0], ''))
if failure:
    # rclone 1.75 ends a failed command with this notice row under --use-json-log, and a dated text line otherwise.
    message = 'Failed to ' + args[0] + ': ' + failure
    if '--use-json-log' in args:
        print(json.dumps(dict(time='2026-10-18T12:00:00.000000000Z', level='notice', msg=message,
                              source='cmd/cmd.go:334')), file=sys.stderr)
    else:
        print('2026/10/18 12:00:00 NOTICE: ' + message, file=sys.stderr)
    sys.exit(1)
if args[0] == 'listremotes':
    if control.get('list_hang'):
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        time.sleep(60)
    print(control.get('remotes', 'gdrive:\nb2-photos:\nnas-crypt:'))
    sys.exit(0)
if args[:2] == ['backend', 'features']:
    print(json.dumps({'Hashes': [] if control.get('sizes') else ['md5', 'sha1'],
                      'Features': {'CanHaveEmptyDirectories': control.get('empty_folders', True)}}))
    sys.exit(0)
assert '--' in args, args
source, destination = args[args.index('--') + 1:]
assert Path(source).is_absolute()
assert str(root) in source and destination.startswith('gdrive:')
raw_list = read_list()
names = [line for line in raw_list.decode().splitlines() if line] if raw_list is not None else None
if names is not None:
    with (root / 'lists.jsonl').open('a') as log:
        log.write(json.dumps(dict(op=args[0], source=source, destination=destination, names=names)) + '\n')


def emit(**fields):
    row = dict(time='2026-10-18T12:00:00.000000000Z', level='notice', source='accounting/stats.go:508')
    row.update(fields)
    print(json.dumps(row), file=sys.stderr, flush=True)


if control.get('hang') == args[0]:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    child = subprocess.Popen(['/bin/sleep', '60'])
    (root / 'pids.json').write_text(json.dumps([os.getpid(), child.pid]))
    time.sleep(60)
if args[0] in ('copy', 'copyto', 'check') and control.get('current'):
    # As a missing plugin folder prints its own name, line breaks included.
    print('Error: unknown flag: --local-links', file=sys.stderr, flush=True)
if args[0] in ('copy', 'copyto') and control.get('replaced_by_older'):
    (root / 'control.json').write_text(json.dumps({**control, 'current': False}))
if args[0] in ('copy', 'copyto'):
    assert '--use-json-log' in args and args[args.index('--stats') + 1] == '150ms'
    if names is not None:
        sizes = [(n, (Path(source) / n).stat().st_size) for n in names]
        total = sum(sz for _, sz in sizes)
        done_bytes = 0
        transfers = 0
        failed = False
        pace = 0.0 if control.get('fast') else (0.17 if len(names) <= 5 else 0.0)
        if control.get('sibling_skip'):
            emit(level='notice', object='unselected-link',
                 msg="Can't follow symlink without -L/--copy-links")
            emit(level='notice', object='unselected-fifo',
                 msg="Can't transfer non file/directory")
        for n, size in sizes:
            for count in (size // 3, size // 5, size):
                emit(msg='\nTransferred: ...\n', stats=dict(bytes=done_bytes + count, totalBytes=total,
                     speed=240000.0, eta=0.003, transfers=transfers,
                     transferring=[dict(name=n, size=size, bytes=count)]))
                if pace:
                    time.sleep(pace)
            if n == control.get('fail'):
                emit(level='error', object=n, msg='Failed to copy: connection reset')
                failed = True
            else:
                done_bytes += size
                transfers += 1
                emit(level='info', object=n, msg='Copied (new)', size=size)
        emit(msg='\nTransferred: ...\n', stats=dict(bytes=done_bytes, totalBytes=total,
             speed=240000.0, eta=0.0, transfers=transfers))
        sys.exit(1 if failed else 0)
    name = Path(source).name
    size = Path(source).stat().st_size
    pace = 0.0 if control.get('fast') else 0.17
    for count in (size // 3, size // 5, size):
        emit(msg='\nTransferred: ...\n', stats=dict(bytes=count, totalBytes=size, speed=240000.0,
             eta=0.003, transfers=0, transferring=[dict(name=name, size=size, bytes=count)]))
        if pace:
            time.sleep(pace)
    if name == control.get('fail'):
        emit(level='error', object=name, msg='Failed to copy: connection reset')
        sys.exit(1)
    sys.exit(0)
if args[0] == 'check':
    assert '--one-way' in args
    if names is not None:
        if not control.get('fast') and len(names) <= 5:
            time.sleep(0.18)
        if control.get('sibling_skip'):
            emit(level='notice', object='unselected-link',
                 msg="Can't follow symlink without -L/--copy-links")
            emit(level='notice', object='unselected-fifo',
                 msg="Can't transfer non file/directory")
        mismatch = control.get('mismatch')
        if mismatch and mismatch in names:
            emit(level='error', object=mismatch, msg='md5 differ', source='operations/check.go:272')
            if len(names) > 1 and not control.get('omit_matches'):
                emit(msg=f'{len(names) - 1} matching files', source='operations/check.go:246')
            sys.exit(1)
        if control.get('sizes') or control.get('no_hash'):
            emit(msg=f'{len(names)} hashes could not be checked', source='operations/check.go:243')
        if not control.get('omit_matches'):
            emit(msg=f'{len(names)} matching files', source='operations/check.go:246')
        sys.exit(0)
    name = Path(source).name
    if not control.get('fast'):
        time.sleep(0.18)
    if name == control.get('mismatch'):
        emit(level='error', object=name, msg='md5 differ', source='operations/check.go:272')
        sys.exit(1)
    if control.get('sizes') or control.get('no_hash'):
        emit(msg='1 hashes could not be checked', source='operations/check.go:243')
    emit(msg='1 matching files', source='operations/check.go:246')
    sys.exit(0)
raise AssertionError(args)
