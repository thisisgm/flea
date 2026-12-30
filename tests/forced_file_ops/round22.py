"""Exercise staged Copy cleanup, failed Move rollback, and directory durability."""
import errno
import os
import time

from ownership import mounted
from round17 import PAYLOAD
from round18 import waited_for
from round20 import backend_log, errors, no_undo
from round21 import folder

SLOW_PAYLOAD = PAYLOAD * 8
CHUNK_DELAY_US = 175_000


def failed_child(source):
    # Use the same directory enumeration order as the backend, with no changes after this read.
    first, last = os.listdir(source)
    return source / first, source / last


def assert_progressed(fixture):
    reads = [int(line.split()[-1]) for line in backend_log(fixture)
             if line.startswith("cleanup-read ")]
    print(f"Cleanup bytes={sum(reads)}, chunks={len(reads)}", flush=True)
    assert sum(reads) >= len(SLOW_PAYLOAD) and len(reads) * CHUNK_DELAY_US > 2_000_000, reads


def r22_failed_copy_clears_progressing_folder(fixture, other):
    source, dest = folder(fixture, other, "SMB", count=2, payload=SLOW_PAYLOAD)
    prior, failed = failed_child(source)
    fixture.env.update(FLEA_FAULT_PROOF_READS=f"{dest}/",
                       FLEA_FAULT_CLEANUP_DELAY_US=str(CHUNK_DELAY_US))
    with fixture.backend("open", failed, errno.ENOSPC) as wire:
        start = time.monotonic()
        wire.transfer("copy", source, dest)
        done, seen = wire.until("transferdone")
        no_undo(wire)
    elapsed = time.monotonic() - start
    print(f"Failed Copy after {elapsed:.3f}s: {done} {errors(seen)}, output={list(dest.iterdir())}", flush=True)
    assert (done["ok"], done["failed"], done["cancelled"]) == (0, 1, False), seen
    assert prior.read_bytes() == failed.read_bytes() == SLOW_PAYLOAD
    assert not list(dest.iterdir()), list(dest.iterdir())
    assert errors(seen) == ["the drive is full"], errors(seen)
    assert_progressed(fixture)


def r22_failed_move_clears_progressing_folder(fixture, other):
    source, dest = folder(fixture, other, payload=SLOW_PAYLOAD)
    child = source / "file-0"
    fixture.env.update(FLEA_FAULT_PROOF_READS=f"{dest}/",
                       FLEA_FAULT_CLEANUP_DELAY_US=str(CHUNK_DELAY_US))
    with fixture.backend("unlink", child, errno.EIO) as wire:
        wire.transfer("move", source, dest)
        done, seen = wire.until("transferdone")
        no_undo(wire)
    print(f"Failed Move: {done} {errors(seen)}, output={list(dest.iterdir())}", flush=True)
    assert (done["ok"], done["failed"], done["cancelled"]) == (0, 1, False), seen
    assert child.read_bytes() == SLOW_PAYLOAD
    assert not list(dest.iterdir()), list(dest.iterdir())
    assert errors(seen) == ["the drive could not read or write the data"], errors(seen)
    assert_progressed(fixture)


def r22_cancel_during_failed_folder_cleanup(fixture, other):
    source, dest = folder(fixture, other, "SMB", count=2)
    prior, failed = failed_child(source)
    ready, release = fixture.root / "cleanup-ready", fixture.root / "cleanup-release"
    fixture.env.update(FLEA_FAULT_PROOF_READS=f"{dest}/", FLEA_FAULT_CLEANUP_READY=str(ready),
                       FLEA_FAULT_RELEASE=str(release))
    with fixture.backend("open", failed, errno.ENOSPC) as wire:
        wire.transfer("copy", source, dest)
        started, _ = wire.until("transferstarted")
        try:
            waited_for(ready)
            start = time.monotonic()
            wire.send(c="transfercancel", id=started["id"])
            done, seen = wire.until("transferdone")
            elapsed = time.monotonic() - start
            no_undo(wire)
        finally:
            release.touch()
    print(f"Cancel during cleanup: {elapsed:.3f}s {done} {errors(seen)}", flush=True)
    kept, = dest.glob(f".flea-part-*-kept/{prior.name}")
    assert not (dest / source.name).exists()
    assert kept.read_bytes() == prior.read_bytes() == failed.read_bytes() == PAYLOAD
    assert any(str(kept.parent) in msg for msg in errors(seen)), seen
    assert elapsed < 1.0, elapsed


def r22_retained_stage_keeps_sibling_durable(fixture, other):
    source, dest = folder(fixture, other, "SMB", count=2)
    prior, failed = failed_child(source)
    sibling = fixture.root / "sibling"
    sibling.write_bytes(PAYLOAD)
    fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest, "cifs //server/share"),
                       FLEA_FAULT_PROOF_READS=f"{dest}/", FLEA_FAULT_CLEANUP_READ=str(errno.EIO))
    with fixture.backend("open", failed, errno.ENOSPC) as wire:
        wire.send(c="transfer", op="copy", paths=[str(sibling), str(source)], dest=str(dest))
        done, seen = wire.until("transferdone")
        kept, = dest.glob(f".flea-part-*-kept/{prior.name}")
        landed = dest / sibling.name
        assert landed.read_bytes() == kept.read_bytes() == PAYLOAD
        undo = wire.undo()
        no_undo(wire)
    print(f"Retained stage: {done} {errors(seen)}, sibling Undo={undo}", flush=True)
    assert (done["ok"], done["failed"], done["cancelled"]) == (1, 1, False), seen
    assert any("FLEA_FAULT_CLEANUP_READ=5" in line for line in backend_log(fixture))
    assert any(str(kept.parent) in msg for msg in errors(seen)), seen
    assert undo["t"] == "undone" and undo["ok"] and not landed.exists(), undo
    assert kept.read_bytes() == prior.read_bytes() == failed.read_bytes() == PAYLOAD
    assert done["durable"] and not done.get("note"), done


CASES = (
    r22_failed_copy_clears_progressing_folder, r22_failed_move_clears_progressing_folder,
    r22_cancel_during_failed_folder_cleanup, r22_retained_stage_keeps_sibling_durable,
)
