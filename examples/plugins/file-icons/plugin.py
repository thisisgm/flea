#!/usr/bin/env python3
"""File-icons plugin: MIME icons from one of ten Linux icon sets, in its own or a recolored accent."""
import configparser
import json
import os
from pathlib import Path
import re
import sys

# The plugin folder stays exactly as installed: no bytecode cache beside the sources.
sys.dont_write_bytecode = True
import iconsets  # noqa: E402
import tint  # noqa: E402

PRESETS = ("auto", "desktop-apps") + tuple(iconsets.PRESETS)
MAX_ENTRIES = 1024
MAX_MIME_BYTES = 128
MAX_ICON_BYTES = 1024
MAX_MESSAGE_BYTES = 65536
MIME_KEY_RE = re.compile(r"^[a-z0-9!#$&^_.+-]+/(?:\*|[a-z0-9!#$&^_.+-]+)$")
RESPONSE_ENVELOPE_BYTES = len(b'{"op":"file-icons","icons":{}}\n')


class Budget:
    """The answer's icons, kept within 1,024 entries and one 64 KiB line."""

    def __init__(self):
        self.mapped = {}
        self.used = RESPONSE_ENVELOPE_BYTES

    def full(self):
        return len(self.mapped) >= MAX_ENTRIES

    def fits(self, mime, icon):
        pair = len(json.dumps(mime, separators=(",", ":")).encode("utf-8")) + 1 + len(
            json.dumps(icon, separators=(",", ":")).encode("utf-8")
        ) + (1 if self.mapped else 0)
        return not self.full() and self.used + pair <= MAX_MESSAGE_BYTES, pair

    def add(self, mime, icon):
        """False once the line is full; a key already mapped or invalid is skipped."""
        if mime in self.mapped or len(mime) > MAX_MIME_BYTES or not MIME_KEY_RE.fullmatch(mime) or not valid_icon(icon):
            return not self.full()
        ok, pair = self.fits(mime, icon)
        if ok:
            self.mapped[mime] = icon
            self.used += pair
        return ok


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


# Sample .desktop entry: "[Desktop Entry]\nIcon=org.inkscape.Inkscape\nHidden=false"
def desktop_icon_index(data_dirs):
    icons = {}
    seen_ids = set()
    for base in data_dirs:
        apps = base / "applications"
        if not apps.is_dir():
            continue
        for entry in sorted(apps.glob("*.desktop")):
            if entry.name in seen_ids:
                continue
            seen_ids.add(entry.name)
            parser = configparser.ConfigParser(interpolation=None, strict=False)
            try:
                parser.read(entry, encoding="utf-8")
            except (OSError, configparser.Error, UnicodeDecodeError):
                continue
            hidden = parser.get("Desktop Entry", "Hidden", fallback="").strip().lower()
            if hidden == "true":
                continue
            icon = parser.get("Desktop Entry", "Icon", fallback="").strip()
            if valid_icon(icon):
                icons[entry.name] = icon
    return icons


# Sample mimeapps.list entry under [Default Applications]: "image/svg+xml=org.inkscape.Inkscape.desktop;"
def desktop_mime_icons(budget):
    config_home, data_dirs = xdg_dirs()
    desktop_icons = desktop_icon_index(data_dirs)
    candidates = [config_home / "mimeapps.list"] + [
        base / "applications/mimeapps.list" for base in data_dirs
    ]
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
            if mime in budget.mapped or len(mime) > MAX_MIME_BYTES or not MIME_KEY_RE.fullmatch(mime):
                continue
            icon = next(
                (desktop_icons[d.strip()] for d in desktop_list.split(";") if d.strip() in desktop_icons),
                None,
            )
            if icon and not budget.add(mime, icon):
                return False
    return True


def set_icons(preset, color, variant):
    """(mime, icon or file, recolor source) in answer order; Icon Naming Spec names when no theme is installed."""
    if preset == "auto":
        name = iconsets.desktop_icon_theme() if color != "default" else None
        tries = [(name, False)] if name else []
    else:
        tries = iconsets.candidates(preset, color, variant)
    roots = iconsets.icon_roots() if tries else []
    themes = iconsets.installed(roots)
    for name, native in tries:
        if name.lower() in themes:
            ranked = iconsets.ranked_mimes(iconsets.theme_icons(name, themes, roots))
            if ranked:
                return [(mime, path, None if native or color == "default" else stem) for mime, stem, path in ranked]
    return [(mime, icon, None) for mime, icon in iconsets.AUTO_ICONS.items()]


def file_icons(settings):
    preset, color, variant, use_desktop = settings
    budget = Budget()
    if use_desktop or preset == "desktop-apps":
        if not desktop_mime_icons(budget) or preset == "desktop-apps":
            return budget.mapped
    entries = set_icons(preset, color, variant)
    with tint.Cache(f"{preset}-{color}-{variant}") as cache:
        # The cache folder is opened only when some icon needs recoloring.
        ready = any(stem for _, _, stem in entries) and cache.prepare()
        for mime, icon, stem in entries:
            if mime in budget.mapped:
                continue
            if stem and ready and icon.endswith(".svg"):
                icon = str(cache.write(icon, stem, iconsets.COLORS[color]) or icon)
            if not budget.add(mime, icon):
                break
        if ready:
            cache.trim()
    return budget.mapped


def read_settings(settings):
    """Sample: {"preset":"tela","color":"purple","variant":"dark","useDesktopApps":false}; unknown values fall back."""
    settings = settings if isinstance(settings, dict) else {}
    preset = settings.get("preset")
    color = settings.get("color")
    variant = settings.get("variant")
    return (
        preset if preset in PRESETS else "auto",
        color if color in iconsets.COLORS else "default",
        variant if variant in iconsets.VARIANTS else "auto",
        bool(settings.get("useDesktopApps", False)),
    )


# Sample NDJSON request: {"op":"file-icons"}
def main():
    settings = read_settings({})
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            message = None
        if not isinstance(message, dict):
            print(json.dumps({"op": "error", "message": "Invalid JSON."}, separators=(",", ":")), flush=True)
            continue
        operation = message.get("op")
        if operation == "cancel":
            break
        if operation == "hello":
            settings = read_settings(message.get("settings") or {})
            answer = {"op": "ready", "protocolVersion": 1}
        elif operation == "settings":
            settings = read_settings(message.get("settings") or {})
            answer = {"op": "done"}
        elif operation == "file-icons":
            answer = {"op": "file-icons", "icons": file_icons(settings)}
        else:
            answer = {"op": "error", "message": f"Unsupported operation: {operation}"}
        print(json.dumps(answer, separators=(",", ":")), flush=True)


if __name__ == "__main__":
    main()
