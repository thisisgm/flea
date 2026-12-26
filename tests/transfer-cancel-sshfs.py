#!/usr/bin/env python3
"""Exercise transfer cancellation against a private, stopped SSHFS server."""
import argparse
import json
import os
from pathlib import Path
import queue
import shlex
import signal
import subprocess
import tempfile
import threading
import time


class Backend:
    def __init__(self, binary, root):
        env = dict(os.environ, XDG_DATA_HOME=str(root / "xdg-data"),
                   XDG_STATE_HOME=str(root / "xdg-state"), XDG_CONFIG_HOME=str(root / "xdg-config"),
                   XDG_CACHE_HOME=str(root / "xdg-cache"))
        self.proc = subprocess.Popen([binary, "--backend"], env=env, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, text=True)
        self.messages = queue.Queue()
        self.seen = []
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.proc.stdout:
            self.messages.put(json.loads(line))

    def send(self, **request):
        self.proc.stdin.write(json.dumps(request) + "\n")
        self.proc.stdin.flush()

    def wait(self, match, seconds):
        deadline = time.monotonic() + seconds
        while True:
            try:
                event = self.messages.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                return None
            self.seen.append(event)
            if match(event):
                return event

    def transfer(self, source, target, op="copy", **extra):
        self.send(**{"c": "transfer", "op": op, "paths": [str(source)], "dest": str(target), **extra})
        return self.wait(lambda m: m["t"] == "transferstarted", 2)["id"]

    def done(self, job, seconds):
        return self.wait(lambda m: m["t"] == "transferdone" and m["id"] == job, seconds)

    def running(self, job):
        def running(message):
            rows = message.get("jobs", []) if message["t"] == "jobs" else [message]
            return any(row.get("id") == job and row.get("state") == "running" for row in rows)
        assert self.wait(running, 2), f"job {job} did not start"

    def blocked(self):
        pids = [self.proc.pid]
        waiting = set()
        for pid in pids:
            for task in Path(f"/proc/{pid}/task").glob("*"):
                try:
                    pids.extend(map(int, (task / "children").read_text().split()))
                    if (task / "wchan").read_text().strip() == "request_wait_answer":
                        waiting.add((pid, int(task.name)))
                except (FileNotFoundError, ProcessLookupError):
                    pass
        return waiting

    def wait_blocked(self):
        deadline = time.monotonic() + 2
        while not (blocked := self.blocked()):
            assert time.monotonic() < deadline, "backend never blocked in FUSE"
            time.sleep(0.01)
        return blocked

    def threads(self):
        return len(list(Path(f"/proc/{self.proc.pid}/task").iterdir()))

    def close(self):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=2)


def repeat(backend, server, backing, mount, dest, healthy):
    """Try and cancel a dozen copies, and count every thread, whatever kernel function it waits in."""
    for number in range(12):
        (backing / f"item{number}").write_text("value")
    before, steady = backend.threads(), time.monotonic()
    while time.monotonic() - steady < 0.5:  # The backend may still be starting threads of its own.
        time.sleep(0.01)
        if (now := backend.threads()) != before:
            before, steady = now, time.monotonic()
    os.kill(server, signal.SIGSTOP)
    for number in range(12):
        job = backend.transfer(mount / f"item{number}", dest)
        backend.running(job)
        time.sleep(0.15)
        backend.send(c="jobs", op="cancel", id=job)
        ended = backend.done(job, 1)
        assert ended and ended["cancelled"], ended
        print(f"repeat: try {number + 1}, {backend.threads() - before} threads more than before", flush=True)
    time.sleep(0.5)
    left = backend.threads() - before
    assert 1 <= left <= 5, f"{left} threads wait for the silent server"
    follow = backend.transfer(healthy, dest)
    assert backend.done(follow, 1)["ok"] == 1
    os.kill(server, signal.SIGCONT)
    deadline = time.monotonic() + 2
    while backend.threads() > before:
        assert time.monotonic() < deadline, "threads stay after the server answered"
        time.sleep(0.01)
    assert sorted(item.name for item in dest.iterdir()) == ["healthy.txt"]
    job = backend.transfer(mount / "item3", dest)
    assert backend.done(job, 2)["ok"] == 1


def run(binary, root, case):
    backing, mount, local = [root / name for name in ("backing", "mount", "local")]
    for folder in (backing, mount, local):
        folder.mkdir()
    (backing / "data.txt").write_text("remote payload")
    if case == "silence":
        for name in ("second.txt", "third.txt"):
            (backing / name).write_text("remote payload")
    (local / "healthy.txt").write_text("local payload")
    dest = local / "dest"
    dest.mkdir()
    pidfile = root / "server.pid"
    wrapper = root / "server"
    wrapper.write_text("#!/bin/sh\nprintf '%s\\n' \"$$\" > " + shlex.quote(str(pidfile))
                       + "\nexec /usr/lib/openssh/sftp-server\n")
    wrapper.chmod(0o700)
    subprocess.run(["sshfs", "fixture:" + str(backing), str(mount), "-o",
                    f"ssh_command={wrapper},dir_cache=no,attr_timeout=0,entry_timeout=0,negative_timeout=0"],
                   check=True, timeout=10)
    server = int(pidfile.read_text())
    backend = None
    try:
        assert (mount / "data.txt").read_text() == "remote payload"
        backend = Backend(binary, root)
        backend.send(c="list", path=str(local), first=20)
        assert backend.wait(lambda m: m["t"] == "rows", 2)
        if case in ("menu", "trash-menu"):
            backend.send(c="menuaction", op="snapshot", id=42, paths=[str(mount / "data.txt")])
            snapshot = backend.wait(lambda m: m["t"] == "menuaction", 2)
            assert snapshot and snapshot["ok"], snapshot
        if case == "repeat":
            return repeat(backend, server, backing, mount, dest, local / "healthy.txt")
        os.kill(server, signal.SIGSTOP)
        if case.startswith("trash"):
            backend.send(c="trash", paths=[str(mount / "data.txt")],
                         **({"menuId": 42} if case == "trash-menu" else {}))
            started = backend.wait(lambda m: m["t"] == "trashstarted", 2)
            assert started and not started["cancellable"], started
            backend.wait_blocked()
            finished = backend.wait(lambda m: m["t"] == "trashed", 6)
            print(f"{case}: {finished}", flush=True)
            assert finished and finished["ok"] == 0 and finished["failed"] == 1
            expected = "not responding" if case == "trash-menu" else "took too long"
            assert expected in finished["err"], finished
            os.kill(server, signal.SIGCONT)
            assert (backing / "data.txt").read_text() == "remote payload"
            # The system's trash helper may still add its empty folder once the server is back.
            assert [item.name for item in backing.iterdir() if not item.name.startswith(".Trash-")] == ["data.txt"]
            return
        remote_target = case in ("destination", "destination-quit")
        source = local / "healthy.txt" if remote_target else mount / "data.txt"
        target = mount if remote_target else dest
        extra = {"menuId": 42} if case == "menu" else {}
        if case == "silence":
            extra["paths"] = [str(mount / name) for name in ("data.txt", "second.txt", "third.txt")]
        job = backend.transfer(source, target, "move" if case == "move" else "copy", **extra)
        if not remote_target:
            backend.running(job)
        backend.wait_blocked()
        time.sleep(0.25)
        blocked = backend.blocked()
        assert blocked, "server stopped blocking before the check"
        print(f"{case}: waiting on FUSE {blocked}", flush=True)
        if case == "silence":
            assert not backend.done(job, 6), "the copy ended while the server was silent"
            os.kill(server, signal.SIGCONT)
            result = backend.done(job, 5)
            print(f"{case}: the server is back after 6 s, {result}", flush=True)
            assert result and result["ok"] == 3 and result["failed"] == 0
            assert sorted(item.name for item in dest.iterdir()) == ["data.txt", "second.txt", "third.txt"]
            return
        started = time.monotonic()
        backend.send(**{"c": "quit"} if case == "quit-waiting" else {"c": "jobs", "op": "cancel", "id": job})
        result = backend.done(job, 2)
        print(f"{case}: ended {time.monotonic() - started:.3f}s {result}", flush=True)
        assert result and result["cancelled"] and result["ok"] == 0 and result["skipped"] == 1
        if not remote_target and case != "quit-waiting":
            follow = backend.transfer(local / "healthy.txt", dest)
            started = time.monotonic()
            result = backend.done(follow, 2)
            print(f"{case}: next copy {time.monotonic() - started:.3f}s {result}", flush=True)
            assert result and result["ok"] == 1
            assert (dest / "healthy.txt").read_text() == "local payload"
            assert sorted(item.name for item in dest.iterdir()) == ["healthy.txt"]
        quitting = case in ("quit", "destination-quit", "quit-waiting")
        if quitting:
            if case != "quit-waiting":
                backend.send(c="quit")
            try:
                assert backend.proc.wait(timeout=0.5) == 0
                print(f"{case}: process exited while the server was stopped", flush=True)
            except subprocess.TimeoutExpired:
                assert backend.blocked() & blocked, "quit waited outside the blocked filesystem read"
                print(f"{case}: kernel still holds the read at quit", flush=True)
        os.kill(server, signal.SIGCONT)
        if quitting:
            assert backend.proc.wait(timeout=2) == 0
            print(f"{case}: process reaped after SIGCONT", flush=True)
        else:
            deadline = time.monotonic() + 2
            while backend.blocked() & blocked:
                assert time.monotonic() < deadline
                time.sleep(0.01)
        assert (backing / "data.txt").read_text() == "remote payload"
        assert not (dest / "data.txt").exists()
        assert not (backing / "healthy.txt").exists()
        if case == "copy":
            retry = backend.transfer(mount / "data.txt", dest)
            assert backend.done(retry, 2)["ok"] == 1
            assert (dest / "data.txt").read_text() == "remote payload"
    finally:
        os.kill(server, signal.SIGCONT)
        if backend:
            backend.close()
        subprocess.run(["fusermount3", "-u", "-z", str(mount)], check=True, timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("cases", nargs="*", default=[
        "copy", "move", "menu", "silence", "trash", "trash-menu", "destination", "quit", "destination-quit",
        "quit-waiting", "repeat",
    ])
    args = parser.parse_args()
    for case in args.cases:
        with tempfile.TemporaryDirectory(prefix="flea-cancel-sshfs-") as temporary:
            root = Path(temporary)
            (root / ".flea-fixture").touch()
            run(os.path.abspath(args.binary), root, case)


if __name__ == "__main__":
    main()
