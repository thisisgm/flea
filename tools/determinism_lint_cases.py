"""Regression fixtures for the GPUI and Rust AST determinism gates."""
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import runpy
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from tools.gpui_lint.cargo import resolved_core_checks
from tools.gpui_lint.checks import source_checks as rust_checks
from tools.gpui_lint.lex import tokens
from tools.gpui_lint.rust import functions


TOOLS = Path(__file__).resolve().parent


def unit(path, module, source):
    module = "flea_gui::" + module
    ts = tokens(source)
    found, elements, _ = functions(ts, module, path)
    return {"path": path, "module": module, "tokens": ts, "functions": found, "elements": elements}


def element(entry, paint=""):
    return (f"impl Element for {entry['element']} {{ fn request_layout() {{}} "
            f"fn prepaint() {{}} fn paint() {{ {paint} }} }}")


class GpuiLintTests(unittest.TestCase):
    def setUp(self):
        self.policy = json.loads((TOOLS / "gpui-lint.json").read_text())
        self.policy.update(ui_callbacks=[], blocking_exceptions=[], color_modules=[])
        self.listing, self.columns, self.grid, self.menus = self.policy["hot_surfaces"]
        self.units = [
            unit(self.listing["path"], "list", "const ROW_HEIGHT: f32 = 31.; " + element(self.listing)),
            unit(self.columns["path"], "columns", "use crate::list::ROW_HEIGHT; " + element(self.columns)),
            unit(self.grid["path"], "grid", "struct GridElement;"),
            unit(self.grid["implementation"], "grid::paint", element(self.grid)),
            unit(self.menus["path"], "menu", "fn paint_card() {}"),
        ]

    def check_edit(self, index, source, expected):
        original = self.units[index]
        edit = unit(original["path"], original["module"].removeprefix("flea_gui::"), source)
        result = rust_checks(self.units[:index] + [edit] + self.units[index + 1:], self.policy)
        self.assertEqual(result, expected)

    def test_hot_surface_registration(self):
        self.assertEqual(rust_checks(self.units, self.policy), [])
        for index in (1, 2, 3, 4):
            path = self.units[index]["path"]
            if index == 3:
                expected = f"{path}: registered hot surface has no custom Element GridElement"
            else:
                expected = f"{path}: registered hot surface source is missing"
            with self.subTest(missing=path):
                self.assertEqual(rust_checks(self.units[:index] + self.units[index + 1:], self.policy),
                                 [expected])
        self.check_edit(4, "fn renamed() {}",
                        [f"{self.menus['path']}: registered canvas painter paint_card is missing"])
        self.policy["hot_surfaces"].append(self.menus)
        self.assertEqual(rust_checks(self.units, self.policy),
                         ["hot surfaces must register list, columns, grid and long_menus exactly once"])

    def test_hot_surface_element_contract(self):
        self.check_edit(0, element(self.listing), [f"{self.listing['path']}: missing fixed row height ROW_HEIGHT"])
        self.check_edit(1, element(self.columns),
                        [f"{self.columns['path']}: Element file does not use its fixed row height ROW_HEIGHT"])
        self.check_edit(3, "impl Element for GridElement { fn paint() {} }",
                        [f"{self.grid['implementation']}: custom Element must implement layout, prepaint and paint"])

    def test_hot_surface_child_trees(self):
        self.check_edit(1, "use crate::list::ROW_HEIGHT; " + element(self.columns, "div();"),
                        [f"{self.columns['path']}:1: hot surface builds child tree with div"])
        self.check_edit(3, element(self.grid, "uniform_list();"),
                        [f"{self.grid['implementation']}:1: hot surface builds child tree with uniform_list"])
        self.check_edit(4, "fn paint_card() { child(); }",
                        [f"{self.menus['path']}:1: hot surface builds child tree with child"])
        self.check_edit(4, "fn paint_card() {} fn rows() { items.iter().map(|i| div().child(i)); }",
                        [f"{self.menus['path']}:1: hot surface builds child tree with {name}"
                         for name in ("child", "div")])
        self.check_edit(4, "fn paint_card() {} #[cfg(test)] fn fixture() { div(); }", [])

    def test_drawing_unit_image_decode(self):
        for statement, symbol in (
            ('image::open("file.png");', "image::open"),
            ('image::load_from_memory(bytes);', "image::load_from_memory"),
            ('png::Decoder::new(bytes).read_info();', "png::Decoder::new"),
            ('reader.decode();', "image::ImageReader::decode"),
            ('image::codecs::png::PngDecoder::new(bytes);', "image::codecs::png::PngDecoder::new"),
        ):
            with self.subTest(decode=symbol):
                self.check_edit(2, f"fn prep(reader: image::ImageReader<T>) {{ {statement} }}",
                                [f"{self.grid['path']}:1: UI synchronous image decode {symbol} in flea_gui::grid::prep"])
        self.check_edit(2, "fn prep() { image::codecs::png::PngEncoder::new(writer); }", [])
        self.check_edit(2, "use image::load_from_memory as decode; fn prep() { decode(bytes); }",
                        [f"{self.grid['path']}:1: UI synchronous image decode image::load_from_memory in flea_gui::grid::prep"])

    def test_ui_calls_reach_decode_in_non_drawing_module(self):
        path = "crates/flea-gui/src/worker.rs"
        worker = unit(path, "worker", 'fn load_thumb() { image::open("file.png"); }')
        self.assertEqual(rust_checks(self.units + [worker], self.policy), [])
        paint = unit(self.grid["implementation"], "grid::paint",
                     element(self.grid, "crate::worker::load_thumb();"))
        units = [*self.units[:3], paint, self.units[4], worker]
        self.assertEqual(rust_checks(units, self.policy),
                         [f"{path}:1: UI synchronous image decode image::open in flea_gui::worker::load_thumb"])

    def test_drawing_helper_only_reachable_in_background(self):
        path = self.grid["implementation"]
        helper = 'fn load_thumb() { image::open("file.png"); }'
        relay = "fn relay() { load_thumb(); }"
        spawned = "std::thread::spawn(move || relay());"
        expected = [f"{path}:1: UI synchronous image decode image::open in flea_gui::grid::paint::load_thumb"]
        self.check_edit(3, element(self.grid, spawned) + relay + helper, [])
        self.check_edit(3, element(self.grid) + relay + helper, expected)
        self.check_edit(3, element(self.grid, spawned + "load_thumb();") + relay + helper, expected)
        self.check_edit(3, element(self.grid, spawned) + relay + helper +
                        "fn another_entry() { load_thumb(); }", expected)
        self.check_edit(3, element(self.grid, spawned) + relay + helper +
                        "#[cfg(test)] fn another_entry() { load_thumb(); }", [])
        self.check_edit(3, element(self.grid, 'std::thread::spawn(|| image::open("file.png"));'), [])
        self.check_edit(3, element(self.grid, "asset.decode(); image::RgbaImage::from_raw(w, h, pixels);"), [])

    def test_source_checks_resolve_a_method_registered_as_a_helper(self):
        path = self.grid["implementation"]
        source = (element(self.grid, "std::thread::spawn(|| Loader::load_thumb(&Loader));") +
                  'struct Loader; impl Loader { fn load_thumb(&self) { image::open("file.png"); } }')
        edited = unit(path, "grid::paint", source + "fn another_entry(x: Loader) { x.load_thumb(); }")
        helper = next(function for function in edited["functions"] if function.symbol.endswith("::Loader::load_thumb"))
        # Model a method whose receiver is known only through the policy registration.
        helper.signature = []
        units = [*self.units[:3], edited, self.units[4]]
        self.policy["blocking_helpers"] = []
        self.assertEqual(rust_checks(units, self.policy), [])
        self.policy["blocking_helpers"] = [helper.symbol]
        expected = f"{path}:1: UI synchronous image decode image::open in {helper.symbol}"
        self.assertEqual(rust_checks(units, self.policy), [expected])
        background = unit(path, "grid::paint", source)
        next(function for function in background["functions"] if function.symbol == helper.symbol).signature = []
        self.assertEqual(rust_checks([*self.units[:3], background, self.units[4]], self.policy), [])

    def test_resolved_core_requires_local_flea_root(self):
        expected = ["core-deps Cargo metadata: resolve the local root flea package"]
        packages = [{"id": "flea", "name": "flea"}, {"id": "other", "name": "other"}]
        nodes = [{"id": package["id"], "dependencies": []} for package in packages]
        for root, members, graph in (
            (None, ["flea"], nodes),
            ("other", ["flea", "other"], nodes),
            ("flea", ["other"], nodes),
            ("flea", ["flea"], nodes[1:]),
        ):
            with self.subTest(root=root, members=members, graph=graph):
                metadata = {"packages": packages, "workspace_members": members,
                            "resolve": {"root": root, "nodes": graph}}
                self.assertEqual(resolved_core_checks(metadata), expected)

    def test_resolved_core_rejects_only_dependencies_reachable_from_flea(self):
        names = ("flea", "bridge", "gpui", "gpui_platform", "gtk4", "zbus", "ashpd")
        packages = [{"id": name, "name": name} for name in names]
        nodes = [{"id": name, "dependencies": []} for name in names]
        metadata = {"packages": packages, "workspace_members": ["flea"],
                    "resolve": {"root": "flea", "nodes": nodes}}
        nodes[1]["dependencies"] = list(names[2:])
        self.assertEqual(resolved_core_checks(metadata), [])
        nodes[0]["dependencies"] = ["bridge", "gpui"]
        self.assertCountEqual(resolved_core_checks(metadata), [
            "core-deps Cargo metadata: remove forbidden dependency flea -> gpui",
            *(f"core-deps Cargo metadata: remove forbidden dependency flea -> bridge -> {name}"
              for name in names[3:]),
        ])


class AstGrepTests(unittest.TestCase):
    def check_baseline(self, baseline_calls, scanned_calls):
        path = "src/store.rs"
        findings = [{"file": path, "ruleId": "no-lossy-filename-utf8", "severity": "warning",
                     "text": call, "range": {"start": {"line": line}}, "message": "Preserve filesystem names"}
                    for line, call in enumerate(scanned_calls, start=5)]
        argv = ["ast-grep"]
        test = subprocess.CompletedProcess([*argv, "test"], 0)
        scan = subprocess.CompletedProcess([*argv, "scan"], 0, stdout=json.dumps(findings))
        main = runpy.run_path(str(TOOLS / "flea-ast-grep"))["main"]
        output = StringIO()
        with TemporaryDirectory() as folder:
            baseline = Path(folder) / "lossy-baseline.json"
            baseline.write_text(json.dumps({path: baseline_calls}))
            with (patch.dict(main.__globals__, BASELINE=baseline),
                  patch("subprocess.check_output", return_value="ast-grep 0.51.0\n"),
                  patch("subprocess.run", side_effect=[test, scan]),
                  redirect_stdout(output)):
                rc = main()
        return rc, output.getvalue().splitlines()

    def test_lossy_baseline_rejects_stale_headroom(self):
        call = "path.to_string_lossy()"
        self.assertEqual(self.check_baseline([call, call], [call]), (1, [
            "error[no-lossy-filename-utf8] src/store.rs: 1 unused baseline slot(s) for 'path.to_string_lossy()'",
            "flea-ast-grep: errors=1 warnings=0 existing-lossy=1",
        ]))

    def test_lossy_baseline_accepts_reindentation(self):
        self.assertEqual(self.check_baseline(["entry\n    .file_name()\n    .to_string_lossy()"],
                                            ["\tentry\n        .file_name()\n        .to_string_lossy()\r\n"]),
                         (0, ["flea-ast-grep: errors=0 warnings=0 existing-lossy=1"]))

    def test_lossy_baseline_rejects_different_call(self):
        self.assertEqual(self.check_baseline(["path.to_string_lossy()"], ["filename.to_string_lossy()"]), (1, [
            "error[no-lossy-filename-utf8] src/store.rs:6: Preserve filesystem names",
            "error[no-lossy-filename-utf8] src/store.rs: 1 unused baseline slot(s) for 'path.to_string_lossy()'",
            "flea-ast-grep: errors=2 warnings=0 existing-lossy=0",
        ]))

    def test_lossy_baseline_rejects_more_calls_than_slots(self):
        call = "path.to_string_lossy()"
        self.assertEqual(self.check_baseline([call], [call, call]), (1, [
            "error[no-lossy-filename-utf8] src/store.rs:7: Preserve filesystem names",
            "flea-ast-grep: errors=1 warnings=0 existing-lossy=1",
        ]))

    def test_version_accepts_0_51_patch_range_and_rejects_other_minors(self):
        main = runpy.run_path(str(TOOLS / "flea-ast-grep"))["main"]
        test = subprocess.CompletedProcess(["ast-grep", "test"], 0)
        scan = subprocess.CompletedProcess(["ast-grep", "scan"], 0, stdout="[]")
        with TemporaryDirectory() as folder:
            baseline = Path(folder) / "lossy-baseline.json"
            baseline.write_text("{}")
            for version in ("ast-grep 0.51.0\n", "ast-grep 0.51.4\n", "ast-grep 0.51.12\n"):
                with self.subTest(accepted=version.strip()):
                    output = StringIO()
                    with (patch.dict(main.__globals__, BASELINE=baseline),
                          patch("subprocess.check_output", return_value=version),
                          patch("subprocess.run", side_effect=[test, scan]),
                          redirect_stdout(output)):
                        self.assertEqual(main(), 0)
            for version in ("ast-grep 0.50.9\n", "ast-grep 0.52.0\n", "ast-grep 0.51.4-beta\n"):
                with self.subTest(rejected=version.strip()):
                    with (patch.dict(main.__globals__, BASELINE=baseline),
                          patch("subprocess.check_output", return_value=version),
                          self.assertRaises(ValueError)):
                        main()
