"""A full record store, and another program that reaches a copied folder right after it gets its public name."""
import errno
import os
import time

from transfers import OLD, transfer_paths, tree

# Several clock ticks, as a loaded machine puts between the rename and the backend's next look at the folder.
LATE = 0.052


def newer(path, root):
    return path.stat().st_ctime_ns > root.stat().st_ctime_ns


def replace_late(target, child, hide):
    """Another file takes the child's place and the folder ends no older than it. `hide` puts the folder's date back."""
    before = target.stat()
    time.sleep(LATE)
    theirs = target.parent / "theirs"
    for _ in range(32):
        theirs.write_bytes(OLD)
        theirs.replace(target / child)
        if hide:
            os.utime(target, ns=(before.st_atime_ns, before.st_mtime_ns))
        if not newer(target / child, target):
            assert target.stat().st_ctime_ns > before.st_ctime_ns
            assert (target.stat().st_mtime_ns == before.st_mtime_ns) == hide
            return
    raise AssertionError("fixture could not make the folder as new as its replaced child")


def stopped(fixture, op, source, dest, call, change, at=None, undo=True):
    """Stops the backend at `call`, lets `change` run on the landing folder there, and returns the outcome and Undo's reply."""
    fixture.env["FLEA_FAULT_ONCE"] = "1"
    with fixture.backend(call, at or f"{dest}/", "resume") as wire:
        wire.transfer(op, source, dest)
        wire.wait_stopped()
        change(dest / source.name)
        wire.resume()
        done, _ = wire.until("transferdone")
        return done, wire.undo() if undo else None


def published(fixture, other, op, call, change):
    """The same with no room for the folder's records."""
    source, dest = transfer_paths(fixture, other, folder=True)
    before = tree(source)
    fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
    done, reply = stopped(fixture, op, source, dest, call, change)
    assert "forced fault: record-store" in (fixture.root / "backend.stderr").read_text()
    return source, dest / source.name, before, done, reply


def replaced(fixture, other, op, child, hide):
    source, target, before, done, reply = published(
        fixture, other, op, "renamed", lambda target: replace_late(target, child, hide))
    assert tree(target) == {**before, child: OLD}, (done, reply, sorted(tree(target.parent)))
    assert tree(source) == before, (done, reply)
    assert reply["t"] == "error", reply
    if op == "move":
        assert (done["ok"], done["failed"]) == (0, 1), done
        assert reply["msg"] == "there is nothing to undo", reply
    else:
        assert (done["ok"], done["failed"]) == (1, 0), done
        assert "changed since this operation" in reply["msg"], reply


def full_store_move_keeps_late_replacement(fixture, other):
    replaced(fixture, other, "move", "one", False)


def full_store_undo_keeps_late_replacement(fixture, other):
    replaced(fixture, other, "copy", "one", False)


def full_store_move_keeps_hidden_replacement(fixture, other):
    replaced(fixture, other, "move", "one", True)


def full_store_undo_keeps_hidden_replacement(fixture, other):
    replaced(fixture, other, "copy", "one", True)


def full_store_move_keeps_nested_replacement(fixture, other):
    replaced(fixture, other, "move", "nested/two", True)


def full_store_undo_keeps_nested_replacement(fixture, other):
    replaced(fixture, other, "copy", "nested/two", True)


def untouched(fixture, other, op):
    """Nobody touches the folder, and its rename falls in a later clock tick than its last change."""
    source, target, before, done, reply = published(
        fixture, other, op, "undo-claim", lambda _: time.sleep(LATE))
    assert (done["ok"], done["failed"]) == (int(op == "copy"), int(op == "move")), done
    assert reply["t"] == "error" and "record of this copied folder" in reply["msg"], reply
    assert tree(source) == tree(target) == before, reply


def full_store_move_keeps_source_after_late_publish(fixture, other):
    untouched(fixture, other, "move")


def full_store_undo_refuses_late_publish(fixture, other):
    untouched(fixture, other, "copy")


CASES = (
    full_store_move_keeps_late_replacement, full_store_undo_keeps_late_replacement,
    full_store_move_keeps_hidden_replacement, full_store_undo_keeps_hidden_replacement,
    full_store_move_keeps_nested_replacement, full_store_undo_keeps_nested_replacement,
    full_store_move_keeps_source_after_late_publish, full_store_undo_refuses_late_publish,
)
