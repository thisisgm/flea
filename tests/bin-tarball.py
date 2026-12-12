#!/usr/bin/env python3
"""Exercise the binary tarball with release versions printed by native ELF fixtures."""

import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile
import unittest


REPO = Path(__file__).resolve().parent.parent
MANIFEST = REPO / "shelf/manifest.json"
ARCH = platform.machine()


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
        shutil.copy2(self.binary, self.scratch / "flea-gui")

    def repo_with_manifest(self, content):
        repo = self.scratch / "repo"
        repo.mkdir()
        for name in ("packaging", "shelf"):
            shutil.copytree(REPO / name, repo / name)
        for name in ("tools", "ui", "i18n"):
            (repo / name).symlink_to(REPO / name, target_is_directory=True)
        for name in ("LICENSE", "THIRD-PARTY-LICENSES.txt"):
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

    def test_stable_preserves_manifest_bytes(self):
        self.build_fixture(self.stable)
        self.stage(self.stable)
        self.assertEqual(self.staged_manifest(self.stable), self.original)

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
        self.assertEqual(
            self.archive_path(self.nightly).read_bytes(),
            self.archive_path(self.nightly, "second").read_bytes(),
        )

    def test_nightly_accepts_a_short_commit_suffix(self):
        version = f"{self.stable}-nightly.20261210.abcdef0"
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
