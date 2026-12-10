#!/usr/bin/env python3
"""Drive Flea through AT-SPI on a private X11 display and accessibility bus."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

ACCESSIBLE = "org.a11y.atspi.Accessible"
REGISTRY = ("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root")


def call(node, method, *values):
    return subprocess.run(
        ["gdbus", "call", "--address", os.environ["AT_SPI_BUS_ADDRESS"], "--timeout", "2",
         "--dest", node[0], "--object-path", node[1], "--method", method, *values],
        check=True, text=True, capture_output=True,
    ).stdout.strip()


def children(node):
    return re.findall(r"\('([^']+)', (?:objectpath )?'([^']+)'\)",
                      call(node, f"{ACCESSIBLE}.GetChildren"))


def property_of(node, name):
    return call(node, "org.freedesktop.DBus.Properties.Get", ACCESSIBLE, name)


def named(parent, name):
    for child in children(parent):
        if property_of(child, "Name") == f"(<{name!r}>,)":
            return child
        found = named(child, name)
        if found:
            return found
    return None


def wait_for(process, label, check):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise AssertionError(f"Flea exited with {process.returncode} while waiting for {label}")
        try:
            result = check()
            if result:
                return result
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            # Navigation can replace an accessible object between GetChildren and Get.
            pass
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {label}")


def click(node):
    if call(node, "org.a11y.atspi.Action.DoAction", "0") != "(true,)":
        raise RuntimeError(f"AT-SPI refused Click on {node}")


def drive(process, backend, env):
    def read(function):
        return subprocess.check_output(
            [backend, "ipc", "--pid", str(process.pid), "call", "flea", function],
            env=env, text=True, timeout=2, stderr=subprocess.DEVNULL,
        ).strip()

    def node(label):
        return wait_for(process, label, lambda: named(REGISTRY, label))

    def child(parent, label):
        def find():
            root = named(REGISTRY, parent)
            return named(root, label) if root else None
        return wait_for(process, label, find)

    node("area-proof.txt")
    if read("sortMark") != "name:asc":
        raise RuntimeError("Expected the listing to start sorted by name ascending")
    size = child("Column headings", "Size")
    click(size)
    wait_for(process, "size:asc", lambda: read("sortMark") == "size:asc")
    wait_for(process, "ascending size sort description",
             lambda: property_of(size, "Description") == "(<'Sorted ascending'>,)")

    click(node("child"))
    node("child-proof.txt")
    click(child("Path", "area"))
    node("area-proof.txt")

    window = subprocess.check_output(
        ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
        text=True,
    ).strip().splitlines()[0]
    subprocess.run(["xdotool", "windowfocus", window], check=True)
    subprocess.run(["xdotool", "key", "Tab"], check=True)
    wait_for(process, "rail keyboard focus", lambda: read("focusView") == "rail")
    home = child("Places", "Home")
    click(home)
    node("home-proof.txt")
    print("PASS GPUI AT-SPI: List, Header, Path, Rail clicks and rail keyboard focus")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend", type=Path)
    parser.add_argument("gui", type=Path)
    args = parser.parse_args()
    backend, gui = args.backend.resolve(strict=True), args.gui.resolve(strict=True)
    if not all(os.environ.get(key) for key in
               ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS")):
        raise RuntimeError("A private X11 display, session bus and accessibility bus are required")
    if children(REGISTRY):
        raise RuntimeError("The accessibility bus must be private and empty")

    with tempfile.TemporaryDirectory(prefix="flea-atspi-") as temporary:
        root = Path(temporary)
        (root / ".flea-test").touch()
        home = root / "home"
        area = home / "area"
        folder = area / "child"
        folder.mkdir(parents=True)
        for directory in (home, area, folder):
            name = "home" if directory == home else directory.name
            (directory / f"{name}-proof.txt").touch()
        env = dict(os.environ, HOME=str(home), LC_ALL="C.UTF-8", LANGUAGE="",
                   FLEA_BIN=str(backend))
        for folder_name in ("CACHE", "CONFIG", "DATA", "STATE", "RUNTIME"):
            path = root / folder_name.lower()
            path.mkdir(mode=0o700)
            key = f"XDG_{folder_name}_HOME" if folder_name != "RUNTIME" else "XDG_RUNTIME_DIR"
            env[key] = str(path)
        state = {"view": "list", "keys": "default", "places": {"rail": "shown", "showHome": True}}
        subprocess.run([backend, "--ui-state", json.dumps(state)], env=env, check=True,
                       stdout=subprocess.DEVNULL)
        process = subprocess.Popen([gui, area], env=env)
        try:
            drive(process, backend, env)
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


if __name__ == "__main__":
    main()
