#!/usr/bin/env python3
"""Hold individual server reads while driving the real backend protocol."""
from pathlib import Path
import os
import runpy
import subprocess
import sys
import tempfile
import time
import unittest
import unittest.mock
import zipfile

HERE = Path(__file__).resolve().parent
Backend = runpy.run_path(str(HERE / "transfer-cancel-sshfs.py"))["Backend"]
wait_for_file = runpy.run_path(str(HERE / "slow-server-recovery.py"))["wait_for_file"]


class Navigation(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="flea-navigation-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / ".flea-test-sandbox").touch()
        self.parent = self.root / "parent"
        self.share = self.parent / "remote"
        self.share.mkdir(parents=True)
        self.local = self.root / "local"
        self.local.mkdir()
        (self.share / "data.txt").write_text("payload")
        mounts = self.root / "mountinfo"
        mounts.write_text(f"1 0 8:1 / / rw - ext4 /dev/a rw\n"
                          f"30 1 0:45 / {self.share} rw - fuse.sshfs test:/ rw\n")
        library = self.root / "delay.so"
        subprocess.run(["cc", "-shared", "-fPIC", "-o", library, HERE / "slow-server-recovery.c"],
                       check=True)
        with unittest.mock.patch.dict(os.environ, LD_PRELOAD=str(library),
                                      HOME=str(self.root), FLEA_UNDO_DIR=str(self.root / "undo"),
                                      FLEA_TEST_MOUNTINFO=str(mounts), FLEA_TEST_HOLD=str(self.root)):
            self.wire = Backend(BINARY, self.root)
        self.addCleanup(self.wire.proc.stdout.close)
        self.addCleanup(self.wire.proc.stdin.close)
        self.addCleanup(self.wire.close)

    def hold(self, leaf):
        (self.root / "hold").write_text(leaf)

    def release(self):
        (self.root / "hold").unlink()
        wait_for_file(self.root / "released")
        for name in ("released", "blocked"):
            (self.root / name).unlink()

    def listed(self, folder):
        self.wire.send(c="list", path=str(folder), first=30)
        return self.wire.wait(lambda e: e["t"] == "listed" and e["path"] == str(folder), 7)

    def navigate(self):
        wait_for_file(self.root / "blocked")
        start = time.monotonic()
        self.assertTrue(self.listed(self.local), self.wire.seen[-3:])
        elapsed = time.monotonic() - start
        print(f"local listed in {elapsed:.3f}s", flush=True)
        self.assertFalse((self.root / "released").exists())
        return elapsed

    def repeated(self, folder, leaf):
        waits = []
        for hold in (0.72, 1.23, 2.25, 4.25, 5.30):
            self.hold(leaf)
            self.wire.send(c="list", path=str(folder), first=30)
            wait_for_file(self.root / "blocked")
            start = time.monotonic()
            time.sleep(0.1)
            waits.append(self.navigate())
            time.sleep(max(0, hold - (time.monotonic() - start)))
            self.release()
            self.assertTrue(self.listed(folder))
            self.assertTrue(self.listed(self.local))
        self.assertLess(max(waits), 0.3, waits)

    def test_parent(self):
        self.repeated(self.parent, "remote")

    def test_link(self):
        links = self.root / "links"
        links.mkdir()
        (links / "link").symlink_to(self.share)
        self.repeated(links, "link")

    def hold_search_patch(self, changes=12):
        self.assertTrue(self.listed(self.local))
        self.wire.send(c="searchopen", path=str(self.share), folder=str(self.share), hidden=False)
        self.assertTrue(self.wire.wait(lambda e: e["t"] == "searchopened", 2))
        self.wire.send(c="searchquery", query="data", gen=2, count=25)
        self.assertTrue(self.wire.wait(lambda e: e["t"] == "searched", 3), self.wire.seen[-4:])
        self.hold("remote")
        for i in range(changes):
            (self.local / f"sibling{i}").write_text("change")
        wait_for_file(self.root / "blocked")

    def test_search_patch(self):
        self.hold_search_patch()
        self.assertLess(self.navigate(), 0.3)
        self.release()

    def test_search_patch_refreshes(self):
        self.hold_search_patch()
        (self.share / "data2.txt").write_text("another match")
        (self.local / "last").touch()
        self.release()
        answer = self.wire.wait(lambda e: e["t"] == "searched" and e["n"] == 2, 3)
        self.assertTrue(answer and answer["gen"] == 2, self.wire.seen[-5:])

    def test_search_patch_follows_new_query(self):
        def current(event):
            return event["t"] == "searched" and event["gen"] == 3

        self.hold_search_patch(changes=1)
        (self.share / "data2.txt").write_text("new match")
        self.wire.send(c="searchquery", query="data2", gen=3, count=25)
        before = self.wire.wait(current, 2)
        self.assertTrue(before and before["n"] == 0, self.wire.seen[-5:])
        self.release()
        rows = self.wire.wait(lambda e: e["t"] == "rows" and e.get("gen") == 3 and e["rows"], 3)
        self.assertTrue(rows, self.wire.seen[-5:])
        self.assertEqual([row["n"] for row in rows["rows"]], ["data2.txt"])
        after = self.wire.wait(current, 2)
        self.assertTrue(after and after["n"] == 1, self.wire.seen[-5:])

    def test_recents_recovery_keeps_history(self):
        self.hold("data.txt")
        self.wire.send(c="listpaths", paths=[str(self.share / "data.txt")], first=20)
        wait_for_file(self.root / "blocked")
        rows = self.wire.wait(lambda e: e["t"] == "rows", 7)
        self.assertEqual(len(rows["rows"]), 1)
        self.release()
        self.assertIsNone(self.wire.wait(lambda e: e["t"] == "changed" and e["path"] == "/", 2))
        self.wire.send(c="window", start=0, count=1)
        recovered = self.wire.wait(lambda e: e["t"] == "rows", 2)
        self.assertEqual(recovered["rows"][0]["s"], len("payload"))

    def test_folder_recovery_still_refreshes(self):
        self.hold("remote")
        self.assertTrue(self.listed(self.parent))
        wait_for_file(self.root / "blocked")
        self.assertTrue(self.wire.wait(lambda e: e["t"] == "rows", 2))
        self.release()
        changed = self.wire.wait(lambda e: e["t"] == "changed", 2)
        self.assertTrue(changed and changed["path"] == str(self.parent), self.wire.seen[-5:])

    def test_recents(self):
        data = self.share / "data.txt"
        paths = [str(data), str(self.share / "gone")]
        self.wire.send(c="listpaths", paths=paths, first=20)
        rows = self.wire.wait(lambda e: e["t"] == "rows", 2)
        self.assertEqual(len(rows["rows"]), 1, rows)
        self.hold("data.txt")
        self.wire.send(c="listpaths", paths=[str(data)], first=20)
        rows = self.wire.wait(lambda e: e["t"] == "rows", 7)
        self.assertEqual(len(rows["rows"]), 1, rows)
        self.release()

    def test_leave_recents(self):
        self.hold("data.txt")
        self.wire.send(c="listpaths", paths=[str(self.share / "data.txt")], first=20)
        self.assertLess(self.navigate(), 0.3)
        self.release()

    def test_archive_permissions(self):
        with zipfile.ZipFile(self.local / "archive.zip", "w") as archive:
            archive.writestr("hello.txt", "hello")
        self.addCleanup(self.local.chmod, 0o700)
        for mode in (0o555, 0o700):
            self.local.chmod(mode)
            self.assertEqual(self.listed(self.local)["w"], mode == 0o700)

    def pause_rename(self):
        self.hold("renamed")
        path = self.share / "data.txt"
        self.wire.send(c="rename", path=str(path), to="renamed")
        wait_for_file(self.root / "blocked")
        self.assertTrue(self.wire.wait(lambda e: e["t"] == "slow", 7))
        wait_for_file(self.share / "renamed")
        return path

    def test_rename_still_silent(self):
        path = self.pause_rename()
        reply = self.wire.wait(lambda e: e["t"] in ("renamed", "error"), 7)
        self.assertIn("undo cannot reverse", str(reply))
        self.release()
        self.assertFalse(path.exists())
        self.assertEqual((self.share / "renamed").read_text(), "payload")

    def test_rename_final_lookup(self):
        path = self.pause_rename()
        self.release()
        reply = self.wire.wait(lambda e: e["t"] in ("renamed", "error"), 6)
        self.assertTrue(reply and reply.get("ok"), reply)
        self.wire.send(c="undo")
        self.assertTrue(self.wire.wait(lambda e: e["t"] == "undone" and e["ok"], 2), self.wire.seen[-3:])
        self.assertEqual(path.read_text(), "payload")


if __name__ == "__main__":
    BINARY = str(Path(sys.argv.pop(1)).resolve())
    unittest.main()
