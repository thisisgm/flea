"""Run a named failure scenario with a marked root and a distinct filesystem."""
import errno
from pathlib import Path
import sys
import tempfile

import kept
import round15
import round16
import round17
import round18
import round19
import round20
import round21
import round22
import ownership
import publication
import records
import recovery_r3
import redone
import renames
import reversal
import safeguards
import silent
import storage
import transfers
import trashes
from transfers import DATA, DENIED, FULL, OLD, tree
from wire import Fixture, MARKER, error


def undo_move_halfway_and_killed(fixture, other):
    source = fixture.root / "source"
    source.mkdir()
    dest = fixture.root / "destination"
    dest.mkdir()
    paths = [source / name for name in ("first", "second", "third")]
    contents = [DATA, OLD, b"third item"]
    for path, content in zip(paths, contents):
        path.write_bytes(content)
    with fixture.backend() as wire:
        wire.send(c="transfer", op="move", paths=list(map(str, paths)), dest=str(dest))
        done, _ = wire.until("transferdone")
        assert (done["ok"], done["failed"]) == (3, 0), done
    assert tree(source) == {}
    with fixture.backend("rename", paths[1], errno.EACCES) as wire:
        reply = wire.undo()
        error(reply, "rename", paths[1], DENIED)
        assert reply["undo"] == {"retry": True, "completed": 1, "total": 3}, reply
    assert tree(source) == {"third": contents[2]}
    assert tree(dest) == dict(zip(("first", "second"), contents[:2]))
    with fixture.backend("renamed", dest / "second", "kill") as wire:
        wire.send(c="undo")
        _, seen = wire.until("eof")
        assert not any(row["t"] == "undone" for row in seen), seen
    assert tree(source) == {"second": OLD, "third": contents[2]}
    assert tree(dest) == {"first": DATA}
    with fixture.backend() as wire:
        reply = wire.undo()
        error(reply, "undo", "", "there is nothing to undo")
        wire.transfer("move", dest / "first", source)
        wire.transfer_result("first")
    assert tree(source) == dict(zip(("first", "second", "third"), contents))
    assert tree(dest) == {}


def undo_cross_device_enospc(fixture, other):
    source, dest = transfers.transfer_paths(fixture, other)
    target = dest / source.name
    with fixture.backend() as wire:
        wire.transfer("move", source, dest)
        wire.transfer_result(source.name)
    assert not source.exists() and target.read_bytes() == DATA
    with fixture.backend("write", str(other) + "/", errno.ENOSPC) as wire:
        reply = wire.undo()
        error(reply, "rename", source, FULL)
        assert reply["undo"] == {"retry": True, "completed": 0, "total": 1}, reply
    assert not source.exists() and tree(other) == {MARKER: b""}
    assert tree(dest) == {"item": DATA}
    with fixture.backend() as wire:
        reply = wire.undo()
        assert (reply["op"], reply["ok"]) == ("move", True), reply
    assert source.read_bytes() == DATA and tree(dest) == {}


CASES = {
    case.__name__: case for case in (
        transfers.copy_write_failure, transfers.copy_killed_in_tree, transfers.replace_killed_in_tree,
        transfers.move_rename_failure, transfers.move_cross_device_failure,
        transfers.move_killed_in_tree, transfers.move_rollback_keeps_newer_destination, renames.rename_collision_and_partial_batch,
        trashes.trash_metadata_failure, trashes.trash_killed_in_batch, trashes.trash_delete_failure,
        renames.undo_newer_copy_and_rename, renames.undo_copy_keeps_concurrent_replacement,
        undo_move_halfway_and_killed, undo_cross_device_enospc,
        trashes.undo_trash_collision_and_denied,
        reversal.undo_unsupported_claim,
        reversal.undo_invalid_claim,
        reversal.undo_full_claim,
        reversal.undo_public_claim_modes,
        reversal.undo_shared_claim_batch,
        reversal.move_batch_rollback_replacement,
        reversal.move_batch_source_replacement,
        reversal.move_batch_journal_replacement,
        reversal.undo_folder_keeps_replacement,
        reversal.undo_copy_retry_eio,
        reversal.undo_copy_killed_after_claim, reversal.undo_reuses_claim_batch,
        reversal.undo_move_folder_keeps_replacement, trashes.trash_quota_failure,
        trashes.trash_timeout_after_local_failure,
        reversal.rollback_copied_folder_without_access, reversal.rollback_copied_folder_with_search_only,
        recovery_r3.undo_recovery_off_dispatch, recovery_r3.undo_recovery_collision,
        recovery_r3.undo_recovery_parent_replaced,
        recovery_r3.undo_recovery_parent_deleted,
        recovery_r3.undo_recovery_device_mismatch,
        recovery_r3.undo_recovery_partial_record,
        recovery_r3.publish_move_child_replaced,
        recovery_r3.publish_copy_child_replaced,
        recovery_r3.folder_batch_low_limit,
        recovery_r3.merge_undo_reuses_stage, recovery_r3.merge_undo_unread_drive_keeps_everything,
        recovery_r3.merge_undo_missing_drive_keeps_everything,
        *safeguards.CASES,
        *storage.CASES,
        *publication.CASES,
        *ownership.CASES,
        *records.CASES,
        *redone.CASES,
        *silent.CASES,
        *kept.CASES,
        *round15.CASES,
        *round16.CASES,
        *round17.CASES,
        *round18.CASES,
        *round19.CASES,
        *round20.CASES,
        *round21.CASES,
        *round22.CASES,
    )
}


def marked(directory):
    root = Path(directory).resolve()
    assert root.is_absolute() and not root.is_relative_to(Path.home())
    (root / MARKER).touch(exist_ok=False)
    return root


def local_tmp():
    shared_dev = Path("/dev/shm").stat().st_dev
    candidates = (tempfile.gettempdir(), "/var/tmp", "/tmp")
    for directory in map(Path, candidates):
        if directory.is_dir() and directory.stat().st_dev != shared_dev:
            return directory
    raise AssertionError("no temporary directory on a distinct filesystem")


def main(binary, case):
    with tempfile.TemporaryDirectory(prefix="flea-forced-", dir=local_tmp()) as directory:
        root = marked(directory)
        with tempfile.TemporaryDirectory(prefix="flea-forced-", dir="/dev/shm") as shm:
            shared = marked(shm)
            CASES[case](Fixture(binary, root), shared)
            leftover = [p for parent in (root, shared) for p in parent.rglob(".flea-private-*")]
            assert not leftover, leftover
            records = list(root.rglob("copy-claims/claim-*"))
            assert not records, records
        assert not shared.exists()
    assert not root.exists()
    print(f"PASS {case}")


if __name__ == "__main__":
    main(*sys.argv[1:])
