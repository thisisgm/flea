"""Check refused landings, share Undo, and download staging through the backend."""
import errno
import os
from pathlib import Path
import threading
import time

from ownership import landing, mounted
from round15 import assert_cleanup_faults
from round17 import EDIT, PAYLOAD, paths
from transfers import DATA


def waited_for(path):
    deadline = time.monotonic() + 10
    while not path.exists() and time.monotonic() < deadline:
        time.sleep(.005)
    assert path.exists(), path


def fuse_partial(fixture, other, *, call="write", cancel=False, edit=True):
    source = fixture.root / "file"
    source.write_bytes(PAYLOAD)
    dest = landing(other, "fuse")
    target = dest / source.name
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_ONCE="1")
    mode = f"stop-{errno.ENOSPC}"
    if call == "file-sync":
        fixture.env["FLEA_FAULT_MOUNTS"] = mounted(fixture, dest)
        mode = f"stop-{errno.EIO}"
    if cancel:
        fixture.env["FLEA_FAULT_CANCEL_AFTER_STOP"] = "1"
        mode = "resume"
    with fixture.backend(call, target, mode) as wire:
        wire.transfer("move", source, dest)
        started, _ = wire.until("transferstarted")
        wire.wait_stopped()
        prefix = target.read_bytes()
        assert prefix and PAYLOAD.startswith(prefix)
        assert (len(prefix) == len(PAYLOAD)) == (call == "file-sync")
        if edit:
            with target.open("r+b") as out:
                out.write(EDIT[:32])
        if cancel:
            wire.send(c="transfercancel", id=started["id"])
        wire.resume()
        done, seen = wire.until("transferdone")
        undo = wire.undo()
    assert source.read_bytes() == PAYLOAD and not done["ok"], seen
    print(f"{call}: cancel={cancel} edit={edit} kept={target.exists()} done={done} undo={undo}", flush=True)
    if edit:
        rest = PAYLOAD[32:] if cancel else prefix[32:]
        assert target.is_file() and target.read_bytes() == EDIT[:32] + rest, (seen, undo)
        assert undo["msg"] == "there is nothing to undo", undo
        assert any(str(target) in row.get("err", "") for row in seen), seen
    else:
        assert undo["t"] == "undone" and not target.exists(), undo
    assert done["cancelled"] == cancel, done


def r18_fuse_move_edited_prefix_enospc(fixture, other):
    fuse_partial(fixture, other)


def r18_fuse_move_edited_sync_failure(fixture, other):
    fuse_partial(fixture, other, call="file-sync")


def r18_fuse_move_edited_prefix_cancel(fixture, other):
    fuse_partial(fixture, other, cancel=True)


def r18_fuse_move_owned_prefix_undo(fixture, other):
    fuse_partial(fixture, other, edit=False)


def r18_upload_narrows_mode(fixture, other):
    source, dest, _ = paths(fixture, other, upload=True)
    source.chmod(0o666)
    target = dest / source.name
    with fixture.backend(before=lambda: os.umask(0o022)) as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    assert target.read_bytes() == PAYLOAD
    assert target.stat().st_mode & 0o7777 == 0o644, oct(target.stat().st_mode)


def upload_edited_after_rename_cancel(fixture, other, *, lookup_error=False):
    source, dest, report = paths(fixture, other, upload=True, mode="edit-cancel")
    target = dest / source.name
    fixture.env.update(FLEA_FAULT_FORBID_READ="1", FLEA_FAULT_CALL="verify-read",
                       FLEA_FAULT_PATH=str(target))
    if lookup_error:
        fixture.env["FLEA_FAULT_FINAL_LOOK"] = str(errno.EIO)
    with fixture.backend(before=lambda: os.umask(0o022)) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        waited_for(report)
        assert target.read_bytes() == EDIT and not list(dest.glob(".flea-part-*"))
        start = time.monotonic()
        wire.send(c="transfercancel", id=started["id"])
        done, seen = wire.until("transferdone")
        elapsed = time.monotonic() - start
        undo = wire.undo()
    if lookup_error:
        assert_cleanup_faults(fixture, FINAL_LOOK=errno.EIO)
    print(f"post-rename cancel: elapsed={elapsed:.3f}s done={done} undo={undo}", flush=True)
    assert elapsed < 1.5 and done["cancelled"] and done["ok"] == 0, (elapsed, seen)
    assert source.read_bytes() == PAYLOAD and target.read_bytes() == EDIT
    assert undo["msg"] == "there is nothing to undo", undo
    assert any(str(target) in row.get("err", "") for row in seen), seen


def r18_upload_edited_after_rename_cancel(fixture, other):
    upload_edited_after_rename_cancel(fixture, other)


def r18_undo_nfs_checks_child_parent(fixture, other):
    src, dest = landing(other, "source"), landing(fixture.root, "dest")
    src.chmod(0o775)
    (src / "file").write_bytes(DATA)
    with fixture.backend(before=lambda: os.umask(0o002)) as wire:
        wire.transfer("copy", src, dest)
        wire.transfer_result(src.name)
    folder, aside = dest / src.name, fixture.root / "original"
    assert folder.stat().st_mode & 0o777 == 0o775
    fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest, match_device=True),
                       FLEA_FAULT_SWAP_LEAF="file", FLEA_FAULT_SWAP_ASIDE=str(aside))
    with fixture.backend() as wire:
        reply = wire.undo()
    print(f"share Undo: attempted unlink={aside.exists()} reply={reply}", flush=True)
    assert not aside.exists() and (folder / "file").read_bytes() == DATA, reply
    assert reply["t"] == "error", reply


def r18_verify_interrupted_without_progress(fixture, other):
    source, dest, _ = paths(fixture, other)
    with fixture.backend("pread", f"{dest}/", errno.EINTR) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        # Cancel only as a backstop for the parent. Neither transfer can run indefinitely.
        backstop = threading.Timer(5, lambda: wire.send(c="transfercancel", id=started["id"]))
        start = time.monotonic()
        backstop.start()
        try:
            done, seen = wire.until("transferdone")
            elapsed = time.monotonic() - start
        finally:
            backstop.cancel()
            backstop.join()
    print(f"interrupted readback: elapsed={elapsed:.3f}s done={done}", flush=True)
    assert elapsed < 4 and not done["cancelled"] and not done["ok"], (elapsed, seen)
    stage, = dest.glob(".flea-part-*/part")
    assert source.read_bytes() == stage.read_bytes() == PAYLOAD


def download(fixture, other, *, mount=None, sftp=False):
    source, dest, _ = paths(fixture, other, sftp=sftp)
    data = PAYLOAD * 8 if sftp else PAYLOAD
    source.write_bytes(data)
    if mount is None:
        dest.chmod(0o2755)
        assert dest.stat().st_mode & 0o7777 == 0o2755
    else:
        fixture.env[mount] = str(dest)
        fixture.env.update(FLEA_FAULT_CALL="download-public", FLEA_FAULT_PATH=f"{dest}/",
                           FLEA_FAULT_MODE="0")
    with fixture.backend(before=lambda: os.umask(0)) as wire:
        wire.transfer("copy", source, dest)
        done, seen = wire.until("transferdone")
    assert done["ok"] == 1, [row for row in seen if row["t"] == "transferitem"]
    assert (dest / source.name).read_bytes() == data
    assert not list(dest.glob(".flea-part-*"))


def r18_download_setgid_parent(fixture, other):
    download(fixture, other)


def r18_sftp_download_setgid_parent(fixture, other):
    download(fixture, other, sftp=True)


def r18_download_fat_fallback(fixture, other):
    download(fixture, other, mount="FLEA_FAULT_FAT", sftp=True)


def r18_download_smb_fallback(fixture, other):
    download(fixture, other, mount="FLEA_FAULT_SMB")


def r18_undo_upload_tree_explains_unverified_file(fixture, other):
    source, dest, _ = paths(fixture, other, upload=True)
    with fixture.backend(before=lambda: os.umask(0o022)) as wire:
        wire.transfer("copy", source.parent, dest)
        wire.transfer_result(source.parent.name)
        reply = wire.undo()
    assert (dest / source.parent.name / source.name).read_bytes() == PAYLOAD
    assert "could not verify every item in the copied folder" in reply["msg"], reply


def r18_cancelled_child_does_not_use_previous_landing(fixture, other):
    source, dest, _ = paths(fixture, other)
    folder = source.parent / "tree"
    folder.mkdir()
    for name in ("first", "second"):
        (folder / name).touch()
    first, second = os.listdir(folder)
    (folder / first).write_bytes(DATA)
    (folder / second).write_bytes(PAYLOAD)
    ready, release = fixture.root / "stalled", fixture.root / "release"
    fixture.env.update(FLEA_FAULT_VERIFY_READY=str(ready), FLEA_FAULT_RELEASE=str(release))
    with fixture.backend("verify-read", f"{dest}/", 0) as wire:
        wire.transfer("move", folder, dest)
        started, _ = wire.until("transferstarted")
        waited_for(ready)
        try:
            wire.send(c="transfercancel", id=started["id"])
            done, seen = wire.until("transferdone")
        finally:
            release.touch()
    print(f"cancelled second child: done={done} replies={seen}", flush=True)
    assert done["cancelled"] and done["skipped"] == 1 and done["failed"] == 0, seen
    assert not any("the destination changed" in row.get("err", "") for row in seen), seen
    assert (folder / first).read_bytes() == DATA and (folder / second).read_bytes() == PAYLOAD


def r18_partial_copy_undo_retries_unsaved_child(fixture, other):
    source, dest = landing(other, "source"), landing(fixture.root, "dest")
    for name in ("first", "second"):
        (source / name).touch()
    first, second = os.listdir(source)
    (source / first).write_bytes(DATA)
    (source / second).write_bytes(DATA)
    folder = dest / source.name
    fixture.env["FLEA_FAULT_FUSE"] = str(dest)
    with fixture.backend("write", folder / second, errno.ENOSPC) as wire:
        wire.transfer("copy", source, dest)
        done, seen = wire.until("transferdone")
    assert not done["ok"] and (folder / first).read_bytes() == DATA, seen
    del fixture.env["FLEA_FAULT_FUSE"]
    fixture.env.update(FLEA_FAULT_CLAIM_MKDIR=str(errno.ENOSPC), FLEA_FAULT_CLAIM_PARENT=str(dest))
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    with fixture.backend("open", f"{claims}/", errno.ENOSPC) as wire:
        refused = wire.undo()
    assert_cleanup_faults(fixture, CLAIM_MKDIR=errno.ENOSPC)
    del fixture.env["FLEA_FAULT_CLAIM_MKDIR"], fixture.env["FLEA_FAULT_CLAIM_PARENT"]
    with fixture.backend() as wire:
        retry = wire.undo()
    print(f"partial copy: first={refused} retry={retry}", flush=True)
    assert "recovery record" in refused["msg"] and refused.get("undo", {}).get("retry"), refused
    assert retry["t"] == "undone" and not folder.exists(), retry
    assert (source / first).read_bytes() == (source / second).read_bytes() == DATA


CASES = (
    r18_fuse_move_edited_prefix_enospc, r18_fuse_move_edited_sync_failure,
    r18_fuse_move_edited_prefix_cancel, r18_fuse_move_owned_prefix_undo, r18_upload_narrows_mode,
    r18_upload_edited_after_rename_cancel, r18_undo_nfs_checks_child_parent,
    r18_verify_interrupted_without_progress, r18_download_setgid_parent, r18_sftp_download_setgid_parent,
    r18_download_fat_fallback,
    r18_download_smb_fallback, r18_undo_upload_tree_explains_unverified_file,
    r18_cancelled_child_does_not_use_previous_landing, r18_partial_copy_undo_retries_unsaved_child,
)
