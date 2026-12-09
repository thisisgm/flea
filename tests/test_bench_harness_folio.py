"""Display-free Folio contracts against the benchmark entry points."""

import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from bench_folio_fixture import Fixture, UPSTREAM, WRONG, module

REPO = Path(sys.argv.pop()).resolve()
TOOLS = REPO / "tools"
sys.path[:0] = [str(TOOLS), str(TOOLS / "flea-bench-thumbs-lib")]


class FolioHarness(Fixture):
    tools = TOOLS

    def test_field_rotation_defaults_to_gpui(self):
        flea = self.script(self.root / "flea", "exit 0\n")
        self.script(flea.with_name("flea-gui"), "exit 0\n")
        run_order = self.shell_function("flea-field-bench", "run_order")
        rotate = self.shell_function("flea-field-bench", "launch_rotation")
        only_has = next(line for line in (TOOLS / "flea-field-bench").read_text().splitlines()
                        if line.startswith("only_has()"))
        code = f'''
unset FIELD_FRONTEND
ENTRANTS=("flea|gui|app|not-on-path||||launch" "folio|gui|folio|not-on-path||||launch" "other|gui|other|sh")
ONLY="flea folio"
read -r -a ONLY_IDS <<< "$ONLY"
{only_has}
{rotate}
{run_order}
run_order 1
'''
        result = self.invoke("bash", "-u", "-c", code, env=dict(FLEA_BIN=str(flea), FOLIO_BIN=str(self.folio)))
        self.assertEqual(result.stdout.splitlines(), ["0 1", "1 2"])

    def test_field_and_capability_expand_folio_launch(self):
        field = TOOLS / "flea-field-bench"
        cap = (TOOLS / "flea-bench-capability").read_text()
        cap_block = cap.split("# capability roster begin\n")[1].split("# capability roster end")[0]
        code = f'''
FLEA_UI= FLEA_BIN=/missing/flea FLEA_QMLCACHE= FLEA_STATE= STRATA_BIN=
{cap_block}
for row in "${{CAP_ROWS[@]}}"; do
  case "$row" in
    folio\\|gui\\|folio\\|folio\\|*) printf '%s\\n' "${{row#*||||}}"; exit 0 ;;
  esac
done
exit 4
'''
        fixture = str(self.root / "files with spaces")
        config = str(self.root / "private config")
        cache = str(self.root / "private cache")
        result = self.invoke("bash", "-u", "-c", code, env=dict(FLEA_REPO=str(field.parent.parent),
                             FOLIO_BIN=str(self.folio), FOLIO_CONF=config, FOLIO_CACHE=cache, FIXTURE=fixture))
        self.assertEqual(shlex.split(result.stdout), ["XDG_CONFIG_HOME=" + config, "XDG_CACHE_HOME=" + cache,
                                                     "setsid", "nohup", str(self.folio), fixture])
        select = self.shell_function("flea-bench-capability", "select_process_targets")
        result = self.invoke("bash", "-c", select + '\nCAP_ONLY=folio; select_process_targets; printf "%s" "${PROCESS_TARGETS[@]}"')
        self.assertEqual(result.stdout, "folio|")

    def test_isolated_config_and_sharp_cache(self):
        adapter = TOOLS / "flea_bench_folio.py"
        real = self.root / "operator-cache"
        sharp = real / "folio/sharp"
        sharp.mkdir(parents=True)
        (sharp / "existing").touch()
        thumbnails = real / "thumbnails"
        thumbnails.mkdir()
        for view in ("list", "grid"):
            bench = self.root / view
            config, cache = bench / "config", bench / "cache"
            self.invoke(sys.executable, "-B", adapter, "prepare", config, view, cache, os.path.relpath(thumbnails))
            self.assertEqual((config / "folio/folio.conf").read_text(), f"[General]\nviewMode={view}\nzoom=1\n")
            self.assertEqual((cache / "thumbnails").readlink(), thumbnails)
            self.assertEqual((cache / "thumbnails").resolve(), thumbnails)
            self.assertFalse((cache / "folio/sharp").exists())
            (cache / "folio/sharp").mkdir(parents=True)
            (cache / "folio/sharp/preview").touch()
            reset = self.shell_function("flea-field-bench", "reset_folio_sharp")
            self.invoke("bash", "-c", reset + "\nreset_folio_sharp", env=dict(
                DROP_THUMBS="yes", FOLIO_CACHE=str(cache), TUI_CONF=str(bench)))
            self.assertFalse((cache / "folio/sharp").exists())
            self.assertEqual(len(list(bench.glob("folio-sharp.*/preview"))), 1)
            self.assertTrue((sharp / "existing").exists())
            self.assertEqual((cache / "thumbnails").resolve(), thumbnails)

    def test_package_and_freshness_manifest(self):
        self.manifest(env=dict(DROP_THUMBS="yes"))
        receipt = (self.root / "run.manifest.md").read_text()
        self.assertRegex(receipt, r"(?m)^folio +gui +folio 0\.8\.5-1$")
        self.assertIn("Folio view: grid", receipt)
        self.assertIn("## Peer version freshness", receipt)
        self.assertIn("0.8.6-1; WARNING: installed version is behind", receipt)
        databases = self.root / "sync"
        databases.mkdir()
        (databases / "extra.db").touch()
        os.utime(databases / "extra.db", (1, 1))
        result = self.invoke(sys.executable, "-B", TOOLS / "flea_bench_freshness.py", "24", "--sync-dir", databases,
                             data=f"folio\t{self.folio}\n")
        self.assertIn("WARNING: outside the 24-hour freshness window", result.stdout)
        self.assertIn("omarchy sync database: unavailable", result.stdout)
        self.assertFalse((self.root / "folio-executed").exists())

    def test_freshness_refuses_missing_tab_with_line_number(self):
        result = self.invoke(sys.executable, "-B", TOOLS / "flea_bench_freshness.py", "24",
                             data=f"folio\t{self.folio}\nmalformed row\n", rc=1)
        self.assertEqual(result.stderr, "Flea peer freshness: malformed stdin line 2, expected peer<TAB>binary\n")

    def test_rejects_toolstack_package_and_binary(self):
        adapter = TOOLS / "flea_bench_folio.py"
        result = self.invoke(sys.executable, "-B", adapter, "binary", "--verify", env=dict(TEST_FOLIO_URL=WRONG), rc=1)
        self.assertIn(WRONG, result.stderr)
        result = self.manifest(env=dict(TEST_FOLIO_URL=WRONG, TEST_PACKAGE_VERSION="25.02-1"), rc=1)
        self.assertIn(WRONG, result.stderr)
        self.folio.rename(self.folio.with_name("com.toolstack.Folio"))
        result = self.manifest(env=dict(TEST_FOLIO_URL=WRONG), rc=1)
        self.assertIn("expected omacom/folio", result.stderr)

        src, binary = self.source()
        env = dict(FOLIO_SRC=str(src), TEST_PACKAGED="no")
        self.manifest(env=env)
        wrong = binary.with_name("com.toolstack.Folio")
        wrong.hardlink_to(binary)
        result = self.manifest(env=env | dict(FOLIO_BIN=str(wrong)), rc=1)
        self.assertEqual(result.stderr, "Folio: expected omacom/folio, the Omarchy file manager; found com.toolstack.Folio\n")

    def test_source_binary_stale_after_new_head(self):
        src, binary = self.source()
        env = dict(FOLIO_SRC=str(src), TEST_PACKAGED="no")
        self.manifest(env=env)
        timestamp = f"@{int(binary.stat().st_mtime) + 2} +0000"
        self.commit(src, "--allow-empty", env=dict(GIT_AUTHOR_DATE=timestamp, GIT_COMMITTER_DATE=timestamp))
        self.invoke("git", "-C", src, "tag", "v0.8.7")
        head = self.invoke("git", "-C", src, "rev-parse", "HEAD").stdout.strip()
        self.assertEqual(self.invoke("git", "-C", src, "status", "--porcelain").stdout, "")
        result = self.manifest(env=env, rc=1)
        self.assertIn(f"stale Folio binary {binary} is older than HEAD {head}", result.stderr)

    def test_source_binary_stale_after_tracked_edit(self):
        src, binary = self.source()
        env = dict(FOLIO_SRC=str(src), TEST_PACKAGED="no")
        source = src / "src/main.cpp"
        source.write_text("// changed fixture\n")
        newer = binary.stat().st_mtime + 2
        os.utime(source, (newer, newer))
        result = self.manifest(env=env, rc=1)
        self.assertIn(f"stale Folio binary {binary} is older than tracked input {source}", result.stderr)
        os.utime(binary, (newer, newer))
        self.manifest(env=env)
        self.assertIn("(DIRTY)", (self.root / "run.manifest.md").read_text())
        source.unlink()
        result = self.manifest(env=env, rc=1)
        self.assertIn(f"stale Folio binary {binary}: tracked input {source} is missing", result.stderr)

    def test_source_manifest_and_product_bind_same_binary(self):
        src, binary = self.source()
        alternate = self.script(binary.with_name("folio-alternate"), "printf '       folio chooser\\n'\n# alternate build\n")
        self.manifest(env=dict(FOLIO_SRC=str(src), TEST_PACKAGED="no"))
        receipt = (self.root / "run.manifest.md").read_text()
        match = re.search(r"^folio +gui +source v0\.8\.6 committed .*; commit ([0-9a-f]+); sha256 ([0-9a-f]+)$",
                          receipt, re.M)
        self.assertIsNotNone(match, receipt)
        self.assertIn("Folio view: list", receipt)
        product = module(TOOLS, "flea_bench_product.py")
        with patch.dict(os.environ, self.env | dict(TEST_PACKAGED="no")):
            bound = product.identity(dict(entrant="folio", folio_src=str(src)), [str(binary)])
        self.assertEqual(bound["version"], "v0.8.6")
        self.assertEqual(bound["version_source"], "git")
        self.assertEqual(bound["binary"], str(binary))
        self.assertEqual(bound["sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
        self.assertNotEqual(bound["sha256"], hashlib.sha256(alternate.read_bytes()).hexdigest())
        self.assertEqual(match[1], bound["commit"])
        self.assertEqual(match[2], bound["sha256"])

    def test_interactive_folio_adapter(self):
        search, nav = module(TOOLS, "flea-field-search"), module(TOOLS, "flea-field-nav")
        arm = dict(entrant="folio", view="list", folio_bin=str(self.folio))
        argv, env = search.entrant_argv(arm, "/fixture", {"out_dir": self.root})
        self.assertEqual(argv, [str(self.folio), "/fixture"])
        self.assertEqual(search.ENTRANTS["folio"]["open"], [["/"]])
        self.assertEqual(search.ENTRANTS["folio"]["filter_open"], [])
        self.assertIn("viewMode=list", (Path(env["XDG_CONFIG_HOME"]) / "folio/folio.conf").read_text())
        self.assertTrue(Path(env["XDG_CACHE_HOME"]).is_relative_to(self.root))
        self.assertEqual(nav.arm_view(arm), "list")
        self.assertEqual(nav.preview_default("folio"), "quicklook")
        self.assertEqual(nav.NAV["folio"]["preview_class"], "folio-preview")
        clients = [{"class": "folio-preview", "pid": pid} for pid in (10, 20, 30)]
        with patch.object(nav.S, "clients", return_value=clients), patch.object(nav.S, "descendants", return_value={20, 30}):
            self.assertEqual(nav.preview_client(SimpleNamespace(pid=20), "folio-preview"), clients[-1])

    def test_measurement_cli_rosters(self):
        bench = self.root / "b1"
        bench.mkdir()
        (bench / ".flea-test-sandbox").touch()
        self.invoke(TOOLS / "flea-strata-bench", "init", bench, "--folio-bin", self.folio)
        plan = json.loads((bench / "plan.json").read_text())
        self.assertEqual(plan["entrants"]["folio"]["binary"], str(self.folio))
        self.assertEqual(plan["entrants"]["folio"]["version_args"], [])
        result = self.invoke(TOOLS / "flea-field-bench", "--thumbs", "roster")
        self.assertIn("folio", {row["id"] for row in json.loads(result.stdout)})
        result = self.invoke(TOOLS / "flea-field-nav", "preflight")
        self.assertRegex(result.stdout, r"(?m)^ok +folio +")
        result = self.invoke(TOOLS / "flea-field-search", "preflight", rc=1)
        self.assertRegex(result.stdout, r"(?m)^ok +folio +")

    def test_thumb_versions_and_grid(self):
        _, source_binary = self.source()
        versions, measure = module(TOOLS, "flea-bench-thumbs-lib/versions.py"), module(TOOLS, "flea-bench-thumbs-lib/measure.py")
        packaged = versions.probe("folio", self.folio, [], self.env, self.root)
        self.assertEqual(packaged["version"], "0.8.5")
        self.assertEqual(packaged["package_url"], UPSTREAM)
        source = versions.probe("folio", source_binary, [], self.env, self.root)
        self.assertEqual((source["version_method"], source["version"]), ("source", "0.8.6"))
        measure.prepare_rival_state(self.root, "folio")
        self.assertIn("viewMode=grid", (self.root / "config/folio/folio.conf").read_text())
        self.assertNotIn("folio", measure.QUIT_CHORD)

    def test_strata_trial_seeds_scenario_view(self):
        strata = module(TOOLS, "flea-strata-bench")
        (self.root / "trials").mkdir()
        native = SimpleNamespace(ENV={})
        plan = {"entrants": {"folio": {"config_seed": None}}}
        for workload, view in (("large-folder", "list"), ("cpu-entries", "list"), ("jpeg-2000", "grid")):
            trial = self.root / "trials" / workload
            with patch.object(strata, "AppGroup", side_effect=ValueError("prepared trial")):
                with self.assertRaisesRegex(ValueError, "prepared trial"):
                    strata.run_trial(self.root, plan, dict(id=workload, entrant="folio", workload=workload),
                                     native, {"folio": {"product_identity": {}}})
            self.assertIn("viewMode=" + view, (trial / "config/folio/folio.conf").read_text())
            self.assertTrue((trial / "cache").is_dir())

    def test_fleet_requires_folio_in_desktop_groups(self):
        inventory = self.root / "inventory.json"
        capture = self.root / "capture.json"
        contents = dict(schema=1, host="fixture", installed_packages={"fixture": "1"}, entrants=[])
        inventory.write_text(json.dumps(contents))
        capture.write_text(json.dumps(dict(contents, captured_at="2026-12-09T12:00:00Z")))
        for group in ("B1", "field", "B7"):
            result = self.invoke(TOOLS / "flea-bench-fleet", inventory, capture, "--as-of",
                                 "2026-12-09T13:00:00Z", "--groups", group, rc=1)
            self.assertIn("inventory: missing entrant folio", json.loads(result.stdout)["errors"])

    def test_readme_prints_normalized_folio_version(self):
        tool = module(TOOLS, "flea-bench-readme")
        csv = self.root / "readme.csv"
        csv.write_text("id,run,mapped_ms,settled_ms,pss_kb,cpu_tree_s,thumbs_n,ranked\nfolio,1,500,1000,80000,0.50,0,yes\n")
        commit = "abc1234" + "0" * 33
        source = f"source v0.8.6 committed 2026-12-06 ({{}}), built locally from this checkout; commit {commit}; sha256 {'0' * 64}"
        for tail, version in (("folio 1:0.8.6-1", "0.8.6"), (source.format("clean"), "0.8.6, source abc1234"),
                              (source.format("DIRTY"), "0.8.6, source abc1234, dirty")):
            with self.subTest(version=version):
                csv.with_suffix(".manifest.md").write_text(f"## Entrants\n\n```\nfolio gui {tail}\n```\n- thumbnailable denominator: 0\n")
                result, unknown = tool.table(str(csv))
                self.assertIn(f"| Folio | {version} |", result)
                self.assertEqual(unknown, [])
                self.assertEqual(tool.section_version("folio", {"fields": ("folio gui " + tail).split()}, ""), version)

    def test_prepare_links_parked_thumbnail_cache(self):
        shared_parent = self.root / "home-cache"
        shared_parent.mkdir()
        thumbs = shared_parent / "thumbnails"
        thumbs.mkdir()
        parked = shared_parent / "thumbnails-parked"
        thumbs.rename(parked)
        self.assertFalse(thumbs.exists())
        config = self.root / "cap-config"
        cache = self.root / "cap-cache"
        self.invoke(sys.executable, "-B", TOOLS / "flea_bench_folio.py", "prepare", config, "grid", cache, thumbs)
        link = cache / "thumbnails"
        self.assertTrue(link.is_symlink())
        self.assertTrue(link.readlink().is_absolute())
        self.assertEqual(link.readlink(), thumbs.resolve(strict=False))
        (thumbs / "large").mkdir(parents=True)
        (link / "large" / "sample.png").write_bytes(b"png")
        self.assertEqual((thumbs / "large" / "sample.png").read_bytes(), b"png")


if __name__ == "__main__":
    unittest.main()
