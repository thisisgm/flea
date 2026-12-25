"""Real-rclone coverage for source traversal, skipped descendants and remote paths."""
import os
import socket
import unicodedata

FOLDER_ERROR = 'An rclone folder cannot contain a .. component.'


def local_remote(f):
    (f.root / 'bin/rclone').symlink_to(f.control['real_binary'])


def refused(f, source, destination, omitted):
    ident = f.send(paths=[source], folder=str(destination))
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert not receipt['ok'] and receipt['check'] == 'none' and not receipt['receipt'], receipt
    assert str(omitted) in receipt['error'], receipt
    assert f.backend.jobs[ident]['state'] == 'failed', f.backend.jobs[ident]
    return receipt


def source_link(f):
    tree = f.root / 'source/tree'
    tree.mkdir()
    (tree / 'payload.txt').write_text('selected content')
    outside = f.root / 'unselected.txt'
    outside.write_text('unselected fixture content')
    link = tree / 'outside-link'
    if f.control.get('late_link'):
        f.configure(real=f.control['real_binary'])
        (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    else:
        local_remote(f)
        link.symlink_to(outside)
    destination = f.root / 'remote'
    ident = f.send(paths=[tree], folder=str(destination))
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    target = destination / 'tree/outside-link'
    assert not target.exists() and not target.is_symlink(), 'unselected link target was uploaded'
    assert not receipt['ok'] and receipt['check'] == 'none', receipt
    assert link.name in receipt['error'], receipt
    assert outside.read_text() == 'unselected fixture content'


def skipped_descendant(f):
    local_remote(f)
    tree = f.root / 'source/tree'
    nested = tree / 'deep'
    nested.mkdir(parents=True)
    (nested / 'payload.txt').write_text('selected content')
    kind = f.control['unsupported']
    omitted = nested / kind
    held_socket = None
    if kind == 'symlink':
        omitted.symlink_to('payload.txt')
    elif kind == 'directory-link':
        omitted.symlink_to(f.root / 'source', target_is_directory=True)
    elif kind == 'dangling-link':
        omitted.symlink_to('absent')
    elif kind == 'fifo':
        os.mkfifo(omitted)
    elif kind == 'socket':
        held_socket = socket.socket(socket.AF_UNIX)
        held_socket.bind(str(omitted))
    else:
        raise AssertionError(kind)
    try:
        refused(f, tree, f.root / 'remote', omitted)
        assert not (f.root / 'remote/tree').exists(), 'unsupported tree partially uploaded'
    finally:
        if held_socket:
            held_socket.close()


def reporting(f):
    local_remote(f)
    destination = f.root / 'remote'
    ident = f.send(folder=str(destination))
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert receipt['ok'] and receipt['check'] == 'checksum', receipt
    assert all((destination / p.name).read_bytes() == p.read_bytes() for p in f.paths)


def transient_skip(f):
    f.configure(real=f.control['real_binary'])
    (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    tree = f.root / 'source/tree'
    tree.mkdir()
    (tree / 'payload.txt').write_text('selected content')
    refused(f, tree, f.root / 'remote', 'transient-fifo')
    assert not (tree / 'transient-fifo').exists(), 'injection did not disappear before verification'


def colon_folder(f):
    local_remote(f)
    destination = f.root / 'remote:'
    if f.control['directory']:
        source = f.root / 'source/tree'
        source.mkdir()
        (source / 'payload.txt').write_text('selected content')
    else:
        source = f.paths[0]
    ident = f.send(paths=[source], folder=str(destination))
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert receipt['ok'] and receipt['check'] == 'checksum', receipt
    intended = destination / source.name
    actual = f.root / ('remote:' + source.name)
    assert intended.exists() and not actual.exists(), 'colon folder joined to a sibling'
    if source.is_dir():
        assert (intended / 'payload.txt').read_bytes() == (source / 'payload.txt').read_bytes()
    else:
        assert intended.read_bytes() == source.read_bytes()


def parent_folder(f):
    local_remote(f)
    cwd = f.root / f.control['cwd']
    source = f.paths[1]
    nested = f.send(paths=[source], folder='control/nested')
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == nested)
    assert receipt['ok'] and receipt['check'] == 'checksum', receipt
    assert (cwd / 'control/nested' / source.name).read_bytes() == source.read_bytes()
    for request, folder in enumerate(['../../local-escaped', '..', 'control/..',
                                      'control/../../../local-escaped'], 210):
        f.backend.send(c='rclone', op='send', id=request, remote='gdrive', folder=folder, paths=[str(source)])
        reply = f.backend.wait(lambda e: e['t'] == 'rclonestarted' and e['requestId'] == request)
        assert not reply['ok'] and 'id' not in reply and reply['error'] == FOLDER_ERROR, (folder, reply)
    f.backend.send(c='jobs', op='list')
    assert [j['id'] for j in f.backend.wait(lambda e: e['t'] == 'jobs')['jobs']] == [nested]
    copies = sorted(str(p.relative_to(f.root)) for p in f.root.rglob(source.name))
    assert copies == sorted(['source/' + source.name, f.control['cwd'] + '/control/nested/' + source.name]), copies


def batch_special_names(f):
    f.configure(real=f.control['real_binary'])
    (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    folder = f.root / 'source/specials'
    folder.mkdir()
    safe = ['-dash.txt', 'two words.txt', ' leading.txt', 'glob*[?]{a,b}#;+\\.txt']
    unsafe = ['nl\nname.txt', 'cr\rname.txt', '\ttab.txt']
    paths = []
    for index, name in enumerate(safe + unsafe):
        path = folder / name
        path.write_bytes(f'payload-{index}'.encode())
        paths.append(path)
    destination = f.root / 'remote'
    ident = f.send(paths=paths, folder=str(destination))
    job = f.backend.state(ident, 'done')
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert receipt['ok'] and receipt['check'] == 'checksum', (job, receipt)
    for path in paths:
        assert (destination / path.name).read_bytes() == path.read_bytes(), path.name
    copies = [c for c in f.calls() if c[0] in ('copy', 'copyto')]
    assert sum(1 for c in copies if c[0] == 'copy') == 1, copies
    assert sum(1 for c in copies if c[0] == 'copyto') == len(unsafe), copies


def batch_mixed_unreadable_and_existing(f):
    local_remote(f)
    folder = f.root / 'source/mixed'
    folder.mkdir()
    destination = f.root / 'remote'
    destination.mkdir()
    new_files = []
    for index in range(5):
        path = folder / f'new-{index}.txt'
        path.write_bytes(f'new-{index}'.encode())
        new_files.append(path)
    existing = folder / 'existing.txt'
    existing.write_bytes(b'already-there')
    target_existing = destination / 'existing.txt'
    target_existing.write_bytes(b'already-there')
    st = existing.stat()
    os.utime(target_existing, ns=(st.st_atime_ns, st.st_mtime_ns))
    unreadable = folder / 'unreadable.txt'
    unreadable.write_bytes(b'locked')
    unreadable.chmod(0)
    try:
        ident = f.send(paths=new_files + [existing, unreadable], folder=str(destination))
        failed = f.backend.state(ident, 'failed')
        receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
        assert not receipt['ok'] and 'unreadable.txt' in receipt['error'], (failed, receipt)
        for path in new_files + [existing]:
            assert (destination / path.name).read_bytes() == path.read_bytes(), path.name
        unreadable.chmod(0o644)
        f.backend.send(c='jobs', op='retry', id=ident)
        f.backend.wait(lambda e: e['t'] == 'job' and e['job']['id'] == ident and e['job']['state'] == 'running')
        job = f.backend.state(ident, 'done')
        assert job['total'] == 1 and job['check'] == 'checksum', job
        assert (destination / 'unreadable.txt').read_bytes() == b'locked'
    finally:
        unreadable.chmod(0o644)




def batch_unselected_sibling_skip(f):
    f.configure(real=f.control['real_binary'])
    (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    folder = f.root / 'source/siblings'
    folder.mkdir()
    a = folder / 'alpha.txt'
    b = folder / 'beta.txt'
    a.write_bytes(b'alpha-data')
    b.write_bytes(b'beta-data')
    (folder / 'unselected-link').symlink_to('alpha.txt')
    os.mkfifo(folder / 'unselected-fifo')
    destination = f.root / 'remote'
    ident = f.send(paths=[a, b], folder=str(destination))
    job = f.backend.state(ident, 'done')
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert receipt['ok'] and receipt['check'] == 'checksum', (job, receipt)
    assert (destination / 'alpha.txt').read_bytes() == b'alpha-data'
    assert (destination / 'beta.txt').read_bytes() == b'beta-data'
    assert not (destination / 'unselected-link').exists()
    assert not (destination / 'unselected-fifo').exists()
    copies = [c for c in f.calls() if c[0] in ('copy', 'copyto')]
    assert [c[0] for c in copies] == ['copy'], copies


def batch_unicode_normalization_env(f):
    f.configure(real=f.control['real_binary'])
    (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    folder = f.root / 'source/nfd'
    folder.mkdir()
    nfd1 = folder / 'cafe\u0301-1.txt'
    nfd2 = folder / 'cafe\u0301-2.txt'
    plain1 = folder / 'plain-1.txt'
    plain2 = folder / 'plain-2.txt'
    for idx, path in enumerate([nfd1, nfd2, plain1, plain2]):
        path.write_bytes(f'nfd-{idx}'.encode())
    destination = f.root / 'remote'
    ident = f.send(paths=[nfd1, nfd2, plain1, plain2], folder=str(destination))
    job = f.backend.state(ident, 'done')
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert receipt['ok'] and receipt['check'] == 'checksum', (job, receipt)
    delivered = {unicodedata.normalize('NFC', p.name): p.read_bytes() for p in destination.iterdir()}
    assert len(delivered) == 4, delivered
    for path in [nfd1, nfd2, plain1, plain2]:
        assert delivered[unicodedata.normalize('NFC', path.name)] == path.read_bytes()
    copies = [c for c in f.calls() if c[0] in ('copy', 'copyto')]
    assert sum(1 for c in copies if c[0] == 'copy') == 1, copies
    assert sum(1 for c in copies if c[0] == 'copyto') == 2, copies


def batch_nfc_nfd_and_case_siblings(f):
    f.configure(real=f.control['real_binary'])
    (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    folder = f.root / 'source/collide'
    folder.mkdir()
    names = ['caf\u00e9.txt', 'cafe\u0301.txt', 'Report.txt', 'report.txt', 'alpha.txt', 'beta.txt']
    paths = []
    for idx, name in enumerate(names):
        path = folder / name
        path.write_bytes(f'collide-{idx}'.encode())
        paths.append(path)
    destination = f.root / 'remote'
    ident = f.send(paths=paths, folder=str(destination))
    job = f.backend.state(ident, 'done')
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert receipt['ok'] and receipt['check'] == 'checksum', (job, receipt)
    for path in paths:
        assert (destination / path.name).read_bytes() == path.read_bytes(), path.name
    copies = [c for c in f.calls() if c[0] in ('copy', 'copyto')]
    assert sum(1 for c in copies if c[0] == 'copy') == 1, copies
    assert sum(1 for c in copies if c[0] == 'copyto') == 4, copies


def batch_respelled_name_never_false_checked(f):
    f.configure(real=f.control['real_binary'])
    (f.root / 'bin/rclone').symlink_to(f.control['real_stub'])
    folder = f.root / 'source/respelled'
    folder.mkdir()
    a = folder / 'a.txt'
    b = folder / 'b.txt'
    icon = folder / 'Icon\u240d'
    a.write_bytes(b'a')
    b.write_bytes(b'b')
    icon.write_bytes(b'mac-icon')
    destination = f.root / 'remote'
    ident = f.send(paths=[a, b, icon], folder=str(destination))
    receipt = f.backend.wait(lambda e: e['t'] == 'rclonesent' and e['id'] == ident)
    assert (destination / 'a.txt').read_bytes() == b'a'
    assert (destination / 'b.txt').read_bytes() == b'b'
    if receipt['ok']:
        assert (destination / icon.name).read_bytes() == b'mac-icon', receipt
    else:
        assert receipt['check'] == 'none' and not receipt['receipt'], receipt
    copies = [c for c in f.calls() if c[0] in ('copy', 'copyto')]
    assert sum(1 for c in copies if c[0] == 'copy') == 1, copies
    assert sum(1 for c in copies if c[0] == 'copyto') == 1, copies


def cases(real, stub):
    result = [
        ('inherited local copy-links cannot escape the selected tree', source_link,
         dict(stub=False, inherited={'RCLONE_LOCAL_COPY_LINKS': 'true'})),
        ('late symlink cannot be followed by inherited traversal aliases', source_link,
         dict(stub=False, late_link=True, inherited={'RCLONE_LOCAL_COPY_LINKS': 'true',
              'RCLONE_COPY_LINKS': 'true', 'RCLONE_CONFIG_LOCAL_COPY_LINKS': 'true',
              'RCLONE_LOCAL_SKIP_LINKS': 'true', 'RCLONE_SKIP_SPECIALS': 'true'})),
        ('inherited quiet logging cannot abort a send', reporting,
         dict(stub=False, inherited={'RCLONE_QUIET': 'true'})),
        ('inherited verbose logging cannot abort a send', reporting,
         dict(stub=False, inherited={'RCLONE_VERBOSE': '1'})),
        ('a reported skipped descendant fails even after it disappears', transient_skip,
         dict(stub=False, transient_skip=True)),
    ]
    for kind in ['symlink', 'directory-link', 'dangling-link', 'fifo', 'socket']:
        result.append((kind + ' descendant is refused by name', skipped_descendant,
                       dict(stub=False, unsupported=kind)))
    for directory in [False, True]:
        result.append(('colon folder joins ' + ('directory' if directory else 'file') + ' correctly',
                       colon_folder, dict(stub=False, directory=directory)))
    result.append(('parent folder components are refused before a job', parent_folder,
                   dict(stub=False, cwd='work/a/b')))
    result.append(('batched special names and control-character fallbacks arrive unchanged',
                   batch_special_names, dict(stub=False)))
    result.append(('batched mix with existing and unreadable file retries only the failure',
                   batch_mixed_unreadable_and_existing, dict(stub=False)))
    result.append(('unselected sibling symlink and fifo do not fail a batched send',
                   batch_unselected_sibling_skip, dict(stub=False)))
    result.append(('NFD names under RCLONE_LOCAL_UNICODE_NORMALIZATION use copyto and arrive',
                   batch_unicode_normalization_env,
                   dict(stub=False, inherited={'RCLONE_LOCAL_UNICODE_NORMALIZATION': 'true'})))
    result.append(('NFC/NFD and case-colliding siblings route to single-file path and arrive',
                   batch_nfc_nfd_and_case_siblings, dict(stub=False)))
    result.append(('respelled Standard-encoding name routes to copyto and never false-checks',
                   batch_respelled_name_never_false_checked, dict(stub=False)))
    for _, _, options in result:
        options.update(real_binary=real, real_stub=str(stub))
    return result
