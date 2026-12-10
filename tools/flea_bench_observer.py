#!/usr/bin/env python3
"""Simultaneous process-tree PSS observer for Field B delegated cgroups."""

import argparse
import json
import os
from pathlib import Path
import signal
import sys
import tempfile
import time

DEAD_STATES = frozenset(("Z", "X", "x"))
BYTES_PER_KIB = 1024
MS_PER_SECOND = 1000.0
DEFAULT_INTERVAL_MS = 100
MIN_INTERVAL_MS = 1
DEFAULT_MAX_RETRIES = 1
DEFAULT_MAX_SAMPLES = 0
SMAPS_VALUE_PARTS = 2
EXIT_OK = 0
EXIT_FAIL = 1


class ObserverError(RuntimeError):
    """Raised when observation encounters an unrecoverable measurement error."""


class MainProcessUnavailableError(ObserverError):
    """Raised when the main entrant process is missing, dead, or unreadable."""


# Sample input: "55a0-7fff ---p 0 0:0 0 [rollup]\nPss: 342220 kB\nPss_Anon: 12000 kB\nPrivate_Clean: 100 kB\nPrivate_Dirty: 11900 kB\n"
def parse_smaps_rollup(text):
    """Parse Pss, Pss_Anon, and USS in KiB from /proc/<pid>/smaps_rollup text."""
    vals = {"Pss": None, "Pss_Anon": 0, "Private_Clean": 0, "Private_Dirty": 0}
    for line in text.splitlines():
        if ":" not in line:
            continue
        key, raw = line.split(":", 1)
        if key not in vals:
            continue
        parts = raw.split()
        if len(parts) < SMAPS_VALUE_PARTS or parts[1] != "kB":
            raise ValueError(f"malformed smaps_rollup line for {key}: {line!r}")
        try:
            value = int(parts[0])
        except ValueError as err:
            raise ValueError(f"non-integer smaps_rollup value for {key}: {line!r}") from err
        if value < 0:
            raise ValueError(f"negative smaps_rollup value for {key}: {value}")
        vals[key] = value
    if vals["Pss"] is None:
        raise ValueError("smaps_rollup missing Pss field")
    return {"pss_kb": vals["Pss"], "pss_anon_kb": vals["Pss_Anon"], "uss_kb": vals["Private_Clean"] + vals["Private_Dirty"]}


# Sample input: cgroup.procs "100\n200\n", one positive decimal PID per line.
def read_cgroup_procs(cgroup_dir):
    """Read sorted unique PIDs from cgroup_dir/cgroup.procs and nested sub-cgroups."""
    root = Path(cgroup_dir)
    if not root.exists():
        raise FileNotFoundError(f"cgroup directory does not exist: {root}")
    root_procs = root / "cgroup.procs"
    paths = [root_procs] + [p for p in sorted(root.rglob("cgroup.procs")) if p != root_procs]
    pids = set()
    for path in paths:
        try:
            raw = path.read_text(encoding="ascii")
        except PermissionError:
            raise
        except FileNotFoundError:
            if path == root_procs:
                raise
            continue
        for token in raw.split():
            try:
                pid = int(token)
            except ValueError as err:
                raise ValueError(f"invalid PID {token!r} in {path}") from err
            if pid <= 0:
                raise ValueError(f"non-positive PID {pid} in {path}")
            pids.add(pid)
    return sorted(pids)


# Sample input: memory.peak "104857600\n" in bytes, or "max\n".
def read_cgroup_memory_peak_kb(cgroup_dir):
    """Read supplementary cgroup memory.peak in KiB, or None if unavailable."""
    peak_path = Path(cgroup_dir) / "memory.peak"
    try:
        raw = peak_path.read_text(encoding="ascii").strip()
    except FileNotFoundError:
        return None
    if not raw or raw == "max":
        return None
    try:
        peak_bytes = int(raw)
    except ValueError as err:
        raise ValueError(f"invalid memory.peak value {raw!r} in {peak_path}") from err
    if peak_bytes < 0:
        raise ValueError(f"negative memory.peak value {peak_bytes} in {peak_path}")
    return peak_bytes // BYTES_PER_KIB


# Sample input: /proc/123/stat "123 (worker) Z 1 1 1 ...", state letter follows the last ") ".
def _is_pid_gone_or_dead(pid, proc_root):
    """Return True if pid is gone (ENOENT/ESRCH) or dead/zombie in /proc/<pid>/stat."""
    stat_path = Path(proc_root) / str(pid) / "stat"
    try:
        raw = stat_path.read_text(encoding="ascii", errors="replace")
    except (FileNotFoundError, ProcessLookupError):
        return True
    except PermissionError:
        raise
    if ") " not in raw:
        return False
    fields = raw.rsplit(") ", 1)[1].split()
    return bool(fields) and fields[0] in DEAD_STATES


def _read_pid_smaps(pid, proc_root):
    """Read and parse /proc/<pid>/smaps_rollup for one PID."""
    path = Path(proc_root) / str(pid) / "smaps_rollup"
    raw = path.read_text(encoding="ascii", errors="replace")
    return raw, parse_smaps_rollup(raw)


# Sample input: extra cgroup file "/sys/fs/cgroup/.../kitty-1-2.scope\n", one path per line.
def _read_extra_cgroups(extra_cgroup_dirs, extra_cgroup_file):
    """Combine explicit extra cgroup directories with non-empty lines from extra_cgroup_file."""
    dirs = [Path(path) for path in extra_cgroup_dirs if path]
    if extra_cgroup_file:
        try:
            dirs.extend(Path(line.strip()) for line in Path(extra_cgroup_file).read_text(encoding="ascii").splitlines() if line.strip())
        except FileNotFoundError:
            pass
    return list(dict.fromkeys(dirs))


def _write_json_atomic(output_path, payload):
    """Atomically write JSON via an exclusive random temp file in the target directory."""
    out = Path(output_path)
    fd_path = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w", encoding="ascii", dir=out.parent, prefix=f".{out.name}.", suffix=".tmp", delete=False
        ) as handle:
            fd_path = handle.name
            handle.write(json.dumps(payload, indent=2, sort_keys=True) + "\n")
        os.replace(fd_path, out)
        fd_path = None
    finally:
        if fd_path is not None:
            try:
                os.unlink(fd_path)
            except OSError:
                pass


def sample_tree_pss(
    cgroup_dir,
    main_pid,
    proc_root="/proc",
    extra_pids=(),
    max_retries=DEFAULT_MAX_RETRIES,
    extra_cgroup_dirs=(),
):
    """Sample simultaneous live process-tree PSS across primary and extra cgroups."""
    main_pid = int(main_pid)
    if main_pid <= 0:
        raise ValueError(f"main_pid must be positive, got {main_pid}")
    if max_retries < 0:
        raise ValueError(f"max_retries must be non-negative, got {max_retries}")
    proc_path = Path(proc_root)
    cgroup_path = Path(cgroup_dir)
    extra_cgroups = [path for path in (Path(d) for d in extra_cgroup_dirs) if str(path) != str(cgroup_path)]
    extra = {int(pid) for pid in extra_pids if int(pid) > 0}
    seen_exited = set()
    transient_exit_pids = []
    retries = 0

    for attempt in range(max_retries + 1):
        cgroup_pids_set = set(read_cgroup_procs(cgroup_path))
        for extra_cg in extra_cgroups:
            try:
                cgroup_pids_set.update(read_cgroup_procs(extra_cg))
            except FileNotFoundError:
                continue
        cgroup_pids = sorted(cgroup_pids_set)
        candidate_pids = sorted(cgroup_pids_set | extra | {main_pid})

        try:
            _, main_metrics = _read_pid_smaps(main_pid, proc_path)
        except PermissionError:
            raise
        except (FileNotFoundError, ProcessLookupError, ValueError) as err:
            raise MainProcessUnavailableError(f"main process {main_pid} PSS unavailable: {err}") from err

        metrics_by_pid = {main_pid: main_metrics}
        attempt_exited = []
        for child_pid in candidate_pids:
            if child_pid == main_pid or child_pid in seen_exited:
                continue
            smaps_path = proc_path / str(child_pid) / "smaps_rollup"
            try:
                raw = smaps_path.read_text(encoding="ascii", errors="replace")
            except PermissionError:
                raise
            except (FileNotFoundError, ProcessLookupError):
                attempt_exited.append(child_pid)
                seen_exited.add(child_pid)
                transient_exit_pids.append(child_pid)
                continue
            try:
                child_metrics = parse_smaps_rollup(raw)
            except ValueError as err:
                if not raw.strip() and _is_pid_gone_or_dead(child_pid, proc_path):
                    attempt_exited.append(child_pid)
                    seen_exited.add(child_pid)
                    transient_exit_pids.append(child_pid)
                    continue
                raise ObserverError(f"child process {child_pid} smaps_rollup invalid: {err}") from err
            metrics_by_pid[child_pid] = child_metrics

        if attempt_exited and attempt < max_retries:
            retries += 1
            continue
        break

    extra_peaks = {str(cg): val for cg in extra_cgroups if (val := read_cgroup_memory_peak_kb(cg)) is not None}
    pss_by_pid = {pid: metrics["pss_kb"] for pid, metrics in metrics_by_pid.items()}
    main_pss_kb = pss_by_pid[main_pid]
    tree_pss_kb = sum(pss_by_pid.values())
    return {
        "main_pid": main_pid, "main_in_cgroup": main_pid in cgroup_pids, "cgroup_pids": cgroup_pids,
        "live_pids": sorted(pss_by_pid), "pss_by_pid": pss_by_pid,
        "main_pss_kb": main_pss_kb, "helper_pss_kb": tree_pss_kb - main_pss_kb, "tree_pss_kb": tree_pss_kb,
        "tree_anon_kb": sum(m["pss_anon_kb"] for m in metrics_by_pid.values()),
        "tree_uss_kb": sum(m["uss_kb"] for m in metrics_by_pid.values()),
        "memory_peak_kb": read_cgroup_memory_peak_kb(cgroup_path), "extra_cgroup_memory_peak_kb": extra_peaks,
        "transient_exits": len(transient_exit_pids), "transient_exit_pids": transient_exit_pids, "retries": retries,
    }


# Sample input: extra pid file "500\n501\n", whitespace-separated positive decimal PIDs.
def _read_extra_pids(extra_pids, extra_pid_file):
    """Combine explicit extra PIDs with any positive decimal PIDs in extra_pid_file."""
    pids = {int(pid) for pid in extra_pids if int(pid) > 0}
    if extra_pid_file:
        try:
            for token in Path(extra_pid_file).read_text(encoding="ascii").split():
                if token.isdigit() and int(token) > 0:
                    pids.add(int(token))
        except FileNotFoundError:
            pass
    return sorted(pids)


def observe_cgroup(
    cgroup_dir, main_pid, output_path, stop_file=None, interval_ms=DEFAULT_INTERVAL_MS,
    proc_root="/proc", extra_pids=(), extra_pid_file=None, max_samples=DEFAULT_MAX_SAMPLES,
    extra_cgroup_dirs=(), extra_cgroup_file=None,
):
    """Poll simultaneous process-tree PSS until stop_file appears or signal arrives."""
    stop_requested = False

    def _handle_stop(_signum, _frame):
        nonlocal stop_requested
        stop_requested = True

    prev_term = signal.signal(signal.SIGTERM, _handle_stop)
    prev_int = signal.signal(signal.SIGINT, _handle_stop)
    peak = dict(tree=0, main=0, helper=0, anon=0, uss=0)
    cgroup_memory_peak_kb = None
    extra_memory_peaks = {}
    exited_pids = set()
    dead_extra_pids = set()
    sample_count = 0
    errors = []
    last_extra_cgroups = []

    try:
        while True:
            try:
                live_extra = [pid for pid in _read_extra_pids(extra_pids, extra_pid_file) if pid not in dead_extra_pids]
                last_extra_cgroups = _read_extra_cgroups(extra_cgroup_dirs, extra_cgroup_file)
                sample = sample_tree_pss(
                    cgroup_dir, main_pid, proc_root=proc_root, extra_pids=live_extra,
                    extra_cgroup_dirs=last_extra_cgroups,
                )
            except (MainProcessUnavailableError, PermissionError, ObserverError, OSError, ValueError) as err:
                errors.append(f"{type(err).__name__}: {err}")
                break
            sample_count += 1
            dead_extra_pids.difference_update(sample["live_pids"])
            cg_set = set(sample["cgroup_pids"])
            for pid in sample["transient_exit_pids"]:
                exited_pids.add(pid)
                if pid not in cg_set:
                    dead_extra_pids.add(pid)
            if sample["tree_pss_kb"] >= peak["tree"]:
                peak.update(
                    tree=sample["tree_pss_kb"], main=sample["main_pss_kb"], helper=sample["helper_pss_kb"],
                    anon=sample["tree_anon_kb"], uss=sample["tree_uss_kb"],
                )
            memory_peak = sample["memory_peak_kb"]
            if memory_peak is not None and (cgroup_memory_peak_kb is None or memory_peak > cgroup_memory_peak_kb):
                cgroup_memory_peak_kb = memory_peak
            for cg_key, val in sample["extra_cgroup_memory_peak_kb"].items():
                if val > extra_memory_peaks.get(cg_key, -1):
                    extra_memory_peaks[cg_key] = val
            if max_samples and sample_count >= max_samples:
                break
            if stop_requested or (stop_file and Path(stop_file).exists()):
                break
            time.sleep(max(interval_ms, MIN_INTERVAL_MS) / MS_PER_SECOND)
            if stop_requested or (stop_file and Path(stop_file).exists()):
                break
    finally:
        signal.signal(signal.SIGTERM, prev_term)
        signal.signal(signal.SIGINT, prev_int)

    try:
        final_peak = read_cgroup_memory_peak_kb(cgroup_dir)
        if final_peak is not None and (cgroup_memory_peak_kb is None or final_peak > cgroup_memory_peak_kb):
            cgroup_memory_peak_kb = final_peak
        for cg_path in last_extra_cgroups:
            if str(cg_path) == str(Path(cgroup_dir)):
                continue
            val = read_cgroup_memory_peak_kb(cg_path)
            if val is not None and val > extra_memory_peaks.get(str(cg_path), -1):
                extra_memory_peaks[str(cg_path)] = val
    except (OSError, ValueError):
        pass

    result = {
        "schema": "flea.field-b.observer.v1", "main_pid": int(main_pid), "sample_count": sample_count,
        "peak_tree_pss_kb": peak["tree"], "peak_main_pss_kb": peak["main"], "peak_helper_pss_kb": peak["helper"],
        "peak_tree_anon_kb": peak["anon"], "peak_tree_uss_kb": peak["uss"],
        "cgroup_memory_peak_kb": cgroup_memory_peak_kb, "extra_cgroup_memory_peak_kb": extra_memory_peaks,
        "total_transient_exits": len(exited_pids), "transient_exit_pids": sorted(exited_pids),
        "eligibility": "eligible" if (sample_count > 0 and not errors) else "failed", "errors": errors,
    }
    if output_path:
        _write_json_atomic(output_path, result)
    return result


def main(argv=None):
    """Run the observe CLI subcommand and emit a one-line TREE_PSS summary."""
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    observe_parser = sub.add_parser("observe")
    observe_parser.add_argument("--cgroup", required=True)
    observe_parser.add_argument("--main-pid", type=int, required=True)
    observe_parser.add_argument("--output", required=True)
    observe_parser.add_argument("--stop-file")
    observe_parser.add_argument("--interval-ms", type=int, default=DEFAULT_INTERVAL_MS)
    observe_parser.add_argument("--proc-root", default="/proc")
    observe_parser.add_argument("--extra-pid", type=int, action="append", default=[])
    observe_parser.add_argument("--extra-pid-file")
    observe_parser.add_argument("--extra-cgroup", action="append", default=[])
    observe_parser.add_argument("--extra-cgroup-file")
    observe_parser.add_argument("--max-samples", type=int, default=DEFAULT_MAX_SAMPLES)
    args = parser.parse_args(argv)
    data = observe_cgroup(
        args.cgroup, args.main_pid, args.output, stop_file=args.stop_file, interval_ms=args.interval_ms,
        proc_root=args.proc_root, extra_pids=args.extra_pid, extra_pid_file=args.extra_pid_file,
        max_samples=args.max_samples, extra_cgroup_dirs=args.extra_cgroup, extra_cgroup_file=args.extra_cgroup_file,
    )
    peak_memory = data["cgroup_memory_peak_kb"] if data["cgroup_memory_peak_kb"] is not None else "n/a"
    print(
        "TREE_PSS"
        f" peak_tree_pss_kb={data['peak_tree_pss_kb']}"
        f" peak_helper_pss_kb={data['peak_helper_pss_kb']}"
        f" cgroup_memory_peak_kb={peak_memory}"
        f" transient_exits={data['total_transient_exits']}"
        f" samples={data['sample_count']}"
        f" eligibility={data['eligibility']}"
    )
    return EXIT_OK if data["eligibility"] == "eligible" else EXIT_FAIL


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ObserverError, OSError, ValueError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(EXIT_FAIL)
