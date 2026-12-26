"""The real TUI on a pty: an Undo that stops halfway names a hidden file over several rows, and no picture may cover them."""
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time
import zlib

binary, mode = Path(sys.argv[1]), sys.argv[2]
TEXT = b"files may remain under hidden names"
# What puts the picture on the screen, and what takes it away. Sixel has no delete, there the whole text is drawn again.
UP, GONE = {
    "kitty": (b"\x1b_Ga=p,i=42,q=2\x1b\\", b"\x1b_Ga=d,d=i,i=42,q=2\x1b\\"),
    "sixel": (b"\x1bP", b"\x1b[H"),
    "video": (b"a=T,f=24,s=1,v=1,C=1,q=2,m=0;AAAA", b"\x1b_Ga=d,d=a,q=2\x1b\\"),
}[mode]
# A stand-in mpv: it draws one frame after another, says that it plays at 42 s, and notes what it is told.
MPV = """#!/usr/bin/python3
import json, os, socket, sys, threading, time
path = next(a.split("=", 1)[1] for a in sys.argv if a.startswith("--input-ipc-server="))
server = socket.socket(socket.AF_UNIX)
server.bind(path)
server.listen()
def talk():
    peer = server.accept()[0]
    for name, data in (("time-pos", 42.0), ("duration", 90.0), ("pause", False)):
        peer.sendall((json.dumps(dict(event="property-change", name=name, data=data)) + "\\n").encode())
    for line in peer.makefile():
        with open(LOG, "a") as log:
            log.write(line)
threading.Thread(target=talk, daemon=True).start()
while True:
    os.write(1, b"\\x1b[3;81f\\x1b_Ga=T,f=24,s=1,v=1,C=1,q=2,m=0;AAAA\\x1b\\\\")
    time.sleep(.02)
"""


def png(width, height):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = (b"\x00" + b"\xd2\x8a\x41" * width) * height
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def stopped_rename(folder, env):
    """A swap of a and b that was cut off after its first half, with a new file under the name a."""
    folder.mkdir()
    for name in "ab":
        (folder / name).write_text(name)
    ask = json.dumps(dict(c="bulkrename", paths=[str(folder / "a"), str(folder / "b")], names=["b", "a"]))
    with subprocess.Popen([str(binary), "--backend"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env, text=True) as backend:
        backend.stdin.write(ask + "\n")
        backend.stdin.flush()
        reply = next(line for line in backend.stdout if '"t":"bulkrenamed"' in line or '"t":"error"' in line)
        assert '"ok":2' in reply, reply
        backend.communicate(json.dumps(dict(c="quit")) + "\n", timeout=20)
    # Sample input: {"v":3,"gen":1,"undo":[{"op":"bulkrename","steps":[{"k":"m","from":"/d/a","to":"/d/.flea-bulk-7-0-1",...},...]}],"redo":[]}
    journal = root / "runtime/flea/undo-journal"
    history = json.loads(journal.read_text())
    steps = history["undo"][-1]["steps"]
    assert len(steps) == 4, steps
    for step in reversed(steps[2:]):
        os.rename(step["to"], step["from"])
    del steps[2:]
    journal.write_text(json.dumps(history))
    (folder / "a").write_text("somebody else's file")


# Flea decodes a picture in its sandbox. Where that cannot run no picture ever comes up; mpv needs none.
jail = ["bwrap", "--unshare-user", "--unshare-pid", "--unshare-net", "--ro-bind", "/", "/", "--proc", "/proc", "true"]
if mode != "video" and subprocess.run(jail, capture_output=True).returncode:
    print(f"SKIP {mode}: the bwrap sandbox cannot run here")
    sys.exit()
root = Path(tempfile.mkdtemp(prefix="flea-test-tui-error-picture-"))
assert root.is_absolute() and root.parent == Path(tempfile.gettempdir())
(root / ".flea-test-sandbox").write_text("TUI error over a picture\n")
try:
    for name in ("home", "data", "config", "cache", "state", "runtime", "work", "bin"):
        (root / name).mkdir()
    os.chmod(root / "runtime", 0o700)
    log = root / "mpv.log"
    log.touch()
    (root / "bin/mpv").write_text(MPV.replace("LOG", repr(str(log))))
    os.chmod(root / "bin/mpv", 0o755)
    env = dict(PATH=f"{root / 'bin'}:{os.environ['PATH']}", HOME=str(root / "home"), LANG="C.UTF-8", TERM="xterm-256color")
    for variable, name in (("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"), ("XDG_RUNTIME_DIR", "runtime")):
        env[variable] = str(root / name)
    shown = root / "work" / ("clip.mp4" if mode == "video" else "photo.png")
    shown.write_bytes(b"not a movie\n" if mode == "video" else png(200, 400))
    stopped_rename(root / "renamed", env)
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 31, 130, 1040, 496))

    def session():
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
    child = subprocess.Popen([str(binary), "--tui", "--select", str(shown)], stdin=slave, stdout=slave, stderr=slave, env=env, preexec_fn=session)
    os.close(slave)
    out, answered = bytearray(), False

    def pump(seconds):
        global answered
        end = time.monotonic() + seconds
        while time.monotonic() < end and child.poll() is None:
            if not select.select([master], [], [], .02)[0]:
                continue
            out.extend(os.read(master, 65536))
            if not answered and b"\x1b[c" in out:
                answered = True
                query = re.search(rb"\x1b_Gi=([0-9]+),s=1,v=1,a=q,t=d,", out)
                if mode != "sixel":
                    os.write(master, b"\x1b_Gi=" + query[1] + b";OK\x1b\\")
                os.write(master, b"\x1b[?62;4c" if mode == "sixel" else b"\x1b[?62;22c")

    def until(check, why):
        end = time.monotonic() + 20
        while not check():
            assert child.poll() is None and time.monotonic() < end, f"{why}: {bytes(out[-2000:])}"
            pump(.05)
    try:
        until(lambda: UP in out, "the picture never came up")
        if mode == "video":
            until(lambda: "observe_property" in log.read_text(), "the player never connected")
        pump(.5)
        os.write(master, b"z")
        until(lambda: TEXT in out, "the Undo did not name the hidden file")
        pump(.5)
        assert out.rfind(GONE) > out.rfind(UP), "the picture still covers the error"
        before = len(out)
        told = len(log.read_text())
        os.write(master, b"\x1b")
        until(lambda: UP in out[before:], "the picture did not come back")
        assert TEXT not in out[before:], "the picture came back over the error"
        if mode == "video":
            until(lambda: '"set_property"' in log.read_text()[told:], "the player was not told where to go on")
            commands = [json.loads(line)["command"] for line in log.read_text()[told:].splitlines()]
            assert ["seek", 42, "absolute"] in commands and ["set_property", "pause", False] in commands, commands
        print(f"PASS real --tui: {mode} picture up, gone under the error, back after it")
    finally:
        if child.poll() is None:
            os.killpg(child.pid, signal.SIGTERM)
        try:
            child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=10)
        os.close(master)
finally:
    assert root.is_absolute() and (root / ".flea-test-sandbox").is_file()
    shutil.rmtree(root)
