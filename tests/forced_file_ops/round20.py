"""Exercise copy proof at staging, publication, Undo, and cancellation."""
import errno
import os
from pathlib import Path
import time

from ownership import landing, mounted
from round15 import assert_cleanup_faults
from round17 import EDIT, PAYLOAD, paths, replace_bytes
from round18 import waited_for

SPARSE_SIZE = 64 * 1024 * 1024 + 33
FAT = "vfat /dev/sda1"


def errors(seen):
    return [row["err"] for row in seen if row["t"] == "transferitem" and "err" in row]


def no_undo(wire):
    result = wire.undo()
    assert result["msg"] == "there is nothing to undo", result


def nested_stage(fixture, other, *, drive="SMB", sync=False):
    file, dest, _ = paths(fixture, other)
    src = landing(file.parent, "tree")
    file = file.rename(src / file.name)
    fixture.env.update({f"FLEA_FAULT_{drive}": str(dest), "FLEA_FAULT_ONCE": "1"})
    if sync:
        fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest),
                           FLEA_FAULT_DOWNLOAD_SYNC=str(errno.EIO))
    with fixture.backend("download-mode", f"{dest}/", "resume") as wire:
        wire.transfer("move", src, dest)
        wire.wait_stopped()
        part, = dest.glob(".flea-part-*/file")
        assert part.read_bytes() == PAYLOAD
        replace_bytes(part, EDIT)
        wire.resume()
        done, seen = wire.until("transferdone")
        kept = file.is_file() and file.read_bytes() == PAYLOAD
        edited = part.is_file() and part.read_bytes() == EDIT
        print(f"{drive} nested sync={sync}: source={kept} edited={edited} done={done} errors={errors(seen)}")
        assert kept and edited and done["ok"] == 0, (done, errors(seen))
        assert not (dest / src.name).exists() and any(str(part) in msg for msg in errors(seen)), seen
        no_undo(wire)
    if sync:
        assert_cleanup_faults(fixture, DOWNLOAD_SYNC=errno.EIO)
    assert file.read_bytes() == PAYLOAD and part.read_bytes() == EDIT


def r20_smb_nested_stage(fixture, other):
    nested_stage(fixture, other)


def r20_smb_nested_stage_sync_error(fixture, other):
    nested_stage(fixture, other, sync=True)


def r20_fat_nested_stage(fixture, other):
    nested_stage(fixture, other, drive="FAT")


def make_sparse(file):
    with file.open("wb") as out:
        out.write(PAYLOAD[:4097])
        out.seek(SPARSE_SIZE - 8193)
        out.write(PAYLOAD[:8193])
    assert file.stat().st_blocks * 512 < SPARSE_SIZE // 8


def edit_hole(file):
    before = file.stat()
    with file.open("r+b") as out:
        out.seek(SPARSE_SIZE // 2)
        assert out.read(1) == b"\0"
        out.seek(SPARSE_SIZE // 2)
        out.write(b"!")
    os.utime(file, ns=(before.st_atime_ns, before.st_mtime_ns))
    assert (file.stat().st_ino, file.stat().st_size) == (before.st_ino, before.st_size)


def hole_byte(file):
    with file.open("rb") as src:
        src.seek(SPARSE_SIZE // 2)
        return src.read(1)


def manifest_edit(fixture, other, op, drive, *, sparse=False):
    source, dest = landing(fixture.root, "tree"), landing(other, "dest")
    for name in ("one", "two"):
        (source / name).touch()
    first, second = os.listdir(source)
    if sparse:
        make_sparse(source / first)
    else:
        (source / first).write_bytes(PAYLOAD)
    (source / second).write_bytes(PAYLOAD)
    folder = dest / source.name
    fixture.env.update({f"FLEA_FAULT_{drive}": str(dest), "FLEA_FAULT_ONCE": "1",
                        "FLEA_FAULT_CLOSE_LEAF": second})
    if sparse:
        fixture.env["FLEA_FAULT_PROOF_READS"] = f"{dest}/"
    with fixture.backend("closed", f"{dest}/", "resume") as wire:
        wire.transfer(op, source, dest)
        wire.wait_stopped()
        staged = folder if drive == "FUSE" else next(dest.glob(".flea-part-*"))
        if sparse:
            edit_hole(staged / first)
            original, changed, read = b"\0", b"!", hole_byte
        else:
            replace_bytes(staged / first, EDIT)
            original, changed, read = PAYLOAD, EDIT, Path.read_bytes
        wire.resume()
        done, seen = wire.until("transferdone")
        kept = (source / first).exists() and read(source / first) == original
        print(f"{drive} {op} sparse={sparse}: source={kept} done={done} errors={errors(seen)}")
        if op == "move":
            assert kept and done["ok"] == 0 and done["failed"] == 1, (done, errors(seen))
        else:
            assert done["ok"] == 1, seen
        assert read(folder / first) == changed
        undo = wire.undo()
        print(f"undo={undo}", flush=True)
        assert undo["t"] == "error", undo
    assert read(source / first) == original and read(folder / first) == changed
    assert (folder / second).read_bytes() == PAYLOAD
    if sparse:
        verify_sparse_work(fixture, 512 * 1024)


def r20_fuse_manifest_move(fixture, other):
    manifest_edit(fixture, other, "move", "FUSE")


def r20_fuse_manifest_copy_undo(fixture, other):
    manifest_edit(fixture, other, "copy", "FUSE")


def r20_smb_manifest_move(fixture, other):
    manifest_edit(fixture, other, "move", "SMB")


def r20_smb_manifest_copy_undo(fixture, other):
    manifest_edit(fixture, other, "copy", "SMB")


def r20_smb_manifest_sparse_hole_edit(fixture, other):
    manifest_edit(fixture, other, "move", "SMB", sparse=True)


def cancel_upload(fixture, other, *, renamed):
    mode = "cancel-recreated-stage" if renamed else "cancel-pre-rename"
    source, dest, report = paths(fixture, other, upload=True, mode=mode)
    target = dest / source.name
    fixture.env.update(FLEA_FAULT_RENAME_READY=str(report), FLEA_FAULT_RENAME_PATH=f"{dest}/")
    if not renamed:
        fixture.env.update(FLEA_FAULT_CALL="verify-read", FLEA_FAULT_PATH=f"{dest}/",
                           FLEA_FAULT_FINAL_LOOK=str(errno.EIO))
    with fixture.backend(before=lambda: os.umask(0o022)) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        waited_for(report)
        stage = Path(report.read_text())
        start = time.monotonic()
        wire.send(c="transfercancel", id=started["id"])
        done, seen = wire.until("transferdone")
        elapsed = time.monotonic() - start
        no_undo(wire)
    if not renamed:
        assert_cleanup_faults(fixture, FINAL_LOOK=errno.EIO)
    print(f"rename completed={renamed} in {elapsed:.3f}s: done={done} errors={errors(seen)}", flush=True)
    assert elapsed < 1.5 and (done["ok"], done["skipped"], done["failed"], done["cancelled"]) == (0, 1, 0, True), seen
    assert source.read_bytes() == PAYLOAD
    assert any(f'"{target}"' in msg for msg in errors(seen)), seen
    if renamed:
        assert target.read_bytes() == PAYLOAD and stage.read_bytes() == b"other writer"
    else:
        assert not target.exists() and stage.read_bytes() == PAYLOAD
        assert any(f'"{stage}"' in msg for msg in errors(seen)), seen


def r20_cancel_upload_stage_eio(fixture, other):
    cancel_upload(fixture, other, renamed=False)


def r20_cancel_upload_recreated_stage(fixture, other):
    cancel_upload(fixture, other, renamed=True)


def backend_log(fixture):
    return (fixture.root / "backend.stderr").read_text().splitlines()


def verify_sparse_work(fixture, limit, *, fallback=False):
    log = backend_log(fixture)
    read = sum(int(line.split()[-1]) for line in log if line.startswith("proof-read "))
    seeks = sum(line.startswith("proof-seek ") for line in log)
    print(f"extent verification: seeks={seeks} read_bytes={read} size={SPARSE_SIZE} fallback={fallback}")
    if fallback:
        assert read == 2 * SPARSE_SIZE, (read, seeks)
    else:
        assert 0 < read < limit and seeks > 0, (read, seeks)


def sparse_landing(fixture, other, *, fallback=False, all_hole=False):
    source, dest = fixture.root / "sparse", landing(other, "dest")
    if all_hole:
        with source.open("wb") as out:
            out.truncate(SPARSE_SIZE)
    else:
        make_sparse(source)
    fixture.env.update(FLEA_FAULT_SMB=str(dest), FLEA_FAULT_NO_TMPFILE="1", FLEA_FAULT_PROOF_READS=f"{dest}/")
    if fallback:
        fixture.env["FLEA_FAULT_NO_EXTENTS"] = "1"
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    target = dest / source.name
    assert target.stat().st_blocks * 512 < SPARSE_SIZE // 8
    assert target.read_bytes() == source.read_bytes()
    if all_hole:
        log = backend_log(fixture)
        seeks = sum(line.startswith("proof-seek ") for line in log)
        reads = sum(line.startswith("proof-read ") for line in log)
        print(f"all-hole verification: seeks={seeks} preads={reads} size={SPARSE_SIZE}")
        assert seeks > 0 and reads == 0, (seeks, reads)
    else:
        verify_sparse_work(fixture, 128 * 1024, fallback=fallback)


def r20_smb_sparse_verification_reads(fixture, other):
    sparse_landing(fixture, other)


def r20_smb_all_hole_verification(fixture, other):
    sparse_landing(fixture, other, all_hole=True)


def r20_smb_sparse_verification_fallback(fixture, other):
    sparse_landing(fixture, other, fallback=True)


def r20_cancel_prefix_cutoff(fixture, other):
    source, dest = fixture.root / "file", landing(other, "dest")
    payload = PAYLOAD * 8
    source.write_bytes(payload)
    target = dest / source.name
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_ONCE="1",
                       FLEA_FAULT_CANCEL_AFTER_STOP="1", FLEA_FAULT_PROOF_DELAY_MS="2001")
    with fixture.backend("write", target, "resume") as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        wire.wait_stopped()
        start = time.monotonic()
        wire.send(c="transfercancel", id=started["id"])
        wire.resume()
        done, seen = wire.until("transferdone")
        elapsed = time.monotonic() - start
        no_undo(wire)
        time.sleep(.06)
    log = backend_log(fixture)
    kept = target.is_file()
    print(f"cancel prefix: elapsed={elapsed:.3f}s kept={kept} done={done} errors={errors(seen)}", flush=True)
    assert any(line.startswith("cutoff-progress ") for line in log), log
    assert any(line.startswith("cutoff-complete ") for line in log), log
    assert 2.0 <= elapsed < 2.9 and done["cancelled"] and done["skipped"] == 1 and not done["ok"], seen
    assert kept and payload.startswith(target.read_bytes()) and target.stat().st_size > 64 * 1024
    assert source.read_bytes() == payload and any(str(target) in msg for msg in errors(seen)), seen


def cancel_sibling_proof(fixture, other, *, sync=False, edit=False):
    source, dest, _ = paths(fixture, other)
    ready, release = fixture.root / "ready", fixture.root / "release"
    fixture.env.update(FLEA_FAULT_SMB=str(dest), FLEA_FAULT_NO_TMPFILE="1",
                       FLEA_FAULT_VERIFY_READY=str(ready), FLEA_FAULT_RELEASE=str(release))
    if sync:
        fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest),
                           FLEA_FAULT_DOWNLOAD_SYNC=str(errno.EIO))
    with fixture.backend("verify-read", f"{dest}/", 0) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        waited_for(ready)
        try:
            part, = dest.glob(".flea-part-*")
            assert part.read_bytes() == PAYLOAD
            if edit:
                replace_bytes(part, EDIT)
            wire.send(c="transfercancel", id=started["id"])
            done, seen = wire.until("transferdone")
            no_undo(wire)
        finally:
            release.touch()
    if sync:
        assert_cleanup_faults(fixture, DOWNLOAD_SYNC=errno.EIO)
    print(f"sibling verification cancelled: sync={sync} edit={edit} kept={part.exists()} done={done} errors={errors(seen)}")
    assert (done["ok"], done["skipped"], done["failed"], done["cancelled"]) == (0, 1, 0, True), (done, errors(seen))
    assert source.read_bytes() == PAYLOAD and not (dest / source.name).exists()
    if edit:
        assert part.read_bytes() == EDIT and any(str(part) in msg for msg in errors(seen)), (done, errors(seen))
    else:
        assert not list(dest.iterdir()), (done, errors(seen))


def r20_cancel_during_sibling_proof(fixture, other):
    cancel_sibling_proof(fixture, other)


def r20_cancel_sibling_proof_after_sync_error(fixture, other):
    cancel_sibling_proof(fixture, other, sync=True)


def r20_cancel_edited_sibling_proof(fixture, other):
    cancel_sibling_proof(fixture, other, edit=True)


def r20_fat_loose_batch_syncfs(fixture, other):
    source, dest = landing(fixture.root, "source"), landing(other, "dest")
    files = [source / f"file-{n}" for n in range(4)]
    for file in files:
        file.write_bytes(PAYLOAD)
    fixture.env.update(FLEA_FAULT_FAT=str(dest), FLEA_FAULT_NO_TMPFILE="1",
                       FLEA_FAULT_MOUNTS=mounted(fixture, dest, FAT), FLEA_FAULT_BATCH_LOG=str(dest))
    with fixture.backend() as wire:
        wire.send(c="transfer", op="copy", paths=list(map(str, files)), dest=str(dest))
        done, seen = wire.until("transferdone")
        assert (done["ok"], done["failed"]) == (len(files), 0), seen
    for file in files:
        assert (dest / file.name).read_bytes() == file.read_bytes() == PAYLOAD
    log = backend_log(fixture)
    calls = log.count("batch-fsync"), log.count("batch-syncfs")
    print(f"FAT batch fsync={calls[0]} syncfs={calls[1]}")
    assert calls == (0, 1), calls


def r20_fat_loose_edited_stage(fixture, other):
    # Same kernel SMB late-edit seam as the FAT fallback, with FAT batch classification active.
    source, dest, _ = paths(fixture, other)
    fixture.env.update(FLEA_FAULT_FAT=str(dest), FLEA_FAULT_NO_TMPFILE="1",
                       FLEA_FAULT_MOUNTS=mounted(fixture, dest, FAT), FLEA_FAULT_ONCE="1")
    with fixture.backend("download-mode", f"{dest}/", "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        part, = dest.glob(".flea-part-*")
        replace_bytes(part, EDIT)
        wire.resume()
        done, seen = wire.until("transferdone")
        assert not done["ok"] and any(str(part) in msg for msg in errors(seen)), seen
        no_undo(wire)
    assert source.read_bytes() == PAYLOAD and part.read_bytes() == EDIT
    assert not (dest / source.name).exists()


CASES = (
    r20_smb_nested_stage, r20_smb_nested_stage_sync_error, r20_fat_nested_stage,
    r20_fuse_manifest_move, r20_fuse_manifest_copy_undo, r20_smb_manifest_move,
    r20_smb_manifest_copy_undo, r20_smb_manifest_sparse_hole_edit,
    r20_cancel_upload_stage_eio, r20_cancel_upload_recreated_stage,
    r20_smb_sparse_verification_reads, r20_smb_all_hole_verification, r20_smb_sparse_verification_fallback,
    r20_cancel_prefix_cutoff, r20_cancel_during_sibling_proof,
    r20_cancel_sibling_proof_after_sync_error, r20_cancel_edited_sibling_proof,
    r20_fat_loose_batch_syncfs, r20_fat_loose_edited_stage,
)
