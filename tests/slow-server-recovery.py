#!/usr/bin/env python3
"""Replay slow row recovery on the backend wire and through the terminal."""

from contextlib import contextmanager
import json
import os
from pathlib import Path
import queue
import re
import select
import subprocess
import sys
import tempfile
import threading
import time
import unittest

import tui_pty


class Backend:
    def __init__(self, child):
        self.child = child
        self.events = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.child.stdout:
            self.events.put(json.loads(line))
        self.events.put({"t": "closed"})

    def send(self, command, **args):
        self.child.stdin.write(json.dumps(dict(c=command, **args)) + "\n")
        self.child.stdin.flush()

    def next(self, kind, timeout=8):
        deadline = time.monotonic() + timeout
        while (remaining := deadline - time.monotonic()) > 0:
            try:
                event = self.events.get(timeout=remaining)
            except queue.Empty:
                break
            if event["t"] == kind:
                return event
            assert event["t"] not in ("closed", "error", "changed", "rows"), event
        raise AssertionError(f"no {kind} event")

    def listed(self, folder, **args):
        self.send("list", path=str(folder), first=20, **args)
        return self.next("rows")["rows"]

    def quiet(self, duration, expected_rows=None, folder=None, **order):
        deadline = time.monotonic() + duration
        while (remaining := deadline - time.monotonic()) > 0:
            try:
                event = self.events.get(timeout=remaining)
            except queue.Empty:
                return
            if event["t"] == "changed" and expected_rows is not None:
                duplicate = self.listed(folder, **order)
                assert duplicate != expected_rows, f"duplicate changed requested identical rows for {order}"
            assert event["t"] not in ("closed", "error", "changed", "listed", "rows"), event


@contextmanager
def backend(binary, root, env):
    with subprocess.Popen(
        [binary, "--backend"], cwd=root, env=env, text=True, bufsize=1,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    ) as child:
        try:
            yield Backend(child)
        finally:
            child.terminate()
            child.wait(timeout=5)


def wait_for_file(path):
    deadline = time.monotonic() + 4
    while not path.is_file() and time.monotonic() < deadline:
        time.sleep(0.01)
    assert path.is_file(), f"no stat for {path.name}"


def selected(term):
    painted = re.sub(r"\x1b\[[0-9;:]*m", "", term.data.decode(errors="replace"))
    rows = re.findall(r"\u258e[^\x1b\r\n]{0,12}(r\d\d\.txt)", painted)
    return rows[-1] if rows else None


def pump(term, seconds):
    deadline = time.monotonic() + seconds
    while (remaining := deadline - time.monotonic()) > 0:
        if select.select([term.master], [], [], remaining)[0]:
            term.data += os.read(term.master, tui_pty.READ_BYTES)


class Recovery(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="flea-server-recovery-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / ".flea-test-sandbox").touch()
        _, self.env = tui_pty.fixture(self.root)
        self.work = self.root / "subject"
        self.work.mkdir()
        self.share = self.root / "share"
        self.share.mkdir()
        (self.share / "folder").mkdir()
        (self.share / "file").write_text("remote")
        library = self.root / "delay.so"
        source = Path(__file__).with_suffix(".c")
        subprocess.run(["cc", "-shared", "-fPIC", "-o", library, source], check=True)
        self.mounts = self.root / "mountinfo"
        self.env.update(
            LD_PRELOAD=str(library), FLEA_TEST_MOUNTINFO=str(self.mounts),
            COLORTERM="truecolor", FLEA_I18N=str(source.parents[1] / "i18n"),
        )
        self.mount(self.share)

    def mount(self, path, source="/"):
        self.mounts.write_text(
            f"1 0 8:1 / / rw - ext4 /dev/a rw\n"
            f"30 1 0:45 {source} {path} rw - fuse.sshfs test:/ rw\n"
        )

    def hold_readers(self, wire):
        for name in ["hold-a", "hold-b"]:
            folder = self.root / f"{name}-folder"
            folder.mkdir()
            (folder / name).symlink_to(self.share / "folder")
            assert wire.listed(folder)[0]["i"] != "folder"
            wait_for_file(self.root / name)

    def busy(self, target):
        third = f"third-{target}"
        (self.work / third).symlink_to(self.share / ("folder" if target == "dir" else "file"))
        with backend(BINARY, self.root, self.env) as wire:
            self.hold_readers(wire)
            obsolete = self.root / "obsolete"
            obsolete.mkdir()
            (obsolete / "third-obsolete").symlink_to(self.share / "folder")
            assert wire.listed(obsolete)[0]["i"] != "folder"
            fallback = wire.listed(self.work)[0]
            assert fallback["i"] != "folder" and not (self.root / third).exists()
            (self.root / "release-busy").touch()
            wait_for_file(self.root / third)
            if target == "dir":
                assert wire.next("changed")["path"] == str(self.work)
                assert wire.listed(self.work)[0]["i"] == "folder"
            wire.quiet(0.5)
            assert not (self.root / "third-obsolete").exists(), "the closed folder was rechecked"

    def test_busy_directory_link(self):
        self.busy("dir")

    def test_busy_file_link(self):
        self.busy("file")

    def slide(self, wire, final_directory):
        for index in range(700):
            target = "folder" if final_directory and index == 699 else "file"
            (self.work / f"slide-{index:03}").symlink_to(self.share / target)
        (self.work / "slide-live").symlink_to(self.share / "folder")
        self.hold_readers(wire)

        def rss():
            status = Path(f"/proc/{wire.child.pid}/status").read_text()
            return int(re.search(r"^VmRSS:\s+(\d+)", status, re.M)[1])

        wire.send("list", path=str(self.work), first=350)
        assert len(wire.next("rows")["rows"]) == 350
        before = rss()
        for start in range(1, 351):
            wire.send("window", start=start, count=350)
            newest = wire.next("rows")["rows"]
            assert len(newest) == 350 and newest[-1]["n"] == f"slide-{start + 349:03}"
        calls = self.root / "slide-calls"
        assert not calls.exists()
        growth = rss() - before
        (self.root / "release-busy").touch()
        return calls, growth

    def test_sliding_windows_coalesce(self):
        with backend(BINARY, self.root, self.env) as wire:
            calls, growth = self.slide(wire, final_directory=False)
            wait_for_file(calls)
            deadline = time.monotonic() + 4
            while len(calls.read_text().splitlines()) < 700 and time.monotonic() < deadline:
                time.sleep(0.01)
            wire.quiet(0.75)
            reads = calls.read_text().splitlines()
            print(f"Sliding windows: {len(reads)} calls for {len(set(reads))} rows, RSS growth {growth} KiB")
            assert len(reads) == len(set(reads)) == 700, "refused rows were duplicated or lost"
            assert growth < 24 * 1024, f"overlapping windows retained {growth} KiB"

    def test_newest_window_and_live_request(self):
        (self.root / "hold-newest").touch()
        with backend(BINARY, self.root, self.env) as wire:
            calls, _ = self.slide(wire, final_directory=True)
            wait_for_file(calls)
            deadline = time.monotonic() + 1
            while not (reads := calls.read_text().splitlines()) and time.monotonic() < deadline:
                time.sleep(0.01)
            assert reads and reads[0] == "slide-699", f"first recovered rows: {reads[:4]}"
            wire.send("window", start=700, count=1)
            live = wire.next("rows", timeout=2)["rows"][0]
            assert (live["n"], live["i"]) == ("slide-live", "folder"), live
            (self.root / "release-newest").touch()
            assert wire.next("changed", timeout=4)["path"] == str(self.work)
            wire.send("window", start=699, count=1)
            assert wire.next("rows")["rows"][0]["i"] == "folder"
            wire.quiet(0.5)

    def test_outline_sort_recovers_offscreen_row(self):
        group = self.work / "open"
        group.mkdir()
        (group / "local").write_text("four")
        bound = group / "z-outline"
        bound.write_text("hello world")
        self.mount(bound, "/file")
        with backend(BINARY, self.root, self.env) as wire:
            wire.send("list", path=str(self.work), first=1)
            first = wire.next("rows")
            assert first["rows"][0]["n"] == "open"
            wire.send("outline", rows=[0], open=True, listing=first["listing"], first=1)
            drew = wire.next("outlinedrew")
            assert drew["drawn"], drew
            assert wire.next("rows")["rows"][0]["n"] == "open"
            wire.send("outline", settle=drew["drawn"])
            order = {"by": "size", "desc": False, "first": 1, "foldersByName": True}
            wire.send("sort", **order)
            assert wire.next("rows")["rows"][0]["n"] == "open"
            wait_for_file(self.root / "z-outline")
            wire.send("window", start=2, count=1)
            assert wire.next("rows")["rows"][0]["n"] == "open/local"
            (self.root / "release-outline").touch()
            assert wire.next("changed", timeout=4)["path"] == str(self.work)
            wire.send("sort", **order)
            assert wire.next("rows")["rows"][0]["n"] == "open"
            wire.send("window", start=1, count=2)
            rows = wire.next("rows")["rows"]
            assert [(row["n"], row["s"]) for row in rows] == [("open/local", 4), ("open/z-outline", 11)]

    def test_second_overlapping_miss(self):
        (self.work / "stall-dir").symlink_to(self.share / "folder")
        with backend(BINARY, self.root, self.env) as wire:
            assert wire.listed(self.work)[0]["i"] != "folder"
            wire.send("window", start=0, count=1)
            assert wire.next("rows")["rows"][0]["i"] != "folder"
            wire.next("changed")
            assert wire.listed(self.work)[0]["i"] != "folder"
            wait_for_file(self.root / "stall-4")
            (self.root / "release-second").touch()
            assert wire.next("changed", timeout=4)["path"] == str(self.work)
            assert wire.listed(self.work)[0]["i"] == "folder"
            wire.quiet(0.5)

    def bound(self):
        bound = self.work / "z-bound"
        bound.write_text("hello world")
        os.utime(bound, (tui_pty.FIXTURE_TIME + 60, tui_pty.FIXTURE_TIME + 60))
        self.mount(bound, "/file")

    def sorted_recovery(self, key):
        self.bound()
        local = self.work / "local"
        local.write_text("four")
        os.utime(local, (tui_pty.FIXTURE_TIME, tui_pty.FIXTURE_TIME))
        order = {"by": key, "desc": False}
        with backend(BINARY, self.root, self.env) as wire:
            initial = wire.listed(self.work, **order)
            assert next(row for row in initial if row["n"] == "z-bound")["p"] == 0
            assert wire.next("changed")["path"] == str(self.work)
            complete = wire.listed(self.work, **order)
            assert [(row["n"], row["s"]) for row in complete] == [("local", 4), ("z-bound", 11)]
            wire.quiet(2.5, complete, self.work, **order)

    def test_size_sort(self):
        self.sorted_recovery("size")

    def test_mtime_sort(self):
        self.sorted_recovery("mtime")

    def test_overlapping_window(self):
        (self.work / "to-dir").symlink_to(self.share / "folder")
        (self.work / "to-file").symlink_to(self.share / "file")
        with backend(BINARY, self.root, self.env) as wire:
            initial = wire.listed(self.work)
            assert initial[0]["n"] == "to-dir" and initial[0]["i"] != "folder"
            wire.send("window", start=0, count=1)
            assert wire.next("rows")["rows"][0]["i"] != "folder"
            assert wire.next("changed")["path"] == str(self.work)
            complete = wire.listed(self.work)
            assert complete[0]["i"] == "folder"
            wire.quiet(2.5, complete, self.work)

    def covered_window(self, change_target):
        target = self.share / "folder"
        (self.work / "covered-dir").symlink_to(target)
        (self.work / "other-file").symlink_to(self.share / "file")
        with backend(BINARY, self.root, self.env) as wire:
            initial = wire.listed(self.work)
            assert initial[0]["n"] == "covered-dir" and initial[0]["i"] != "folder"
            wire.send("window", start=0, count=1)
            assert wire.next("rows")["rows"][0]["i"] == "folder"
            if change_target:
                target.rename(self.share / "moved-folder")
                target.touch()
            (self.root / "release-covered").touch()
            if change_target:
                assert wire.next("changed", timeout=4)["path"] == str(self.work)
                assert wire.listed(self.work)[0]["i"] != "folder"
            wire.quiet(1.5)

    def test_already_covered_by_window(self):
        self.covered_window(change_target=False)

    def test_late_fact_differs_from_answered_window(self):
        self.covered_window(change_target=True)

    def test_tui_size_sort_keeps_eight_down_keys(self):
        self.bound()
        for index in range(15):
            (self.work / f"r{index:02}.txt").touch()
        state = Path(self.env["XDG_STATE_HOME"]) / "flea"
        state.mkdir()
        (state / "ui.json").write_text('{"sort":{"key":"size","reverse":false}}')
        sibling = self.root / "sibling"
        sibling.mkdir()
        with tui_pty.Session(BINARY, self.root, self.work, self.env) as term:
            term.wait(lambda grid: selected(term) == "r00.txt" and "Size" in grid[0] and any(
                "z-bound" in line and re.search(r"\b11\s*B\b", line) for line in grid
            ))
            # The redundant recovery would start a second list after the three-second rest.
            pump(term, 3.15)
            for _ in range(8):
                (sibling / "create").touch()
                (sibling / "create").rename(sibling / "renamed")
                (sibling / "renamed").unlink()
                term.send(b"\x1b[B")
                pump(term, 0.12)
            pump(term, 1.0)
            assert selected(term) == "r08.txt", f"eight Down keys selected {selected(term)}"
            term.send(b"q")
            term.finish()


if __name__ == "__main__":
    BINARY = str(Path(sys.argv.pop(1)).resolve())
    unittest.main()
