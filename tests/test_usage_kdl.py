"""Verify packaging/flea.usage.kdl and packaging/flea.1 stay in sync with src/usage.rs."""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
USAGE_RS = ROOT / "src" / "usage.rs"
USAGE_KDL = ROOT / "packaging" / "flea.usage.kdl"
MANPAGE = ROOT / "packaging" / "flea.1"


class UsageSpecParityTests(unittest.TestCase):
    def test_files_exist_and_are_ascii(self):
        for path in (USAGE_KDL, MANPAGE):
            self.assertTrue(path.is_file(), f"missing {path}")
            raw = path.read_bytes()
            non_ascii = [b for b in raw if b >= 0x80]
            self.assertEqual(non_ascii, [], f"{path.name} contains non-ASCII bytes")

    def test_kdl_covers_every_flag_and_subcommand_in_usage_rs(self):
        rs_text = USAGE_RS.read_text(encoding="utf-8")
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        # Extract long flags (--foo-bar) from src/usage.rs LINES slice.
        rs_flags = set(re.findall(r"--[a-z][a-z0-9-]*", rs_text))
        kdl_flags = set(re.findall(r"--[a-z][a-z0-9-]*", kdl_text))
        missing = sorted(rs_flags - kdl_flags)
        self.assertEqual(missing, [], f"flags in src/usage.rs missing from flea.usage.kdl: {missing}")
        for subcmd in ("plugin", "ipc", "flash"):
            self.assertIn(f'cmd "{subcmd}"', kdl_text, f"missing top-level cmd {subcmd}")

    def test_manpage_documents_public_flags_and_subcommands(self):
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        man_text = MANPAGE.read_text(encoding="utf-8")
        # Public (non-hidden) flags in flea.usage.kdl must appear in packaging/flea.1.
        for line in kdl_text.splitlines():
            stripped = line.strip()
            if not stripped.startswith("flag ") or "hide=#true" in stripped:
                continue
            for flag in re.findall(r"--[a-z][a-z0-9-]*", stripped):
                escaped = flag.replace("-", r"\-")
                self.assertTrue(
                    flag in man_text or escaped in man_text,
                    f"public flag {flag} missing from packaging/flea.1",
                )
        for subcmd in ("plugin", "ipc", "flash"):
            self.assertIn(subcmd, man_text, f"subcommand {subcmd} missing from packaging/flea.1")


if __name__ == "__main__":
    unittest.main()
