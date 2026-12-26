#!/usr/bin/env python3
"""Drive the three output cards with legacy Alt+Return on a private PTY."""

import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

import tui_pty
from tui_battery.bundle import pdf


def wait_for(term, label):
    return term.wait(lambda rows: any(label in row for row in rows))


def read_for(term, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if select.select([term.master], [], [], 0.03)[0]:
            term.data += os.read(term.master, tui_pty.READ_BYTES)
    return term.grid()


def private_printer(root, env):
    commands = root / "bin"
    commands.mkdir()
    responses = {
        "lpstat": """case "$1" in
-e) printf 'PrivatePrinter\\nSparePrinter\\n' ;;
-d) printf 'system default destination: PrivatePrinter\\n' ;;
esac""",
        "lpoptions": "exit 0",
        "lp": """printf '%s\\n' "$@" > "$HOME/print-submission"
printf 'request id is PrivatePrinter-1 (1 file)\\n'""",
    }
    for name, response in responses.items():
        script = commands / name
        script.write_text("#!/bin/sh\n" + response + "\n")
        script.chmod(0o700)
    env["PATH"] = str(commands) + ":/usr/bin:/bin"
    env["CUPS_SERVER"] = str(root / "no-system-cups.sock")


def open_card(term, card):
    if card in ("Print", "Printer-picker"):
        term.send(b"\x10")
        wait_for(term, "PrivatePrinter")
        if card == "Printer-picker":
            term.send(b"\t\t\r")
            wait_for(term, "SparePrinter")
    elif card == "Convert":
        term.send(b"F")
        wait_for(term, "(converted).jpg")
    else:
        term.send(b"\x01")
        wait_for(term, "2 of 2 selected")
        term.send(b"m")
        wait_for(term, "Combine Images")
        rows = read_for(term, 0.25)
        for y, row in enumerate(rows, 1):
            if "Combine Images" in row:
                x = row.index("Combine Images") + 2
                term.send(f"\x1b[<0;{x};{y}M".encode())
                break
        wait_for(term, "Combine 2 Images")


def records(work):
    return {file.name: file.read_bytes() for file in work.iterdir()}


def run(binary, top, card, gap):
    root = top / f"{card}-{gap}"
    root.mkdir()
    (root / ".flea-test-sandbox").write_text("private output card inputs\n")
    _, env = tui_pty.fixture(root)
    env.pop("FLEA_TUI_INPUT_TIMEOUT_MS")
    env["FLEA_I18N"] = str(Path(__file__).resolve().parents[1] / "i18n")
    work = root / "subject"
    work.mkdir()
    if card in ("Print", "Printer-picker"):
        name = "report.pdf"
        (work / name).write_bytes(pdf.document([[(16, 40, 50, "Private print fixture")]],
                                              "Private print fixture", "", 6000))
        private_printer(root, env)
    else:
        name = "a.png"
        image = work / name
        subprocess.run(["convert", "-size", "40x40", "xc:red", str(image)], check=True)
        if card == "Combine":
            (work / "b.png").write_bytes(image.read_bytes())

    before = records(work)
    with tui_pty.Session(binary, root, work, env) as term:
        wait_for(term, name)
        open_card(term, card)
        if gap:
            term.send(b"\x1b")
            time.sleep(gap / 1000)
            term.send(b"\r")
        else:
            term.send(b"\x1b\r")
        rows = read_for(term, 0.9)
        (root / "screen.txt").write_text("\n".join(rows) + "\n")
        card_open = any("Cancel" in row for row in rows)
        picker_open = any("SparePrinter" in row for row in rows)
        unchanged = before == records(work) and not (root / "home/print-submission").exists()
        open_as_before = card_open and (card != "Printer-picker" or picker_open)
        print(f"{card} {gap:2d} ms  still open={open_as_before}  output unchanged={unchanged}", flush=True)
        if picker_open:
            term.send(b"\x1b")
            term.wait(lambda rows: not any("SparePrinter" in row for row in rows))
        if card_open:
            term.send(b"\x1b")
            term.wait(lambda rows: not any("Cancel" in row for row in rows))
        term.send(b"q")
        term.finish()
        return open_as_before and unchanged


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    tui_pty.LINES = 45
    with tempfile.TemporaryDirectory(prefix="flea-confirm-") as temporary:
        top = Path(temporary)
        (top / ".flea-test-sandbox").write_text("private output card matrix\n")
        results = [run(binary, top, card, gap) for card in ("Convert", "Print", "Combine", "Printer-picker")
                   for gap in (0, 5, 60)]
        assert all(results), f"{sum(results)}/{len(results)} card checks held"


if __name__ == "__main__":
    main()
