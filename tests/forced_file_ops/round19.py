"""Check streaming transfer ownership and cancellation through the backend."""
import errno
import os

from ownership import landing, mounted
from round17 import EDIT, PAYLOAD, late_download, paths
from round18 import upload_edited_after_rename_cancel


def r19_smb_download_edited_stage(fixture, other):
    late_download(fixture, other, sync=False, named_stage=True)


def r19_smb_download_edited_stage_sync_failure(fixture, other):
    late_download(fixture, other, sync=True, named_stage=True)


def edited_prefix(fixture, source, dest, target, *, op, outcome, choice="refuse"):
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_ONCE="1")
    cancel = outcome == "cancel"
    if cancel:
        fixture.env["FLEA_FAULT_CANCEL_AFTER_STOP"] = "1"
    mode = f"stop-{errno.ENOSPC}" if outcome == "enospc" else "resume"
    call = "closed" if outcome == "complete" else "write"
    with fixture.backend(call, target, mode, before=lambda: os.umask(0o022)) as wire:
        wire.transfer(op, source, dest, choice=choice)
        started, _ = wire.until("transferstarted")
        wire.wait_stopped()
        prefix = target.read_bytes()
        assert 32 < len(prefix) and PAYLOAD.startswith(prefix), prefix[:32]
        assert (prefix == PAYLOAD) == (outcome == "complete"), len(prefix)
        with target.open("r+b") as out:
            out.write(EDIT[:32])
        if cancel:
            wire.send(c="transfercancel", id=started["id"])
        wire.resume()
        done, seen = wire.until("transferdone")
        expected = EDIT[:32] + (prefix if outcome == "enospc" else PAYLOAD)[32:]
        before_undo = target.is_file() and target.read_bytes() == expected
        undo = wire.undo()
    original = source / target.relative_to(dest / source.name) if source.is_dir() else source
    items = [row["err"] for row in seen if row["t"] == "transferitem" and "err" in row]
    print(f"{op} {choice} {outcome}: edited output kept={before_undo} done={done} undo={undo} errors={items}", flush=True)
    assert original.read_bytes() == PAYLOAD
    assert before_undo and target.read_bytes() == expected, (done, undo)
    assert undo["msg"] == "there is nothing to undo", undo
    assert (done["ok"], done["skipped"], done["failed"], done["cancelled"]) == (
        0, int(cancel), int(not cancel), cancel
    ), done
    assert len(items) == 1 and str(target) in items[0] and "/proc/self/fd/" not in items[0], items


def mode_narrowed_upload(fixture, other, outcome):
    source, dest, _ = paths(fixture, other, upload=True)
    source.chmod(0o666)
    edited_prefix(fixture, source, dest, dest / source.name, op="copy", outcome=outcome)


def r19_fuse_upload_copy_edited_prefix_cancel(fixture, other):
    mode_narrowed_upload(fixture, other, "cancel")


def r19_fuse_upload_copy_edited_prefix_enospc(fixture, other):
    mode_narrowed_upload(fixture, other, "enospc")


def r19_fuse_upload_copy_edited_completion(fixture, other):
    mode_narrowed_upload(fixture, other, "complete")


def folder_move(fixture, other, outcome, *, merge=False):
    source = landing(fixture.root, "tree")
    child = landing(source, "sub") / "file"
    child.write_bytes(PAYLOAD)
    dest = landing(other, "dest")
    target = dest / source.name / child.relative_to(source)
    if merge:
        target.parent.mkdir(parents=True)
    edited_prefix(fixture, source, dest, target, op="move", outcome=outcome,
                  choice="merge" if merge else "refuse")


def r19_fuse_folder_move_edited_prefix_enospc(fixture, other):
    folder_move(fixture, other, "enospc")


def r19_fuse_folder_move_edited_prefix_cancel(fixture, other):
    folder_move(fixture, other, "cancel")


def r19_fuse_merge_move_edited_prefix_cancel(fixture, other):
    folder_move(fixture, other, "cancel", merge=True)


def r19_renamed_upload_cancel_with_failed_lookup(fixture, other):
    upload_edited_after_rename_cancel(fixture, other, lookup_error=True)


def r19_smb_sparse_stage(fixture, other):
    source = fixture.root / "sparse"
    size = 2 * 1024 * 1024
    with source.open("wb") as file:
        file.seek(size // 4)
        file.write(PAYLOAD)
        file.seek(size // 2)
        file.write(PAYLOAD)
        file.truncate(size)
    assert source.stat().st_blocks * 512 < size
    dest = landing(other, "dest")
    fixture.env.update(FLEA_FAULT_SMB=str(dest), FLEA_FAULT_NO_TMPFILE="1")
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
        target = dest / source.name
        assert target.read_bytes() == source.read_bytes()
        assert target.stat().st_blocks * 512 < size
        assert wire.undo()["t"] == "undone"
    assert source.is_file() and not target.exists()


def undo_with_writable_child_parent(fixture, other, drive):
    source, dest = landing(other, "source"), landing(fixture.root, "dest")
    source.chmod(0o755)
    shared = landing(source, "shared")
    shared.chmod(0o775)
    (shared / "file").write_bytes(PAYLOAD)
    (source / "safe.txt").write_bytes(EDIT)
    with fixture.backend(before=lambda: os.umask(0o002)) as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    target = dest / source.name
    assert target.stat().st_mode & 0o777 == 0o755
    assert (target / "shared").stat().st_mode & 0o777 == 0o775
    fixture.env["FLEA_FAULT_MOUNTS"] = mounted(fixture, dest, drive, match_device=True)
    if drive.startswith("fuse.sshfs "):
        fixture.env["FLEA_FAULT_FUSE"] = str(dest)
    with fixture.backend() as wire:
        reply = wire.undo()
    safe, protected = target / "safe.txt", target / "shared/file"
    print(f"share Undo: safe={safe.exists()} protected={protected.exists()} reply={reply}", flush=True)
    assert protected.read_bytes() == PAYLOAD
    assert safe.is_file() and safe.read_bytes() == EDIT, reply
    assert reply["t"] == "error" and "others can write to this folder" in reply["msg"], reply


def r19_nfs_undo_refuses_whole_copy(fixture, other):
    undo_with_writable_child_parent(fixture, other, "nfs4 server:/export")


def r19_sshfs_undo_refuses_whole_copy(fixture, other):
    undo_with_writable_child_parent(fixture, other, "fuse.sshfs server:/export")


CASES = (
    r19_smb_download_edited_stage, r19_smb_download_edited_stage_sync_failure,
    r19_fuse_upload_copy_edited_prefix_cancel, r19_fuse_upload_copy_edited_prefix_enospc,
    r19_fuse_upload_copy_edited_completion, r19_fuse_folder_move_edited_prefix_enospc,
    r19_fuse_folder_move_edited_prefix_cancel, r19_fuse_merge_move_edited_prefix_cancel,
    r19_renamed_upload_cancel_with_failed_lookup, r19_smb_sparse_stage,
    r19_nfs_undo_refuses_whole_copy, r19_sshfs_undo_refuses_whole_copy,
)
