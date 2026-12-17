"""Opt-in end-to-end check with a local-only, disposable rclone FUSE remote."""

import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

import outbox
import worker
from transfers import Transfer, telemetry


class Mounted(unittest.TestCase):
    def test_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # No personal settings, mount or rclone config.
            os.environ.update(
                HOME=tmp,
                FLEA_CLOUD_ROOT=tmp,
                XDG_STATE_HOME=tmp,
                XDG_RUNTIME_DIR=tmp,
                XDG_DATA_HOME=tmp,
                XDG_CACHE_HOME=tmp,
            )
            source = root / "source"
            (source / "Folder").mkdir(parents=True)
            (source / "Folder" / "example.txt").write_text("sample")
            local = root / "Upload.txt"
            local.write_text("test data")
            sock = root / "flea-cloud-apple" / "rc.sock"
            sock.parent.mkdir(mode=0o700)
            drive = worker.stores()["Apple"]
            drive.root.mkdir()
            proc = subprocess.Popen(
                [
                    "rclone",
                    "mount",
                    str(source),
                    str(drive.root),
                    "--config",
                    os.devnull,
                    "--devname",
                    "iCloud",
                    "--rc",
                    "--rc-addr",
                    "unix://" + str(sock),
                    "--vfs-cache-mode",
                    "full",
                    "--vfs-write-back",
                    "2s",
                    "--cache-dir",
                    str(root / "cache"),
                ]
            )
            try:
                for _ in range(100):
                    if drive.mounted():
                        break
                    time.sleep(0.05)
                self.assertTrue(drive.mounted())
                drive.scan("")
                Transfer(drive, "Folder", "Pin").perform()
                rel = outbox.stage(drive, "Folder", local)
                outbox.Upload(drive, rel, "Upload").perform()
                self.assertIn(
                    telemetry("Apple")[rel]["state"], ["Pending", "Uploading"]
                )
                for _ in range(120):
                    if telemetry("Apple").get(rel, {}).get("state") == "Uploaded":
                        break
                    time.sleep(0.05)
                self.assertEqual(telemetry("Apple")[rel]["state"], "Uploaded")
                self.assertEqual((source / rel).read_bytes(), local.read_bytes())
            finally:
                if drive.mounted():
                    subprocess.run(["fusermount3", "-u", str(drive.root)], check=True)
                if proc.poll() is None:
                    proc.terminate()
                proc.wait(timeout=5)
            self.assertFalse(drive.mounted())
            self.assertEqual(drive.cached("Folder/example.txt").read_text(), "sample")
            times = []
            with subprocess.Popen(
                [sys.executable, "-B", str(Path(__file__).with_name("worker.py"))],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                text=True,
            ) as child:
                for gen in range(31):
                    start = time.perf_counter()
                    path = "Folder" if gen % 2 == 0 else ""
                    print(
                        json.dumps(
                            [gen, "Apple", path, "", "Name", 0, False, "Browse", ""]
                        ),
                        file=child.stdin,
                        flush=True,
                    )
                    while True:
                        reply = json.loads(child.stdout.readline())
                        if reply["gen"] == gen:
                            break
                    times.append(1000 * (time.perf_counter() - start))
                    self.assertEqual(reply["status"], "Offline")
                    self.assertTrue(reply["rows"])
                child.stdin.close()
                child.wait(timeout=5)
                self.assertEqual(child.returncode, 0)
            print(
                f"Offline worker start {times[0]:.1f} ms, median revisit {statistics.median(times[1:]):.1f} ms"
            )


if __name__ == "__main__":
    unittest.main()
