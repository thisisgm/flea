"""Verify packaging/flea.usage.kdl, packaging/flea.1, and release packslip stay in sync."""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
USAGE_RS = ROOT / "src" / "usage.rs"
USAGE_KDL = ROOT / "packaging" / "flea.usage.kdl"
MANPAGE = ROOT / "packaging" / "flea.1"
RELEASE_YML = ROOT / ".github" / "workflows" / "release.yml"


def parse_kdl_flags(kdl_text):
    """Return list of (spec, rest, flags) parsed strictly from KDL flag declarations."""
    parsed = []
    for line in kdl_text.splitlines():
        m = re.match(r'^\s*flag\s+"([^"]+)"(.*)$', line)
        if not m:
            continue
        spec, rest = m.group(1), m.group(2)
        flags = set(re.findall(r"--[a-z][a-z0-9-]*", spec))
        parsed.append((spec, rest, flags))
    return parsed


def declared_kdl_flags(kdl_text):
    """Return (all_flags, public_flags) parsed strictly from KDL flag declarations."""
    all_flags = set()
    public_flags = set()
    for _, rest, flags in parse_kdl_flags(kdl_text):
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

        # Verify every top-level subcommand in src/usage.rs plus public mcp and nested commands.
        rs_top_cmds = set(re.findall(r'flea\s+([a-z][a-z0-9-]*)\s+', rs_text))
        expected_cmds = rs_top_cmds | {
            "plugin", "list", "add", "enable", "disable", "update", "remove", "validate",
            "ipc", "show", "call", "flash", "choose", "mcp",
        }
        kdl_lines = [line.strip() for line in kdl_text.splitlines()]
        for cmd in sorted(expected_cmds):
            self.assertTrue(
                any(re.match(rf'^cmd\s+"{cmd}"', line) for line in kdl_lines),
                f'missing cmd "{cmd}" declaration in flea.usage.kdl',
            )

    def test_optional_value_flags_declare_value_optional(self):
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        optional_flags = set()
        for spec, rest, flags in parse_kdl_flags(kdl_text):
            if "[" in spec and "]" in spec:
                self.assertIn(
                    "value_optional=#true",
                    rest,
                    f'optional-value flag "{spec}" must set value_optional=#true in flea.usage.kdl',
                )
                optional_flags.update(flags)
        expected = {"--default", "--icons", "--picker", "--ui-state", "--channel", "--update"}
        self.assertTrue(
            expected.issubset(optional_flags),
            f"missing value_optional=#true flags: {sorted(expected - optional_flags)}",
        )

    def test_default_offers_only_the_words_the_parser_takes(self):
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        block = re.search(r'(?ms)^flag "--default \[mode\]".*?^}', kdl_text)
        self.assertIsNotNone(block, "--default [mode] missing from flea.usage.kdl")
        choices = re.search(r"(?m)^\s*choices (.*)$", block.group(0))
        self.assertEqual(re.findall(r'"([^"]+)"', choices.group(1)), ["off"])
        _, public_flags = declared_kdl_flags(kdl_text)
        self.assertIn("--no-udiskie", public_flags)

    def test_manpage_documents_public_flags_optional_args_and_subcommands(self):
        kdl_text = USAGE_KDL.read_text(encoding="utf-8")
        man_text = MANPAGE.read_text(encoding="utf-8")
        _, public_flags = declared_kdl_flags(kdl_text)
        for flag in sorted(public_flags):
            escaped = flag.replace("-", r"\-")
            self.assertRegex(
                man_text,
                rf"(?m)^\\fB(?:\\-[A-Za-z], )?{re.escape(escaped)}\\fR(?: |$)",
                f"public flag {flag} missing as a standalone option heading in packaging/flea.1",
            )
        # Optional value flags must render with brackets [...] rather than required <...>.
        for opt_flag in (r"\-\-default", r"\-\-icons", r"\-\-picker", r"\-\-ui\-state", r"\-\-channel", r"\-\-update"):
            self.assertRegex(
                man_text,
                rf"(?m)^\\fB{re.escape(opt_flag)}\\fR \\fI\[[^\]]+\]\\fR$",
                f"optional flag {opt_flag} must show bracketed optional value in packaging/flea.1",
            )
        for subcmd in ("plugin", "plugin validate", "ipc", "ipc show", "ipc call", "flash", "flash choose", "mcp"):
            self.assertRegex(
                man_text,
                rf"(?m)^\\fB{re.escape(subcmd)}\\fR$",
                f"subcommand {subcmd} missing from COMMANDS section in packaging/flea.1",
            )

    def test_release_packslip_cli_spec_names_bin_when_multiple_bins(self):
        yml_text = RELEASE_YML.read_text(encoding="utf-8")
        m_job = re.search(r"(?ms)^  packslip:\n(.*?)(?=^  [a-zA-Z0-9_-]+:|\Z)", yml_text)
        self.assertIsNotNone(m_job, "packslip job missing from release.yml")
        job_text = m_job.group(1)
        m_bin = re.search(r'(?m)^\s*bin:\s*"?([^"\n]+)"?\s*$', job_text)
        self.assertIsNotNone(m_bin, "packslip job missing bin: input")
        bins = m_bin.group(1).split()
        resources = re.findall(r"cli-spec/[^\s]+", job_text)
        self.assertTrue(resources, "packslip job missing cli-spec resource")
        for res in resources:
            lhs = res.split("=", 1)[0]
            parts = lhs.split("/")
            if len(bins) > 1:
                self.assertEqual(
                    len(parts),
                    3,
                    f"multi-bin packslip requires cli-spec/<format>/<bin>, got {res}",
                )
                self.assertIn(
                    parts[2],
                    bins,
                    f"packslip resource bin {parts[2]!r} not in bin list {bins}",
                )


if __name__ == "__main__":
    unittest.main()
