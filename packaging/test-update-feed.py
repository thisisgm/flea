#!/usr/bin/env python3
"""Exercise the release feed generator through its command-line interface."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
VERSION = "0.5.2"
TAG = f"v{VERSION}"
SHA = "a" * 40
PUBLISHED_AT = "2026-12-17T12:34:56Z"
ASSETS = {
    f"linux-{arch}": {"name": f"flea-{TAG}-linux-{arch}.tar.gz", "sha256": digit * 64}
    for arch, digit in (("x86_64", "b"), ("aarch64", "c"))
}


class UpdateFeedTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.sums = root / "SHASUMS256.txt"
        self.sums.write_text(
            "".join(f"{asset['sha256']}  {asset['name']}\n" for asset in ASSETS.values()),
            encoding="ascii",
        )
        self.output = root / "stable.json"
        self.live_source = ROOT / "src/uimigrate.rs"

    def run_generator(self, *, source=None, version=VERSION, tag=TAG, sha=SHA, published_at=PUBLISHED_AT):
        return subprocess.run(
            [
                sys.executable, "-I", str(ROOT / "packaging/flea-update-feed"),
                version, tag, sha, published_at, self.sums, source or self.live_source, self.output,
            ],
            capture_output=True,
            text=True,
            check=False,
        )

    def assert_rejected(self, result, diagnostic):
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(diagnostic, result.stderr)
        self.assertFalse(self.output.exists())

    def test_live_migrations_produce_schema_one_stable_feed(self):
        result = self.run_generator()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(self.output.read_text(encoding="ascii")), {
            "schema_version": 1,
            "channel": "stable",
            "version": VERSION,
            "tag_name": TAG,
            "sha": SHA,
            "published_at": PUBLISHED_AT,
            "min_state_version": 4,
            "assets": ASSETS,
        })

    def source_with_entry(self, entry):
        source = self.output.with_name("uimigrate.rs")
        live = self.live_source.read_text(encoding="utf-8")
        anchor = "    (4.0, hide_0_4_0_rows),\n"
        self.assertEqual(live.count(anchor), 1)
        source.write_text(live.replace(anchor, anchor + f"    {entry}\n"), encoding="utf-8")
        return source

    def test_qualified_migration_raises_minimum_state_version(self):
        source = self.source_with_entry("(5.0, steps::hide_rows), // new migration")
        result = self.run_generator(source=source)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(self.output.read_text(encoding="ascii"))["min_state_version"], 5)

    def test_any_malformed_entry_rejects_the_feed(self):
        for entry in ("(5.5, foo),", "(5.0, foo(bar, baz)),", "(5.0, foo), malformed,"):
            with self.subTest(entry=entry):
                self.assert_rejected(
                    self.run_generator(source=self.source_with_entry(entry)), "invalid STEPS entry",
                )

    def test_empty_steps_rejects_the_feed(self):
        source = self.output.with_name("uimigrate.rs")
        source.write_text("const STEPS: &[(f64, Step)] = &[ // no migrations\n];\n", encoding="ascii")
        self.assert_rejected(self.run_generator(source=source), "STEPS has no entries")

    def test_missing_arch_digest_rejects_the_feed(self):
        first_line = self.sums.read_text(encoding="ascii").splitlines(keepends=True)[0]
        self.sums.write_text(first_line, encoding="ascii")
        self.assert_rejected(self.run_generator(), "missing sha256 for flea-v0.5.2-linux-aarch64.tar.gz")

    def test_invalid_or_duplicate_digest_rejects_the_feed(self):
        sums = self.sums.read_text(encoding="ascii")
        for content, diagnostic in (
            (sums.replace("c" * 64, "g" * 64), "invalid checksum line"),
            (sums + sums, "duplicate sha256"),
        ):
            with self.subTest(diagnostic=diagnostic):
                self.sums.write_text(content, encoding="ascii")
                self.assert_rejected(self.run_generator(), diagnostic)

    def test_invalid_release_metadata_rejects_the_feed(self):
        for arguments, diagnostic in (
            ({"version": "0.5"}, "invalid version"),
            ({"tag": "v0.5.3"}, "does not match version"),
            ({"sha": "a" * 39}, "invalid release sha"),
            ({"published_at": "2026-12-17"}, "invalid published_at"),
            ({"published_at": "2026-02-30T12:34:56Z"}, "day is out of range"),
        ):
            with self.subTest(arguments=arguments):
                self.assert_rejected(self.run_generator(**arguments), diagnostic)


if __name__ == "__main__":
    unittest.main()
