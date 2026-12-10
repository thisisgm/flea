"""Exercise the Linux installer against a loopback release server."""
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import platform
import subprocess
import tarfile
import tempfile
import threading
import unittest


INSTALLER = Path(__file__).resolve().parents[1] / "packaging/install.sh"
ARCH = platform.machine()
STABLE = "0.4.4"
NIGHTLY = "0.4.4-nightly.20261210.142"


class ReleaseHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        payload = self.server.assets.get(self.path)
        if payload is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *args):
        pass


def make_archive(version, *, broken=False, extra_member=None, gui=True):
    output = io.BytesIO()
    binary = (
        "#!/bin/sh\n"
        'test "$1" = --version || exit 2\n'
        'if [ -n "${EXPECTED_CURRENT:-}" ]; then\n'
        '    test "$(readlink "$TEST_DATA/current")" = "$EXPECTED_CURRENT" || exit 3\n'
        "fi\n"
        + ("exit 4\n" if broken else f"printf '%s\\n' '{version}'\n")
    ).encode()
    files = {
        "flea": binary,
        "LICENSE": b"license\n",
        "THIRD-PARTY-LICENSES.txt": b"third-party licenses\n",
        "ui/boot/shell.qml": b"Item {}\n",
        "ui/qmldir": b"module Flea\n",
        "i18n/en/flea.json": b"{}\n",
        "shelf/manifest.json": b"{}\n",
        "packaging/com.thisisgm.flea.desktop": b"[Desktop Entry]\n",
        "tools/flea-udisks": b"#!/bin/sh\n",
        "tools/flea-gio-auth": b"#!/bin/sh\n",
        "tools/flea-mpris": b"#!/bin/sh\n",
        "tools/flea-filemanager1": b"#!/bin/sh\n",
        "tools/flea-portal": b"#!/bin/sh\n",
    }
    if gui:
        files["flea-gui"] = binary
    root = f"flea-{version}-linux-{ARCH}"
    with tarfile.open(fileobj=output, mode="w:gz") as archive:
        directories = {root}
        # Sample input: ui/boot/shell.qml has two parent directories inside the release root.
        for name in files:
            directories.update(str(parent) for parent in (Path(root) / name).parents if parent != Path("."))
        # Sample input: flea-0.4.4-linux-x86_64/ui/boot is an explicit directory header.
        for directory in sorted(directories):
            member = tarfile.TarInfo(directory)
            member.type = tarfile.DIRTYPE
            member.mode = 0o755
            archive.addfile(member)
        # Sample input: tools/flea-gio-auth is a regular executable.
        for name, content in files.items():
            member = tarfile.TarInfo(f"{root}/{name}")
            member.size = len(content)
            member.mode = 0o755 if content.startswith(b"#!") else 0o644
            archive.addfile(member, io.BytesIO(content))
        if extra_member is not None:
            archive.addfile(extra_member)
    return output.getvalue()


class InstallerTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="flea-install-test.")
        self.addCleanup(temp.cleanup)
        self.temp = Path(temp.name)
        (self.temp / ".flea-test-sandbox").touch()
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), ReleaseHandler)
        self.addCleanup(self.server.server_close)
        self.server.assets = {}
        self.server.requests = []
        worker = threading.Thread(target=self.server.serve_forever, daemon=True)
        worker.start()
        self.addCleanup(worker.join)
        self.addCleanup(self.server.shutdown)
        self.base = f"http://127.0.0.1:{self.server.server_port}/releases"
        self.env = {
            "HOME": str(self.temp / "home"),
            "XDG_DATA_HOME": str(self.temp / "data"),
            "FLEA_BIN_DIR": str(self.temp / "bin"),
            "TMPDIR": str(self.temp / "tmp"),
            "FLEA_INSTALL_BASE_URL": self.base,
            "PATH": os.environ["PATH"],
            "LC_ALL": "C",
            "PYTHONDONTWRITEBYTECODE": "1",
        }
        Path(self.env["TMPDIR"]).mkdir()
        self.data = Path(self.env["XDG_DATA_HOME"]) / "flea"
        self.bin = Path(self.env["FLEA_BIN_DIR"])
        self.current = self.data / "current"
        self.launcher = self.bin / "flea"

    def release(self, version, *, latest=False, channel=None, tampered=False, **options):
        archive = make_archive(version, **options)
        asset = f"flea-v{version}-linux-{ARCH}.tar.gz"
        digest = hashlib.sha256(archive).hexdigest()
        root = f"/releases/download/v{version}"
        sums = f"{digest}  {asset}\n".encode()
        self.server.assets[f"{root}/{asset}"] = b"tampered" + archive if tampered else archive
        self.server.assets[f"{root}/SHASUMS256.txt"] = sums
        if latest:
            self.server.assets["/releases/latest/download/SHASUMS256.txt"] = sums
        if channel:
            self.server.assets[f"/releases/download/update-feed/{channel}.json"] = json.dumps({
                "schema_version": 1,
                "channel": channel,
                "version": version,
                "tag_name": f"v{version}",
                "assets": {f"linux-{ARCH}": {"name": asset, "sha256": digest}},
            }).encode()

    def install(self, *args, error=None, **env):
        result = subprocess.run(
            [INSTALLER, *args], env=self.env | env, capture_output=True, text=True, timeout=20,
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
        self.release(STABLE, latest=True)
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
        self.release(NIGHTLY, channel="nightly")
        self.install("--nightly", EXPECTED_CURRENT=f"versions/{STABLE}", TEST_DATA=str(self.data))
        self.check_current(NIGHTLY)
        self.assertTrue(stable.is_dir())
        self.assertEqual(self.launcher.lstat().st_ino, launcher.st_ino)

    def test_tampered_archive_preserves_current(self):
        stable = self.stable()
        self.release(NIGHTLY, channel="nightly", tampered=True)
        self.install("--nightly", error="SHA-256 verification failed")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])

    def test_broken_binary_preserves_current(self):
        stable = self.stable()
        self.release(NIGHTLY, broken=True)
        self.install("--version", NIGHTLY, error="smoke test failed")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])

    def test_dry_run_leaves_files_and_network_untouched(self):
        before = sorted(self.temp.rglob("*"))
        self.install("--nightly", "--dry-run")
        self.install("--uninstall", "--dry-run")
        self.assertEqual(sorted(self.temp.rglob("*")), before)
        self.assertEqual(self.server.requests, [])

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
        self.release(STABLE, channel="stable")
        prefix = self.temp / "original prefix"
        self.install("--prefix", str(prefix), FLEA_INSTALL_FEED_URL=f"{self.base}/download/update-feed/stable.json")
        relocated = prefix.rename(self.temp / "moved prefix")
        self.assertEqual(
            subprocess.check_output([relocated / "bin/flea", "--version"], text=True).strip(), STABLE,
        )
        self.install("--uninstall", "--prefix", str(relocated))
        self.assertFalse(os.path.lexists(relocated / "bin/flea"))

    def reject_stable_feed(self, version, error, **fields):
        self.release(version, channel="stable")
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
        self.release(STABLE, latest=True)
        sums = "/releases/latest/download/SHASUMS256.txt"
        self.server.assets[sums] *= 2
        self.install(error="exactly one valid checksum")
        self.assertFalse(os.path.lexists(self.current))

    def test_upgrade_without_gui_retires_the_managed_gui_link(self):
        self.stable()
        self.release(NIGHTLY, gui=False)
        self.install("--version", NIGHTLY)
        self.check_current(NIGHTLY)
        self.assertFalse(os.path.lexists(self.bin / "flea-gui"))

    def reject_archive_member(self, member):
        self.release(STABLE, extra_member=member)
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

    def test_archive_hardlink_is_refused(self):
        root = f"flea-{STABLE}-linux-{ARCH}"
        member = tarfile.TarInfo(f"{root}/tools/hardlink")
        member.type = tarfile.LNKTYPE
        member.linkname = f"{root}/flea"
        self.reject_archive_member(member)

    def test_launcher_rollback_preserves_foreign_gui(self):
        self.release(STABLE)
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
        self.release(NIGHTLY)
        self.install("--version", NIGHTLY, error="refusing to replace")
        self.check_current(STABLE)
        self.assertEqual(list(stable.parent.iterdir()), [stable])
        self.assertEqual(os.readlink(self.bin / "flea-gui"), "foreign")


if __name__ == "__main__":
    unittest.main(verbosity=2)
