"""An edit, a swap or a silent drive never costs an item that Undo or a move did not make."""
import errno
import fcntl
import os
from pathlib import Path
import time

from recovery_r3 import prepare, undo_older
from reversal import copy
from transfers import DATA, OLD, transfer_paths, tree
from wire import MARKER

SAVED = "restored an item from an interrupted copy undo"
CHANGED = "something inside the copied folder changed since this operation, so undo left it in place"


def quiet():
    # A change time moves with the kernel clock, so a change made by the test must fall in a later tick than the copy.
    time.sleep(0.02)


def rewrite(path):
    """Same size and same dates: only the change time tells."""
    before = path.stat()
    quiet()
    with path.open("r+b") as file:
        file.write(path.read_bytes()[::-1])
    os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns))
    after = path.stat()
    assert (after.st_size, after.st_mtime_ns, after.st_ino) == (before.st_size, before.st_mtime_ns, before.st_ino)
    assert after.st_ctime_ns > before.st_ctime_ns


def folder_stays(fixture, other, change):
    """Undo keeps every item of a copied folder that changed, in the window that copied it and in a later one."""
    for restart in (False, True):
        source = other / f"folder-{restart}"
        (source / "nested").mkdir(parents=True)
        (source / "one").write_bytes(DATA)
        (source / "nested/two").write_bytes(DATA[::-1])
        dest = fixture.root / f"destination-{restart}"
        dest.mkdir(mode=0o700)
        target = dest / source.name
        with fixture.backend() as wire:
            wire.transfer("copy", source, dest)
            wire.transfer_result(source.name)
            quiet()
            change(target)
            expected = tree(target)
            if not restart:
                reply = wire.undo()
        if restart:
            with fixture.backend() as wire:
                reply = wire.undo()
        assert tree(target) == expected, (restart, reply, sorted(tree(target)))
        assert reply["t"] == "error" and reply["msg"] == CHANGED, reply


def undo_folder_keeps_edited_siblings(fixture, other):
    folder_stays(fixture, other, lambda target: (target / "one").write_bytes(OLD))


def undo_folder_keeps_added_siblings(fixture, other):
    folder_stays(fixture, other, lambda target: (target / "nested/new").write_bytes(OLD))


def undo_folder_keeps_chmodded_siblings(fixture, other):
    folder_stays(fixture, other, lambda target: (target / "one").chmod(0o400))


def undo_folder_keeps_hidden_edit(fixture, other):
    folder_stays(fixture, other, lambda target: rewrite(target / "one"))


def move_folder_keeps_hidden_edit(fixture, other):
    source, dest = transfer_paths(fixture, other, folder=True)
    before = tree(source)
    target = dest / source.name
    with fixture.backend("renamed", str(dest) + "/", "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        rewrite(target / "one")
        wire.resume()
        done, _ = wire.until("transferdone")
    assert source.is_dir() and tree(source) == before, done
    assert (target / "one").read_bytes() == DATA[::-1], sorted(tree(dest))
    assert (done["ok"], done["failed"]) == (0, 1), done


def shared_copy(fixture, other):
    source = fixture.root / "item"
    source.write_bytes(DATA)
    other.chmod(0o775)
    with fixture.backend() as wire:
        wire.transfer("copy", source, other)
        wire.transfer_result(source.name)
    return other / source.name


def undo_shared_parent_race(fixture, other):
    target, saved = shared_copy(fixture, other), other / "saved"
    with fixture.backend("undo-claim", target, "resume") as wire:
        wire.send(c="undo")
        wire.wait_stopped()
        beside = sorted(path.name for path in other.iterdir())
        target.rename(saved)
        target.write_bytes(OLD)
        wire.resume()
        reply, _ = wire.until("undone", "error")
        pid = wire.proc.pid
    assert target.is_file() and target.read_bytes() == OLD, (reply, list(other.iterdir()))
    assert saved.read_bytes() == DATA and reply["t"] == "error", reply
    assert beside == sorted([MARKER, "item"]), beside
    assert not list(other.parent.glob(f".flea-private-{pid}-*"))


def undo_shared_parent_without_stage(fixture, other):
    target = shared_copy(fixture, other)
    # No folder can be made anywhere, so an unlink here would follow a look that anyone in the group can overtake.
    with fixture.backend("mkdir", "/", errno.EACCES) as wire:
        reply = wire.undo()
    assert target.is_file() and target.read_bytes() == DATA, reply
    assert reply["t"] == "error" and "no private place" in reply["msg"], reply
    # A FUSE drive makes its modes up, so they say nothing about who can write there.
    fixture.env["FLEA_FAULT_FUSE"] = str(other)
    with fixture.backend("mkdir", "/", errno.EACCES) as wire:
        reply = wire.undo()
    assert reply["t"] == "undone" and not target.exists(), reply


def undo_unsaved_claim(fixture, other):
    dest, target = copy(fixture, other)
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    with fixture.backend("write", str(claims) + "/", errno.ENOSPC) as wire:
        reply = wire.undo()
    assert target.is_file() and target.read_bytes() == DATA, reply
    assert reply["t"] == "error" and "recovery record" in reply["msg"], reply
    with fixture.backend() as wire:
        assert wire.undo()["t"] == "undone"
    assert tree(dest) == {}


def fuse_move_keeps_replacement(fixture, other):
    source, dest = transfer_paths(fixture, other)
    target, saved = dest / source.name, dest / "saved"
    fixture.env["FLEA_FAULT_FUSE"] = str(dest)
    with fixture.backend("closed", target, "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        target.rename(saved)
        target.write_bytes(DATA[::-1])
        wire.resume()
        done, _ = wire.until("transferdone")
        assert source.is_file() and source.read_bytes() == DATA, done
        assert (done["ok"], done["failed"]) == (0, 1), done
        assert wire.undo()["msg"] == "there is nothing to undo"
    assert tree(dest) == {"item": DATA[::-1], "saved": DATA}
    target.unlink()
    saved.unlink()
    with fixture.backend("closed", target, "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        # The same file settles its date after the close, as an upload does.
        os.utime(target, (1, 1))
        wire.resume()
        wire.transfer_result(source.name)
    assert not source.exists() and tree(dest) == {"item": DATA}


def restored(fixture, target):
    with fixture.backend() as wire:
        reply = wire.undo()
    assert (reply["t"], reply["path"], reply["msg"]) == ("error", str(target), SAVED), reply
    assert target.read_bytes() == DATA


def undo_recovery_unread_record(fixture, other):
    dest, target, record, older = prepare(fixture, other)
    with fixture.backend("record-read", str(record.parent) + "/", errno.EIO) as wire:
        reply = wire.undo()
    assert record.is_file(), reply
    assert reply["t"] == "undone" and not older.exists(), reply
    restored(fixture, target)
    assert tree(dest) == {target.name: DATA}


def undo_recovery_torn_record_keeps_item(fixture, other):
    _, target, record, older = prepare(fixture, other)
    whole = record.read_bytes()
    record.write_bytes(whole[:len(whole) // 2])
    undo_older(fixture, older)
    assert record.is_file()
    record.write_bytes(whole)
    restored(fixture, target)


def undo_recovery_stage_moved(fixture, other):
    dest, target, record, older = prepare(fixture, other)
    stage, = dest.glob(".flea-private-*")
    aside = dest / "moved-stage"
    stage.rename(aside)
    undo_older(fixture, older)
    assert record.is_file() and tree(aside) == {target.name: DATA}
    aside.rename(stage)
    restored(fixture, target)
    assert tree(dest) == {target.name: DATA}


def undo_recovery_restores_all(fixture, other):
    _, first, _, _ = prepare(fixture, other)
    # The taken name keeps the first item waiting while a second undo is interrupted, too.
    first.write_bytes(OLD)
    source, dest = other / "second", fixture.root / "second-dest"
    source.write_bytes(DATA)
    dest.mkdir(mode=0o700)
    second = dest / source.name
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    with fixture.backend("renamed", second, "kill") as wire:
        wire.send(c="undo")
        wire.until("eof")
    assert not second.exists()
    first.unlink()
    with fixture.backend() as wire:
        reply = wire.undo()
    assert first.read_bytes() == second.read_bytes() == DATA, reply
    assert reply["msg"] == "restored 2 items from interrupted copy undos", reply


def silent_recovery(fixture, other, answer):
    """The drive that holds the item stops answering. Undo gives up, stays usable, and nothing moves afterwards."""
    dest, target, record, older = prepare(fixture, other)
    staged, = dest.glob(".flea-private-*/item")
    release = fixture.root / "release-recovery"
    fixture.env["FLEA_FAULT_RELEASE"] = str(release)
    with fixture.backend("silent-mount", staged, "hold") as wire:
        wire.send(c="undo")
        try:
            reply, waited = answer(wire)
            assert record.is_file() and older.exists(), reply
            again = wire.undo()
            assert again["t"] == "undone" and not older.exists(), again
        finally:
            release.touch()
        # The worker keeps the record locked until it ends.
        with record.open() as file:
            deadline = time.monotonic() + 10
            while True:
                try:
                    fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    assert time.monotonic() < deadline, "the recovery worker did not end"
                    time.sleep(0.01)
        assert staged.read_bytes() == DATA and not target.exists(), waited
    del fixture.env["FLEA_FAULT_RELEASE"]
    restored(fixture, target)


def undo_recovery_silent_mount(fixture, other):
    def answer(wire):
        started = time.monotonic()
        reply, _ = wire.until("error", "undone")
        assert reply["t"] == "error" and "is not responding" in reply["msg"], reply
        return reply, time.monotonic() - started
    silent_recovery(fixture, other, answer)


def undo_recovery_cancelled(fixture, other):
    def answer(wire):
        started = time.monotonic()
        while "forced fault: silent-mount hold" not in (fixture.root / "backend.stderr").read_text():
            assert time.monotonic() - started < 4, "recovery did not reach the drive"
            time.sleep(0.01)
        wire.send(c="transfercancel", id=1)
        reply, _ = wire.until("error", "undone")
        assert reply["t"] == "error" and reply["msg"].startswith("cancelled"), reply
        return reply, time.monotonic() - started
    silent_recovery(fixture, other, answer)


def detached_history_releases_records(fixture, other):
    """150 folder copies with no shared history to file them in: only the undoable ones keep a file and a lock."""
    undo_dir = Path(fixture.env["FLEA_UNDO_DIR"])
    journal = undo_dir / "undo-journal"
    journal.write_bytes(b"unreadable")
    journal.chmod(0o600)
    dest = fixture.root / "destination"
    dest.mkdir(mode=0o700)
    with fixture.backend(nofile=128) as wire:
        fds = Path(f"/proc/{wire.proc.pid}/fd")
        for index in range(150):
            source = other / f"folder-{index:03d}"
            source.mkdir()
            wire.send(c="transfer", op="copy", paths=[str(source)], dest=str(dest))
            done, _ = wire.until("transferdone")
            assert (done["ok"], done["failed"]) == (1, 0), (index, done)
        held = len(list(fds.iterdir()))
        # The history holds 50 entries. One list file and one lock each, beside the few the backend always has.
        assert held < 80, held
        lists = [path for path in fixture.root.rglob("undo-lists/*") if path.is_file()]
        assert len(lists) <= 50, len(lists)
        for index in range(149, 99, -1):
            reply = wire.undo()
            assert reply["t"] == "undone", (index, reply)
            assert not (dest / f"folder-{index:03d}").exists()
        assert len(list(fds.iterdir())) < 32
        print(f"held={held} after={len(list(fds.iterdir()))}", flush=True)
    assert len(tree(dest)) == 100
    assert journal.read_bytes() == b"unreadable"


CASES = (
    undo_folder_keeps_edited_siblings, undo_folder_keeps_added_siblings, undo_folder_keeps_chmodded_siblings,
    undo_folder_keeps_hidden_edit, move_folder_keeps_hidden_edit,
    undo_shared_parent_race, undo_shared_parent_without_stage, undo_unsaved_claim, fuse_move_keeps_replacement,
    undo_recovery_unread_record, undo_recovery_torn_record_keeps_item, undo_recovery_stage_moved,
    undo_recovery_restores_all, undo_recovery_silent_mount, undo_recovery_cancelled,
    detached_history_releases_records,
)
