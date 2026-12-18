"""Verify packaging/flea.usage.kdl and packaging/flea.1 stay in sync with src/usage.rs."""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
USAGE_RS = ROOT / "src" / "usage.rs"
USAGE_KDL = ROOT / "packaging" / "flea.usage.kdl"
MANPAGE = ROOT / "packaging" / "flea.1"


def declared_kdl_flags(kdl_text):
    """Return (all_flags, public_flags) parsed strictly from KDL flag declarations."""
    all_flags = set()
    public_flags = set()
    for line in kdl_text.splitlines():
        m = re.match(r'^\s*flag\s+"([^"]+)"(.*)$', line)
        if not m:
            continue
        spec, rest = m.group(1), m.group(2)
        flags = set(re.findall(r"--[a-z][a-z0-9-]*", spec))
        all_flags.update(flags)
        if "hide=#true" not in rest:
            public_flags.update(flags)
    return all_flags, public_flags


class UsageSpecParityTests(unittest.TestCase):
    def test_files_exist_and_are_ascii(self):
        for path in (USAGE_KDL, MANPAGE):
            self.assertTrue(path.is_file(), f"missing {path}")
            raw = path.read_bytes()
            non_ascii = [b for b in raw if b >= 0x80]
            self.assertEqual(non_ascii, [], f"{path.name} contains non-ASCII bytes")

    def test_kdl_declares_every_flag_and_subcommand_in_usage_rs(self):
        rs_text = USAGE_RS.read_text(encoding="utf-8")
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        rs_flags = set(re.findall(r"--[a-z][a-z0-9-]*", rs_text))
        kdl_flags, _ = declared_kdl_flags(kdl_text)
        missing = sorted(rs_flags - kdl_flags)
        self.assertEqual(missing, [], f"flags in src/usage.rs missing from flea.usage.kdl: {missing}")

        # Verify every top-level and nested subcommand shown in src/usage.rs.
        kdl_lines = [line.strip() for line in kdl_text.splitlines()]
        for cmd in ("plugin", "list", "add", "enable", "disable", "update", "remove", "validate",
                    "ipc", "show", "call", "flash", "choose"):
            self.assertTrue(
                any(re.match(rf'^cmd\s+"{cmd}"', line) for line in kdl_lines),
                f'missing cmd "{cmd}" declaration in flea.usage.kdl',
            )

    def test_manpage_documents_public_flags_optional_args_and_subcommands(self):
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        man_text = MANPAGE.read_text(encoding="utf-8")
        _, public_flags = declared_kdl_flags(kdl_text)
        for flag in sorted(public_flags):
            escaped = flag.replace("-", r"\-")
            self.assertTrue(
                flag in man_text or escaped in man_text,
                f"public flag {flag} missing from packaging/flea.1",
            )
        # Optional value flags must render with brackets [...] rather than required <...>.
        for opt_flag in (r"\-\-default", r"\-\-picker", r"\-\-ui\-state", r"\-\-channel", r"\-\-update"):
            self.assertRegex(
                man_text,
                rf"\\fB{re.escape(opt_flag)}\\fR \\fI\[[^\]]+\]\\fR",
                f"optional flag {opt_flag} must show bracketed optional value in packaging/flea.1",
            )
        for subcmd in ("plugin", "ipc", "flash", "choose"):
            self.assertIn(subcmd, man_text, f"subcommand {subcmd} missing from packaging/flea.1")


if __name__ == "__main__":
    unittest.main()
