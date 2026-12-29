"""A cross-device folder move that is redone and refused, and the Undo that follows it."""
import os
import time

from ownership import folder, landing
from publication import replace_late
from storage import UNRECORDED
from transfers import DATA, OLD, tree


def redo_refused(fixture, source, dest, change, call="renamed", at=None):
    """Moves the folder, takes it back, and redoes the move with `change` run where the backend stops."""
    target = dest / source.name
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name)
        assert wire.undo()["t"] == "undone" and source.is_dir() and not target.exists()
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
    """The source gained a file, so the redone move is refused with its copy whole, and Undo takes that copy back. A redone
    copy keeps no records in the history, so on a FUSE drive, where only those tell whose files they are, it stays."""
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
        if drive:
            assert reply["msg"] == UNRECORDED and tree(dest / name) == before, (redone, reply)
        else:
            assert reply["t"] == "undone" and tree(dest) == {}, (redone, reply, list(dest.iterdir()))
        assert tree(source) == {**before, "gained": DATA}, name
        if drive:
            del fixture.env[drive]


CASES = (redo_move_undo_keeps_replacement, redo_move_undo_clears_own_copy)
