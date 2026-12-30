"""Recovery and folder publication through the backend's normal requests."""
import errno
import json
from queue import Empty
import time
from pathlib import Path

from reversal import copy
from transfers import DATA, OLD, transfer_paths, tree


def prepare(fixture, other, *, partial=False):
    older = other / "older"
    older.write_bytes(OLD)
    older_dest = fixture.root / "older-dest"
    older_dest.mkdir(mode=0o700)
    with fixture.backend() as wire:
        wire.transfer("copy", older, older_dest)
        wire.transfer_result(older.name)
    dest, target = copy(fixture, other)
    claim_dir = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    call, at = ("write", str(claim_dir) + "/") if partial else ("renamed", target)
    with fixture.backend(call, at, "kill") as wire:
        wire.send(c="undo")
        wire.until("eof")
    record, = claim_dir.glob("claim-*")
    assert target.exists() == partial
    return dest, target, record, older_dest / older.name


def backlog(fixture, other, count):
    """The item `prepare` leaves and `count` more, each with a record of its own. The last value maps a record to its target."""
    dest, target, record, older = prepare(fixture, other)
    claims, stash = record.parent, fixture.root / "stash"
    stash.mkdir()
    targets = {}
    for index in range(count + 1):
        if index:
            source = other / f"item-{index - 1}"
            source.write_bytes(DATA)
            target = dest / source.name
            with fixture.backend() as wire:
                wire.transfer("copy", source, dest)
                wire.transfer_result(source.name)
            with fixture.backend("renamed", target, "kill") as wire:
                wire.send(c="undo")
                wire.until("eof")
            record, = claims.glob("claim-*")
        targets[record.name] = target
        record.rename(stash / record.name)
    for name in targets:
        (stash / name).rename(claims / name)
    return dest, targets, claims, older


def undo_older(fixture, older):
    with fixture.backend() as wire:
        reply = wire.undo()
    assert (reply.get("t"), reply.get("ok")) == ("undone", True), reply
    assert not older.exists()


def undo_recovery_off_dispatch(fixture, other):
    _, target, _, older = prepare(fixture, other)
    release = fixture.root / "release-recovery"
    fixture.env["FLEA_FAULT_RELEASE"] = str(release)
    with fixture.backend("recovery-wait", target, "hold") as wire:
        wire.send(c="undo")
        stderr = fixture.root / "backend.stderr"
        deadline = time.monotonic() + 5
        while "forced fault: recovery-wait hold" not in stderr.read_text():
            assert time.monotonic() < deadline, "recovery did not reach rename"
            time.sleep(0.01)
        try:
            wire.send(c="devs", paths=[str(older)], id=78)
            try:
                reply = wire.queue.get(timeout=2)
            except Empty:
                raise AssertionError("a blocked recovery stalled dispatch") from None
            assert reply["t"] == "devs" and reply["id"] == 78, reply
        finally:
            release.touch()
        reply, _ = wire.until("error")
        assert reply["msg"] == "restored an item from an interrupted copy undo", reply
        assert target.read_bytes() == DATA and older.exists()


def undo_recovery_collision(fixture, other):
    dest, target, record, older = prepare(fixture, other)
    target.write_bytes(OLD)
    undo_older(fixture, older)
    assert record.is_file() and target.read_bytes() == OLD
    target.unlink()
    with fixture.backend() as wire:
        assert wire.undo()["msg"] == "restored an item from an interrupted copy undo"
    assert tree(dest) == {target.name: DATA}


def undo_recovery_parent_replaced(fixture, other):
    dest, target, record, older = prepare(fixture, other)
    saved = dest.with_name("renamed-destination")
    dest.rename(saved)
    dest.mkdir(mode=0o700)
    undo_older(fixture, older)
    assert record.is_file() and not target.exists()
    staged, = saved.glob(".flea-private-*/item")
    assert staged.read_bytes() == DATA
    dest.rmdir()
    saved.rename(dest)
    with fixture.backend() as wire:
        assert wire.undo()["msg"] == "restored an item from an interrupted copy undo"
    assert target.read_bytes() == DATA


def undo_recovery_parent_deleted(fixture, other):
    dest, _, record, older = prepare(fixture, other)
    staged, = dest.glob(".flea-private-*/item")
    staged.unlink()
    staged.parent.rmdir()
    dest.rmdir()
    undo_older(fixture, older)
    # A missing parent has the same observable state as one moved to an unknown location.
    assert record.is_file()
    record.unlink()


def undo_recovery_device_mismatch(fixture, other):
    _, target, record, older = prepare(fixture, other)
    saved = record.read_text()
    data = json.loads(saved)
    original = data["source_dir"]["d"]
    data["source_dir"]["d"] = str(int(original) + 1) if isinstance(original, str) else original + 1
    record.write_text(json.dumps(data))
    undo_older(fixture, older)
    assert record.is_file() and not target.exists()
    record.write_text(saved)
    with fixture.backend() as wire:
        assert wire.undo()["msg"] == "restored an item from an interrupted copy undo"
    assert target.read_bytes() == DATA


def undo_recovery_partial_record(fixture, other):
    dest, target, record, older = prepare(fixture, other, partial=True)
    undo_older(fixture, older)
    assert not record.exists() and tree(dest) == {target.name: DATA}, list(dest.iterdir())


def publish_move_child_replaced(fixture, other):
    source, dest = transfer_paths(fixture, other, folder=True)
    child = dest / source.name / "nested" / "two"
    with fixture.backend("renamed", str(dest) + "/", "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        assert child.read_bytes() == DATA[::-1]
        child.unlink()
        child.write_bytes(OLD)
        wire.resume()
        done, _ = wire.until("transferdone")
    assert (source / "nested" / "two").is_file(), done
    assert (source / "nested" / "two").read_bytes() == DATA[::-1]
    assert child.read_bytes() == OLD and (done["ok"], done["failed"]) == (0, 1), done


def swap_in_one_tick(target, saved, name):
    """Another file takes a nested file's place, with the change time the copied folder has. Only its record can tell."""
    child = target / name
    mode = target.stat().st_mode & 0o777
    child.rename(saved)
    child.write_bytes(OLD)
    # Give both inodes a fresh change time in the same clock tick.
    for _ in range(32):
        child.chmod(0o600)
        target.chmod(mode)
        if child.stat().st_ctime_ns == target.stat().st_ctime_ns:
            return
    raise AssertionError("fixture could not produce equal nanosecond change times")


def publish_copy_child_replaced(fixture, other):
    source, dest = transfer_paths(fixture, other, folder=True)
    target = dest / source.name
    child = target / "nested/two"
    saved = dest / "saved"
    with fixture.backend("renamed", str(dest) + "/", "resume") as wire:
        wire.transfer("copy", source, dest)
        wire.wait_stopped()
        swap_in_one_tick(target, saved, "nested/two")
        wire.resume()
        wire.transfer_result(source.name)
    with fixture.backend() as wire:
        wire.undo()
    assert child.is_file() and child.read_bytes() == OLD, list(dest.iterdir())
    assert saved.read_bytes() == DATA[::-1]


def folder_batch_low_limit(fixture, other):
    folder_batch(fixture, other, 80, 64)


def folder_batch(fixture, other, count, limit):
    dest = fixture.root / "destination"
    dest.mkdir(mode=0o700)
    sources = [other / f"folder-{index:04d}" for index in range(count)]
    for source in sources:
        source.mkdir()
    with fixture.backend(nofile=limit) as wire:
        fd_dir = Path(f"/proc/{wire.proc.pid}/fd")
        wire.send(c="transfer", op="copy", paths=list(map(str, sources)), dest=str(dest))
        done, _ = wire.until("transferdone")
        print(f"limit={limit} directories={count} copied={done['ok']} failed={done['failed']} open_fds={len(list(fd_dir.iterdir()))}", flush=True)
        assert (done["ok"], done["failed"]) == (count, 0), done
        assert len(list(fd_dir.iterdir())) < 32
        reply = wire.undo()
        assert (reply.get("t"), reply.get("ok")) == ("undone", True), reply
    assert tree(dest) == {}


def merge_undo_reuses_stage(fixture, other):
    source, dest = transfer_paths(fixture, other, folder=True)
    target = dest / source.name
    target.mkdir(mode=0o700)
    for child in (source / "one", source / "nested" / "two"):
        child.unlink()
    (source / "nested").rmdir()
    for index in range(400):
        (source / f"file-{index:03d}").write_bytes(DATA)
    with fixture.backend("undo-unlink", str(target) + "/", "resume") as wire:
        wire.transfer("copy", source, dest, choice="merge")
        wire.transfer_result(source.name)
        wire.send(c="undo")
        claims = set()
        for _ in range(400):
            wire.wait_stopped()
            claims.update(target.glob(".flea-private-*"))
            wire.resume()
        reply, _ = wire.until("undone")
        assert reply["ok"], reply
    assert len(claims) == 1 and tree(target) == {}, len(claims)


def merge_undo_unread_drive_keeps_everything(fixture, other, code=errno.EIO):
    """The drive fails when it is asked for its type before the undo of a merge, so whether its change times can be trusted is
    not known. Nothing is removed then."""
    source, dest = transfer_paths(fixture, other, folder=True)
    target = dest / source.name
    target.mkdir(mode=0o700)
    (target / "own").write_bytes(OLD)
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest, choice="merge")
        wire.transfer_result(source.name)
    merged = tree(target)
    assert merged == {**tree(source), "own": OLD}
    with fixture.backend("statfs", target, code) as wire:
        reply = wire.undo()
    assert reply["t"] == "error" and tree(target) == merged, (reply, tree(target))


def merge_undo_missing_drive_keeps_everything(fixture, other):
    """The same when the drive says that the folder is not there, which it can say of one that is."""
    merge_undo_unread_drive_keeps_everything(fixture, other, errno.ENOENT)
