"""Copied folders whose records are missing, evicted or on a drive whose change times prove nothing."""
from contextlib import contextmanager
import errno
import os
from pathlib import Path
import tempfile
import time

from publication import LATE, replace_late, stopped
from storage import UNRECORDED
from transfers import DATA, OLD, tree
from wire import MARKER

HISTORY_CAP = 128 * 1024 * 1024


def folder(parent, name):
    source = parent / name
    (source / "nested").mkdir(parents=True)
    (source / "one").write_bytes(DATA)
    (source / "nested/two").write_bytes(DATA[::-1])
    return source


def landing(parent, name):
    dest = parent / name
    dest.mkdir(mode=0o700)
    return dest


@contextmanager
def drives(fixture):
    """The fixture's own drive, and /var/tmp where that is another one a test may write to."""
    roots = [fixture.root]
    try:
        held = tempfile.TemporaryDirectory(prefix="flea-forced-", dir="/var/tmp")
    except OSError:
        yield roots
        return
    with held as directory:
        root = Path(directory).resolve()
        assert root.is_absolute() and not root.is_relative_to(Path.home())
        (root / MARKER).touch(exist_ok=False)
        if root.stat().st_dev != fixture.root.stat().st_dev:
            roots.append(root)
        yield roots
        assert not list(root.rglob(".flea-private-*"))


def lose(target, child):
    """Another program removes a child and puts the folder's date back. Says whether the folder kept its length."""
    before = target.stat()
    time.sleep(LATE)
    (target / child).unlink()
    os.utime(target, ns=(before.st_atime_ns, before.st_mtime_ns))
    after = target.stat()
    assert after.st_mtime_ns == before.st_mtime_ns and after.st_ctime_ns > before.st_ctime_ns
    return after.st_size == before.st_size


def full_store_move_keeps_source_of_missing_child(fixture, other):
    """ext4 keeps a folder's length when an entry goes, so only the number of items shows the loss there."""
    fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
    with drives(fixture) as roots:
        for index, root in enumerate(roots):
            source, dest = folder(other, f"item-{index}"), landing(root, "missing")
            before, target, kept = tree(source), dest / source.name, []
            done, reply = stopped(fixture, "move", source, dest, "renamed", lambda at: kept.append(lose(at, "one")))
            print(f"drive={root.parent} length_kept={kept[0]}", flush=True)
            assert tree(source) == before, (done, reply)
            assert (done["ok"], done["failed"]) == (0, 1), done
            assert reply["msg"] == "there is nothing to undo", reply
            assert tree(target) == {name: data for name, data in before.items() if name != "one"}
            # Even an untouched cross-device landing lacks the records needed to remove the source.
            target.rename(dest / "first")
            done, reply = stopped(fixture, "move", source, dest, "undo-claim", lambda _: time.sleep(LATE))
            assert (done["ok"], done["failed"]) == (0, 1), done
            assert reply["t"] == "error" and tree(source) == tree(target) == before, reply


def replaced(fixture, drive, op, source, dest, whole=True):
    """Another file takes a public child's place: during the copy on FUSE, which writes in place, after the rename on SMB."""
    fixture.env[drive] = str(dest)
    before, target = tree(source), dest / source.name
    call, child, at = "renamed", "one", None
    if drive == "FLEA_FAULT_FUSE":
        # The copy reads the folder in this order, so the first child is whole when the last one closes.
        names = [{"nested": "nested/two"}.get(name, name) for name in os.listdir(source)]
        call, child, at = "closed", names[0], target / names[-1]
    done, reply = stopped(fixture, op, source, dest, call, lambda to: replace_late(to, child, True), at)
    del fixture.env[drive]
    left = tree(target)
    assert left == {**before, child: OLD} if whole else left[child] == OLD, (done, reply, sorted(left))
    assert tree(source) == before, (done, reply)
    assert (done["ok"], done["failed"]) == ((0, 1) if op == "move" else (1, 0)), done
    assert reply["t"] == "error", reply
    return reply


def unrecorded(fixture, other, drive, op):
    fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
    reply = replaced(fixture, drive, op, folder(other, "item"), landing(fixture.root, "original"))
    assert "forced fault: record-store" in (fixture.root / "backend.stderr").read_text()
    assert reply["msg"] == UNRECORDED, reply


def fuse_move_without_records_undo_keeps_replacement(fixture, other):
    unrecorded(fixture, other, "FLEA_FAULT_FUSE", "move")


def fuse_copy_without_records_undo_keeps_replacement(fixture, other):
    unrecorded(fixture, other, "FLEA_FAULT_FUSE", "copy")


def smb_move_without_records_undo_keeps_replacement(fixture, other):
    unrecorded(fixture, other, "FLEA_FAULT_SMB", "move")


def smb_copy_without_records_undo_keeps_replacement(fixture, other):
    unrecorded(fixture, other, "FLEA_FAULT_SMB", "copy")


def recorded_folders_undo_on_fuse_and_smb(fixture, other):
    """With its records a folder on these drives still goes and comes back, and a replaced child still keeps it there."""
    for drive in ("FLEA_FAULT_FUSE", "FLEA_FAULT_SMB"):
        for op in ("copy", "move"):
            source, dest = folder(other, f"{drive}-{op}"), landing(fixture.root, f"{drive}-{op}")
            before = tree(source)
            fixture.env[drive] = str(dest)
            with fixture.backend() as wire:
                wire.transfer(op, source, dest)
                wire.transfer_result(source.name)
                assert source.exists() == (op == "copy") and tree(dest / source.name) == before
                reply = wire.undo()
            assert reply["t"] == "undone" and tree(source) == before and tree(dest) == {}, (drive, op, reply)
            # A refused move is a partial copy, so Undo takes back the items its records name and keeps the other file.
            reply = replaced(fixture, drive, op, source, dest, whole=op == "copy")
            assert ("changed since this operation" if op == "copy" else "it was replaced after the copy") in reply["msg"], reply


def records(fixture):
    return {path for path in Path(fixture.env["FLEA_UNDO_DIR"]).glob("undo-lists/*") if path.is_file()}


def evict(fixture, source, dest):
    """A second folder copy whose records grow to the history's cap, so the next start drops the records of the first."""
    older = records(fixture)
    assert older
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    newest, = records(fixture) - older
    os.truncate(newest, HISTORY_CAP)
    with fixture.backend() as wire:
        assert not older & records(fixture) or wire.request("devs", c="devs", paths=[str(dest)], id=78)
        assert not older & records(fixture), "the history kept the older records"
        reply = wire.undo()
        assert reply["t"] == "undone" and not (dest / source.name).exists(), reply
        return wire.undo()


@contextmanager
def failed_look(fixture, look):
    """The first look into the landed folder fails with the errno in `look`, and every later one is answered."""
    if look:
        fixture.env["FLEA_FAULT_LOOK"] = look
    yield
    if look:
        del fixture.env["FLEA_FAULT_LOOK"]
        assert f"failed look: {look}" in (fixture.root / "backend.stderr").read_text()


def evicted(fixture, at, away, index=0, drive=None, look=None):
    dest = landing(at, f"evicted-{index}")
    source, second = folder(away, f"first-{index}"), folder(away, f"second-{index}")
    before, target = tree(source), dest / source.name
    if drive:
        fixture.env[drive] = str(dest)
    with failed_look(fixture, look):
        stopped(fixture, "copy", source, dest, "renamed", lambda to: replace_late(to, "one", True), undo=False)
    reply = evict(fixture, second, dest)
    assert tree(target) == {**before, "one": OLD}, (at, reply)
    assert reply["t"] == "error", reply
    if drive:
        assert reply["msg"] == UNRECORDED, reply
        return
    if look:
        return
    # An untouched folder also stays when its records were evicted.
    target.rename(dest / "kept")
    stopped(fixture, "copy", source, dest, "undo-claim", lambda _: time.sleep(LATE), undo=False)
    reply = evict(fixture, second, dest)
    assert reply["t"] == "error" and tree(target) == before, (at, reply)


def evicted_record_undo_keeps_hidden_replacement(fixture, other):
    """A replacement hidden while the records were whole still shows once the history's size cap has taken them."""
    with drives(fixture) as roots:
        for index, root in enumerate(roots):
            print(f"drive={root.parent}", flush=True)
            evicted(fixture, root, other, index)


def evicted_record_undo_keeps_replacement_in_shared_memory(fixture, other):
    evicted(fixture, other, fixture.root)


def evicted_record_undo_keeps_replacement_on_smb(fixture, other):
    evicted(fixture, fixture.root, other, drive="FLEA_FAULT_SMB")


def unread_drive(fixture, other, op):
    """The drive's type cannot be read once, just after another file took a child's place. The next reading works."""
    fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
    with drives(fixture) as roots:
        for index, root in enumerate(roots):
            source, dest = folder(other, f"item-{index}"), landing(root, "unread")
            before, target = tree(source), dest / source.name
            with failed_look(fixture, f"statfs {errno.EIO}"):
                done, reply = stopped(fixture, op, source, dest, "renamed", lambda to: replace_late(to, "one", True))
            print(f"drive={root.parent} ok={done['ok']} undo={reply['t']}", flush=True)
            assert tree(source) == before, (done, reply)
            assert tree(target) == {**before, "one": OLD}, (done, reply)
            assert (done["ok"], done["failed"], reply["t"]) == (int(op == "copy"), int(op == "move"), "error"), (done, reply)


def unread_drive_move_keeps_source(fixture, other):
    unread_drive(fixture, other, "move")


def unread_drive_undo_keeps_replacement(fixture, other):
    unread_drive(fixture, other, "copy")


def evicted_after_failed_look(fixture, other, look):
    with drives(fixture) as roots:
        for index, root in enumerate(roots):
            print(f"drive={root.parent}", flush=True)
            evicted(fixture, root, other, index, look=look)


def evicted_record_undo_keeps_replacement_of_unread_drive(fixture, other):
    evicted_after_failed_look(fixture, other, f"statfs {errno.EIO}")


def evicted_record_undo_keeps_replacement_of_unread_folder(fixture, other):
    """A folder that anyone may read refuses one look, so its records do not stand in for that look."""
    evicted_after_failed_look(fixture, other, f"open64 {errno.EACCES}")


def mounted(fixture, dest, drive="nfs4 server:/export", *, match_device=False):
    """A mount table in which `dest` is a remote drive. The kernel writes these four characters in a path in octal."""
    point = "".join(f"\\{ord(char):03o}" if char in " \t\n\\" else char for char in str(dest))
    table = fixture.root / "mounts"
    body = Path("/proc/self/mountinfo").read_text()
    if match_device:
        dev = dest.stat().st_dev
        table.write_text(f"9999 1 {os.major(dev)}:{os.minor(dev)} / {point} rw - {drive} rw\n{body}")
    else:
        table.write_text(f"{body}9999 1 0:9999 / {point} rw - {drive} rw\n")
    return str(table)


def silent_look_keeps_first_reading(fixture, other):
    """The drive stops answering when it is asked for its type, just after another file took a child's place. The copy goes
    on in time, a move keeps its source, and Undo removes nothing."""
    fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
    for op in ("move", "copy"):
        source, dest = folder(other, op), landing(fixture.root, f"remote-{op}")
        before, target, started = tree(source), dest / source.name, []
        release = fixture.root / f"release-{op}"
        fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest), FLEA_FAULT_RELEASE=str(release))

        def change(to):
            replace_late(to, "one", True)
            started.append(time.monotonic())

        try:
            with failed_look(fixture, "statfs hold"):
                done, _ = stopped(fixture, op, source, dest, "renamed", change, undo=False)
                waited = time.monotonic() - started[0]
        finally:
            release.touch()
        print(f"{op} answered after {waited:.2f} s", flush=True)
        assert 4.5 < waited < 7, (op, waited, done)
        del fixture.env["FLEA_FAULT_MOUNTS"], fixture.env["FLEA_FAULT_RELEASE"]
        with fixture.backend() as wire:
            reply = wire.undo()
        assert tree(source) == before and tree(target) == {**before, "one": OLD}, (op, done, reply)
        assert (done["ok"], done["failed"], reply["t"]) == (int(op == "copy"), int(op == "move"), "error"), (done, reply)


def undo_silent_drive_type(fixture, other):
    """A remote drive answers every look but the one for its type. Undo gives up on it in time and removes nothing. Its path
    has the characters that a mount table escapes."""
    dest = landing(fixture.root, "remote drive\twith\na \\040")
    source = folder(other, "item")
    before, target = tree(source), dest / source.name
    mounts, release = mounted(fixture, dest), fixture.root / "release-statfs"
    for silent in (False, True):
        with fixture.backend() as wire:
            wire.transfer("copy", source, dest)
            wire.transfer_result(source.name)
        fixture.env.update(FLEA_FAULT_MOUNTS=mounts, FLEA_FAULT_RELEASE=str(release))
        with fixture.backend(*(("statfs", target, "hold") if silent else ())) as wire:
            started = time.monotonic()
            try:
                reply = wire.undo()
                waited = time.monotonic() - started
                print(f"silent={silent} answered after {waited:.2f} s", flush=True)
                if silent:
                    assert waited < 5.5 and (reply["t"], reply["msg"]) == ("error", UNRECORDED), (waited, reply)
                    assert tree(target) == before
                else:
                    assert reply["t"] == "undone" and tree(dest) == {}, reply
            finally:
                release.touch()
        del fixture.env["FLEA_FAULT_MOUNTS"], fixture.env["FLEA_FAULT_RELEASE"]
        release.unlink()


def recorded_move_accepts_closed_folder(fixture, other):
    """A drive can land a folder its own mode closes. The look at its items fails there, and the records vouch for them."""
    for mode in ("000", "100"):
        source, dest = folder(other, f"item-{mode}"), landing(fixture.root, f"closed-{mode}")
        before, target = tree(source), dest / source.name
        fixture.env.update(FLEA_FAULT_FOLDER=f"{dest}/", FLEA_FAULT_FOLDER_MODE=mode)
        done, _ = stopped(fixture, "move", source, dest, "undo-claim", lambda _: time.sleep(LATE), undo=False)
        assert target.stat().st_mode & 0o777 == int(mode, 8)
        target.chmod(0o700)
        assert (done["ok"], done["failed"]) == (1, 0), (mode, done)
        assert not source.exists() and tree(target) == before


CASES = (
    full_store_move_keeps_source_of_missing_child,
    fuse_move_without_records_undo_keeps_replacement, fuse_copy_without_records_undo_keeps_replacement,
    smb_move_without_records_undo_keeps_replacement, smb_copy_without_records_undo_keeps_replacement,
    recorded_folders_undo_on_fuse_and_smb, evicted_record_undo_keeps_hidden_replacement,
    evicted_record_undo_keeps_replacement_in_shared_memory, evicted_record_undo_keeps_replacement_on_smb,
    unread_drive_move_keeps_source, unread_drive_undo_keeps_replacement,
    evicted_record_undo_keeps_replacement_of_unread_drive, evicted_record_undo_keeps_replacement_of_unread_folder,
    silent_look_keeps_first_reading, undo_silent_drive_type, recorded_move_accepts_closed_folder,
)
