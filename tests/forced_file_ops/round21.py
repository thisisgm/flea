"""Check cancellation, retained records, and the cost of folder Copy Undo."""
import errno
import os
from pathlib import Path
import time

from ownership import landing
from round17 import EDIT, PAYLOAD, replace_bytes
from round18 import waited_for
from round20 import backend_log, errors, no_undo


def folder(fixture, other, drive="FUSE", *, count=1, payload=PAYLOAD):
    source, dest = landing(fixture.root, "tree"), landing(other, "dest")
    for index in range(count):
        (source / f"file-{index}").write_bytes(payload)
    fixture.env.update({f"FLEA_FAULT_{drive}": str(dest), "FLEA_FAULT_ONCE": "1"})
    return source, dest


def skipped(done, seen):
    assert (done["ok"], done["skipped"], done["failed"], done["cancelled"], done["retryPaths"]) == (
        0, 1, 0, True, []
    ), (done, errors(seen))


def cancel_cleanup(fixture, other, *, drive="FUSE", copies=1, delay=0, fail=False):
    payload = PAYLOAD * ((8 if copies == 1 else 4) if delay else 1)
    source, dest = folder(fixture, other, drive, count=copies + 1, payload=payload)
    names = os.listdir(source)
    fixture.env.update(FLEA_FAULT_CANCEL_AFTER_STOP="1", FLEA_FAULT_PROOF_READS=f"{dest}/",
                       FLEA_FAULT_CLEANUP_DELAY_US=str(delay))
    if fail:
        fixture.env["FLEA_FAULT_CLEANUP_READ"] = str(errno.EIO)
    with fixture.backend("open", source / names[-1], "resume") as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        wire.wait_stopped()
        stage, = dest.iterdir()
        assert {child.name for child in stage.iterdir()} == set(names[:-1]), stage
        wire.send(c="transfercancel", id=started["id"])
        start = time.monotonic()
        wire.resume()
        done, seen = wire.until("transferdone")
        elapsed = time.monotonic() - start
        kept = {child.name: child for root in dest.iterdir() for child in root.iterdir()}
        print(f"{drive} cleanup {copies=} {delay=} {fail=}: {elapsed:.3f}s {list(kept)} {done} {errors(seen)}")
        no_undo(wire)
    assert all((source / name).read_bytes() == payload for name in names)
    skipped(done, seen)
    if fail or delay:
        retained = names[:-1] if fail else names[:1]
        assert set(kept) == set(retained), kept
        assert all(kept[name].read_bytes() == payload for name in retained)
        assert any(str(kept[retained[0]].parent) in msg for msg in errors(seen)), seen
    else:
        assert not list(dest.iterdir()), kept
    if delay:
        assert 1.9 <= elapsed <= 2.3, elapsed
        reads = sum(line.startswith("cleanup-read ") for line in backend_log(fixture))
        assert reads > 2, reads
    elif fail:
        assert any("FLEA_FAULT_CLEANUP_READ=5" in line for line in backend_log(fixture))
        assert elapsed <= 1.0, elapsed
    else:
        assert elapsed <= 1.0, elapsed


def r21_cancel_progressing_folder_cleanup(fixture, other):
    cancel_cleanup(fixture, other, delay=200_000)


def r21_cancel_smb_folder_shared_cutoff(fixture, other):
    cancel_cleanup(fixture, other, drive="SMB", copies=2, delay=175_000)


def r21_cancel_folder_cleanup_read_error(fixture, other):
    cancel_cleanup(fixture, other, copies=2, fail=True)


def r21_cancel_folder_fast_cleanup(fixture, other):
    cancel_cleanup(fixture, other)


def undo_readbacks(fixture, other, drive, *, claimed=True):
    source, dest = folder(fixture, other, drive)
    with fixture.backend() as wire:
        wire.transfer("copy", source, dest)
        wire.transfer_result(source.name)
    fixture.env["FLEA_FAULT_PROOF_READS"] = f"{dest}/"
    if not claimed:
        fixture.env["FLEA_FAULT_CLAIM_MKDIR"] = str(errno.EOPNOTSUPP)
    with fixture.backend() as wire:
        undo = wire.undo()
    log = backend_log(fixture)
    size = sum(int(line.split()[-1]) for line in log if line.startswith("proof-read "))
    print(f"{drive} Undo {claimed=}: {size} bytes {undo}")
    assert undo["t"] == "undone" and undo["ok"] and not list(dest.iterdir()), (undo, log)
    assert (source / "file-0").read_bytes() == PAYLOAD
    assert size == (1 if claimed else 2) * len(PAYLOAD), (size, log)


def r21_claimed_fuse_undo_reads_once(fixture, other):
    undo_readbacks(fixture, other, "FUSE")


def r21_claimed_smb_undo_reads_once(fixture, other):
    undo_readbacks(fixture, other, "SMB")


def r21_unclaimed_fuse_undo_reads_again(fixture, other):
    undo_readbacks(fixture, other, "FUSE", claimed=False)


def r21_unclaimed_smb_undo_reads_again(fixture, other):
    undo_readbacks(fixture, other, "SMB", claimed=False)


def move_readback(fixture, other, *, cancel):
    source, dest = folder(fixture, other)
    target = dest / source.name / "file-0"
    # FUSE reads once after close, then again against the finished tree's manifest.
    fixture.env["FLEA_FAULT_READBACK_SKIP"] = "1"
    ready, release = fixture.root / "ready", fixture.root / "release"
    if cancel:
        fixture.env.update(FLEA_FAULT_VERIFY_READY=str(ready), FLEA_FAULT_RELEASE=str(release))
    with fixture.backend("proof-pass", target, 0 if cancel else errno.EIO) as wire:
        wire.transfer("move", source, dest)
        started, _ = wire.until("transferstarted")
        if cancel:
            waited_for(ready)
            wire.send(c="transfercancel", id=started["id"])
        try:
            done, seen = wire.until("transferdone")
        finally:
            release.touch()
    assert (source / "file-0").read_bytes() == target.read_bytes() == PAYLOAD
    with fixture.backend(stderr_name="undo.stderr") as wire:
        undo = wire.undo()
    print(f"Move verify {cancel=}: {done} {errors(seen)} retained Undo={undo}")
    if cancel:
        skipped(done, seen)
        assert errors(seen) == ["cancelled"], errors(seen)
    else:
        assert (done["ok"], done["failed"], done["cancelled"]) == (0, 1, False), done
        assert errors(seen) == ["the drive could not read or write the data; both kept"], errors(seen)
    assert undo["t"] == "undone" and undo["ok"], undo
    assert (source / "file-0").read_bytes() == PAYLOAD and not target.exists()


def r21_cancel_fuse_move_verification(fixture, other):
    move_readback(fixture, other, cancel=True)


def r21_fuse_move_verification_eio(fixture, other):
    move_readback(fixture, other, cancel=False)


def smb_returned_child(fixture, other, *, edit=False):
    source, dest = folder(fixture, other, "SMB")
    fixture.env.update(FLEA_FAULT_CANCEL_AFTER_STOP="1", FLEA_FAULT_CLAIM_UNLINK=str(errno.EIO))
    with fixture.backend("write", f"{dest}/", "resume") as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        wire.wait_stopped()
        wire.send(c="transfercancel", id=started["id"])
        wire.resume()
        done, seen = wire.until("transferdone")
    assert not done["ok"], (done, seen)
    assert any("FLEA_FAULT_CLAIM_UNLINK=5" in line for line in backend_log(fixture))
    child, = dest.glob(".flea-part-*-kept/file-0")
    assert child.read_bytes() == PAYLOAD
    if edit:
        replace_bytes(child, EDIT)
    del fixture.env["FLEA_FAULT_CLAIM_UNLINK"]
    with fixture.backend(stderr_name="undo.stderr") as wire:
        undo = wire.undo()
    print(f"SMB returned child {edit=}: {done} {errors(seen)} {undo}")
    assert (source / child.name).read_bytes() == PAYLOAD
    if edit:
        assert undo["t"] == "error" and child.read_bytes() == EDIT, undo
    else:
        assert undo["t"] == "undone" and undo["ok"] and not list(dest.iterdir()), undo


def r21_smb_returned_child_undo(fixture, other):
    smb_returned_child(fixture, other)


def r21_smb_returned_edited_child_kept(fixture, other):
    smb_returned_child(fixture, other, edit=True)


def r21_cancel_mtp_folder_verification(fixture, other):
    # Keep source and the staged MTP tree on distinct devices, as they are with a real bridge.
    source = landing(other, "tree")
    (source / "file").write_bytes(PAYLOAD)
    bridge = Path(fixture.env["XDG_RUNTIME_DIR"]) / "gvfs"
    dest = bridge / "mtp:host=Phone" / "Storage"
    dest.mkdir(parents=True)
    target = dest / source.name / "file"
    helpers = landing(fixture.root, "bin")
    gio = helpers / "gio"
    gio.write_text("""#!/usr/bin/python3
import os
from pathlib import Path
import sys

assert sys.argv[1:5] == ["copy", "--no-target-directory", "--interactive", "--"]
assert sys.argv[-1] == "mtp://Phone/Storage/tree/file", sys.argv
Path(os.environ["FLEA_MTP_TARGET"]).write_bytes(Path(sys.argv[-2]).read_bytes())
""")
    gio.chmod(0o700)
    ready, release = fixture.root / "ready", fixture.root / "release"
    fixture.env.update(PATH=f"{helpers}:{fixture.env['PATH']}", FLEA_MTP_TARGET=str(target),
                       FLEA_FAULT_FUSE=str(bridge), FLEA_FAULT_VERIFY_READY=str(ready),
                       FLEA_FAULT_RELEASE=str(release))
    with fixture.backend("proof-pass", target, 0) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        waited_for(ready)
        wire.send(c="transfercancel", id=started["id"])
        try:
            done, seen = wire.until("transferdone")
            no_undo(wire)
        finally:
            release.touch()
    print(f"MTP readback cancelled: {done} {errors(seen)}")
    skipped(done, seen)
    assert target.read_bytes() == (source / "file").read_bytes() == PAYLOAD
    assert any(msg.startswith("cancelled") and str(target) in msg for msg in errors(seen)), seen


CASES = (
    r21_cancel_progressing_folder_cleanup, r21_cancel_smb_folder_shared_cutoff,
    r21_cancel_folder_cleanup_read_error, r21_cancel_folder_fast_cleanup,
    r21_claimed_fuse_undo_reads_once, r21_claimed_smb_undo_reads_once,
    r21_unclaimed_fuse_undo_reads_again, r21_unclaimed_smb_undo_reads_again,
    r21_cancel_fuse_move_verification, r21_fuse_move_verification_eio,
    r21_smb_returned_child_undo, r21_smb_returned_edited_child_kept, r21_cancel_mtp_folder_verification,
)
