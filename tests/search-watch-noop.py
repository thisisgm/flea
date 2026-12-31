"""Exercise settled search change notifications through the production backend."""
import atexit, contextlib, json, os, queue, shutil, signal, stat, subprocess, sys, tempfile, threading, time
from pathlib import Path

_TERM_SIGNALS = (signal.SIGTERM, signal.SIGINT)
_ACTIVE_BACKENDS, _ACTIVE_SANDBOXES, _VERIFIED_DIRS = set(), set(), {}
_DEFER_DEPTH, _PENDING_SIGNAL = 0, None


def _chmod_owner_rwx(path):
    with contextlib.suppress(OSError):
        if not os.path.islink(path):
            os.chmod(path, 0o700)


def restore_tree_permissions(root):
    root = Path(root)
    if not root.exists():
        return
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


def _in_sandbox(candidate_abs, root_abs):
    return candidate_abs == root_abs or candidate_abs.startswith(root_abs + os.sep)


def _make_on_rm_error(root_abs):
    def _on_rm_error(func, path, _exc):
        path_abs = os.path.abspath(str(path))
        parent_abs = os.path.abspath(os.path.dirname(path_abs))
        if _in_sandbox(parent_abs, root_abs):
            _chmod_owner_rwx(parent_abs)
        if _in_sandbox(path_abs, root_abs):
            _chmod_owner_rwx(path_abs)
        func(path)

    return _on_rm_error


def _has_marker(root_abs):
    marker = os.path.join(root_abs, ".flea-test-sandbox")
    try:
        return stat.S_ISREG(os.lstat(marker).st_mode)
    except OSError:
        return False


def remove_sandbox(root):
    root_abs = os.path.abspath(str(root))
    try:
        st = os.lstat(root_abs)
    except FileNotFoundError:
        _VERIFIED_DIRS.pop(root_abs, None)
        return
    if not stat.S_ISDIR(st.st_mode):
        raise RuntimeError(f"refusing to remove unmarked sandbox: {root}")
    identity = (st.st_dev, st.st_ino)
    saved = _VERIFIED_DIRS.get(root_abs)
    if saved is not None:
        if saved != identity:
            raise RuntimeError(f"refusing to remove unmarked sandbox: {root}")
    elif _has_marker(root_abs):
        _VERIFIED_DIRS[root_abs] = identity
    else:
        raise RuntimeError(f"refusing to remove unmarked sandbox: {root}")
    restore_tree_permissions(root_abs)
    key = "onexc" if sys.version_info >= (3, 12) else "onerror"
    shutil.rmtree(root_abs, **{key: _make_on_rm_error(root_abs)})
    if not os.path.lexists(root_abs):
        _VERIFIED_DIRS.pop(root_abs, None)


@contextlib.contextmanager
def _defer_signals():
    global _DEFER_DEPTH, _PENDING_SIGNAL
    old = signal.pthread_sigmask(signal.SIG_BLOCK, _TERM_SIGNALS)
    _DEFER_DEPTH += 1
    try:
        yield
    finally:
        _DEFER_DEPTH -= 1
        signal.pthread_sigmask(signal.SIG_SETMASK, old)
        if _DEFER_DEPTH == 0 and _PENDING_SIGNAL is not None:
            signum, _PENDING_SIGNAL = _PENDING_SIGNAL, None
            raise SystemExit(128 + signum)


def _cleanup_all():
    with _defer_signals():
        errors = []
        for backend in list(_ACTIVE_BACKENDS):
            try:
                backend.close()
            except (OSError, subprocess.TimeoutExpired) as exc:
                errors.append(exc)
        for root in list(_ACTIVE_SANDBOXES):
            try:
                remove_sandbox(root)
            except (OSError, RuntimeError) as exc:
                errors.append(exc)
            else:
                if not os.path.lexists(root):
                    _ACTIVE_SANDBOXES.discard(root)
                    _VERIFIED_DIRS.pop(os.path.abspath(str(root)), None)
        if errors:
            raise errors[0]


atexit.register(_cleanup_all)


def _handle_signal(signum, _frame):
    global _PENDING_SIGNAL
    if _DEFER_DEPTH > 0:
        _PENDING_SIGNAL = signum if _PENDING_SIGNAL is None else _PENDING_SIGNAL
        return
    raise SystemExit(128 + signum)


class Sandbox:
    def __init__(self, prefix="flea-watch-noop.", dir=None):
        self.prefix, self.dir, self.root = prefix, dir, None

    def __enter__(self):
        with _defer_signals():
            raw = tempfile.mkdtemp(prefix=self.prefix, dir=self.dir)
            marker = None
            try:
                created = Path(raw).resolve()
                marker = created / ".flea-test-sandbox"
                marker.touch()
                _ACTIVE_SANDBOXES.add(created)
            except BaseException:
                if marker is not None and marker.is_file():
                    with contextlib.suppress(OSError):
                        marker.unlink()
                with contextlib.suppress(OSError):
                    os.rmdir(raw)
                raise
            self.root = created
        return self.root

    def __exit__(self, *_exc):
        if self.root is not None:
            with _defer_signals():
                remove_sandbox(self.root)
                if not os.path.lexists(self.root):
                    _ACTIVE_SANDBOXES.discard(self.root)
                    _VERIFIED_DIRS.pop(os.path.abspath(str(self.root)), None)
        return False


class Backend:
    def __init__(self, root):
        env = dict(os.environ, HOME=str(root), FLEA_UNDO_DIR=str(root / "undo"))
        for key in ("CACHE", "CONFIG", "DATA", "RUNTIME", "STATE"):
            directory = root / key.lower()
            directory.mkdir(mode=0o700)
            env[f"XDG_{key}_HOME" if key != "RUNTIME" else "XDG_RUNTIME_DIR"] = str(directory)
        self.lines = queue.Queue()
        with _defer_signals():
            self.process = subprocess.Popen(
                [sys.argv[1], "--backend"], env=env, stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, text=True,
            )
            _ACTIVE_BACKENDS.add(self)
            threading.Thread(target=self.read, daemon=True).start()

    def close(self):
        with _defer_signals():
            if self.process.poll() is None:
                for sig in (signal.SIGCONT, signal.SIGKILL):
                    with contextlib.suppress(OSError):
                        self.process.send_signal(sig)
            try:
                self.process.wait(timeout=10)
            finally:
                if self.process.poll() is not None:
                    _ACTIVE_BACKENDS.discard(self)

    def read(self):
        for line in self.process.stdout:
            self.lines.put(json.loads(line))
        self.lines.put(None)

    def send(self, **request):
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()

    def answer(self, expected, predicate=lambda rows: True, gen=1, partial=None):
        rows = []
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            try:
                line = self.lines.get(timeout=max(0.001, deadline - time.monotonic()))
            except queue.Empty:
                break
            assert line is not None and line["t"] != "error", line
            if line["t"] == "rows":
                rows = line["rows"]
            if (line["t"] == "searched" and line["gen"] == gen and not line["walking"]
                    and line["n"] == expected and predicate(rows)):
                assert (line["partial_reason"] or None) == partial, line
                return
        raise AssertionError(f"missing settled answer for {expected} matches, last rows: {rows}")

    def drain(self):
        replies = []
        while True:
            try:
                line = self.lines.get(timeout=1.6)
            except queue.Empty:
                break
            assert line is not None, "backend closed"
            replies.append(line)
        return replies

    def quiet(self):
        replies = self.drain()
        assert not replies, replies

    def transition(self, names, partial=None, total=None):
        replies = [line for line in self.drain() if line["t"] != "changed"]
        assert [line["t"] for line in replies] == ["listed", "rows", "searched"], replies
        assert {row["n"] for row in replies[1]["rows"]} == set(names), replies
        status = replies[-1]
        assert (status["gen"], status["n"], status["walking"]) == (1, len(names) if total is None else total, False), replies
        assert (status["partial_reason"] or None) == partial, status

    def window(self, start):
        self.send(c="window", start=start, count=1)
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            line = self.lines.get(timeout=max(0.001, deadline - time.monotonic()))
            assert line is not None and line["t"] != "error", line
            if line["t"] == "rows" and line["start"] == start:
                return line["rows"][0]
        raise AssertionError(f"missing window at {start}")

    def batch(self, mutate):
        self.process.send_signal(signal.SIGSTOP)
        try:
            os.waitid(os.P_PID, self.process.pid, os.WSTOPPED)
            mutate()
        finally:
            self.process.send_signal(signal.SIGCONT)


def tag(path):
    os.setxattr(path, "user.xdg.tags", b"work")


def tagged_replacement(backend, root, tree, other, case):
    dest = other / "needle_dest"
    source = (root if case == "overwrite-incoming" else other) / "needle_tmp"
    source.touch()
    dest.touch()
    losing_tag = case == "overwrite-drops-tag"
    tag(dest if losing_tag else source)
    request = dict(c="searchopen", path=str(tree), folder=str(tree), hidden=False)
    query = dict(c="searchquery", query="tag:work needle", gen=1, count=1)
    backend.send(**request)
    backend.send(**query)
    before = 1 if case == "overwrite-incoming" else 2
    backend.answer(before, lambda rows: [row["n"] for row in rows] == ["needle"])
    backend.quiet()
    source.replace(dest)
    total = 1 if losing_tag else 2
    backend.transition(["needle"], total=total)
    if not losing_tag:
        assert backend.window(1)["n"] == "other/needle_dest"
    backend.send(c="searchclose")
    backend.send(**request)
    backend.send(**query)
    backend.answer(total)
    backend.quiet()
    if not losing_tag:
        assert backend.window(1)["n"] == "other/needle_dest"


def post_settle_refusals(backend, tree, other):
    first, second = tree / "blocked_one", tree / "blocked_two"
    try:
        first.mkdir(mode=0)
        backend.transition(["needle"], partial="watch_failed")
        for i in range(5):
            (other / f"unrelated_{i}").touch()
            backend.quiet()
        second.mkdir(mode=0)
        backend.transition(["needle"], partial="watch_failed")
        first.rmdir()
        backend.quiet()
        first.mkdir(mode=0)
        backend.transition(["needle"], partial="watch_failed")
    finally:
        for path in (first, second):
            if path.exists():
                path.chmod(0o700)


def run(root, case):
    tree = root / "tree"
    other = tree / "other"
    other.mkdir(parents=True)
    needle = tree / "needle"
    alias = other / "data"
    target = other / "folder"
    if case == "symlink":
        target.mkdir()
        needle.symlink_to(target, target_is_directory=True)
    elif case in ("hardlink", "scrolled-hardlink"):
        alias.write_text("x")
        if case == "scrolled-hardlink":
            needle.touch()
            needle = tree / "needle_z"
        os.link(alias, needle)
    else:
        needle.touch()
    tagged = case in ("tags", "excluded-tag", "tagged-atomic")
    if tagged or case.startswith("overwrite-"):
        tag(needle)
    blocked = tree / "blocked"
    backend = None
    try:
        if case == "unreadable":
            blocked.mkdir(mode=0)
        backend = Backend(root)
        if case.startswith("overwrite-"):
            tagged_replacement(backend, root, tree, other, case)
            return
        backend.send(c="searchopen", path=str(tree), folder=str(tree), hidden=False)
        backend.send(c="searchquery", query="tag:work needle" if tagged else "needle",
                     gen=1, count=1 if case == "scrolled-hardlink" else 40)
        backend.answer(2 if case == "scrolled-hardlink" else 1,
                       lambda rows: rows[0]["d"] is True if case == "symlink" else True,
                       partial="unreadable" if case == "unreadable" else None)
        backend.quiet()
        if case == "post-settle-refusals":
            post_settle_refusals(backend, tree, other)
        elif case == "burst":
            paths = [other / f"xyz{i}" for i in range(5000)]

            def create_all():
                for path in paths:
                    path.touch()

            def unlink_all():
                for path in paths:
                    path.unlink()

            def create_with_needle():
                create_all()
                (other / "needle2").touch()

            backend.batch(create_all)
            backend.quiet()
            backend.batch(unlink_all)
            backend.quiet()
            backend.batch(create_with_needle)
            backend.answer(2)
        elif case == "symlink":
            target.rmdir()
            backend.answer(1, lambda rows: rows and rows[0]["d"] is False)
            target.mkdir()
            backend.answer(1, lambda rows: rows and rows[0]["d"] is True)
            replacement = root / "replacement"
            replacement.mkdir()
            backend.batch(lambda: (target.rename(root / "retired"), replacement.rename(target)))
            backend.answer(1, lambda rows: rows and rows[0]["d"] is True)
            (other / "xyz").touch()
            backend.quiet()
        elif case == "hardlink":
            backend.batch(lambda: (alias.write_text("a" * 20), (other / "xyz").touch()))
            backend.answer(1, lambda rows: rows and rows[0]["s"] == 20)
            alias.write_text("b" * 32)
            backend.answer(1, lambda rows: rows and rows[0]["s"] == 32)
        elif case == "scrolled-hardlink":
            row = backend.window(1)
            assert (row["n"], row["s"]) == ("needle_z", 1), row
            alias.write_text("b" * 32)
            backend.answer(2)
            row = backend.window(1)
            assert (row["n"], row["s"]) == ("needle_z", 32), row
        elif case in ("unreadable", "overflow"):
            partial = "unreadable" if case == "unreadable" else "watch_overflow"
            if case == "overflow":
                def overflow_queue():
                    # Distinct create events while the reader is stopped cannot coalesce.
                    for i in range(30000):
                        (other / f"xyz{i}").touch()

                backend.batch(overflow_queue)
                # Overflow reconciliation can outlast the quiet interval under load.
                try:
                    coverage = backend.lines.get(timeout=8)
                except queue.Empty:
                    raise AssertionError("missing overflow coverage") from None
                assert coverage == dict(t="searchcoverage", gen=1, partial=True,
                                        partial_reason=partial), coverage
                backend.quiet()
            for i in range(5):
                (other / f"unrelated_{i}").touch()
                backend.quiet()
            # Hold the writer across publication so CREATE and CLOSE_WRITE land separately.
            with (other / "needle_2").open("w"):
                backend.transition(["needle", "other/needle_2"], partial=partial)
            backend.quiet()
        elif case in ("excluded-tag", "excluded-typo"):
            candidate = other / ("needle_2" if tagged else "needlf")
            candidate.touch()
            backend.quiet()
            if tagged:
                candidate = candidate.rename(other / "needle_3")
                backend.quiet()
            candidate.unlink()
            backend.quiet()
        elif case == "tagged-atomic":
            staged = root / "tagged"
            staged.touch()
            tag(staged)
            moved = staged.rename(other / "needle_2")
            backend.transition(["needle", "other/needle_2"])
            # A writer that was already open can close after the rename is published.
            with moved.open("r+"):
                moved = moved.rename(other / "needle_4")
                backend.transition(["needle", "other/needle_4"])
            backend.quiet()
            moved.unlink()
            backend.transition(["needle"])
        else:
            (other / "xyz").touch()
            backend.quiet()
            staged = root / "tagged"
            staged.touch()
            tag(staged)
            staged.rename(other / "xyz-tagged")
            backend.quiet()
            staged.touch()
            tag(staged)
            staged.rename(other / "needle-tagged")
            backend.answer(2)
            backend.send(c="searchquery", query="tag:work xyz-tagged", gen=2, count=40)
            backend.answer(1, gen=2)
    finally:
        try:
            if backend is not None:
                backend.close()
        finally:
            if blocked.exists():
                _chmod_owner_rwx(blocked)


def main(argv=None):
    args = sys.argv[1:] if argv is None else argv
    for sig in _TERM_SIGNALS:
        signal.signal(sig, _handle_signal)
    for case in args[1:]:
        with Sandbox() as root:
            run(root, case)


if __name__ == "__main__":
    main()
