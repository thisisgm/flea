"""Regressions for identity checks and recovery during copy/move reversal."""
import errno

from transfers import DATA, DENIED, OLD, transfer_paths, tree
from wire import MARKER


def copy(fixture, other, folder=False):
    source, dest = transfer_paths(fixture, other, folder=folder)
    dest.chmod(0o700)
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    return dest, dest / source.name


def compatible_undo(fixture, other, call, mode):
    dest, target = copy(fixture, other)
    with fixture.backend(call, str(dest) + "/", mode) as wire:
        reply = wire.undo()
        assert reply["t"] == "undone" and reply["ok"], reply
    assert not target.exists() and tree(dest) == {}


def undo_unsupported_claim(fixture, other):
    compatible_undo(fixture, other, "rename", errno.EOPNOTSUPP)


def undo_invalid_claim(fixture, other):
    compatible_undo(fixture, other, "rename", errno.EINVAL)


def undo_full_claim(fixture, other):
    compatible_undo(fixture, other, "mkdir", errno.ENOSPC)


def undo_public_claim_modes(fixture, other):
    compatible_undo(fixture, other, "mkdir-public", "resume")


def undo_shared_claim_batch(fixture, other):
    other.chmod(0o775)
    sources = [fixture.root / name for name in ("one", "two", "three")]
    for source in sources:
        source.write_bytes(DATA)
    with fixture.backend() as wire:
        wire.send(c="transfer", op="copy", paths=list(map(str, sources)), dest=str(other))
        done, _ = wire.until("transferdone")
        assert (done["ok"], done["failed"]) == (3, 0), done
        assert wire.undo()["t"] == "undone"
    assert tree(other) == {MARKER: b""}, list(other.iterdir())


def move_batch_rollback_replacement(fixture, other):
    batch_replacement(fixture, other, DATA[::-1], fail_both=True)


def move_batch_source_replacement(fixture, other):
    batch_replacement(fixture, other, DATA[::-1])


def move_batch_journal_replacement(fixture, other):
    batch_replacement(fixture, other, OLD, undo=True)


def batch_replacement(fixture, other, replacement, *, fail_both=False, undo=False):
    first, second = other / "a", other / "b"
    for source in (first, second):
        source.write_bytes(DATA)
    dest = fixture.root / "dest"
    dest.mkdir()
    target, saved = dest / "b", dest / "saved"
    path = str(other) + "/" if fail_both else first
    with fixture.backend("unlink", path, f"stop-{errno.EACCES}") as wire:
        wire.send(c="transfer", op="move", paths=list(map(str, (first, second))), dest=str(dest))
        wire.wait_stopped()
        assert target.read_bytes() == DATA
        target.rename(saved)
        target.write_bytes(replacement)
        wire.resume()
        if fail_both:
            # The old backend proceeds as far as unlinking b; release it if observed.
            wire.resume_if_stopped()
        done, _ = wire.until("transferdone")
        assert first.read_bytes() == DATA
        if undo:
            wire.undo()
            assert target.is_file() and target.read_bytes() == replacement, list(dest.iterdir())
        elif fail_both:
            assert target.is_file() and target.read_bytes() == replacement, list(dest.iterdir())
        else:
            assert second.is_file() and second.read_bytes() == DATA, done
        assert (done["ok"], done["failed"]) == (0, 2), done
        assert second.read_bytes() == DATA
        assert tree(dest) == {"b": replacement, "saved": DATA}
        assert wire.undo()["msg"] == "there is nothing to undo"


def undo_folder_keeps_replacement(fixture, other):
    dest, target = copy(fixture, other, folder=True)
    child, saved = target / "one", dest / "saved"
    with fixture.backend("undo-tree", child, "resume") as wire:
        wire.send(c="undo")
        wire.wait_stopped()
        if child.exists():
            child.rename(saved)
        target.mkdir(exist_ok=True)
        child.write_bytes(OLD)
        wire.resume()
        wire.until("undone", "error")
    assert child.is_file() and child.read_bytes() == OLD, list(dest.iterdir())


def undo_copy_retry_eio(fixture, other):
    dest, target = copy(fixture, other)
    inode = target.stat().st_ino
    with fixture.backend("unlink", str(dest) + "/", errno.EIO) as wire:
        reply = wire.undo()
        assert reply["t"] == "error" and reply.get("undo", {}).get("retry"), reply
    assert target.stat().st_ino == inode and target.read_bytes() == DATA
    with fixture.backend() as wire:
        reply = wire.undo()
        assert reply["t"] == "undone" and reply["ok"], reply
    assert tree(dest) == {}


def undo_copy_killed_after_claim(fixture, other):
    prior = other / "prior"
    prior.write_bytes(OLD)
    prior_dest = fixture.root / "prior-dest"
    prior_dest.mkdir(mode=0o700)
    with fixture.backend() as wire:
        wire.transfer("copy", prior, prior_dest)
        wire.transfer_result(prior.name)
    dest, target = copy(fixture, other)
    inode = target.stat().st_ino
    with fixture.backend("renamed", target, "kill") as wire:
        wire.send(c="undo")
        wire.until("eof")
    assert not target.exists()
    target.write_bytes(OLD)
    with fixture.backend() as wire:
        reply = wire.undo()
        assert (reply.get("t"), reply.get("ok")) == ("undone", True), reply
    assert target.read_bytes() == OLD
    target.unlink()
    with fixture.backend() as wire:
        restored = wire.undo()
        assert restored["path"] == str(target), restored
        assert "restored an item from an interrupted copy undo" == restored["msg"], restored
    assert not (prior_dest / prior.name).exists()
    assert target.is_file() and target.stat().st_ino == inode, list(dest.iterdir())
    assert tree(dest) == {target.name: DATA}


def undo_reuses_claim_batch(fixture, other):
    dest = fixture.root / "destination"
    dest.mkdir(mode=0o700)
    sources = [other / name for name in ("one", "two", "three")]
    for source in sources:
        source.write_bytes(DATA)
    with fixture.backend() as wire:
        wire.send(c="transfer", op="copy", paths=list(map(str, sources)), dest=str(dest))
        done, _ = wire.until("transferdone")
        assert (done["ok"], done["failed"]) == (3, 0), done
    claims = set()
    with fixture.backend("undo-unlink", str(dest) + "/", "resume") as wire:
        wire.send(c="undo")
        for _ in sources:
            wire.wait_stopped()
            claims.update(dest.glob(".flea-private-*"))
            wire.resume()
        reply, _ = wire.until("undone")
        assert reply["ok"], reply
    assert len(claims) == 1 and tree(dest) == {}, claims


def undo_move_folder_keeps_replacement(fixture, other):
    source, dest = transfer_paths(fixture, other, folder=True)
    target = dest / source.name
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name)
    saved = other / "saved"
    with fixture.backend("unlink", target / "one", f"stop-{errno.EACCES}") as wire:
        wire.send(c="undo")
        wire.wait_stopped()
        source.rename(saved)
        source.mkdir()
        (source / "replacement").write_bytes(OLD)
        wire.resume()
        reply, _ = wire.until("error")
        assert "permission denied" in reply["msg"], reply
    assert (source / "replacement").is_file(), list(other.iterdir())
    assert tree(source) == {"replacement": OLD}
    assert tree(target) == tree(saved) == {"one": DATA, "nested": None, "nested/two": DATA[::-1]}


def rollback_copied_folder_without_access(fixture, other):
    rollback_copied_folder_mode(fixture, other, "000")


def rollback_copied_folder_with_search_only(fixture, other):
    rollback_copied_folder_mode(fixture, other, "100")


def rollback_copied_folder_mode(fixture, other, mode):
    source, dest = transfer_paths(fixture, other, folder=True)
    before = tree(source)
    dest.chmod(0o700)
    fixture.env["FLEA_FAULT_FOLDER"] = str(dest) + "/"
    fixture.env["FLEA_FAULT_FOLDER_MODE"] = mode
    with fixture.backend("readonly-rollback", source / "one", errno.EACCES) as wire:
        wire.transfer("move", source, dest)
        # Restore access to any leaked fixture folder only after the backend reported the outcome.
        done, seen = wire.until("transferdone")
        for path in dest.iterdir():
            if path.is_dir():
                path.chmod(0o700)
        items = [row for row in seen if row["t"] == "transferitem"]
        assert (done["ok"], done["failed"]) == (0, 1), done
        assert len(items) == 1 and items[0]["err"] == DENIED, items
    assert tree(source) == before
    assert tree(dest) == {}, list(dest.iterdir())
