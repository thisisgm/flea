"""Copy and move failures over real directories on two Linux filesystems."""
import errno

DATA = bytes(range(256)) * 64
OLD = b"previous destination"
FULL = "the drive is full"
IO = "the drive could not read or write the data"
DENIED = "permission denied"


def tree(directory):
    return {
        str(path.relative_to(directory)): None if path.is_dir() else path.read_bytes()
        for path in directory.rglob("*")
    }


def transfer_paths(fixture, other, folder=False):
    source = other / "item"
    if folder:
        (source / "nested").mkdir(parents=True)
        (source / "one").write_bytes(DATA)
        (source / "nested/two").write_bytes(DATA[::-1])
    else:
        source.write_bytes(DATA)
    dest = fixture.root / "original"
    dest.mkdir()
    assert source.stat().st_dev != dest.stat().st_dev, (source, dest)
    return source, dest


def copy_write_failure(fixture, other):
    # Replace must put the previous file back after the new staged write fails.
    source, dest = transfer_paths(fixture, other)
    target = dest / source.name
    target.write_bytes(OLD)
    original = target.stat().st_ino
    with fixture.backend("write", str(dest) + "/", errno.ENOSPC) as wire:
        wire.transfer("copy", source, dest, "replace")
        wire.transfer_result(source.name, FULL)
    assert tree(dest) == {"item": OLD}
    assert target.stat().st_ino == original
    assert tree(fixture.files) == tree(fixture.info) == {}
    assert source.read_bytes() == DATA

    # A Keep-Both tree failure can never truncate the existing name or publish the hidden tree.
    source.unlink()
    (source / "nested").mkdir(parents=True)
    (source / "one").write_bytes(DATA)
    (source / "nested/two").write_bytes(DATA[::-1])
    before = tree(source)
    with fixture.backend("write", str(dest) + "/", errno.EIO) as wire:
        wire.transfer("copy", source, dest, "keep")
        wire.transfer_result(source.name, IO)
    assert tree(source) == before
    assert tree(dest) == {"item": OLD}
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest, "keep")
        wire.transfer_result(source.name)
    names = [path for path in dest.iterdir() if path != target]
    assert len(names) == 1 and tree(names[0]) == before, names
    assert target.read_bytes() == OLD


def copy_killed_in_tree(fixture, other):
    killed_in_tree(fixture, other, "copy", "keep")


def replace_killed_in_tree(fixture, other):
    killed_in_tree(fixture, other, "copy", "replace")


def move_killed_in_tree(fixture, other):
    killed_in_tree(fixture, other, "move", "refuse")


def killed_in_tree(fixture, other, op, choice):
    source, dest = transfer_paths(fixture, other, folder=True)
    before = tree(source)
    target = dest / source.name
    if op == "copy":
        target.write_bytes(OLD)
    with fixture.backend("write", str(dest) + "/", "kill") as wire:
        wire.transfer(op, source, dest, choice)
        _, seen = wire.until("eof")
        assert any(row["t"] == "transferstarted" for row in seen), seen
        assert not any(row["t"] in ("transferitem", "transferdone") for row in seen), seen
    assert tree(source) == before
    hidden = [path for path in dest.iterdir() if path.name.startswith(".flea-part-")]
    assert len(hidden) == 1, list(dest.iterdir())
    torn = [data for data in tree(hidden[0]).values() if data is not None]
    assert len(torn) == 1 and 0 < len(torn[0]) < len(DATA)
    assert DATA.startswith(torn[0]) or DATA[::-1].startswith(torn[0])
    assert [path for path in dest.iterdir() if path != hidden[0]] == (
        [target] if choice == "keep" else []
    )
    if choice == "replace":
        fixture.pair(target, OLD)
        with fixture.backend(browse=True) as wire:
            result, _ = wire.browse("restore", all=True)
            assert (result["ok"], result["done"], result["failed"]) == (True, 1, 0), result
        assert target.read_bytes() == OLD
        assert tree(fixture.info) == tree(fixture.files) == {}
    with fixture.backend() as wire:
        wire.transfer(op, source, dest, "keep" if op == "copy" else "refuse")
        wire.transfer_result(source.name)
    # Nothing tells whose files a dead copy's folder holds, so it stays as it was.
    assert [data for data in tree(hidden[0]).values() if data is not None] == torn
    if op == "copy":
        assert tree(source) == before
        assert target.read_bytes() == OLD
        landed = [path for path in dest.iterdir() if path not in (target, hidden[0])]
        assert len(landed) == 1 and tree(landed[0]) == before, landed
    else:
        assert not source.exists()
        assert tree(target) == before
        assert sorted(dest.iterdir()) == sorted([target, hidden[0]])


def move_rename_failure(fixture, other):
    source = fixture.root / "item"
    source.write_bytes(DATA)
    dest = fixture.root / "destination"
    dest.mkdir()
    target = dest / source.name
    with fixture.backend("rename", target, errno.EACCES) as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name, DENIED)
    assert source.read_bytes() == DATA
    assert tree(dest) == {}
    target.write_bytes(OLD)
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name, "already exists")
    assert source.read_bytes() == DATA
    assert tree(dest) == {"item": OLD}


def move_cross_device_failure(fixture, other):
    source, dest = transfer_paths(fixture, other)
    with fixture.backend("write", str(dest) + "/", errno.ENOSPC) as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name, FULL)
    assert source.read_bytes() == DATA
    assert tree(dest) == {}
    with fixture.backend("unlink", source, errno.EACCES) as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name, DENIED)
    assert source.read_bytes() == DATA
    assert tree(dest) == {}
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name)
    assert not source.exists()
    assert tree(dest) == {"item": DATA}

    # Once a child was removed, the destination is the only whole copy and must stay.
    (source / "nested").mkdir(parents=True)
    (source / "one").write_bytes(DATA)
    (source / "nested/two").write_bytes(DATA[::-1])
    before = tree(source)
    with fixture.backend("unlink", source / "nested/two", errno.EACCES) as wire:
        wire.transfer("move", source, dest, "keep")
        wire.transfer_result(
            source.name, "permission denied; part of it was removed, and the copy holds all of it"
        )
    assert tree(source) == {"nested": None, "nested/two": DATA[::-1]}
    keep = [path for path in dest.iterdir() if path.name != source.name]
    assert len(keep) == 1 and tree(keep[0]) == before, keep
    assert (dest / source.name).read_bytes() == DATA


def move_rollback_keeps_newer_destination(fixture, other):
    source, dest = transfer_paths(fixture, other)
    target = dest / source.name
    saved = dest / "saved-copy"
    with fixture.backend("unlink", source, f"stop-{errno.EACCES}") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        assert target.read_bytes() == DATA
        target.rename(saved)
        target.write_bytes(OLD)
        wire.resume()
        _, seen = wire.until("transferdone")
        assert source.read_bytes() == DATA
        assert tree(dest) == {"item": OLD, "saved-copy": DATA}, list(dest.iterdir())
        items = [row for row in seen if row["t"] == "transferitem"]
        assert [(item["name"], item["ok"], item["err"]) for item in items] == [
            (source.name, False, "permission denied; the destination changed, so it was left alone")
        ], seen
        assert wire.undo()["msg"] == "there is nothing to undo"
