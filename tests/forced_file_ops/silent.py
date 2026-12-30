"""A remote drive that stops telling its type while a landed folder is checked."""
import errno
import time

from ownership import folder, landing, mounted
from redone import put_after, taken_back
from transfers import DATA, tree

UNSURE = "could not verify copied items on this drive"
UNCHECKED = "the copy could not be checked"
LIMIT = 7


def asked(fixture, wire):
    """Waits until the drive is asked for its type under the folder's own name."""
    deadline = time.monotonic() + 15
    while "forced fault: statfs" not in (fixture.root / "backend.stderr").read_text():
        assert wire.proc.poll() is None and time.monotonic() < deadline, "the drive was never asked"
        time.sleep(0.005)
    return time.monotonic()


def silent_drive(fixture, dest, name):
    """Lets the drive that holds `dest` go silent. Whoever calls this makes the file it returns, and the drive answers."""
    release = fixture.root / f"release-{name}"
    fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest), FLEA_FAULT_RELEASE=str(release))
    return release


def refused_redo(fixture, other, cancel):
    source, dest = folder(other, "item"), landing(fixture.root, "remote")
    before, target, gained = tree(source), dest / source.name, other / "gained"
    with fixture.backend() as wire:
        taken_back(wire, "move", source, dest)
    gained.write_bytes(DATA)
    # The source gains a file once its copy is whole, so the redone move is refused and only then is its copy checked.
    put_after(fixture, target, gained, source / "gained")
    release = silent_drive(fixture, dest, "redo")
    with fixture.backend("statfs", target, "hold") as wire:
        try:
            wire.send(c="redo")
            started = wire.until("redostarted")[0]
            since = asked(fixture, wire)
            if cancel:
                wire.send(c="transfercancel", id=started["id"])
            redone, _ = wire.until("redone", "error")
            waited = time.monotonic() - since
        finally:
            release.touch()
    print(f"cancel={cancel} answered after {waited:.2f} s", flush=True)
    assert waited < 2 if cancel else 4.5 < waited < LIMIT, (waited, redone)
    assert redone["t"] == "error" and UNCHECKED in redone["msg"], redone
    for key in ("MOUNTS", "RELEASE", "PUT_AFTER"):
        del fixture.env[f"FLEA_FAULT_{key}"]
    # Nobody looked at the copy, so Undo has no step that would remove it.
    with fixture.backend() as wire:
        reply = wire.undo()
    assert (reply["t"], reply["msg"]) == ("error", "there is nothing to undo"), reply
    assert tree(source) == {**before, "gained": DATA} and tree(target) == before


def redo_move_silent_drive_type(fixture, other):
    """The check of a refused redo's copy is given up on in time, and nothing is journaled that nobody looked at."""
    refused_redo(fixture, other, False)


def redo_move_silent_drive_type_cancelled(fixture, other):
    refused_redo(fixture, other, True)


def redo_move_swapped_for_silent_drive(fixture, other):
    """A link to a folder on a silent drive takes the name of a redone copy, whose refused move then checks it. The check ends
    at the link, and that drive is never asked."""
    source, dest, remote = folder(other, "item"), landing(fixture.root, "near"), landing(fixture.root, "far")
    theirs, target, aside = folder(remote, "theirs"), dest / source.name, dest / "aside"
    before, there = tree(source), tree(theirs)
    with fixture.backend() as wire:
        taken_back(wire, "move", source, dest)
    release = silent_drive(fixture, remote, "link")
    fixture.env.update(FLEA_FAULT_SILENT=str(theirs), FLEA_FAULT_ONCE="1")
    with fixture.backend("renamed", f"{dest}/", "resume") as wire:
        try:
            wire.send(c="redo")
            wire.wait_stopped()
            target.rename(aside)
            target.symlink_to(theirs)
            (source / "gained").write_bytes(DATA)
            since = time.monotonic()
            wire.resume()
            redone, _ = wire.until("redone", "error")
            waited = time.monotonic() - since
        finally:
            release.touch()
        said = (fixture.root / "backend.stderr").read_text()
        reply = wire.undo()
    print(f"swapped answered after {waited:.2f} s", flush=True)
    assert waited < 2 and redone["t"] == "error" and "silent drive asked" not in said, (waited, redone, said)
    assert reply["t"] == "error" and target.is_symlink() and tree(theirs) == there, (redone, reply)
    assert tree(source) == {**before, "gained": DATA} and tree(aside) == before, (redone, reply)


def silent_move(fixture, other, name, silent=False, cancel=False):
    """The drive goes silent when a landed folder is checked before its source goes. `silent` is for every look at it."""
    source, dest = folder(other, name), landing(fixture.root, f"remote-{name}")
    before, target = tree(source), dest / source.name
    release = silent_drive(fixture, dest, name)
    if silent:
        fixture.env["FLEA_FAULT_SILENT"] = str(target)
    with fixture.backend(*(() if silent else ("statfs", target, "hold"))) as wire:
        try:
            since = time.monotonic()
            wire.transfer("move", source, dest)
            started, _ = wire.until("transferstarted")
            if cancel:
                since = asked(fixture, wire)
                wire.send(c="transfercancel", id=started["id"])
            done, seen = wire.until("transferdone")
            waited = time.monotonic() - since
        finally:
            release.touch()
    print(f"{name} answered after {waited:.2f} s", flush=True)
    assert waited < 2 if cancel else 4.5 < waited < LIMIT, (waited, done)
    item, = (row for row in seen if row["t"] == "transferitem")
    assert not item["ok"] and item["err"].startswith(f"{UNSURE}; both kept"), seen
    assert tree(source) == before and tree(target) == before, done
    for key in ("MOUNTS", "RELEASE", "SILENT"):
        fixture.env.pop(f"FLEA_FAULT_{key}", None)
    # A drive that stopped answering could not name the copy for the history either. After a cancel it could.
    with fixture.backend() as wire:
        reply = wire.undo()
    assert reply["t"] == ("undone" if cancel else "error"), (name, reply)
    assert tree(source) == before and (not target.exists() if cancel else tree(target) == before), (name, reply)


def move_silent_drive_type(fixture, other):
    """A folder with whole records keeps its source when its drive does not tell its type in time, or at a cancel."""
    silent_move(fixture, other, "named")
    silent_move(fixture, other, "every", silent=True)
    silent_move(fixture, other, "cancelled", cancel=True)


def full_store_move_silent_drive_type(fixture, other):
    """An in-place move with no records refuses removal before querying the landed folder's type."""
    source, dest = folder(other, "item"), landing(fixture.root, "no-records")
    (source / "one").rename(source / "nested/one")
    before, target = tree(source), dest / source.name
    release = silent_drive(fixture, dest, "no-records")
    fixture.env.update(FLEA_FAULT_STORE=str(errno.ENOSPC), FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_SILENT=str(target))
    with fixture.backend() as wire:
        try:
            start = time.monotonic()
            wire.transfer("move", source, dest)
            done, seen = wire.until("transferdone")
            assert time.monotonic() - start < 4.5, done
        finally:
            release.touch()
        assert (done["ok"], done["failed"]) == (0, 1), done
        item, = (row for row in seen if row["t"] == "transferitem")
        assert item["err"].startswith("the record of this copied folder could not be read; both kept"), item
    assert "silent drive asked" not in (fixture.root / "backend.stderr").read_text()
    assert tree(source) == tree(target) == before


CASES = (
    redo_move_silent_drive_type, redo_move_silent_drive_type_cancelled, move_silent_drive_type,
    full_store_move_silent_drive_type, redo_move_swapped_for_silent_drive,
)
