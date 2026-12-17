"""Filesystem tests only touch the test directory. No real account or daemon is needed."""

import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import outbox
import snapshot
import store
import worker
from transfers import Transfer, draft_path, telemetry


class CloudTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        env = patch.dict(
            os.environ,
            XDG_STATE_HOME=tmp.name,
            XDG_DATA_HOME=tmp.name,
            FLEA_CLOUD_ROOT=tmp.name,
        )
        env.start()
        self.addCleanup(env.stop)
        self.drive = worker.stores()["Apple"]
        root = self.drive.root
        root.mkdir()
        (root / "Design").mkdir()
        (root / "Design" / "Notes.md").write_text("first draft")
        (root / ".private").touch()
        self.root = root
        fd = os.open(root, os.O_DIRECTORY)
        mount = next(
            line.split()[1]
            for line in Path(f"/proc/self/fdinfo/{fd}").read_text().splitlines()
            if line.startswith("mnt_id:")
        )
        os.close(fd)
        mocked = patch.object(store, "mount_id", return_value=mount)
        self.mount = mocked.start()
        self.addCleanup(mocked.stop)
        self.drive.scan("")
        self.drive.scan("Design")

    def rows(self, rel="", query="", page=0):
        return self.drive.children(rel, query, "Name", page, False)[2]

    def test_disconnect_restart_and_search(self):
        self.mount.return_value = None
        self.drive = worker.stores()["Apple"]
        with self.assertRaises(OSError):
            self.drive.scan("")
        self.assertEqual([x["name"] for x in self.rows()], ["Design"])
        self.assertEqual(self.rows(query="notes")[0]["path"], "Design/Notes.md")
        self.assertTrue(self.drive.children("Design", "", "Name", 0, True)[0])
        self.assertFalse(self.drive.children("unseen", "", "Name", 0, True)[0])
        self.assertFalse(worker.stores()["Google"].children("", "", "Name", 0, True)[0])

    def test_failed_scan_does_not_replace_snapshot(self):
        with (
            patch("os.scandir", side_effect=OSError("interrupted")),
            self.assertRaises(OSError),
        ):
            self.drive.scan("Design")
        self.assertEqual(len(self.rows("Design")), 1)
        (self.root / "Design" / "Notes.md").unlink()
        self.drive.scan("Design")
        self.assertEqual(self.rows("Design"), [])

    def test_no_traversal_or_symlink(self):
        (self.root / "link").symlink_to(self.home)
        for path in ["../escape", "a/../b", "/absolute", "link"]:
            with self.assertRaises((ValueError, OSError)):
                self.drive.scan(path)
        self.drive.scan("")
        self.assertEqual(len(self.rows()), 1)

    def test_pagination_and_account(self):
        for i in range(120):
            (self.root / str(i)).touch()
        self.drive.scan("")
        self.assertEqual(len(self.rows()), 100)
        self.assertEqual(len(self.rows(page=1)), 21)
        (self.home / "flea/account-Apple").write_text("new-account")
        self.assertFalse(self.drive.mounted())
        self.drive = worker.stores()["Apple"]
        self.assertFalse(self.rows())

    def test_pin_and_open_offline(self):
        task = Transfer(self.drive, "Design", "Pin")
        task.perform()
        name = "Design/Notes.md"
        self.assertEqual(snapshot.badge(self.rows("Design")[0], {})[0], "Pinned")
        self.mount.return_value = None
        with patch("transfers.launch") as launch:
            Transfer(self.drive, name, "Open").perform()
            self.assertEqual(launch.call_args.args[0].read_text(), "first draft")
            Transfer(self.drive, name, "Edit").perform()
        self.drive.remove("Design")
        self.assertFalse(self.drive.cached(name))
        self.assertEqual(draft_path(self.drive, name).read_text(), "first draft")
        self.assertTrue((self.root / name).exists())

    def test_cancel_never_promotes_partial_copy(self):
        task = Transfer(self.drive, "Design/Notes.md", "Download")
        task.cancel.set()
        task.run()
        self.assertEqual(task.info["state"], "Cancelled")
        self.assertFalse(self.drive.cached(task.rel))

    def test_queued_upload_and_collision(self):
        source = self.home / "new.txt"
        source.write_text("new")
        name = outbox.stage(self.drive, "Design", source)
        self.mount.return_value = None
        job = outbox.Upload(self.drive, name, "Upload")
        job.run()
        self.assertFalse((self.root / name).exists())
        self.assertEqual(len(outbox.entries(self.drive)), 1)

    def test_upload_exclusive(self):
        source = self.home / "new.txt"
        source.write_text("new")
        name = outbox.stage(self.drive, "Design", source)
        job = outbox.Upload(self.drive, name, "Upload")
        job.perform()
        self.assertEqual((self.root / name).read_text(), "new")
        source.write_text("other")
        outbox.stage(self.drive, "Design", source)
        job.perform()
        self.assertEqual(job.info["state"], "Conflict")
        self.assertEqual((self.root / name).read_text(), "new")

    def test_activity_and_aggregation(self):
        with patch(
            "transfers.rc",
            side_effect=[
                {"transferred": [{"name": "old", "bytes": 2, "dstFs": "cloud"}]},
                {"queue": [{"name": "Design/x", "size": 20, "uploading": True}]},
                {
                    "transferring": [
                        {"name": "Design/x", "size": 20, "bytes": 8},
                        {"name": "read", "size": 20, "bytes": 10},
                    ]
                },
            ],
        ):
            jobs = telemetry("Apple")
        self.assertEqual(snapshot.badge(self.rows()[0], jobs), ("Uploading", 40))
        self.assertEqual(jobs["read"]["state"], "Downloading")
        self.assertEqual(jobs["old"]["state"], "Uploaded")

    def test_conflict(self):
        name = "Design/Notes.md"
        with patch("transfers.launch"):
            Transfer(self.drive, name, "Edit").perform()
        os.utime(self.root / name, (1000, 1000))
        self.drive.scan("Design")
        self.assertEqual(snapshot.badge(self.rows("Design")[0], {})[0], "Conflict")

    def test_pinned_refresh_and_eviction(self):
        Transfer(self.drive, "Design", "Pin").perform()
        self.assertEqual(self.drive.stale_pins(), [])
        path = self.root / "Design" / "new.txt"
        path.write_text("later")
        self.drive.scan("Design")
        self.assertEqual(
            [x["path"] for x in self.drive.stale_pins()], ["Design/new.txt"]
        )
        self.drive.remove("Design")
        self.assertEqual(self.drive.stale_pins(), [])

    def test_complete_download_is_not_a_sparse_cache_guess(self):
        rel = "Design/Notes.md"
        Transfer(self.drive, rel, "Download").perform()
        row = self.rows("Design")[0]
        self.assertTrue(self.drive.valid(row))
        self.drive.cached(rel).unlink()
        self.assertFalse(self.drive.valid(row))


class IndexTest(unittest.TestCase):
    def test_only_connected_devices_gate_index(self):
        from indexing import index

        for meter in ("no (guessed)", "yes", "unknown"):
            calls = []

            def command(argv, meter=meter):
                return (
                    "full"
                    if "CONNECTIVITY" in argv
                    else f"100 (connected)\n{meter}\n\n10 (unmanaged)\nunknown"
                )

            index(command, lambda calls=calls: calls.append(True) or {})
            self.assertEqual(bool(calls), meter.startswith("no"))
