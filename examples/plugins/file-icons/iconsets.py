"""Freedesktop icon themes: the eleven presets, their color folders, and their folder and MIME icon files."""
from collections import deque
import configparser
import os
from pathlib import Path, PurePosixPath
import re
import stat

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
DIRECTORY = "inode/directory"
AUTO_ICONS = {
    DIRECTORY: "folder",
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
    "papercraft": _set(("Papercraft", "Papercraft-Dark", "Papercraft-Light")),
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

# Folder icon names a theme's Places folders carry, and each accent's own colored folder words, best first.
FOLDER_STEMS = ("folder", "inode-directory")
FOLDER_WORDS = {
    "blue": ("blue",),
    "cyan": ("cyan",),
    "teal": ("teal", "darkcyan"),
    "green": ("green",),
    "yellow": ("yellow",),
    "orange": ("orange", "deeporange"),
    "red": ("red",),
    "pink": ("pink", "magenta"),
    "purple": ("violet", "purple"),
    "nord": ("nordic", "nord"),
    "grey": ("grey", "gray"),
    "brown": ("brown", "palebrown"),
}
PLACE_STEMS = frozenset(FOLDER_STEMS) | {f"folder-{w}" for words in FOLDER_WORDS.values() for w in words}
MAJORS = ("text", "image", "audio", "video", "font", "model", "application")
MIME_KEY_RE = re.compile(r"^[a-z0-9!#$&^_.+-]+/(?:\*|[a-z0-9!#$&^_.+-]+)$")
ICON_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$")
MAX_THEME_NAME = 128
MAX_THEMES = 8
MAX_SCANNED = 50000
# Entries read from one icon root when listing installed themes, and the bytes read from one index.theme.
MAX_ROOT_ENTRIES = 4096
MAX_INDEX_BYTES = 256 * 1024
# Nix and Guix profiles link every theme file into their read-only store, outside the profile's own icons folder.
STORES = ("/nix/store", "/gnu/store")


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


def _listed(folder, limit):
    """Up to limit entries of a folder, sorted by name; an unreadable folder has none."""
    found = []
    try:
        with os.scandir(folder) as entries:
            for entry in entries:
                if len(found) >= limit:
                    break
                found.append(entry)
    except OSError:
        return []
    return sorted(found, key=lambda e: e.name)


def installed(roots):
    """Lowercased theme name to its directories in root order, for themes that carry an index.theme."""
    themes = {}
    for root in roots:
        for entry in _listed(root, MAX_ROOT_ENTRIES):
            try:
                if entry.is_dir() and (Path(entry.path) / "index.theme").is_file():
                    themes.setdefault(entry.name.lower(), []).append(Path(entry.path))
            except OSError:
                continue
    return themes


def _read_index(path):
    """A regular index.theme of at most MAX_INDEX_BYTES as text; None for anything else. Never blocks on open."""
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError:
        return None
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_INDEX_BYTES:
            return None
        raw = os.read(fd, MAX_INDEX_BYTES + 1)
        return raw.decode("utf-8") if len(raw) <= MAX_INDEX_BYTES else None
    except (OSError, UnicodeDecodeError):
        return None
    finally:
        os.close(fd)


def _index(dirs):
    for folder in dirs:
        text = _read_index(folder / "index.theme")
        if text is None:
            continue
        parser = configparser.ConfigParser(interpolation=None, strict=False)
        try:
            parser.read_string(text)
        except configparser.Error:
            continue
        return parser
    return configparser.ConfigParser(interpolation=None, strict=False)


def _relative(name):
    """True for a theme subfolder name that stays inside its theme: no absolute path and no '..'."""
    path = PurePosixPath(name)
    return not path.is_absolute() and ".." not in path.parts and "\0" not in name


def _context_dirs(parser, context):
    """The theme's folders of one Context, scalable first, then larger sizes, unscaled before scaled."""
    names = parser.get("Icon Theme", "Directories", fallback="").split(",")
    names += parser.get("Icon Theme", "ScaledDirectories", fallback="").split(",")
    ranked = []
    for name in dict.fromkeys(n.strip() for n in names if n.strip()):
        if not _relative(name) or not parser.has_section(name):
            continue
        if parser.get(name, "Context", fallback="").lower() != context:
            continue
        try:
            size = int(parser.get(name, "Size", fallback="0"))
            scale = int(parser.get(name, "Scale", fallback="1"))
        except ValueError:
            continue
        scalable = parser.get(name, "Type", fallback="").lower() == "scalable"
        ranked.append(((scale != 1, not scalable, -size), name))
    return [name for _, name in sorted(ranked)]


def allowed_roots(roots, themes):
    """The real folders icon files may live in: each icon root and installed theme, resolved, and a store they use.

    A theme folder linked into an icon root counts, since it holds its own index.theme; nothing else outside does.
    """
    allowed = set()
    for folder in list(roots) + [path for paths in themes.values() for path in paths]:
        real = os.path.realpath(folder)
        allowed.update((str(folder), real))
        allowed.update(store for store in STORES if real.startswith(store + "/"))
    return tuple(sorted(allowed))


def _inside(path, allowed):
    return any(path.startswith(root.rstrip("/") + "/") for root in allowed)


def _icon_file(entry, folder_inside, allowed):
    """True for an entry that is a regular file under the allowed roots; links are resolved first."""
    try:
        if not entry.is_symlink():
            return folder_inside and entry.is_file(follow_symlinks=False)
        real = os.path.realpath(entry.path)
        return _inside(real, allowed) and stat.S_ISREG(os.stat(real).st_mode)
    except OSError:
        return False


def _scan(icons, theme, bases, folder, allowed, room, wanted=None):
    """Adds one theme folder's icon files to icons, reading at most room entries; returns the entries read.

    wanted, when given, keeps only those icon names, as a Places folder does for its folder icons.
    """
    read = 0
    for base in bases:
        if read >= room:
            break
        path = base / folder
        inside = _inside(os.path.realpath(path), allowed)
        entries = _listed(path, room - read)
        read += len(entries)
        for entry in entries:
            stem, dot, ext = entry.name.rpartition(".")
            if not dot or ext not in ("svg", "png") or not ICON_NAME_RE.fullmatch(stem):
                continue
            if wanted is not None and stem not in wanted:
                continue
            if stem in icons and not (ext == "svg" and icons[stem][1] == "png" and icons[stem][2] == (theme, folder)):
                continue
            if _icon_file(entry, inside, allowed):
                icons[stem] = (entry.path, ext, (theme, folder))
    return read


def theme_icons(name, themes, roots=()):
    """Icon name to file over the theme and the themes it inherits, first found winning; SVG beats PNG in a folder.

    MimeTypes folders give the file icons; Places folders give only folder icons, read until one is found.
    """
    allowed = allowed_roots(roots or icon_roots(), themes)
    icons, queue, seen, visited, scanned = {}, deque([name.lower()]), {name.lower()}, 0, 0
    while queue and visited < MAX_THEMES and scanned < MAX_SCANNED:
        theme = queue.popleft()
        if theme not in themes:
            continue
        visited += 1
        parser = _index(themes[theme])
        for folder in _context_dirs(parser, "mimetypes"):
            scanned += _scan(icons, theme, themes[theme], folder, allowed, MAX_SCANNED - scanned)
        for folder in _context_dirs(parser, "places"):
            if scanned >= MAX_SCANNED or any(stem in icons for stem in FOLDER_STEMS):
                break
            scanned += _scan(icons, theme, themes[theme], folder, allowed, MAX_SCANNED - scanned, PLACE_STEMS)
        for parent in parser.get("Icon Theme", "Inherits", fallback="").split(","):
            parent = parent.strip().lower()
            if parent and parent not in seen:
                seen.add(parent)
                queue.append(parent)
    return {stem: path for stem, (path, _, _) in icons.items()}


def colored_folder(icons, color):
    """The set's own folder icon in the accent's color, such as Papirus folder-red, when it ships one."""
    for word in FOLDER_WORDS.get(color, ()):
        if f"folder-{word}" in icons:
            return icons[f"folder-{word}"]
    return None


def mime_of(icon):
    """Sample: "text-x-python" is text/x-python and "image-x-generic" is image/*."""
    if icon.endswith("-symbolic"):
        return None
    for major in MAJORS:
        if icon.startswith(major + "-"):
            minor = icon[len(major) + 1:].lower()
            mime = f"{major}/*" if minor == "x-generic" else f"{major}/{minor}"
            return mime if len(mime) <= 128 and MIME_KEY_RE.fullmatch(mime) else None
    return None


def ranked_mimes(icons):
    """MIME to (icon name, file) in answer order: the folder, wildcards, the generic names, then text before media
    before application. The folder comes first, so a full answer never crowds it out."""
    mapped = {}
    folder = next((stem for stem in FOLDER_STEMS if stem in icons), None)
    if folder:
        mapped[DIRECTORY] = (folder, icons[folder])
    for stem, path in icons.items():
        mime = mime_of(stem)
        if mime and mime not in mapped:
            mapped[mime] = (stem, path)
    for mime, stem in AUTO_ICONS.items():
        if mime not in mapped and stem in icons:
            mapped[mime] = (stem, icons[stem])

    def rank(mime):
        if mime == DIRECTORY:
            return (False, False, False, -1, mime)
        major = mime.split("/", 1)[0]
        return (True, not mime.endswith("/*"), mime not in AUTO_ICONS, MAJORS.index(major), mime)

    return [(mime, *mapped[mime]) for mime in sorted(mapped, key=rank)]


def _ini_value(path, section, key):
    parser = configparser.ConfigParser(interpolation=None, strict=False)
    text = _read_index(path)
    try:
        parser.read_string(text or "")
    except configparser.Error:
        return None
    return parser.get(section, key, fallback="").strip().strip('"') or None


def theme_name(raw):
    """A theme folder name as typed or configured, trimmed; None for one that could leave the icon roots.

    Spaces are allowed, as some installed themes use them; a slash, backslash, '..', NUL or control character,
    or more than MAX_THEME_NAME characters, is refused.
    """
    name = raw.strip() if isinstance(raw, str) else ""
    if not name or len(name) > MAX_THEME_NAME or name in (".", "..") or ".." in name:
        return None
    if any(ch in "/\\" or ord(ch) < 32 or ord(ch) == 127 for ch in name):
        return None
    return name


def desktop_icon_theme():
    """The desktop's icon theme name exactly as Flea's own lookup orders it, ending at hicolor.

    QS_ICON_THEME, Omarchy's state theme, GTK 3, then GTK 4 and KDE only without Omarchy's state folder. The first
    value that is not blank wins, as in Flea; a name that could leave the icon roots answers hicolor, which Flea
    would fall back to.
    """
    home = Path.home()
    raw_config = os.environ.get("XDG_CONFIG_HOME", "")
    config = Path(raw_config) if raw_config and Path(raw_config).is_absolute() else home / ".config"
    state = home / ".local/state/omarchy"
    found = [os.environ.get("QS_ICON_THEME", ""), _read_index(state / "current/theme/icons.theme") or ""]
    found.append(_ini_value(config / "gtk-3.0/settings.ini", "Settings", "gtk-icon-theme-name") or "")
    if not state.is_dir():
        for path, section, key in ((config / "gtk-4.0/settings.ini", "Settings", "gtk-icon-theme-name"),
                                   (config / "kdeglobals", "Icons", "Theme")):
            found.append(theme_name(_ini_value(path, section, key) or "") or "")
    raw = next((value for value in found if value.strip()), "")
    return theme_name(raw) or "hicolor"


def custom_candidates(raw, variant):
    """Folder names to try for a typed custom theme: its variant folder first, then the theme itself."""
    name = theme_name(raw)
    if name is None:
        return []
    found = {"dark": [f"{name}-Dark", f"{name}-dark"], "light": [f"{name}-Light", f"{name}-light"]}.get(variant, [])
    return [(n, False) for n in dict.fromkeys(found + [name])]
