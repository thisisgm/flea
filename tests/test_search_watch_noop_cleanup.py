"""Regression tests proving tests/search-watch-noop.py never leaks /tmp sandboxes."""
import contextlib
import errno
import importlib.util
import os
from pathlib import Path
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock


SCRIPT = Path(
    os.environ.get("FLEA_SEARCH_WATCH_NOOP_SCRIPT")
    or Path(__file__).resolve().with_name("search-watch-noop.py")
)


def load_module():
    spec = importlib.util.spec_from_file_location("search_watch_noop", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _chmod_owner_rwx(path):
    with contextlib.suppress(OSError):
        if not os.path.islink(path):
            os.chmod(path, 0o700)


_PROC_STATES = frozenset("RSDZTtWXxKPI")


def _in_root(candidate_abs, root_abs):
    return candidate_abs == root_abs or candidate_abs.startswith(root_abs + os.sep)


def _make_on_rm_error(root_abs):
    def _on_rm_error(func, path, _exc):
        path_abs = os.path.abspath(str(path))
        parent_abs = os.path.abspath(os.path.dirname(path_abs))
        if _in_root(parent_abs, root_abs):
            _chmod_owner_rwx(parent_abs)
        if _in_root(path_abs, root_abs):
            _chmod_owner_rwx(path_abs)
        func(path)

    return _on_rm_error


def _force_remove_tree(root):
    root = Path(root)
    if not os.path.lexists(root):
        return
    if os.path.islink(root) or not (root / ".flea-test-sandbox").is_file():
        raise RuntimeError(f"refusing to remove unmarked test fixture: {root}")
    root_abs = os.path.abspath(str(root))
    _chmod_owner_rwx(root)
    stack = [root]
    while stack:
        current = stack.pop()
        try:
            with os.scandir(current) as entries:
                for entry in entries:
                    if not entry.is_symlink() and entry.is_dir(follow_symlinks=False):
                        _chmod_owner_rwx(entry.path)
                        stack.append(Path(entry.path))
        except OSError:
            _chmod_owner_rwx(current)
    key = "onexc" if sys.version_info >= (3, 12) else "onerror"
    shutil.rmtree(root, **{key: _make_on_rm_error(root_abs)})


def _is_signed_int(token):
    if token.startswith("-"):
        return len(token) > 1 and token[1:].isascii() and token[1:].isdigit()
    return token.isascii() and token.isdigit()


def _is_unsigned_int(token):
    return token.isascii() and token.isdigit()


def _parse_proc_stat(stat_text):
    if not stat_text.endswith("\n"):
        raise RuntimeError(f"truncated /proc stat missing trailing newline: {stat_text!r}")
    _, sep, tail = stat_text.rpartition(")")
    if not sep:
        raise RuntimeError(f"malformed /proc stat missing closing comm paren: {stat_text!r}")
    if not tail.startswith(" "):
        raise RuntimeError(f"malformed /proc stat missing space after comm paren: {stat_text!r}")
    tail = tail[1:]
    if not tail.isascii():
        raise RuntimeError(f"malformed /proc stat non-ASCII tail: {stat_text!r}")
    fields = tail.split()
    if len(fields) < 21:
        raise RuntimeError(f"truncated /proc stat missing required fields: {stat_text!r}")
    state = fields[0]
    if len(state) != 1 or state not in _PROC_STATES:
        raise RuntimeError(f"invalid /proc stat state {state!r}: {stat_text!r}")
    for idx in range(1, 19):
        if not _is_signed_int(fields[idx]):
            raise RuntimeError(
                f"non-numeric /proc stat field {idx + 3} ({fields[idx]!r}): {stat_text!r}"
            )
    if not _is_unsigned_int(fields[19]):
        raise RuntimeError(f"non-numeric /proc stat start time {fields[19]!r}: {stat_text!r}")
    if not _is_unsigned_int(fields[20]):
        raise RuntimeError(f"non-numeric /proc stat vsize {fields[20]!r}: {stat_text!r}")
    return state, int(fields[19])


def _proc_alive(pid, start):
    try:
        raw = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
    except (FileNotFoundError, ProcessLookupError):
        return False
    except OSError as exc:
        if exc.errno in (errno.ENOENT, errno.ESRCH):
            return False
        raise RuntimeError(f"/proc/{pid}/stat unreadable: {exc}") from exc
    state, began = _parse_proc_stat(raw)
    return state != "Z" and began == int(start)


def _write_fake_backend(path):
    path.write_text(
        "#!/usr/bin/env python3\n"
        "import os, pathlib, sys, time\n"
        "ready = pathlib.Path(os.environ['FLEA_PROBE_READY_FILE'])\n"
        "sys.stdin.readline()\n"
        "stat = pathlib.Path(f'/proc/{os.getpid()}/stat').read_text(encoding='utf-8')\n"
        "start = stat.rpartition(')')[2].split()[19]\n"
        "tmp = ready.with_suffix('.tmp')\n"
        "tmp.write_text(f\"{os.getpid()} {start} {os.environ['HOME']}\\n\", encoding='utf-8')\n"
        "tmp.replace(ready)\n"
        "time.sleep(60)\n",
        encoding="utf-8",
    )
    path.chmod(0o700)


class SearchWatchNoopCleanupTests(unittest.TestCase):
    def setUp(self):
        raw = tempfile.mkdtemp(prefix="flea-noop-cleanup-test.")
        marker = None
        try:
            created = Path(raw).resolve()
            marker = created / ".flea-test-sandbox"
            marker.touch()
            self.base = created
            self.addCleanup(self._remove_base)
        except BaseException:
            if marker is not None and marker.is_file():
                with contextlib.suppress(OSError):
                    marker.unlink()
            with contextlib.suppress(OSError):
                os.rmdir(raw)
            raise

    def _remove_base(self):
        _force_remove_tree(self.base)

    def test_sandbox_removes_nested_unreadable_dirs_after_exception(self):
        mod = load_module()
        created = []
        with self.assertRaises(RuntimeError):
            with mod.Sandbox(dir=self.base) as root:
                created.append(root)
                blocked = root / "tree" / "blocked"
                nested = blocked / "deep"
                nested.mkdir(parents=True)
                (nested / "payload").write_text("x", encoding="utf-8")
                nested.chmod(0)
                blocked.chmod(0)
                raise RuntimeError("induced failure while dirs are mode 000")
        self.assertEqual(len(created), 1)
        self.assertFalse(created[0].exists(), f"leaked sandbox: {created[0]}")
        self.assertEqual(list(self.base.glob("flea-watch-noop.*")), [])

    def test_marker_write_failure_rolls_back_empty_sandbox(self):
        mod = load_module()
        real_touch = Path.touch

        def fail_marker_touch(path_self, *args, **kwargs):
            if path_self.name == ".flea-test-sandbox":
                raise OSError(errno.ENOSPC, "No space left on device")
            return real_touch(path_self, *args, **kwargs)

        with mock.patch.object(Path, "touch", fail_marker_touch):
            with self.assertRaises(OSError) as ctx:
                with mod.Sandbox(dir=self.base):
                    self.fail("Sandbox.__enter__ should fail when marker touch raises ENOSPC")
        self.assertEqual(ctx.exception.errno, errno.ENOSPC)
        self.assertEqual(list(self.base.glob("flea-watch-noop.*")), [])
        self.assertEqual(mod._ACTIVE_SANDBOXES, set())

    def test_unmarked_existing_root_is_not_treated_as_cleaned(self):
        mod = load_module()
        leaked = None
        with self.assertRaises(RuntimeError):
            with mod.Sandbox(dir=self.base) as root:
                leaked = root
                (root / "keep").write_text("data", encoding="utf-8")
                (root / ".flea-test-sandbox").unlink()
        self.assertIsNotNone(leaked)
        self.assertTrue(leaked.exists())
        self.assertTrue((leaked / "keep").is_file())
        self.assertIn(leaked, mod._ACTIVE_SANDBOXES)
        with self.assertRaises(RuntimeError):
            mod._cleanup_all()
        self.assertTrue(leaked.exists())
        self.assertIn(leaked, mod._ACTIVE_SANDBOXES)
        (leaked / ".flea-test-sandbox").touch()
        mod._cleanup_all()
        self.assertFalse(leaked.exists())
        self.assertNotIn(leaked, mod._ACTIVE_SANDBOXES)

    def test_sigterm_cleans_unreadable_sandbox_and_nested_files(self):
        probe = (
            "import importlib.util, signal, time; "
            f"spec = importlib.util.spec_from_file_location('m', {str(SCRIPT)!r}); "
            "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); "
            "signal.signal(signal.SIGTERM, m._handle_signal); "
            f"ctx = m.Sandbox(dir={str(self.base)!r}); root = ctx.__enter__(); "
            "blocked = root / 'tree' / 'blocked'; (blocked / 'inner').mkdir(parents=True); "
            "(blocked / 'inner' / 'file').write_text('x'); "
            "(blocked / 'inner').chmod(0); blocked.chmod(0); "
            "print(str(root), flush=True); "
            "time.sleep(30)"
        )
        proc = subprocess.Popen(
            [sys.executable, "-c", probe],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            ready_line = proc.stdout.readline().strip()
            if not ready_line:
                self.fail(f"probe failed before arming: {proc.stderr.read()}")
            sandbox_path = Path(ready_line)
            self.assertTrue(sandbox_path.exists())
            proc.send_signal(signal.SIGTERM)
            rc = proc.wait(timeout=10)
            self.assertEqual(rc, 128 + signal.SIGTERM)
            self.assertFalse(sandbox_path.exists(), f"SIGTERM leaked sandbox: {sandbox_path}")
            self.assertEqual(list(self.base.glob("flea-watch-noop.*")), [])
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)
            proc.stdout.close()
            proc.stderr.close()

    def test_signals_during_rmtree_finish_without_leak_or_deadlock(self):
        for sig in (signal.SIGTERM, signal.SIGINT):
            with self.subTest(signal=sig.name):
                probe = (
                    "import importlib.util, os, signal, sys; "
                    f"spec = importlib.util.spec_from_file_location('m', {str(SCRIPT)!r}); "
                    "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); "
                    "signal.signal(signal.SIGTERM, m._handle_signal); "
                    "signal.signal(signal.SIGINT, m._handle_signal); "
                    f"signum = {int(sig)}; fired = False\n"
                    "def hook(event, _args):\n"
                    "    global fired\n"
                    "    if not fired and event == 'os.remove':\n"
                    "        fired = True\n"
                    "        os.kill(os.getpid(), signum)\n"
                    f"with m.Sandbox(dir={str(self.base)!r}) as root:\n"
                    "    tree = root / 'tree'; tree.mkdir()\n"
                    "    for i in range(100): (tree / f'f{i}').write_text('x')\n"
                    "    sys.addaudithook(hook)\n"
                )
                res = subprocess.run(
                    [sys.executable, "-c", probe],
                    capture_output=True,
                    text=True,
                    timeout=5,
                )
                self.assertEqual(res.returncode, 128 + sig, res.stderr)
                self.assertEqual(list(self.base.glob("flea-watch-noop.*")), [])

    def test_signals_during_registration_finish_without_leak_or_deadlock(self):
        for sig in (signal.SIGTERM, signal.SIGINT):
            with self.subTest(signal=sig.name):
                probe = (
                    "import importlib.util, os, signal, sys; "
                    f"spec = importlib.util.spec_from_file_location('m', {str(SCRIPT)!r}); "
                    "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); "
                    "signal.signal(signal.SIGTERM, m._handle_signal); "
                    "signal.signal(signal.SIGINT, m._handle_signal); "
                    f"signum = {int(sig)}; fired = False\n"
                    "def hook(event, args):\n"
                    "    global fired\n"
                    "    if not fired and event == 'open' and str(args[0]).endswith('.flea-test-sandbox'):\n"
                    "        fired = True\n"
                    "        os.kill(os.getpid(), signum)\n"
                    "sys.addaudithook(hook)\n"
                    f"with m.Sandbox(dir={str(self.base)!r}) as root:\n"
                    "    (root / 'payload').write_text('x')\n"
                )
                res = subprocess.run(
                    [sys.executable, "-c", probe],
                    capture_output=True,
                    text=True,
                    timeout=5,
                )
                self.assertEqual(res.returncode, 128 + sig, res.stderr)
                self.assertEqual(list(self.base.glob("flea-watch-noop.*")), [])

    def test_sigterm_inside_sandbox_exit_never_deadlocks_or_leaks(self):
        probe = (
            "import importlib.util, os, signal, sys; "
            f"spec = importlib.util.spec_from_file_location('m', {str(SCRIPT)!r}); "
            "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); "
            "signal.signal(signal.SIGTERM, m._handle_signal); "
            "fired = False\n"
            "def tracer(frame, event, _arg):\n"
            "    global fired\n"
            "    if not fired and event == 'line' and frame.f_code.co_name == '__exit__':\n"
            "        src = frame.f_code.co_filename\n"
            "        if src.endswith('search-watch-noop.py') and frame.f_lineno > frame.f_code.co_firstlineno + 2:\n"
            "            fired = True\n"
            "            os.kill(os.getpid(), signal.SIGTERM)\n"
            "    return tracer\n"
            f"with m.Sandbox(dir={str(self.base)!r}) as root:\n"
            "    (root / 'payload').write_text('x')\n"
            "    sys.settrace(tracer)\n"
        )
        res = subprocess.run(
            [sys.executable, "-c", probe],
            capture_output=True,
            text=True,
            timeout=5,
        )
        self.assertEqual(res.returncode, 128 + signal.SIGTERM, res.stderr)
        self.assertEqual(list(self.base.glob("flea-watch-noop.*")), [])

    def test_cli_signals_clean_sandbox_and_backend(self):
        fake_backend = self.base / "fake-backend.py"
        _write_fake_backend(fake_backend)
        for sig in (signal.SIGTERM, signal.SIGINT):
            with self.subTest(signal=sig.name):
                run_tmp = self.base / f"cli-{sig.name}"
                run_tmp.mkdir()
                ready_file = self.base / f"ready-{sig.name}.txt"
                env = dict(
                    os.environ,
                    TMPDIR=str(run_tmp),
                    FLEA_PROBE_READY_FILE=str(ready_file),
                )
                proc = subprocess.Popen(
                    [sys.executable, "-B", str(SCRIPT), str(fake_backend), "unreadable"],
                    env=env,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                child_pid = None
                child_start = None
                try:
                    deadline = time.monotonic() + 8.0
                    while not ready_file.is_file() and time.monotonic() < deadline:
                        if proc.poll() is not None:
                            self.fail(
                                f"CLI exited before backend ready (rc={proc.returncode}): "
                                f"{proc.stderr.read()}"
                            )
                        time.sleep(0.02)
                    self.assertTrue(
                        ready_file.is_file(),
                        f"backend never became ready for {sig.name}",
                    )
                    parts = ready_file.read_text(encoding="utf-8").strip().split(" ", 2)
                    child_pid, child_start, sandbox_root = (
                        int(parts[0]),
                        int(parts[1]),
                        Path(parts[2]),
                    )
                    self.assertTrue(sandbox_root.exists())
                    self.assertEqual(sandbox_root.parent, run_tmp)
                    self.assertTrue(_proc_alive(child_pid, child_start))
                    proc.send_signal(sig)
                    rc = proc.wait(timeout=10)
                    leftovers = list(run_tmp.glob("flea-watch-noop.*"))
                    child_alive = _proc_alive(child_pid, child_start)
                    self.assertEqual(leftovers, [], f"{sig.name} leaked sandbox(es): {leftovers}")
                    self.assertFalse(
                        sandbox_root.exists(),
                        f"{sig.name} left sandbox root behind: {sandbox_root}",
                    )
                    self.assertFalse(
                        child_alive,
                        f"{sig.name} left backend child {child_pid} alive",
                    )
                    self.assertEqual(rc, 128 + sig, proc.stderr.read())
                finally:
                    if proc.poll() is None:
                        proc.kill()
                        proc.wait(timeout=10)
                    if child_pid is not None and child_start is not None:
                        if _proc_alive(child_pid, child_start):
                            with contextlib.suppress(OSError):
                                os.kill(child_pid, signal.SIGKILL)
                    proc.stdout.close()
                    proc.stderr.close()

    def test_rmtree_retry_never_chmods_parent_outside_marked_root(self):
        mod = load_module()
        real_rmdir = os.rmdir
        for name, remover in (
            ("remove_sandbox", mod.remove_sandbox),
            ("_force_remove_tree", _force_remove_tree),
        ):
            with self.subTest(helper=name):
                parent = self.base / f"parent-{name}"
                parent.mkdir()
                parent.chmod(0o750)
                child = parent / "flea-watch-noop.child"
                child.mkdir()
                (child / ".flea-test-sandbox").touch()
                (child / "payload").write_text("x", encoding="utf-8")
                self.assertEqual(stat.S_IMODE(parent.stat().st_mode), 0o750)
                child_abs = os.path.abspath(str(child))
                state = {"raised": False}

                def flaky_rmdir(path, *args, **kwargs):
                    if not state["raised"] and os.path.abspath(str(path)) == child_abs:
                        state["raised"] = True
                        raise OSError(errno.EBUSY, "Device or resource busy", str(path))
                    return real_rmdir(path, *args, **kwargs)

                with mock.patch.object(os, "rmdir", flaky_rmdir):
                    remover(child)
                self.assertTrue(state["raised"], f"EBUSY retry was not exercised for {name}")
                self.assertFalse(child.exists(), f"{name} failed to remove marked child")
                self.assertEqual(
                    stat.S_IMODE(parent.stat().st_mode),
                    0o750,
                    f"{name} mutated enclosing parent mode outside marked root",
                )

    def test_outer_setup_marker_write_failure_rolls_back_empty_dir(self):
        private_tmp = self.base / "private-tmp"
        private_tmp.mkdir()
        (private_tmp / ".flea-test-sandbox").touch()
        real_touch = Path.touch

        def fail_marker_touch(path_self, *args, **kwargs):
            if path_self.name == ".flea-test-sandbox":
                raise OSError(errno.ENOSPC, "No space left on device")
            return real_touch(path_self, *args, **kwargs)

        with (
            mock.patch.object(tempfile, "tempdir", str(private_tmp)),
            mock.patch.object(Path, "touch", fail_marker_touch),
        ):
            case = SearchWatchNoopCleanupTests(
                "test_marker_write_failure_rolls_back_empty_sandbox"
            )
            with self.assertRaises(OSError) as ctx:
                case.setUp()
            self.assertEqual(ctx.exception.errno, errno.ENOSPC)
            case.doCleanups()

            case_via_run = SearchWatchNoopCleanupTests(
                "test_marker_write_failure_rolls_back_empty_sandbox"
            )
            result = unittest.TestResult()
            case_via_run.run(result)
            self.assertEqual(len(result.errors), 1)
            self.assertIn("No space left on device", result.errors[0][1])

        self.assertEqual(list(private_tmp.glob("flea-noop-cleanup-test.*")), [])
        self.assertEqual(list(private_tmp.glob("flea-watch-noop.*")), [])

    def test_proc_stat_parser_and_proc_alive_validation(self):
        valid_running = (
            "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 "
            "0 0 0 3 1 0 0 20 0 4 0 9876543 0\n"
        )
        valid_zombie = (
            "4242 (localsend) Z 4100 4242 4100 0 -1 4194560 812 "
            "0 0 0 3 1 0 0 20 0 4 0 9876543 0\n"
        )
        self.assertEqual(_parse_proc_stat(valid_running), ("S", 9876543))
        self.assertEqual(_parse_proc_stat(valid_zombie), ("Z", 9876543))

        invalid_cases = (
            ("empty", ""),
            ("short-tail-no-lf", "4242 (localsend) S 4100"),
            ("short-tail", "4242 (localsend) S 4100\n"),
            ("missing-paren", "4242 (localsend\n"),
            (
                "missing-state-with-tail",
                "4242 (local)send) 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
            ),
            (
                "missing-state-with-extra-tail",
                "4242 (local)send) 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 0 0\n",
            ),
            (
                "mid-number-truncation",
                "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 987",
            ),
            (
                "missing-trailing-field",
                "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543\n",
            ),
            (
                "missing-trailing-newline",
                "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 0",
            ),
            (
                "invalid-multichar-state",
                "4242 (localsend) SZ 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
            ),
            (
                "missing-space-after-paren",
                "4242 (localsend)S 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
            ),
            (
                "non-numeric-middle",
                "4242 (localsend) S 4100 nope 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
            ),
            (
                "non-numeric-start",
                "4242 (localsend) S 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 nope 0\n",
            ),
            (
                "non-numeric-vsize",
                "4242 (localsend) S 4100 4242 4100 0 -1 4194560 812 "
                "0 0 0 3 1 0 0 20 0 4 0 9876543 nope\n",
            ),
        )
        for name, bad in invalid_cases:
            with self.subTest(parse_invalid=name):
                with self.assertRaises(RuntimeError):
                    _parse_proc_stat(bad)
                with mock.patch.object(Path, "read_text", return_value=bad):
                    with self.assertRaises(RuntimeError):
                        _proc_alive(4242, 9876543)

        with mock.patch.object(Path, "read_text", return_value=valid_running):
            self.assertTrue(_proc_alive(4242, 9876543))
            self.assertFalse(_proc_alive(4242, 9876544))
        with mock.patch.object(Path, "read_text", return_value=valid_zombie):
            self.assertFalse(_proc_alive(4242, 9876543))

        for exc in (
            FileNotFoundError(errno.ENOENT, "No such file or directory"),
            ProcessLookupError(errno.ESRCH, "No such process"),
            OSError(errno.ENOENT, "No such file or directory"),
            OSError(errno.ESRCH, "No such process"),
        ):
            with self.subTest(absent_exc=type(exc).__name__):
                with mock.patch.object(Path, "read_text", side_effect=exc):
                    self.assertFalse(_proc_alive(4242, 9876543))

        with mock.patch.object(
            Path,
            "read_text",
            side_effect=OSError(errno.EACCES, "Permission denied"),
        ):
            with self.assertRaises(RuntimeError):
                _proc_alive(4242, 9876543)

    def test_partial_rmtree_failure_preserves_verified_inode_and_rejects_unmarked(self):
        mod = load_module()
        real_rmdir = os.rmdir

        def enter_with_busy_root_rmdir():
            holder = {}

            def always_busy_on_root(path, *args, **kwargs):
                if os.path.abspath(str(path)) == holder["abs"]:
                    raise OSError(errno.EBUSY, "Device or resource busy", str(path))
                return real_rmdir(path, *args, **kwargs)

            with mock.patch.object(os, "rmdir", always_busy_on_root):
                with self.assertRaises(OSError) as ctx:
                    with mod.Sandbox(dir=self.base) as root:
                        holder["path"] = root
                        holder["abs"] = os.path.abspath(str(root))
                        st = os.lstat(holder["abs"])
                        holder["id"] = (st.st_dev, st.st_ino)
                        (root / "payload").write_text("x", encoding="utf-8")
            self.assertEqual(ctx.exception.errno, errno.EBUSY)
            return holder["path"], holder["abs"], holder["id"]

        # Case 1: direct retry via _cleanup_all() after partial rmtree removed the marker.
        root1, root1_abs, _ = enter_with_busy_root_rmdir()
        self.assertTrue(root1.exists())
        self.assertFalse((root1 / ".flea-test-sandbox").exists())
        self.assertIn(root1, mod._ACTIVE_SANDBOXES)
        mod._cleanup_all()
        self.assertFalse(os.path.lexists(root1_abs))
        self.assertNotIn(root1, mod._ACTIVE_SANDBOXES)
        self.assertNotIn(root1_abs, mod._VERIFIED_DIRS)

        # Case 2: unrelated unmarked dir, different-inode replacement, and symlink are still rejected.
        root2, root2_abs, orig_id = enter_with_busy_root_rmdir()
        self.assertTrue(root2.exists())
        self.assertFalse((root2 / ".flea-test-sandbox").exists())
        self.assertIn(root2, mod._ACTIVE_SANDBOXES)
        self.assertEqual(mod._VERIFIED_DIRS.get(root2_abs), orig_id)

        unmarked = self.base / "unrelated-unmarked"
        unmarked.mkdir()
        (unmarked / "keep").write_text("data", encoding="utf-8")
        with self.assertRaises(RuntimeError):
            mod.remove_sandbox(unmarked)
        self.assertTrue((unmarked / "keep").is_file())

        saved = self.base / "saved-original"
        os.rename(root2_abs, saved)
        os.mkdir(root2_abs)
        os.chmod(root2_abs, 0o750)
        (root2 / "foreign").write_text("keep", encoding="utf-8")
        (root2 / "foreign").chmod(0o750)
        replaced_st = os.lstat(root2_abs)
        self.assertNotEqual((replaced_st.st_dev, replaced_st.st_ino), orig_id)
        with self.assertRaises(RuntimeError):
            mod._cleanup_all()
        self.assertTrue((root2 / "foreign").is_file())
        self.assertEqual(stat.S_IMODE(os.lstat(root2_abs).st_mode), 0o750)
        self.assertEqual(stat.S_IMODE((root2 / "foreign").stat().st_mode), 0o750)
        self.assertIn(root2, mod._ACTIVE_SANDBOXES)
        self.assertEqual(mod._VERIFIED_DIRS.get(root2_abs), orig_id)

        (root2 / "foreign").unlink()
        os.rmdir(root2_abs)
        symlink_target = self.base / "symlink-target"
        symlink_target.mkdir()
        (symlink_target / ".flea-test-sandbox").touch()
        (symlink_target / "keep").write_text("data", encoding="utf-8")
        os.symlink(symlink_target, root2_abs)
        with self.assertRaises(RuntimeError):
            mod._cleanup_all()
        self.assertTrue(os.path.islink(root2_abs))
        self.assertTrue((symlink_target / "keep").is_file())
        self.assertIn(root2, mod._ACTIVE_SANDBOXES)
        self.assertEqual(mod._VERIFIED_DIRS.get(root2_abs), orig_id)

        os.unlink(root2_abs)
        os.rename(saved, root2_abs)
        restored_st = os.lstat(root2_abs)
        self.assertEqual((restored_st.st_dev, restored_st.st_ino), orig_id)
        mod._cleanup_all()
        self.assertFalse(os.path.lexists(root2_abs))
        self.assertNotIn(root2, mod._ACTIVE_SANDBOXES)
        self.assertNotIn(root2_abs, mod._VERIFIED_DIRS)

    def test_partial_rmtree_retry_rejects_marked_different_inode_replacement(self):
        mod = load_module()
        real_rmdir = os.rmdir
        holder = {}

        def always_busy_on_root(path, *args, **kwargs):
            if os.path.abspath(str(path)) == holder["abs"]:
                raise OSError(errno.EBUSY, "Device or resource busy", str(path))
            return real_rmdir(path, *args, **kwargs)

        with mock.patch.object(os, "rmdir", always_busy_on_root):
            with self.assertRaises(OSError) as ctx:
                with mod.Sandbox(dir=self.base) as root:
                    holder["path"] = root
                    holder["abs"] = os.path.abspath(str(root))
                    st = os.lstat(holder["abs"])
                    holder["id"] = (st.st_dev, st.st_ino)
                    (root / "payload").write_text("x", encoding="utf-8")
        self.assertEqual(ctx.exception.errno, errno.EBUSY)

        root_path, root_abs, orig_id = holder["path"], holder["abs"], holder["id"]
        self.assertTrue(root_path.exists())
        self.assertFalse((root_path / ".flea-test-sandbox").exists())
        self.assertIn(root_path, mod._ACTIVE_SANDBOXES)
        self.assertEqual(mod._VERIFIED_DIRS.get(root_abs), orig_id)

        saved = self.base / "saved-original-marked"
        os.rename(root_abs, saved)
        os.mkdir(root_abs)
        os.chmod(root_abs, 0o750)
        (root_path / ".flea-test-sandbox").touch()
        keep_file = root_path / "keep"
        keep_file.write_text("preserve", encoding="utf-8")
        keep_file.chmod(0o750)
        replaced_st = os.lstat(root_abs)
        self.assertNotEqual((replaced_st.st_dev, replaced_st.st_ino), orig_id)

        with self.assertRaises(RuntimeError):
            mod.remove_sandbox(root_path)
        self.assertTrue(keep_file.is_file())
        self.assertTrue((root_path / ".flea-test-sandbox").is_file())
        self.assertEqual(stat.S_IMODE(os.lstat(root_abs).st_mode), 0o750)
        self.assertEqual(stat.S_IMODE(keep_file.stat().st_mode), 0o750)
        self.assertIn(root_path, mod._ACTIVE_SANDBOXES)
        self.assertEqual(mod._VERIFIED_DIRS.get(root_abs), orig_id)

        with self.assertRaises(RuntimeError):
            mod._cleanup_all()
        self.assertTrue(keep_file.is_file())
        self.assertTrue((root_path / ".flea-test-sandbox").is_file())
        self.assertEqual(stat.S_IMODE(os.lstat(root_abs).st_mode), 0o750)
        self.assertEqual(stat.S_IMODE(keep_file.stat().st_mode), 0o750)
        self.assertIn(root_path, mod._ACTIVE_SANDBOXES)
        self.assertEqual(mod._VERIFIED_DIRS.get(root_abs), orig_id)

        keep_file.unlink()
        (root_path / ".flea-test-sandbox").unlink()
        os.rmdir(root_abs)
        os.rename(saved, root_abs)
        restored_st = os.lstat(root_abs)
        self.assertEqual((restored_st.st_dev, restored_st.st_ino), orig_id)

        mod._cleanup_all()
        self.assertFalse(os.path.lexists(root_abs))
        self.assertNotIn(root_path, mod._ACTIVE_SANDBOXES)
        self.assertNotIn(root_abs, mod._VERIFIED_DIRS)

    def test_backend_close_timeout_propagates_after_cleanup(self):
        mod = load_module()
        self.addCleanup(mod._ACTIVE_BACKENDS.clear)
        self.addCleanup(mod._ACTIVE_SANDBOXES.clear)
        self.addCleanup(mod._VERIFIED_DIRS.clear)

        events = []

        class FakeProcess:
            def __init__(self, name, *, hang=False, wait_error=None):
                self.name = name
                self.hang = hang
                self.wait_error = wait_error
                self.alive = True
                self.signals = []
                self.wait_timeouts = []

            def poll(self):
                return None if self.alive else -signal.SIGKILL

            def send_signal(self, sig):
                self.signals.append(sig)
                if not self.hang and self.wait_error is None and sig == signal.SIGKILL:
                    self.alive = False

            def wait(self, timeout=None):
                self.wait_timeouts.append(timeout)
                events.append((self.name, "wait", timeout))
                if self.wait_error is not None:
                    raise self.wait_error
                if self.alive:
                    raise subprocess.TimeoutExpired(
                        cmd=["flea", "--backend"], timeout=timeout
                    )
                return -signal.SIGKILL

        class OrderedBackend(mod.Backend):
            def __init__(self, process, order):
                self.process = process
                self._order = order

            def __hash__(self):
                return self._order

        lingering = OrderedBackend(FakeProcess("lingering", hang=True), 0)
        mod._ACTIVE_BACKENDS.add(lingering)

        with self.subTest("backend_close"):
            with self.assertRaises(subprocess.TimeoutExpired) as ctx:
                lingering.close()
            self.assertEqual(ctx.exception.timeout, 10)
            self.assertEqual(lingering.process.signals, [signal.SIGCONT, signal.SIGKILL])
            self.assertEqual(lingering.process.wait_timeouts, [10])
            self.assertIn(lingering, mod._ACTIVE_BACKENDS)

        with self.subTest("sandbox_exit_on_close_timeout"):
            ctx_root = None
            with self.assertRaises(subprocess.TimeoutExpired):
                with mod.Sandbox(dir=self.base) as root:
                    ctx_root = root
                    (root / "payload").write_text("x", encoding="utf-8")
                    lingering.close()
            self.assertIsNotNone(ctx_root)
            self.assertFalse(ctx_root.exists(), f"leaked sandbox: {ctx_root}")
            self.assertNotIn(ctx_root, mod._ACTIVE_SANDBOXES)

        with self.subTest("cleanup_all"):
            events.clear()
            exiting = OrderedBackend(FakeProcess("exiting", hang=False), 1)
            mod._ACTIVE_BACKENDS.add(exiting)
            self.assertIs(list(mod._ACTIVE_BACKENDS)[0], lingering)

            sandbox_ctx = mod.Sandbox(dir=self.base)
            sandbox_root = sandbox_ctx.__enter__()
            (sandbox_root / "payload").write_text("x", encoding="utf-8")
            self.assertTrue(sandbox_root.exists())
            self.assertIn(sandbox_root, mod._ACTIVE_SANDBOXES)

            with self.assertRaises(subprocess.TimeoutExpired) as cleanup_ctx:
                mod._cleanup_all()
            self.assertEqual(cleanup_ctx.exception.timeout, 10)
            self.assertEqual(
                events,
                [("lingering", "wait", 10), ("exiting", "wait", 10)],
            )
            self.assertEqual(exiting.process.signals, [signal.SIGCONT, signal.SIGKILL])
            self.assertEqual(exiting.process.wait_timeouts, [10])
            self.assertNotIn(exiting, mod._ACTIVE_BACKENDS)
            self.assertIn(lingering, mod._ACTIVE_BACKENDS)
            self.assertFalse(sandbox_root.exists(), f"leaked sandbox: {sandbox_root}")
            self.assertNotIn(sandbox_root, mod._ACTIVE_SANDBOXES)
            self.assertNotIn(os.path.abspath(str(sandbox_root)), mod._VERIFIED_DIRS)

            lingering.process.hang = False
            mod._cleanup_all()
            self.assertEqual(mod._ACTIVE_BACKENDS, set())
            self.assertEqual(mod._ACTIVE_SANDBOXES, set())

        with self.subTest("oserror_propagates_after_cleanup"):
            mod._ACTIVE_BACKENDS.clear()
            mod._ACTIVE_SANDBOXES.clear()
            mod._VERIFIED_DIRS.clear()
            events.clear()
            err_backend = OrderedBackend(
                FakeProcess("errored", wait_error=OSError(errno.EIO, "wait failed")), 0
            )
            exiting2 = OrderedBackend(FakeProcess("exiting2", hang=False), 1)
            mod._ACTIVE_BACKENDS.add(err_backend)
            mod._ACTIVE_BACKENDS.add(exiting2)
            self.assertIs(list(mod._ACTIVE_BACKENDS)[0], err_backend)

            sandbox_root2 = mod.Sandbox(dir=self.base).__enter__()
            (sandbox_root2 / "payload").write_text("x", encoding="utf-8")
            with self.assertRaises(OSError) as err_ctx:
                mod._cleanup_all()
            self.assertEqual(err_ctx.exception.errno, errno.EIO)
            self.assertEqual(
                events,
                [("errored", "wait", 10), ("exiting2", "wait", 10)],
            )
            self.assertNotIn(exiting2, mod._ACTIVE_BACKENDS)
            self.assertIn(err_backend, mod._ACTIVE_BACKENDS)
            self.assertFalse(sandbox_root2.exists(), f"leaked sandbox: {sandbox_root2}")
            self.assertNotIn(sandbox_root2, mod._ACTIVE_SANDBOXES)
            err_backend.process.wait_error = None
            mod._cleanup_all()
            self.assertEqual(mod._ACTIVE_BACKENDS, set())
            self.assertEqual(mod._ACTIVE_SANDBOXES, set())


if __name__ == "__main__":
    unittest.main()
