"""Build a page from SQLite and local telemetry only. Never touch the mount."""

import hashlib
import os
import time
from pathlib import Path

import outbox
from store import PAGE, below
from transfers import human


def thumbnail(store, row):
    # Reuse the desktop thumbnail cache without opening a single remote file.
    if row["folder"]:
        return ""
    cache = Path(os.getenv("XDG_CACHE_HOME", Path.home() / ".cache")) / "thumbnails"
    name = (
        hashlib.md5(
            (store.root / row["path"]).as_uri().encode(), usedforsecurity=False
        ).hexdigest()
        + ".png"
    )
    path = cache / "normal" / name
    try:
        if (
            path.is_file()
            and not path.is_symlink()
            and path.stat().st_mtime_ns >= row["mtime"]
        ):
            return str(path)
    except OSError:
        pass
    return ""


def badge(row, jobs):
    path = row["path"]
    for name, job in jobs.items():
        if below(name, path) and (
            not job.get("recent") or job["state"] in ("Error", "Conflict")
        ):
            return job["state"], job.get("percent", -1)
    if row["draft"] is not None:
        return ("Conflict" if row["draft"] != row["mtime"] else "Draft"), -1
    if row["folder"]:
        return ("Pinned" if row["pin"] else ""), -1
    if row["blob"]:
        if row["saved"] != row["mtime"] or row["bytes"] != row["size"]:
            return "Older copy", -1
        return ("Pinned" if row["pinned"] else "Local"), -1
    if jobs.get(path, {}).get("state") == "Uploaded":
        return "Uploaded", -1
    return "Cloud", -1


def snapshot(self):
    gen, drive, rel, query, order, page, hidden, _, _ = self.current
    store = self.drives[drive]
    key = drive, rel
    mounts = {p: s.mounted() for p, s in self.drives.items()}
    mounted = mounts[drive]
    if mounted and self.online.get(drive, mounted) != mounted:
        self.schedule(key, True)
    self.online[drive] = mounted
    seen, count, items = store.children(rel, query, order, page, hidden)
    jobs = {p: dict(self.live.get(p, {})) for p in self.drives}
    for p, d in self.drives.items():
        for queued in outbox.entries(d):
            name = queued["path"]
            job = self.tasks.get((p, name))
            if (
                not job
                and mounts[p]
                and sum(not t.info.get("recent") for t in self.tasks.values()) < 2
            ):
                self.start_upload(p, name)
            jobs[p][name] = {
                "state": "Waiting",
                "detail": human(queued["size"]) + " · waiting for mount",
                "owned": True,
                "queued": True,
            }
    for (p, name), task in self.tasks.items():
        info = task.info.copy()
        if not task.resume.is_set() and not info.get("recent"):
            info["state"] = "Paused"
        if jobs[p].get(name, {}).get("queued"):
            info["queued"] = True
        if (
            not info.get("recent")
            or name not in jobs[p]
            or info["state"] == "Error"
            or info.get("queued")
        ):
            jobs[p][name] = dict(info, owned=True)
    activity = [
        dict(info, drive=p, path=name) for p in jobs for name, info in jobs[p].items()
    ]
    activity.sort(key=lambda i: (bool(i.get("recent")), i["state"] != "Error"))
    rows = []
    for obj in items:
        state, percent = badge(obj, jobs[drive])
        if obj["blob"] and state in ("Local", "Pinned") and not store.valid(obj):
            state = "Missing copy"
        rows.append(
            {
                "path": obj["path"],
                "name": obj["name"],
                "folder": bool(obj["folder"]),
                "thumb": thumbnail(store, obj),
                "date": time.strftime("%d %b %Y", time.localtime(obj["mtime"] / 1e9)),
                "size": "" if obj["folder"] else human(obj["size"]),
                "state": state,
                "percent": percent,
                "local": bool(obj["blob"] or obj["pin"]),
                "draft": obj["draft"] is not None,
            }
        )
    status = "Refreshing" if key in self.scanning else self.status.get(key, "Cached")
    if not mounted and status != "Sign in required":
        status = "Offline"
    elif status == "Offline" and time.monotonic() - self.last.get(key, 0) > 45:
        self.schedule(key)
    with store.connect() as db:
        total = db.execute("SELECT coalesce(sum(size),0) FROM copies").fetchone()[0]
    children = []
    if self.preview:
        _, _, preview = store.children(self.preview, "", order, 0, hidden)
        children = [
            {"name": r["name"], "folder": bool(r["folder"]), "path": r["path"]}
            for r in preview[:20]
        ]
    return {
        "gen": gen,
        "rows": rows,
        "preview": self.preview,
        "children": children,
        "activity": activity,
        "count": count,
        "pages": max(1, (count + PAGE - 1) // PAGE),
        "status": status,
        "note": self.note,
        "telemetry": self.remote.get(drive, False),
        "storage": human(total),
        "seen": time.strftime("%d %b %H:%M", time.localtime(seen)) if seen else "",
        "providers": {
            p: self.status.get((p, ""), "Mounted") if mounts[p] else "Offline"
            for p in self.drives
        },
    }
