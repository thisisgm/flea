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
        self.binary = self.scratch / "flea"
        self.env = dict(os.environ, SOURCE_DATE_EPOCH="1", TMPDIR=str(self.scratch))

    def build_fixture(self, version):
        subprocess.run(
            ["cc", "-x", "c", "-o", self.binary, "-"],
            input=f"#include <stdio.h>\nint main(void) {{ puts({json.dumps(version)}); return 0; }}\n",
            text=True, check=True,
        )
        shutil.copy2(self.binary, self.scratch / "flea-gui")

    def stage(self, version, outdir="out", *, check=True):
        return subprocess.run(
            [REPO / "packaging/flea-bin-tarball", self.binary, version, ARCH, self.scratch / outdir],
            env=self.env, capture_output=True, text=True, check=check,
        )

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

    def test_nightly_stamps_only_the_staged_manifest_and_is_reproducible(self):
        self.build_fixture(self.nightly)
        self.stage(self.nightly)
        self.assertFalse(list(self.scratch.glob("flea-bin-tarball.*")))
        self.stage(self.nightly, "second")
        self.assertFalse(list(self.scratch.glob("flea-bin-tarball.*")))
        expected = self.original.replace(
            f'  "version": "{self.stable}",'.encode(),
            f'  "version": "{self.nightly}",'.encode(),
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

    def test_source_tarball_still_rejects_nightly(self):
        result = subprocess.run(
            [REPO / "packaging/flea-source-tarball", f"v{self.nightly}", self.scratch / "out"],
            capture_output=True, text=True, env=self.env,
        )
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("is not vX.Y.Z", result.stderr)


if __name__ == "__main__":
    unittest.main()
