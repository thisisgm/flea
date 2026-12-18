"""Freedesktop icon themes: the ten presets, their color folders and their MIME icon files."""
import configparser
import os
from pathlib import Path
import re

# The accent palette the manifest offers; each set maps it to its own folder names where it ships them.
COLORS = {
    "blue": "#3584e4",
    "cyan": "#00a5c8",
    "teal": "#2190a4",
    "green": "#3a944a",
    "yellow": "#c88800",
    "orange": "#ed5b00",
    "red": "#e62d42",
    "pink": "#d56199",
    "purple": "#9141ac",
    "nord": "#5e81ac",
    "grey": "#6f8396",
    "brown": "#986a44",
}
VARIANTS = ("auto", "dark", "light")

# Icon Naming Spec names Flea draws from the desktop theme when no set is chosen or installed.
AUTO_ICONS = {
    "audio/*": "audio-x-generic",
    "font/*": "font-x-generic",
    "image/*": "image-x-generic",
    "text/*": "text-x-generic",
    "video/*": "video-x-generic",
    "text/html": "text-html",
    "application/pdf": "application-pdf",
    "application/x-executable": "application-x-executable",
    "application/x-shellscript": "text-x-script",
    "application/zip": "package-x-generic",
    "application/x-tar": "package-x-generic",
    "application/gzip": "package-x-generic",
    "application/x-7z-compressed": "package-x-generic",
    "application/vnd.oasis.opendocument.text": "x-office-document",
    "application/vnd.oasis.opendocument.spreadsheet": "x-office-spreadsheet",
    "application/vnd.oasis.opendocument.presentation": "x-office-presentation",
    "text/calendar": "x-office-calendar",
    "text/vcard": "x-office-address-book",
}


def _set(names, colored=None, colors=None, fixed=None):
    return {"names": names, "colored": colored, "colors": colors or {}, "fixed": fixed or {}}


# names and colored are (auto, dark, light) directory names as upstream installs them; {c} is the set's own color word.
# A color mapped to "" is the set's default folders; fixed names a whole directory for one color.
PRESETS = {
    "papirus": _set(("Papirus", "Papirus-Dark", "Papirus-Light")),
    "tela": _set(
        ("Tela", "Tela-dark", "Tela-light"),
        ("Tela-{c}", "Tela-{c}-dark", "Tela-{c}-light"),
        {c: c for c in ("blue", "green", "yellow", "orange", "red", "pink", "purple", "grey", "brown", "nord")}
        | {"teal": "manjaro"},
    ),
    "colloid": _set(
        ("Colloid", "Colloid-Dark", "Colloid-Light"),
        ("Colloid-{c}", "Colloid-{c}-Dark", "Colloid-{c}-Light"),
        {"blue": ""} | {c: c.capitalize() for c in ("purple", "pink", "red", "orange", "yellow", "green", "teal", "grey", "nord")},
    ),
    "whitesur": _set(
        ("WhiteSur", "WhiteSur-dark", "WhiteSur-light"),
        ("WhiteSur-{c}", "WhiteSur-{c}-dark", "WhiteSur-{c}-light"),
        {"blue": ""} | {c: c for c in ("purple", "pink", "red", "orange", "yellow", "green", "grey", "nord")},
    ),
    "adwaita": _set(("Adwaita", "Adwaita", "Adwaita")),
    "breeze": _set(("breeze", "breeze-dark", "breeze")),
    "yaru": _set(
        ("Yaru", "Yaru-dark", "Yaru"),
        ("Yaru-{c}", "Yaru-{c}-dark", "Yaru-{c}"),
        {"orange": "", "blue": "blue", "purple": "purple", "pink": "magenta", "red": "red",
         "green": "sage", "teal": "viridian", "cyan": "prussiangreen", "brown": "bark"},
    ),
    "nordzy": _set(
        ("Nordzy", "Nordzy-dark", "Nordzy-light"),
        ("Nordzy-{c}", "Nordzy-{c}-dark", "Nordzy-{c}-light"),
        {"blue": "", "nord": "", "teal": "turquoise"}
        | {c: c for c in ("cyan", "green", "grey", "orange", "pink", "purple", "red", "yellow")},
    ),
    "kora": _set(("kora", "kora", "kora-light"), fixed={"grey": ("kora-pgrey",) * 3}),
    "gruvbox-plus": _set(("Gruvbox-Plus-Dark",) * 3),
}

MAJORS = ("text", "image", "audio", "video", "font", "model", "application")
MIME_KEY_RE = re.compile(r"^[a-z0-9!#$&^_.+-]+/(?:\*|[a-z0-9!#$&^_.+-]+)$")
ICON_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$")
MAX_THEMES = 8
MAX_SCANNED = 50000


def candidates(preset, color, variant):
    """Directory names to try in order, each paired with whether it already draws the color."""
    spec = PRESETS[preset]
    at = VARIANTS.index(variant)
    found = []
    if color in spec["fixed"]:
        found += [(spec["fixed"][color][at], True), (spec["fixed"][color][0], True)]
    elif color in spec["colors"] and spec["colors"][color]:
        word = spec["colors"][color]
        found += [(spec["colored"][at].format(c=word), True), (spec["colored"][0].format(c=word), True)]
    native = color == "default" or spec["colors"].get(color) == ""
    found += [(spec["names"][at], native), (spec["names"][0], native)]
    seen = set()
    return [(n, ok) for n, ok in found if not (n in seen or seen.add(n))]


def icon_roots():
    home = Path.home()
    data_home = Path(os.environ.get("XDG_DATA_HOME") or (home / ".local/share"))
    raw = os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"
    roots = [data_home / "icons", home / ".icons"] + [Path(p) / "icons" for p in raw.split(":") if p]
    unique = []
    for root in roots:
        if root.is_absolute() and root not in unique:
            unique.append(root)
    return unique


def installed(roots):
    """Lowercased theme name to its directories in root order, for themes that carry an index.theme."""
    themes = {}
    for root in roots:
        try:
            entries = sorted(os.scandir(root), key=lambda e: e.name)
        except OSError:
            continue
        for entry in entries:
            if entry.is_dir() and (Path(entry.path) / "index.theme").is_file():
                themes.setdefault(entry.name.lower(), []).append(Path(entry.path))
    return themes


def _index(dirs):
    parser = configparser.ConfigParser(interpolation=None, strict=False)
    for folder in dirs:
        try:
            if parser.read(folder / "index.theme", encoding="utf-8"):
                return parser
        except (OSError, configparser.Error, UnicodeDecodeError):
            continue
    return parser


def _mime_dirs(parser):
    """The theme's MimeTypes folders, scalable first, then larger sizes, unscaled before scaled."""
    names = parser.get("Icon Theme", "Directories", fallback="").split(",")
    names += parser.get("Icon Theme", "ScaledDirectories", fallback="").split(",")
    ranked = []
    for name in dict.fromkeys(n.strip() for n in names if n.strip()):
        if not parser.has_section(name) or parser.get(name, "Context", fallback="").lower() != "mimetypes":
            continue
        try:
            size = int(parser.get(name, "Size", fallback="0"))
            scale = int(parser.get(name, "Scale", fallback="1"))
        except ValueError:
            continue
        scalable = parser.get(name, "Type", fallback="").lower() == "scalable"
        ranked.append(((scale != 1, not scalable, -size), name))
    return [name for _, name in sorted(ranked)]


def theme_icons(name, themes):
    """Icon name to file over the theme and the themes it inherits, first found winning; SVG beats PNG in a folder."""
    icons, queue, seen, scanned = {}, [name.lower()], set(), 0
    while queue and len(seen) < MAX_THEMES:
        theme = queue.pop(0)
        if theme in seen or theme not in themes:
            continue
        seen.add(theme)
        parser = _index(themes[theme])
        for folder in _mime_dirs(parser):
            for base in themes[theme]:
                try:
                    entries = sorted(os.scandir(base / folder), key=lambda e: e.name)
                except OSError:
                    continue
                for entry in entries:
                    scanned += 1
                    if scanned > MAX_SCANNED:
                        return icons
                    stem, dot, ext = entry.name.rpartition(".")
                    if not dot or ext not in ("svg", "png") or not ICON_NAME_RE.match(stem):
                        continue
                    if stem not in icons or (ext == "svg" and icons[stem][1] == "png" and icons[stem][2] == (theme, folder)):
                        icons[stem] = (entry.path, ext, (theme, folder))
        inherits = parser.get("Icon Theme", "Inherits", fallback="")
        queue += [t.strip().lower() for t in inherits.split(",") if t.strip()]
    return {stem: path for stem, (path, _, _) in icons.items()}


def mime_of(icon):
    """Sample: "text-x-python" is text/x-python and "image-x-generic" is image/*."""
    if icon.endswith("-symbolic"):
        return None
    for major in MAJORS:
        if icon.startswith(major + "-"):
            minor = icon[len(major) + 1:].lower()
            mime = f"{major}/*" if minor == "x-generic" else f"{major}/{minor}"
            return mime if len(mime) <= 128 and MIME_KEY_RE.match(mime) else None
    return None


def ranked_mimes(icons):
    """MIME to (icon name, file) in answer order: wildcards, the generic names, then text before media before application."""
    mapped = {}
    for stem, path in icons.items():
        mime = mime_of(stem)
        if mime and mime not in mapped:
            mapped[mime] = (stem, path)
    for mime, stem in AUTO_ICONS.items():
        if mime not in mapped and stem in icons:
            mapped[mime] = (stem, icons[stem])

    def rank(mime):
        major = mime.split("/", 1)[0]
        return (not mime.endswith("/*"), mime not in AUTO_ICONS, MAJORS.index(major), mime)

    return [(mime, *mapped[mime]) for mime in sorted(mapped, key=rank)]


def gtk_icon_theme():
    """The desktop's configured icon theme name from GTK settings, or None."""
    home = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config"))
    for version in ("gtk-4.0", "gtk-3.0"):
        parser = configparser.ConfigParser(interpolation=None, strict=False)
        try:
            parser.read(home / version / "settings.ini", encoding="utf-8")
        except (OSError, configparser.Error, UnicodeDecodeError):
            continue
        name = parser.get("Settings", "gtk-icon-theme-name", fallback="").strip().strip('"')
        if name and ICON_NAME_RE.match(name):
            return name
    return None
