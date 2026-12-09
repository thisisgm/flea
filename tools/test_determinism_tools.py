"""Positive controls and planted regressions for Tier 0 static checks."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
from tools.gpui_lint.cargo import source_checks


ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ".github/workflows/ci.yml"
PACKAGES = "packaging/flea-bin/PKGBUILD"


def run_tool(name, root):
    return subprocess.run(
        [str(ROOT / "tools" / name)], cwd=root, text=True, capture_output=True,
        env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}, check=False,
    )


class DeterminismTools(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(dir=os.environ.get("FLEA_PROBE_ROOT"))
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.write(".fixture", "")

    def write(self, path, contents):
        destination = self.root / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(contents, encoding="utf-8")

    def assert_result(self, name, root, expected, diagnostic=""):
        result = run_tool(name, root)
        self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
        if diagnostic:
            self.assertIn(diagnostic, result.stdout)

    def test_real_tree(self):
        for name in ("flea-ci-filter-check", "flea-dtneeded-check", "flea-pkgbuild-parity"):
            with self.subTest(tool=name):
                self.assert_result(name, ROOT, 0)

    def test_ci_filter_checks_literal_macro_and_build_script_paths(self):
        self.write(WORKFLOW, (ROOT / WORKFLOW).read_text())
        self.write("src/module.rs", '// include_str!("../missing.txt");\n'
                   'const A: &str = include_str!(r"../LICENSE");\n')
        self.write("build.rs", 'fn main() { println!("cargo::rerun-if-changed=LICENSE"); }\n')
        self.assert_result("flea-ci-filter-check", self.root, 0)
        self.write("src/module.rs", 'const A: &str = include_str!("../uncovered/input.txt");\n')
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           "FAIL ci-filter uncovered/input.txt:1")
        self.write("src/module.rs", 'const A: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/LICENSE"));\n')
        self.write("build.rs", 'fn main() { println!("cargo:rerun-if-changed=uncovered/input.txt"); }\n')
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           "FAIL ci-filter uncovered/input.txt:1")

    def test_ci_filter_fails_if_the_rust_arm_cannot_be_parsed(self):
        self.write(WORKFLOW, "jobs:\n  changes:\n    outputs:\n      rust: false\n")
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           "FAIL ci-filter .github/workflows/ci.yml:")

    def test_dtneeded_rejects_unmapped_library_and_package_drift(self):
        self.write(WORKFLOW, (ROOT / WORKFLOW).read_text())
        self.write("tools/dtneeded-map.json", (ROOT / "tools/dtneeded-map.json").read_text())
        for path in ("PKGBUILD", PACKAGES):
            self.write(path, (ROOT / path).read_text())
        self.write("src/link.rs", '#[link(kind = "dylib", name = "libgdk_pixbuf-2.0.so.0")]\n')
        self.assert_result("flea-dtneeded-check", self.root, 0)
        self.write("src/link.rs", '#[link(name = "fixture_unmapped", kind = "dylib")]\n')
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           "FAIL dtneeded src/link.rs:1 map fixture_unmapped")
        self.write("src/link.rs", '#[link(name = "libglib-2.0.so.0", kind = "dylib")]\n')
        self.write(PACKAGES, (ROOT / PACKAGES).read_text().replace("'glib2' ", ""))
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           "add glib2 to depends for libglib-2.0.so.0")
        self.write(PACKAGES, (ROOT / PACKAGES).read_text())
        self.write(WORKFLOW, (ROOT / WORKFLOW).read_text().replace("libgdk_pixbuf-2_0-0", ""))
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           "add libglib-2_0-0 to zypper install for libglib-2.0.so.0")

    def test_pkgbuild_parity_rejects_dependency_and_install_drift(self):
        for path in ("PKGBUILD", "Makefile", PACKAGES):
            self.write(path, (ROOT / path).read_text())
        self.assert_result("flea-pkgbuild-parity", self.root, 0)
        self.write(PACKAGES, (ROOT / PACKAGES).read_text().replace("'glib2' ", ""))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "-glib2")
        self.write(PACKAGES, (ROOT / PACKAGES).read_text().replace("-Dm755 flea-gui", "-Dm644 flea-gui"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "+install -Dm644 flea-gui")
        self.write(PACKAGES, (ROOT / PACKAGES).read_text())
        self.write("Makefile", (ROOT / "Makefile").read_text().replace(
            "install -Dm755 target/release/flea-gui", "install -Dm644 target/release/flea-gui"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "-install -Dm644 flea-gui")

    def test_core_dependency_rejects_transitive_and_aliased_packages(self):
        manifest = '[package]\nname = "flea"\nversion = "1.0.0"\n'
        locked = ('[[package]]\nname = "flea"\nversion = "1.0.0"\n'
                  'dependencies = ["bridge 1.0.0"]\n'
                  '[[package]]\nname = "bridge"\nversion = "1.0.0"\n'
                  '[[package]]\nname = "bridge"\nversion = "2.0.0"\n'
                  'dependencies = ["zbus"]\n'
                  '[[package]]\nname = "zbus"\nversion = "1.0.0"\n')
        metadata = {
            "packages": [{"id": "gui", "name": "gpui-pre", "version": "1.0.0",
                          "source": "git+https://example.org/gpui?rev=" + "a" * 40 + "#" + "a" * 40}],
            "resolve": {"nodes": [{"id": "gui"}]},
        }
        policy = {"fork": {"url": "https://example.org/gpui", "rev": "a" * 40}}
        self.write("Cargo.toml", manifest)
        self.write("Cargo.lock", locked)
        paths = [Path("Cargo.toml")]
        self.assertEqual(source_checks(self.root, paths, metadata, policy), [])
        self.write("Cargo.lock", locked.replace('"bridge 1.0.0"]', '"bridge 2.0.0"]'))
        self.assertIn("core-deps Cargo.lock:1 remove forbidden dependency flea -> bridge -> zbus",
                      source_checks(self.root, paths, metadata, policy))
        self.write("Cargo.lock", locked)
        self.write("Cargo.toml", manifest + '[target."cfg(unix)".dev-dependencies]\n'
                   'ui = { package = "gtk4", version = "1" }\n')
        self.assertIn("core-deps Cargo.toml:1 remove forbidden flea dependency gtk4",
                      source_checks(self.root, paths, metadata, policy))

    def test_file_budget_rejects_both_new_review_test_names(self):
        self.write("src/module_tests.rs", "fn test() {}\n")
        self.assert_result("flea-file-budget", self.root, 0)
        self.write("src/fix99_tests.rs", "")
        self.assert_result("flea-file-budget", self.root, 1, "FAIL review-test-name src/fix99_tests.rs:1")
        self.write("crates/flea-gui/tests/review_r9_tests.rs", "")
        self.assert_result("flea-file-budget", self.root, 1,
                           "FAIL review-test-name crates/flea-gui/tests/review_r9_tests.rs:1")

    def test_nextest_ci_profile(self):
        import tomllib

        with (ROOT / ".config/nextest.toml").open("rb") as stream:
            profile = tomllib.load(stream)["profile"]["ci"]
        self.assertEqual(profile["slow-timeout"], {"period": "30s", "terminate-after": 2})
        self.assertFalse(profile["fail-fast"])
        self.assertEqual(profile["status-level"], "fail")
        self.assertEqual(profile["final-status-level"], "flaky")


if __name__ == "__main__":
    unittest.main()
