"""Check the shipping backend's live listing and standing search protocol."""
import ctypes
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import time


TIMEOUT_SECONDS = 8
IN_ACCESS = 0x00000001
IN_OPEN = 0x00000020
INOTIFY_READ_BYTES = 4096


def watch_file_reads(path):
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
    assert fd >= 0, os.strerror(ctypes.get_errno())
    events = os.fdopen(fd, "rb", buffering=0)
    if libc.inotify_add_watch(fd, os.fsencode(path), IN_OPEN | IN_ACCESS) < 0:
        error = ctypes.get_errno()
        events.close()
        raise OSError(error, os.strerror(error), path)
    return events


def run(sandbox):
    folder = sandbox / "folder"
    folder.mkdir()
    (folder / "sub").mkdir()
    (folder / "sub" / "desktop.ini").touch()
    (folder / "desktop.ini").touch()
    (folder / "Thumbs.db").touch()
    hidden = folder / ".hidden"
    env = dict(os.environ)
    for key in ("CACHE", "CONFIG", "DATA", "STATE", "RUNTIME"):
        path = sandbox / key.lower()
        path.mkdir(mode=0o700)
        env["XDG_RUNTIME_DIR" if key == "RUNTIME" else f"XDG_{key}_HOME"] = str(path)

    with subprocess.Popen([sys.argv[1], "--backend"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, env=env) as backend:
        lines = queue.Queue()

        def collect():
            for line in backend.stdout:
                lines.put(json.loads(line))
            lines.put(None)

        threading.Thread(target=collect, daemon=True).start()

        def send(**request):
            backend.stdin.write(json.dumps(request) + "\n")
            backend.stdin.flush()

        # Sample input: a {"t":"changed","path":"/tmp/fixture/folder"} line satisfies "changed".
        def receive(kind, accept=lambda _: True):
            deadline = time.monotonic() + TIMEOUT_SECONDS
            while True:
                line = lines.get(timeout=max(0.001, deadline - time.monotonic()))
                assert line is not None and line.get("t") != "error", line
                if line["t"] == kind and accept(line):
                    return line
                assert time.monotonic() < deadline, (kind, line)

        def listing(expected, show_hidden=False):
            send(c="list", path=str(folder), hidden=show_hidden, first=10)
            receive("listed")
            reply = receive("rows")
            assert {row["n"] for row in reply["rows"]} == expected, reply

        def search(expected, generation=41):
            receive("searched", lambda line: not line["walking"] and line["gen"] == generation
                    and not line["partial"] and line["n"] == expected)

        def drain_events():
            while True:
                try:
                    line = lines.get_nowait()
                except queue.Empty:
                    return
                assert line is not None and line.get("t") != "error", line

        def write_hidden(path, rules):
            drain_events()
            pending = sandbox / ".hidden-pending"
            pending.write_text(rules)
            pending.replace(path)

        def clear_hidden(path):
            drain_events()
            assert path.is_absolute() and path.is_relative_to(sandbox)
            assert (sandbox / ".flea-test-sandbox").is_file()
            path.unlink()

        def changed():
            receive("changed", lambda line: line["path"] == str(folder))

        try:
            if sys.argv[2] == "listing":
                listing({"desktop.ini", "Thumbs.db", "sub"})
                write_hidden(hidden, "desktop.ini\nThumbs.db\n")
                changed()
                listing({"sub"})
                listing({".hidden", "desktop.ini", "Thumbs.db", "sub"}, show_hidden=True)
                write_hidden(hidden, "Thumbs.db\n")
                changed()
                listing({"desktop.ini", "sub"})
                clear_hidden(hidden)
                changed()
                listing({"desktop.ini", "Thumbs.db", "sub"})

            elif sys.argv[2] == "search":
                send(c="searchopen", path=str(folder), folder=str(folder), hidden=False)
                send(c="searchquery", query="desktop.ini", gen=41, count=10, sizes=0)
                search(2)
                nested_hidden = folder / "sub" / ".hidden"
                write_hidden(nested_hidden, "desktop.ini\n")
                search(1)
                send(c="paths", rows=[0])
                reply = receive("paths")
                assert reply["paths"] == [str(folder / "desktop.ini")], reply
                clear_hidden(nested_hidden)
                search(2)
                write_hidden(hidden, "desktop.ini\nsub\n")
                search(0)
                drain_events()
                # Write in place to exercise IN_CLOSE_WRITE.
                hidden.write_text("desktop.ini\n")
                search(1)
                clear_hidden(hidden)
                search(2)
                send(c="searchclose")
                write_hidden(hidden, "desktop.ini\nsub\n")
                send(c="searchopen", path=str(folder), folder=str(folder), hidden=False)
                send(c="searchquery", query="desktop.ini", gen=42, count=10, sizes=0)
                search(0, generation=42)
            elif sys.argv[2] == "search-toggle":
                hidden.write_text("desktop.ini\nsub\n")
                with watch_file_reads(hidden) as reads:
                    for gen, show_hidden in enumerate((True, False, True), start=41):
                        send(c="searchopen", path=str(folder), folder=str(folder), hidden=show_hidden)
                        send(c="searchquery", query="desktop.ini", gen=gen, count=10, sizes=0)
                        search(2 if show_hidden else 0, generation=gen)
                        events = reads.read(INOTIFY_READ_BYTES)
                        assert events, "search did not read .hidden"
                        if show_hidden:
                            send(c="window", start=0, count=10, gen=gen)
                            reply = receive("rows")
                            hidden_by_name = {
                                row["n"]: row.get("h") for row in reply["rows"]
                            }
                            assert hidden_by_name == {
                                "desktop.ini": True,
                                "sub/desktop.ini": None,
                            }, reply
                            assert reads.read(INOTIFY_READ_BYTES) is None, "window re-read .hidden"
                    incoming = sandbox / "incoming"
                    incoming.mkdir()
                    (incoming / "desktop.ini").touch()
                    incoming.rename(folder / "incoming")
                    search(3, generation=43)
                    assert reads.read(INOTIFY_READ_BYTES), "parent refresh did not re-read .hidden"
                    send(c="window", start=0, count=10, gen=43)
                    reply = receive("rows")
                    hidden_by_name = {
                        row["n"]: row.get("h") for row in reply["rows"]
                    }
                    assert hidden_by_name == {
                        "desktop.ini": True,
                        "sub/desktop.ini": None,
                        "incoming/desktop.ini": None,
                    }, reply
                    assert reads.read(INOTIFY_READ_BYTES) is None, "window re-read .hidden"
                    (folder / "incoming" / "desktop.ini").unlink()
                    search(2, generation=43)
                    assert reads.read(INOTIFY_READ_BYTES) is None, "child refresh re-read parent .hidden"
            else:
                raise AssertionError(f"unknown mode {sys.argv[2]}")
            send(c="quit")
            assert backend.wait(timeout=TIMEOUT_SECONDS) == 0
        finally:
            if backend.poll() is None:
                backend.kill()


with tempfile.TemporaryDirectory(prefix="flea-dot-hidden-", dir="/tmp") as name:
    root = Path(name)
    (root / ".flea-test-sandbox").touch()
    run(root)
