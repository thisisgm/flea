"""One private JSON-lines worker per active Flea cloud browser."""

import json
import os
import queue
import sqlite3
import subprocess
import sys
import threading
import time
from pathlib import Path

import outbox
from snapshot import snapshot
from store import LABELS, Store, below, private, safe, scope
from transfers import Transfer, draft_path, telemetry


def background(fn, *args):
    # A running upload owns a write handle. Give it a chance to clean up on EOF.
    threading.Thread(
        target=fn, args=args, daemon=not any(isinstance(v, outbox.Upload) for v in args)
    ).start()


def command(argv):
    return subprocess.run(
        argv,
        capture_output=True,
        check=False,
        timeout=3,
        text=True,
        env={**os.environ, "LC_ALL": "C"},
    ).stdout.strip()


def stores():
    data = private(
        Path(os.getenv("XDG_DATA_HOME", Path.home() / ".local/share"))
        / "flea"
        / "cloud"
    )
    root = Path(os.environ["FLEA_CLOUD_ROOT"])
    return {name: Store(root, name, data) for name in LABELS}


class Browser:
    def __init__(self):
        self.drives = stores()
        self.status = {}
        self.live = {}
        self.tasks = {}
        self.dirty = threading.Event()
        self.current = None
        self.note = ""
        self.scanning = set()
        self.pending = {}
        self.last = {}
        self.remote = {}
        self.preview = ""
        self.online = {}
        self.picker = queue.Queue()
        self.timer = 0
        for provider in self.drives:
            background(self.poll, provider)

    def poll(self, provider):
        while True:
            try:
                self.live[provider] = telemetry(provider)
                self.remote[provider] = True
            except (OSError, KeyError, ValueError, TypeError):
                self.live[provider] = {}
                self.remote[provider] = False
            self.dirty.set()
            time.sleep(
                1.5
                if any(not x.get("recent") for x in self.live[provider].values())
                else 4
            )

    def refresh(self, key):
        drive, rel = key
        try:
            self.drives[drive].scan(rel)
            self.status[key] = "Connected"
        except (OSError, ValueError, sqlite3.Error):
            self.status[key] = "Offline"
            try:
                unit = "rclone-" + drive.lower() + ".service"
                invocation = command(
                    [
                        "systemctl",
                        "--user",
                        "show",
                        unit,
                        "-p",
                        "InvocationID",
                        "--value",
                    ]
                )
                if invocation and command(
                    [
                        "journalctl",
                        "--user",
                        "-q",
                        "-n",
                        "1",
                        "_SYSTEMD_INVOCATION_ID=" + invocation,
                        "--grep=Invalid global session|invalid_grant",
                    ]
                ):
                    self.status[key] = "Sign in required"
            except (OSError, subprocess.TimeoutExpired):
                pass
        finally:
            self.scanning.discard(key)
            self.dirty.set()

    def schedule(self, key, force=False):
        if key in self.scanning or (
            not force and time.monotonic() - self.last.get(key, -100) < 15
        ):
            return
        if len(self.scanning) >= 3:
            self.pending[key[0]] = key
            return
        self.last[key] = time.monotonic()
        self.scanning.add(key)
        background(self.refresh, key)

    def select_file(self, drive, rel, publish):
        store = self.drives[drive]
        try:
            if publish:
                source = draft_path(store, publish)
                rel = os.path.dirname(publish)
                # A sibling name never displaces the remote original.
                import uuid

                label = (
                    source.stem
                    + " (edited "
                    + uuid.uuid4().hex[:8]
                    + ")"
                    + source.suffix
                )
            else:
                result = subprocess.run(
                    ["zenity", "--file-selection", "--title=Upload to " + store.label],
                    text=True,
                    capture_output=True,
                    check=False,
                )
                if result.returncode:
                    return
                source = Path(result.stdout.removesuffix("\n"))
                label = source.name
            name = outbox.stage(store, rel, source, label)
            self.picker.put((drive, name, ""))
        except (OSError, ValueError, sqlite3.Error) as err:
            self.picker.put((drive, "", str(err)))
        self.dirty.set()

    def execute(self, task):
        task.run()
        self.dirty.set()

    def start_upload(self, drive, name):
        task = outbox.Upload(self.drives[drive], name, "Upload")
        self.tasks[drive, name] = task
        background(self.execute, task)

    def request(self, req):
        _gen, drive, rel, _query, _order, _page, _hidden, op, target = req
        store = self.drives[drive]
        key = (drive, safe(rel))
        target = safe(target)
        if scope(drive) != store.account:
            raise ValueError("Account changed · reopen Flea")
        self.current = req
        self.note = ""
        if op == "Select":
            self.preview = ""
        if op in ("Browse", "View"):
            self.preview = ""
        if op in ("Browse", "Refresh"):
            self.schedule(key, op == "Refresh")
        elif op == "Upload" or op == "Publish":
            background(self.select_file, drive, rel, target if op == "Publish" else "")
            self.note = "Uploads are queued until the drive is connected"
        elif op == "Preview":
            self.preview = target
            self.schedule((drive, target))
        elif op == "Reconnect":
            subprocess.Popen(
                [
                    "xdg-terminal-exec",
                    "--hold",
                    "--",
                    "cloud",
                    "reconnect",
                    drive.lower(),
                ],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
            )
            self.note = "Complete sign-in in the terminal, then refresh"
        elif op == "Clear":
            store.remove("", True)
            self.note = "Index cleared · offline files and drafts kept"
            self.last.clear()
            self.preview = ""
        elif op == "Remove":
            if any(
                not t.info.get("recent") and below(t.rel, target)
                for t in self.tasks.values()
            ):
                raise ValueError("Finish the transfer first")
            store.remove(target)
        elif op in ("Open", "Pin", "Download", "Edit", "Retry", "Save"):
            old = self.tasks.get((drive, target))
            if old and not old.info.get("recent"):
                return
            if op == "Retry":
                if not old:
                    raise ValueError("Retry from the original application")
                op = old.op
                if op == "Upload":
                    self.start_upload(drive, target)
                    return
            task = Transfer(store, target, op)
            self.tasks[drive, target] = task
            background(self.execute, task)
        elif op == "Discard":
            task = self.tasks.get((drive, target))
            if task and not task.info.get("recent"):
                raise ValueError("Cancel the transfer first")
            outbox.discard(store, target)
            self.tasks.pop((drive, target), None)
        elif op in ("Pause", "Resume", "Cancel"):
            task = self.tasks[drive, target]
            if task.op == "Upload" and op == "Cancel":
                task.cancel.set()
                task.resume.set()
                outbox.discard(store, target)
                return
            if op == "Pause":
                task.resume.clear()
            else:
                if op == "Cancel":
                    task.cancel.set()
                task.resume.set()
        self.dirty.set()

    def snapshot(self):
        return snapshot(self)

    def run(self):
        lines = queue.Queue()

        def read():
            for line in sys.stdin:
                lines.put(line)
            lines.put(None)

        background(read)
        previous = None
        while True:
            try:
                line = lines.get(timeout=0.25)
                if line is None:
                    for task in self.tasks.values():
                        task.cancel.set()
                        task.resume.set()
                    return
                try:
                    self.request(json.loads(line))
                except (ValueError, KeyError, OSError, sqlite3.Error) as err:
                    self.note = str(err)
                    self.dirty.set()
            except queue.Empty:
                pass
            if not self.current:
                continue
            if any(scope(p) != s.account for p, s in self.drives.items()):
                print(
                    json.dumps(
                        {
                            "gen": self.current[0],
                            "note": "Account changed · reopen Flea",
                        }
                    ),
                    flush=True,
                )
                return
            if self.pending and len(self.scanning) < 3:
                self.schedule(self.pending.popitem()[1])
            while not self.picker.empty():
                _p, name, error = self.picker.get()
                self.note = error or "Queued " + name
            if not self.dirty.is_set() and time.monotonic() < self.timer:
                continue
            self.dirty.clear()
            self.timer = time.monotonic() + (
                0.25
                if any(not t.info.get("recent") for t in self.tasks.values())
                else 4
            )
            result = self.snapshot()
            if result != previous:
                print(json.dumps(result, ensure_ascii=False), flush=True)
                previous = result


if __name__ == "__main__":
    os.umask(0o077)
    if "--index" in sys.argv:
        from indexing import index

        index(command, stores)
    else:
        Browser().run()
