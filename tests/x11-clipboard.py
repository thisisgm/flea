#!/usr/bin/env python3
"""Exercise Flea backends on an isolated X11 display with xclip as a peer."""

import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager


LARGE_PAYLOAD_BYTES = 300 * 1024  # Exceeds Flea's 256 KiB single-property cap.


@contextmanager
def backend(binary, env=None):
    with subprocess.Popen(
        [binary, "--backend"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        text=True, bufsize=1, env=env,
    ) as proc:
        lines = queue.Queue()

        def read():
            for line in proc.stdout:
                try:
                    lines.put(json.loads(line))
                except json.JSONDecodeError:
                    lines.put(line.rstrip("\n"))
            lines.put(None)

        threading.Thread(target=read, daemon=True).start()
        try:
            yield proc, lines
        finally:
            if proc.poll() is None:
                try:
                    send(proc, c="quit")
                    proc.wait(timeout=3)
                except (BrokenPipeError, subprocess.TimeoutExpired):
                    proc.kill()
                    proc.wait()


def send(proc, **request):
    proc.stdin.write(json.dumps(request) + "\n")
    proc.stdin.flush()


def receive(lines, operation, expected=None):
    deadline = time.monotonic() + 5
    last = None
    while (remaining := deadline - time.monotonic()) > 0:
        try:
            message = lines.get(timeout=remaining)
        except queue.Empty:
            break
        assert message is not None, "backend exited while waiting for " + operation
        assert isinstance(message, dict), f"invalid backend reply while waiting for {operation}: {message!r}"
        if message.get("t") == "clip" and message.get("op") == operation:
            last = message
            if expected is None or all(message.get(k) == v for k, v in expected.items()):
                return message
    raise AssertionError(f"timed out waiting for {operation} {expected}, last reply: {last}")


def changed(lines, op, paths, token):
    return receive(lines, "changed", {"clip": op, "paths": paths, "token": token})


def xclip_read(target):
    return subprocess.check_output(
        ["xclip", "-selection", "clipboard", "-target", target, "-out"], timeout=5,
    )


def exercise_clipboard(binary):
    with backend(binary) as (a, a_lines), backend(binary) as (b, b_lines):
        send(a, c="clipWatch")
        send(b, c="clipWatch")
        changed(a_lines, "none", [], "")
        changed(b_lines, "none", [], "")

        paths = ["/tmp/flea A", "/tmp/flea B"]
        send(a, c="clipSet", op="cut", paths=paths)
        first = receive(a_lines, "set")
        assert first["ok"] and first["token"].startswith("x11:"), first
        changed(b_lines, "cut", paths, first["token"])
        send(b, c="clipGet")
        got = receive(b_lines, "get")
        assert (got["clip"], got["paths"], got["token"]) == ("cut", paths, first["token"]), got
        assert xclip_read("text/uri-list").splitlines() == [b"file:///tmp/flea%20A", b"file:///tmp/flea%20B"]
        assert xclip_read("application/x-kde-cutselection") == b"1"

        send(b, c="clipSet", op="copy", paths=["/tmp/newer"])
        second = receive(b_lines, "set")
        assert second["ok"], second
        changed(a_lines, "copy", ["/tmp/newer"], second["token"])
        send(a, c="clipClear", token=first["token"])
        stale = receive(a_lines, "clear")
        assert stale["ok"] and not stale["cleared"], stale
        send(a, c="clipGet")
        newer = receive(a_lines, "get")
        assert (newer["clip"], newer["paths"], newer["token"]) == (
            "copy", ["/tmp/newer"], second["token"]
        ), newer

        send(b, c="clipSet", op="copy", paths=["/tmp/newest"])
        third = receive(b_lines, "set")
        assert third["ok"] and third["token"] != second["token"], third
        changed(a_lines, "copy", ["/tmp/newest"], third["token"])
        send(a, c="clipClear", token=second["token"])
        stale_again = receive(a_lines, "clear")
        assert stale_again["ok"] and not stale_again["cleared"], stale_again
        send(a, c="clipClear", token=third["token"])
        cleared = receive(a_lines, "clear")
        assert cleared["ok"] and cleared["cleared"], cleared
        changed(b_lines, "none", [], "")

        send(a, c="clipClear")
        nothing = receive(a_lines, "clear")
        assert not nothing["ok"] and nothing["error"] == "the token names the copy to clear", nothing

        text = "/tmp/caf\u00e9\nfile:///tmp/caf%C3%A9"
        send(a, c="clipSet", op="text", paths=[text])
        publication = receive(a_lines, "set")
        assert publication["ok"], publication
        for target in ("UTF8_STRING", "text/plain;charset=utf-8", "STRING"):
            encoding = "latin-1" if target == "STRING" else "utf-8"
            assert xclip_read(target) == text.encode(encoding), target
        send(b, c="clipGet")
        got = receive(b_lines, "get")
        assert (got["clip"], got["paths"], got["token"]) == ("none", [], ""), got

        # A detached CLI owner survives the CLI and serves an incremental transfer to a peer.
        message = "/" + "a" * LARGE_PAYLOAD_BYTES
        token = subprocess.check_output(
            [binary, "--clip", "set", "cut"], input=message.encode() + b"\0", timeout=5,
        ).decode().strip()
        assert token.startswith("x11:"), token
        changed(a_lines, "cut", [message], token)
        changed(b_lines, "cut", [message], token)
        assert xclip_read("x-special/gnome-copied-files") == b"cut\nfile://" + message.encode()
        send(b, c="clipClear", cut=[message])
        cleared = receive(b_lines, "clear")
        assert cleared["ok"] and cleared["cleared"], cleared
        changed(a_lines, "none", [], "")
    print("PASS file and text targets, watcher tokens, guarded clears, and incremental transfer")


def exercise_foreign_owner(binary):
    with subprocess.Popen(
        ["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-in", "-quiet"],
        stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    ) as external:
        try:
            uri_list = b"file:///tmp/foreign%20file\r\n" + b"#" * LARGE_PAYLOAD_BYTES
            external.stdin.write(uri_list)
            external.stdin.close()
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                candidate = subprocess.run(
                    [binary, "--clip", "get"], capture_output=True, check=True, timeout=5,
                )
                got = json.loads(candidate.stdout)
                if got["paths"] == ["/tmp/foreign file"]:
                    break
            else:
                raise AssertionError(got)
            assert got["clip"] == "copy" and not got["token"], got
        finally:
            external.terminate()
            external.wait(timeout=5)
    print("PASS large foreign xclip URI list")


def exercise_socket_override(binary):
    with tempfile.TemporaryDirectory(prefix="flea-x11-test-") as directory:
        missing = os.path.join(directory, "missing-display")
        env = dict(os.environ, WAYLAND_DISPLAY=missing)
        with backend(binary, env) as (proc, lines):
            for request, operation in (
                ({"c": "clipSet", "op": "copy", "paths": ["/tmp/override"]}, "set"),
                ({"c": "clipGet"}, "get"),
                ({"c": "clipClear", "token": "0" * 32}, "clear"),
                ({"c": "clipWatch"}, "changed"),
            ):
                send(proc, **request)
                got = receive(lines, operation)
                assert missing in got.get("error", ""), got
    print("PASS explicit Wayland socket override for set, get, clear, and watch")


def main():
    if not os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("run with DISPLAY set to an isolated X server and WAYLAND_DISPLAY unset")
    binary = sys.argv[1] if len(sys.argv) > 1 else "./target/debug/flea"
    exercise_clipboard(binary)
    exercise_foreign_owner(binary)
    exercise_socket_override(binary)


if __name__ == "__main__":
    main()
