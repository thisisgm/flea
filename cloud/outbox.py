"""Stage user-selected uploads, preserving the existing remote version on conflicts."""

import os
import shutil
import stat
import uuid
from pathlib import Path

from store import safe
from transfers import Transfer, human, progress


def stage(store, parent, source, label=None):
    source = Path(source)
    if not source.is_absolute() or not stat.S_ISREG(source.lstat().st_mode):
        raise ValueError("Select a regular file")
    name = safe(os.path.join(parent, label or source.name))
    # No pathname is ever overwritten, on the remote or in the staging area.
    token = "upload-" + uuid.uuid4().hex
    try:
        with source.open("rb") as src, (store.home / token).open("xb") as dst:
            before = os.fstat(src.fileno())
            if before.st_size + (1 << 30) > shutil.disk_usage(store.home).free:
                raise OSError("Keep at least 1 GB free")
            shutil.copyfileobj(src, dst)
            if (
                dst.tell() != before.st_size
                or before.st_mtime_ns != os.fstat(src.fileno()).st_mtime_ns
            ):
                raise OSError("Source changed during copy")
            dst.flush()
            os.fsync(dst.fileno())
        with store.connect() as db:
            db.execute(
                "INSERT INTO outbox VALUES(?,?,?)", (name, token, before.st_size)
            )
    except BaseException:
        (store.home / token).unlink(missing_ok=True)
        raise
    return name


def entries(store):
    with store.connect() as db:
        return db.execute("SELECT * FROM outbox").fetchall()


def discard(store, name):
    with store.connect() as db:
        item = db.execute(
            "DELETE FROM outbox WHERE path=? RETURNING blob", (name,)
        ).fetchone()
        if item:
            (store.home / item[0]).unlink(missing_ok=True)


class Upload(Transfer):
    def perform(self):
        store = self.store
        entry = next((x for x in entries(store) if x["path"] == self.rel), None)
        if not entry:
            raise OSError("Upload no longer queued")
        parent, name = os.path.split(self.rel)
        with (
            store.directory(parent) as fd,
            (store.home / entry["blob"]).open("rb") as src,
        ):
            # Concurrent Flea windows must not send the same job twice.
            import fcntl

            fcntl.flock(src, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if not (store.home / entry["blob"]).exists():
                return
            self.verify()
            try:
                dest = os.open(
                    name,
                    os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW,
                    0o600,
                    dir_fd=fd,
                )
            except FileExistsError:
                self.info = {
                    "state": "Conflict",
                    "detail": "Name already exists · original kept",
                    "recent": True,
                }
                return
            try:
                with os.fdopen(dest, "wb") as out:
                    while data := src.read(512 * 1024):
                        self.verify()
                        out.write(data)
                        self.info = {
                            "state": "Copying",
                            "percent": progress(out.tell(), entry["size"]),
                            "detail": human(out.tell()) + " / " + human(entry["size"]),
                        }
                    out.flush()
                    os.fsync(out.fileno())
            except OSError:
                os.unlink(name, dir_fd=fd)
                raise
            discard(store, self.rel)
        self.info = {"state": "Staged", "detail": "Handed to rclone", "recent": True}
        try:
            store.scan(parent)
        except OSError:
            pass
