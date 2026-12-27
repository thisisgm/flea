"""Round 5 regressions against a release binary, using a PTY and the backend wire."""

import fcntl
import os
import pty
import re
import select
import struct
import subprocess
import termios
from time import monotonic

from remote_and_inflight import Wire, main, mount


def tui_marks(flea, root, insert, action):
    pane = root / "pane"
    pane.mkdir()
    for index in range(80):
        (pane / f"file{index:02}.txt").write_text("needle\n")
    env = {"PATH": os.environ["PATH"], "LANG": "C.UTF-8", "TERM": "xterm-256color"}
    for name in ("HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                 "XDG_STATE_HOME", "XDG_RUNTIME_DIR"):
        directory = root / name
        directory.mkdir(mode=0o700)
        env[name] = str(directory)

    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 160, 0, 0))
    child = subprocess.Popen([flea, "--tui", pane], stdin=slave, stdout=slave,
                             stderr=subprocess.DEVNULL, env=env, start_new_session=True)
    os.close(slave)

    def read(seconds, *expected):
        data = bytearray()
        deadline = monotonic() + seconds
        output = ""
        while select.select([master], [], [], max(0, deadline - monotonic()))[0]:
            data.extend(os.read(master, 65536))
            output = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", data.decode(errors="replace"))
            if expected and all(token in output for token in expected):
                break
            if monotonic() >= deadline:
                break
        assert all(token in output for token in expected), repr(" ".join(output.split())[-450:])
        return output

    def key(value, seconds, *expected):
        os.write(master, value)
        return read(seconds, *expected)

    try:
        read(0.8)
        key(b"\x07", 0.25)
        key(b"needle\x1b[B", 8, "80 found")
        key(b"v", 4, "1 of 80 selected")
        key(b"\x1b[F", 4, "file79.txt")
        read(0.3)
        if insert:
            (pane / "aaa.txt").write_text("needle inserted\n")
            total = 81
            read(8, "1 of 81 selected", "81 found")
        else:
            (pane / "file79.txt").write_text("needle updated\n")
            total = 80
            read(8, "needle updated", "1 of 80 selected")
        read(0.4)
        value, expected = {
            "toggle": (b"v", f"2 of {total} selected"),
            "rename": (b"\x1bOQ", "Rename file00.txt"),
            "copy": (b"\x03", "Copied 1 item"),
        }[action]
        output = key(value, 2, expected)
        assert "This filename cannot be used safely" not in output, output
        if action == "rename":
            key(b"\x01renamed.txt\r", 3)
            assert (pane / "renamed.txt").read_text() == "needle\n"
            assert not (pane / "file00.txt").exists()
            assert (pane / "file79.txt").exists()
    finally:
        child.terminate()
        child.wait(timeout=5)
        os.close(master)


def permission_request(wire, hit, op, mode):
    if op == "single":
        wire.send("permissions", op="inspect", id=9, path=str(hit))
        inspected = wire.receive(until="permissions")
        assert inspected[-1]["ok"], inspected
        wire.send("permissions", op="apply", id=9, mode=f"{mode:03o}")
        kind = "permissions"
    elif op == "batch":
        wire.send("permissionsBatch", paths=[str(hit)], modes=[f"{mode:03o}"], id=9)
        kind = "permissions"
    else:
        wire.send(op)
        kind = {"undo": "undone", "redo": "redone"}[op]
    receipt = wire.receive(until=kind)
    assert receipt[-1]["ok"], receipt
    assert hit.stat().st_mode & 0o777 == mode
    return receipt[:-1]


def update(wire, messages, mode):
    messages += wire.receive(timeout=2)
    searches = [item for item in messages if item["t"] == "searched"]
    assert len(searches) == 1, f"expected one generation 7 publication, got {messages}"
    assert searches[0]["gen"] == 7 and searches[0]["n"] == int(bool(mode)), messages
    rows = [row for item in messages if item["t"] == "rows" for row in item["rows"]]
    assert [row["p"] & 0o777 for row in rows] == ([mode] if mode else []), messages
    if not mode:
        assert searches[0]["partial_reason"] == "unreadable", messages


def permissions(flea, root, pane, scenario, nested=True):
    folder = pane / "sub" if nested else pane
    folder.mkdir(parents=True, exist_ok=True)
    hit = folder / "hit.txt"
    hit.write_text("needle\n")
    hit.chmod(0o644)
    with Wire(flea, root) as wire:
        if scenario == "redo":
            permission_request(wire, hit, "batch", 0)
            permission_request(wire, hit, "undo", 0o644)
        wire.contents(pane, count=4)
        first = wire.receive(until="searched")
        assert first[-1]["gen"] == 7 and first[-1]["n"] == 1, first
        assert first[-2]["rows"][0]["p"] & 0o777 == 0o644, first
        if scenario == "redo":
            update(wire, permission_request(wire, hit, "redo", 0), 0)
        elif scenario == "cycle":
            update(wire, permission_request(wire, hit, "batch", 0), 0)
            update(wire, permission_request(wire, hit, "undo", 0o644), 0o644)
            update(wire, permission_request(wire, hit, "redo", 0), 0)
        else:
            mode = {"membership": 0, "metadata": 0o600}[scenario]
            update(wire, permission_request(wire, hit, "single", mode), mode)


def remote_metadata(flea, root):
    with mount(root) as (pane, _):
        permissions(flea, root, pane, "metadata")


CASES = {
    "tui-edit-toggle": lambda flea, root: tui_marks(flea, root, False, "toggle"),
    "tui-edit-rename": lambda flea, root: tui_marks(flea, root, False, "rename"),
    "tui-edit-copy": lambda flea, root: tui_marks(flea, root, False, "copy"),
    "tui-insert-toggle": lambda flea, root: tui_marks(flea, root, True, "toggle"),
    "tui-insert-rename": lambda flea, root: tui_marks(flea, root, True, "rename"),
    "tui-insert-copy": lambda flea, root: tui_marks(flea, root, True, "copy"),
    "nested-single-membership": lambda flea, root: permissions(flea, root, root / "pane", "membership"),
    "nested-single-metadata": lambda flea, root: permissions(flea, root, root / "pane", "metadata"),
    "nested-undo-redo-cycle": lambda flea, root: permissions(flea, root, root / "pane", "cycle"),
    "nested-redo": lambda flea, root: permissions(flea, root, root / "pane", "redo"),
    "direct-single-once": lambda flea, root: permissions(flea, root, root / "pane", "metadata", False),
    "direct-undo-redo-once": lambda flea, root: permissions(flea, root, root / "pane", "cycle", False),
    "remote-single-metadata": remote_metadata,
}

if __name__ == "__main__":
    raise SystemExit(main(CASES, __doc__))
