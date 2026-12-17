"""Mount telemetry and explicit, complete downloads. Never infer availability from sparse extents."""

import hashlib
import http.client
import json
import os
import shutil
import socket
import sqlite3
import stat
import subprocess
import tempfile
import threading
import uuid
from pathlib import Path

from store import private, safe


def rc(provider, endpoint):
    address = (
        Path(os.environ["XDG_RUNTIME_DIR"])
        / ("flea-cloud-" + provider.lower())
        / "rc.sock"
    )
    conn = http.client.HTTPConnection("localhost", timeout=1)
    try:
        conn.sock = socket.socket(socket.AF_UNIX)
        conn.sock.settimeout(1)
        conn.sock.connect(str(address))
        conn.request(
            "POST", "/" + endpoint, b"{}", {"Content-Type": "application/json"}
        )
        response = conn.getresponse()
        if response.status != 200:
            raise OSError("Transfer status unavailable")
        return json.loads(response.read(4 << 20))
    finally:
        conn.close()


def human(n):
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if n < 1024:
            return f"{n:.0f} {unit}" if unit == "B" else f"{n:.1f} {unit}"
        n /= 1024
    return ">1 PB"


def progress(done, size):
    return min(100, max(0, int(100 * done / size))) if size > 0 else 0


def telemetry(provider):
    jobs = {}
    recent = rc(provider, "core/transferred").get("transferred") or []
    for item in recent[-40:]:
        if item.get("checked"):
            continue
        error = item.get("error")
        jobs[item["name"]] = {
            "state": "Error"
            if error
            else "Uploaded"
            if item.get("dstFs")
            else "Downloaded",
            "detail": str(error)[:150] if error else human(item["bytes"]),
            "recent": True,
        }
    for item in rc(provider, "vfs/queue").get("queue") or []:
        jobs[item["name"]] = {
            "state": "Uploading"
            if item["uploading"]
            else ("Retrying" if item["tries"] else "Pending"),
            "detail": human(item["size"]),
        }
    for item in rc(provider, "core/stats").get("transferring") or []:
        name = item["name"]
        upload = jobs.get(name, {}).get("state") in ("Pending", "Uploading", "Retrying")
        jobs[name] = {
            "state": "Uploading" if upload else "Downloading",
            "percent": progress(item["bytes"], item["size"]),
            "detail": f"{human(item['bytes'])} / {human(item['size'])}   {human(item.get('speedAvg') or 0)}/s",
        }
    return jobs


def launch(path):
    subprocess.Popen(
        ["xdg-open", str(path)],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def draft_path(store, rel):
    # Keep user work outside the disposable index and never overwrite a draft.
    root = (
        Path(os.getenv("XDG_DATA_HOME", Path.home() / ".local/share"))
        / "flea"
        / "drafts"
    )
    return (
        private(root / store.home.name / hashlib.sha256(rel.encode()).hexdigest())
        / Path(rel).name
    )


class Transfer:
    def __init__(self, store, rel, op):
        self.store, self.rel, self.op = store, safe(rel), op
        self.cancel = threading.Event()
        self.resume = threading.Event()
        self.resume.set()
        self.info = {"state": "Pending", "detail": op}

    def verify(self):
        self.resume.wait()
        if self.cancel.is_set():
            raise InterruptedError()

    def run(self):
        try:
            self.perform()
        except InterruptedError:
            self.info = {"state": "Cancelled", "detail": self.op, "recent": True}
        except (OSError, ValueError, RuntimeError, sqlite3.Error) as err:
            self.info = {"state": "Error", "detail": str(err)[:160], "recent": True}

    def perform(self):
        store, rel = self.store, self.rel
        if not rel:
            raise ValueError("Choose a file or subfolder")
        with store.connect() as db:
            row = db.execute("SELECT * FROM items WHERE path=?", (rel,)).fetchone()
        if not row:
            raise ValueError("Refresh this folder first")

        if row["folder"]:
            stack = [rel]
            while stack:
                self.verify()
                parent = stack.pop()
                store.scan(parent)
                with store.connect() as db:
                    children = db.execute(
                        "SELECT * FROM items WHERE parent=?", (parent,)
                    ).fetchall()
                for child in children:
                    if child["folder"]:
                        stack.append(child["path"])
                    else:
                        self.download(child["path"], True)
            with store.connect() as db:
                db.execute("INSERT OR IGNORE INTO pins VALUES(?)", (rel,))
        else:
            local = store.cached(rel)
            if self.op in ("Pin", "Download") or not local:
                local = self.download(rel, self.op == "Pin")
            if self.op == "Save":
                dest = Path.home() / "Downloads" / Path(rel).name
                with local.open("rb") as src, dest.open("xb") as out:
                    try:
                        shutil.copyfileobj(src, out)
                        out.flush()
                    except OSError:
                        dest.unlink(missing_ok=True)
                        raise
                self.info = {"state": "Saved", "detail": str(dest), "recent": True}
                return
            if self.op == "Open":
                launch(local)
            elif self.op == "Edit":
                draft = draft_path(store, rel)
                if not draft.exists():
                    with local.open("rb") as src, draft.open("xb") as dest:
                        shutil.copyfileobj(src, dest)
                    with store.connect() as db:
                        db.execute(
                            "INSERT OR REPLACE INTO drafts VALUES(?,(SELECT mtime FROM copies WHERE path=?))",
                            (rel, rel),
                        )
                launch(draft)
        self.info = {
            "state": "Pinned" if self.op == "Pin" else "Saved",
            "detail": "Available offline",
            "recent": True,
        }

    def download(self, rel, pin):
        self.verify()
        store = self.store
        with store.directory(os.path.dirname(rel)) as parent:
            fd = os.open(
                os.path.basename(rel),
                os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK,
                dir_fd=parent,
            )
            with os.fdopen(fd, "rb") as src:
                meta = os.fstat(fd)
                if not stat.S_ISREG(meta.st_mode):
                    raise ValueError("Regular files only")
                if shutil.disk_usage(store.home).free < meta.st_size + (1 << 30):
                    raise OSError("Keep at least 1 GB free")
                with tempfile.NamedTemporaryFile(dir=store.home, delete=False) as dest:
                    tmp = Path(dest.name)
                    try:
                        while data := src.read(512 * 1024):
                            self.verify()
                            dest.write(data)
                            self.info = {
                                "state": "Downloading",
                                "detail": rel,
                                "percent": progress(dest.tell(), meta.st_size),
                            }
                        if (
                            dest.tell() != meta.st_size
                            or os.fstat(fd).st_mtime_ns != meta.st_mtime_ns
                        ):
                            raise OSError("File changed during download")
                        dest.flush()
                        os.fsync(dest.fileno())
                        tmp.chmod(0o400)
                        blob = uuid.uuid4().hex + Path(rel).suffix[:32]
                        tmp.replace(store.home / blob)
                    finally:
                        tmp.unlink(missing_ok=True)
        with store.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            old = db.execute(
                "SELECT blob,pinned FROM copies WHERE path=?", (rel,)
            ).fetchone()
            db.execute(
                "INSERT OR REPLACE INTO copies VALUES(?,?,?,?,?)",
                (
                    rel,
                    blob,
                    meta.st_size,
                    meta.st_mtime_ns,
                    pin or bool(old and old[1]),
                ),
            )
        if old:
            (store.home / old[0]).unlink(missing_ok=True)
        return store.home / blob
