"""Contract tests for run_one helper rc=2/rc=1 handling and observer lifecycle."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parent
if str(TOOLS) not in sys.path:
    sys.path.insert(0, str(TOOLS))
import flea_bench_observer as obs  # noqa: E402
BENCH = TOOLS / "flea-field-bench"
RUN_ONE_FUNCTIONS = (
    "pss_kb",
    "run_one",
    "known_formats",
    "count_thumbs",
    "capture_keys",
    "settle_ticks",
    "find_helper",
    "cgroup_usage_usec",
    "mount_ticks_start",
    "mount_ticks_delta",
    "sys_seconds",
    "write_guard_ranked",
)
# Above Linux PID_MAX_LIMIT (4194304) so no live /proc process can hold this PID.
MISSING_FAKE_PID = 99999999
FAIL_EXIT_CODE = 9
LIVE_MAIN_PSS = 50000
LIVE_HELPER_PSS = 12000
SETTLED_COLUMN = 3
CHILD_PSS_COLUMN = 6
RSS_OVERHEAD_KB = 512
PNG_PADDING_BYTES = 16
VALID_PNG = b"\x89PNG\r\n\x1a\n" + (b"\x00" * PNG_PADDING_BYTES) + b"\x00\x00\x00\x00IEND\xaeB`\x82"


def smaps_text(pss):
    """Build synthetic /proc/<pid>/smaps_rollup text for run_one tests."""
    return (
        "55a000000000-7fff00000000 ---p 00000000 00:00 0 [rollup]\n"
        f"Rss:              {pss + RSS_OVERHEAD_KB} kB\n"
        f"Pss:              {pss} kB\n"
        f"Pss_Anon:         {pss // 2} kB\n"
        "Private_Clean:    100 kB\n"
        "Private_Dirty:    200 kB\n"
    )


def extract_functions(path, names):
    """Extract named top-level bash functions from a shell script."""
    text = Path(path).read_text(encoding="ascii")
    out = []
    for name in names:
        match = re.search(rf"^{re.escape(name)}\(\) \{{\n.*?^\}}\n", text, re.S | re.M)
        if match is None:
            raise AssertionError(f"function {name} not found in {path}")
        out.append(match.group(0))
    return "\n".join(out)


class RunOneContractTests(unittest.TestCase):
    """Drives tools/flea-field-bench run_one directly against fake cgroups and /proc."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(prefix="flea-run-one-test.")
        self.root = Path(self._tmp.name)
        self.proc = self.root / "proc"
        self.cgroup = self.root / "cg"
        self.keys_dir = self.root / "keys"
        self.thumbs = self.root / "thumbnails"
        self.fixture = self.root / "fixture"
        for directory in (self.proc, self.cgroup, self.keys_dir, self.thumbs, self.fixture):
            directory.mkdir(parents=True)
        (self.keys_dir / "fixture.map").write_text("", encoding="ascii")
        self.bench_functions = extract_functions(BENCH, RUN_ONE_FUNCTIONS)

    def tearDown(self):
        self._tmp.cleanup()

    def write_proc(self, pid, smaps=None, state="S", comm="worker"):
        pdir = self.proc / str(pid)
        pdir.mkdir(parents=True, exist_ok=True)
        if smaps is not None:
            (pdir / "smaps_rollup").write_text(smaps, encoding="ascii")
        stat_line = f"{pid} ({comm}) {state} 1 1 1 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 100\n"
        (pdir / "stat").write_text(stat_line, encoding="ascii")
        return pdir

    def run_harness(self, extra_stubs, invoke_cmd, env_extra=None):
        script = (
            "set -u\n"
            + self.bench_functions
            + "\n"
            + f'fail() {{ printf "FAIL: %s\\n" "$*" >&2; exit {FAIL_EXIT_CODE}; }}\n'
            + 'NOW_MS=1000\n'
            + 'now_ms() { NOW_MS=$(( NOW_MS + 100 )); }\n'
            + 'sleep() { :; }\n'
            + 'clean_bench() { :; }\n'
            # cgroupfs creates cgroup.procs along with the leaf directory.
            + 'mkdir() { command mkdir "$@" && : > "$1/cgroup.procs"; }\n'
            + 'prefetch_for() { :; }\n'
            + 'drop_caches() { :; }\n'
            + 'drop_thumbs() { :; }\n'
            + 'release_run_cg() { :; }\n'
            + 'measure_preview() { PREVIEW_MS=-; }\n'
            + 'net_rx_bytes() { echo 0; }\n'
            + 'drm_kb() { DRM_KB=0; }\n'
            + 'descendant_ticks() { DESC_TICKS=0; }\n'
            + 'write_guard_pre() { WG_DIRTY_WB_KB=0; WG_PGPGOUT_PRE_KB=0; }\n'
            + 'write_guard_launch_end() { WG_PGPGOUT_LAUNCH_KB=0; WG_CLEAN=1; }\n'
            + 'entrant_cg() { ENTRANT_CG=$RUN_CG; }\n'
            + 'wait_for_window() { NOW_MS=$(( NOW_MS + 50 )); printf "usage_usec 1000000\\n" > "$RUN_CG/cpu.stat"; WINDOW_PID=$ENTRANT_FAKE; return 0; }\n'
            + 'wait_for_pid() { ENTRANT_PID=$ENTRANT_FAKE; return 0; }\n'
            + 'declare -A CALLS=()\n'
            + 'cpu_ticks() { local p=$1; CALLS[$p]=$(( ${CALLS[$p]:-0} + 1 )); CPU_TICKS=10; CPU_TREE_TICKS=10; return 0; }\n'
            + 'pids_for() { PIDS=(); }\n'
            + f'BENCH_CG="{self.cgroup}" KEYS_DIR="{self.keys_dir}" KEY_MAP="{self.keys_dir}/fixture.map"\n'
            + f'THUMBS="{self.thumbs}" FIXTURE="{self.fixture}" HARNESS_DIR="{TOOLS}"\n'
            + f'TUI_CONF="{self.root}" TUI_DUMP="{self.root}/dump" TUI_TERM=kitty TUI_CLASS=c\n'
            + 'DROP_THUMBS=no FIELD_PROFILE=field RUN_MODE=measure RERUN_N=0 RUN_INDEX=1 LAUNCH_POS=1\n'
            + 'LAUNCH_TIMEOUT_MS=50000 SETTLE_GAP_MS=200 POLL_SLEEP=0 BENCH_TOKEN=t\n'
            + 'FLEA_PREFETCH_SLOT=s ANCHOR_PREFETCH_SLOT=s NET_IFACE="" MOUNT_PIDS=() FIRST_ROWS_PROBE=-\n'
            + 'HELPER_SEARCH_POLLS=1 ENTRANT_SCOPE="" THUMBS_PARKED_OK=yes KEY_MAP_OK=yes OBS_PID=""\n'
            + 'ENTRANT_FAKE=100\n'
            + extra_stubs
            + "\n"
            + invoke_cmd
            + "\n"
        )
        env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1", PSS_PROC_ROOT=str(self.proc), FLEA_BENCH_OBSERVE_TREE_PSS="0")
        if env_extra:
            env.update(env_extra)
        return subprocess.run(["bash", "-c", script], capture_output=True, text=True, check=False, env=env)

    def test_run_one_helper_rc2_tolerated_and_rc1_fails(self):
        self.write_proc(100, smaps_text(LIVE_MAIN_PSS), comm="flea-gui")
        self.write_proc(200, smaps_text(LIVE_HELPER_PSS), comm="flea")
        self.write_proc(201, smaps="", state="Z", comm="flea")
        p_err = self.write_proc(202, smaps=None, state="S", comm="flea")
        (p_err / "smaps_rollup").mkdir()

        ok_run = self.run_harness(
            'pids_for() { PIDS=(200 201 999999); }',
            'run_one flea gui flea.class flea "" flea --backend :',
        )
        self.assertEqual(ok_run.returncode, 0, ok_run.stderr)
        self.assertIn("HELPER_TRANSIENT_EXITS flea 1 2", ok_run.stderr)
        fields = ok_run.stdout.strip().split(",")
        self.assertEqual(fields[CHILD_PSS_COLUMN], str(LIVE_HELPER_PSS))
        self.assertFalse((self.keys_dir / "flea-run1.observer.json").exists())

        fail_run = self.run_harness(
            'RUN_INDEX=2\npids_for() { PIDS=(200 202); }',
            'run_one flea gui flea.class flea "" flea --backend :',
        )
        self.assertEqual(fail_run.returncode, FAIL_EXIT_CODE)
        self.assertIn("cannot read helper PSS for pid 202", fail_run.stderr)

    def test_run_one_tui_stops_observer_before_measure_preview(self):
        self.write_proc(os.getpid(), smaps_text(LIVE_MAIN_PSS), comm="flea")
        obs_json = self.keys_dir / "flea-tui-run1.observer.json"
        preview_marker = self.root / "preview-checked"
        stubs = (
            f'ENTRANT_FAKE={os.getpid()}\n'
            + 'measure_preview() {\n'
            + '  [ -z "$OBS_PID" ] || fail "OBS_PID still active inside measure_preview"\n'
            + f'  [ -r "{obs_json}" ] || fail "observer JSON missing before measure_preview"\n'
            + f'  printf "ok\\n" > "{preview_marker}"\n'
            + '  PREVIEW_MS=42\n'
            + '}\n'
        )
        run = self.run_harness(
            stubs,
            'run_one flea-tui tui c flea "" "" "" :',
            env_extra={"FLEA_BENCH_OBSERVE_TREE_PSS": "1"},
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertTrue(preview_marker.is_file())
        self.assertIn("TREE_PSS ", run.stderr)
        data = json.loads(obs_json.read_text(encoding="ascii"))
        self.assertEqual(data["eligibility"], "eligible")
        self.assertFalse(Path(f"{obs_json}.log").exists())

    def test_run_one_observer_nonzero_fails_loudly_and_keeps_log(self):
        obs_json = self.keys_dir / "flea-run1.observer.json"
        stubs = f'ENTRANT_FAKE={MISSING_FAKE_PID}\n'
        run = self.run_harness(
            stubs,
            'run_one flea gui flea.class flea "" "" "" :',
            env_extra={"FLEA_BENCH_OBSERVE_TREE_PSS": "1"},
        )
        self.assertEqual(run.returncode, FAIL_EXIT_CODE)
        self.assertIn("tree PSS observer exited", run.stderr)
        self.assertTrue(obs_json.is_file())
        self.assertTrue(Path(f"{obs_json}.log").is_file())
        data = json.loads(obs_json.read_text(encoding="ascii"))
        self.assertEqual(data["eligibility"], "failed")

    def test_run_one_clears_obs_extra_when_outside_helper_exits(self):
        extra_seen = self.root / "extra-snapshots.txt"
        obs_extra = self.root / "obs-extra-thunar-1-0"
        stubs = (
            f'ENTRANT_FAKE={os.getpid()}\n'
            + 'command sleep 60 & HELPER_LIVE=$!\n'
            + 'trap \'kill "$HELPER_LIVE" 2>/dev/null || true\' EXIT\n'
            + 'pids_for() { if kill -0 "$HELPER_LIVE" 2>/dev/null; then PIDS=("$HELPER_LIVE"); else PIDS=(); fi; }\n'
            + 'POLL_N=0\n'
            + 'cpu_ticks() {\n'
            + '  local p=$1\n'
            + '  if [ "$p" = "$ENTRANT_FAKE" ]; then\n'
            + '    POLL_N=$(( POLL_N + 1 ))\n'
            + f'    if [ "$POLL_N" -eq 2 ]; then printf "before:%s\\n" "$(cat "{obs_extra}" 2>/dev/null)" >> "{extra_seen}"; kill "$HELPER_LIVE"; wait "$HELPER_LIVE" 2>/dev/null; fi\n'
            + f'    if [ "$POLL_N" -eq 3 ]; then printf "after:%s\\n" "$(cat "{obs_extra}" 2>/dev/null)" >> "{extra_seen}"; fi\n'
            + '    CPU_TICKS=$(( POLL_N < 4 ? POLL_N * 5 : 20 )); CPU_TREE_TICKS=$CPU_TICKS; return 0\n'
            + '  fi\n'
            + '  CPU_TICKS=5; CPU_TREE_TICKS=5; return 0\n'
            + '}\n'
        )
        run = self.run_harness(
            stubs,
            'run_one thunar gui thunar.class thunar "" tumblerd "" :',
            env_extra={"FLEA_BENCH_OBSERVE_TREE_PSS": "1"},
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        snaps = extra_seen.read_text(encoding="ascii").splitlines()
        self.assertTrue(any(line.removeprefix("before:").isdigit() for line in snaps if line.startswith("before:")), snaps)
        self.assertIn("after:", snaps)

    def test_run_one_gui_prefers_window_pid_and_flag_sets_opt_in(self):
        stubs = (
            f'ENTRANT_FAKE={os.getpid()}\n'
            + 'wait_for_pid() { fail "wait_for_pid should not run when GUI WINDOW_PID is live"; }\n'
        )
        run = self.run_harness(stubs, 'run_one strata gui strata.class strata "" "" "" :')
        self.assertEqual(run.returncode, 0, run.stderr)

        bench_text = BENCH.read_text(encoding="ascii")
        match = re.search(
            r"^FLEA_BENCH_OBSERVE_TREE_PSS=.*?^OUT=\"\$\{OUT:-\$HOME/bench/results\.csv\}\"$",
            bench_text,
            re.S | re.M,
        )
        self.assertIsNotNone(match, "argument parser block not found")
        parser_block = match.group(0)
        for argv, expected in (
            ([], "0:/h/bench/results.csv"),
            (["/tmp/a.csv"], "0:/tmp/a.csv"),
            (["--observe-tree-pss", "/tmp/b.csv"], "1:/tmp/b.csv"),
            (["/tmp/c.csv", "--observe-tree-pss"], "1:/tmp/c.csv"),
            (["--", "-weird.csv"], "0:-weird.csv"),
        ):
            parsed = subprocess.run(
                ["bash", "-c", parser_block + '\nprintf "%s:%s\\n" "$FLEA_BENCH_OBSERVE_TREE_PSS" "$OUT"', "bench", *argv],
                capture_output=True, text=True, check=True, env={"HOME": "/h", "PATH": os.environ["PATH"]},
            )
            self.assertEqual(parsed.stdout.strip(), expected)
        for bad_argv, bad_env in (
            (["--observe-tree-psss"], {}),
            (["/tmp/a.csv", "/tmp/b.csv"], {}),
            ([], {"FLEA_BENCH_OBSERVE_TREE_PSS": "yes"}),
        ):
            bad = subprocess.run(
                ["bash", "-c", parser_block, "bench", *bad_argv],
                capture_output=True, text=True, check=False,
                env=dict({"HOME": "/h", "PATH": os.environ["PATH"]}, **bad_env),
            )
            self.assertNotEqual(bad.returncode, 0, f"expected failure for {bad_argv} {bad_env}")

    def test_run_one_observer_allows_unsettled_main_exit_without_abort(self):
        crash_stubs = (
            f'ENTRANT_FAKE={MISSING_FAKE_PID}\n'
            + 'wait_for_window() { NOW_MS=$(( NOW_MS + 50 )); printf "usage_usec 1000000\\n" > "$RUN_CG/cpu.stat"; WINDOW_PID=$ENTRANT_FAKE; return 0; }\n'
            + 'cpu_ticks() { return 1; }\n'
            + 'LAUNCH_TIMEOUT_MS=200\n'
        )
        run = self.run_harness(
            crash_stubs,
            'run_one flea gui flea.class flea "" "" "" :',
            env_extra={"FLEA_BENCH_OBSERVE_TREE_PSS": "1"},
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        fields = run.stdout.strip().split(",")
        self.assertEqual(fields[SETTLED_COLUMN], "-1")
        self.assertIn("WARNING: tree PSS observer exited", run.stderr)

    def test_run_one_tui_counts_worker_in_moved_kitty_scope(self):
        main_pid, worker_pid = 100, 200
        self.write_proc(main_pid, smaps_text(LIVE_MAIN_PSS), comm="flea")
        smaps = self.write_proc(worker_pid, smaps_text(LIVE_HELPER_PSS)) / "smaps_rollup"
        saved_smaps = smaps.rename(smaps.with_suffix(".saved"))
        os.mkfifo(smaps)
        kitty_cg = self.root / "kitty-scope"
        kitty_cg.mkdir()
        (kitty_cg / "cgroup.procs").write_text(f"{main_pid}\n{worker_pid}\n", encoding="ascii")
        (kitty_cg / "cpu.stat").write_text("usage_usec 1000000\n", encoding="ascii")
        (kitty_cg / "memory.peak").write_text("209715200\n", encoding="ascii")
        obs_json = self.keys_dir / "flea-tui-run1.observer.json"
        stubs = (
            'python3() { command python3 "$@" --proc-root "$PSS_PROC_ROOT"; }\n'
            + 'MOVED=0\n'
            + f'entrant_cg() {{ printf "314572800\\n" > "$RUN_CG/memory.peak"; if [ "$MOVED" -eq 0 ]; then ENTRANT_CG=$RUN_CG; else ENTRANT_CG="{kitty_cg}"; fi; return 0; }}\n'
            + 'POLL_N=0\n'
            + 'cpu_ticks() { POLL_N=$(( POLL_N + 1 )); if [ "$POLL_N" -ge 2 ]; then MOVED=1; fi; CPU_TICKS=10; CPU_TREE_TICKS=10; return 0; }\n'
            # The writer waits for the first observer read. Later samples see the regular file.
            + 'write_guard_launch_end() {\n'
            + f'  timeout 5 bash -c \'exec 3>"$1"; mv -- "$2" "$1" && cat -- "$1" >&3\' bash "{smaps}" "{saved_smaps}" || return\n'
            + '  WG_PGPGOUT_LAUNCH_KB=0; WG_CLEAN=1;\n'
            + '}\n'
        )
        run = self.run_harness(
            stubs, 'run_one flea-tui tui flea.class flea "" "" "" :', env_extra={"FLEA_BENCH_OBSERVE_TREE_PSS": "1"}
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        data = json.loads(obs_json.read_text(encoding="ascii"))
        self.assertEqual(data["eligibility"], "eligible")
        self.assertEqual(data["peak_helper_pss_kb"], LIVE_HELPER_PSS)
        self.assertEqual(data["peak_tree_pss_kb"], LIVE_MAIN_PSS + LIVE_HELPER_PSS)
        self.assertEqual((data["cgroup_memory_peak_kb"], data["extra_cgroup_memory_peak_kb"][str(kitty_cg)]), (307200, 204800))

    def test_observer_reused_pid_and_symlink_safe_atomic_write(self):
        self.write_proc(100, smaps_text(LIVE_MAIN_PSS), comm="main")
        (self.cgroup / "cgroup.procs").write_text("100\n200\n", encoding="ascii")
        out = self.root / "out.json"
        sentinel = self.root / "sentinel.txt"
        sentinel.write_text("KEEP", encoding="ascii")
        pred_link = out.with_name(f".{out.name}.{os.getpid()}.tmp")
        os.symlink(sentinel, pred_link)
        tick = {"n": 0}
        real_sleep = obs.time.sleep

        def revive_on_tick(_sec):
            tick["n"] += 1
            if tick["n"] == 1:
                self.write_proc(200, smaps_text(LIVE_HELPER_PSS), comm="reused")

        obs.time.sleep = revive_on_tick
        try:
            res = obs.observe_cgroup(self.cgroup, 100, out, interval_ms=1, proc_root=self.proc, max_samples=2)
        finally:
            obs.time.sleep = real_sleep
        self.assertEqual((res["eligibility"], res["transient_exit_pids"]), ("eligible", [200]))
        self.assertEqual((res["peak_helper_pss_kb"], res["peak_tree_pss_kb"]), (LIVE_HELPER_PSS, LIVE_MAIN_PSS + LIVE_HELPER_PSS))
        self.assertEqual((sentinel.read_text(encoding="ascii"), json.loads(out.read_text(encoding="ascii"))["peak_helper_pss_kb"]), ("KEEP", LIVE_HELPER_PSS))

    def test_engine_memory_sample_tolerates_gone_and_fails_on_error(self):
        code = extract_functions(BENCH, ("pss_kb", "engine_memory_sample"))
        self.write_proc(100, smaps_text(LIVE_MAIN_PSS), comm="flea-gui")
        self.write_proc(200, smaps="", state="Z", comm="glycin")
        p_err = self.write_proc(301, smaps=None, state="S", comm="read-err")
        (p_err / "smaps_rollup").mkdir()

        base_script = (
            code
            + "\n"
            + f'fail() {{ printf "FAIL:%s\\n" "$*" >&2; exit {FAIL_EXIT_CODE}; }}\n'
            + 'drm_kb() { DRM_KB=0; }\n'
            + 'HELPER_COMM=flea HELPER_TOKEN=--backend\n'
            + 'pids_for() { PIDS=(999999 200); }\n'
            + 'engine_memory_sample 100\n'
            + 'printf "%s:%s\\n" "$COLD_PSS" "$COLD_CHILD_PSS"\n'
        )
        run = subprocess.run(
            ["bash", "-c", base_script], capture_output=True, text=True, check=True,
            env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
        )
        self.assertEqual(run.stdout.strip(), f"{LIVE_MAIN_PSS}:0")

        fail_script = base_script.replace("PIDS=(999999 200)", "PIDS=(301)")
        fail_run = subprocess.run(
            ["bash", "-c", fail_script], capture_output=True, text=True, check=False,
            env=dict(os.environ, PSS_PROC_ROOT=str(self.proc)),
        )
        self.assertEqual(fail_run.returncode, FAIL_EXIT_CODE)
        self.assertIn("cannot read cold child PSS", fail_run.stderr)

    def test_count_thumbs_png_only_and_kill_comms_for_strata(self):
        count_code = extract_functions(BENCH, ("count_thumbs",))
        kill_code = extract_functions(BENCH, ("kill_comms_for",))
        thumbs = self.root / "sh-thumbs"
        (thumbs / "large").mkdir(parents=True)
        (thumbs / "fail").mkdir(parents=True)
        (thumbs / "large" / "abc.png").write_bytes(VALID_PNG)
        (thumbs / "large" / "abc.png.tmp").write_bytes(b"partial")
        (thumbs / "fail" / "def.png").write_bytes(VALID_PNG)
        c_run = subprocess.run(
            ["bash", "-c", count_code + f'\nTHUMBS="{thumbs}"; count_thumbs; printf "%s %s\\n" "$THUMBS_N" "$THUMBS_BY_DIR"'],
            capture_output=True, text=True, check=True,
        )
        self.assertEqual(c_run.stdout.strip(), "1 fail=1;large=1")
        self.assertEqual(kill_code.count("strata-stable"), 1)
        for channel in ("strata-stable", "strata-nightly", "strata-nightly-channel"):
            k_run = subprocess.run(
                ["bash", "-c", kill_code + f'\nkill_comms_for "{channel}"'],
                capture_output=True, text=True, check=True,
            )
            self.assertEqual(k_run.stdout.strip(), "strata")


if __name__ == "__main__":
    unittest.main()
