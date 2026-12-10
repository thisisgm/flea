"""Unit tests for Field B process-tree PSS observer, Strata cache, and Folio readiness."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parent
if str(TOOLS) not in sys.path:
    sys.path.insert(0, str(TOOLS))

import flea_bench_cache as cache_mod
import flea_bench_folio as folio_mod
import flea_bench_observer as obs

VALID_PNG = b"\x89PNG\r\n\x1a\n" + (b"\x00" * 16) + b"\x00\x00\x00\x00IEND\xaeB`\x82"


def smaps_text(pss, anon=None, pclean=100, pdirty=None):
    anon = pss // 2 if anon is None else anon
    pdirty = max(0, anon - pclean) if pdirty is None else pdirty
    return (
        "55a000000000-7fff00000000 ---p 00000000 00:00 0 [rollup]\n"
        f"Rss:              {pss + 512} kB\n"
        f"Pss:              {pss} kB\n"
        f"Pss_Anon:         {anon} kB\n"
        f"Private_Clean:    {pclean} kB\n"
        f"Private_Dirty:    {pdirty} kB\n"
    )


def extract_bash_fn(path, name):
    text = Path(path).read_text(encoding="ascii")
    match = re.search(rf"^{re.escape(name)}\(\) \{{\n.*?^\}}\n", text, re.S | re.M)
    if match is None:
        raise AssertionError(f"function {name} not found in {path}")
    return match.group(0)


class FakeTreeFixture(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="flea-obs-test.")
        self.root = Path(self._tmp.name)
        self.proc = self.root / "proc"
        self.cg = self.root / "cgroup"
        self.proc.mkdir()
        self.cg.mkdir()

    def tearDown(self):
        # Restore permissions before TemporaryDirectory cleanup removes files.
        for item in self.root.rglob("*"):
            try:
                os.chmod(item, 0o700 if item.is_dir() else 0o600)
            except OSError:
                pass
        self._tmp.cleanup()

    def write_proc(self, pid, smaps=None, state="S", comm="worker"):
        pdir = self.proc / str(pid)
        pdir.mkdir(parents=True, exist_ok=True)
        if smaps is not None:
            (pdir / "smaps_rollup").write_text(smaps, encoding="ascii")
        (pdir / "stat").write_text(f"{pid} ({comm}) {state} 1 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 100\n", encoding="ascii")
        return pdir


class ObserverUnitTests(FakeTreeFixture):
    def test_smaps_rollup_parsing_and_edge_cases(self):
        parsed = obs.parse_smaps_rollup(smaps_text(12000, anon=8000, pclean=1000, pdirty=7000))
        self.assertEqual(parsed, {"pss_kb": 12000, "pss_anon_kb": 8000, "uss_kb": 8000})
        minimal = obs.parse_smaps_rollup("Pss: 0 kB\n")
        self.assertEqual(minimal, {"pss_kb": 0, "pss_anon_kb": 0, "uss_kb": 0})
        for bad in ("", "Rss: 100 kB\n", "Pss: -5 kB\n", "Pss: 10 MiB\n", "Pss: abc kB\n"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                obs.parse_smaps_rollup(bad)

    def test_cgroup_procs_empty_nested_and_malformed(self):
        (self.cg / "cgroup.procs").write_text("", encoding="ascii")
        self.assertEqual(obs.read_cgroup_procs(self.cg), [])

        (self.cg / "cgroup.procs").write_text("300\n100\n", encoding="ascii")
        sub = self.cg / "child"
        sub.mkdir()
        (sub / "cgroup.procs").write_text("200\n100\n", encoding="ascii")
        self.assertEqual(obs.read_cgroup_procs(self.cg), [100, 200, 300])

        (self.cg / "cgroup.procs").write_text("100\nnotapid\n", encoding="ascii")
        with self.assertRaises(ValueError):
            obs.read_cgroup_procs(self.cg)

        with self.assertRaises(FileNotFoundError):
            obs.read_cgroup_procs(self.root / "missing-cg")

    def test_transient_child_enoent_tolerated_and_recorded(self):
        self.write_proc(100, smaps_text(50000), comm="flea-gui")
        self.write_proc(200, smaps_text(12000), comm="flea")
        # PID 300 is listed in cgroup.procs but its /proc/300/smaps_rollup already vanished (ENOENT).
        (self.cg / "cgroup.procs").write_text("100\n200\n300\n", encoding="ascii")
        (self.cg / "memory.peak").write_text(str(96 * 1024 * 1024) + "\n", encoding="ascii")

        sample = obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)
        self.assertEqual(sample["main_pss_kb"], 50000)
        self.assertEqual(sample["helper_pss_kb"], 12000)
        self.assertEqual(sample["tree_pss_kb"], 62000)
        self.assertEqual(sample["live_pids"], [100, 200])
        self.assertEqual(sample["transient_exits"], 1)
        self.assertEqual(sample["transient_exit_pids"], [300])
        self.assertEqual(sample["retries"], 1)
        self.assertEqual(sample["memory_peak_kb"], 96 * 1024)
        self.assertTrue(sample["main_in_cgroup"])

    def test_transient_child_esrch_retries_and_captures_replacement(self):
        self.write_proc(100, smaps_text(40000), comm="nautilus")
        self.write_proc(200, smaps_text(8000), comm="glycin-image")
        self.write_proc(201, smaps_text(9000), comm="glycin-image")
        (self.cg / "cgroup.procs").write_text("100\n200\n", encoding="ascii")

        real_read_text = Path.read_text
        calls = {"200": 0}

        def flaky_read_text(path_obj, *args, **kwargs):
            if path_obj == self.proc / "200" / "smaps_rollup":
                calls["200"] += 1
                # Simulate child 200 exiting mid-read (ESRCH) and being replaced by 201 in cgroup.procs.
                (self.cg / "cgroup.procs").write_text("100\n201\n", encoding="ascii")
                raise ProcessLookupError(3, "No such process")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", flaky_read_text):
            sample = obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc, max_retries=1)

        self.assertEqual(calls["200"], 1)
        self.assertEqual(sample["tree_pss_kb"], 49000)
        self.assertEqual(sample["live_pids"], [100, 201])
        self.assertEqual(sample["transient_exits"], 1)
        self.assertEqual(sample["transient_exit_pids"], [200])
        self.assertEqual(sample["retries"], 1)

    def test_transient_zombie_empty_smaps_tolerated_but_live_empty_fails(self):
        self.write_proc(100, smaps_text(30000), comm="dolphin")
        self.write_proc(200, smaps="", state="Z", comm="ffmpegthumbnail")
        (self.cg / "cgroup.procs").write_text("100\n200\n", encoding="ascii")

        sample = obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)
        self.assertEqual(sample["tree_pss_kb"], 30000)
        self.assertEqual(sample["transient_exits"], 1)
        self.assertEqual(sample["transient_exit_pids"], [200])

        # A live non-zombie child with empty or malformed smaps_rollup must still fail loudly.
        self.write_proc(200, smaps="", state="S", comm="ffmpegthumbnail")
        with self.assertRaises(obs.ObserverError):
            obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

    def test_missing_or_dead_main_pid_fails_loudly(self):
        self.write_proc(200, smaps_text(10000), comm="helper")
        (self.cg / "cgroup.procs").write_text("100\n200\n", encoding="ascii")
        with self.assertRaises(obs.MainProcessUnavailableError):
            obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

        # Main PID with empty smaps_rollup (crash/exit) also fails loudly.
        self.write_proc(100, smaps="", state="Z", comm="flea-gui")
        with self.assertRaises(obs.MainProcessUnavailableError):
            obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

        # Main PID raising ESRCH fails loudly.
        self.write_proc(100, smaps_text(50000), comm="flea-gui")
        real_read_text = Path.read_text

        def main_esrch(path_obj, *args, **kwargs):
            if path_obj == self.proc / "100" / "smaps_rollup":
                raise ProcessLookupError(3, "No such process")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", main_esrch):
            with self.assertRaises(obs.MainProcessUnavailableError):
                obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

    def test_permission_errors_always_fail_loudly(self):
        self.write_proc(100, smaps_text(50000), comm="flea-gui")
        self.write_proc(200, smaps_text(10000), comm="bwrap")
        (self.cg / "cgroup.procs").write_text("100\n200\n", encoding="ascii")

        real_read_text = Path.read_text

        def deny_child(path_obj, *args, **kwargs):
            if path_obj == self.proc / "200" / "smaps_rollup":
                raise PermissionError(13, "Permission denied")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", deny_child):
            with self.assertRaises(PermissionError):
                obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

        def deny_main(path_obj, *args, **kwargs):
            if path_obj == self.proc / "100" / "smaps_rollup":
                raise PermissionError(13, "Permission denied")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", deny_main):
            with self.assertRaises(PermissionError):
                obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

        def deny_peak(path_obj, *args, **kwargs):
            if path_obj == self.cg / "memory.peak":
                raise PermissionError(13, "Permission denied")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", deny_peak):
            with self.assertRaises(PermissionError):
                obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)

    def test_memory_peak_optional_and_supplementary(self):
        self.write_proc(100, smaps_text(20000), comm="folio")
        (self.cg / "cgroup.procs").write_text("100\n", encoding="ascii")
        # Missing memory.peak -> None, primary PSS intact.
        sample = obs.sample_tree_pss(self.cg, main_pid=100, proc_root=self.proc)
        self.assertIsNone(sample["memory_peak_kb"])
        self.assertEqual(sample["tree_pss_kb"], 20000)

        (self.cg / "memory.peak").write_text("max\n", encoding="ascii")
        self.assertIsNone(obs.read_cgroup_memory_peak_kb(self.cg))

        (self.cg / "memory.peak").write_text("104857600\n", encoding="ascii")
        self.assertEqual(obs.read_cgroup_memory_peak_kb(self.cg), 102400)

        (self.cg / "memory.peak").write_text("-1\n", encoding="ascii")
        with self.assertRaises(ValueError):
            obs.read_cgroup_memory_peak_kb(self.cg)

    def test_observe_cgroup_cli_records_peak_extra_helper_and_transient_exits(self):
        self.write_proc(100, smaps_text(44000), comm="thunar")
        self.write_proc(500, smaps_text(61000), comm="tumblerd")
        (self.cg / "cgroup.procs").write_text("100\n301\n", encoding="ascii")
        (self.cg / "memory.peak").write_text(str(120 * 1024 * 1024) + "\n", encoding="ascii")
        extra_file = self.root / "extra.pids"
        extra_file.write_text("500\n", encoding="ascii")
        out_json = self.root / "obs.json"

        run = subprocess.run(
            [
                sys.executable, "-B", str(TOOLS / "flea_bench_observer.py"), "observe",
                "--cgroup", str(self.cg), "--main-pid", "100", "--output", str(out_json),
                "--proc-root", str(self.proc), "--extra-pid-file", str(extra_file),
                "--max-samples", "2", "--interval-ms", "1",
            ],
            capture_output=True, text=True, check=False,
            env=dict(os.environ, PYTHONDONTWRITEBYTECODE="1"),
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("TREE_PSS peak_tree_pss_kb=105000 peak_helper_pss_kb=61000 cgroup_memory_peak_kb=122880", run.stdout)
        data = json.loads(out_json.read_text(encoding="ascii"))
        self.assertEqual(data["eligibility"], "eligible")
        self.assertEqual(data["sample_count"], 2)
        self.assertEqual(data["peak_tree_pss_kb"], 105000)
        self.assertEqual(data["peak_helper_pss_kb"], 61000)
        self.assertEqual(data["cgroup_memory_peak_kb"], 122880)
        self.assertEqual(data["transient_exit_pids"], [301])

    def test_observe_cgroup_fails_when_main_missing(self):
        (self.cg / "cgroup.procs").write_text("200\n", encoding="ascii")
        out_json = self.root / "obs-fail.json"
        data = obs.observe_cgroup(self.cg, main_pid=100, output_path=out_json, proc_root=self.proc, max_samples=1)
        self.assertEqual(data["eligibility"], "failed")
        self.assertTrue(any("MainProcessUnavailableError" in err for err in data["errors"]))


class StrataAndFolioReadinessTests(FakeTreeFixture):
    def test_strata_shared_thumbnail_cache_ignores_partial_tmp_and_classifies(self):
        thumbs = self.root / "thumbnails"
        for sub in ("large", "x-large", "fail/strata-1.3.1"):
            (thumbs / sub).mkdir(parents=True)
        k_jpg = hashlib.md5(b"file:///fixture/a.jpg").hexdigest()
        k_mp4 = hashlib.md5(b"file:///fixture/b.mp4").hexdigest()
        k_heic = hashlib.md5(b"file:///fixture/c.heic").hexdigest()
        (thumbs / "large" / f"{k_jpg}.png").write_bytes(VALID_PNG)
        (thumbs / "x-large" / f"{k_mp4}.png").write_bytes(VALID_PNG)
        # In-flight temp file and truncated PNG must not inflate verified thumbnail counts.
        (thumbs / "large" / f"{k_jpg}.png.tmp").write_bytes(b"partial")
        (thumbs / "large" / "truncated.png").write_bytes(b"\x89PNG\r\n\x1a\nshort")
        (thumbs / "fail/strata-1.3.1" / f"{k_heic}.png").write_bytes(VALID_PNG)

        key_map = {k_jpg: "jpg", k_mp4: "mp4", k_heic: "heic"}
        info = cache_mod.inspect_thumbnail_cache(thumbs, key_map=key_map, verify_png=True)
        self.assertEqual(info["thumbs_n"], 2)
        self.assertEqual(info["unique_keys"], 2)
        self.assertEqual(info["fail_n"], 1)
        self.assertEqual(info["ignored_non_png"], 2)
        self.assertEqual(info["by_dir"], {"fail": 1, "large": 1, "x-large": 1})
        self.assertEqual(info["by_format"], {"heic": 0, "jpg": 1, "mp4": 1, "unknown": 0})
        self.assertEqual(info["fail_by_format"], {"heic": 1, "jpg": 0, "mp4": 0, "unknown": 0})
        self.assertEqual(info["known_format_total"], 2)

    def test_folio_field_b_readiness_prepare_and_refusals(self):
        config_dir = self.root / "folio-config"
        cache_dir = self.root / "folio-cache"
        thumbs_dir = self.root / "operator-thumbnails"
        # Prepare works even while operator thumbnails are parked (not yet recreated).
        folio_mod.config(config_dir, "grid")
        folio_mod.private_cache(cache_dir, thumbs_dir)
        ready = cache_mod.verify_folio_field_b_ready(config_dir, cache_dir, thumbs_dir, expected_view="grid")
        self.assertEqual(ready["view"], "grid")
        self.assertTrue(ready["sharp_cold"])

        # Wrong view fails loudly.
        with self.assertRaises(cache_mod.CacheCheckError):
            cache_mod.verify_folio_field_b_ready(config_dir, cache_dir, thumbs_dir, expected_view="list")

        # Warm sharp cache fails loudly until retired.
        (cache_dir / "folio/sharp").mkdir(parents=True)
        with self.assertRaises(cache_mod.CacheCheckError):
            cache_mod.verify_folio_field_b_ready(config_dir, cache_dir, thumbs_dir, expected_view="grid")

    def test_shell_pss_kb_and_count_thumbs_contracts(self):
        bench = TOOLS / "flea-field-bench"
        pss_fn = extract_bash_fn(bench, "pss_kb")
        count_fn = extract_bash_fn(bench, "count_thumbs")
        eng_fn = extract_bash_fn(bench, "engine_memory_sample")
        kill_fn = extract_bash_fn(bench, "kill_comms_for")

        self.write_proc(100, smaps_text(33333, anon=11111, pclean=1000, pdirty=9000), comm="flea-gui")
        self.write_proc(200, smaps="", state="Z", comm="glycin")
        p_denied = self.write_proc(300, smaps_text(9999), comm="locked")
        os.chmod(p_denied / "smaps_rollup", 0o000)

        script = (
            pss_fn
            + 'pss_kb 100; r1=$?; v1="$PSS_KB:$PSS_ANON_KB:$USS_KB"\n'
            + 'pss_kb 999999; r2=$?\n'
            + 'pss_kb 200; r3=$?\n'
            + 'pss_kb 300; r4=$?\n'
            + 'printf "%s %s %s %s %s\\n" "$r1" "$v1" "$r2" "$r3" "$r4"\n'
        )
        run = subprocess.run(
            ["bash", "-c", script], capture_output=True, text=True, check=True,
            env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
        )
        self.assertEqual(run.stdout.strip(), "0 33333:11111:10000 2 2 1")

        # engine_memory_sample tolerates exited helper (rc=2) but fails on unreadable helper (rc=1).
        eng_script = (
            pss_fn
            + eng_fn
            + 'fail() { printf "FAIL:%s\\n" "$*" >&2; exit 9; }\n'
            + 'drm_kb() { DRM_KB=0; }\n'
            + 'HELPER_COMM=flea HELPER_TOKEN=--backend\n'
            + 'pids_for() { PIDS=(999999 200); }\n'
            + 'engine_memory_sample 100\n'
            + 'printf "%s:%s\\n" "$COLD_PSS" "$COLD_CHILD_PSS"\n'
        )
        run = subprocess.run(
            ["bash", "-c", eng_script], capture_output=True, text=True, check=True,
            env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
        )
        self.assertEqual(run.stdout.strip(), "33333:0")

        eng_fail = eng_script.replace("PIDS=(999999 200)", "PIDS=(300)")
        run = subprocess.run(
            ["bash", "-c", eng_fail], capture_output=True, text=True, check=False,
            env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
        )
        self.assertEqual(run.returncode, 9)
        self.assertIn("cannot read cold child PSS", run.stderr)

        # count_thumbs counts only .png files and ignores partial .tmp files.
        thumbs = self.root / "sh-thumbs"
        (thumbs / "large").mkdir(parents=True)
        (thumbs / "fail").mkdir(parents=True)
        (thumbs / "large" / "abc.png").write_bytes(VALID_PNG)
        (thumbs / "large" / "abc.png.tmp").write_bytes(b"partial")
        (thumbs / "fail" / "def.png").write_bytes(VALID_PNG)
        c_run = subprocess.run(
            ["bash", "-c", count_fn + f'THUMBS="{thumbs}"; count_thumbs; printf "%s %s\\n" "$THUMBS_N" "$THUMBS_BY_DIR"'],
            capture_output=True, text=True, check=True,
        )
        self.assertEqual(c_run.stdout.strip(), "1 fail=1;large=1")

        # kill_comms_for has no duplicate strata arm and maps all Strata channels cleanly.
        self.assertEqual(kill_fn.count("strata-stable"), 1)
        for ch in ("strata-stable", "strata-nightly", "strata-nightly-channel"):
            k_run = subprocess.run(["bash", "-c", kill_fn + f'kill_comms_for "{ch}"'], capture_output=True, text=True, check=True)
            self.assertEqual(k_run.stdout.strip(), "strata")


if __name__ == "__main__":
    unittest.main()
