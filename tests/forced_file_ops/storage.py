"""Undo and move evidence when the drives that keep it are full, shared, plain or slow."""
import ctypes
import errno
import os
from pathlib import Path
import time

from recovery_r3 import backlog, prepare, swap_in_one_tick
from reversal import copy
from safeguards import CHANGED, quiet
from transfers import DATA, OLD, transfer_paths, tree

UNSAVED = "its recovery record could not be saved"
UNRECORDED = "the record of this copied folder could not be read"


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
    """Past the record limits a move walks the landed tree, and a folder it cannot read there keeps the source.

    When the folder's own change time moved as well, it is no longer the folder the copy published, and Undo does not take
    it. A rename does that by itself in a later clock tick, so the first round, which leaves it to the machine, allows both.
    """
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
    kept, unowned = "; both kept", f"; undo cannot remove the partial copy of {source.name}: the destination changed"
    for index, (readable, late) in enumerate(((False, False), (False, True), (True, False))):
        with fixture.backend("renamed", str(dest) + "/", "resume") as wire:
            wire.transfer("move", source, dest)
            wire.wait_stopped()
            if late:
                quiet()
                target.chmod(target.stat().st_mode & 0o777)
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
        assert (done["ok"], done["failed"]) == (0, 1), item
        assert item["err"].endswith((kept + unowned,) if late else (kept, kept + unowned)), item
        target.rename(dest / f"kept-{index}")


def record_without_attributes(fixture, other):
    """The folder of recovery records is on a drive with no extended attributes, as an NFSv3 home folder is.

    Every system refuses the attribute calls through a filter. One that lets a test mount a drive uses a real ramfs, too.
    """
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    claims.mkdir(mode=0o700)
    drives = ("filter", "ramfs") if may_mount(claims) else ("filter",)
    print(f"drives={','.join(drives)}", flush=True)
    for drive, folder in ((drive, folder) for drive in drives for folder in (False, True)):
        name = f"{drive}-{'folder' if folder else 'file'}"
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
        if drive == "filter":
            fixture.env["FLEA_FAULT_NOXATTR"] = str(claims)
        with fixture.backend(before=(lambda: plain_mount(claims)) if drive == "ramfs" else None) as wire:
            reply = wire.undo()
        fixture.env.pop("FLEA_FAULT_NOXATTR", None)
        assert reply["t"] == "undone" and tree(dest) == {}, (name, reply)


def may_mount(at):
    """Tries the mount in a child of its own. Some systems and containers refuse it to an ordinary user."""
    child = os.fork()
    if not child:
        code = 255
        try:
            plain_mount(at)
            code = 0
        except OSError as error:
            code = error.errno
        finally:
            os._exit(code)
    code = os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])
    assert code in (0, errno.EPERM, errno.EACCES), f"private mount: {os.strerror(code)}"
    return code == 0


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
    assert reply["t"] == "error" and "changed since this operation" in reply["msg"], reply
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


def held_records(claims):
    """The records whose lock a recovery worker holds. It keeps the lock for as long as it runs."""
    ours = {record.stat().st_ino for record in claims.glob("claim-*")}
    locked = {int(line.split()[-3].rpartition(":")[2]) for line in Path("/proc/locks").read_text().splitlines()
              if " FLOCK " in line and "->" not in line}
    return len(ours & locked)


def recovery_workers_stay_bounded(fixture, other):
    """Undo after undo against a drive that stopped answering leaves four workers on it and the other records alone."""
    dest, _, claims, older = backlog(fixture, other, 5)
    release = fixture.root / "release-recovery"
    fixture.env["FLEA_FAULT_RELEASE"] = str(release)
    with fixture.backend("recovery-wait", str(dest) + "/", "hold") as wire:
        try:
            for attempt in range(1, 30):
                before = held_records(claims)
                wire.send(c="undo")
                deadline = time.monotonic() + 4
                while held_records(claims) == before and wire.queue.empty():
                    assert time.monotonic() < deadline, "the undo neither started a worker nor answered"
                    time.sleep(0.01)
                if wire.queue.empty():
                    # A cancel that comes before the worker reaches the rename turns it away, and the next undo tries again.
                    time.sleep(0.1)
                    wire.send(c="transfercancel", id=attempt)
                reply, _ = wire.until("error", "undone")
                if reply["t"] == "undone":
                    break
                assert "put back" in reply["msg"], reply
            held = held_records(claims)
            print(f"undos={attempt} workers={held}", flush=True)
            assert held == 4, (held, reply)
            assert reply["t"] == "undone" and not older.exists(), reply
            assert len(list(claims.glob("claim-*"))) == 6 and not list(dest.glob("item*")), list(dest.iterdir())
        finally:
            release.touch()
        deadline = time.monotonic() + 10
        while len(list(claims.glob("claim-*"))) > 2 or held_records(claims):
            assert time.monotonic() < deadline, ("a worker did not end", list(claims.iterdir()))
            time.sleep(0.01)
        reply = wire.undo()
        assert reply["msg"] == "restored 2 items from interrupted copy undos", reply
    assert tree(dest) == {name: DATA for name in ("item", *(f"item-{index}" for index in range(5)))}


def fuse_move_without_records_keeps_source(fixture, other):
    """Change times prove nothing on a FUSE drive, so a folder moved there with no room for its records keeps its source."""
    source, dest = transfer_paths(fixture, other, folder=True)
    before, target = tree(source), dest / source.name
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_STORE=str(errno.ENOSPC))
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        done, seen = wire.until("transferdone")
        item, = (row for row in seen if row["t"] == "transferitem")
        assert (done["ok"], done["failed"]) == (0, 1), done
        assert item["err"].startswith("could not verify copied items on this drive; both kept"), item
        assert "forced fault: record-store" in (fixture.root / "backend.stderr").read_text()
        assert tree(source) == before and tree(target) == before
        # Nothing tells the copy that stayed from another program's files either, so Undo leaves it.
        reply = wire.undo()
        assert reply["t"] == "error" and reply["msg"] == UNRECORDED, reply
        assert tree(source) == before and tree(target) == before, reply
    target.rename(dest / "first")
    # With its records the same move goes through, and so does its undo.
    del fixture.env["FLEA_FAULT_STORE"]
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name)
        assert not source.exists() and tree(target) == before
        assert wire.undo()["t"] == "undone"
    assert tree(source) == before and not target.exists()


CASES = (
    full_record_store, move_keeps_source_of_unread_copy, record_without_attributes,
    unsaved_record_keeps_folder, unsaved_record_keeps_merge, detached_batch_keeps_records,
    recovery_stalled_rename, recovery_stalled_rename_cancelled,
    recovery_workers_stay_bounded, fuse_move_without_records_keeps_source,
)
