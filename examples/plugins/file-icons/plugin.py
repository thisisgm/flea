#!/usr/bin/env python3
"""Icons plugin: folder and MIME icons from an installed Linux icon set, in its own or a recolored accent."""
import configparser
import hashlib
import json
import os
from pathlib import Path
import re
import sys

# The plugin folder stays exactly as installed: no bytecode cache beside the sources.
sys.dont_write_bytecode = True
import iconsets  # noqa: E402
import papercraft  # noqa: E402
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
def default_apps():
    """(mime, icon name) of each type's default app, in mimeapps.list order; folders never take an app's icon."""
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
            # A folder never wears the file manager's app icon; the icon set draws folders.
            if mime.startswith("inode/") or len(mime) > MAX_MIME_BYTES or not MIME_KEY_RE.fullmatch(mime):
                continue
            icon = next(
                (desktop_icons[d.strip()] for d in desktop_list.split(";") if d.strip() in desktop_icons),
                None,
            )
            if icon:
                yield mime, icon


def desktop_mime_icons(budget):
    """Adds each type's default app icon; False once the answer is full."""
    for mime, icon in default_apps():
        if mime not in budget.mapped and not budget.add(mime, icon):
            return False
    return True


def tries(preset, color, variant):
    """Theme folders to try in order for a set, each with whether it already draws the accent."""
    if preset == "desktop-apps":
        return []
    if preset != "auto":
        return iconsets.candidates(preset, color, variant)
    if color == "default":
        return []
    name = iconsets.desktop_icon_theme()
    return [(name, False)] + ([("hicolor", False)] if name != "hicolor" else [])


def set_icons(order, color):
    """(mime, icon or file, recolor name, False) in answer order from the first installed folder; None when none is.

    The folder uses the set's own folder in the accent when it ships one, else its plain folder recolored.
    """
    roots = iconsets.icon_roots() if order else []
    themes = iconsets.installed(roots)
    for name, native in order:
        if name.lower() not in themes:
            continue
        icons = iconsets.theme_icons(name, themes, roots)
        ranked = iconsets.ranked_mimes(icons)
        if not ranked:
            continue
        recolor = not native and color != "default"
        own = iconsets.colored_folder(icons, color) if recolor else None
        return [(mime, own, None, False) if mime == iconsets.DIRECTORY and own
                else (mime, path, stem if recolor else None, False) for mime, stem, path in ranked]
    return None


def cache_slug(preset, color, variant, custom=""):
    """The cache folder name; a custom theme is named by a digest, so any typed name makes a valid slug."""
    if custom:
        preset = "custom-" + hashlib.sha256(custom.lower().encode("utf-8", "surrogateescape")).hexdigest()[:12]
    return f"{preset}-{color}-{variant}"


def file_icons(settings):
    """One answer. An installed custom theme overrides the set; a missing one leaves the set, then Automatic.

    Papercraft is its freedesktop theme when installed, else Omarchy's own Papercraft folders.
    """
    preset, color, variant, use_desktop, custom = settings
    entries = set_icons(iconsets.custom_candidates(custom, variant), color) if custom else None
    if entries is None:
        custom = ""
    budget = Budget()
    apps_only = preset == "desktop-apps" and entries is None
    if use_desktop or apps_only:
        if not desktop_mime_icons(budget) or apps_only:
            return budget.mapped
    if entries is None:
        entries = set_icons(tries(preset, color, variant), color)
    if entries is None and preset == papercraft.PRESET:
        entries = papercraft.entries(color, default_apps())
    if entries is None:
        entries = [(mime, icon, None, False) for mime, icon in iconsets.AUTO_ICONS.items()]
    colors = papercraft.palette(color, variant)
    key = papercraft.palette_key(colors)
    with tint.Cache(cache_slug(preset, color, variant, custom)) as cache:
        # The cache folder is opened only when some icon needs recoloring or filling in.
        ready = any(stem for _, _, stem, _ in entries) and cache.prepare()
        for mime, icon, stem, template in entries:
            if mime in budget.mapped:
                continue
            if template:
                # A template is never answered as it is: filled into the cache, or left out.
                made = cache.write(icon, stem, key, lambda text: papercraft.render(text, colors)) if ready else None
                if made is None:
                    continue
                icon = str(made)
            elif stem and ready and icon.endswith(".svg"):
                icon = str(cache.write(icon, stem, iconsets.COLORS[color]) or icon)
            if not budget.add(mime, icon):
                break
        if ready:
            cache.trim()
    return budget.mapped


def read_settings(settings):
    """Sample: {"preset":"tela","color":"purple","variant":"dark","useDesktopApps":false,"customTheme":"Qogir"}.

    Unknown values fall back; a custom theme name that could leave the icon roots is ignored.
    """
    settings = settings if isinstance(settings, dict) else {}
    preset = settings.get("preset")
    color = settings.get("color")
    variant = settings.get("variant")
    return (
        preset if preset in PRESETS else "auto",
        color if color in iconsets.COLORS else "default",
        variant if variant in iconsets.VARIANTS else "auto",
        bool(settings.get("useDesktopApps", False)),
        iconsets.theme_name(settings.get("customTheme")) or "",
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
