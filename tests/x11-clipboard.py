#!/usr/bin/env python3
"""Exercise Flea backends on an isolated X11 display with xclip as a peer."""

import json
import os
import queue
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from contextlib import contextmanager
from pathlib import Path

from x11_clipboard_proxy import x11_proxy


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


def receive(lines, operation, expected=None, *, kind="clip"):
    deadline = time.monotonic() + 5
    last = None
    while (remaining := deadline - time.monotonic()) > 0:
        try:
            message = lines.get(timeout=remaining)
        except queue.Empty:
            break
        assert message is not None, f"backend exited while waiting for {kind} {operation}"
        assert isinstance(message, dict), f"invalid backend reply while waiting for {kind} {operation}: {message!r}"
        last = message
        if message.get("t") == kind and (operation is None or message.get("op") == operation):
            if expected is None or all(message.get(k) == v for k, v in expected.items()):
                return message
    raise AssertionError(f"timed out waiting for {kind} {operation} {expected}, last reply: {last}")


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


@contextmanager
def xclip_owner(target, data):
    with subprocess.Popen(
        ["xclip", "-selection", "clipboard", "-target", target, "-in", "-quiet"],
        stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    ) as external:
        try:
            external.stdin.write(data)
            external.stdin.close()
            yield
        finally:
            external.terminate()
            external.wait(timeout=5)


def exercise_foreign_owner(binary):
    uri_list = b"file:///tmp/foreign%20file\r\n" + b"#" * LARGE_PAYLOAD_BYTES
    with xclip_owner("text/uri-list", uri_list):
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


def png(width, height):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    rows = bytes(width + 1) * height
    return (
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, level=0)) + chunk(b"IEND", b"")
    )


def exercise_image_paste(binary):
    with tempfile.TemporaryDirectory(prefix="flea-x11-image-") as directory, backend(binary) as (proc, lines):
        name = "clipboard.png"
        image = Path(directory) / name
        send(proc, c="clipWatch")
        changed(lines, "none", [], "")
        send(proc, c="pasteimage", dest=directory, name=name)
        empty = receive(lines, None, kind="error")
        assert empty["code"] == "emptyclipboard" and not list(Path(directory).iterdir()), empty

        # The second PNG exceeds Xvfb's 16 MiB request cap and needs INCR.
        for width, height in [(1, 1), (4096, 4352)]:
            data = png(width, height)
            with xclip_owner("image/png", data):
                changed(lines, "image", [], "")
                send(proc, c="clipGet")
                got = receive(lines, "get")
                assert got["ok"] and got["clip"] == "image", got
                send(proc, c="pasteimage", dest=directory, name=name)
                made = receive(lines, None, kind="made")
                assert made["ok"] and made["path"] == str(image), made
                assert image.read_bytes() == data, "landed PNG differs from clipboard"
                send(proc, c="undo")
                undone = receive(lines, "paste", kind="undone")
                assert undone["ok"] and not list(Path(directory).iterdir()), undone
            changed(lines, "none", [], "")
    print("PASS direct and INCR PNG paste, undo, and empty clipboard")


def exercise_watch_reconnect(binary):
    upstream_display = os.environ["DISPLAY"]
    with x11_proxy(upstream_display) as proxy:
        def accept_connection():
            try:
                return proxy.accepted.get(timeout=5)
            except queue.Empty as error:
                raise AssertionError(
                    f"X11 proxy {proxy.display} timed out waiting for a connection to upstream "
                    f"DISPLAY {upstream_display}. Use isolated Xvfb with -ac and no XAUTHORITY cookie."
                ) from error

        env = dict(os.environ, DISPLAY=proxy.display, XAUTHORITY=os.devnull)
        with backend(binary, env) as (watcher, lines), backend(binary) as (owner, owner_lines):
            send(watcher, c="clipWatch")
            initial_watch = accept_connection()
            accept_connection()  # The separate connection that read the selection.
            changed(lines, "none", [], "")
            initial_watch.shutdown(socket.SHUT_RDWR)
            accept_connection()  # Reconnected watcher.
            accept_connection()  # Reconnected watcher's first selection read.
            try:
                raise AssertionError(f"watcher repeated its initial state: {lines.get(timeout=0.3)}")
            except queue.Empty:
                pass

            paths = ["/tmp/after-reconnect"]
            send(owner, c="clipSet", op="copy", paths=paths)
            token = receive(owner_lines, "set")["token"]
            got = receive(lines, "changed")
            assert (got["clip"], got["paths"], got["token"]) == ("copy", paths, token), got
            send(owner, c="clipClear", token=token)
            assert receive(owner_lines, "clear")["cleared"]
    print("PASS watcher reconnects and reports a selection change without repeating the initial state")


def main():
    display = os.environ.get("DISPLAY")
    usage = "Run with DISPLAY set to isolated Xvfb started with -ac and WAYLAND_DISPLAY unset."
    if not display or os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit(usage)
    binary = sys.argv[1] if len(sys.argv) > 1 else "./target/debug/flea"
    try:
        subprocess.run(
            [binary, "--clip", "get"], env=dict(os.environ, XAUTHORITY=os.devnull),
            stdout=subprocess.DEVNULL, check=True, timeout=5,
        )
    except subprocess.SubprocessError as error:
        raise SystemExit(
            f"X11 clipboard probe failed on DISPLAY {display} without an XAUTHORITY cookie "
            f"({error}). {usage}"
        ) from error
    exercise_clipboard(binary)
    exercise_foreign_owner(binary)
    exercise_socket_override(binary)
    exercise_image_paste(binary)
    exercise_watch_reconnect(binary)


if __name__ == "__main__":
    main()
