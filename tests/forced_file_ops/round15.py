"""Recovery and ownership at the first access, claim return and list sweep."""
import errno
import os
from pathlib import Path
import struct

from ownership import landing
from transfers import DATA, tree


def r15_link_device_miss(fixture, other):
    dest = landing(fixture.root, "link-dest")
    source = other / "link"
    source.symlink_to("relative")
    target = dest / source.name
    table = fixture.root / "mountinfo"
    fixture.env["FLEA_FAULT_MOUNTS"] = str(table)
    for enclosing in (False, True):
        mount = dest if enclosing else other
        table.write_text(f"9999 1 511:511 / {mount} rw - btrfs /dev/test rw\n")
        with fixture.backend() as wire:
            wire.transfer("copy", source, dest)
            wire.transfer_result(source.name)
            result = wire.undo()
        print(f"mount covers destination={enclosing}: {result}", flush=True)
        if enclosing:
            assert result["t"] == "undone" and not target.is_symlink(), result
        else:
            assert result["t"] == "error" and target.is_symlink(), result
            target.unlink()
    assert os.readlink(source) == "relative"


def list_after_rename(fixture, other):
    home = fixture.root
    source, dest = landing(other, "source"), landing(home, "copies")
    for i in range(600):
        (source / f"file-{i:03}").write_bytes(DATA[:16])
    old = home / "before"
    old.write_bytes(b"older")
    with fixture.backend() as wire:
        reply = wire.request("renamed error", c="rename", path=str(old), to="after")
        assert reply["ok"], reply
        wire.send(c="transfer", op="copy", paths=[str(path) for path in sorted(source.iterdir())], dest=str(dest))
        done, _ = wire.until("transferdone")
        assert done["ok"] == 600, done
    folder = Path(fixture.env["FLEA_UNDO_DIR"]) / "undo-lists"
    record, = folder.iterdir()
    return dest, record, old


def resumed(fixture, dest, old):
    with fixture.backend() as wire:
        assert wire.undo()["t"] == "undone"
        assert not tree(dest) and not old.exists()
        assert wire.undo()["t"] == "undone"
    assert old.read_bytes() == b"older"


def transient(fixture, other, kind):
    dest, record, old = list_after_rename(fixture, other)
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    call, path = (("open", f"{claims}/") if kind == "claim" else (kind, record))
    fixture.env["FLEA_FAULT_ONCE"] = "1"
    with fixture.backend(call, path, errno.EIO) as wire:
        reply = wire.undo()
        print(f"{kind}: {reply}", flush=True)
        assert len(tree(dest)) == 600 and reply.get("undo", {}).get("retry"), reply
    if kind == "claim":
        # The refused first claim has no prefix yet. A transient open of that full retry must keep it too.
        with fixture.backend("open", record, errno.EIO) as wire:
            reply = wire.undo()
            print(f"open after an unsaved first claim: {reply}", flush=True)
            assert len(tree(dest)) == 600 and reply.get("undo", {}).get("retry"), reply
    resumed(fixture, dest, old)


def r15_list_first_open_retry(fixture, other):
    transient(fixture, other, "open")


def r15_list_first_claim_retry(fixture, other):
    transient(fixture, other, "claim")


def r15_list_first_read_retry(fixture, other):
    transient(fixture, other, "pread")


def damage(record, kind):
    if kind == "evict":
        record.unlink()
    elif kind == "missing-folder":
        record.parent.rename(record.parent.with_name("saved-undo-lists"))
    elif kind == "list-directory":
        record.unlink()
        record.mkdir()
    elif kind == "header":
        with record.open("r+b") as file:
            file.seek(8)
            file.write(b"invalid!")
    else:
        data = record.read_bytes()
        end = len(data)
        for _ in range(2):
            size, = struct.unpack_from("<Q", data, end - 8)
            start = end - size - 16
            with record.open("r+b") as file:
                file.seek(start + 8 + 2 * 77)
                file.write(b"\xff" * 4)
            end = start


def unreadable(fixture, other, kind, checkpoints=(False, True)):
    for checkpoint in checkpoints:
        home = landing(fixture.root, f"home-{checkpoint}")
        remote = landing(other, f"remote-{checkpoint}")
        # Use separate shared histories so both arms have a 600-file copy above one rename.
        original_root, original_history = fixture.root, fixture.env["FLEA_UNDO_DIR"]
        fixture.root = home
        fixture.env["FLEA_UNDO_DIR"] = str(home / "undo")
        try:
            dest, record, old = list_after_rename(fixture, remote)
            if checkpoint:
                fixture.env["FLEA_FAULT_SKIP"] = "1"
                claim = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
                with fixture.backend("open", f"{claim}/", errno.ENOSPC) as wire:
                    reply = wire.undo()
                    assert reply.get("undo", {}).get("retry") and len(tree(dest)) == 599, reply
                del fixture.env["FLEA_FAULT_SKIP"]
            damage(record, kind)
            before = tree(dest)
            with fixture.backend() as wire:
                reply = wire.undo()
                print(f"{kind}, checkpoint={checkpoint}: {reply}", flush=True)
                assert reply["t"] == "error" and not reply.get("undo", {}).get("retry"), reply
                assert not old.exists() and tree(dest) == before
                assert wire.undo()["t"] == "undone"
            assert old.read_bytes() == b"older" and tree(dest) == before
        finally:
            fixture.root = original_root
            fixture.env["FLEA_UNDO_DIR"] = original_history


def r15_damaged_list_eviction(fixture, other):
    unreadable(fixture, other, "evict")


def r15_damaged_list_header(fixture, other):
    unreadable(fixture, other, "header")


def r15_damaged_list_record(fixture, other):
    unreadable(fixture, other, "record")


def r15_list_hold_before_claim(fixture, other):
    dest, record, old = list_after_rename(fixture, other)
    claim = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    fixture.env.update(FLEA_FAULT_LIST="save", FLEA_FAULT_HOLD_FOLLOWUP=f"{claim}/")
    with fixture.backend("hold-lists", record.parent, errno.EIO) as first:
        reply = first.undo()
        if len(tree(dest)) == 599:
            history = record.parent.parent / "undo-journal"
            assert record.name not in history.read_text()
            assert "failed checkpoint: save" in (fixture.root / "backend.stderr").read_text()
        with fixture.backend(stderr_name="second.stderr") as second:
            sweep = second.request("error redostarted", c="redo")
            assert sweep["t"] == "error" and "nothing to redo" in sweep["msg"], sweep
        print(f"hold failed: {reply}, list exists={record.exists()}, remaining={len(tree(dest))}", flush=True)
        assert record.exists() and len(tree(dest)) == 600, reply
    resumed(fixture, dest, old)


def assert_cleanup_faults(fixture, **faults):
    log = (fixture.root / "backend.stderr").read_text()
    for name, number in faults.items():
        assert f"injected cleanup: FLEA_FAULT_{name}={number}\n" in log, log


def r15_stage_discard_fallback(fixture, other):
    source = other / "file"
    source.write_bytes(DATA)
    fixture.env["FLEA_FAULT_NO_TMPFILE"] = "1"
    for key, error in (("CLAIM_MKDIR", errno.ENOSPC), ("CLAIM_RENAME", errno.EINVAL)):
        dest = landing(fixture.root, key)
        fixture.env[f"FLEA_FAULT_{key}"] = str(error)
        with fixture.backend("rename", dest / source.name, errno.EIO) as wire:
            wire.transfer("copy", source, dest)
            done, _ = wire.until("transferdone")
            assert not done["ok"] and not list(dest.iterdir()), (done, list(dest.iterdir()))
        assert_cleanup_faults(fixture, **{key: error})
        del fixture.env[f"FLEA_FAULT_{key}"]
    assert source.read_bytes() == DATA


def r15_stage_discard_returned_identity(fixture, other):
    source = other / "file"
    source.write_bytes(DATA)
    dest = landing(fixture.root, "returned")
    fixture.env.update(FLEA_FAULT_NO_TMPFILE="1", FLEA_FAULT_CLAIM_UNLINK=str(errno.EIO))
    with fixture.backend("rename", dest / source.name, errno.EIO) as wire:
        wire.transfer("copy", source, dest)
        done, _ = wire.until("transferdone")
        assert not done["ok"]
    assert_cleanup_faults(fixture, CLAIM_UNLINK=errno.EIO)
    part, = dest.glob(".flea-part-*")
    assert part.read_bytes() == DATA
    del fixture.env["FLEA_FAULT_CLAIM_UNLINK"]
    with fixture.backend() as wire:
        result = wire.undo()
        print(f"returned file Undo: {result}", flush=True)
        assert result["t"] == "undone" and not part.exists(), result


def r15_stage_discard_kept(fixture, other):
    source = other / "file"
    source.write_bytes(DATA)
    dest = landing(fixture.root, "kept")
    fixture.env.update(FLEA_FAULT_NO_TMPFILE="1", FLEA_FAULT_CLAIM_UNLINK=str(errno.EIO),
                       FLEA_FAULT_CLAIM_RETURN=str(errno.EIO))
    with fixture.backend("rename", dest / source.name, errno.EIO) as wire:
        wire.transfer("copy", source, dest)
        done, seen = wire.until("transferdone")
        assert not done["ok"]
    assert_cleanup_faults(fixture, CLAIM_UNLINK=errno.EIO, CLAIM_RETURN=errno.EIO)
    kept, = dest.glob(".flea-private-*/.flea-part-*")
    assert kept.read_bytes() == DATA and not list(dest.glob(".flea-part-*"))
    print(f"file kept as {kept}: {[row['err'] for row in seen if 'err' in row]}", flush=True)
    assert any(str(kept) in row.get("err", "") for row in seen), seen
    claim = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    assert len(list(claim.iterdir())) == 1
    for key in ("FLEA_FAULT_CLAIM_UNLINK", "FLEA_FAULT_CLAIM_RETURN"):
        del fixture.env[key]
    with fixture.backend() as wire:
        reply = wire.undo()
        assert "restored an item" in reply["msg"], reply
    assert (dest / kept.name).read_bytes() == DATA and not kept.exists()


def cancel_tree(fixture, other, *, kept):
    source = landing(other, "tree")
    for name in ("one", "two"):
        (source / name).write_bytes(DATA * 8)
    _, second = os.listdir(source)
    dest = landing(fixture.root, "in-place")
    root = dest / source.name
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_CANCEL_AFTER_STOP="1", FLEA_FAULT_ONCE="1")
    if kept:
        fixture.env.update(FLEA_FAULT_CLAIM_RETURN=str(errno.EIO), FLEA_FAULT_CLAIM_RETURN_LEAF=source.name)
    else:
        fixture.env["FLEA_FAULT_CLAIM_MKDIR"] = str(errno.ENOSPC)
    with fixture.backend("write", root / second, "resume") as wire:
        wire.transfer("copy", source, dest)
        wire.wait_stopped()
        if kept:
            (root / "foreign").write_bytes(b"theirs")
        wire.send(c="transfercancel", id=1)
        wire.resume()
        done, seen = wire.until("transferdone")
    if kept:
        assert_cleanup_faults(fixture, CLAIM_RETURN=errno.EIO)
        assert not done["ok"], done
        retained, = dest.glob(f".flea-private-*/{source.name}")
        print(f"folder kept as {retained}: {[row['err'] for row in seen if 'err' in row]}", flush=True)
        assert not root.exists() and (retained / "foreign").read_bytes() == b"theirs"
        assert any(str(retained) in row.get("err", "") for row in seen), seen
        claim = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
        assert claim.is_dir() and len(list(claim.iterdir())) == 1, claim
        del fixture.env["FLEA_FAULT_CLAIM_RETURN"], fixture.env["FLEA_FAULT_CLAIM_RETURN_LEAF"]
        with fixture.backend() as wire:
            reply = wire.undo()
            assert "restored an item" in reply["msg"], reply
        assert (root / "foreign").read_bytes() == b"theirs"
    else:
        assert_cleanup_faults(fixture, CLAIM_MKDIR=errno.ENOSPC)
        assert done["cancelled"] and not list(dest.iterdir()), (done, list(dest.iterdir()))


def r15_tree_cleanup_fallback(fixture, other):
    cancel_tree(fixture, other, kept=False)


def r15_tree_cleanup_kept(fixture, other):
    cancel_tree(fixture, other, kept=True)


def r15_killed_file_discard_recovers(fixture, other):
    source = other / "file"
    source.write_bytes(DATA)
    dest = landing(fixture.root, "discard")
    fixture.env.update(FLEA_FAULT_NO_TMPFILE="1", FLEA_FAULT_STAGE_WRITE=str(errno.EIO),
                       FLEA_FAULT_KILL_CLAIM="discard-claimed")
    with fixture.backend("discard-claimed", f"{dest}/", "kill") as wire:
        wire.transfer("copy", source, dest)
        wire.until("eof")
    assert_cleanup_faults(fixture, STAGE_WRITE=errno.EIO)
    private, = dest.glob(".flea-private-*/.flea-part-*")
    claim = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    assert claim.is_dir() and len(list(claim.iterdir())) == 1, claim
    with fixture.backend() as wire:
        reply = wire.undo()
        assert "restored an item" in reply["msg"], reply
    assert (dest / private.name).is_file() and not private.exists()


CASES = (
    r15_link_device_miss, r15_list_first_open_retry, r15_list_first_claim_retry, r15_list_first_read_retry,
    r15_damaged_list_eviction, r15_damaged_list_header, r15_damaged_list_record, r15_list_hold_before_claim,
    r15_stage_discard_fallback, r15_stage_discard_returned_identity, r15_stage_discard_kept,
    r15_tree_cleanup_fallback, r15_tree_cleanup_kept, r15_killed_file_discard_recovers,
)
