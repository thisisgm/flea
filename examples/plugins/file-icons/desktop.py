"""The desktop's own choices: its icon theme name, and each file type's default application icon.

Every settings, desktop entry and mimeapps.list file is read through a bounded, nonblocking descriptor, so a FIFO
or device in a file's place is skipped instead of stalling an answer.
"""
import configparser
import os
from pathlib import Path

import iconsets
from safeio import read_text

MAX_ICON_BYTES = 1024
MAX_MIME_BYTES = 128
# Flea reads GTK 4 and KDE settings up to 64 KiB; a larger file names no theme.
MAX_SETTINGS_BYTES = 65536
MAX_DESKTOP_BYTES = 65536
MAX_MIMEAPPS_BYTES = 256 * 1024


def valid_icon(icon):
    """An icon name or path Flea accepts: valid UTF-8, not empty, at most 1 KiB, and no control character."""
    try:
        size = len(icon.encode("utf-8"))
    except UnicodeEncodeError:
        return False
    return 0 < size <= MAX_ICON_BYTES and not iconsets.has_control(icon)


def lines(text):
    """The text's lines, split only at LF or CRLF, so a control such as U+0085 or U+001C stays inside its line."""
    return [line[:-1] if line.endswith("\r") else line for line in text.split("\n")]


def ini_first(text, section, key):
    """The first value of key in section, as Flea's own reader keeps it: '#' comments, first key wins.

    The value keeps every character but its edge spaces, so a control at either edge is seen and refused later.
    """
    current = None
    for line in lines(text):
        bare = line.strip()
        if len(bare) >= 2 and bare.startswith("[") and bare.endswith("]"):
            current = bare[1:-1]
            continue
        if bare.startswith("#") or "=" not in line:
            continue
        name, value = line.split("=", 1)
        if current == section and name.strip() == key:
            return value.strip(" ")
    return None


def _setting(path, section, key, limit):
    value = ini_first(read_text(path, limit) or "", section, key)
    return (value or "").strip('"')


def desktop_icon_theme():
    """The desktop's icon theme name exactly as Flea's own lookup orders it, ending at hicolor.

    QS_ICON_THEME, Omarchy's state theme, GTK 3, then GTK 4 and KDE only without Omarchy's state folder. The first
    value that is not blank wins, as in Flea; a name that could leave the icon roots, or with a control at an edge,
    answers hicolor, which Flea would fall back to. Values are checked untrimmed, only line ends removed.
    """
    home = Path.home()
    raw_config = os.environ.get("XDG_CONFIG_HOME", "")
    config = Path(raw_config) if raw_config and Path(raw_config).is_absolute() else home / ".config"
    state = home / ".local/state/omarchy"
    found = [os.environ.get("QS_ICON_THEME", "")]
    chosen = read_text(state / "current/theme/icons.theme", iconsets.MAX_INDEX_BYTES) or ""
    found.append("\n".join(lines(chosen)).strip("\n"))
    found.append(_setting(config / "gtk-3.0/settings.ini", "Settings", "gtk-icon-theme-name", iconsets.MAX_INDEX_BYTES))
    if not state.is_dir():
        for path, section, key in ((config / "gtk-4.0/settings.ini", "Settings", "gtk-icon-theme-name"),
                                   (config / "kdeglobals", "Icons", "Theme")):
            found.append(iconsets.theme_name(_setting(path, section, key, MAX_SETTINGS_BYTES)) or "")
    raw = next((value for value in found if value.strip()), "")
    return iconsets.theme_name(raw) or "hicolor"


def xdg_dirs():
    home = Path.home()
    config_home = Path(os.environ.get("XDG_CONFIG_HOME") or (home / ".config"))
    data_home = Path(os.environ.get("XDG_DATA_HOME") or (home / ".local/share"))
    raw_dirs = os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"
    data_dirs = [data_home] + [Path(p) for p in raw_dirs.split(":") if p]
    return config_home, data_dirs


def _parsed(path, limit, keep_case=False):
    """A ConfigParser over one regular file's checked bytes; None for a FIFO, a larger file or a bad file."""
    text = read_text(path, limit)
    if text is None:
        return None
    parser = configparser.ConfigParser(interpolation=None, strict=False)
    if keep_case:
        parser.optionxform = str
    try:
        parser.read_string(text)
    except configparser.Error:
        return None
    return parser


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
            parser = _parsed(entry, MAX_DESKTOP_BYTES)
            if parser is None:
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
        parser = _parsed(path, MAX_MIMEAPPS_BYTES, keep_case=True)
        if parser is None or not parser.has_section("Default Applications"):
            continue
        for mime, desktop_list in parser.items("Default Applications"):
            mime = mime.strip().lower()
            # A folder never wears the file manager's app icon; the icon set draws folders.
            if mime.startswith("inode/") or len(mime) > MAX_MIME_BYTES or not iconsets.MIME_KEY_RE.fullmatch(mime):
                continue
            icon = next(
                (desktop_icons[d.strip()] for d in desktop_list.split(";") if d.strip() in desktop_icons),
                None,
            )
            if icon:
                yield mime, icon
