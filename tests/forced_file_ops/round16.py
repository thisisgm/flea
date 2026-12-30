"""Prove that GIO, failed tree cleanup and list claims preserve ownership."""
import errno
import os
from pathlib import Path
import time

from ownership import landing
from round15 import assert_cleanup_faults, unreadable
from transfers import DATA, tree


GIO = """#!/usr/bin/python3
import os
from pathlib import Path
import sys
import time

command = sys.argv[1]
src = Path(sys.argv[sys.argv.index("--") + 1])
data = src.read_bytes()
if command == "copy":
    part = Path(sys.argv[-1])
    part.write_bytes(data)
else:
    assert command == "cat" and len(sys.argv) == 4, sys.argv
    part, = Path(os.environ["GIO_TEST_DEST"]).glob(".flea-part-*/part")
    sys.stdout.buffer.write(data)
    sys.stdout.buffer.flush()
    for _ in range(1000):
        if part.stat().st_size == len(data):
            break
        time.sleep(.005)
    else:
        raise AssertionError("Flea did not write the stream")
assert part.read_bytes() == data
mode = os.environ["GIO_TEST_CHANGE"]
before = part.stat()
if mode == "unwatched":
    part.rename(part.resolve().parent.parent / "original")
part.write_bytes(b"r" * len(data) if mode != "short" else b"theirs")
os.chmod(part, 0o640)
os.utime(part, (946684800, 946684800))
after = part.stat()
assert (before.st_ino == after.st_ino) == (mode != "unwatched")
Path(os.environ["GIO_TEST_REPORT"]).write_text(f"{part.resolve()}\\n{command} {mode}\\n")
"""


def gvfs_fixture(fixture, other):
    src = Path(fixture.env["XDG_RUNTIME_DIR"]) / "gvfs/smb-share:server=test,share=test/file"
    src.parent.mkdir(parents=True)
    src.write_bytes(b"s" * (128 * 1024))
    dest = landing(other, "downloads")
    helpers = landing(fixture.root, "bin")
    helper = helpers / "gio"
    helper.write_text(GIO)
    helper.chmod(0o700)
    report = fixture.root / "gio-report"
    fixture.env.update(PATH=f"{helpers}:{fixture.env['PATH']}", GIO_TEST_DEST=str(dest),
                       GIO_TEST_REPORT=str(report), LD_PRELOAD=str(fixture.shim))
    return src, dest, report


def rewrite(fixture, other, mode):
    src, dest, report = gvfs_fixture(fixture, other)
    fixture.env["GIO_TEST_CHANGE"] = mode
    if mode == "unwatched":
        fixture.env["FLEA_FAULT_GIO_REMOTE_EVENTS"] = "1"
    with fixture.backend() as wire:
        wire.transfer("move", src, dest)
        done, seen = wire.until("transferdone")
    name, fired = report.read_text().splitlines()
    assert fired in (f"cat {mode}", f"copy {mode}"), fired
    if fired == "copy unwatched":
        assert "simulated remote watch: only creation delivered" in (fixture.root / "backend.stderr").read_text()
    part = Path(name)
    expected = b"theirs" if mode == "short" else b"r" * (128 * 1024)
    print(f"{fired}: source={src.exists()} partial={part.exists()} reply={done}", flush=True)
    assert src.exists() and src.read_bytes() == b"s" * (128 * 1024), seen
    assert part.is_file() and part.read_bytes() == expected, seen
    meta = part.stat()
    assert meta.st_mode & 0o777 == 0o640 and meta.st_mtime == 946684800, meta
    assert not (dest / src.name).exists() and not done["ok"], seen


def r16_gio_same_inode_equal(fixture, other):
    rewrite(fixture, other, "equal")


def r16_gio_same_inode_short(fixture, other):
    rewrite(fixture, other, "short")


def r16_gio_unwatched_replacement(fixture, other):
    rewrite(fixture, other, "unwatched")


def r16_gio_stage_open_reports_path(fixture, other):
    src, dest, report = gvfs_fixture(fixture, other)
    with fixture.backend("gio-stage-open", f"{dest}/", errno.EMFILE) as wire:
        wire.transfer("copy", src, dest)
        done, seen = wire.until("transferdone")
    stage, = dest.glob(".flea-part-*")
    assert not report.exists() and not done["ok"] and not list(stage.iterdir()), seen
    assert any(str(stage) in row.get("err", "") for row in seen), seen


def r16_failed_root_claim_checks_child_mode(fixture, other):
    src = landing(other, "source")
    src.chmod(0o775)
    (src / "file").write_bytes(DATA)
    dest = landing(fixture.root, "dest")
    dest.chmod(0o755)
    aside = fixture.root / "claimed-original"
    fixture.env.update(FLEA_FAULT_CLAIM_MKDIR=str(errno.ENOSPC),
                       FLEA_FAULT_SWAP_LEAF="file", FLEA_FAULT_SWAP_ASIDE=str(aside))
    with fixture.backend("rename", dest / src.name, errno.EIO, before=lambda: os.umask(0o002)) as wire:
        wire.transfer("copy", src, dest)
        done, seen = wire.until("transferdone")
    assert_cleanup_faults(fixture, CLAIM_MKDIR=errno.ENOSPC)
    stages = list(dest.glob(".flea-part-*"))
    print(f"failed root claim: attempted unlink={aside.exists()} stage={stages} reply={done}", flush=True)
    assert not done["ok"] and not (dest / src.name).exists(), seen
    assert not aside.exists() and len(stages) == 1, seen
    stage, = stages
    assert stage.stat().st_mode & 0o777 == 0o775 and (stage / "file").read_bytes() == DATA
    assert any("cleanup failed" in row.get("err", "") for row in seen), seen


def r16_torn_child_keeps_recovery_path(fixture, other):
    src = landing(other, "folder")
    (src / "file").write_bytes(DATA)
    dest = landing(fixture.root, "dest")
    dest.chmod(0o700)
    fixture.env.update(FLEA_FAULT_CLAIM_UNLINK=str(errno.EIO), FLEA_FAULT_CLAIM_RETURN=str(errno.EIO),
                       FLEA_FAULT_ONCE="1", FLEA_FAULT_CANCEL_AFTER_STOP="1")
    with fixture.backend("write", f"{dest}/", "resume") as wire:
        wire.transfer("copy", src, dest)
        wire.wait_stopped()
        (src / "file").write_bytes(b"changed")
        wire.resume()
        done, seen = wire.until("transferdone")
    assert_cleanup_faults(fixture, CLAIM_UNLINK=errno.EIO, CLAIM_RETURN=errno.EIO)
    claim, = (Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims").glob("claim-*")
    actual, = dest.glob("*/.flea-private-*/file")
    print(f"retained child: {actual} reply={done}", flush=True)
    assert not done["ok"] and not (dest / src.name).exists(), seen
    assert claim.exists() and actual.read_bytes() == DATA
    assert any(str(actual) in row.get("err", "") for row in seen), seen
    del fixture.env["FLEA_FAULT_CLAIM_UNLINK"], fixture.env["FLEA_FAULT_CLAIM_RETURN"]
    with fixture.backend() as wire:
        reply = wire.undo()
    assert "restored an item" in reply["msg"], reply
    assert actual.parent.parent.joinpath("file").read_bytes() == DATA
    assert not actual.exists() and not claim.exists()


def r16_missing_list_directory(fixture, other):
    unreadable(fixture, other, "missing-folder", checkpoints=(False,))


def r16_missing_list_directory_with_prefix(fixture, other):
    unreadable(fixture, other, "missing-folder", checkpoints=(True,))


def r16_list_file_is_directory(fixture, other):
    unreadable(fixture, other, "list-directory", checkpoints=(False,))


def r16_folder_manifest_hold(fixture, other):
    src = landing(other, "folder")
    (src / "file").write_bytes(DATA)
    dest = landing(fixture.root, "dest")
    with fixture.backend() as wire:
        wire.transfer("copy", src, dest)
        wire.transfer_result(src.name)
    history = Path(fixture.env["FLEA_UNDO_DIR"])
    record, = (history / "undo-lists").glob("tree-*")
    ready, release = fixture.root / "after-pop", fixture.root / "release"
    fixture.env.update(FLEA_FAULT_TREE_READY=str(ready), FLEA_FAULT_RELEASE=str(release))
    with fixture.backend("hold-lists", record.parent, errno.EIO) as first:
        first.send(c="undo")
        for _ in range(1000):
            if ready.exists() or first.queued_replies():
                break
            time.sleep(.005)
        else:
            raise AssertionError("first backend neither answered nor opened the manifest")
        try:
            with fixture.backend(stderr_name="second.stderr") as second:
                reply = second.request("error redostarted", c="redo")
                assert reply["t"] == "error" and "nothing to redo" in reply["msg"], reply
            retained = record.exists()
        finally:
            release.touch()
        reply, _ = first.until("error", "undone")
        print(f"manifest lock: attempted open={ready.exists()} retained={retained} reply={reply}", flush=True)
        assert retained and not ready.exists() and (dest / src.name).is_dir(), reply
    with fixture.backend() as wire:
        assert wire.undo()["t"] == "undone"
    assert tree(dest) == {}


CASES = (
    r16_gio_same_inode_equal, r16_gio_same_inode_short, r16_gio_unwatched_replacement,
    r16_gio_stage_open_reports_path, r16_failed_root_claim_checks_child_mode,
    r16_torn_child_keeps_recovery_path, r16_missing_list_directory,
    r16_missing_list_directory_with_prefix, r16_list_file_is_directory, r16_folder_manifest_hold,
)
