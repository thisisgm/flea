"""Check transfer proof at commit, cancelled verification, and child recovery."""
import errno
import os
from pathlib import Path
import threading
import time

from ownership import landing, mounted
from round15 import assert_cleanup_faults
from transfers import DATA

PAYLOAD = b"s" * (128 * 1024)
EDIT = b"r" * len(PAYLOAD)
GIO = """#!/usr/bin/python3
import os
from pathlib import Path
import sys
import time

cmd = sys.argv[1]
src = Path(sys.argv[sys.argv.index("--") + 1])
mode = os.environ["GIO_R17_MODE"]
report = Path(os.environ["GIO_R17_REPORT"])

def ready(stage):
    pending = report.with_suffix(".pending")
    pending.write_text(str(stage))
    pending.rename(report)

if cmd == "cat":
    if mode == "flood":
        os.write(2, b"FLEA_R17_STDERR")
        time.sleep(30)
        sys.exit(0)
    sys.stdout.buffer.write(src.read_bytes())
elif cmd == "copy":
    stage = Path(sys.argv[-1])
    data = src.read_bytes()
    stage.write_bytes(data)
    stage.chmod(src.stat().st_mode & 0o7777)
    if mode == "replace":
        before = stage.stat().st_ino
        stage.rename(stage.with_name("original"))
        stage.write_bytes(data)
        stage.chmod(0o600)
        assert stage.stat().st_ino != before
        report.write_text("replaced before helper exit")
elif cmd == "move":
    if mode == "edit":
        before = src.stat()
        src.write_bytes(b"r" * before.st_size)
        os.utime(src, ns=(before.st_atime_ns, before.st_mtime_ns))
        assert src.stat().st_ino == before.st_ino
        report.write_text("edited before rename, mtime restored")
    target = Path(sys.argv[-1])
    if mode == "cancel-pre-rename":
        ready(src)
        time.sleep(30)
    src.rename(target)
    if mode == "cancel-recreated-stage":
        src.write_bytes(b"other writer")
        assert src.stat().st_ino != target.stat().st_ino
        ready(src)
        time.sleep(30)
    if mode == "edit-cancel":
        before = target.stat()
        target.write_bytes(b"r" * before.st_size)
        os.utime(target, ns=(before.st_atime_ns, before.st_mtime_ns))
        report.write_text("edited after rename, mtime restored")
        time.sleep(30)
else:
    raise AssertionError(sys.argv)
"""


def paths(fixture, other, *, upload=False, mode="regular", sftp=False):
    mount = "sftp:host=test" if upload or sftp else "smb-share:server=test,share=test"
    remote = Path(fixture.env["XDG_RUNTIME_DIR"]) / "gvfs" / mount
    remote.mkdir(parents=True)
    local = landing(other, "local")
    source = (local if upload else remote) / "file"
    source.write_bytes(PAYLOAD)
    source.chmod(0o644)
    helpers = landing(fixture.root, "bin")
    helper = helpers / "gio"
    helper.write_text(GIO)
    helper.chmod(0o700)
    report = fixture.root / "gio-report"
    fixture.env.update(PATH=f"{helpers}:{fixture.env['PATH']}", GIO_R17_MODE=mode,
                       GIO_R17_REPORT=str(report), LD_PRELOAD=str(fixture.shim))
    return source, remote if upload else local, report


def stage_part(dest, *, upload=False):
    part, = dest.glob(".flea-part-*" if upload else ".flea-part-*/part")
    return part


def replace_bytes(file, data):
    before = file.stat()
    file.write_bytes(data)
    os.utime(file, ns=(before.st_atime_ns, before.st_mtime_ns))
    assert (file.stat().st_ino, file.stat().st_size) == (before.st_ino, before.st_size)


def late_download(fixture, other, *, sync, named_stage=False):
    source, dest, _ = paths(fixture, other)
    if named_stage:
        fixture.env.update(FLEA_FAULT_SMB=str(dest), FLEA_FAULT_NO_TMPFILE="1")
    if sync:
        fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest),
                           FLEA_FAULT_DOWNLOAD_SYNC=str(errno.EIO))
    fixture.env["FLEA_FAULT_ONCE"] = "1"
    target = dest / source.name
    with fixture.backend("download-mode", f"{dest}/", "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        part = stage_part(dest, upload=named_stage)
        assert part.read_bytes() == PAYLOAD
        replace_bytes(part, EDIT)
        wire.resume()
        done, seen = wire.until("transferdone")
        source_kept = source.is_file() and source.read_bytes() == PAYLOAD
        stage_kept = part.is_file() and part.read_bytes() == EDIT
        undo = wire.undo()
    if sync:
        assert_cleanup_faults(fixture, DOWNLOAD_SYNC=errno.EIO)
    print(f"chmod seam: sync={sync} source={source_kept} stage={stage_kept} done={done} undo={undo}", flush=True)
    assert source_kept and source.read_bytes() == PAYLOAD, seen
    assert stage_kept and part.read_bytes() == EDIT, seen
    assert not target.exists() and not done["ok"], seen
    assert undo["msg"] == "there is nothing to undo", undo
    if named_stage:
        assert any(str(part) in row.get("err", "") for row in seen), seen


def r17_download_late_edit(fixture, other):
    late_download(fixture, other, sync=False)


def r17_download_late_edit_sync_failure(fixture, other):
    late_download(fixture, other, sync=True)


def upload_edit(fixture, other, mode):
    source, dest, report = paths(fixture, other, upload=True, mode=mode)
    target = dest / source.name
    with fixture.backend(before=lambda: os.umask(0o022)) as wire:
        wire.transfer("copy", source, dest)
        done, _ = wire.until("transferdone")
        assert report.read_text() == (
            "replaced before helper exit" if mode == "replace" else "edited before rename, mtime restored"
        )
        mode_seen = target.stat().st_mode & 0o777
        undo = wire.undo()
    print(f"upload {mode}: mode={mode_seen:o} kept={target.exists()} done={done} undo={undo}", flush=True)
    assert target.exists() and target.read_bytes() == (PAYLOAD if mode == "replace" else EDIT), undo
    assert source.read_bytes() == PAYLOAD and undo["t"] == "error", undo
    if mode == "replace":
        assert mode_seen == 0o600, mode_seen
        assert done["ok"] == 1, done
    else:
        assert not done["ok"], done


def r17_upload_replaced_stage(fixture, other):
    upload_edit(fixture, other, "replace")


def r17_upload_edited_before_rename(fixture, other):
    upload_edit(fixture, other, "edit")


def r17_fuse_move_edited_after_close(fixture, other):
    source = fixture.root / "file"
    source.write_bytes(PAYLOAD)
    dest = landing(other, "fuse")
    target = dest / source.name
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_ONCE="1")
    with fixture.backend("closed", target, "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        assert target.read_bytes() == PAYLOAD
        replace_bytes(target, EDIT)
        wire.resume()
        done, seen = wire.until("transferdone")
        undo = wire.undo() if source.exists() else None
    print(f"after-close FUSE look: source={source.exists()} done={done}", flush=True)
    assert source.is_file() and source.read_bytes() == PAYLOAD, seen
    assert target.read_bytes() == EDIT and not done["ok"], seen
    assert undo["msg"] == "there is nothing to undo", undo


def r17_undo_unclaimed_root_checks_child_mode(fixture, other):
    src = landing(other, "source")
    src.chmod(0o775)
    (src / "file").write_bytes(DATA)
    dest = landing(fixture.root, "dest")
    dest.chmod(0o755)
    with fixture.backend(before=lambda: os.umask(0o002)) as wire:
        wire.transfer("copy", src, dest)
        wire.transfer_result(src.name)
    folder = dest / src.name
    assert folder.stat().st_mode & 0o777 == 0o775
    aside = fixture.root / "original"
    fixture.env.update(FLEA_FAULT_CLAIM_MKDIR=str(errno.ENOSPC),
                       FLEA_FAULT_SWAP_LEAF="file", FLEA_FAULT_SWAP_ASIDE=str(aside), LD_PRELOAD=str(fixture.shim))
    with fixture.backend(before=lambda: os.umask(0o002)) as wire:
        reply = wire.undo()
    assert_cleanup_faults(fixture, CLAIM_MKDIR=errno.ENOSPC)
    print(f"undo root claim failed: attempted unlink={aside.exists()} reply={reply}", flush=True)
    assert not aside.exists() and (folder / "file").read_bytes() == DATA, reply
    assert reply["t"] == "error", reply


def r17_manifest_keeps_retained_child_path(fixture, other):
    src = landing(other, "folder")
    (src / "file").write_bytes(DATA)
    dest = landing(fixture.root, "destination")
    dest.chmod(0o755)
    fixture.env.update(FLEA_FAULT_CLAIM_MKDIR=str(errno.ENOSPC), FLEA_FAULT_CLAIM_PARENT=str(dest),
                       FLEA_FAULT_CLAIM_UNLINK=str(errno.EIO), FLEA_FAULT_CLAIM_RETURN=str(errno.EIO))
    with fixture.backend("rename", dest / src.name, errno.EIO) as wire:
        wire.transfer("copy", src, dest)
        done, seen = wire.until("transferdone")
    assert_cleanup_faults(fixture, CLAIM_MKDIR=errno.ENOSPC, CLAIM_UNLINK=errno.EIO, CLAIM_RETURN=errno.EIO)
    record, = (Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims").glob("claim-*")
    actual, = dest.glob(".flea-part-*/.flea-private-*/file")
    print(f"retained cleanup child={actual} record={record.name} done={done}", flush=True)
    assert not done["ok"] and not (dest / src.name).exists(), seen
    assert actual.read_bytes() == DATA
    assert not actual.parent.parent.name.endswith("-kept"), actual
    assert any(str(actual) in row.get("err", "") for row in seen), seen
    del fixture.env["FLEA_FAULT_CLAIM_UNLINK"], fixture.env["FLEA_FAULT_CLAIM_RETURN"]
    with fixture.backend() as wire:
        reply = wire.undo()
    assert "restored an item" in reply["msg"], reply
    assert actual.parent.parent.joinpath("file").read_bytes() == DATA
    assert not actual.exists() and not record.exists()


def r17_download_refuses_public_stage(fixture, other):
    source, dest, _ = paths(fixture, other)
    with fixture.backend("download-public", f"{dest}/", 0, before=lambda: os.umask(0)) as wire:
        wire.transfer("copy", source, dest)
        done, seen = wire.until("transferdone")
    stages = list(dest.glob(".flea-part-*"))
    print(f"public stage: {stages} done={done}", flush=True)
    assert not done["ok"] and not (dest / source.name).exists(), seen
    stage, = stages
    assert stage.stat().st_mode & 0o777 == 0o777 and not list(stage.iterdir()), stage
    assert any(str(stage) in row.get("err", "") for row in seen), seen


def cancel_during(fixture, other, *, upload=False, flood=False):
    source, dest, _ = paths(fixture, other, upload=upload, mode="flood" if flood else "regular")
    ready, release = fixture.root / "stalled", fixture.root / "release"
    fixture.env.update(FLEA_FAULT_VERIFY_READY=str(ready), FLEA_FAULT_RELEASE=str(release))
    call = "gio-flood" if flood else "verify-read"
    with fixture.backend(call, f"{dest}/", 0) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        deadline = time.monotonic() + 10
        while not ready.exists() and time.monotonic() < deadline:
            time.sleep(.005)
        assert ready.exists(), "the backend did not reach the read seam"
        part = stage_part(dest, upload=upload)
        unlock = threading.Timer(3, release.touch)
        unlock.start()
        try:
            start = time.monotonic()
            wire.send(c="transfercancel", id=started["id"])
            done, seen = wire.until("transferdone")
            waited = time.monotonic() - start
        finally:
            unlock.cancel()
            release.touch()
            unlock.join()
    print(f"{call} upload={upload}: elapsed={waited:.3f}s kept={part.exists()} done={done}", flush=True)
    assert waited < 1.5 and done["cancelled"], (waited, seen)
    assert part.read_bytes() == (b"" if flood else PAYLOAD), part
    assert source.read_bytes() == PAYLOAD and not (dest / source.name).exists()
    retained = part if upload else part.parent
    assert any(str(retained) in row.get("err", "") for row in seen), seen


def r17_cancel_download_readback(fixture, other):
    cancel_during(fixture, other)


def r17_cancel_upload_readback(fixture, other):
    cancel_during(fixture, other, upload=True)


def r17_cancel_stderr_flood(fixture, other):
    cancel_during(fixture, other, flood=True)


CASES = (
    r17_download_late_edit, r17_download_late_edit_sync_failure, r17_upload_replaced_stage,
    r17_upload_edited_before_rename, r17_fuse_move_edited_after_close,
    r17_undo_unclaimed_root_checks_child_mode, r17_manifest_keeps_retained_child_path,
    r17_download_refuses_public_stage, r17_cancel_download_readback, r17_cancel_upload_readback,
    r17_cancel_stderr_flood,
)
