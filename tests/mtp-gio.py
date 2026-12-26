"""Exercise native MTP dispatch and collision handling through --backend."""
import json
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import threading
import time


FAKE = r"""
import json
import os
from pathlib import Path
import sys
import time
from urllib.parse import unquote

root = Path(os.environ["XDG_RUNTIME_DIR"])
args = sys.argv[1:]
with (root / "gio-argv").open("a") as log:
    log.write(json.dumps(args) + "\n")
assert args[0] == "copy" and args[-3] == "--", args
source = Path(args[-2])
assert args[-1].startswith("mtp://Phone%25%23/"), args
relative = unquote(args[-1].removeprefix("mtp://Phone%25%23/"))
mount = root / "gvfs/mtp:host=Phone%25%23"
target = mount / relative
assert target.is_relative_to(mount) and ".." not in target.relative_to(mount).parts
assert target.name != "oversized", "free-space refusal must happen before gio starts"
if target.parent.name == "partial-tree" and any(target.parent.iterdir()):
    with target.open("xb") as out:
        out.write(b"external")
    print("simulated MTP failure after a sibling landed", file=sys.stderr)
    sys.exit(1)
if target.name == "failure":
    if not target.exists():
        with target.open("xb") as out:
            out.write(b"part")
    print("simulated MTP failure", file=sys.stderr)
    sys.exit(1)
if target.name in ("cancel", "late-cancel", "late-failure"):
    if target.name == "cancel":
        with target.open("xb") as out:
            out.write(b"part")
    ready = root / "gio-pid-ready"
    ready.write_text(str(os.getpid()))
    ready.rename(root / "gio-pid")
    if target.name == "late-failure":
        deadline = time.monotonic() + 5
        while not target.exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        assert target.read_bytes() == b"external"
        print("simulated MTP failure after late collision", file=sys.stderr)
        sys.exit(1)
    time.sleep(30)
    sys.exit(2)
if target.name == "late-collision":
    with target.open("xb") as out:
        out.write(b"external")
if target.exists():
    assert "--interactive" in args and not sys.stdin.read(), args
    print("gio: overwrite target?", end="")
    sys.exit(0)

def swap_parent():
    target.parent.rename(target.parent.with_name(target.parent.name + "-held"))
    target.parent.mkdir()


if target.parent.name == "swap-before-open":
    swap_parent()
with target.open("xb") as out:
    if target.name == "rewritten":
        with source.open("r+b", buffering=0) as original:
            before = os.fstat(original.fileno())
            prefix = original.read(3)
            original.seek(0)
            original.write(b"edited")
            os.utime(original.fileno(), ns=(before.st_atime_ns, before.st_mtime_ns ^ 1))
            original.seek(len(prefix))
            out.write(prefix + original.read())
    else:
        out.write(source.read_bytes())
if target.parent.name == "swap-after-write":
    swap_parent()
"""


def run(binary, root, runtime, case):
    storage = runtime / "gvfs/mtp:host=Phone%25%23/5: SD Card install"
    storage.mkdir(parents=True)
    local = root / "local"
    local.mkdir()
    fake = root / "gio"
    fake.write_text(f"#!{sys.executable}\n{FAKE}")
    fake.chmod(0o700)
    env = dict(os.environ, HOME=str(root), XDG_RUNTIME_DIR=str(runtime), PATH=str(root))
    for key in ("XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"):
        env[key] = str((runtime if key == "XDG_DATA_HOME" else root) / key)
    env.pop("FLEA_UNDO_DIR", None)
    process = subprocess.Popen([binary, "--backend"], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, text=True, env=env)
    replies = queue.Queue()

    def read():
        for line in process.stdout:
            replies.put(json.loads(line))

    threading.Thread(target=read, daemon=True).start()

    def send(**request):
        process.stdin.write(json.dumps(request) + "\n")
        process.stdin.flush()

    def until(*endings):
        batch = []
        deadline = time.monotonic() + 10
        while True:
            reply = replies.get(timeout=max(0.001, deadline - time.monotonic()))
            batch.append(reply)
            if reply["t"] in endings:
                return batch
            assert reply["t"] != "error", reply

    def transfer(src, dest=storage, op="copy", **policy):
        send(c="transfer", op=op, paths=[str(src)], dest=str(dest), **policy)
        return until("transferdone")

    def file(name, contents="source"):
        source = root / name
        source.write_text(contents)
        return source

    def calls():
        log = runtime / "gio-argv"
        assert log.is_file(), "MTP copy bypassed gio and wrote through the POSIX path"
        return [json.loads(line) for line in log.read_text().splitlines()]

    def start_paused_transfer(source, op):
        send(c="transfer", op=op, paths=[str(source)], dest=str(storage))
        started = until("transferstarted")[-1]
        pid_file = runtime / "gio-pid"
        deadline = time.monotonic() + 5
        while not pid_file.exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        assert pid_file.exists(), "gio never reached the pause"
        pid = int(pid_file.read_text())
        assert pid_file.is_absolute() and (runtime / ".flea-test-sandbox").is_file()
        pid_file.unlink()
        return started["id"], pid

    def cancel_transfer(source, op, target, *, late=False):
        job, pid = start_paused_transfer(source, op)
        if late:
            with target.open("xb") as out:
                out.write(b"external")
        send(c="transfercancel", id=job)
        done = until("transferdone")
        summary = done[-1]
        assert summary["cancelled"], done
        assert (summary["ok"], summary["failed"], summary["skipped"]) == (0, 0, 1), done
        assert summary["retryPaths"] == [], done
        assert_leftover(done, "cancelled", target)
        assert not Path(f"/proc/{pid}").exists(), "cancel left gio running"

    def assert_no_undo(kept):
        send(c="undo")
        reply = until("undone", "error")[-1]
        assert reply["t"] == "error" and reply["msg"] == "there is nothing to undo", (
            kept.name, reply, kept.exists())

    def assert_leftover(done, message, target):
        items = [reply.get("err", "") for reply in done if reply["t"] == "transferitem"]
        notice = f'An incomplete copy may remain on the destination device for "{target}".'
        assert any(message in error and notice in error for error in items), (done[-1], items)

    def rewrite_source(op):
        dest = storage / f"rewrite-{op}"
        dest.mkdir()
        rewritten = file("rewritten")
        before = rewritten.stat()
        done = transfer(rewritten, dest=dest, op=op)
        target = dest / rewritten.name
        assert target.read_bytes() == b"souted"
        assert done[-1]["failed"] == 1, done
        assert_leftover(done, "the source file changed during copy", target)
        after = rewritten.stat()
        assert (before.st_ino, before.st_size) == (after.st_ino, after.st_size)
        assert before.st_mtime_ns ^ after.st_mtime_ns == 1
        assert rewritten.read_bytes() == b"edited"
        assert not any(reply.get("bytes") == 6 for reply in done), done
        assert_no_undo(target)

    def late_cancel(tree=False):
        if tree:
            source = root / "cancel-tree"
            source.mkdir()
            leaf = source / "late-cancel"
            target = storage / source.name / leaf.name
        else:
            leaf = source = root / "late-cancel"
            target = storage / leaf.name
        leaf.write_text("source")
        cancel_transfer(source, "move", target, late=True)
        assert leaf.read_text() == "source"
        assert target.exists(), f"cancel removed the concurrent file in {target.parent.name}"
        assert target.read_bytes() == b"external"
        assert_no_undo(target)

    def late_failure():
        source = file("late-failure")
        target = storage / source.name
        start_paused_transfer(source, "move")
        staging = target.with_suffix(".ready")
        staging.write_bytes(b"external")
        os.replace(staging, target)
        done = until("transferdone")
        assert done[-1]["failed"] == 1 and source.read_text() == "source", done
        assert_leftover(done, "simulated MTP failure after late collision", target)
        assert_no_undo(target)
        assert target.read_bytes() == b"external"

    def swapped_parent(timing):
        source = root / timing
        source.mkdir()
        (source / "leaf").write_text("source")
        done = transfer(source, op="move")
        named = storage / timing / "leaf"
        held = storage / (timing + "-held") / "leaf"
        written, empty = (named, held) if timing == "swap-before-open" else (held, named)
        assert written.read_bytes() == b"source" and not empty.exists(), (timing, written, empty)
        assert done[-1]["failed"] == 1, done
        items = [reply.get("err", "") for reply in done if reply["t"] == "transferitem"]
        notice = ("the destination folder moved during the copy. "
                  "An incomplete copy may remain in the destination folder or the moved folder.")
        assert items == [notice], (timing, items)
        assert (source / "leaf").read_text() == "source"
        assert_no_undo(written)

    def keep_partials():
        failed = file("failure")
        partial = storage / failed.name
        done = transfer(failed, op="move")
        assert done[-1]["failed"] == 1 and failed.read_text() == "source", done
        assert_leftover(done, "simulated MTP failure", partial)
        assert_no_undo(partial)
        assert partial.read_bytes() == b"part"

        partial.write_text("existing")
        done = transfer(failed)
        assert done[-1]["failed"] == 1, done
        assert_leftover(done, "simulated MTP failure", partial)
        assert_no_undo(partial)
        assert partial.read_text() == "existing"

        cancel = file("cancel")
        partial = storage / cancel.name
        cancel_transfer(cancel, "move", partial)
        assert cancel.read_text() == "source"
        assert partial.read_bytes() == b"part"
        assert_no_undo(partial)

    def partial_tree():
        source = root / "partial-tree"
        source.mkdir()
        (source / "a").write_bytes(b"one")
        (source / "b").write_bytes(b"two")
        before = len(calls()) if (runtime / "gio-argv").exists() else 0
        done = transfer(source)
        assert done[-1]["failed"] == 1, done
        first, second = (args[-1].rsplit("/", 1)[-1] for args in calls()[before:])
        landed, failed = (storage / source.name / name for name in (first, second))
        assert_leftover(done, "simulated MTP failure after a sibling landed", failed)
        assert_no_undo(failed)
        assert landed.read_bytes() == (source / first).read_bytes()
        assert failed.read_bytes() == b"external"

    regressions = {
        "rewrite-copy-source": lambda: rewrite_source("copy"),
        "rewrite-move-source": lambda: rewrite_source("move"),
        "late-cancel": late_cancel,
        "late-failure": late_failure,
        "tree-cancel": lambda: late_cancel(tree=True),
        "swap-before-open": lambda: swapped_parent("swap-before-open"),
        "swap-after-write": lambda: swapped_parent("swap-after-write"),
        "keep-partials": keep_partials,
        "partial-tree": partial_tree,
    }

    try:
        for name in ([case] if case else regressions):
            regressions[name]()
            print(f"{name}: PASS")
        if case:
            send(c="quit")
            assert process.wait(timeout=10) == 0
            return

        previous = len(calls())
        name = "-a #?%\u00e9.txt"
        source = file(name)
        done = transfer(source)
        assert done[-1]["ok"] == 1, done
        assert (storage / name).read_text() == "source"
        args, = calls()[previous:]
        assert args[:-2] == ["copy", "--no-target-directory", "--interactive", "--"], args
        assert re.fullmatch(r"/proc/\d+/fd/\d+", args[-2]), args
        uri = "mtp://Phone%25%23/5%3A%20SD%20Card%20install/-a%20%23%3F%25%C3%A9"
        assert args[-1] == uri + ".txt", args
        assert any(r.get("bytes") == 6 for r in done), done

        done = transfer(source, op="move")
        assert done[-1]["failed"] == 1 and source.read_text() == "source", done
        assert (storage / name).read_text() == "source", done

        send(c="collisions", id=41, paths=[str(source)], dest=str(storage))
        until("collisions")
        done = transfer(source, collide="skip", collideId=41)
        assert done[-1]["skipped"] == 1 and len(calls()) == previous + 2, done
        send(c="collisions", id=42, paths=[str(source)], dest=str(storage))
        until("collisions")
        done = transfer(source, collide="keep", collideId=42)
        assert done[-1]["ok"] == 1 and (storage / (name[:-4] + " copy.txt")).is_file(), done
        assert calls()[-1][-1] == uri + "%20copy.txt"

        source.write_text("replacement")
        send(c="collisions", id=43, paths=[str(source)], dest=str(storage))
        until("collisions")
        done = transfer(source, collide="replace", collideId=43)
        assert done[-1]["ok"] == 1 and (storage / name).read_text() == "replacement", done
        trashed, = (runtime / "XDG_DATA_HOME/Trash/files").iterdir()
        assert trashed.read_text() == "source", done
        assert calls()[-1][-1] == uri + ".txt", done
        source.write_text("source")

        moved = file("successful-move")
        done = transfer(moved, op="move")
        assert done[-1]["ok"] == 1 and not moved.exists(), done
        assert (storage / moved.name).read_text() == "source"

        late = file("late-collision")
        done = transfer(late, op="move")
        assert done[-1]["failed"] == 1 and late.read_text() == "source", done
        send(c="undo")
        until("undone")
        assert (storage / late.name).read_bytes() == b"external"

        tree = root / "tree"
        (tree / "sub/empty").mkdir(parents=True)
        leaf = tree / "sub/leaf"
        leaf.write_text("nested")
        done = transfer(tree)
        assert done[-1]["ok"] == 1 and tree.is_dir(), done
        assert (storage / "tree/sub/empty").is_dir()
        assert (storage / "tree/sub/leaf").read_text() == "nested"
        another = storage / "another"
        another.mkdir()
        done = transfer(tree, dest=another, op="move")
        assert done[-1]["ok"] == 1 and not tree.exists(), done
        assert (another / "tree/sub/empty").is_dir()
        assert (another / "tree/sub/leaf").read_text() == "nested"
        assert calls()[-1][-1].endswith("/another/tree/sub/leaf")

        before = len(calls())
        link = root / "link"
        link.symlink_to(source)
        done = transfer(link)
        assert done[-1]["ok"] == 1 and (storage / link.name).is_symlink(), done
        assert len(calls()) == before, "a symlink was sent to gio"
        done = transfer(source, dest=local)
        assert done[-1]["ok"] == 1 and (local / name).read_text() == "source", done
        assert len(calls()) == before, "local copy invoked gio"
        # Fake GVFS paths sit on tmpfs, so the FUSE alias fallback needs a real FUSE mount.
        other_phone = runtime / "gvfs/mtp:host=Other/Storage"
        other_phone.mkdir(parents=True)
        phone_file = other_phone / "phone-file"
        phone_file.write_text("from another phone")
        done = transfer(phone_file)
        assert len(calls()) == before, "phone-to-phone copy invoked gio"
        assert done[-1]["ok"] == 1, done
        assert (storage / phone_file.name).read_text() == "from another phone"

        oversized = file("oversized")
        room = os.statvfs(storage)
        with oversized.open("r+b") as out:
            out.truncate(room.f_blocks * room.f_frsize + 1)
        done = transfer(oversized)
        assert len(calls()) == before, "oversized upload invoked gio"
        assert done[-1]["failed"] == 1 and not (storage / oversized.name).exists(), done
        assert any("the drive has" in reply.get("err", "") for reply in done), done

        fake.rename(root / "parked")
        missing = transfer(file("missing-gio"))
        assert missing[-1]["failed"] == 1, missing
        assert any("could not start gio" in reply.get("err", "") for reply in missing), missing
        send(c="quit")
        assert process.wait(timeout=10) == 0
        print("MTP dispatch, no-clobber, move, tree, phone-to-phone, free space: PASS")
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=10)


def sandbox(parent):
    root = Path(subprocess.check_output(["mktemp", "-d", str(parent / "flea-test-mtp.XXXXXXXX")],
                                        text=True).strip())
    (root / ".flea-test-sandbox").touch()
    return root


def cleanup(root, parent):
    assert str(root) and root.is_absolute() and root.parent == parent
    assert root.name.startswith("flea-test-mtp.") and (root / ".flea-test-sandbox").is_file()
    shutil.rmtree(root)


parent = Path("/tmp").resolve()
root = sandbox(parent)
try:
    mount_parent = Path("/dev/shm").resolve()
    runtime = sandbox(mount_parent)
    try:
        assert root.stat().st_dev != runtime.stat().st_dev, "move fixture needs a second filesystem"
        run(sys.argv[1], root, runtime, sys.argv[2] if len(sys.argv) > 2 else None)
    finally:
        cleanup(runtime, mount_parent)
finally:
    cleanup(root, parent)
