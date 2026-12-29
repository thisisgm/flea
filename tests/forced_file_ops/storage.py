"""Undo and move evidence when the drives that keep it are full, shared, plain or slow."""
import ctypes
import errno
import os
from pathlib import Path
import time

from recovery_r3 import prepare, swap_in_one_tick
from reversal import copy
from safeguards import CHANGED, quiet
from transfers import DATA, OLD, transfer_paths, tree

UNSAVED = "its recovery record could not be saved"


def full_record_store(fixture, other):
    """A runtime folder with no room for a folder's records costs neither the move nor its Undo."""
    source, dest = transfer_paths(fixture, other, folder=True)
    before = tree(source)
    target = dest / source.name
    fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name)
        assert "forced fault: record-store" in (fixture.root / "backend.stderr").read_text()
        assert not source.exists() and tree(target) == before
        assert wire.undo()["t"] == "undone"
        assert tree(source) == before and not target.exists()
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
        assert wire.undo()["t"] == "undone"
        assert tree(dest) == {}
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
        quiet()
        (target / "one").write_bytes(OLD)
        assert wire.undo()["msg"] == CHANGED
    assert tree(target) == {**before, "one": OLD}


def move_keeps_source_of_unread_copy(fixture, other):
    """Past the record limits a move walks the landed tree, and a folder it cannot read there keeps the source."""
    source, dest = other / "long", fixture.root / "destination"
    dest.mkdir(mode=0o700)
    deepest = source
    for level in range(10):
        deepest = deepest / f"{level}{'d' * 249}"
    deepest.mkdir(parents=True)
    # 12,000 records of about 2.8 KB each pass the 32 MiB limit of one tree.
    count = 12_000
    folder = os.open(deepest, os.O_RDONLY)
    for index in range(count):
        os.close(os.open(f"{index:05d}{'f' * 245}", os.O_CREAT | os.O_WRONLY, 0o600, dir_fd=folder))
    os.close(folder)
    target = dest / source.name
    unread = target / deepest.relative_to(source)
    for readable in (False, True):
        with fixture.backend("renamed", str(dest) + "/", "resume") as wire:
            wire.transfer("move", source, dest)
            wire.wait_stopped()
            if not readable:
                unread.chmod(0)
            wire.resume()
            done, seen = wire.until("transferdone")
        if readable:
            assert (done["ok"], done["failed"]) == (1, 0), seen
            assert not source.exists() and len(os.listdir(unread)) == count
            return
        unread.chmod(0o700)
        assert source.is_dir() and len(os.listdir(deepest)) == count, done
        item, = (row for row in seen if row["t"] == "transferitem")
        assert (done["ok"], done["failed"]) == (0, 1) and item["err"].endswith("; both kept"), item
        target.rename(dest / "first")


def record_without_attributes(fixture, other):
    """The folder of recovery records is on a drive with no extended attributes, as an NFSv3 home folder is."""
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    claims.mkdir(mode=0o700)
    for name, folder in (("file", False), ("folder", True)):
        base = fixture.root / name
        base.mkdir()
        source, dest = other / name, base / "dest"
        dest.mkdir(mode=0o700)
        if folder:
            source.mkdir()
            (source / "one").write_bytes(DATA)
        else:
            source.write_bytes(DATA)
        with fixture.backend() as wire:
            wire.transfer("copy", source, dest)
            wire.transfer_result(source.name)
        with fixture.backend(before=lambda: plain_mount(claims)) as wire:
            reply = wire.undo()
        assert reply["t"] == "undone" and tree(dest) == {}, (name, reply)


def plain_mount(at):
    """Runs in the child before it starts the backend: a private mount of ramfs, which has no user attributes."""
    libc = ctypes.CDLL(None, use_errno=True)
    uid, gid = os.getuid(), os.getgid()

    def check(result):
        if result:
            raise OSError(ctypes.get_errno(), "private mount")

    new_mounts, new_user = 0x00020000, 0x10000000
    check(libc.unshare(new_mounts | new_user))
    Path("/proc/self/setgroups").write_text("deny")
    Path("/proc/self/uid_map").write_text(f"{uid} {uid} 1")
    Path("/proc/self/gid_map").write_text(f"{gid} {gid} 1")
    check(libc.mount(b"ramfs", os.fsencode(at), b"ramfs", 0, b"mode=0700"))
    try:
        os.setxattr(at, "user.flea.test", b"")
    except OSError as error:
        assert error.errno == errno.EOPNOTSUPP, error
    else:
        raise AssertionError("the plain drive keeps attributes")


def unsaved_record_keeps_folder(fixture, other):
    """A full state drive refuses Undo of a folder before anything goes, however often, until there is room."""
    dest, target = copy(fixture, other, folder=True)
    refused_until_room(fixture, target)
    assert not target.exists() and tree(dest) == {}


def unsaved_record_keeps_merge(fixture, other):
    source, dest = transfer_paths(fixture, other, folder=True)
    target = dest / source.name
    target.mkdir(mode=0o700)
    (target / "own").write_bytes(OLD)
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest, choice="merge")
        wire.transfer_result(source.name)
    refused_until_room(fixture, target)
    assert tree(target) == {"own": OLD}


def refused_until_room(fixture, target):
    whole = tree(target)
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    with fixture.backend("write", str(claims) + "/", errno.ENOSPC) as wire:
        for attempt in range(3):
            reply = wire.undo()
            assert tree(target) == whole, (attempt, reply)
            assert reply["t"] == "error" and UNSAVED in reply["msg"], (attempt, reply)
            assert reply["undo"]["retry"], (attempt, reply)
    with fixture.backend() as wire:
        reply = wire.undo()
        assert reply["t"] == "undone", reply


def detached_batch_keeps_records(fixture, other):
    """1,230 folders copied at once share one record file, which counts once toward the limit of a detached history."""
    undo_dir = Path(fixture.env["FLEA_UNDO_DIR"])
    (undo_dir / "undo-journal").write_bytes(b"unreadable")
    (undo_dir / "undo-journal").chmod(0o600)
    dest = fixture.root / "destination"
    dest.mkdir(mode=0o700)
    sources = [other / f"folder-{index:04d}" for index in range(1230)]
    for source in sources:
        source.mkdir()
    (sources[0] / "nested").mkdir()
    (sources[0] / "nested/one").write_bytes(DATA)
    target, saved = dest / sources[0].name, dest / "saved"
    fixture.env["FLEA_FAULT_ONCE"] = "1"
    with fixture.backend("renamed", str(dest) + "/", "resume", nofile=128) as wire:
        wire.send(c="transfer", op="copy", paths=list(map(str, sources)), dest=str(dest))
        wire.wait_stopped()
        swap_in_one_tick(target, saved, "nested/one")
        wire.resume()
        done, _ = wire.until("transferdone")
        assert (done["ok"], done["failed"]) == (len(sources), 0), done
        lists = [path for path in fixture.root.rglob("undo-lists/*") if path.is_file()]
        fds = len(list(Path(f"/proc/{wire.proc.pid}/fd").iterdir()))
        print(f"folders={len(sources)} lists={len(lists)} open_fds={fds}", flush=True)
        reply = wire.undo()
    swapped = target / "nested/one"
    assert swapped.is_file() and swapped.read_bytes() == OLD, reply
    assert saved.read_bytes() == DATA
    assert reply["t"] == "error" and reply["msg"] == CHANGED, reply
    assert len(lists) == 1 and fds < 16, (lists, fds)


def stalled_rename(fixture, other, *, cancel):
    """The drive stops answering while an item is on its way back. The reply does not wait for it, and it still lands."""
    dest, target, record, older = prepare(fixture, other)
    release = fixture.root / "release-recovery"
    fixture.env["FLEA_FAULT_RELEASE"] = str(release)
    stderr = fixture.root / "backend.stderr"
    with fixture.backend("recovery-wait", target, "hold") as wire:
        started = time.monotonic()
        wire.send(c="undo")
        try:
            while "forced fault: recovery-wait hold" not in stderr.read_text():
                assert time.monotonic() - started < 4, "recovery did not reach the rename"
                time.sleep(0.01)
            if cancel:
                started = time.monotonic()
                wire.send(c="transfercancel", id=1)
            reply, _ = wire.until("error", "undone")
            waited = time.monotonic() - started
            print(f"cancel={cancel} answered after {waited:.2f} s", flush=True)
            assert waited < (2 if cancel else 5.5), (waited, reply)
            assert reply["t"] == "error" and reply["msg"].endswith("is still being put back"), reply
            assert reply["msg"].startswith("cancelled") == cancel, reply
            assert record.is_file() and older.exists() and not target.exists()
        finally:
            release.touch()
        deadline = time.monotonic() + 10
        while record.exists() or not target.exists():
            assert time.monotonic() < deadline, ("the late item or its record was left behind", list(dest.iterdir()))
            time.sleep(0.01)
        # The late item is no answer to a request, and it does not start the undo that was refused.
        reply = wire.request("devs", c="devs", paths=[str(older)], id=78)
        assert reply["id"] == 78 and older.exists(), reply
        assert tree(dest) == {target.name: DATA}
        assert wire.undo()["t"] == "undone" and not older.exists()


def recovery_stalled_rename(fixture, other):
    stalled_rename(fixture, other, cancel=False)


def recovery_stalled_rename_cancelled(fixture, other):
    stalled_rename(fixture, other, cancel=True)


CASES = (
    full_record_store, move_keeps_source_of_unread_copy, record_without_attributes,
    unsaved_record_keeps_folder, unsaved_record_keeps_merge, detached_batch_keeps_records,
    recovery_stalled_rename, recovery_stalled_rename_cancelled,
)
