"""Unit tests for Field B process-tree PSS observer and shell pss_kb contracts."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parent
if str(TOOLS) not in sys.path:
    sys.path.insert(0, str(TOOLS))

import flea_bench_observer as obs

ERRNO_ESRCH = 3
ERRNO_EACCES = 13
BYTES_PER_MIB = 1024 * 1024
KIB_PER_MIB = 1024
RSS_OVERHEAD_KB = 512
ZOMBIE_POLL_LIMIT = 200
ZOMBIE_POLL_SLEEP_S = 0.01
PERMS_DIR = 0o700
PERMS_FILE = 0o600
PERMS_NONE = 0o000
PSS_RC_OK = 0
PSS_RC_ERR = 1
PSS_RC_GONE = 2
REPEAT_SAMPLES = 10


def smaps_text(pss, anon=None, pclean=100, pdirty=None):
    """Build synthetic /proc/<pid>/smaps_rollup text for tests."""
    anon = pss // 2 if anon is None else anon
    pdirty = max(0, anon - pclean) if pdirty is None else pdirty
    return (
        "55a000000000-7fff00000000 ---p 00000000 00:00 0 [rollup]\n"
        f"Rss:              {pss + RSS_OVERHEAD_KB} kB\n"
        f"Pss:              {pss} kB\n"
        f"Pss_Anon:         {anon} kB\n"
        f"Private_Clean:    {pclean} kB\n"
        f"Private_Dirty:    {pdirty} kB\n"
    )


def extract_bash_function(path, name):
    """Extract one top-level bash function definition from a shell script."""
    text = Path(path).read_text(encoding="ascii")
    match = re.search(rf"^{re.escape(name)}\(\) \{{\n.*?^\}}\n", text, re.S | re.M)
    if match is None:
        raise AssertionError(f"function {name} not found in {path}")
    return match.group(0)


class FakeTreeFixture(unittest.TestCase):
    """Temporary fake /proc and cgroup directory fixture."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="flea-obs-test.")
        self.root = Path(self._tmp.name)
        self.proc = self.root / "proc"
        self.cgroup = self.root / "cgroup"
        self.proc.mkdir()
        self.cgroup.mkdir()

    def tearDown(self):
        # Restore permissions before TemporaryDirectory cleanup removes files.
        for item in self.root.rglob("*"):
            try:
                os.chmod(item, PERMS_DIR if item.is_dir() else PERMS_FILE)
            except OSError:
                pass
        self._tmp.cleanup()

    def write_proc(self, pid, smaps=None, state="S", comm="worker"):
        pdir = self.proc / str(pid)
        pdir.mkdir(parents=True, exist_ok=True)
        if smaps is not None:
            (pdir / "smaps_rollup").write_text(smaps, encoding="ascii")
        stat_line = f"{pid} ({comm}) {state} 1 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 100\n"
        (pdir / "stat").write_text(stat_line, encoding="ascii")
        return pdir


class ObserverUnitTests(FakeTreeFixture):
    """Tests for tools/flea_bench_observer.py sampling and observation."""

    def test_smaps_rollup_parsing_and_edge_cases(self):
        parsed = obs.parse_smaps_rollup(smaps_text(12000, anon=8000, pclean=1000, pdirty=7000))
        self.assertEqual(parsed, {"pss_kb": 12000, "pss_anon_kb": 8000, "uss_kb": 8000})
        minimal = obs.parse_smaps_rollup("Pss: 0 kB\n")
        self.assertEqual(minimal, {"pss_kb": 0, "pss_anon_kb": 0, "uss_kb": 0})
        for bad in ("", "Rss: 100 kB\n", "Pss: -5 kB\n", "Pss: 10 MiB\n", "Pss: abc kB\n"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                obs.parse_smaps_rollup(bad)

    def test_cgroup_procs_empty_nested_and_malformed(self):
        (self.cgroup / "cgroup.procs").write_text("", encoding="ascii")
        self.assertEqual(obs.read_cgroup_procs(self.cgroup), [])
        (self.cgroup / "cgroup.procs").write_text("300\n100\n", encoding="ascii")
        sub = self.cgroup / "child"
        sub.mkdir()
        (sub / "cgroup.procs").write_text("200\n100\n", encoding="ascii")
        self.assertEqual(obs.read_cgroup_procs(self.cgroup), [100, 200, 300])
        (self.cgroup / "cgroup.procs").write_text("100\nnotapid\n", encoding="ascii")
        with self.assertRaises(ValueError):
            obs.read_cgroup_procs(self.cgroup)
        with self.assertRaises(FileNotFoundError):
            obs.read_cgroup_procs(self.root / "missing-cg")

    def test_transient_child_enoent_tolerated_and_recorded(self):
        self.write_proc(100, smaps_text(50000), comm="flea-gui")
        self.write_proc(200, smaps_text(12000), comm="flea")
        # PID 300 is in cgroup.procs while its /proc/300/smaps_rollup already vanished.
        (self.cgroup / "cgroup.procs").write_text("100\n200\n300\n", encoding="ascii")
        (self.cgroup / "memory.peak").write_text(str(96 * BYTES_PER_MIB) + "\n", encoding="ascii")

        sample = obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)
        self.assertEqual(sample["main_pss_kb"], 50000)
        self.assertEqual(sample["helper_pss_kb"], 12000)
        self.assertEqual(sample["tree_pss_kb"], 62000)
        self.assertEqual(sample["live_pids"], [100, 200])
        self.assertEqual(sample["transient_exits"], 1)
        self.assertEqual(sample["transient_exit_pids"], [300])
        self.assertEqual(sample["retries"], 1)
        self.assertEqual(sample["memory_peak_kb"], 96 * KIB_PER_MIB)
        self.assertTrue(sample["main_in_cgroup"])

    def test_transient_child_esrch_retries_and_captures_replacement(self):
        self.write_proc(100, smaps_text(40000), comm="nautilus")
        self.write_proc(200, smaps_text(8000), comm="glycin-image")
        self.write_proc(201, smaps_text(9000), comm="glycin-image")
        (self.cgroup / "cgroup.procs").write_text("100\n200\n", encoding="ascii")

        real_read_text = Path.read_text
        calls = {"200": 0}

        def flaky_read_text(path_obj, *args, **kwargs):
            if path_obj == self.proc / "200" / "smaps_rollup":
                calls["200"] += 1
                (self.cgroup / "cgroup.procs").write_text("100\n201\n", encoding="ascii")
                raise ProcessLookupError(ERRNO_ESRCH, "No such process")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", flaky_read_text):
            sample = obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc, max_retries=1)

        self.assertEqual(calls["200"], 1)
        self.assertEqual(sample["tree_pss_kb"], 49000)
        self.assertEqual(sample["live_pids"], [100, 201])
        self.assertEqual(sample["transient_exits"], 1)
        self.assertEqual(sample["transient_exit_pids"], [200])
        self.assertEqual(sample["retries"], 1)

    def test_transient_zombie_empty_smaps_tolerated_but_live_empty_fails(self):
        self.write_proc(100, smaps_text(30000), comm="dolphin")
        self.write_proc(200, smaps="", state="Z", comm="ffmpegthumbnail")
        (self.cgroup / "cgroup.procs").write_text("100\n200\n", encoding="ascii")

        sample = obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)
        self.assertEqual(sample["tree_pss_kb"], 30000)
        self.assertEqual(sample["transient_exits"], 1)
        self.assertEqual(sample["transient_exit_pids"], [200])

        self.write_proc(200, smaps="", state="S", comm="ffmpegthumbnail")
        with self.assertRaises(obs.ObserverError):
            obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)

    def test_missing_or_dead_main_pid_fails_loudly(self):
        self.write_proc(200, smaps_text(10000), comm="helper")
        (self.cgroup / "cgroup.procs").write_text("100\n200\n", encoding="ascii")
        with self.assertRaises(obs.MainProcessUnavailableError):
            obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)

        self.write_proc(100, smaps="", state="Z", comm="flea-gui")
        with self.assertRaises(obs.MainProcessUnavailableError):
            obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)

        self.write_proc(100, smaps_text(50000), comm="flea-gui")
        real_read_text = Path.read_text

        def main_esrch(path_obj, *args, **kwargs):
            if path_obj == self.proc / "100" / "smaps_rollup":
                raise ProcessLookupError(ERRNO_ESRCH, "No such process")
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", main_esrch):
            with self.assertRaises(obs.MainProcessUnavailableError):
                obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)

    def test_permission_errors_always_fail_loudly(self):
        self.write_proc(100, smaps_text(50000), comm="flea-gui")
        self.write_proc(200, smaps_text(10000), comm="bwrap")
        (self.cgroup / "cgroup.procs").write_text("100\n200\n", encoding="ascii")
        real_read_text = Path.read_text

        for denied in (
            self.proc / "200" / "smaps_rollup",
            self.proc / "100" / "smaps_rollup",
            self.cgroup / "memory.peak",
        ):
            def deny_path(path_obj, *args, target=denied, **kwargs):
                if path_obj == target:
                    raise PermissionError(ERRNO_EACCES, "Permission denied")
                return real_read_text(path_obj, *args, **kwargs)

            with self.subTest(denied=denied), patch.object(Path, "read_text", deny_path):
                with self.assertRaises(PermissionError):
                    obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)

    def test_memory_peak_optional_and_supplementary(self):
        self.write_proc(100, smaps_text(20000), comm="folio")
        (self.cgroup / "cgroup.procs").write_text("100\n", encoding="ascii")
        sample = obs.sample_tree_pss(self.cgroup, main_pid=100, proc_root=self.proc)
        self.assertIsNone(sample["memory_peak_kb"])
        self.assertEqual(sample["tree_pss_kb"], 20000)

        (self.cgroup / "memory.peak").write_text("max\n", encoding="ascii")
        self.assertIsNone(obs.read_cgroup_memory_peak_kb(self.cgroup))
        (self.cgroup / "memory.peak").write_text("104857600\n", encoding="ascii")
        self.assertEqual(obs.read_cgroup_memory_peak_kb(self.cgroup), 102400)
        (self.cgroup / "memory.peak").write_text("-1\n", encoding="ascii")
        with self.assertRaises(ValueError):
            obs.read_cgroup_memory_peak_kb(self.cgroup)

    def test_observe_cgroup_cli_records_peak_extra_helper_and_transient_exits(self):
        self.write_proc(100, smaps_text(44000), comm="thunar")
        self.write_proc(500, smaps_text(61000), comm="tumblerd")
        (self.cgroup / "cgroup.procs").write_text("100\n301\n", encoding="ascii")
        (self.cgroup / "memory.peak").write_text(str(120 * BYTES_PER_MIB) + "\n", encoding="ascii")
        extra_file = self.root / "extra.pids"
        extra_file.write_text("500\n", encoding="ascii")
        out_json = self.root / "obs.json"

        run = subprocess.run(
            [
                sys.executable, "-B", str(TOOLS / "flea_bench_observer.py"), "observe",
                "--cgroup", str(self.cgroup), "--main-pid", "100", "--output", str(out_json),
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
        self.assertEqual(data["total_transient_exits"], 1)
        self.assertEqual(data["transient_exit_pids"], [301])

    def test_observe_cgroup_counts_exited_extra_pid_once_without_repeat_retries(self):
        self.write_proc(100, smaps_text(30000), comm="thunar")
        (self.cgroup / "cgroup.procs").write_text("100\n", encoding="ascii")
        extra_file = self.root / "extra-dead.pids"
        extra_file.write_text("555\n", encoding="ascii")
        out_json = self.root / "obs-repeat.json"

        real_read_text = Path.read_text
        dead_reads = {"count": 0}
        dead_smaps = self.proc / "555" / "smaps_rollup"

        def count_dead_reads(path_obj, *args, **kwargs):
            if path_obj == dead_smaps:
                dead_reads["count"] += 1
            return real_read_text(path_obj, *args, **kwargs)

        with patch.object(Path, "read_text", count_dead_reads):
            data = obs.observe_cgroup(
                self.cgroup, main_pid=100, output_path=out_json, interval_ms=1,
                proc_root=self.proc, extra_pid_file=extra_file, max_samples=REPEAT_SAMPLES,
            )

        self.assertEqual(data["eligibility"], "eligible")
        self.assertEqual(data["sample_count"], REPEAT_SAMPLES)
        self.assertEqual(data["total_transient_exits"], 1)
        self.assertEqual(data["transient_exit_pids"], [555])
        self.assertEqual(dead_reads["count"], 1)

    def test_observe_cgroup_writes_json_on_missing_cgroup_and_value_error(self):
        out_missing = self.root / "obs-missing-cg.json"
        data_missing = obs.observe_cgroup(
            self.root / "vanished-cg", main_pid=100, output_path=out_missing,
            proc_root=self.proc, max_samples=1,
        )
        self.assertEqual(data_missing["eligibility"], "failed")
        self.assertTrue(out_missing.is_file())
        self.assertTrue(any("FileNotFoundError:" in err for err in data_missing["errors"]))

        (self.cgroup / "cgroup.procs").write_text("100\nbadtoken\n", encoding="ascii")
        out_bad = self.root / "obs-bad-cg.json"
        data_bad = obs.observe_cgroup(
            self.cgroup, main_pid=100, output_path=out_bad, proc_root=self.proc, max_samples=1,
        )
        self.assertEqual(data_bad["eligibility"], "failed")
        self.assertTrue(out_bad.is_file())
        self.assertTrue(any("ValueError:" in err for err in data_bad["errors"]))

    def test_observe_cgroup_fails_when_main_missing(self):
        (self.cgroup / "cgroup.procs").write_text("200\n", encoding="ascii")
        out_json = self.root / "obs-fail.json"
        data = obs.observe_cgroup(self.cgroup, main_pid=100, output_path=out_json, proc_root=self.proc, max_samples=1)
        self.assertEqual(data["eligibility"], "failed")
        self.assertTrue(out_json.is_file())
        self.assertTrue(any("MainProcessUnavailableError" in err for err in data["errors"]))


class ShellPssContractTests(FakeTreeFixture):
    """Contract tests for pss_kb against real Linux zombies and read errors."""

    def test_pss_kb_real_linux_zombie_returns_gone(self):
        pss_code = extract_bash_function(TOOLS / "flea-field-bench", "pss_kb")
        zombie = subprocess.Popen(["/bin/true"])
        try:
            stat_path = Path(f"/proc/{zombie.pid}/stat")
            is_zombie = False
            for _ in range(ZOMBIE_POLL_LIMIT):
                if ") Z " in stat_path.read_text(encoding="ascii", errors="replace"):
                    is_zombie = True
                    break
                time.sleep(ZOMBIE_POLL_SLEEP_S)
            self.assertTrue(is_zombie, f"child {zombie.pid} did not enter Z state")

            script = pss_code + f'pss_kb {zombie.pid}; printf "%s\\n" "$?"\n'
            run = subprocess.run(["bash", "-c", script], capture_output=True, text=True, check=True)
            self.assertEqual(int(run.stdout.strip()), PSS_RC_GONE)

            (self.cgroup / "cgroup.procs").write_text(f"{os.getpid()}\n{zombie.pid}\n", encoding="ascii")
            sample = obs.sample_tree_pss(self.cgroup, main_pid=os.getpid(), proc_root="/proc")
            self.assertEqual(sample["transient_exit_pids"], [zombie.pid])
            self.assertEqual(sample["live_pids"], [os.getpid()])
        finally:
            zombie.wait()

    def test_pss_kb_read_error_and_permission_return_error(self):
        pss_code = extract_bash_function(TOOLS / "flea-field-bench", "pss_kb")
        self.write_proc(100, smaps_text(33333, anon=11111, pclean=1000, pdirty=9000), comm="flea-gui")
        self.write_proc(200, smaps="", state="Z", comm="glycin")
        # A directory at smaps_rollup fails to yield Pss on a live process, and chmod 000 pins the read-error branch.
        p_dir_err = self.write_proc(301, smaps=None, state="S", comm="read-err")
        (p_dir_err / "smaps_rollup").mkdir()

        script = (
            pss_code
            + 'pss_kb 100; r1=$?; v1="$PSS_KB:$PSS_ANON_KB:$USS_KB"\n'
            + 'pss_kb 999999; r2=$?\n'
            + 'pss_kb 200; r3=$?\n'
            + 'pss_kb 301; r4=$?\n'
            + 'printf "%s %s %s %s %s\\n" "$r1" "$v1" "$r2" "$r3" "$r4"\n'
        )
        run = subprocess.run(
            ["bash", "-c", script], capture_output=True, text=True, check=True,
            env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
        )
        self.assertEqual(run.stdout.strip(), f"{PSS_RC_OK} 33333:11111:10000 {PSS_RC_GONE} {PSS_RC_GONE} {PSS_RC_ERR}")

        if os.geteuid() != 0:
            p_denied = self.write_proc(300, smaps_text(9999), comm="locked")
            os.chmod(p_denied / "smaps_rollup", PERMS_NONE)
            denied_run = subprocess.run(
                ["bash", "-c", pss_code + 'pss_kb 300; printf "%s\\n" "$?"\n'],
                capture_output=True, text=True, check=True,
                env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
            )
            self.assertEqual(int(denied_run.stdout.strip()), PSS_RC_ERR)

            proc1_smaps = Path("/proc/1/smaps_rollup")
            if proc1_smaps.exists():
                try:
                    proc1_smaps.read_text(encoding="ascii")
                except PermissionError:
                    p1_run = subprocess.run(
                        ["bash", "-c", pss_code + 'pss_kb 1; printf "%s\\n" "$?"\n'],
                        capture_output=True, text=True, check=True,
                    )
                    self.assertEqual(int(p1_run.stdout.strip()), PSS_RC_ERR)


if __name__ == "__main__":
    unittest.main()
