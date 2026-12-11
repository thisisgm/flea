"""Exercise the Linux installer against a loopback HTTPS release server."""
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import threading
import unittest

from install_sh_fixture import ARCH, LONG_NAME, ReleaseServer, release_tls


INSTALLER = Path(__file__).resolve().parents[1] / "packaging/install.sh"
STABLE = "0.4.4"
NIGHTLY = "0.4.4-nightly.20261210.142"


class InstallerTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory(prefix="flea-install-tls.")
        cls.addClassCleanup(temp.cleanup)
        cls.cert, cls.tls = release_tls(Path(temp.name))

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="flea-install-test.")
        self.addCleanup(temp.cleanup)
        self.temp = Path(temp.name)
        (self.temp / ".flea-test-sandbox").touch()
        self.server = ReleaseServer(self.tls)
        self.addCleanup(self.server.server_close)
        worker = threading.Thread(target=self.server.serve_forever, args=(0.02,), daemon=True)
        worker.start()
        self.addCleanup(worker.join)
        self.addCleanup(self.server.shutdown)
        self.addCleanup(self.server.release_stall.set)
        self.base = f"https://127.0.0.1:{self.server.server_port}/releases"
        self.env = {
            "HOME": str(self.temp / "home"),
            "XDG_DATA_HOME": str(self.temp / "data"),
            "FLEA_BIN_DIR": str(self.temp / "bin"),
            "TMPDIR": str(self.temp / "tmp"),
            "FLEA_INSTALL_BASE_URL": self.base,
            "CURL_CA_BUNDLE": str(self.cert),
            "PATH": os.environ["PATH"],
            "LC_ALL": "C",
            "PYTHONDONTWRITEBYTECODE": "1",
        }
        Path(self.env["TMPDIR"]).mkdir()
        self.data = Path(self.env["XDG_DATA_HOME"]) / "flea"
        self.bin = Path(self.env["FLEA_BIN_DIR"])
        self.current = self.data / "current"
        self.launcher = self.bin / "flea"

    def install(self, *args, error=None, timeout=20, **env):
        result = subprocess.run(
            [INSTALLER, *args], env=self.env | env, capture_output=True, text=True, timeout=timeout,
        )
        self.assertNotIn("DeprecationWarning", result.stderr)
        if error:
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn(error, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(list(self.temp.rglob(".flea-install.*")), [])
        self.assertEqual(list(Path(self.env["TMPDIR"]).iterdir()), [])
        return result

    def stable(self):
        self.server.release(STABLE, latest=True)
        self.install("--stable")
        return self.data / "versions" / STABLE

    def check_current(self, version):
        self.assertEqual(os.readlink(self.current), f"versions/{version}")
        self.assertEqual(self.launcher.resolve(), self.current.resolve() / "bin/flea")
        self.assertEqual(subprocess.check_output([self.launcher, "--version"], text=True).strip(), version)

    def test_stable_install_and_reinstall(self):
        version = self.stable()
        self.check_current(STABLE)
        self.assertEqual(os.readlink(self.launcher), "../data/flea/current/bin/flea")
        self.assertTrue((self.bin / "flea-gui").is_symlink())
        self.assertTrue((version / "share/flea/ui/boot/shell.qml").is_file())
        self.assertEqual((version / "share/flea/ui" / LONG_NAME).read_bytes(), b"long name\n")
        self.assertTrue((version / "share/flea/i18n/en/flea.json").is_file())
        self.assertTrue((version / "share/flea/shelf/manifest.json").is_file())
        # Sample input: flea-udisks belongs in the versioned lib/flea directory.
        for helper in ("flea-udisks", "flea-mpris", "flea-gio-auth"):
            self.assertTrue(os.access(version / "lib/flea" / helper, os.X_OK))
        self.install()
        self.check_current(STABLE)

    def test_nightly_leaves_current_on_stable_until_smoke_passes(self):
        stable = self.stable()
        launcher = self.launcher.lstat()
        self.server.release(NIGHTLY, channel="nightly")
        self.install("--nightly", EXPECTED_CURRENT=f"versions/{STABLE}", TEST_DATA=str(self.data))
        self.check_current(NIGHTLY)
        self.assertTrue(stable.is_dir())
        self.assertEqual(self.launcher.lstat().st_ino, launcher.st_ino)

    def test_tampered_archive_preserves_current(self):
        stable = self.stable()
        self.server.release(NIGHTLY, channel="nightly", tampered=True)
        self.install("--nightly", error="SHA-256 verification failed")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])

    def test_broken_binary_preserves_current(self):
        stable = self.stable()
        self.server.release(NIGHTLY, broken=True)
        self.install("--version", NIGHTLY, error="smoke test failed")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])

    def test_dry_run_leaves_files_and_network_untouched(self):
        before = sorted(self.temp.rglob("*"))
        self.install("--nightly", "--dry-run")
        self.install("--uninstall", "--dry-run")
        self.assertEqual(sorted(self.temp.rglob("*")), before)
        self.assertEqual(self.server.requests, [])

    def test_http_overrides_are_refused_before_contacting_server(self):
        self.stable()
        before = self.current.lstat().st_ino
        self.server.requests.clear()
        http_url = self.base.replace("https://", "http://", 1)
        for key in ("FLEA_INSTALL_BASE_URL", "FLEA_INSTALL_FEED_URL"):
            with self.subTest(key=key):
                self.install(error=f"{key} must start with https://", **{key: http_url})
        self.assertEqual(self.server.requests, [])
        self.assertEqual(self.current.lstat().st_ino, before)

    def test_invalid_download_timeouts_are_refused(self):
        for value in ("", "0", "-1", "301", "0.5", "99999999999999999999"):
            with self.subTest(value=value):
                self.install(error="FLEA_INSTALL_TIMEOUT_SEC must be an integer", FLEA_INSTALL_TIMEOUT_SEC=value)
        self.assertEqual(self.server.requests, [])

    def test_stalled_https_download_times_out_and_releases_lock(self):
        self.server.stall_path = "/releases/latest/download/SHASUMS256.txt"
        self.install(error="download failed:", timeout=5, FLEA_INSTALL_TIMEOUT_SEC="2")
        self.assertEqual(self.server.requests, [self.server.stall_path])
        self.server.release_stall.set()
        self.server.stall_path = None
        self.server.release(STABLE, latest=True)
        self.install(timeout=5)
        self.check_current(STABLE)

    def test_uninstall_cleans_versions_and_preserves_unrelated_files(self):
        stable = self.stable()
        (self.bin / "other").write_text("keep")
        (self.bin / "foreign").symlink_to("other")
        (self.data / "settings").write_text("keep")
        self.install("--uninstall")
        self.assertFalse(os.path.lexists(self.current))
        self.assertFalse(os.path.lexists(self.launcher))
        self.assertFalse(os.path.lexists(self.bin / "flea-gui"))
        self.assertFalse(stable.parent.exists())
        self.assertEqual((self.bin / "other").read_text(), "keep")
        self.assertEqual(os.readlink(self.bin / "foreign"), "other")
        self.assertEqual((self.data / "settings").read_text(), "keep")

    def test_stable_feed_override_and_relocated_prefix(self):
        self.server.release(STABLE, channel="stable")
        prefix = self.temp / "original prefix"
        self.install("--prefix", str(prefix), FLEA_INSTALL_FEED_URL=f"{self.base}/download/update-feed/stable.json")
        relocated = prefix.rename(self.temp / "moved prefix")
        self.assertEqual(
            subprocess.check_output([relocated / "bin/flea", "--version"], text=True).strip(), STABLE,
        )
        self.install("--uninstall", "--prefix", str(relocated))
        self.assertFalse(os.path.lexists(relocated / "bin/flea"))

    def reject_stable_feed(self, version, error, **fields):
        self.server.release(version, channel="stable")
        path = "/releases/download/update-feed/stable.json"
        feed = json.loads(self.server.assets[path])
        self.server.assets[path] = json.dumps(feed | fields).encode()
        self.install("--stable", error=error, FLEA_INSTALL_FEED_URL=f"{self.base}/download/update-feed/stable.json")
        self.assertEqual(self.server.requests, [path])
        self.assertFalse(os.path.lexists(self.current))

    def test_stable_feed_rejects_the_wrong_channel(self):
        self.reject_stable_feed(STABLE, "invalid release feed", channel="nightly")

    def test_stable_feed_rejects_the_wrong_tag_name(self):
        self.reject_stable_feed(STABLE, "invalid release feed", tag_name=f"v{NIGHTLY}")

    def test_stable_feed_rejects_a_nightly_version(self):
        self.reject_stable_feed(NIGHTLY, "invalid stable version in release feed")

    def test_uninstall_keeps_a_foreign_launcher_and_unmarked_version(self):
        self.stable()
        (self.bin / "flea-gui").unlink()
        (self.bin / "flea-gui").symlink_to("foreign")
        unrelated = self.data / "versions/1.2.3"
        unrelated.mkdir()
        (unrelated / "other").write_text("keep")
        self.install("--uninstall")
        self.assertEqual(os.readlink(self.bin / "flea-gui"), "foreign")
        self.assertEqual((unrelated / "other").read_text(), "keep")

    def test_duplicate_checksum_fails_closed(self):
        self.server.release(STABLE, latest=True)
        sums = "/releases/latest/download/SHASUMS256.txt"
        self.server.assets[sums] *= 2
        self.install(error="exactly one valid checksum")
        self.assertFalse(os.path.lexists(self.current))

    def test_upgrade_without_gui_retires_the_managed_gui_link(self):
        self.stable()
        self.server.release(NIGHTLY, gui=False)
        self.install("--version", NIGHTLY)
        self.check_current(NIGHTLY)
        self.assertFalse(os.path.lexists(self.bin / "flea-gui"))

    def reject_archive_member(self, member):
        self.server.release(STABLE, extras=[(member, None)])
        self.install("--version", STABLE, error=f"unexpected archive member {member.name!r}")
        self.assertFalse(os.path.lexists(self.current))

    def test_archive_symlink_is_refused(self):
        member = tarfile.TarInfo(f"flea-{STABLE}-linux-{ARCH}/tools/escape")
        member.type = tarfile.SYMTYPE
        member.linkname = "../../../../escaped"
        self.reject_archive_member(member)

    def test_archive_parent_traversal_is_refused(self):
        self.reject_archive_member(tarfile.TarInfo(f"flea-{STABLE}-linux-{ARCH}/tools/../escaped"))

    def test_archive_wrong_root_is_refused(self):
        self.reject_archive_member(tarfile.TarInfo("wrong-root/unexpected"))

    def test_archive_duplicate_file_is_refused(self):
        member = tarfile.TarInfo(f"flea-{STABLE}-linux-{ARCH}/flea")
        self.server.release(STABLE, extras=[(member, None)])
        self.install("--version", STABLE, error="duplicate or symlinked archive path")
        self.assertFalse(os.path.lexists(self.current))

    def test_archive_hardlink_is_refused(self):
        root = f"flea-{STABLE}-linux-{ARCH}"
        member = tarfile.TarInfo(f"{root}/tools/hardlink")
        member.type = tarfile.LNKTYPE
        member.linkname = f"{root}/flea"
        self.reject_archive_member(member)

    def test_archive_limits_preserve_current(self):
        stable = self.stable()
        before = self.current.lstat().st_ino
        root = f"flea-{NIGHTLY}-linux-{ARCH}"
        many = ((tarfile.TarInfo(f"{root}/empty-{index}"), None) for index in range(4097))
        large = tarfile.TarInfo(f"{root}/oversized")
        large.size = 256 * 1024 * 1024 + 1

        class Zeros:
            def read(self, size):
                return bytes(size)

        for limit, extras in (("member", many), ("expanded byte", [(large, Zeros())])):
            with self.subTest(limit=limit):
                self.server.release(NIGHTLY, extras=extras)
                self.install("--version", NIGHTLY, error=f"archive exceeds {limit} limit")
                self.assertEqual(self.current.lstat().st_ino, before)
                self.check_current(STABLE)
                self.assertEqual(list(stable.parent.iterdir()), [stable])

    def test_launcher_rollback_preserves_foreign_gui(self):
        self.server.release(STABLE)
        self.bin.mkdir()
        gui = self.bin / "flea-gui"
        gui.write_text("foreign launcher")
        before = gui.stat()
        self.install("--version", STABLE, error=f"refusing to replace {gui}")
        self.assertEqual(list(self.bin.iterdir()), [gui])
        self.assertEqual(gui.read_text(), "foreign launcher")
        self.assertEqual(gui.stat().st_ino, before.st_ino)
        self.assertFalse(os.path.lexists(self.launcher))
        self.assertFalse(os.path.lexists(self.current))
        self.assertFalse((self.data / "versions" / STABLE).exists())

    def test_symlink_collision_keeps_prior_current_and_foreign_link(self):
        stable = self.stable()
        (self.bin / "flea-gui").unlink()
        (self.bin / "flea-gui").symlink_to("foreign")
        self.server.release(NIGHTLY)
        self.install("--version", NIGHTLY, error="refusing to replace")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])
        self.assertEqual(os.readlink(self.bin / "flea-gui"), "foreign")


if __name__ == "__main__":
    unittest.main(verbosity=2)
