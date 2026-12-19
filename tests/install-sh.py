"""Exercise the Linux installer against a loopback HTTPS release server."""
from concurrent.futures import ThreadPoolExecutor
import fcntl
import json
import os
import subprocess
import tarfile
from time import monotonic
import unittest
from unittest.mock import patch

from install_sh_fixture import (
    ARCH, CHECKSUM_PATH, DRIP_CHUNKS, LONG_NAME, InstallerTestCase, Zeros, archive_usage, long_name_header,
    pax_sparse_member, scaled_curl,
)
from install_sh_desktop import DesktopFilesTest  # noqa: F401, unittest.main runs it with these


STABLE = "0.4.4"
NIGHTLY = "0.4.4-nightly.20261210.142"
DEFAULT_CONNECT_TIMEOUT_SEC = 15
DEFAULT_MAX_TIME_SEC = 300
DEFAULT_STALL_TIMEOUT_SEC = 30
MIN_TRANSFER_SPEED_BPS = 1024
SCALED_MAX_TIME_SEC = 10
SCALED_STALL_TIMEOUT_SEC = 1
STALL_ASSERT_MAX_ELAPSED_SEC = 5
PROGRESSING_TIMEOUT_SEC = 2
MAX_EXTENDED_HEADER_BYTES = 4096
MAX_ARCHIVE_MEMBERS = 4096
MAX_ARCHIVE_BYTES = 256 * 1024 * 1024


class InstallerTest(InstallerTestCase):
    def stable(self):
        self.server.release(STABLE, latest=True)
        self.install("--stable")
        return self.data / "versions" / STABLE

    def test_stable_install_and_reinstall(self):
        version = self.stable()
        self.check_current(STABLE)
        self.assertEqual(os.readlink(self.launcher), "../data/flea/current/bin/flea")
        self.assertTrue((self.bin / "flea-gui").is_symlink())
        self.assertTrue((self.bin / "flea-airdrop").is_symlink())
        self.assertTrue(os.access(version / "lib/flea/flea-airdropd", os.X_OK))
        self.assertTrue((version / "share/flea/packaging/airdrop/flea-airdropd.service").is_file())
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
        plaintext = self.start_server()
        http_url = f"http://127.0.0.1:{plaintext.server_port}/releases"
        for key in ("FLEA_INSTALL_BASE_URL", "FLEA_INSTALL_FEED_URL"):
            with self.subTest(key=key):
                for args in ((), ("--dry-run",)):
                    self.install(*args, error=f"{key} must start with https://", **{key: http_url})
        self.assertEqual(plaintext.accepts, 0)
        self.assertEqual(plaintext.requests, [])
        self.assertEqual(self.server.requests, [])
        self.assertEqual(self.current.lstat().st_ino, before)

    def test_version_ignores_an_unused_http_feed(self):
        self.server.release(STABLE)
        self.install("--version", STABLE, FLEA_INSTALL_FEED_URL="http://localhost:8080/feed.json")
        self.check_current(STABLE)

    def test_invalid_download_timeouts_are_refused(self):
        for value in ("", "0", "-1", str(DEFAULT_MAX_TIME_SEC + 1), "0.5", "99999999999999999999"):
            with self.subTest(value=value):
                self.install(error="FLEA_INSTALL_TIMEOUT_SEC must be an integer", FLEA_INSTALL_TIMEOUT_SEC=value)
        self.assertEqual(self.server.requests, [])

    def assert_curl_timing_flags(self, argv, connect, max_time, speed_limit, speed_time, path):
        self.assertEqual(argv[:-3], [
            "--disable", "--fail", "--silent", "--show-error", "--location",
            "--proto", "=https", "--proto-redir", "=https",
            "--connect-timeout", str(connect),
            "--max-time", str(max_time),
            "--speed-limit", str(speed_limit),
            "--speed-time", str(speed_time),
            "--output",
        ])
        self.assertTrue(argv[-3], f"empty output path: {argv!r}")
        self.assertEqual(argv[-2:], ["--", f"{self.base}{path.removeprefix('/releases')}"])

    def test_stalled_https_download_times_out_and_releases_lock(self):
        trace = self.temp / "curl-argv.json"
        curl_env = scaled_curl(trace, self.env["PATH"], {
            "--max-time": SCALED_MAX_TIME_SEC,
            "--speed-time": SCALED_STALL_TIMEOUT_SEC,
        }, self.addCleanup)
        self.server.stall_path = CHECKSUM_PATH
        with ThreadPoolExecutor(max_workers=1) as executor:
            started = monotonic()
            install = executor.submit(
                self.install, error="download timed out:",
                timeout=SCALED_MAX_TIME_SEC + STALL_ASSERT_MAX_ELAPSED_SEC, **curl_env,
            )
            self.assertTrue(self.server.stall_started.wait(STALL_ASSERT_MAX_ELAPSED_SEC), "no stalled GET")
            fd = os.open(self.data, os.O_RDONLY | os.O_DIRECTORY)
            try:
                with self.assertRaises(BlockingIOError):
                    fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
                install.result()
                elapsed = monotonic() - started
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            finally:
                os.close(fd)
        self.assert_curl_timing_flags(
            json.loads(trace.read_text(encoding="utf-8")),
            DEFAULT_CONNECT_TIMEOUT_SEC, DEFAULT_MAX_TIME_SEC,
            MIN_TRANSFER_SPEED_BPS, DEFAULT_STALL_TIMEOUT_SEC, CHECKSUM_PATH,
        )
        self.assertLess(elapsed, STALL_ASSERT_MAX_ELAPSED_SEC)
        self.assertEqual(self.server.requests, [CHECKSUM_PATH])
        self.server.stop_transfer.set()
        self.server.stall_path = None
        self.server.release(STABLE, latest=True)
        self.install(timeout=5)
        self.check_current(STABLE)

    def test_progressing_https_download_hits_total_deadline(self):
        # A colon in the trace path exercises scaled_curl's PATH-safe fallback on every run.
        trace_dir = self.temp / "trace:dir"
        trace_dir.mkdir()
        trace = trace_dir / "progressing-curl-argv.json"
        curl_env = scaled_curl(trace, self.env["PATH"], {}, self.addCleanup)
        self.server.drip_path = CHECKSUM_PATH
        self.install(
            error="download timed out:", timeout=8,
            FLEA_INSTALL_TIMEOUT_SEC=f"{PROGRESSING_TIMEOUT_SEC:03}", **curl_env,
        )
        self.server.stop_transfer.set()
        self.assert_curl_timing_flags(
            json.loads(trace.read_text(encoding="utf-8")),
            PROGRESSING_TIMEOUT_SEC, PROGRESSING_TIMEOUT_SEC,
            MIN_TRANSFER_SPEED_BPS, PROGRESSING_TIMEOUT_SEC, CHECKSUM_PATH,
        )
        self.assertEqual(self.server.requests, [CHECKSUM_PATH])
        self.assertGreater(self.server.drip_chunks_sent, 1)
        self.assertLess(self.server.drip_chunks_sent, DRIP_CHUNKS)

    def test_missing_https_asset_reports_download_failure(self):
        result = self.install(error="download failed:")
        self.assertIn("returned error: 404", result.stderr)
        self.assertNotIn("download timed out:", result.stderr)
        self.assertEqual(self.server.requests, [CHECKSUM_PATH])

    def test_uninstall_cleans_versions_and_preserves_unrelated_files(self):
        stable = self.stable()
        (self.bin / "other").write_text("keep")
        (self.bin / "foreign").symlink_to("other")
        (self.data / "settings").write_text("keep")
        overrides = {"FLEA_INSTALL_BASE_URL": "http://localhost:8080", "FLEA_INSTALL_TIMEOUT_SEC": "0"}
        requests = self.server.requests.copy()
        self.install("--uninstall", "--dry-run", **overrides)
        self.check_current(STABLE)
        self.assertTrue((self.bin / "flea-gui").is_symlink())
        self.install("--uninstall", **overrides)
        self.assertEqual(self.server.requests, requests)
        self.assertFalse(os.path.lexists(self.current))
        self.assertFalse(os.path.lexists(self.launcher))
        self.assertFalse(os.path.lexists(self.bin / "flea-gui"))
        self.assertFalse(os.path.lexists(self.bin / "flea-airdrop"))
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
        self.server.assets[CHECKSUM_PATH] *= 2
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

    def test_pax_long_name_is_installed(self):
        self.server.release(STABLE, archive_format=tarfile.PAX_FORMAT)
        self.install("--version", STABLE)
        self.assertEqual((self.current / "share/flea/ui" / LONG_NAME).read_bytes(), b"long name\n")

    def reject_pax_sparse_member(self, format_version):
        self.stable()
        before = self.current.lstat().st_ino
        name = f"flea-{NIGHTLY}-linux-{ARCH}/ui/sparse"
        self.server.release(NIGHTLY, archive_format=tarfile.PAX_FORMAT, extras=[pax_sparse_member(name, format_version)])
        self.install("--version", NIGHTLY, error="unexpected sparse archive member")
        self.assertEqual(self.current.lstat().st_ino, before)
        self.check_current(STABLE)

    def test_pax_sparse_00_member_is_refused(self):
        self.reject_pax_sparse_member("0.0")

    def test_pax_sparse_01_member_is_refused(self):
        self.reject_pax_sparse_member("0.1")

    def test_pax_sparse_10_member_is_refused(self):
        self.reject_pax_sparse_member("1.0")

    def test_oversized_gnu_long_name_header_is_refused(self):
        path = f"flea-{STABLE}-linux-{ARCH}/ui/extra"
        header = long_name_header("././@LongLink", path, size=MAX_EXTENDED_HEADER_BYTES + 1)
        self.server.release(STABLE, extras=[header, (tarfile.TarInfo(path), None)])
        self.install("--version", STABLE, error="unexpected archive member '././@LongLink'")

    def test_nested_extended_header_is_refused(self):
        path = f"flea-{STABLE}-linux-{ARCH}/ui/extra"
        headers = [long_name_header(name, path) for name in ("././@LongLink", "nested-long-name")]
        self.server.release(STABLE, extras=[*headers, (tarfile.TarInfo(path), None)])
        self.install("--version", STABLE, error="unexpected archive member 'nested-long-name'")

    def test_archive_member_limit_boundary(self):
        stable = self.stable()
        base_members, _ = archive_usage(NIGHTLY)
        remaining = MAX_ARCHIVE_MEMBERS - base_members
        members = [(tarfile.TarInfo(f"flea-{NIGHTLY}-linux-{ARCH}/ui/empty-{i}"), None) for i in range(remaining + 1)]
        self.server.release(NIGHTLY, extras=members)
        self.install("--version", NIGHTLY, error="archive exceeds member limit")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])
        self.server.release(NIGHTLY, extras=members[:-1])
        self.install("--version", NIGHTLY)
        self.check_current(NIGHTLY)
        self.assertTrue((self.current / f"share/flea/ui/empty-{remaining - 1}").is_file())

    def test_archive_expanded_byte_limit_boundary_and_aggregate(self):
        stable = self.stable()
        _, base_bytes = archive_usage(NIGHTLY)
        first = MAX_ARCHIVE_BYTES // 2
        for second in (first + 1, first - base_bytes + 1, first - base_bytes):
            with self.subTest(second=second):
                members = [tarfile.TarInfo(f"flea-{NIGHTLY}-linux-{ARCH}/ui/payload-{i}") for i in (1, 2)]
                members[0].size, members[1].size = first, second
                self.server.release(NIGHTLY, extras=[(member, Zeros()) for member in members])
                if first + second + base_bytes == MAX_ARCHIVE_BYTES:
                    self.install("--version", NIGHTLY)
                    self.check_current(NIGHTLY)
                    self.assertEqual((self.current / "share/flea/ui/payload-2").stat().st_size, second)
                    continue
                self.install("--version", NIGHTLY, error="archive exceeds expanded byte limit")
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


    def test_scaled_curl_fallback_honors_temp_root(self):
        trace = self.temp / "trace:dir" / "argv.json"
        with __import__("tempfile").TemporaryDirectory(prefix="flea-exec-tmp.", dir="/tmp") as exec_tmp:
            colon_tmp = os.path.join(exec_tmp, "build:42")
            os.mkdir(colon_tmp)
            for root, expected_parent in ((exec_tmp, exec_tmp), (colon_tmp, "/tmp")):
                cleanups = []
                with patch("install_sh_fixture.tempfile.gettempdir", return_value=root):
                    env = scaled_curl(trace, self.env["PATH"], {}, cleanups.append)
                wrapper_dir = env["PATH"].split(os.pathsep)[0]
                self.assertEqual(os.path.dirname(wrapper_dir), expected_parent)
                self.assertTrue(os.path.isdir(wrapper_dir))
                for fn in cleanups:
                    fn()
                self.assertFalse(os.path.exists(wrapper_dir))


if __name__ == "__main__":
    unittest.main(verbosity=2)
