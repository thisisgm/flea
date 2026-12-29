"""A cross-device folder move that is redone and refused, and the Undo that follows it."""
import os
from pathlib import Path
import time

from ownership import folder, landing
from publication import replace_late
from recovery_r3 import swap_in_one_tick
from transfers import DATA, OLD, tree


def taken_back(wire, op, source, dest):
    """Transfers the folder and undoes that, so a redo has it to do again."""
    wire.transfer(op, source, dest)
    wire.transfer_result(source.name)
    assert wire.undo()["t"] == "undone" and source.is_dir() and not (dest / source.name).exists()


def redo_refused(fixture, source, dest, change, call="renamed", at=None):
    """Moves the folder, takes it back, and redoes the move with `change` run where the backend stops."""
    target = dest / source.name
    with fixture.backend() as wire:
        taken_back(wire, "move", source, dest)
    fixture.env["FLEA_FAULT_ONCE"] = "1"
    with fixture.backend(call, at or f"{dest}/", "resume") as wire:
        wire.send(c="redo")
        wire.wait_stopped()
        change(target)
        wire.resume()
        reply, _ = wire.until("redone", "error")
        assert reply["t"] == "error" and "both kept" in reply["msg"], reply
        return reply, wire.undo()


def redo_move_undo_keeps_replacement(fixture, other):
    """Another file takes a child's place just after the redone folder gets its name: as it is, with the folder's date put
    back, and in a subfolder with a new date on the folder."""
    def nested(target):
        replace_late(target, "nested/two", True)
        os.utime(target)

    changes = {
        "plain": ("one", lambda target: replace_late(target, "one", False)),
        "hidden": ("one", lambda target: replace_late(target, "one", True)),
        "nested": ("nested/two", nested),
    }
    for name, (child, change) in changes.items():
        source, dest = folder(other, name), landing(fixture.root, f"redone-{name}")
        before = tree(source)
        redone, reply = redo_refused(fixture, source, dest, change)
        assert tree(dest / name) == {**before, child: OLD}, (name, redone, reply)
        assert tree(source) == before and reply["t"] == "error", (name, redone, reply)
        assert "the destination changed" in redone["msg"], (name, redone)


def redo_move_undo_clears_own_copy(fixture, other):
    """The source gained a file, so the redone move is refused with its copy whole, and Undo takes that copy back. On a FUSE
    drive only its records in the history tell whose files they are."""
    for name, drive in (("local", None), ("fuse", "FLEA_FAULT_FUSE")):
        source, dest = folder(other, name), landing(fixture.root, f"kept-{name}")
        before = tree(source)
        source.chmod(0o750)
        call, at = "renamed", None
        if drive:
            fixture.env[drive] = str(dest)
            names = [{"nested": "nested/two"}.get(entry, entry) for entry in os.listdir(source)]
            call, at = "closed", dest / name / names[-1]

        def gain(_):
            time.sleep(0.02)
            (source / "gained").write_bytes(DATA)

        redone, reply = redo_refused(fixture, source, dest, gain, call, at)
        assert reply["t"] == "undone" and tree(dest) == {}, (redone, reply, list(dest.iterdir()))
        assert tree(source) == {**before, "gained": DATA}, name
        if drive:
            del fixture.env[drive]


def redo_move_undo_keeps_same_tick_replacement(fixture, other):
    """Another program puts its file in a subfolder as soon as the redone folder has its name, mostly in the same clock tick.
    No change time tells the file apart then, only the copy's records."""
    seen = []
    for index in range(5):
        source, dest = folder(other, f"tick-{index}"), landing(fixture.root, f"tick-{index}")
        for item in range(300):
            (source / f"nested/file-{item:03d}").write_bytes(DATA)
        theirs, target = dest / "theirs", dest / source.name
        theirs.write_bytes(OLD)
        with fixture.backend() as wire:
            taken_back(wire, "move", source, dest)
            wire.send(c="redo")
            deadline = time.monotonic() + 10
            while True:
                try:
                    theirs.rename(target / "nested/two")
                    break
                except FileNotFoundError:
                    assert time.monotonic() < deadline, "the redone folder never got its name"
            try:
                tick = target.stat().st_ctime_ns == (target / "nested/two").stat().st_ctime_ns
            except FileNotFoundError:
                tick = None
            redone, _ = wire.until("redone", "error")
            reply = wire.undo()
        seen.append((tick, redone["t"]))
        # A redo that was through before the file came takes that file along when it is undone.
        there = [path for path in (target / "nested/two", source / "nested/two") if path.is_file() and path.read_bytes() == OLD]
        assert there, (index, tick, redone, reply)
        if redone["t"] == "error":
            assert "the destination changed" in redone["msg"], redone
            assert (source / "nested/two").read_bytes() == DATA[::-1], redone
    print(f"same_tick_refused={seen.count((True, 'error'))} of {len(seen)}", flush=True)


def redo_copy_undo_keeps_replacement(fixture, other):
    """Another program takes the redone folder's name, or a nested file's place in the folder's own clock tick, just after
    the folder is public. The redo succeeds, and Undo leaves what it did not put there."""
    def whole(target):
        target.rename(target.parent / "aside")
        target.mkdir()
        (target / "theirs").write_bytes(OLD)

    changes = {
        "whole": (whole, Path("theirs")),
        "nested": (lambda target: swap_in_one_tick(target, target.parent / "aside", "nested/two"), Path("nested/two")),
    }
    for name, (change, child) in changes.items():
        source, dest = folder(other, name), landing(fixture.root, f"again-{name}")
        before = tree(source)
        with fixture.backend() as wire:
            taken_back(wire, "copy", source, dest)
        fixture.env["FLEA_FAULT_ONCE"] = "1"
        with fixture.backend("renamed", f"{dest}/", "resume") as wire:
            wire.send(c="redo")
            wire.wait_stopped()
            change(dest / name)
            wire.resume()
            redone, _ = wire.until("redone", "error")
            reply = wire.undo()
        theirs = dest / name / child
        assert theirs.is_file() and theirs.read_bytes() == OLD, (name, redone, reply)
        assert (redone["t"], reply["t"]) == ("redone", "error") and tree(source) == before, (name, redone, reply)


CASES = (
    redo_move_undo_keeps_replacement, redo_move_undo_clears_own_copy, redo_move_undo_keeps_same_tick_replacement,
    redo_copy_undo_keeps_replacement,
)
