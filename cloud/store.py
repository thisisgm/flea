"""Private, replace-on-success directory snapshots for Flea's cloud view."""

import contextlib
import hashlib
import os
import re
import sqlite3
import stat
import time
from pathlib import Path

LABELS = {"Apple": "iCloud", "Google": "Google Drive"}
PAGE = 100


def safe(rel):
    if rel and any(p in ("", ".", "..") or "\0" in p for p in rel.split("/")):
        raise ValueError("Invalid cloud path")
    return rel


def below(name, parent):
    return not parent or name == parent or name.startswith(parent + "/")


def mount_id(root, label):
    for line in Path("/proc/self/mountinfo").read_text().splitlines()[::-1]:
        if (
            " - fuse.rclone " not in line
            and str(root).replace(" ", r"\040") not in line
        ):
            continue
        fields, fs = line.split(" - ", 1)
        fields, fs = fields.split(), fs.split()
        decode = lambda s: re.sub(r"\\([0-7]{3})", lambda m: chr(int(m[1], 8)), s)
        if decode(fields[4]) == str(root):
            if fs[0] == "fuse.rclone" and decode(fs[1]) == label:
                return fields[0]
            break
    return None


def scope(provider):
    state = Path(os.getenv("XDG_STATE_HOME", Path.home() / ".local/state")) / "flea"
    marker = state / ("account-" + provider)
    return marker.read_text().strip() if marker.exists() else "initial"


def private(path):
    path.mkdir(parents=True, mode=0o700, exist_ok=True)
    if path.is_symlink() or path.stat().st_uid != os.getuid():
        raise OSError("Unsafe storage location")
    path.chmod(0o700)
    return path


class Store:
    def __init__(self, base, provider, storage):
        self.provider, self.root = provider, base / provider
        self.label = LABELS[provider]
        self.account = scope(provider)
        key = hashlib.sha256(
            os.fsencode(self.root) + b"\0" + self.account.encode()
        ).hexdigest()
        self.home = private(storage / key)
        self.db = self.home / "index.db"
        with self.connect() as db:
            db.executescript("""
                PRAGMA journal_mode=WAL;
                CREATE TABLE IF NOT EXISTS dirs(path TEXT PRIMARY KEY, seen REAL);
                CREATE TABLE IF NOT EXISTS items(
                    path TEXT PRIMARY KEY,parent TEXT,name TEXT,folder INTEGER,
                    size INTEGER,mtime INTEGER);
                CREATE INDEX IF NOT EXISTS children ON items(parent,folder,name COLLATE NOCASE);
                CREATE TABLE IF NOT EXISTS copies(
                    path TEXT PRIMARY KEY,blob TEXT,size INTEGER,mtime INTEGER,pinned INTEGER);
                CREATE TABLE IF NOT EXISTS outbox(path TEXT PRIMARY KEY,blob TEXT,size INTEGER);
                CREATE TABLE IF NOT EXISTS pins(path TEXT PRIMARY KEY);
                CREATE TABLE IF NOT EXISTS drafts(path TEXT PRIMARY KEY,version INTEGER);
            """)

    @contextlib.contextmanager
    def connect(self):
        with contextlib.closing(sqlite3.connect(self.db, timeout=3)) as db:
            db.row_factory = sqlite3.Row
            with db:
                yield db

    def mounted(self):
        return scope(self.provider) == self.account and mount_id(self.root, self.label)

    @contextlib.contextmanager
    def directory(self, rel):
        # Resolve components through the original mount even during an unmount.
        identity = self.mounted()
        if not identity:
            raise OSError("Drive unavailable")
        flags = os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY
        fd = os.open(self.root, flags)
        try:
            for part in safe(rel).split("/") if rel else ():
                child = os.open(part, flags, dir_fd=fd)
                os.close(fd)
                fd = child
            if not re.search(
                r"^mnt_id:\s+" + identity + "$",
                Path(f"/proc/self/fdinfo/{fd}").read_text(),
                re.MULTILINE,
            ):
                raise OSError("Drive changed")
            yield fd
        finally:
            os.close(fd)

    def scan(self, rel):
        started = time.time()
        rows = []
        with self.directory(rel) as fd, os.scandir(fd) as entries:
            for entry in entries:
                if entry.is_symlink():
                    continue
                meta = entry.stat(follow_symlinks=False)
                if not (stat.S_ISDIR(meta.st_mode) or stat.S_ISREG(meta.st_mode)):
                    continue
                path = os.path.join(rel, entry.name)
                rows.append(
                    (
                        path,
                        rel,
                        entry.name,
                        stat.S_ISDIR(meta.st_mode),
                        meta.st_size,
                        meta.st_mtime_ns,
                    )
                )
        if not self.mounted():
            raise OSError("Drive disconnected")
        with self.connect() as db:
            db.execute("BEGIN IMMEDIATE")
            if db.execute(
                "SELECT 1 FROM dirs WHERE path=? AND seen>?", (rel, started)
            ).fetchone():
                return
            old = {
                r[0]
                for r in db.execute(
                    "SELECT path FROM items WHERE parent=? AND folder", (rel,)
                )
            }
            for gone in old.difference(r[0] for r in rows if r[3]):
                for table in ("items", "dirs", "pins"):
                    db.execute(
                        f"DELETE FROM {table} WHERE instr(path,?)=1 OR path=?",
                        (gone + "/", gone),
                    )
            db.execute("DELETE FROM items WHERE parent=?", (rel,))
            db.executemany("INSERT INTO items VALUES(?,?,?,?,?,?)", rows)
            db.execute("INSERT OR REPLACE INTO dirs VALUES(?,?)", (rel, started))

    def children(self, rel, query, order, page, hidden):
        order = {"Size": "i.size DESC", "Recent": "i.mtime DESC"}.get(
            order, "i.name COLLATE NOCASE"
        )
        if query:
            where, args = (
                "instr(i.path,?)=1 AND instr(lower(i.name),lower(?))>0",
                (rel + "/" if rel else "", query),
            )
        else:
            where, args = "i.parent=?", (rel,)
        if not hidden:
            where += " AND substr(i.path,1,1)!='.' AND instr(i.path,'/.')=0"
        with self.connect() as db:
            db.execute("BEGIN")
            seen = db.execute("SELECT seen FROM dirs WHERE path=?", (rel,)).fetchone()
            count = db.execute(
                "SELECT count(*) FROM items i WHERE " + where, args
            ).fetchone()[0]
            result = db.execute(
                f"""SELECT i.*,c.blob,c.pinned,c.mtime AS saved,c.size AS bytes,
                d.version AS draft,p.path AS pin FROM items i
                LEFT JOIN copies c USING(path) LEFT JOIN drafts d USING(path)
                LEFT JOIN pins p USING(path)
                WHERE {where} ORDER BY i.folder DESC,{order},i.path LIMIT ? OFFSET ?""",
                (*args, PAGE, page * PAGE),
            ).fetchall()
        return seen[0] if seen else 0, count, result

    def pending(self):
        with self.connect() as db:
            if not db.execute("SELECT 1 FROM dirs WHERE path=''").fetchone():
                return ""
            row = db.execute(
                """SELECT i.path FROM items i LEFT JOIN dirs d USING(path)
                WHERE i.folder AND (d.seen IS NULL OR d.seen<?)
                AND i.name NOT LIKE '.%' ORDER BY d.seen,length(i.path) LIMIT 1""",
                (time.time() - 86400,),
            ).fetchone()
            return row[0] if row else None

    def valid(self, row):
        try:
            meta = (self.home / row["blob"]).lstat()
            return stat.S_ISREG(meta.st_mode) and meta.st_size == row["bytes"]
        except OSError:
            return False

    def cached(self, rel):
        with self.connect() as db:
            row = db.execute("SELECT * FROM copies WHERE path=?", (rel,)).fetchone()
        if row:
            path = self.home / row["blob"]
            if path.is_file() and path.stat().st_size == row["size"]:
                return path
        return None

    def remove(self, rel, clear=False):
        with self.connect() as db:
            if clear:
                db.execute("DELETE FROM items")
                db.execute("DELETE FROM dirs")
                return
            paths = [
                r
                for r in db.execute("SELECT path,blob FROM copies")
                if below(r[0], rel)
            ]
            for path, blob in paths:
                db.execute("DELETE FROM copies WHERE path=?", (path,))
                (self.home / blob).unlink(missing_ok=True)
            for pin in db.execute("SELECT path FROM pins").fetchall():
                if below(pin[0], rel) or below(rel, pin[0]):
                    db.execute("DELETE FROM pins WHERE path=?", (pin[0],))

    def stale_pins(self):
        # Only pinned files and newly indexed children of pinned folders
        # are eligible for background data transfers.
        with self.connect() as db:
            return db.execute("""SELECT i.path,i.size FROM items i
                LEFT JOIN copies c USING(path)
                WHERE NOT i.folder
                AND (c.pinned OR EXISTS(SELECT 1 FROM pins p WHERE instr(i.path,p.path||'/')=1))
                AND (c.path IS NULL OR c.size!=i.size OR c.mtime!=i.mtime)
                ORDER BY i.size LIMIT 12""").fetchall()
