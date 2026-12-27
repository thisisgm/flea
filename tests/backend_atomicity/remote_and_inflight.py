"""Wire regressions needing FUSE or a real ripgrep held after producing its hits.

Run as an unprivileged user with a Flea binary, ripgrep, bubblewrap and
fuse-overlayfs. Each case also runs against a release binary from before the fix.
"""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
from queue import Empty, Queue
import select
import shlex
import shutil
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
from time import monotonic


class Wire:
    def __init__(self, flea, root, path=None):
        env = dict(os.environ, PATH=path or os.environ["PATH"], HOME=str(root))
        for key in ("CACHE", "CONFIG", "DATA", "RUNTIME", "STATE"):
            directory = root / key.lower()
            directory.mkdir(mode=0o700)
            env[f"XDG_{key}_HOME" if key != "RUNTIME" else "XDG_RUNTIME_DIR"] = str(directory)
        self.child = subprocess.Popen(
            [flea, "--backend"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        self.lines = Queue()
        self.reader = Thread(target=self.read_lines, daemon=True)
        self.reader.start()

    def read_lines(self):
        for line in self.child.stdout:
            self.lines.put(json.loads(line))

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.child.stdin.close()
        try:
            self.child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()
        self.reader.join(timeout=2)
        self.child.stdout.close()

    def send(self, command, **kwargs):
        self.child.stdin.write(json.dumps(dict(c=command, **kwargs)) + "\n")
        self.child.stdin.flush()

    def receive(self, timeout=8, until=None):
        batch = []
        end = monotonic() + timeout
        while monotonic() < end:
            try:
                item = self.lines.get(timeout=max(0, end - monotonic()))
            except Empty:
                break
            batch.append(item)
            if item["t"] == until:
                return batch
        assert until is None, f"missing {until}: {batch}"
        return batch

    def list(self, pane):
        self.send("list", path=str(pane), first=4, hidden=False)
        return self.receive(until="rows")

    def contents(self, pane, gen=7, count=1):
        self.send("searchcontents", path=str(pane), query="needle", gen=gen, count=count)


@contextmanager
def mount(root):
    for name in ("lower/pane", "upper", "work", "mount"):
        (root / name).mkdir(parents=True)
    target = root / "mount"
    options = f"timeout=0,lowerdir={root}/lower,upperdir={root}/upper,workdir={root}/work"
    subprocess.run(["fuse-overlayfs", "-o", options, target], check=True)
    try:
        pane = target / "pane"
        (pane / "seed.txt").write_text("seed\n")
        yield pane, root / "upper/pane"
    finally:
        subprocess.run(["fusermount3", "-u", target], check=True)


def far_side_change_survives_hidden_writes(flea, root):
    with mount(root) as (pane, upper), Wire(flea, root) as wire:
        wire.list(pane)
        assert not wire.receive(timeout=11)
        mtime = pane.stat().st_mtime
        (upper / "server.txt").write_text("visible server-side change\n")
        os.utime(upper, (mtime + 50, mtime + 50))
        assert pane.stat().st_mtime > mtime
        notices = []
        for i in range(26):
            (pane / ".lock").write_text(str(i))
            (pane / ".lock").unlink()
            os.utime(upper, (mtime + 50, mtime + 50))
            notices.extend(wire.receive(timeout=0.4))
        assert [item["t"] for item in notices] == ["changed"], notices
        assert notices[0]["path"] == str(pane)
        assert any(row["n"] == "server.txt" for row in wire.list(pane)[-1]["rows"])


def scrolled_remote_window(flea, root, offscreen):
    with mount(root) as (pane, _), Wire(flea, root) as wire:
        for i in range(4):
            (pane / f"f{i}.txt").write_text("needle\n")
        wire.contents(pane)
        wire.receive(until="searched")
        wire.send("window", start=2, count=2)
        old = wire.receive(until="rows")[-1]
        assert old["start"] == 2 and [item["n"] for item in old["rows"]] == ["f2.txt", "f3.txt"], old
        with (pane / ("f0.txt" if offscreen else "f3.txt")).open("a") as file:
            file.write("more text\n")
        batch = wire.receive(timeout=1.5)
        if offscreen:
            assert not batch, batch
            return
        assert [item["t"] for item in batch] == ["contentsmatches", "listed", "rows", "searched"], batch
        assert batch[-1]["gen"] == 7 and batch[-2]["start"] == 2, batch
        assert batch[-2]["rows"][1]["s"] == 17, batch


@contextmanager
def held_rg(root, pane=None):
    bin_dir = root / "bin"
    bin_dir.mkdir()
    if pane is None:
        pane = root / "pane"
        pane.mkdir()
    for name in (".ready", ".release"):
        os.mkfifo(pane / name)
    rg = shutil.which("rg")
    assert rg, "ripgrep missing"
    executable = bin_dir / "rg"
    executable.write_text(
        "#!/bin/sh\n"
        f"{shlex.quote(rg)} \"$@\"\n"
        "status=$?\n"
        "if [ ! -e .unheld ]; then\n"
        "    printf x > .ready\n"
        "    read -r release < .release\n"
        "fi\n"
        "exit \"$status\"\n"
    )
    # The FIFOs signal that the real reader has already emitted its old match.
    executable.chmod(0o700)
    ready = os.open(pane / ".ready", os.O_RDWR | os.O_NONBLOCK)
    release = os.open(pane / ".release", os.O_RDWR | os.O_NONBLOCK)
    try:
        yield pane, f"{bin_dir}:{os.environ['PATH']}", ready, release
    finally:
        os.close(ready)
        os.close(release)


def edit_during_initial_scan(flea, root, transition=None):
    with held_rg(root) as (pane, path, ready, release), Wire(flea, root, path) as wire:
        hit = pane / "hit.txt"
        hit.write_text("needle before\n")
        other = root / "other"
        other.mkdir()
        (other / "other.txt").write_text("needle elsewhere\n")
        wire.list(other)
        wire.contents(pane)
        assert select.select([ready], [], [], 5)[0], wire.receive(timeout=0.2)
        assert os.read(ready, 1) == b"x"
        hit.write_text("needle after\n")
        assert not wire.receive(timeout=0.5)
        (pane / ".unheld").touch()
        if transition == "cancel":
            wire.send("searchcancel")
        elif transition == "supersede":
            wire.contents(other, gen=8)
        else:
            os.write(release, b"go\n")
        batch = wire.receive(until="searched")
        if transition == "cancel":
            assert batch[-1]["gen"] == 7 and batch[-1]["cancelled"], batch
        elif transition == "supersede":
            assert batch[-1]["gen"] == 8 and batch[-1]["n"] == 1, batch
            assert batch[0]["matches"][0]["line"] == "needle elsewhere", batch
        else:
            assert batch[0]["matches"][0]["line"] == "needle before", batch
            refresh = wire.receive(timeout=1.5)
            assert [item["t"] for item in refresh] == ["contentsmatches", "listed", "rows", "searched"], refresh
            assert refresh[0]["matches"][0]["line"] == "needle after", refresh
            assert refresh[-1]["gen"] == 7, refresh
        assert not wire.receive(timeout=0.5)


CASES = {
    "far-side-hidden-writes": far_side_change_survives_hidden_writes,
    "remote-window-edit": lambda flea, root: scrolled_remote_window(flea, root, False),
    "remote-offscreen-edit": lambda flea, root: scrolled_remote_window(flea, root, True),
    "initial-edit": edit_during_initial_scan,
    "initial-cancel": lambda flea, root: edit_during_initial_scan(flea, root, "cancel"),
    "initial-supersede": lambda flea, root: edit_during_initial_scan(flea, root, "supersede"),
}


def main(cases=CASES, description=__doc__):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("flea", type=Path)
    parser.add_argument("cases", nargs="*", metavar="case")
    args = parser.parse_args()
    failed = 0
    for name in args.cases or cases:
        try:
            with TemporaryDirectory(prefix="flea-atomicity-") as temp:
                root = Path(temp)
                (root / "fixture-marker").touch()
                cases[name](args.flea.resolve(), root)
        except (AssertionError, OSError, subprocess.SubprocessError) as exc:
            print(f"FAIL {name}: {exc}", flush=True)
            failed += 1
        else:
            print(f"PASS {name}", flush=True)
    return bool(failed)


if __name__ == "__main__":
    raise SystemExit(main())
