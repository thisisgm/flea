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
if target.name == "failure":
    if not target.exists():
        with target.open("xb") as out:
            out.write(b"part")
    print("simulated MTP failure", file=sys.stderr)
    sys.exit(1)
if target.name == "cancel":
    with target.open("xb") as out:
        out.write(b"part")
    ready = root / "gio-pid-ready"
    ready.write_text(str(os.getpid()))
    ready.rename(root / "gio-pid")
    time.sleep(30)
    sys.exit(2)
if target.name == "late-collision":
    with target.open("xb") as out:
        out.write(b"external")
if target.exists():
    assert "--interactive" in args and not sys.stdin.read(), args
    print("gio: overwrite target?", end="")
    sys.exit(0)
with target.open("xb") as out:
    out.write(source.read_bytes())
if target.parent.name == "moving-tree":
    held = target.parent.with_name("moved-tree")
    if not held.exists():
        target.parent.rename(held)
        target.parent.mkdir()
"""


def run(binary, root, runtime):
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
            assert reply["t"] != "error", reply
            batch.append(reply)
            if reply["t"] in endings:
                return batch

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

    def cancel_transfer(source, op):
        send(c="transfer", op=op, paths=[str(source)], dest=str(storage))
        started = until("transferstarted")[-1]
        pid_file = runtime / "gio-pid"
        deadline = time.monotonic() + 5
        while not pid_file.exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        pid = int(pid_file.read_text())
        send(c="transfercancel", id=started["id"])
        done = until("transferdone")
        assert done[-1]["cancelled"] and done[-1]["ok"] == 0, done
        assert not Path(f"/proc/{pid}").exists(), "cancel left gio running"
        assert pid_file.is_absolute() and (runtime / ".flea-test-sandbox").is_file()
        pid_file.unlink()

    try:
        name = "-a #?%\u00e9.txt"
        source = file(name)
        done = transfer(source)
        assert done[-1]["ok"] == 1, done
        assert (storage / name).read_text() == "source"
        args, = calls()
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
        assert done[-1]["skipped"] == 1 and len(calls()) == 2, done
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
        assert (runtime / "XDG_DATA_HOME/Trash/files" / name).read_text() == "source", done
        assert calls()[-1][-1] == uri + ".txt", done
        source.write_text("source")

        moved = file("successful-move")
        done = transfer(moved, op="move")
        assert done[-1]["ok"] == 1 and not moved.exists(), done
        assert (storage / moved.name).read_text() == "source"

        failed = file("failure")
        done = transfer(failed, op="move")
        assert done[-1]["failed"] == 1 and failed.read_text() == "source", done
        assert any("simulated MTP failure" in reply.get("err", "") for reply in done), done
        partial = storage / failed.name
        assert partial.read_bytes() == b"part"
        send(c="undo")
        undone = until("undone")[-1]
        assert undone["ok"] and not partial.exists(), ("failed MTP partial was not journaled", undone)
        assert failed.read_text() == "source"

        partial.write_text("existing")
        done = transfer(failed)
        assert done[-1]["failed"] == 1, done
        assert any("simulated MTP failure" in reply.get("err", "") for reply in done), done
        send(c="undo")
        until("undone")
        assert partial.read_text() == "existing"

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

        changing = root / "moving-tree"
        changing.mkdir()
        (changing / "first").write_text("one")
        (changing / "second").write_text("two")
        before = len(calls())
        done = transfer(changing)
        assert done[-1]["failed"] == 1, done
        assert any("the destination folder moved during the copy" in reply.get("err", "")
                   for reply in done), done
        assert len(calls()) == before + 1, "gio was called for the replacement folder"
        assert len(list((storage / "moved-tree").iterdir())) == 1
        assert not list((storage / changing.name).iterdir()), "copy wrote into the replacement folder"

        cancel = file("cancel")
        cancel_transfer(cancel, "move")
        assert cancel.read_text() == "source"
        assert not (storage / cancel.name).exists(), "cancel left a partial MTP file"

        cancel_tree = root / "cancel-tree"
        cancel_tree.mkdir()
        (cancel_tree / "cancel").write_text("nested")
        cancel_transfer(cancel_tree, "copy")
        assert (cancel_tree / "cancel").read_text() == "nested"
        assert not (storage / cancel_tree.name).exists(), "cancel left its partial directory"

        before = len(calls())
        link = root / "link"
        link.symlink_to(source)
        done = transfer(link)
        assert done[-1]["ok"] == 1 and (storage / link.name).is_symlink(), done
        assert len(calls()) == before, "a symlink was sent to gio"
        done = transfer(source, dest=local)
        assert done[-1]["ok"] == 1 and (local / name).read_text() == "source", done
        assert len(calls()) == before, "local copy invoked gio"
        # The alias fallback checks statfs for FUSE as well as the device id. These fake
        # GVFS paths live on tmpfs, so only a real FUSE mount can exercise that fallback.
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
        print("MTP dispatch, no-clobber, partial undo, cancel cleanup, moved folder, phone-to-phone, free space: PASS")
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
        run(sys.argv[1], root, runtime)
    finally:
        cleanup(runtime, mount_parent)
finally:
    cleanup(root, parent)
