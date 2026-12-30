"""An isolated JSON-lines client for the shipping backend."""
from contextlib import contextmanager, suppress
import json
import os
from pathlib import Path
import queue
import resource
import signal
import subprocess
import threading
import time

MARKER = ".flea-test-sandbox"


class Fixture:
    def __init__(self, binary, root):
        self.binary = binary
        self.root = root
        assert root.is_absolute() and (root / MARKER).is_file()
        self.env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "LANG": "C.UTF-8"}
        for key, name in [
            ("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"),
            ("XDG_RUNTIME_DIR", "run"), ("FLEA_UNDO_DIR", "undo"),
        ]:
            directory = root / name
            directory.mkdir(mode=0o700)
            self.env[key] = str(directory)
        self.files = root / "data/Trash/files"
        self.info = root / "data/Trash/info"
        self.shim = root / "fault.so"
        subprocess.run(
            ["cc", "-shared", "-fPIC", "-Wall", "-Wextra", "-Werror",
             "-o", self.shim, Path(__file__).with_name("fault.c"), "-ldl"],
            check=True, timeout=30,
        )

    @contextmanager
    def backend(self, call=None, path=None, mode=None, *, browse=False, nofile=None, before=None, stderr_name="backend.stderr"):
        env = self.env.copy()
        if env.keys() & {"FLEA_FAULT_STORE", "FLEA_FAULT_NOXATTR", "FLEA_FAULT_FUSE", "FLEA_FAULT_SMB", "FLEA_FAULT_MOUNTS",
                         "FLEA_FAULT_PUT_AFTER", "FLEA_FAULT_CLEANUP", "FLEA_FAULT_SHOWN", "FLEA_FAULT_SILENT"}:
            env.update(LD_PRELOAD=str(self.shim))
        if call:
            env.update(LD_PRELOAD=str(self.shim), FLEA_FAULT_CALL=call,
                       FLEA_FAULT_PATH=str(path), FLEA_FAULT_MODE=str(mode))
        if browse:
            # The existing read-only GIO fixture enumerates real local Trash entries without a desktop bus.
            gio = Path(__file__).resolve().parents[2] / "src/backend/trashbrowse/fixtures/bin"
            env["PATH"] = f"{gio}:{env['PATH']}"
        with (self.root / stderr_name).open("w+") as stderr:
            proc = subprocess.Popen([self.binary, "--backend"], stdin=subprocess.PIPE,
                                    stdout=subprocess.PIPE, stderr=stderr, text=True,
                                    env=env, cwd=self.root, start_new_session=True, preexec_fn=before)
            wire = Wire(proc)
            try:
                if nofile is not None:
                    resource.prlimit(proc.pid, resource.RLIMIT_NOFILE, (nofile, nofile))
                yield wire
                if mode != "kill" and proc.poll() is None:
                    with suppress(BrokenPipeError):
                        wire.send(c="quit")
                assert proc.wait(timeout=15) == (-signal.SIGKILL if mode == "kill" else 0)
                stderr.seek(0)
                # A full record store can come with another fault, which is the one counted here.
                faults = [line.strip() for line in stderr if line.startswith("forced fault: ")
                          and not line.startswith("forced fault: record-store ")]
                if call:
                    prefix = f"forced fault: {call} {mode} "
                    assert len(faults) == 1 and faults[0].startswith(prefix), faults
                    if call == "write" and mode == "kill":
                        assert int(faults[0][len(prefix):]) > 0, faults
                assert_group_gone(proc.pid)
            finally:
                # Even a failed assertion or a stalled child must leave no backend process behind.
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait(timeout=5)
                wire.reader.join(timeout=5)
                with suppress(BrokenPipeError):
                    proc.stdin.close()
                proc.stdout.close()
                assert not wire.reader.is_alive()
                assert_group_gone(proc.pid)

    def pair(self, path, content):
        assert (self.files / path.name).read_bytes() == content
        metadata = (self.info / (path.name + ".trashinfo")).read_text().splitlines()
        assert metadata[:2] == ["[Trash Info]", f"Path={path}"], metadata


def assert_group_gone(pid):
    try:
        os.killpg(pid, 0)
    except ProcessLookupError:
        return
    raise AssertionError(f"backend process group {pid} survived exit")


class Wire:
    def __init__(self, proc):
        self.proc = proc
        self.queue = queue.Queue()
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self):
        try:
            for line in self.proc.stdout:
                self.queue.put(json.loads(line))
        except ValueError as error:
            self.queue.put({"t": "invalid-protocol", "error": str(error)})
        finally:
            self.queue.put({"t": "eof"})

    def wait_stopped(self):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            pid, status = os.waitpid(self.proc.pid, os.WUNTRACED | os.WNOHANG)
            if pid:
                if not os.WIFSTOPPED(status):
                    self.proc.returncode = os.waitstatus_to_exitcode(status)
                    raise AssertionError(f"backend exited before fault: {self.proc.returncode}")
                assert os.WSTOPSIG(status) == signal.SIGSTOP, status
                return
            time.sleep(0.005)
        raise AssertionError("backend did not reach the stopped syscall")

    def resume_if_stopped(self):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            pid, status = os.waitpid(self.proc.pid, os.WUNTRACED | os.WNOHANG)
            if pid:
                assert os.WIFSTOPPED(status), status
                self.resume()
                return
            if not self.queue.empty() and any(
                row["t"] == "transferdone" for row in self.queued_replies()
            ):
                return
            time.sleep(0.005)
        raise AssertionError("backend neither stopped nor finished")

    def queued_replies(self):
        with self.queue.mutex:
            return list(self.queue.queue)

    def resume(self):
        self.proc.send_signal(signal.SIGCONT)

    def send(self, **request):
        self.proc.stdin.write(json.dumps(request) + "\n")
        self.proc.stdin.flush()

    def until(self, *kinds):
        deadline = time.monotonic() + 15
        seen = []
        while True:
            try:
                reply = self.queue.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise AssertionError(f"waiting for {kinds}; last replies {seen[-8:]}") from None
            seen.append(reply)
            if reply["t"] in kinds:
                return reply, seen
            assert reply["t"] not in ("error", "eof", "invalid-protocol"), (kinds, seen)

    def request(self, kinds, **request):
        self.send(**request)
        return self.until(*kinds.split())[0]

    def transfer(self, op, source, dest, choice="refuse"):
        paths = [str(source)]
        self.request("collisions", c="collisions", paths=paths, dest=str(dest), id=42)
        self.send(c="transfer", op=op, paths=paths, dest=str(dest), collide=choice, collideId=42)

    def transfer_result(self, name, error=None):
        done, seen = self.until("transferdone")
        items = [row for row in seen if row["t"] == "transferitem"]
        assert len(items) == 1, seen
        item = dict(t="transferitem", id=done["id"], index=0, name=name, ok=error is None)
        if error is not None:
            item["err"] = error
        assert items[0] == item, items
        assert (done["ok"], done["failed"], done["skipped"], done["cancelled"]) == (
            int(error is None), int(error is not None), 0, False
        ), done
        return done

    def undo(self):
        return self.request("undone error", c="undo")

    def trash(self, *paths):
        return self.request("trashed", c="trash", paths=list(map(str, paths)), id=43)

    def browse(self, op, **fields):
        self.send(c="trashbrowse", op=op, id=44, **fields)
        reply, seen = self.until("trashbrowse")
        assert (reply["op"], reply["id"]) == (op, 44), seen
        return reply, seen


def error(reply, operation, path, message):
    assert (reply["t"], reply["where"], reply["path"], reply["msg"]) == (
        "error", operation, str(path), message
    ), reply
