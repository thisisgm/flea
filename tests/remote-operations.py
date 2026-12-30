#!/usr/bin/env python3
"""Real SSHFS pauses, an isolated sender and backend shutdown."""
import json
import os
import select
import shutil
from pathlib import Path
import runpy
import shlex
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
Backend = runpy.run_path(str(HERE / "transfer-cancel-sshfs.py"))["Backend"]
wait_for_file = runpy.run_path(str(HERE / "slow-server-recovery.py"))["wait_for_file"]


def sftp_server():
    override = os.environ.get("FLEA_SFTP_SERVER")
    candidates = [override] if override else [
        "/usr/lib/openssh/sftp-server",
        "/usr/lib/ssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
        "sftp-server",
    ]
    for candidate in candidates:
        if server := shutil.which(candidate):
            return server
    raise FileNotFoundError(f"No executable SFTP server found in {candidates}")


class Operations(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="flea-remote-operations-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / ".flea-test-sandbox").touch()
        self.local, self.mount, self.backing = [self.root / name for name in ("local", "mount", "files")]
        for path in (self.local, self.mount, self.backing):
            path.mkdir(mode=0o700)
        self.pidfile = self.root / "pid"

    def script(self, name, body):
        path = self.root / name
        path.write_text("#!/bin/sh\n" + body + "\n")
        path.chmod(0o700)
        return path

    def backend(self, binary=None):
        library = self.root / "delay.so"
        subprocess.run(["cc", "-shared", "-fPIC", "-o", library,
                        Path(__file__).with_name("slow-server-recovery.c")], check=True)
        with patch.dict(os.environ, PATH=f"{self.root}:{os.environ['PATH']}",
                        HOME=str(self.root), FLEA_UNDO_DIR=str(self.root / "undo"),
                        LD_PRELOAD=str(library), FLEA_TEST_HOLD=str(self.root)):
            self.wire = Backend(binary or BINARY, self.root)
        self.addCleanup(self.wire.proc.stdout.close)
        self.addCleanup(self.wire.proc.stdin.close)
        self.addCleanup(self.wire.close)

    def connect(self, cached=False):
        wrapper = self.script("server", f"echo $$ > {shlex.quote(str(self.pidfile))}\n"
                              f"exec {shlex.quote(sftp_server())}")
        options = f"ssh_command={wrapper}"
        if not cached:
            options += ",dir_cache=no,attr_timeout=0,entry_timeout=0,negative_timeout=0"
        subprocess.run(["sshfs", f"fixture:{self.backing}", self.mount, "-o", options], check=True, timeout=10)
        self.addCleanup(subprocess.run, ["fusermount3", "-uz", self.mount], check=True, timeout=5)
        self.server = int(self.pidfile.read_text())
        self.backend()

    def pause(self):
        os.kill(self.server, signal.SIGSTOP)
        self.addCleanup(self.resume)

    def resume(self):
        if self.server:
            os.kill(self.server, signal.SIGCONT)
            self.server = None

    def received(self, *types, seconds=8):
        reply = self.wire.wait(lambda e: e["t"] in types, seconds)
        self.assertTrue(reply, self.wire.seen[-3:])
        return reply

    def copied(self, count):
        self.connect(cached=True)
        paths = [self.local / f"item-{n}" for n in range(count)]
        for path in paths:
            path.write_text(path.name)
        self.wire.send(c="transfer", op="copy", paths=list(map(str, paths)), dest=str(self.mount))
        self.assertEqual(self.received("transferdone", seconds=30)["ok"], count)
        return paths

    def test_refused_undo(self):
        paths = self.copied(5)
        refused = self.root / "refuse"
        refused.touch()
        for _ in range(2):
            self.wire.send(c="undo")
            reply = self.received("error", "undone")
            self.assertFalse(reply.get("ok"))
            self.assertIn("item-2", reply["path"])
            self.assertNotIn(".flea-asked-", str(reply))
            self.assertEqual(sorted(p.name for p in self.backing.iterdir()), [p.name for p in paths[:3]])
        refused.unlink()
        self.wire.send(c="undo")
        self.assertTrue(self.received("undone", "error").get("ok"))
        self.assertEqual(list(self.backing.iterdir()), [])

    def copy_undo(self, count):
        paths = self.copied(count)
        if count == 1:
            self.pause()
        else:
            (self.root / "hold").write_text("item-149")
        self.wire.send(c="undo")
        if count == 1:
            self.wire.wait_blocked()
        else:
            wait_for_file(self.root / "blocked")
            self.assertLess(len(list(self.backing.iterdir())), count)
        self.wire.send(c="list", path=str(self.local), first=20)
        self.assertEqual(self.received("listed", seconds=1)["path"], str(self.local))
        early = self.wire.wait(lambda e: e["t"] in ("undone", "error"), 6)
        if count == 1:
            self.resume()
        else:
            (self.root / "hold").unlink()
        reply = early or self.received("undone", "error", seconds=20)
        left = list(self.backing.iterdir())
        print(f"{count} copies, {len(left)} left, {reply}", flush=True)
        self.assertFalse(any(".flea-asked-" in str(event) for event in self.wire.seen))
        self.assertTrue(reply.get("ok"), reply)
        self.assertEqual(left, [])
        self.assertTrue(all(path.read_text() == path.name for path in paths))

    def test_one_copy(self):
        self.copy_undo(1)

    def test_batch_copy(self):
        self.copy_undo(200)

    def test_paused_sshfs_rename(self):
        self.connect()
        (self.backing / "first").write_text("payload")
        hold = self.root / "hold"
        hold.write_text("last")
        self.wire.send(c="rename", path=str(self.mount / "first"), to="last")
        self.received("slow")
        # SSHFS can also look up the destination during the no-clobber fallback.
        # Let the case check expire before releasing that second lookup.
        self.wire.wait(lambda _: False, 0.3)
        hold.unlink()
        reply = self.received("renamed", "error")
        self.assertTrue(reply.get("ok"), reply)
        self.wire.send(c="undo")
        self.assertTrue(self.received("undone", "error").get("ok"))
        self.assertEqual((self.backing / "first").read_text(), "payload")

    def test_cancelled_write_retries_share_one_probe(self):
        self.connect()
        (self.backing / "first").write_text("payload")
        for number in range(4):
            (self.backing / f"retry-{number}").write_text("payload")
        self.pause()
        path = str(self.mount / "first")
        self.wire.send(c="rename", path=path, to="last")
        self.assertIn("not responding", str(self.received("error", "renamed")))
        baseline = self.wire.threads()
        for number in range(4):
            retry = self.mount / f"retry-{number}"
            self.wire.send(c="taildrop", id=number + 1, peer="nas", name="NAS", paths=[str(retry)])
            job = self.received("roots")["id"]
            self.wire.running(job)
            time.sleep(0.15)
            self.wire.send(c="jobs", op="cancel", id=job)
            self.assertTrue(self.received("taildropsent", seconds=1)["cancelled"])
            time.sleep(0.1)
            # A second lookup can sleep on the inode lock before it reaches SSHFS.
            self.assertEqual(self.wire.threads() - baseline, 1, job)

    def test_sftp_override(self):
        marker = self.root / "override-used"
        server = self.script("custom server", f"touch {shlex.quote(str(marker))}\n"
                             f"exec {shlex.quote(sftp_server())}")
        with patch.dict(os.environ, FLEA_SFTP_SERVER=str(server)):
            self.connect()
        self.assertTrue(marker.is_file())

    def test_retry_rename(self):
        self.connect()
        (self.backing / "first").write_text("payload")
        self.pause()
        def rename():
            self.wire.send(c="rename", path=str(self.mount / "first"), to="last")
            return self.received("error", "renamed")
        self.assertIn("not responding", str(rename()))
        self.resume()
        result = rename()
        self.assertTrue(result.get("ok"), result)
        self.assertEqual((self.backing / "last").read_text(), "payload")

    def test_retry_taildrop(self):
        receipt = self.root / "received"
        self.script("tailscale", f"cat \"$4\" > {shlex.quote(str(receipt))}")
        self.connect()
        (self.backing / "first").write_text("payload")
        self.pause()
        self.wire.send(c="taildrop", id=9, peer="nas", name="NAS", paths=[str(self.mount / "first")])
        self.assertIn("not responding", str(self.received("taildropsent")))
        self.resume()
        self.wire.send(c="jobs", op="retry", id=1)
        result = self.received("taildropsent", "joberror")
        self.assertTrue(result.get("ok"), result)
        self.assertEqual(receipt.read_text(), "payload")

    def test_saturated_cancel(self):
        env = dict(os.environ, HOME=str(self.root), XDG_CONFIG_HOME=str(self.root / "config"),
                   XDG_STATE_HOME=str(self.root / "state"), XDG_DATA_HOME=str(self.root / "data"))
        ids = [f"example.busy{n}" for n in range(16)]
        for plugin in ids:
            folder = self.root / "config/flea/plugins" / plugin
            (folder / "bin").mkdir(parents=True)
            manifest = dict(schemaVersion=1, id=plugin, name="Tool", version="1.0.0", author="me",
                            description="A tool.", kinds=["menu-action"], entryPoints={"run": "bin/run"},
                            menuActions=[{"id": "go", "label": "Go"}], access=["selection"])
            (folder / "manifest.json").write_text(json.dumps(manifest))
            started = shlex.quote(str(self.root / plugin))
            script = folder / "bin/run"
            script.write_text("#!/bin/sh\nread -r hello\necho '{\"op\":\"ready\"}'\n"
                              f"read -r request\necho $$ > {started}\nexec sleep 15\n")
            script.chmod(0o700)
            subprocess.run([BINARY, "plugin", "enable", plugin], check=True, timeout=4, env=env,
                           stdout=subprocess.DEVNULL)
        with subprocess.Popen([BINARY, "--plugin-host"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              env=env, bufsize=0) as host:
            def send(n, plugin, request):
                line = dict(c="plugins", op="runtime", id=n, plugin=plugin, request=request)
                host.stdin.write((json.dumps(line) + "\n").encode())
            try:
                for n, plugin in enumerate(ids):
                    send(n, plugin, dict(op="run", action="go", paths=[]))
                deadline = time.monotonic() + 4
                while not all((self.root / plugin).exists() for plugin in ids):
                    self.assertLess(time.monotonic(), deadline, "helpers never acknowledged starting")
                    if select.select([host.stdout], [], [], 0.01)[0]:
                        self.fail(host.stdout.readline())
                pid = int((self.root / ids[0]).read_text())
                send(16, ids[0], dict(op="cancel"))
                replies = {}
                while 16 not in replies or 0 not in replies:
                    self.assertLess(time.monotonic(), deadline, replies)
                    if select.select([host.stdout], [], [], 0.5)[0]:
                        event = json.loads(host.stdout.readline())
                        replies[event["id"]] = event
                        if event["id"] == 16:
                            self.assertTrue(event["ok"], event)
                self.assertFalse(Path(f"/proc/{pid}").exists())
            finally:
                host.stdin.close()
                host.wait(timeout=20)

    def test_stubborn_airdrop(self):
        self.script("flea-airdrop", f"trap '' TERM\necho $$ > {shlex.quote(str(self.pidfile))}\nexec sleep 52")
        # Discovery prefers the sender beside the executable, including a workspace build.
        isolated = shutil.copy2(BINARY, self.root / "flea")
        self.backend(isolated)
        path = self.local / "source"
        path.write_text("payload")
        self.wire.send(c="airdrop", id=3, peer="86:08:04:8a:2b:f4", name="Phone", paths=[str(path)])
        deadline = time.monotonic() + 4
        while not self.pidfile.exists() or not self.pidfile.read_text():
            self.assertLess(time.monotonic(), deadline, self.wire.wait(lambda _: True, 0.01))
        pid = int(self.pidfile.read_text())
        with os.fdopen(os.pidfd_open(pid), "rb") as child:
            try:
                start = time.monotonic()
                self.wire.send(c="quit")
                self.assertEqual(self.wire.proc.wait(timeout=29), 0)
                elapsed = time.monotonic() - start
                print(f"quit in {elapsed:.3f}s", flush=True)
                self.assertFalse(Path(f"/proc/{pid}").exists(), "sender outlived backend")
                self.assertLess(elapsed, 10)
            finally:
                try:
                    signal.pidfd_send_signal(child.fileno(), signal.SIGKILL)
                except ProcessLookupError:
                    pass


if __name__ == "__main__":
    BINARY = str(Path(sys.argv.pop(1)).resolve())
    unittest.main()
