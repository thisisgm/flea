"""The scan of the recovery records before an Undo: a drive that is silent or slow, and more records than open files."""
from contextlib import suppress
import errno
import os
from pathlib import Path
import time

from recovery_r3 import backlog, prepare
from transfers import DATA, OLD, tree

ONE = "restored an item from an interrupted copy undo"


def looks(wire):
    """How many workers are out reading the recovery records."""
    found = 0
    for name in Path(f"/proc/{wire.proc.pid}/task").glob("*/comm"):
        # A worker can end between the listing and the read.
        with suppress(FileNotFoundError, ProcessLookupError):
            found += name.read_text() == "undo-records\n"
    return found


def silent_records(fixture, other, call):
    """The drive that keeps the recovery records stops answering. Undo gives up on it in time and nothing changes there."""
    dest, target, record, older = prepare(fixture, other)
    whole, release = record.read_bytes(), fixture.root / "release-recovery"
    fixture.env["FLEA_FAULT_RELEASE"] = str(release)
    with fixture.backend(call, record.parent if call == "records-open" else record, "hold") as wire:
        try:
            for attempt in range(1, 7):
                started = time.monotonic()
                wire.send(c="undo")
                if attempt > 1:
                    time.sleep(0.1)
                    wire.send(c="transfercancel", id=attempt)
                reply, _ = wire.until("error", "undone")
                waited = time.monotonic() - started
                print(f"attempt={attempt} answered after {waited:.2f} s, workers={looks(wire)}", flush=True)
                assert waited < (2 if attempt > 1 else 5.5), (waited, reply)
                assert reply["t"] == "error" and "interrupted copy undos" in reply["msg"], reply
                assert reply["msg"].startswith("cancelled") if attempt > 1 else "is not responding" in reply["msg"], reply
                assert looks(wire) == 1, "each undo left another worker on the drive"
                assert record.read_bytes() == whole and older.exists() and not target.exists(), reply
        finally:
            release.touch()
        deadline = time.monotonic() + 10
        while looks(wire):
            assert time.monotonic() < deadline, "the worker did not end"
            time.sleep(0.01)
        assert record.read_bytes() == whole and not target.exists()
        reply = wire.undo()
        assert reply["msg"] == "restored an item from an interrupted copy undo", reply
        assert tree(dest) == {target.name: DATA} and not record.exists()
        assert wire.undo()["t"] == "undone" and not older.exists()


def undo_recovery_silent_records_folder(fixture, other):
    silent_records(fixture, other, "records-open")


def undo_recovery_silent_record(fixture, other):
    silent_records(fixture, other, "records-read")


def undo_recovery_reads_past_open_file_limit(fixture, other):
    """64 records whose names are taken and one that can go back, last in the folder, with room for 64 open files."""
    dest, targets, claims, older = backlog(fixture, other, 64)
    names = [entry.name for entry in os.scandir(claims)]
    assert len(names) == 65, names
    free = targets[names[-1]]
    for target in targets.values():
        if target != free:
            target.write_bytes(OLD)
    with fixture.backend(nofile=64) as wire:
        reply = wire.undo()
        assert free.is_file() and free.read_bytes() == DATA, reply
        assert older.is_file() and (reply["t"], reply["msg"]) == ("error", ONE), reply
        assert len(list(claims.iterdir())) == 64
        # Nothing is lost under the taken names, and with only those left the older copy goes.
        assert wire.undo()["t"] == "undone" and not older.exists()
    for target in targets.values():
        if target != free:
            target.unlink()
    with fixture.backend(nofile=64) as wire:
        assert wire.undo()["msg"] == "restored 64 items from interrupted copy undos"
    assert tree(dest) == {target.name: DATA for target in targets.values()}


def undo_recovery_slow_records(fixture, other):
    """Six records take a second each, which is more than one Undo waits. What it read by then is back, and the next goes on."""
    dest, targets, claims, older = backlog(fixture, other, 5)
    with fixture.backend("open", f"{claims}/", "slow1000") as wire:
        started = time.monotonic()
        reply = wire.undo()
        waited, back = time.monotonic() - started, sum(target.exists() for target in targets.values())
        print(f"first undo: {back} back after {waited:.2f} s", flush=True)
        assert waited < 6 and 2 <= back <= 5, (waited, back, reply)
        assert reply["msg"].startswith(f"restored {back} items") and "is not responding" in reply["msg"], reply
        assert older.exists()
        reply = wire.undo()
        assert not list(claims.iterdir()), reply
        assert reply["msg"].startswith("restored") and "not responding" not in reply["msg"], reply
        assert older.exists()
    assert tree(dest) == {target.name: DATA for target in targets.values()}


def undo_recovery_slow_records_behind_taken_names(fixture, other):
    """The same with five records that cannot go back in front. Each Undo goes on where the last one stopped."""
    _, targets, claims, older = backlog(fixture, other, 5)
    *taken, last = sorted(targets)
    for name in taken:
        targets[name].write_bytes(OLD)
    with fixture.backend("open", f"{claims}/", "slow1000") as wire:
        for attempt in range(1, 4):
            reply = wire.undo()
            assert reply["t"] == "error" and older.exists(), (attempt, reply)
            if targets[last].exists():
                break
        print(f"back at undo {attempt}", flush=True)
        assert targets[last].read_bytes() == DATA and attempt < 3, reply
    for name in taken:
        targets[name].unlink()
    with fixture.backend() as wire:
        assert wire.undo()["msg"] == "restored 5 items from interrupted copy undos"


def undo_recovery_unopened_record(fixture, other):
    """No room for one more open file, at the folder of records, at a record and at the item: the older copy has to wait."""
    dest, target, record, older = prepare(fixture, other)
    stage, = dest.glob(".flea-private-*")
    whole = record.read_bytes()
    for at in (record, stage, record.parent):
        for code in (errno.EMFILE, errno.ENFILE):
            with fixture.backend("open", at, code) as wire:
                reply = wire.undo()
            assert older.exists() and reply["t"] == "error" and "interrupted copy undo" in reply["msg"], (at, reply)
            assert record.read_bytes() == whole and not target.exists(), (at, reply)
    with fixture.backend() as wire:
        assert wire.undo()["msg"] == ONE
        assert tree(dest) == {target.name: DATA}
        assert wire.undo()["t"] == "undone" and not older.exists()


CASES = (
    undo_recovery_silent_records_folder, undo_recovery_silent_record,
    undo_recovery_reads_past_open_file_limit, undo_recovery_slow_records,
    undo_recovery_slow_records_behind_taken_names, undo_recovery_unopened_record,
)
