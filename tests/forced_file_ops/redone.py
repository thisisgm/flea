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


def put_after(fixture, target, theirs, to):
    """The file `theirs` is moved to `to` by another program as soon as the folder `target` has its name."""
    fixture.env.update(FLEA_FAULT_PUT_AFTER=str(target), FLEA_FAULT_PUT_FROM=str(theirs), FLEA_FAULT_PUT_TO=str(to))


def redo_move_undo_keeps_same_tick_replacement(fixture, other):
    """Another program puts its file in a subfolder as soon as the redone folder has its name, mostly in the same clock tick.
    No change time tells the file apart then, only the copy's records."""
    same_tick, wanted = 0, 3
    for index in range(40):
        source, dest = folder(other, f"tick-{index}"), landing(fixture.root, f"tick-{index}")
        before, theirs, target = tree(source), dest / "theirs", dest / source.name
        with fixture.backend() as wire:
            taken_back(wire, "move", source, dest)
        theirs.write_bytes(OLD)
        put_after(fixture, target, theirs, target / "nested/two")
        with fixture.backend() as wire:
            wire.send(c="redo")
            redone, _ = wire.until("redone", "error")
            tick = target.stat().st_ctime_ns == (target / "nested/two").stat().st_ctime_ns
            reply = wire.undo()
        assert redone["t"] == "error" and "the destination changed" in redone["msg"], (index, tick, redone)
        assert tree(source) == before and tree(target) == {**before, "nested/two": OLD}, (index, tick, redone, reply)
        assert reply["t"] == "error", (index, tick, reply)
        same_tick += tick
        if same_tick == wanted:
            break
    print(f"same_tick_refused={same_tick} of {index + 1}", flush=True)
    assert same_tick == wanted, "too few files came in the folder's own clock tick"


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


def redo_undo_clears_half_removed_copy(fixture, other):
    """A redo fails on a file it cannot read, and the drive fails partway through the removal of its hidden folder. Undo takes
    back what is left there."""
    for op in ("copy", "move"):
        for gone in (0, 1):
            name = f"{op}-{gone}"
            source, dest = folder(other, name), landing(fixture.root, f"half-{name}")
            # The folder is read in its own order, so every subfolder has a readable file before the closed one.
            for item in range(4):
                (source / f"nested/file-{item}").write_bytes(DATA)
            with fixture.backend() as wire:
                taken_back(wire, op, source, dest)
            before = tree(source)
            closed = source / "nested" / os.listdir(source / "nested")[-1]
            closed.chmod(0)
            fixture.env["FLEA_FAULT_CLEANUP"] = str(gone)
            with fixture.backend() as wire:
                wire.send(c="redo")
                redone, _ = wire.until("redone", "error")
            del fixture.env["FLEA_FAULT_CLEANUP"]
            hidden = os.listdir(dest)
            assert redone["t"] == "error" and len(hidden) == 1 and hidden[0].startswith(".flea-part-"), (redone, hidden)
            assert "undo cannot remove" not in redone["msg"], (name, redone)
            with fixture.backend() as wire:
                reply = wire.undo()
            closed.chmod(0o600)
            assert reply["t"] == "undone" and tree(dest) == {}, (name, redone, reply, os.listdir(dest))
            assert tree(source) == before, name


def linked(fixture, other, redo):
    """Another program's file takes the name of a copied link before the copy looks at it. Undo leaves that file alone."""
    for nested in (False, True):
        source, dest = other / f"link-{nested}", landing(fixture.root, f"links-{nested}")
        at, name = dest / source.name, source.name
        if nested:
            source = folder(other, name)
            (source / "nested/link").symlink_to("two")
            at, name = f"{dest}/", f"{source.name}/nested/link"
        else:
            source.symlink_to("nowhere")
        if redo:
            with fixture.backend() as wire:
                wire.transfer("copy", source, dest)
                wire.transfer_result(source.name)
                assert wire.undo()["t"] == "undone" and not os.listdir(dest)
        fixture.env["FLEA_FAULT_ONCE"] = "1"
        with fixture.backend("linked", at, "resume") as wire:
            if redo:
                wire.send(c="redo")
            else:
                wire.transfer("copy", source, dest)
            wire.wait_stopped()
            # A link in a folder is still under the folder's hidden name.
            place = next(dest.rglob("link")) if nested else at
            place.unlink()
            place.write_bytes(OLD)
            wire.resume()
            done, seen = wire.until("redone", "error") if redo else wire.until("transferdone")
            reply = wire.undo()
        assert done["t"] == "error" if redo else done["ok"] == 0, (nested, seen)
        assert (dest / name).read_bytes() == OLD, (nested, seen, reply)


def copy_undo_keeps_replaced_link(fixture, other):
    linked(fixture, other, False)


def redo_copy_undo_keeps_replaced_link(fixture, other):
    linked(fixture, other, True)


def move_undo_keeps_replaced_folder(fixture, other):
    """Another folder takes the moved folder's name just after the source is gone. It is not the moved one, so Undo leaves it
    there."""
    source, dest = folder(other, "item"), landing(fixture.root, "moved")
    before, target = tree(source), dest / source.name
    with fixture.backend("removed", source, "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        target.rename(dest / "aside")
        target.mkdir()
        (target / "theirs").write_bytes(OLD)
        wire.resume()
        done, _ = wire.until("transferdone")
        reply = wire.undo()
    assert tree(target) == {"theirs": OLD} and tree(dest / "aside") == before, (done, reply)
    assert reply["t"] == "error" and not source.exists(), (done, reply)


CASES = (
    redo_move_undo_keeps_replacement, redo_move_undo_clears_own_copy, redo_move_undo_keeps_same_tick_replacement,
    redo_copy_undo_keeps_replacement, redo_undo_clears_half_removed_copy, copy_undo_keeps_replaced_link,
    redo_copy_undo_keeps_replaced_link, move_undo_keeps_replaced_folder,
)
