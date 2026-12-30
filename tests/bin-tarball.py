#!/usr/bin/env python3
"""Exercise the binary tarball with release versions printed by native ELF fixtures."""

from configparser import ConfigParser
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import unittest
from xml.etree import ElementTree


REPO = Path(__file__).resolve().parent.parent
MANIFEST = REPO / "shelf/manifest.json"
DESKTOP = REPO / "packaging/com.thisisgm.flea.desktop"
METAINFO = REPO / "packaging/com.thisisgm.flea.metainfo.xml"
ARCH = platform.machine()


class AppStreamMetainfo(unittest.TestCase):
    def test_component_matches_desktop_entry_and_package_version(self):
        # Sample input: <component type="desktop-application"><id>com.thisisgm.flea</id></component>
        component = ElementTree.parse(METAINFO).getroot()
        self.assertEqual(component.tag, "component")
        self.assertEqual(component.get("type"), "desktop-application")
        self.assertEqual(component.findtext("id"), DESKTOP.stem)

        desktop = ConfigParser(interpolation=None)
        desktop.optionxform = str
        # Sample input: [Desktop Entry]\nExec=flea --gui %u
        desktop.read(DESKTOP, encoding="utf-8")
        entry = desktop["Desktop Entry"]
        self.assertEqual(component.findtext("name"), entry["Name"])
        self.assertEqual(component.findtext("summary"), entry["Comment"])
        self.assertEqual(component.findtext("launchable[@type='desktop-id']"), DESKTOP.name)
        self.assertEqual(component.findtext("provides/binary"), "flea")
        # Sample input: Exec=flea --gui %u
        self.assertEqual(entry["Exec"].split()[0], "flea")
        self.assertEqual(entry["Exec"].split()[-1], "%u")
        mimes = [m for m in entry["MimeType"].split(";") if m]
        self.assertEqual(mimes, ["inode/directory", "x-scheme-handler/trash"])

        fields = {
            "developer[@id='com.thisisgm']/name": "GM",
            "metadata_license": "CC0-1.0",
            "project_license": "MIT",
            "url[@type='homepage']": "https://github.com/thisisgm/flea",
            "url[@type='bugtracker']": "https://github.com/thisisgm/flea/issues",
            "url[@type='vcs-browser']": "https://github.com/thisisgm/flea",
        }
        for field, value in fields.items():
            with self.subTest(field=field):
                self.assertEqual(component.findtext(field), value)

        self.assertTrue(component.findtext("description/p", "").strip())
        self.assertTrue(component.findtext("description/ul/li", "").strip())
        self.assertIsNotNone(component.find("content_rating[@type='oars-1.1']"))
        self.assertIsNone(component.find(".//custom"))

        with (REPO / "Cargo.toml").open("rb") as cargo:
            # Sample input: [package]\nversion = "0.4.4"
            version = tomllib.load(cargo)["package"]["version"]
        release = component.find("releases/release")
        self.assertIsNotNone(release)
        self.assertEqual(release.get("version"), version)
        for recipe in ("PKGBUILD", "packaging/flea-bin/PKGBUILD"):
            with self.subTest(recipe=recipe):
                # Sample input: pkgver=0.4.4
                self.assertRegex((REPO / recipe).read_text(), rf"(?m)^pkgver={re.escape(version)}$")


class BinTarball(unittest.TestCase):
    def setUp(self):
        self.scratch = Path(self.enterContext(tempfile.TemporaryDirectory(
            prefix="flea-bin-tarball-test.", dir="/tmp",
        )))
        (self.scratch / ".flea-release-owned").touch()
        self.original = MANIFEST.read_bytes()
        self.addCleanup(lambda: self.assertEqual(MANIFEST.read_bytes(), self.original))
        self.stable = json.loads(self.original)["version"]
        self.nightly = f"{self.stable}-nightly.20261210.142"
        self.version_line = f'  "version": "{self.stable}",\n'.encode()
        self.binary = self.scratch / "flea"
        self.env = dict(os.environ, SOURCE_DATE_EPOCH="1", TMPDIR=str(self.scratch))

    def build_fixture(self, version):
        subprocess.run(
            ["cc", "-x", "c", "-o", self.binary, "-"],
            input=f"#include <stdio.h>\nint main(void) {{ puts({json.dumps(version)}); return 0; }}\n",
            text=True, check=True,
        )
        for name in ("flea-gui", "flea-airdrop", "flea-airdropd"):
            shutil.copy2(self.binary, self.scratch / name)

    def test_airdrop_binaries_and_service_files_ship_together(self):
        self.build_fixture(self.stable)
        self.stage(self.stable)
        root = f"flea-{self.stable}-linux-{ARCH}"
        with tarfile.open(self.archive_path(self.stable)) as archive:
            for name in ("flea-airdrop", "flea-airdropd"):
                self.assertTrue(archive.getmember(f"{root}/{name}").mode & 0o111)
            for path in (REPO / "packaging/airdrop").iterdir():
                with archive.extractfile(f"{root}/packaging/airdrop/{path.name}") as entry:
                    self.assertEqual(entry.read(), path.read_bytes())

    @unittest.skipUnless(shutil.which("dpkg-deb"), "dpkg-deb is unavailable")
    def test_debian_package_installs_both_airdrop_binaries_and_matching_daemon_paths(self):
        self.build_fixture(self.stable)
        self.stage(self.stable)
        with tarfile.open(self.archive_path(self.stable)) as archive:
            archive.extractall(self.scratch, filter="data")
        release = self.scratch / f"flea-{self.stable}-linux-{ARCH}"
        out = self.scratch / "deb"
        built = subprocess.run(
            [REPO / "packaging/flea-deb", release, self.stable, ARCH, out],
            env=self.env, capture_output=True, text=True,
        )
        self.assertEqual(built.returncode, 0, built.stderr)
        package, = out.glob("*.deb")
        depends = subprocess.check_output(
            ["dpkg-deb", "--field", package, "Depends"], text=True,
        )
        for dep in (
            "libegl1",
            "libwayland-egl1",
            "libwayland-cursor0",
            "fontconfig",
            "xdg-utils",
            "shared-mime-info",
            "hicolor-icon-theme",
            "util-linux",
        ):
            self.assertIn(dep, depends)
        recommends = subprocess.check_output(
            ["dpkg-deb", "--field", package, "Recommends"], text=True,
        )
        self.assertIn("mesa-vulkan-drivers", recommends)
        install_root = self.scratch / "deb-root"
        subprocess.run(["dpkg-deb", "--extract", package, install_root], check=True)
        for path in ("usr/bin/flea-airdrop", "usr/lib/flea/flea-airdropd"):
            self.assertTrue(os.access(install_root / path, os.X_OK), path)
        for unit, expected in (
            ("usr/lib/systemd/system/flea-airdropd.service", "ExecStart="),
            ("usr/share/dbus-1/system-services/com.thisisgm.flea.AirDrop.service", "Exec="),
        ):
            self.assertIn(expected + "/usr/lib/flea/flea-airdropd", (install_root / unit).read_text())
        for path in (
            "usr/share/dbus-1/system.d/com.thisisgm.flea.AirDrop.conf",
            "usr/share/polkit-1/actions/com.thisisgm.flea.airdrop.policy",
            "usr/lib/systemd/network/10-flea-awdl0.link",
            "usr/lib/NetworkManager/conf.d/90-flea-airdrop-unmanaged.conf",
        ):
            self.assertTrue((install_root / path).is_file(), path)

    def repo_with_manifest(self, content):
        repo = self.scratch / "repo"
        repo.mkdir()
        for name in ("packaging", "shelf"):
            shutil.copytree(REPO / name, repo / name)
        for name in ("tools", "ui", "i18n", "examples"):
            (repo / name).symlink_to(REPO / name, target_is_directory=True)
        for name in ("Makefile", "LICENSE", "THIRD-PARTY-LICENSES.txt"):
            shutil.copy2(REPO / name, repo / name)
        (repo / "shelf/manifest.json").write_bytes(content)
        return repo

    def stage(self, version, outdir="out", *, repo=REPO, check=True):
        result = subprocess.run(
            [repo / "packaging/flea-bin-tarball", self.binary, version, ARCH, self.scratch / outdir],
            env=self.env, capture_output=True, text=True,
        )
        self.assertFalse(list(self.scratch.glob("flea-bin-tarball.*")))
        if check:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result

    def archive_path(self, version, outdir="out"):
        return self.scratch / outdir / f"flea-v{version}-linux-{ARCH}.tar.gz"

    def staged_manifest(self, version):
        root = f"flea-{version}-linux-{ARCH}"
        with tarfile.open(self.archive_path(version)) as archive:
            with archive.extractfile(f"{root}/shelf/manifest.json") as manifest:
                return manifest.read()

    def assert_staged_metainfo(self, version):
        root = f"flea-{version}-linux-{ARCH}"
        # Sample input: flea-v0.4.4-linux-x86_64.tar.gz contains flea-0.4.4-linux-x86_64/packaging/com.thisisgm.flea.metainfo.xml
        with tarfile.open(self.archive_path(version)) as archive:
            member = archive.getmember(f"{root}/packaging/{METAINFO.name}")
            self.assertTrue(member.isfile())
            self.assertEqual(member.mode, 0o644)
            with archive.extractfile(member) as metainfo:
                self.assertEqual(metainfo.read(), METAINFO.read_bytes())

    def test_stable_preserves_manifest_and_metainfo_bytes(self):
        self.build_fixture(self.stable)
        self.stage(self.stable)
        self.assertEqual(self.staged_manifest(self.stable), self.original)
        self.assert_staged_metainfo(self.stable)

    def test_helpers_ship_with_their_python_modules(self):
        self.build_fixture(self.stable)
        self.stage(self.stable)
        root = f"flea-{self.stable}-linux-{ARCH}/tools"
        modules = ("flea_helper.py", "flea_portal_request.py",
                   "flea_udisks_properties.py", "flea_udisks_volume.py")
        with tarfile.open(self.archive_path(self.stable)) as archive:
            for name in modules:
                self.assertEqual(archive.getmember(f"{root}/{name}").mode, 0o644)

    def test_nightly_stamps_only_the_staged_manifest_and_is_reproducible(self):
        self.build_fixture(self.nightly)
        self.stage(self.nightly)
        self.stage(self.nightly, "second")
        expected = self.original.replace(
            self.version_line,
            f'  "version": "{self.nightly}",\n'.encode(),
            1,
        )
        self.assertEqual(self.staged_manifest(self.nightly), expected)
        self.assert_staged_metainfo(self.nightly)
        self.assertEqual(
            self.archive_path(self.nightly).read_bytes(),
            self.archive_path(self.nightly, "second").read_bytes(),
        )

    def test_nightly_accepts_run_boundaries_and_short_commits(self):
        for stamp in ("1", "999999", "1234567", "0123456", "ABCdef0"):
            with self.subTest(stamp=stamp):
                version = f"{self.stable}-nightly.20261210.{stamp}"
                self.build_fixture(version)
                self.stage(version)
                self.assertEqual(json.loads(self.staged_manifest(version))["version"], version)

    def test_nightly_rejects_manifest_without_a_version(self):
        repo = self.repo_with_manifest(self.original.replace(self.version_line, b"", 1))
        self.build_fixture(self.nightly)
        result = self.stage(self.nightly, repo=repo, check=False)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("expected one version line in the shelf manifest, found 0", result.stderr)
        self.assertFalse((self.scratch / "out").exists())

    def test_nightly_rejects_manifest_with_two_versions(self):
        repo = self.repo_with_manifest(self.original.replace(self.version_line, self.version_line * 2, 1))
        self.build_fixture(self.nightly)
        result = self.stage(self.nightly, repo=repo, check=False)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("expected one version line in the shelf manifest, found 2", result.stderr)
        self.assertFalse((self.scratch / "out").exists())

    def test_nightly_preserves_manifest_without_trailing_newline(self):
        content = self.original.removesuffix(b"\n")
        repo = self.repo_with_manifest(content)
        self.build_fixture(self.nightly)
        self.stage(self.nightly, repo=repo)
        expected = content.replace(self.version_line, f'  "version": "{self.nightly}",\n'.encode(), 1)
        self.assertEqual(self.staged_manifest(self.nightly), expected)

    def test_invalid_versions_stop_before_staging(self):
        self.build_fixture(self.stable)
        for version in (
            "", "../1.2.3", "1.2.3/../../escape", "1.2.3 nightly", "1.2.3.4",
            "1.2.3\n", "1.2.3-nightly.2026121.42", "1.2.3-nightly.20261210.abcdef",
            "1.2.3-nightly.20261210.", "1.2.3-nightly.20261210.42.1",
            "1.2.3-nightly.20261210.0", "1.2.3-nightly.20261210.09",
            "1.2.3-nightly.20261210.12345678",
        ):
            with self.subTest(version=version):
                result = self.stage(version, check=False)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertIn("is not X.Y.Z", result.stderr)
        self.assertFalse((self.scratch / "out").exists())

    def test_binary_version_must_match_requested_version(self):
        self.build_fixture(self.stable)
        result = self.stage(self.nightly, check=False)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("the binary prints", result.stderr)
        self.assertFalse((self.scratch / "out").exists())

    def test_manifest_version_must_match_requested_base_version(self):
        repo = self.repo_with_manifest(self.original.replace(self.version_line, b'  "version": "0.0.0",\n', 1))
        for version in (self.stable, self.nightly):
            with self.subTest(version=version):
                self.build_fixture(version)
                result = self.stage(version, repo=repo, check=False)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(f"the shelf manifest says '0.0.0', the tarball base says '{self.stable}'", result.stderr)
                self.assertFalse((self.scratch / "out").exists())

    def test_source_tarball_still_rejects_nightly(self):
        result = subprocess.run(
            [REPO / "packaging/flea-source-tarball", f"v{self.nightly}", self.scratch / "out"],
            capture_output=True, text=True, env=self.env,
        )
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("is not vX.Y.Z", result.stderr)


if __name__ == "__main__":
    unittest.main()
