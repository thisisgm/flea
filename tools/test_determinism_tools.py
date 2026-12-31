"""Positive controls and planted regressions for Tier 0 static checks."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
from tools import determinism
from tools.determinism_lint_cases import AstGrepTests, GpuiLintTests
from tools.gpui_lint.cargo import source_checks


ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ".github/workflows/ci.yml"
PACKAGES = "packaging/flea-bin/PKGBUILD"
NIX_PACKAGE = "packaging/nix/package.nix"
PARITY_INPUTS = ("PKGBUILD", "Makefile", PACKAGES, NIX_PACKAGE, "Cargo.lock")


def run_tool(name, root, *args, env=None):
    return subprocess.run(
        [str(ROOT / "tools" / name), *args], cwd=root, text=True, capture_output=True,
        env={**(os.environ if env is None else env), "PYTHONDONTWRITEBYTECODE": "1"}, check=False,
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

    def assert_omarchy_optional(self, path, text):
        # Sample input: arch=('x86_64' 'aarch64')
        _, arches = determinism.package_array(path, text, "arch")
        self.assertCountEqual(arches, ("x86_64", "aarch64"), str(path))
        for arch in arches:
            for array, expected in (("depends", 0), ("optdepends", 1)):
                # Sample input: optdepends=('omarchy: Omarchy desktop integration and bar shelf plugin')
                _, entries = determinism.package_array(path, text, array)
                scoped = f"{array}_{arch}"
                # Sample input: optdepends_x86_64=('omarchy: Desktop integration')
                has_literal = re.search(rf"(?m)^{scoped}=[ \t]*\(", text)
                # Default an absent array to empty so the parser still rejects any nonliteral write.
                scoped_text = text if has_literal else f"{text}\n{scoped}=()\n"
                # Sample input: depends_x86_64=('glibc')
                _, extra = determinism.package_array(path, scoped_text, scoped)
                # Sample input: omarchy>=1.0 or omarchy: Desktop integration
                names = [re.split(r"[:<>=]", entry, maxsplit=1)[0] for entry in entries + extra]
                self.assertEqual(names.count("omarchy"), expected, f"{path}: {arch} {array}")

    def test_pkgbuilds_keep_omarchy_optional(self):
        for recipe in ("PKGBUILD", PACKAGES):
            with self.subTest(recipe=recipe):
                path = ROOT / recipe
                self.assert_omarchy_optional(path, path.read_text(encoding="utf-8"))

    def test_omarchy_guard_rejects_arch_specific_dependencies(self):
        path = Path("PKGBUILD")
        text = "arch=('x86_64' 'aarch64')\ndepends=('glibc')\noptdepends=('omarchy: Desktop integration')\n"
        for arch in ("x86_64", "aarch64"):
            for array, entry in (("depends", "omarchy"), ("optdepends", "omarchy: Desktop integration")):
                with self.subTest(arch=arch, array=array):
                    with self.assertRaises(AssertionError) as failure:
                        self.assert_omarchy_optional(path, text + f"{array}_{arch}=('{entry}')\n")
                    self.assertIn(f"{arch} {array}", str(failure.exception))

    def test_omarchy_guard_rejects_malformed_arch_specific_arrays(self):
        path = Path("PKGBUILD")
        text = "arch=('x86_64' 'aarch64')\ndepends=('glibc')\noptdepends=('omarchy: Desktop integration')\n"
        for assignment in ("depends_x86_64=omarchy", "optdepends_aarch64=('omarchy'"):
            with self.subTest(assignment=assignment), self.assertRaises(determinism.InputError):
                self.assert_omarchy_optional(path, text + assignment + "\n")

    def test_hook_check_guard_covers_new_inputs(self):
        # Sample input: GIT_DIR\nGIT_WORK_TREE\n
        git_local_vars = subprocess.check_output(["git", "rev-parse", "--local-env-vars"], text=True).splitlines()
        git_env = {name: value for name, value in os.environ.items() if name not in git_local_vars}
        git_env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        git = ["git", "-C", str(self.root)]
        subprocess.run([*git, "init", "-q"], env=git_env, check=True)

        for path in (".config/nextest.toml", "Makefile", "PKGBUILD", PACKAGES, WORKFLOW, "keys.toml", "i18n/source.json"):
            with self.subTest(path=path):
                self.write(path, "staged\n")
                subprocess.run([*git, "add", "--", path], env=git_env, check=True)
                self.write(path, "staged\nunstaged\n")
                refused = run_tool("flea-hook-check", self.root, "guard", env=git_env)
                subprocess.run([*git, "add", "--", path], env=git_env, check=True)
                accepted = run_tool("flea-hook-check", self.root, "guard", env=git_env)
                self.assertEqual(refused.returncode, 1, refused.stderr)
                self.assertIn(f"{path} is not fully staged", refused.stderr)
                self.assertEqual(accepted.returncode, 0, accepted.stderr)

    def test_ci_filter_checks_literal_macro_and_build_script_paths(self):
        self.write(WORKFLOW, (ROOT / WORKFLOW).read_text())
        self.write("src/module.rs", '// include_str!("../missing.txt");\n'
                   'const A: &str = include_str!(r"../LICENSE");\n')
        self.write("build.rs", 'fn main() { println!("cargo::rerun-if-changed=LICENSE"); }\n')
        self.assert_result("flea-ci-filter-check", self.root, 0)
        self.write("src/module.rs", '// fixture\n\nconst A: &str = include_str!("../uncovered/input.txt");\n')
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           f"FAIL ci-filter src/module.rs:3 cover uncovered/input.txt in {WORKFLOW}")
        self.write("src/module.rs", "")
        self.write("build.rs", 'fn main() { println!("cargo:rerun-if-changed=uncovered/input.txt"); }\n')
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           f"FAIL ci-filter build.rs:1 cover uncovered/input.txt in {WORKFLOW}")

    def test_ci_filter_resolves_manifest_dir_concat(self):
        self.write(WORKFLOW, (ROOT / WORKFLOW).read_text())
        self.write("Cargo.toml", "")
        include = 'const A: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/LICENSE"));\n'
        self.write("src/module.rs", include)
        self.assert_result("flea-ci-filter-check", self.root, 0)
        self.write("src/module.rs", include.replace("/LICENSE", "/uncovered/x.txt"))
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           f"FAIL ci-filter src/module.rs:1 cover uncovered/x.txt in {WORKFLOW}")

    def test_ci_filter_checks_directory_watch_coverage(self):
        self.write(WORKFLOW, (ROOT / WORKFLOW).read_text())
        self.write("i18n/en/flea.json", "{}")
        self.write("uncovered/x.txt", "")
        self.write("build.rs", 'fn main() { println!("cargo:rerun-if-changed=i18n"); }\n')
        self.assert_result("flea-ci-filter-check", self.root, 0)
        self.write("build.rs", 'fn main() { println!("cargo:rerun-if-changed=uncovered"); }\n')
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           f"FAIL ci-filter build.rs:1 cover uncovered in {WORKFLOW}")

    def test_ci_filter_fails_if_the_rust_arm_cannot_be_parsed(self):
        self.write(WORKFLOW, """jobs:
  changes:
    runs-on: ubuntu-latest
    steps:
      - run: |
          case "$path" in
            "$(choose_path)")
              rust=true ;;
          esac
""")
        self.assert_result("flea-ci-filter-check", self.root, 1,
                           f"FAIL ci-filter {WORKFLOW}:3 keep the changes job's Rust case arm as simple Bash globs")

    def write_dtneeded_inputs(self):
        for path in (WORKFLOW, "tools/dtneeded-map.json"):
            self.write(path, (ROOT / path).read_text())
        for path in ("PKGBUILD", PACKAGES):
            # The fixture links GdkPixbuf directly, so declare its direct dependency.
            package = (ROOT / path).read_text()
            self.write(path, package.replace("depends=(", "depends=('gdk-pixbuf2' ", 1))

    def test_dtneeded_defaults_to_dylib_when_kind_is_omitted(self):
        self.write_dtneeded_inputs()
        link = '#[link(name = "zzzunmapped")] extern "C" { fn f(); }\n'
        self.write("src/link.rs", link)
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           "FAIL dtneeded src/link.rs:1 map zzzunmapped")
        self.write("src/link.rs", link.replace('name = "zzzunmapped"', 'name = "zzzunmapped", kind = "static"'))
        self.assert_result("flea-dtneeded-check", self.root, 0)

    def test_dtneeded_ignores_packages_in_chained_commands(self):
        self.write_dtneeded_inputs()
        self.write("src/link.rs", '#[link(name = "libgdk_pixbuf-2.0.so.0", kind = "dylib")]\n')
        workflow = (ROOT / WORKFLOW).read_text()
        package = "libgdk_pixbuf-2_0-0"
        for operator in ("&&", "||", "|", "&", ";", "\n"):
            with self.subTest(operator=operator):
                self.write(WORKFLOW, workflow.replace(package, f"{operator} zypper --non-interactive remove {package}"))
                self.assert_result("flea-dtneeded-check", self.root, 1,
                                   f"add {package} to zypper install for libgdk_pixbuf-2.0.so.0")

    def test_dtneeded_rejects_unmapped_library_and_package_drift(self):
        self.write_dtneeded_inputs()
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

    def test_dtneeded_rejects_later_dependency_overwrite(self):
        self.write_dtneeded_inputs()
        self.write("src/link.rs", '#[link(name = "libglib-2.0.so.0")]\n')
        self.write(PACKAGES, "depends=('glib2' 'glibc')\ndepends=('glibc')\n")
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           f"FAIL dtneeded {PACKAGES}:2 keep depends in one literal array")

    def test_dtneeded_rejects_later_dependency_append(self):
        self.write_dtneeded_inputs()
        self.write("src/link.rs", '#[link(name = "libglib-2.0.so.0")]\n')
        self.write(PACKAGES, "depends=('glib2')\ndepends+=('glibc')\n")
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           f"FAIL dtneeded {PACKAGES}:2 keep depends in one literal array")

    def test_dtneeded_rejects_indexed_dependency_writes(self):
        self.write_dtneeded_inputs()
        self.write("src/link.rs", '#[link(name = "libglib-2.0.so.0")]\n')
        for write in (
            "depends[1]='other'",
            "depends[1]+='other'",
            "depends[${#depends[@]}]='other'",
            "x=$#; depends+=('other')",
        ):
            with self.subTest(write=write):
                self.write(PACKAGES, f"depends=('glib2' 'glibc')\n{write}\n")
                self.assert_result("flea-dtneeded-check", self.root, 1,
                                   f"FAIL dtneeded {PACKAGES}:2 keep depends in one literal array")
        self.write(PACKAGES, "depends=('glib2' 'glibc'); pkgdesc='# literal'; depends[1]='other'\n")
        self.assert_result("flea-dtneeded-check", self.root, 1,
                           f"FAIL dtneeded {PACKAGES}:1 keep depends in one literal array")

    def test_dtneeded_ignores_dependency_writes_in_comments_and_quotes(self):
        self.write_dtneeded_inputs()
        self.write("src/link.rs", '#[link(name = "libglib-2.0.so.0")]\n')
        declaration = "depends=('glib2' 'glibc')"
        for contents in (
            f"# depends=('old')\n{declaration}\n",
            f"{declaration}  # was depends=('glib2')\n",
            f"{declaration}\nextra=literal  # was depends=('glib2')\n",
            f"{declaration}\nextra=literal;# was depends=('glib2')\n",
            f"{declaration}\npkgdesc='Example depends=quoted # literal'\n",
            f'{declaration}\npkgdesc="Example depends=quoted # literal"\n',
            f'{declaration}\n' r'pkgdesc="say \"depends=x\" here"' '\n',
            f'{declaration}\npkgdesc="Example\ndepends=x # still quoted"\n',
            f"{declaration}\npkgdesc=\"it's depends=x\"\n",
        ):
            with self.subTest(contents=contents):
                self.write(PACKAGES, contents)
                self.assert_result("flea-dtneeded-check", self.root, 0)

    def test_pkgbuild_parity_rejects_dependency_and_install_drift(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        self.assert_result("flea-pkgbuild-parity", self.root, 0)
        self.write(PACKAGES, (ROOT / PACKAGES).read_text().replace("'glib2' ", ""))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "-glib2")
        self.write(PACKAGES, (ROOT / PACKAGES).read_text().replace("-Dm755 flea-gui", "-Dm644 flea-gui"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "+install -Dm644 flea-gui")
        prebuilt = (ROOT / PACKAGES).read_text()
        self.write(PACKAGES, prebuilt.replace(
            "            'omarchy: Omarchy desktop integration and bar shelf plugin'\n", ""))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "align optdepends")
        self.write(PACKAGES, prebuilt.replace(
            '  install -Dm644 packaging/com.thisisgm.flea.metainfo.xml -t "$pkgdir/usr/share/metainfo"\n', ""))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "-install -Dm644 packaging/com.thisisgm.flea.metainfo.xml")
        self.write(PACKAGES, (ROOT / PACKAGES).read_text())
        makefile = (ROOT / "Makefile").read_text()
        original = "install -Dm755 $(BINARY_DIR)/flea-gui"
        self.assertIn(original, makefile)
        self.write("Makefile", makefile.replace(original, "install -Dm644 $(BINARY_DIR)/flea-gui"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "-install -Dm644 flea-gui")

    def test_pkgbuild_parity_rejects_a_nix_hash_of_another_gpui(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        # Sample input: git+https://github.com/thisisgm/gpui-omarchy?rev=2b34...#2b34...
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        nix = (ROOT / NIX_PACKAGE).read_text()
        self.write("Cargo.lock", (ROOT / "Cargo.lock").read_text().replace(pin, "0" * 40))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, f"compute the hash of gpui-omarchy {'0' * 40}")
        self.write(NIX_PACKAGE, nix.replace(pin, ""))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "name the gpui-omarchy commit beside its hash")

    def assert_parity_clean_stderr(self, expected, diagnostic=""):
        result = run_tool("flea-pkgbuild-parity", self.root)
        self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
        self.assertEqual(result.stderr, "")
        if expected == 0:
            self.assertEqual(result.stdout, "")
        elif diagnostic:
            self.assertIn(diagnostic, result.stdout)

    def test_pkgbuild_parity_guards_duplicate_crate_sources_and_cargo_hash(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        dup_lock = (
            f'[[package]]\nname = "gpui"\nversion = "0.3.0"\n'
            f'source = "git+https://github.com/thisisgm/gpui-omarchy?rev={pin}#{pin}"\n'
            '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            'source = "git+https://github.com/Veykril/async-task?rev=e91a66cfe9fbdbebe189d86a30d7957cececdc71#e91a66cfe9fbdbebe189d86a30d7957cececdc71"\n'
        )
        valid_hash = '"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="'
        dup_sha = hashlib.sha256(dup_lock.encode("utf-8")).hexdigest()
        self.write("Cargo.lock", dup_lock)
        self.write(
            NIX_PACKAGE,
            f"# gpui-omarchy {pin}\n\n  cargoLock = {{\n    lockFile = ../../Cargo.lock;\n  }};\n",
        )
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 use cargoHash instead of cargoLock for duplicated crate source(s): async-task 4.8.0",
        )
        self.write(
            NIX_PACKAGE,
            f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {dup_sha}\n  cargoHash = {valid_hash};\n",
        )
        self.assert_parity_clean_stderr(0)
        for placeholder in (
            '""',
            "''''",
            "lib.fakeHash",
            "pkgs.lib.fakeHash",
            "lib.fakeSha256",
            "lib.fakeSriHash",
            '"sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="',
            '"sha256-AAAA..."',
            "# update after pin bump\n  lib.fakeHash",
            '/* TODO */ ""',
            '/* ok */ "sha256-AAAA..."',
            '( /* TODO */ "" )',
            "with lib; fakeHash",
            "with lib; fakeSha256",
            "assert true; lib.fakeHash",
            "with lib; assert true; fakeHash",
            'assert true; ""',
            'with lib; assert true; "sha256-AAAA..."',
        ):
            with self.subTest(placeholder=placeholder):
                self.write(
                    NIX_PACKAGE,
                    f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {dup_sha}\n  cargoHash = {placeholder};\n",
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 replace empty or placeholder cargoHash",
                )

    def test_pkgbuild_parity_rejects_all_zero_placeholder_cargo_hashes(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        actual_sha = hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest()
        header = f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {actual_sha}\n"
        expected_diag = f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 replace empty or placeholder cargoHash"
        quote_forms = (
            ("double-quoted", lambda body: f'"{body}"'),
            ("indented", lambda body: f"''{body}''"),
            ("indented-multiline", lambda body: f"''\n    {body}\n  ''"),
        )
        rejected_bodies = (
            ("base32-52-zeros", "0" * 52),
            ("hex-64-zeros", "0" * 64),
            ("sha256-colon-52-zeros", "sha256:" + "0" * 52),
            ("sha256-colon-64-zeros", "sha256:" + "0" * 64),
            ("sha256-dash-44-zeros", "sha256-" + "0" * 44),
            ("sha256-dash-43-zeros-pad", "sha256-" + "0" * 43 + "="),
            ("sha256-dash-zeros-ellipsis", "sha256-0000..."),
            ("sha256-colon-empty", "sha256:"),
        )
        for form_name, fmt in quote_forms:
            for label, body in rejected_bodies:
                literal = fmt(body)
                with self.subTest(rejected=label, form=form_name):
                    self.write(NIX_PACKAGE, f"{header}  cargoHash = {literal};\n")
                    self.assert_parity_clean_stderr(1, expected_diag)
        for form_name, fmt in quote_forms[:2]:
            for body_label, body in (
                ("base32-52-zeros", "0" * 52),
                ("hex-64-zeros", "0" * 64),
                ("sha256-colon-52-zeros", "sha256:" + "0" * 52),
                ("sha256-colon-64-zeros", "sha256:" + "0" * 64),
                ("sha256-dash-44-zeros", "sha256-" + "0" * 44),
                ("sha256-colon-empty", "sha256:"),
            ):
                literal = fmt(body)
                for wrap_label, expr in (
                    ("parens", f"({literal})"),
                    ("with-lib", f"with lib; {literal}"),
                    ("assert-true", f"assert true; {literal}"),
                    ("with-assert-parens", f"with lib; assert true; ({literal})"),
                ):
                    with self.subTest(wrapped=wrap_label, body=body_label, form=form_name):
                        self.write(NIX_PACKAGE, f"{header}  cargoHash = {expr};\n")
                        self.assert_parity_clean_stderr(1, expected_diag)

        accepted_bodies = (
            ("valid-sri", "sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="),
            ("valid-sri-leading-zeros", "sha256-0000RgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="),
            ("valid-base32-leading-zeros", "0000" + "1" * 48),
            ("valid-sha256-colon-base32-leading-zeros", "sha256:0000" + "1" * 48),
            ("valid-base32-51-zeros-then-1", "0" * 51 + "1"),
            ("valid-sha256-colon-base32-51-zeros-then-1", "sha256:" + "0" * 51 + "1"),
            ("valid-hex-leading-zeros", "0000" + "a" * 60),
            ("valid-sha256-colon-hex-leading-zeros", "sha256:0000" + "a" * 60),
            ("valid-hex-63-zeros-then-a", "0" * 63 + "a"),
            ("valid-sha256-colon-hex-63-zeros-then-a", "sha256:" + "0" * 63 + "a"),
        )
        for form_name, fmt in quote_forms[:2]:
            for label, body in accepted_bodies:
                literal = fmt(body)
                with self.subTest(accepted=label, form=form_name):
                    self.write(NIX_PACKAGE, f"{header}  cargoHash = {literal};\n")
                    self.assert_parity_clean_stderr(0)

    def test_pkgbuild_parity_guards_cargo_lock_sha256_pin_beside_cargo_hash(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        self.assert_parity_clean_stderr(0)
        original_lock = (ROOT / "Cargo.lock").read_text()
        nix_text = (ROOT / NIX_PACKAGE).read_text()
        expected_line = determinism.line_at(nix_text, nix_text.index("# Cargo.lock sha256 "))
        version_match = re.search(r'(?m)^name = "flea"\nversion = "([^"]+)"$', original_lock)
        self.assertIsNotNone(version_match)
        bumped_version = "0.7.0" if version_match[1] != "0.7.0" else "0.8.0"
        bumped_lock = (
            original_lock[:version_match.start(1)]
            + bumped_version
            + original_lock[version_match.end(1):]
        )
        self.assertNotEqual(bumped_lock, original_lock)
        self.write("Cargo.lock", bumped_lock)
        bumped_sha = hashlib.sha256(bumped_lock.encode("utf-8")).hexdigest()
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:{expected_line} recompute cargoHash for updated Cargo.lock ({bumped_sha})",
        )
        self.write("Cargo.lock", original_lock)
        nix_without_lock_sha = re.sub(r"(?m)^[ \t]*# Cargo\.lock sha256 [0-9a-f]{64}[^\n]*\n", "", nix_text)
        self.assertNotEqual(nix_without_lock_sha, nix_text)
        self.write(NIX_PACKAGE, nix_without_lock_sha)
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 record the Cargo.lock sha256 comment beside cargoHash",
        )

    def test_pkgbuild_parity_ignores_cargo_lock_sha256_decoys_and_checks_all_comments(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        valid_hash = '"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="'
        actual_sha = hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest()
        stale_sha = ("0" if actual_sha[0] != "0" else "1") + actual_sha[1:]

        # Matching decoys inside strings or block comments cannot satisfy a missing real line-comment pin.
        for label, decoy in (
            ("double-quoted-string", f'  note = "# Cargo.lock sha256 {actual_sha}";\n'),
            ("indented-string", f"  installPhase = ''\n    # Cargo.lock sha256 {actual_sha}\n  '';\n"),
            ("block-comment", f"  /* # Cargo.lock sha256 {actual_sha} */\n"),
        ):
            with self.subTest(missing_with_decoy=label):
                self.write(
                    NIX_PACKAGE,
                    f"# gpui-omarchy {pin}\n{decoy}  cargoHash = {valid_hash};\n",
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 record the Cargo.lock sha256 comment beside cargoHash",
                )

        # Matching decoys above a stale real pin cannot mask the stale pin, and the real pin line is reported.
        for label, decoy, expected_line in (
            ("double-quoted-string", f'  note = "# Cargo.lock sha256 {actual_sha}";\n', 3),
            ("indented-string", f"  installPhase = ''\n    # Cargo.lock sha256 {actual_sha}\n  '';\n", 5),
            ("block-comment", f"  /* # Cargo.lock sha256 {actual_sha} */\n", 3),
        ):
            with self.subTest(stale_after_decoy=label):
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"{decoy}"
                        f"  # Cargo.lock sha256 {stale_sha}\n"
                        f"  cargoHash = {valid_hash};\n"
                    ),
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:{expected_line} recompute cargoHash for updated Cargo.lock ({actual_sha})",
                )

        # Mismatched decoys inside strings or block comments above a valid real pin do not cause false failures.
        for label, decoy in (
            ("double-quoted-string", f'  note = "# Cargo.lock sha256 {stale_sha}";\n'),
            ("indented-string", f"  installPhase = ''\n    # Cargo.lock sha256 {stale_sha}\n  '';\n"),
            ("block-comment", f"  /* # Cargo.lock sha256 {stale_sha} */\n"),
            (
                "all-decoys-combined",
                (
                    f'  note = "# Cargo.lock sha256 {stale_sha}";\n'
                    f"  installPhase = ''\n    # Cargo.lock sha256 {stale_sha}\n  '';\n"
                    f"  /* # Cargo.lock sha256 {stale_sha} */\n"
                ),
            ),
        ):
            with self.subTest(valid_after_mismatched_decoy=label):
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"{decoy}"
                        f"  # Cargo.lock sha256 {actual_sha}\n"
                        f"  cargoHash = {valid_hash};\n"
                    ),
                )
                self.assert_parity_clean_stderr(0)

        # Duplicate real line-comment pins fail at the exact stale pin line regardless of order.
        for label, comments, expected_line in (
            (
                "valid-then-stale",
                f"  # Cargo.lock sha256 {actual_sha}\n  # Cargo.lock sha256 {stale_sha}\n",
                3,
            ),
            (
                "stale-then-valid",
                f"  # Cargo.lock sha256 {stale_sha}\n  # Cargo.lock sha256 {actual_sha}\n",
                2,
            ),
            (
                "same-line-valid-then-stale",
                f"  # Cargo.lock sha256 {actual_sha} # Cargo.lock sha256 {stale_sha}\n",
                2,
            ),
        ):
            with self.subTest(duplicate_real_pin=label):
                self.write(
                    NIX_PACKAGE,
                    f"# gpui-omarchy {pin}\n{comments}  cargoHash = {valid_hash};\n",
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:{expected_line} recompute cargoHash for updated Cargo.lock ({actual_sha})",
                )

    def test_pkgbuild_parity_handles_literal_dollar_pairs_in_nix_strings(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        valid_hash = '"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="'
        original_lock = (ROOT / "Cargo.lock").read_text()
        actual_sha = hashlib.sha256(original_lock.encode("utf-8")).hexdigest()
        zero_sha = "0" * 64
        stale_sha = ("0" if actual_sha[0] != "0" else "1") + actual_sha[1:]
        version_match = re.search(r'(?m)^name = "flea"\nversion = "([^"]+)"$', original_lock)
        self.assertIsNotNone(version_match)
        bumped_version = "0.7.0" if version_match[1] != "0.7.0" else "0.8.0"
        bumped_lock = (
            original_lock[:version_match.start(1)]
            + bumped_version
            + original_lock[version_match.end(1):]
        )
        bumped_sha = hashlib.sha256(bumped_lock.encode("utf-8")).hexdigest()

        string_forms = (
            ("double-quoted", '"', '"'),
            ("indented", "''", "''"),
        )

        # Literal "$${" or ''$${'' directly before the real pin must not open an unclosed interpolation.
        for form_name, open_q, close_q in string_forms:
            with self.subTest(bumped_lock_after_literal_dd_brace=form_name):
                self.write("Cargo.lock", bumped_lock)
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"  note = {open_q}$${{{close_q};\n"
                        f"  # Cargo.lock sha256 {actual_sha}\n"
                        f"  cargoHash = {valid_hash};\n"
                    ),
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 recompute cargoHash for updated Cargo.lock ({bumped_sha})",
                )
            with self.subTest(placeholder_hash_after_literal_dd_brace=form_name):
                self.write("Cargo.lock", original_lock)
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"  note = {open_q}$${{{close_q};\n"
                        f"  # Cargo.lock sha256 {actual_sha}\n"
                        "  cargoHash = lib.fakeHash;\n"
                    ),
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:4 replace empty or placeholder cargoHash",
                )

            # Multiline literal "$${\n # Cargo.lock sha256 ...\n toString 1\n}" stays masked in both forms.
            with self.subTest(missing_pin_masked_by_literal_dd_brace=form_name):
                self.write("Cargo.lock", original_lock)
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"  note = {open_q}$${{\n"
                        f" # Cargo.lock sha256 {actual_sha}\n"
                        f" toString 1\n"
                        f"}}{close_q};\n"
                        f"  cargoHash = {valid_hash};\n"
                    ),
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 record the Cargo.lock sha256 comment beside cargoHash",
                )

            with self.subTest(valid_pin_with_zero_decoy_in_literal_dd_brace=form_name):
                self.write("Cargo.lock", original_lock)
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"  note = {open_q}$${{\n"
                        f" # Cargo.lock sha256 {zero_sha}\n"
                        f" toString 1\n"
                        f"}}{close_q};\n"
                        f"  # Cargo.lock sha256 {actual_sha}\n"
                        f"  cargoHash = {valid_hash};\n"
                    ),
                )
                self.assert_parity_clean_stderr(0)

            # Dollar counts 1..4 before '{': odd counts open real interpolation; even counts stay literal.
            for count in (1, 2, 3, 4):
                dollars = "$" * count
                if count % 2 == 1:
                    with self.subTest(odd_dollar_interp_stale=form_name, count=count):
                        self.write("Cargo.lock", original_lock)
                        self.write(
                            NIX_PACKAGE,
                            (
                                f"# gpui-omarchy {pin}\n"
                                f"  note = {open_q}{dollars}{{\n"
                                f" # Cargo.lock sha256 {stale_sha}\n"
                                f" toString 1\n"
                                f"}}{close_q};\n"
                                f"  # Cargo.lock sha256 {actual_sha}\n"
                                f"  cargoHash = {valid_hash};\n"
                            ),
                        )
                        self.assert_parity_clean_stderr(
                            1,
                            f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 recompute cargoHash for updated Cargo.lock ({actual_sha})",
                        )
                    with self.subTest(odd_dollar_interp_valid=form_name, count=count):
                        self.write("Cargo.lock", original_lock)
                        self.write(
                            NIX_PACKAGE,
                            (
                                f"# gpui-omarchy {pin}\n"
                                f"  note = {open_q}{dollars}{{\n"
                                f" # Cargo.lock sha256 {actual_sha}\n"
                                f" toString 1\n"
                                f"}}{close_q};\n"
                                f"  cargoHash = {valid_hash};\n"
                            ),
                        )
                        self.assert_parity_clean_stderr(0)
                else:
                    with self.subTest(even_dollar_literal_missing_pin=form_name, count=count):
                        self.write("Cargo.lock", original_lock)
                        self.write(
                            NIX_PACKAGE,
                            (
                                f"# gpui-omarchy {pin}\n"
                                f"  note = {open_q}{dollars}{{\n"
                                f" # Cargo.lock sha256 {actual_sha}\n"
                                f" toString 1\n"
                                f"}}{close_q};\n"
                                f"  cargoHash = {valid_hash};\n"
                            ),
                        )
                        self.assert_parity_clean_stderr(
                            1,
                            f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 record the Cargo.lock sha256 comment beside cargoHash",
                        )
                    with self.subTest(even_dollar_literal_mismatched_decoy=form_name, count=count):
                        self.write("Cargo.lock", original_lock)
                        self.write(
                            NIX_PACKAGE,
                            (
                                f"# gpui-omarchy {pin}\n"
                                f"  note = {open_q}{dollars}{{\n"
                                f" # Cargo.lock sha256 {stale_sha}\n"
                                f" toString 1\n"
                                f"}}{close_q};\n"
                                f"  # Cargo.lock sha256 {actual_sha}\n"
                                f"  cargoHash = {valid_hash};\n"
                            ),
                        )
                        self.assert_parity_clean_stderr(0)

            # Boundary cases: "$$" and ''$$'' close cleanly right after $$.
            with self.subTest(closing_boundary_valid=form_name):
                self.write("Cargo.lock", original_lock)
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"  note = {open_q}$${close_q};\n"
                        f"  # Cargo.lock sha256 {actual_sha}\n"
                        f"  cargoHash = {valid_hash};\n"
                    ),
                )
                self.assert_parity_clean_stderr(0)
            with self.subTest(closing_boundary_placeholder_after=form_name):
                self.write("Cargo.lock", original_lock)
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"  note = {open_q}$${close_q};\n"
                        f"  # Cargo.lock sha256 {actual_sha}\n"
                        "  cargoHash = lib.fakeHash;\n"
                    ),
                )
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:4 replace empty or placeholder cargoHash",
                )

        # Escapes (\${ and ''${) still run before $$ / ${ handling.
        self.write("Cargo.lock", original_lock)
        self.write(
            NIX_PACKAGE,
            (
                f"# gpui-omarchy {pin}\n"
                '  dqEsc = "\\${";\n'
                "  indEsc = ''\n"
                "    ''${\n"
                "  '';\n"
                f"  # Cargo.lock sha256 {actual_sha}\n"
                "  cargoHash = lib.fakeHash;\n"
            ),
        )
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:7 replace empty or placeholder cargoHash",
        )

    def test_pkgbuild_parity_handles_quoted_nix_attrs_and_expr_prefixes(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        valid_hash = '"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="'
        dup_lock = (
            f'[[package]]\nname = "gpui"\nversion = "0.3.0"\n'
            f'source = "git+https://github.com/thisisgm/gpui-omarchy?rev={pin}#{pin}"\n'
            '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            'source = "git+https://github.com/Veykril/async-task?rev=e91a66cfe9fbdbebe189d86a30d7957cececdc71#e91a66cfe9fbdbebe189d86a30d7957cececdc71"\n'
        )
        dup_sha = hashlib.sha256(dup_lock.encode("utf-8")).hexdigest()
        self.write("Cargo.lock", dup_lock)

        # Quoted static attribute names at assignment positions are caught at exact lines.
        for label, snippet, expected_diag in (
            (
                "quoted-cargoLock-dotted",
                f'# gpui-omarchy {pin}\n\n  "cargoLock".lockFile = ../../Cargo.lock;\n',
                f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 use cargoHash instead of cargoLock for duplicated crate source(s): async-task 4.8.0",
            ),
            (
                "quoted-cargoLock-direct",
                f'# gpui-omarchy {pin}\n\n  "cargoLock" = {{ lockFile = ../../Cargo.lock; }};\n',
                f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 use cargoHash instead of cargoLock for duplicated crate source(s): async-task 4.8.0",
            ),
            (
                "quoted-cargoHash-placeholder",
                f'# gpui-omarchy {pin}\n# Cargo.lock sha256 {dup_sha}\n  "cargoHash" = lib.fakeHash;\n',
                f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 replace empty or placeholder cargoHash",
            ),
            (
                "with-lib-fakeHash",
                f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {dup_sha}\n  cargoHash = with lib; fakeHash;\n",
                f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 replace empty or placeholder cargoHash",
            ),
            (
                "assert-true-lib-fakeHash",
                f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {dup_sha}\n  cargoHash = assert true; lib.fakeHash;\n",
                f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 replace empty or placeholder cargoHash",
            ),
            (
                "with-lib-assert-true-fakeHash",
                f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {dup_sha}\n  cargoHash = with lib; assert true; fakeHash;\n",
                f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 replace empty or placeholder cargoHash",
            ),
        ):
            with self.subTest(case=label):
                self.write(NIX_PACKAGE, snippet)
                self.assert_parity_clean_stderr(1, expected_diag)

        # String values, dotted sub-attributes, and valid hashes after with/assert or non-keyword identifiers pass.
        self.write(
            NIX_PACKAGE,
            (
                f"# gpui-omarchy {pin}\n"
                f"# Cargo.lock sha256 {dup_sha}\n"
                f"  cargoHash = assert true; {valid_hash};\n"
                '  note = "cargoLock = {};";\n'
                '  note2 = "cargoHash = lib.fakeHash;";\n'
                "  indented = ''\"cargoLock\" = {}; \"cargoHash\" = lib.fakeHash;'';\n"
                '  foo."cargoLock".lockFile = ../../Cargo.lock;\n'
                '  foo . "cargoHash" = lib.fakeHash;\n'
                "  other = with lib; fakeHash;\n"
            ),
        )
        self.assert_parity_clean_stderr(0)

        # Identifiers containing 'with'/'assert' (within, reassert) do not swallow the binding terminator.
        for ident in ("within", "reassert"):
            with self.subTest(ident=ident):
                self.write(
                    NIX_PACKAGE,
                    (
                        f"# gpui-omarchy {pin}\n"
                        f"# Cargo.lock sha256 {dup_sha}\n"
                        f"  cargoHash = {ident};\n"
                        "  other = lib.fakeHash;\n"
                    ),
                )
                self.assert_parity_clean_stderr(0)

    def test_pkgbuild_parity_handles_nix_comments_strings_and_dotted_cargo_lock(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        valid_hash = '"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="'
        single_lock = (
            f'[[package]]\nname = "gpui"\nversion = "0.3.0"\n'
            f'source = "git+https://github.com/thisisgm/gpui-omarchy?rev={pin}#{pin}"\n'
            '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
        )
        dup_lock = (
            single_lock
            + '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            + 'source = "git+https://github.com/Veykril/async-task?rev=e91a66cfe9fbdbebe189d86a30d7957cececdc71#e91a66cfe9fbdbebe189d86a30d7957cececdc71"\n'
        )
        multi_dup_lock = (
            dup_lock
            + '[[package]]\nname = "alpha"\nversion = "1.0.0"\n'
            + 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            + '[[package]]\nname = "alpha"\nversion = "1.0.0"\n'
            + 'source = "git+https://example.org/alpha?rev=1111111111111111111111111111111111111111#1111111111111111111111111111111111111111"\n'
        )

        # Single-source Cargo.lock permits cargoLock (direct or dotted).
        self.write("Cargo.lock", single_lock)
        self.write(
            NIX_PACKAGE,
            f"# gpui-omarchy {pin}\n  cargoLock.lockFile = ../../Cargo.lock;\n",
        )
        self.assert_parity_clean_stderr(0)

        # Block-commented cargoLock and placeholder cargoHash beside valid cargoHash are ignored.
        dup_sha = hashlib.sha256(dup_lock.encode("utf-8")).hexdigest()
        self.write("Cargo.lock", dup_lock)
        self.write(
            NIX_PACKAGE,
            (
                f"# gpui-omarchy {pin}\n"
                f"# Cargo.lock sha256 {dup_sha}\n"
                "  /*\n"
                "    cargoLock = {\n"
                "      lockFile = ../../Cargo.lock;\n"
                "    };\n"
                "    cargoHash = lib.fakeHash;\n"
                "  */\n"
                f"  cargoHash = {valid_hash};\n"
            ),
        )
        self.assert_parity_clean_stderr(0)

        # Strings with escapes, comment-like tokens, and nested interpolation do not trigger false positives.
        self.write(
            NIX_PACKAGE,
            (
                f"# gpui-omarchy {pin}\n"
                f"# Cargo.lock sha256 {dup_sha}\n"
                f"  cargoHash = {valid_hash};\n"
                '  note = "escaped \\" /* not a comment */ cargoLock = {}; cargoHash = \\"\\";";\n'
                "  postInstall = ''\n"
                "    # shell comment with ''$HOME and ''' literal\n"
                "    cargoLock = foo\n"
                '    cargoHash = ""\n'
                "    ${lib.optionalString true ''\n"
                "      cargoLock.lockFile = ../../Cargo.lock;\n"
                "    ''}\n"
                "  '';\n"
            ),
        )
        self.assert_parity_clean_stderr(0)

        # Escaped backslashes and indented-string escapes close strings cleanly before active cargoHash.
        self.write(
            NIX_PACKAGE,
            (
                f"# gpui-omarchy {pin}\n"
                f"# Cargo.lock sha256 {dup_sha}\n"
                '  escaped = "trailing backslash \\\\";\n'
                "  indented = ''keep ''' and ''$ and ''\\n inside'';\n"
                '  cargoHash = /* TODO */ "";\n'
            ),
        )
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:5 replace empty or placeholder cargoHash",
        )

        # Dotted cargoLock attributes and tabs around '=' are rejected at exact line numbers.
        for label, snippet, expected_line in (
            (
                "dotted-lockFile-and-outputHashes",
                (
                    f"# gpui-omarchy {pin}\n\n"
                    "  cargoLock.lockFile = ../../Cargo.lock;\n"
                    "  cargoLock.outputHashes = {\n"
                    '    "gpui-0.3.0" = "sha256-0000000000000000000000000000000000000000000=";\n'
                    "  };\n"
                ),
                3,
            ),
            (
                "dotted-outputHashes-only",
                (
                    f"# gpui-omarchy {pin}\n"
                    "  cargoLock.outputHashes = {\n"
                    '    "gpui-0.3.0" = "sha256-0000000000000000000000000000000000000000000=";\n'
                    "  };\n"
                ),
                2,
            ),
            (
                "dotted-spaces-and-tabs",
                f"# gpui-omarchy {pin}\n\n\tcargoLock\t.\tlockFile\t=\t../../Cargo.lock;\n",
                3,
            ),
            (
                "direct-tabs",
                f"# gpui-omarchy {pin}\n\n\tcargoLock\t=\t{{ lockFile = ../../Cargo.lock; }};\n",
                3,
            ),
        ):
            with self.subTest(case=label):
                self.write(NIX_PACKAGE, snippet)
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:{expected_line} use cargoHash instead of cargoLock for duplicated crate source(s): async-task 4.8.0",
                )

        # Multiple duplicate (name, version) groups are reported in deterministic sorted order.
        self.write("Cargo.lock", multi_dup_lock)
        self.write(
            NIX_PACKAGE,
            f"# gpui-omarchy {pin}\n\n  cargoLock.lockFile = ../../Cargo.lock;\n",
        )
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 use cargoHash instead of cargoLock for duplicated crate source(s): alpha 1.0.0, async-task 4.8.0",
        )

    def test_pkgbuild_parity_requires_nix_vendor_configuration(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        pin = re.search(r'gpui-omarchy[^"#]*#([0-9a-f]{40})', (ROOT / "Cargo.lock").read_text())[1]
        real_nix = (ROOT / NIX_PACKAGE).read_text()
        real_lock = (ROOT / "Cargo.lock").read_text()
        valid_hash = '"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE="'
        single_lock = (
            f'[[package]]\nname = "gpui"\nversion = "0.3.0"\n'
            f'source = "git+https://github.com/thisisgm/gpui-omarchy?rev={pin}#{pin}"\n'
            '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
        )
        dup_lock = (
            single_lock
            + '[[package]]\nname = "async-task"\nversion = "4.8.0"\n'
            + 'source = "git+https://github.com/Veykril/async-task?rev=e91a66cfe9fbdbebe189d86a30d7957cececdc71#e91a66cfe9fbdbebe189d86a30d7957cececdc71"\n'
        )
        dup_sha = hashlib.sha256(dup_lock.encode("utf-8")).hexdigest()
        single_sha = hashlib.sha256(single_lock.encode("utf-8")).hexdigest()

        # Deleting cargoHash from the real recipe (with duplicated Cargo.lock) fails at line 1.
        without_cargo_hash = re.sub(r'(?m)^[ \t]*cargoHash[ \t]*=[^\n]*\n', "", real_nix)
        self.assertNotEqual(without_cargo_hash, real_nix)
        self.write("Cargo.lock", real_lock)
        self.write(NIX_PACKAGE, without_cargo_hash)
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 configure cargoHash for Nix vendoring",
        )

        # Deleting cargoHash from a single-source recipe (no cargoLock either) fails at line 1.
        self.write("Cargo.lock", single_lock)
        self.write(NIX_PACKAGE, f"# gpui-omarchy {pin}\n  pname = \"flea\";\n")
        self.assert_parity_clean_stderr(
            1,
            f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 configure cargoHash or cargoLock for Nix vendoring",
        )

        # Commented-out, string-embedded, or dotted-only cargoHash/cargoLock declarations do not satisfy vendoring.
        missing_snippets = (
            ("line-comment-cargoHash", f"  # cargoHash = {valid_hash};\n"),
            ("block-comment-cargoHash", f"  /* cargoHash = {valid_hash}; */\n"),
            ("double-quoted-string-cargoHash", f'  note = "cargoHash = \\"sha256-GmXsRgRwpk7JpWpTR7U8vcup/eebjrtahYHZPr6hTUE=\\";";\n'),
            ("indented-string-cargoHash", f"  note = ''\n    cargoHash = {valid_hash};\n  '';\n"),
            ("dotted-subattr-cargoHash", f"  foo.cargoHash = {valid_hash};\n"),
            ("dotted-subattr-cargoLock", "  foo.cargoLock.lockFile = ../../Cargo.lock;\n"),
        )
        for lock_label, lock_text, lock_sha, expected_msg in (
            ("duplicated", dup_lock, dup_sha, "configure cargoHash for Nix vendoring"),
            ("single-source", single_lock, single_sha, "configure cargoHash or cargoLock for Nix vendoring"),
        ):
            self.write("Cargo.lock", lock_text)
            for label, body in missing_snippets:
                with self.subTest(lock=lock_label, case=label):
                    self.write(
                        NIX_PACKAGE,
                        f"# gpui-omarchy {pin}\n# Cargo.lock sha256 {lock_sha}\n{body}",
                    )
                    self.assert_parity_clean_stderr(
                        1,
                        f"FAIL pkgbuild-parity {NIX_PACKAGE}:1 {expected_msg}",
                    )

        # Single-source cargoLock (direct or dotted, unquoted or quoted) continues to pass,
        # while the same forms fail on duplicated Cargo.lock at the cargoLock line.
        cargo_lock_forms = (
            ("direct", "  cargoLock = {\n    lockFile = ../../Cargo.lock;\n  };\n"),
            ("dotted", "  cargoLock.lockFile = ../../Cargo.lock;\n"),
            ("quoted-direct", '  "cargoLock" = {\n    lockFile = ../../Cargo.lock;\n  };\n'),
            ("quoted-dotted", '  "cargoLock".lockFile = ../../Cargo.lock;\n'),
        )
        for label, body in cargo_lock_forms:
            with self.subTest(single_source_cargoLock=label):
                self.write("Cargo.lock", single_lock)
                self.write(NIX_PACKAGE, f"# gpui-omarchy {pin}\n\n{body}")
                self.assert_parity_clean_stderr(0)
            with self.subTest(duplicated_cargoLock=label):
                self.write("Cargo.lock", dup_lock)
                self.write(NIX_PACKAGE, f"# gpui-omarchy {pin}\n\n{body}")
                self.assert_parity_clean_stderr(
                    1,
                    f"FAIL pkgbuild-parity {NIX_PACKAGE}:3 use cargoHash instead of cargoLock for duplicated crate source(s): async-task 4.8.0",
                )

    def test_pkgbuild_parity_rejects_malformed_cargo_lock_without_traceback(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        for broken in (
            "[[package\nname = 'broken'\n",
            '[[package]]\nname = "unterminated\n',
        ):
            with self.subTest(broken=broken):
                self.write("Cargo.lock", broken)
                self.assert_parity_clean_stderr(1, "FAIL pkgbuild-parity Cargo.lock:1 parse Cargo.lock")

    def test_pkgbuild_parity_rejects_invalid_cargo_lock_entries_without_traceback(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        cases = (
            'package = "not-a-list"\n',
            'package = ["not-a-table"]\n',
            '[[package]]\nversion = "1.0.0"\nsource = "registry+https://example.org/index"\n',
            '[[package]]\nname = "demo"\nsource = "registry+https://example.org/index"\n',
            '[[package]]\nname = 42\nversion = "1.0.0"\nsource = "registry+https://example.org/index"\n',
            '[[package]]\nname = "demo"\nversion = 100\nsource = "registry+https://example.org/index"\n',
            '[[package]]\nname = ""\nversion = "1.0.0"\nsource = "registry+https://example.org/index"\n',
            '[[package]]\nname = "demo"\nversion = "1.0.0"\nsource = 99\n',
        )
        for contents in cases:
            with self.subTest(contents=contents):
                self.write("Cargo.lock", contents)
                self.assert_parity_clean_stderr(1, "FAIL pkgbuild-parity Cargo.lock:1 parse Cargo.lock")

    def test_pkgbuild_parity_requires_the_makefile_catalog_guard(self):
        for path in PARITY_INPUTS:
            self.write(path, (ROOT / path).read_text())
        makefile = (ROOT / "Makefile").read_text()
        self.write("Makefile", makefile.replace(" || exit 1; done", "; done"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "FAIL pkgbuild-parity Makefile:")

    def test_pkgbuild_parity_checks_makefile_even_with_inline_source_recipe(self):
        source = (ROOT / "PKGBUILD").read_text()
        prebuilt = (ROOT / PACKAGES).read_text()
        # Sample input: package() {\n  cd "$_pkgname-$pkgver-linux-$CARCH"\n  install -Dm755 flea-gui ...\n}\n
        inline_recipe = prebuilt.split('  cd "$_pkgname-$pkgver-linux-$CARCH"\n', 1)[1].rsplit("\n}", 1)[0]
        inline_source = source.replace('  make DESTDIR="$pkgdir" VERSION="$pkgver-$pkgrel" install', inline_recipe)
        self.write("PKGBUILD", inline_source)
        self.write(PACKAGES, prebuilt)
        for path in (NIX_PACKAGE, "Cargo.lock"):
            self.write(path, (ROOT / path).read_text())
        makefile = (ROOT / "Makefile").read_text()
        self.write("Makefile", makefile)
        self.assert_result("flea-pkgbuild-parity", self.root, 0)
        self.write("PKGBUILD", inline_source.replace("install -Dm755 flea-gui", "install -Dm644 flea-gui", 1))
        self.assert_result("flea-pkgbuild-parity", self.root, 1,
                           "align package() install commands with Makefile")
        self.write("PKGBUILD", inline_source)
        self.write("Makefile", makefile.replace(" || exit 1; done", "; done"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1,
                           "keep the catalog install loop guarded with || exit 1")

    def test_core_dependency_rejects_transitive_and_aliased_packages(self):
        manifest = '[package]\nname = "flea"\nversion = "1.0.0"\n'
        locked = ('[[package]]\nname = "flea"\nversion = "1.0.0"\n'
                  'dependencies = ["bridge 1.0.0"]\n'
                  '[[package]]\nname = "bridge"\nversion = "1.0.0"\n'
                  '[[package]]\nname = "bridge"\nversion = "2.0.0"\n'
                  'dependencies = ["zbus"]\n'
                  '[[package]]\nname = "zbus"\nversion = "1.0.0"\n')
        metadata = {
            "packages": [{"id": "core", "name": "flea", "version": "1.0.0"},
                         {"id": "gui", "name": "gpui-pre", "version": "1.0.0",
                          "source": "git+https://example.org/gpui?rev=" + "a" * 40 + "#" + "a" * 40}],
            "workspace_members": ["core"],
            "resolve": {"root": "core", "nodes": [{"id": "core", "dependencies": []}, {"id": "gui"}]},
        }
        policy = {"fork": {"url": "https://example.org/gpui", "rev": "a" * 40}}
        self.write("Cargo.toml", manifest)
        self.write("Cargo.lock", locked)
        paths = [Path("Cargo.toml")]
        self.assertEqual(source_checks(self.root, paths, metadata, policy), [])
        self.write("Cargo.lock", locked.replace('"bridge 1.0.0"]', '"bridge 2.0.0"]'))
        self.assertIn("core-deps Cargo.lock:1 remove forbidden dependency flea -> bridge -> zbus",
                      source_checks(self.root, paths, metadata, policy))
        registry = "registry+https://example.org/index"
        alternate = (f'[[package]]\nname = "bridge"\nversion = "1.0.0"\nsource = "{registry}/alternate"\n'
                     'dependencies = ["zbus"]\n')
        qualified = locked.replace('"bridge 1.0.0"', f'"bridge 1.0.0 ({registry})"').replace(
            'name = "bridge"\nversion = "1.0.0"\n',
            f'name = "bridge"\nversion = "1.0.0"\nsource = "{registry}"\n')
        self.write("Cargo.lock", qualified + alternate)
        self.assertEqual(source_checks(self.root, paths, metadata, policy), [])
        self.write("Cargo.lock", qualified.replace(f"({registry})", f"({registry}/alternate)") + alternate)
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
