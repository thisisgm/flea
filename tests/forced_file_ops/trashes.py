"""Trash pairing, claims, and restart recovery after interrupted operations."""
import errno

from transfers import DATA, DENIED, FULL, OLD, tree
from wire import error


def create_items(fixture):
    original = fixture.root / "original"
    original.mkdir()
    first = original / "first"
    second = original / "second"
    first.write_bytes(DATA)
    second.write_bytes(OLD)
    return first, second


def trash_metadata_failure(fixture, other):
    first, second = create_items(fixture)
    with fixture.backend("write", fixture.info / "second.trashinfo", errno.ENOSPC) as wire:
        result = wire.trash(first, second)
        assert (result["ok"], result["failed"], result["moved"]) == (1, 1, [str(first)]), result
        assert result["err"] == f"{second}: {FULL}", result
    fixture.pair(first, DATA)
    assert not first.exists()
    assert second.read_bytes() == OLD
    assert set(tree(fixture.info)) == {"first.trashinfo"}
    assert tree(fixture.files) == {"first": DATA}
    with fixture.backend() as wire:
        result = wire.undo()
        assert (result["op"], result["ok"]) == ("trash", True), result
    assert first.read_bytes() == DATA and second.read_bytes() == OLD
    assert tree(fixture.info) == tree(fixture.files) == {}


def trash_killed_in_batch(fixture, other):
    first, second = create_items(fixture)
    with fixture.backend("renamed", first, "kill") as wire:
        wire.send(c="trash", paths=[str(first), str(second)], id=43)
        _, seen = wire.until("eof")
        assert any(row["t"] == "trashstarted" for row in seen), seen
        assert not any(row["t"] == "trashed" for row in seen), seen
    assert not first.exists()
    assert second.read_bytes() == OLD
    fixture.pair(first, DATA)
    assert set(tree(fixture.info)) == {"first.trashinfo"}
    assert tree(fixture.files) == {"first": DATA}
    with fixture.backend(browse=True) as wire:
        listing, _ = wire.browse("list", recover=True, uris=["trash:///first"])
        assert listing["ok"] and listing["present"] == ["trash:///first"], listing
        assert listing["recoveryErrors"] == [], listing
        result, _ = wire.browse("restore", all=True)
        assert result["ok"] and result["done"] == 1, result
    assert first.read_bytes() == DATA and second.read_bytes() == OLD
    assert tree(fixture.info) == tree(fixture.files) == {}


def trash_delete_failure(fixture, other):
    first, second = create_items(fixture)
    with fixture.backend() as wire:
        result = wire.trash(first)
        assert (result["ok"], result["failed"]) == (1, 0), result
    with fixture.backend("trash-unlink", str(fixture.files) + "/", errno.EACCES, browse=True) as wire:
        prepared, _ = wire.browse("prepare", all=True, emptyTrash=True)
        assert prepared["ok"] and prepared["count"] == 1, prepared
        result, seen = wire.browse("delete", token=prepared["token"])
        assert result["ok"] and result["done"] == 0, (result, seen)
        assert result["failed"] == 1, result
        [failure] = result["failures"]
        assert failure["uri"] == "trash:///first" and DENIED in failure["error"], failure
        [done] = [row for row in seen if row["t"] == "transferdone"]
        assert (done["ok"], done["failed"], done["skipped"]) == (0, 1, 0), done
    assert not first.exists()
    assert second.read_bytes() == OLD
    fixture.pair(first, DATA)
    assert tree(fixture.files) == {"first": DATA}
    assert set(tree(fixture.info)) == {"first.trashinfo"}
    with fixture.backend(browse=True) as wire:
        listing, _ = wire.browse("list", recover=True, uris=["trash:///first"])
        assert listing["ok"] and listing["present"] == ["trash:///first"], listing
        assert not listing["recoveryErrors"] and listing["recoveredCount"] == 0, listing

    with fixture.backend("trash-unlink", str(fixture.files) + "/", "kill", browse=True) as wire:
        prepared, _ = wire.browse("prepare", all=True, emptyTrash=True)
        assert prepared["ok"] and prepared["count"] == 1, prepared
        wire.send(c="trashbrowse", op="delete", id=45, token=prepared["token"])
        _, seen = wire.until("eof")
        assert any(row["t"] == "trashdeletestarted" for row in seen), seen
        assert not any(row["t"] == "transferdone" for row in seen), seen
    assert not (fixture.files / "first").exists()
    assert not (fixture.info / "first.trashinfo").exists()
    recovery = fixture.root / "state/flea/recovery"
    [record] = recovery.iterdir()
    quarantine = fixture.files / record.name.removesuffix(".review")
    assert (quarantine / "entry-0").read_bytes() == DATA
    metadata = (quarantine / "metadata").read_bytes()
    replacement = fixture.files / "first"
    replacement.write_bytes(b"new occupant")
    with fixture.backend(browse=True) as wire:
        listing, _ = wire.browse("list", recover=True)
        assert listing["ok"] and listing["recoveredCount"] == 0, listing
        [failure] = listing["recoveryErrors"]
        assert failure == (
            f"{record}: Flea found an interrupted Trash operation; its items are kept at {quarantine}."
        ), listing
    assert (quarantine / "metadata").read_bytes() == metadata
    assert replacement.read_bytes() == b"new occupant"
    assert not (fixture.info / "first.trashinfo").exists()
    saved = fixture.root / "new-trash-entry"
    replacement.rename(saved)
    with fixture.backend(browse=True) as wire:
        listing, _ = wire.browse("list", recover=True, uris=["trash:///first"])
        assert listing["ok"] and listing["present"] == ["trash:///first"], listing
        assert not listing["recoveryErrors"] and listing["recoveredCount"] == 1, listing
    assert tree(recovery) == {}
    assert saved.read_bytes() == b"new occupant"
    assert tree(fixture.files) == {"first": DATA}
    assert set(tree(fixture.info)) == {"first.trashinfo"}
    fixture.pair(first, DATA)


def undo_trash_collision_and_denied(fixture, other):
    first, second = create_items(fixture)
    with fixture.backend() as wire:
        result = wire.trash(first, second)
        assert (result["ok"], result["failed"]) == (2, 0), result
    second.write_bytes(b"new occupant")
    with fixture.backend() as wire:
        error(wire.undo(), "undo", second,
              "an item with that name is already there, so undo left it in the Trash")
    assert second.read_bytes() == b"new occupant"
    fixture.pair(first, DATA)
    fixture.pair(second, OLD)

    second.rename(second.with_name("new-occupant"))
    with fixture.backend() as wire:
        reply = wire.undo()
        assert (reply["op"], reply["ok"]) == ("trash", True), reply
        result = wire.trash(first, second)
        assert (result["ok"], result["failed"]) == (2, 0), result
    with fixture.backend("rename", second, errno.EACCES) as wire:
        reply = wire.undo()
        error(reply, "undo", second, DENIED)
        assert reply["undo"] == {"retry": True, "completed": 0, "total": 2}, reply
    fixture.pair(first, DATA)
    fixture.pair(second, OLD)
    with fixture.backend() as wire:
        reply = wire.undo()
        assert (reply["op"], reply["ok"]) == ("trash", True), reply
    assert tree(first.parent) == {"first": DATA, "second": OLD, "new-occupant": b"new occupant"}
    assert tree(fixture.files) == tree(fixture.info) == {}


def trash_quota_failure(fixture, other):
    first, second = create_items(fixture)
    with fixture.backend("write", fixture.info / "second.trashinfo", errno.EDQUOT) as wire:
        result = wire.trash(first, second)
        assert (result["ok"], result["failed"], result["moved"]) == (1, 1, [str(first)]), result
        assert result["err"].startswith(f"{second}:"), result
    fixture.pair(first, DATA)
    assert second.read_bytes() == OLD
    assert set(tree(fixture.info)) == {"first.trashinfo"}


def trash_timeout_after_local_failure(fixture, other):
    first, _ = create_items(fixture)
    remote = other / "remote"
    remote.write_bytes(OLD)
    tools = fixture.root / "bin"
    tools.mkdir()
    gio = tools / "gio"
    gio.write_text('#!/bin/sh\n[ "$2" = --list ] && exit 0\nexit 124\n')
    gio.chmod(0o700)
    fixture.env["PATH"] = f"{tools}:{fixture.env['PATH']}"
    with fixture.backend("write", fixture.info / "first.trashinfo", errno.ENOSPC) as wire:
        result = wire.trash(first, remote)
        assert (result["ok"], result["failed"]) == (0, 2), result
        assert "The Trash took too long to answer" in result["err"], result
    assert first.read_bytes() == DATA and remote.read_bytes() == OLD
