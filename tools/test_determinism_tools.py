"""Positive controls and planted regressions for Tier 0 static checks."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
from tools.gpui_lint.cargo import resolved_core_checks, source_checks
from tools.gpui_lint.checks import source_checks as rust_checks
from tools.gpui_lint.lex import tokens
from tools.gpui_lint.rust import functions


ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ".github/workflows/ci.yml"
PACKAGES = "packaging/flea-bin/PKGBUILD"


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

    def test_hook_check_guard_covers_new_inputs(self):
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

    def test_pkgbuild_parity_requires_the_makefile_catalog_guard(self):
        for path in ("PKGBUILD", "Makefile", PACKAGES):
            self.write(path, (ROOT / path).read_text())
        makefile = (ROOT / "Makefile").read_text()
        self.write("Makefile", makefile.replace(" || exit 1; done", "; done"))
        self.assert_result("flea-pkgbuild-parity", self.root, 1, "FAIL pkgbuild-parity Makefile:")

    def test_pkgbuild_parity_checks_makefile_even_with_inline_source_recipe(self):
        source = (ROOT / "PKGBUILD").read_text()
        prebuilt = (ROOT / PACKAGES).read_text()
        inline_recipe = prebuilt.split('  cd "$_pkgname-$pkgver-linux-$CARCH"\n', 1)[1].rsplit("\n}", 1)[0]
        inline_source = source.replace('  make DESTDIR="$pkgdir" VERSION="$pkgver-$pkgrel" install', inline_recipe)
        self.write("PKGBUILD", inline_source)
        self.write(PACKAGES, prebuilt)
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

    def test_hot_surfaces_and_image_decode(self):
        policy = json.loads((ROOT / "tools/gpui-lint.json").read_text())
        policy["ui_callbacks"] = []
        policy["blocking_exceptions"] = []
        policy["color_modules"] = []

        def unit(path, fmt, source, prefix=""):
            module = "flea_gui::" + fmt
            ts = tokens(prefix + source)
            found, elements, _ = functions(ts, module, path)
            return {"path": path, "module": module, "tokens": ts, "functions": found,
                    "elements": elements}

        def element(entry, paint=""):
            e = entry["element"]
            return (f"impl Element for {e} {{ fn request_layout() {{}} "
                    f"fn prepaint() {{}} fn paint() {{ {paint} }} }}")

        listing, columns, grid, menus = policy["hot_surfaces"]
        units = [
            unit(listing["path"], "list", element(listing), "const ROW_HEIGHT: f32 = 31.; "),
            unit(columns["path"], "columns", element(columns), "use crate::list::ROW_HEIGHT; "),
            unit(grid["path"], "grid", "struct GridElement;"),
            unit(grid["implementation"], "grid::paint", element(grid)),
            unit(menus["path"], "menu", "fn paint_card() {}"),
        ]
        self.assertEqual(rust_checks(units, policy), [])
        for index in (1, 2, 3, 4):
            with self.subTest(missing=units[index]["path"]):
                self.assertTrue(rust_checks(units[:index] + units[index + 1:], policy))
        for index, body in ((1, "div();"), (3, "uniform_list();"), (4, "child();")):
            with self.subTest(child_tree=units[index]["path"]):
                original = units[index]
                source = "fn paint_card() { " + body + " }" if index == 4 else element(
                    columns if index == 1 else grid, body)
                edit = unit(original["path"], original["module"].removeprefix("flea_gui::"),
                            source, "use crate::list::ROW_HEIGHT; " if index == 1 else "")
                errors = rust_checks(units[:index] + [edit] + units[index + 1:], policy)
                self.assertTrue(any("hot surface builds child tree" in error for error in errors), errors)

        for source, symbol in (
            ('fn prep() { image::open("file.png"); }', "image::open"),
            ('use image::load_from_memory as decode; fn prep() { decode(bytes); }', "image::load_from_memory"),
            ('fn prep() { png::Decoder::new(bytes).read_info(); }', "png::Decoder::new"),
            ('fn prep(reader: image::ImageReader<T>) { reader.decode(); }', "image::ImageReader::decode"),
        ):
            with self.subTest(decode=symbol):
                edit = unit(grid["path"], "grid", source)
                errors = rust_checks([*units[:2], edit, *units[3:]], policy)
                self.assertTrue(any(f"UI synchronous image decode {symbol}" in error for error in errors), errors)
        for source in (
            'fn worker() { image::open("file.png"); }',
            'fn paint() { std::thread::spawn(|| image::open("file.png")); }',
            'fn paint() { asset.decode(); image::RgbaImage::from_raw(w, h, pixels); }',
        ):
            worker = unit("crates/flea-gui/src/worker.rs", "worker", source)
            self.assertEqual(rust_checks(units + [worker], policy), [])

    def test_resolved_core_rejects_only_dependencies_reachable_from_flea(self):
        names = ("flea", "bridge", "gpui", "gpui_platform", "gtk4", "zbus", "ashpd")
        packages = [{"id": name, "name": name} for name in names]
        nodes = [{"id": name, "dependencies": []} for name in names]
        metadata = {"packages": packages, "workspace_members": ["flea"],
                    "resolve": {"root": "flea", "nodes": nodes}}
        nodes[1]["dependencies"] = list(names[2:])
        self.assertEqual(resolved_core_checks(metadata), [])
        nodes[0]["dependencies"] = ["bridge", "gpui"]
        errors = resolved_core_checks(metadata)
        self.assertEqual(len(errors), 5)
        for name in names[2:]:
            self.assertTrue(any(error.endswith(f" -> {name}") for error in errors), errors)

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
