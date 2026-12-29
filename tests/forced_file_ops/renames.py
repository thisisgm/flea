"""Single and batched rename failures, including undo of a partial batch."""
import errno

from transfers import DATA, DENIED, OLD, tree
from wire import error


def rename_collision_and_partial_batch(fixture, other):
    folder = fixture.root / "rename"
    folder.mkdir()
    paths = [folder / f"item-{index}" for index in range(5)]
    for path in paths:
        path.write_bytes(path.name.encode())
    taken = folder / "taken"
    taken.write_bytes(OLD)
    before = tree(folder)
    names = [f"new-{index}" for index in range(len(paths))]
    with fixture.backend("rename", folder / names[2], errno.EACCES) as wire:
        reply = wire.request("renamed error", c="rename", path=str(paths[0]), to=taken.name)
        error(reply, "rename", taken, "already exists")
        assert tree(folder) == before
        reply = wire.request("renamed error", c="rename", path=str(paths[2]), to=names[2])
        error(reply, "rename", folder / names[2], DENIED)
        assert tree(folder) == before
        reply = wire.request("bulkrenamed error", c="bulkrename", paths=list(map(str, paths)), names=names)
        error(reply, "bulkrename", folder / names[2], DENIED)
        partial = before.copy()
        for path, name in zip(paths[:2], names[:2]):
            partial[name] = partial.pop(path.name)
        assert tree(folder) == partial
        reply = wire.undo()
        assert (reply["op"], reply["ok"]) == ("bulkrename", True), reply
    assert tree(folder) == before


def undo_newer_copy_and_rename(fixture, other):
    source = other / "item"
    source.write_bytes(DATA)
    dest = fixture.root / "dest"
    dest.mkdir()
    target = dest / source.name
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
        target.write_bytes(OLD)
        reply = wire.undo()
        error(reply, "undo", target, "the copied item changed since this operation, so undo left it in place")
        assert tree(dest) == {"item": OLD}
        assert source.read_bytes() == DATA

        reply = wire.request("renamed", c="rename", path=str(target), to="renamed")
        assert reply["ok"], reply
        renamed = dest / "renamed"
        saved = dest / "saved"
        renamed.rename(saved)
        renamed.write_bytes(DATA)
        reply = wire.undo()
        error(reply, "undo", renamed, "the moved item was replaced, so undo left it in place")
        assert tree(dest) == {"renamed": DATA, "saved": OLD}


def undo_copy_keeps_concurrent_replacement(fixture, other):
    source = other / "item"
    source.write_bytes(DATA)
    dest = fixture.root / "dest"
    dest.mkdir()
    target = dest / source.name
    with fixture.backend("undo-claim", target, "resume") as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
        wire.send(c="undo")
        wire.wait_stopped()
        assert target.read_bytes() == DATA
        target.rename(dest / "saved-copy")
        target.write_bytes(OLD)
        wire.resume()
        reply, _ = wire.until("undone", "error")
        assert tree(dest) == {"item": OLD, "saved-copy": DATA}, list(dest.iterdir())
        error(reply, "undo", target, "the copied item changed since this operation, so undo left it in place")
    assert source.read_bytes() == DATA
