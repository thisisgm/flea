#!/usr/bin/env python3
"""Exercise legacy bytes and the boundary between GUI config and terminal keys."""

from contextlib import contextmanager
import os
from pathlib import Path
import select
import shlex
import sys
import tempfile
import time

import tui_pty


@contextmanager
def terminal(binary, preset="default", user="", settings="", selection="large.txt"):
    with tempfile.TemporaryDirectory(prefix="flea-keys-") as scratch:
        root = Path(scratch)
        (root / ".flea-test-sandbox").write_text("private terminal key fixture\n")
        work, env = tui_pty.fixture(root)
        (work / ".hidden-proof").touch()
        config = root / "config/flea"
        config.mkdir()
        (config / "keys.toml").write_text(user)
        state = root / "state/flea"
        state.mkdir()
        (state / "ui.json").write_text(settings or "{}")
        wrapper = root / "run"
        wrapper.write_text("#!/bin/sh\nstty erase '^?' || exit\nexec "
                           + shlex.join([str(binary), "--tui-keymap", preset, "--select",
                                         str(work / selection)]) + ' "$@"\n')
        wrapper.chmod(0o700)
        with tui_pty.Session(wrapper, root, work, env) as term:
            term.wait(lambda rows: any("▎" in row and selection in row for row in rows))
            yield term, work


def feed(term, key):
    term.send(key)
    end = time.monotonic() + 0.55
    while time.monotonic() < end:
        if select.select([term.master], [], [], 0.03)[0]:
            term.data += os.read(term.master, tui_pty.READ_BYTES)
    return term.grid()


def check(label, good):
    print(f"{label}: {'PASS' if good else 'FAIL'}", flush=True)
    return good


def no_file_operation(binary, keys, user, label):
    outcomes = []
    for key in keys:
        with terminal(binary, user=user) as (term, work):
            original = sorted(work.iterdir())
            feed(term, key)
            outcomes.append(check(f"{label} {key!r}", sorted(work.iterdir()) == original))
    return outcomes


def jump_cycle(binary):
    with terminal(binary, "yazi", user='[[text]]\nkey = "n"\naction = "duplicate"\n') as (term, work):
        feed(term, b"\x1b[106;5u")
        feed(term, b"txt")
        rows = feed(term, b"\r")
        if not any("1 / 2" in row for row in rows):
            raise AssertionError("the Yazi jump must begin at match 1 of 2")
        rows = feed(term, b"n")
        return check("Yazi jump cycles with a GUI n binding",
                     any("2 / 2" in row for row in rows) and not (work / "large copy.txt").exists())


def preview_size(binary):
    with terminal(binary, settings='{"folderSize":"items"}', selection="A") as (term, _):
        rows = feed(term, b"")
        screen = "\n".join(rows)
        return check("folder listing and preview share item units",
                     "1 item" in screen and "Folder · 1 item" in screen)


def erase_keys(binary):
    outcomes = []
    for preset in ("default", "vim", "commander", "mac", "yazi", "windows"):
        with terminal(binary, preset) as (term, work):
            initial = term.grid()[0].split()[0]
            if preset != "windows":
                rows = feed(term, b"\x1b[104;5u")
                outcomes.append(check(f"{preset} extended Ctrl+H stays distinct",
                                      rows[0].split()[0] == initial))
            rows = feed(term, b"\x08")
            if preset == "windows":
                ok = rows[0].split()[0] == initial and any(".hidden-proof" in row for row in rows)
            else:
                ok = str(work.parent) == rows[0].split()[0]
            outcomes.append(check(f"{preset} legacy byte 8", ok))
    return outcomes


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    actions = '[[text]]\nkey = "n"\naction = "trash"\n[[text]]\nkey = "N"\naction = "duplicate"\n'
    shifted = [b"N", b"\x1b[110;2u", b"\x1b[110:78;2u", b"\x1b[110;2;78u"]
    outcomes = no_file_operation(binary, shifted, actions, "Shift+N ignores GUI file actions")
    for owner, replaces in (("none", True), ("viewGrid", True), ("viewGrid", False)):
        first = f'[[text]]\nkey = "n"\naction = "{owner}"\n'
        if replaces:
            first += 'replaces = "nextJumpMatch"\n'
        second = '[[text]]\nkey = "n"\naction = "trash"\n'
        outcomes += no_file_operation(binary, [b"n"], first + second,
                                      f"later Trash cannot run after {owner}, replaces={replaces}")
    outcomes.extend([jump_cycle(binary), preview_size(binary)])
    outcomes += erase_keys(binary)
    assert all(outcomes), f"{sum(outcomes)}/{len(outcomes)} terminal checks held"


if __name__ == "__main__":
    main()
