#!/usr/bin/env python3
"""Example file-icons plugin mapping MIME types to icon names or paths."""
import configparser
import json
import os
from pathlib import Path
import re
import sys

SAMPLE_ICONS = {
    "image/svg+xml": "org.inkscape.Inkscape",
    "application/pdf": "org.gnome.Evince",
    "video/*": "vlc",
}
MAX_ENTRIES = 1024
MAX_MIME_BYTES = 128
MAX_ICON_BYTES = 1024
MIME_KEY_RE = re.compile(r"^[a-z0-9!#$&^_.+-]+/(?:\*|[a-z0-9!#$&^_.+-]+)$")


def xdg_dirs():
    home = Path.home()
    config_home = Path(os.environ.get("XDG_CONFIG_HOME") or (home / ".config"))
    data_home = Path(os.environ.get("XDG_DATA_HOME") or (home / ".local/share"))
    raw_dirs = os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"
    data_dirs = [data_home] + [Path(p) for p in raw_dirs.split(":") if p]
    return config_home, data_dirs


def valid_icon(icon):
    return (
        bool(icon)
        and len(icon.encode("utf-8")) <= MAX_ICON_BYTES
        and "\0" not in icon
        and not any(ord(ch) < 32 or ord(ch) == 127 for ch in icon)
    )


def desktop_icon_index(data_dirs):
    icons = {}
    for base in data_dirs:
        apps = base / "applications"
        if not apps.is_dir():
            continue
        for entry in sorted(apps.glob("*.desktop")):
            if entry.name in icons:
                continue
            parser = configparser.ConfigParser(interpolation=None, strict=False)
            try:
                parser.read(entry, encoding="utf-8")
            except (OSError, configparser.Error, UnicodeDecodeError):
                continue
            icon = parser.get("Desktop Entry", "Icon", fallback="").strip()
            if valid_icon(icon):
                icons[entry.name] = icon
    return icons


# Sample mimeapps.list entry under [Default Applications]: "image/svg+xml=org.inkscape.Inkscape.desktop;"
def desktop_mime_icons():
    config_home, data_dirs = xdg_dirs()
    desktop_icons = desktop_icon_index(data_dirs)
    candidates = [config_home / "mimeapps.list"] + [
        base / "applications/mimeapps.list" for base in data_dirs
    ]
    mapped = {}
    for path in candidates:
        if not path.is_file():
            continue
        parser = configparser.ConfigParser(interpolation=None, strict=False)
        parser.optionxform = str
        try:
            parser.read(path, encoding="utf-8")
        except (OSError, configparser.Error, UnicodeDecodeError):
            continue
        if not parser.has_section("Default Applications"):
            continue
        for mime, desktop_list in parser.items("Default Applications"):
            mime = mime.strip().lower()
            if (
                mime in mapped
                or len(mime) > MAX_MIME_BYTES
                or not MIME_KEY_RE.match(mime)
                or len(mapped) >= MAX_ENTRIES
            ):
                continue
            for desktop_id in desktop_list.split(";"):
                icon = desktop_icons.get(desktop_id.strip())
                if icon:
                    mapped[mime] = icon
                    break
    return mapped or dict(SAMPLE_ICONS)


# Sample NDJSON request: {"op":"file-icons"}
def main():
    use_desktop = False
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            print(json.dumps({"op": "error", "message": "Invalid JSON."}), flush=True)
            continue
        operation = message.get("op")
        if operation == "cancel":
            break
        if operation == "hello":
            settings = message.get("settings") or {}
            use_desktop = bool(settings.get("useDesktopApps", False))
            answer = {"op": "ready", "protocolVersion": 1}
        elif operation == "settings":
            settings = message.get("settings") or {}
            use_desktop = bool(settings.get("useDesktopApps", False))
            answer = {"op": "done"}
        elif operation == "file-icons":
            icons = desktop_mime_icons() if use_desktop else dict(SAMPLE_ICONS)
            answer = {"op": "file-icons", "icons": icons}
        else:
            answer = {"op": "error", "message": f"Unsupported operation: {operation}"}
        print(json.dumps(answer), flush=True)


if __name__ == "__main__":
    main()
