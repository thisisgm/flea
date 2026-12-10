#!/usr/bin/env python3
"""Drive Flea through AT-SPI on a private X11 display and accessibility bus."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

ACCESSIBLE = "org.a11y.atspi.Accessible"
REGISTRY = ("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root")
LIST, LIST_ITEM, MENU_ITEM, BUTTON = 31, 32, 35, 43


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


def has_role(node, role):
    return call(node, f"{ACCESSIBLE}.GetRole") == f"(uint32 {role},)"


def named(parent, name, role=None):
    for child in children(parent):
        if property_of(child, "Name") == f"(<{name!r}>,)" and (
            role is None or has_role(child, role)
        ):
            return child
        found = named(child, name, role)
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
        return read_ipc(process, backend, env, function)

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

    send_keys(process, "Tab")
    wait_for(process, "rail keyboard focus", lambda: read("focusView") == "rail")
    home = child("Places", "Home")
    click(home)
    node("home-proof.txt")
    print("PASS GPUI AT-SPI: List, Header, Path, Rail clicks and rail keyboard focus")


def x11_window(process):
    return subprocess.check_output(
        ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
        text=True,
    ).strip().splitlines()[0]


def send_keys(process, *keys):
    subprocess.run(["xdotool", "windowfocus", x11_window(process)], check=True)
    subprocess.run(["xdotool", "key", *keys], check=True)


def read_ipc(process, backend, env, function):
    return subprocess.check_output(
        [backend, "ipc", "--pid", str(process.pid), "call", "flea", function],
        env=env, text=True, timeout=2, stderr=subprocess.DEVNULL,
    ).strip()


def extents(node):
    result = call(node, "org.a11y.atspi.Component.GetExtents", "0")
    match = re.fullmatch(r"\(\((-?\d+), (-?\d+), (\d+), (\d+)\),\)", result)
    if not match:
        raise RuntimeError(f"Invalid accessible bounds {result}")
    return tuple(map(int, match.groups()))


def drive_viewport(process, backend, env, view):
    label = {"grid": "Grid", "columns": "Columns"}[view]

    def listing():
        root = named(REGISTRY, label, LIST)
        if root and named(root, "child") and read_ipc(process, backend, env, "drawnCount") == "100000":
            return root
        return None

    parent = wait_for(process, f"{label} with 100000 rows", listing)
    limit = 40
    if view == "grid":
        subprocess.run(["xdotool", "windowsize", "--sync", x11_window(process), "760", "500"],
                       check=True, timeout=5)
        wait_for(process, "resized Grid accessibility viewport", lambda: extents(parent)[3] <= 500)
        limit = 16
    nodes = children(parent)
    item_names = [property_of(node, "Name") for node in nodes]
    count = len(nodes)
    if not 2 <= count <= limit or "(<'z-99997.txt'>,)" in item_names:
        raise RuntimeError(f"{label} exposed {count} items or included an offscreen item")
    if len(set(item_names)) != count:
        raise RuntimeError(f"{label} exposed duplicate names")
    left, top, width, height = extents(parent)
    for node in nodes:
        x, y, w, h = extents(node)
        if (not has_role(node, LIST_ITEM) or w <= 0 or h <= 0
                or x < left or y < top or x + w > left + width or y + h > top + height):
            raise RuntimeError(f"{label} exposed an offscreen or invalid row {node}: {(x, y, w, h)}")
    print(f"PASS {label}: {count} bounded viewport items from 100000 rows", flush=True)

    path_bar = wait_for(process, "Path bar", lambda: named(REGISTRY, "Path"))
    click(named(parent, "child"))
    if view == "columns":
        def active_child():
            active = named(REGISTRY, label, LIST)
            return active and named(active, "child-proof.txt")

        wait_for(process, "accessible active-column click", active_child)
        click(named(path_bar, "area"))
        wait_for(process, "Columns after breadcrumb", listing)
        subfolder = wait_for(process, "visible child-column row", lambda: named(REGISTRY, "subfolder"))
        click(subfolder)
        wait_for(process, "accessible child-column click", lambda: named(REGISTRY, "subfolder-proof.txt"))
        print("PASS Columns active and peek tracks", flush=True)
        return

    wait_for(process, "Grid Click", lambda: named(REGISTRY, "child-proof.txt"))
    click(named(path_bar, "area"))
    wait_for(process, "Grid after breadcrumb", listing)
    send_keys(process, "Home", "Menu")
    wait_for(process, "open context menu",
             lambda: read_ipc(process, backend, env, "contextMenuVisible") == "true")
    item = wait_for(process, "Open context-menu item", lambda: named(REGISTRY, "Open", MENU_ITEM))
    click(item)
    wait_for(process, "context-menu Click", lambda: named(REGISTRY, "child-proof.txt"))
    print("PASS Grid Click and context-menu Open Click", flush=True)


def drive_quick_look(process):
    wait_for(process, "selected document", lambda: named(REGISTRY, "area-proof.txt"))
    send_keys(process, "space")
    close = wait_for(process, "Quick Look Close button", lambda: named(REGISTRY, "Close", BUTTON))
    click(close)
    wait_for(process, "Quick Look closed", lambda: not named(REGISTRY, "Close"))
    print("PASS Quick Look Close Click", flush=True)


@contextmanager
def launch(backend, gui, area, env, view, *arguments):
    if children(REGISTRY):
        raise RuntimeError("The accessibility bus must be private and empty")
    state = {"view": view, "keys": "default", "places": {"rail": "shown", "showHome": True}}
    subprocess.run([backend, "--ui-state", json.dumps(state)], env=env, check=True,
                   stdout=subprocess.DEVNULL)
    process = subprocess.Popen([gui, area, *arguments], env=env)
    try:
        yield process
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend", type=Path)
    parser.add_argument("gui", type=Path)
    parser.add_argument("--viewport", action="store_true")
    args = parser.parse_args()
    backend, gui = args.backend.resolve(strict=True), args.gui.resolve(strict=True)
    if not all(os.environ.get(key) for key in
               ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS")):
        raise RuntimeError("A private X11 display, session bus and accessibility bus are required")
    with tempfile.TemporaryDirectory(prefix="flea-atspi-") as temporary:
        root = Path(temporary)
        (root / ".flea-test").touch()
        home = root / "home"
        area = home / "area"
        folder = area / "child"
        folder.mkdir(parents=True)
        for directory in (home, area, folder):
            name = "home" if directory == home else directory.name
            (directory / f"{name}-proof.txt").write_text("Flea accessibility proof\n", encoding="ascii")
        env = dict(os.environ, HOME=str(home), LC_ALL="C.UTF-8", LANGUAGE="",
                   FLEA_BIN=str(backend))
        for folder_name in ("CACHE", "CONFIG", "DATA", "STATE", "RUNTIME"):
            path = root / folder_name.lower()
            path.mkdir(mode=0o700)
            key = f"XDG_{folder_name}_HOME" if folder_name != "RUNTIME" else "XDG_RUNTIME_DIR"
            env[key] = str(path)
        if args.viewport:
            subfolder = folder / "subfolder"
            subfolder.mkdir()
            (subfolder / "subfolder-proof.txt").touch()
            for index in range(99998):
                (area / f"z-{index:05}.txt").touch()
            for view in ("grid", "columns"):
                with launch(backend, gui, area, env, view, "--select", area / "child") as process:
                    drive_viewport(process, backend, env, view)
            with launch(backend, gui, area, env, "list", "--select", area / "area-proof.txt") as process:
                drive_quick_look(process)
        else:
            with launch(backend, gui, area, env, "list") as process:
                drive(process, backend, env)


if __name__ == "__main__":
    main()
