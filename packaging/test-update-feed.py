#!/usr/bin/env python3
"""Exercise feed generation and nightly checks through the command-line interface."""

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
NIGHTLY = f"{VERSION}-nightly.20261217.142"
GENERATOR = [sys.executable, "-B", "-I", str(ROOT / "packaging/flea-update-feed")]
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

    def run_generator(self, *, source=None, version=VERSION, tag=TAG, sha=SHA,
                      published_at=PUBLISHED_AT, channel=None):
        options = ["--channel", channel] if channel else []
        return subprocess.run(
            [
                *GENERATOR, *options,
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

    def test_nightly_feed_uses_the_release_names_and_digests(self):
        for version in (
            NIGHTLY,
            "18446744073709551615.0.0-nightly.20000229.999999",
            f"{VERSION}-nightly.00010101.AbCdEf0",
            f"{VERSION}-nightly.20261217.0123456",
        ):
            with self.subTest(version=version):
                tag = f"v{version}"
                assets = {
                    key: dict(asset, name=asset["name"].replace(TAG, tag))
                    for key, asset in ASSETS.items()
                }
                self.sums.write_text(
                    "".join(f"{asset['sha256']}  {asset['name']}\n" for asset in assets.values()),
                    encoding="ascii",
                )
                self.output = self.output.with_name("nightly.json")
                result = self.run_generator(channel="nightly", version=version, tag=tag)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(self.output.read_text(encoding="ascii")), {
                    "schema_version": 1,
                    "channel": "nightly",
                    "version": version,
                    "tag_name": tag,
                    "sha": SHA,
                    "published_at": PUBLISHED_AT,
                    "min_state_version": 4,
                    "assets": assets,
                })

    def test_invalid_nightly_versions_are_rejected(self):
        for version in (
            VERSION,
            "00.5.2-nightly.20261217.142",
            "18446744073709551616.5.2-nightly.20261217.142",
            f"{VERSION}-nightly.2026121.142",
            f"{VERSION}-nightly.00000101.142",
            f"{VERSION}-nightly.21000229.142",
            f"{VERSION}-nightly.20260431.142",
            f"{VERSION}-nightly.20261301.142",
            f"{VERSION}-nightly.20261217.0",
            f"{VERSION}-nightly.20261217.09",
            f"{VERSION}-nightly.20261217.12345678",
            f"{VERSION}-nightly.20261217.abcdefg",
            f"{VERSION}-nightly.20261217.abcdef",
            f"{VERSION}-nightly.20261217.142-1",
            f"{VERSION}-nightly.20261217.142\n",
            f"{VERSION}-nightly.20261217.\u0661",
        ):
            with self.subTest(version=version):
                self.assert_rejected(
                    self.run_generator(channel="nightly", version=version, tag=f"v{version}"),
                    "invalid version",
                )

    def test_version_must_match_nightly_channel_and_tag(self):
        for channel in (None, "stable"):
            with self.subTest(channel=channel):
                self.assert_rejected(
                    self.run_generator(channel=channel, version=NIGHTLY, tag=f"v{NIGHTLY}"),
                    "invalid version",
                )
        self.assert_rejected(
            self.run_generator(channel="nightly", version=NIGHTLY),
            "does not match version",
        )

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


class NightlyCheckTests(unittest.TestCase):
    def run_check(self, feed, *args):
        return subprocess.run(
            [*GENERATOR, "nightly-check", *args],
            input=feed, capture_output=True, text=True, check=False,
        )

    def check_feed(self, feed, flag, value, expected):
        result = self.run_check(feed, flag, value)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), expected)

    def check_releases(self, releases_json, *, version=NIGHTLY, feed=""):
        with tempfile.TemporaryDirectory() as directory:
            releases_path = Path(directory) / "releases.json"
            releases_path.write_text(releases_json, encoding="utf-8")
            return self.run_check(feed, "--version", version, "--releases", str(releases_path))

    def test_noop_requires_a_matching_sha_in_a_json_object(self):
        for feed, expected in (
            (json.dumps({"sha": SHA}), "skip"),
            (json.dumps({"sha": "b" * 40}), "publish"),
            (json.dumps({"sha": SHA[:12]}), "publish"),
            (json.dumps([{"sha": SHA}]), "publish"),
            (json.dumps({"sha": 42}), "publish"),
            ('{"sha": "' + SHA + '", "extra": NaN}', "publish"),
            (json.dumps({"sha": SHA}) + "garbage", "publish"),
            ("{}", "publish"),
            ("", "publish"),
        ):
            with self.subTest(feed=feed):
                self.check_feed(feed, "--sha", SHA, expected)

    def test_newest_nightly_compares_base_date_and_runs_numerically(self):
        for published, candidate, expected in (
            ("0.5.10-nightly.20260101.1", "0.5.9-nightly.20261231.2", "skip"),
            ("0.5.2-nightly.20261217.1", "0.5.2-nightly.20261216.999999", "skip"),
            ("0.5.2-nightly.20261217.10", "0.5.2-nightly.20261217.9", "skip"),
            ("0.5.2-nightly.20261217.9", "0.5.2-nightly.20261217.10", "publish"),
            ("0.5.2-nightly.20261217.abcdef0", "0.5.2-nightly.20261217.1", "publish"),
            ("0.5.2-nightly.20261217.1", "0.5.2-nightly.20261217.1234567", "skip"),
            (NIGHTLY, NIGHTLY, "publish"),
        ):
            with self.subTest(published=published, candidate=candidate):
                feed = json.dumps({"version": published, "tag_name": f"v{published}"})
                self.check_feed(feed, "--version", candidate, expected)

    def test_invalid_current_nightly_cannot_block_feed_repair(self):
        for feed in (
            "",
            "null",
            json.dumps({"version": 10}),
            json.dumps({"version": "9.0.0", "tag_name": "v9.0.0"}),
            json.dumps({"version": "9.0.0-nightly.20270229.1", "tag_name": "v9.0.0-nightly.20270229.1"}),
            json.dumps({"version": "9.0.0-nightly.20270101.1", "tag_name": "v9.0.0"}),
        ):
            with self.subTest(feed=feed):
                self.check_feed(feed, "--version", NIGHTLY, "publish")

    def test_release_history_guards_nightly_feed_retries(self):
        def version(run):
            return f"{VERSION}-nightly.20261217.{run}"

        def release(run, *, draft=False, prerelease=True):
            return {"tag_name": f"v{version(run)}", "draft": draft, "prerelease": prerelease}

        stale_feed = json.dumps({"version": version(141), "tag_name": f"v{version(141)}"})
        newer_feed = json.dumps({"version": version(145), "tag_name": f"v{version(145)}"})
        for name, run, feed, releases, expected in (
            ("missing feed with newer release", 142, "", [release(143)], "skip"),
            ("stale feed on older retry", 142, stale_feed, [[release(142)], [release(143)]], "skip"),
            ("missing feed on newest retry", 144, "", [release(144), release(143)], "publish"),
            ("feed newer than release history", 144, newer_feed, [release(144)], "skip"),
            ("numeric run order", 99, "", [release(100), release(99)], "skip"),
            ("ineligible releases", 144, "", [
                release(145, draft=True), release(146, prerelease=False), release(144),
                dict(release(147), tag_name=version(147)),
                dict(release(148), tag_name="v9.0.0"),
                dict(release(149), tag_name="x" + version(149)),
            ], "publish"),
        ):
            with self.subTest(name=name):
                result = self.check_releases(json.dumps(releases), version=version(run), feed=feed)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout.strip(), expected)

    def test_malformed_release_history_fails_closed(self):
        for releases in ('[{"tag_name":', '[NaN]', '{}', '[[{}], {}]', '[[null]]'):
            with self.subTest(releases=releases):
                result = self.check_releases(releases)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertTrue(result.stderr)


if __name__ == "__main__":
    unittest.main()
