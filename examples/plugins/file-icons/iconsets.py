"""Freedesktop icon themes: the eleven presets, their color folders, and their folder and MIME icon files."""
from collections import deque
import configparser
import os
from pathlib import Path, PurePosixPath
import re
import stat
import unicodedata

from safeio import read_text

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


def icon_roots(automatic=False):
    """The icon roots in lookup order. A named set reads $XDG_DATA_HOME/icons before ~/.icons; Automatic reads
    ~/.icons first, as Flea's own desktop theme lookup does."""
    home = Path.home()
    data_home = Path(os.environ.get("XDG_DATA_HOME") or (home / ".local/share"))
    raw = os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"
    first = [home / ".icons", data_home / "icons"] if automatic else [data_home / "icons", home / ".icons"]
    roots = first + [Path(p) / "icons" for p in raw.split(":") if p]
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


def _index(dirs):
    for folder in dirs:
        text = read_text(folder / "index.theme", MAX_INDEX_BYTES)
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
    """The file an entry is when it is a regular file under the allowed roots, a link resolved first; else None."""
    try:
        if not entry.is_symlink():
            return entry.path if folder_inside and entry.is_file(follow_symlinks=False) else None
        real = os.path.realpath(entry.path)
        return real if _inside(real, allowed) and stat.S_ISREG(os.stat(real).st_mode) else None
    except OSError:
        return None


def is_template(real):
    """True for a resolved icon file that is an SVG template, '.tpl' in any case, whatever its link is named."""
    return real.lower().endswith(".tpl")


def _scan(icons, bases, folder, allowed, room, wanted=None):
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
            # An SVG beats a PNG only in the same physical folder, so a later root never overrides an earlier one.
            if stem in icons and not (ext == "svg" and icons[stem][1] == "png" and icons[stem][2] == path):
                continue
            real = _icon_file(entry, inside, allowed)
            if real:
                icons[stem] = (entry.path, ext, path, is_template(real))
    return read


def _places_done(icons, native):
    """True once a generic folder is found and, when an accent was asked for, the set's own folder in it too."""
    return any(stem in icons for stem in FOLDER_STEMS) and (not native or any(stem in icons for stem in native))


def theme_icons(name, themes, roots=(), color=None):
    """Icon name to (file, is a template) over the theme and the themes it inherits, first found winning; an SVG
    beats a PNG in one folder, and a link to a template is one.

    MimeTypes folders give the file icons; Places folders give only folder icons, read until a generic folder and,
    for a color, the set's own folder in that color are found, so a folder-red in a smaller size still counts.
    """
    allowed = allowed_roots(roots or icon_roots(), themes)
    native = tuple(f"folder-{word}" for word in FOLDER_WORDS.get(color, ()))
    icons, queue, seen, visited, scanned = {}, deque([name.lower()]), {name.lower()}, 0, 0
    while queue and visited < MAX_THEMES and scanned < MAX_SCANNED:
        theme = queue.popleft()
        if theme not in themes:
            continue
        visited += 1
        parser = _index(themes[theme])
        for folder in _context_dirs(parser, "mimetypes"):
            scanned += _scan(icons, themes[theme], folder, allowed, MAX_SCANNED - scanned)
        for folder in _context_dirs(parser, "places"):
            if scanned >= MAX_SCANNED or _places_done(icons, native):
                break
            scanned += _scan(icons, themes[theme], folder, allowed, MAX_SCANNED - scanned, PLACE_STEMS)
        for parent in parser.get("Icon Theme", "Inherits", fallback="").split(","):
            parent = parent.strip().lower()
            if parent and parent not in seen:
                seen.add(parent)
                queue.append(parent)
    return {stem: (path, template) for stem, (path, _, _, template) in icons.items()}


def colored_folder(icons, color):
    """The name of the set's own folder icon in the accent's color, such as Papirus folder-red, when it ships one."""
    return next((f"folder-{w}" for w in FOLDER_WORDS.get(color, ()) if f"folder-{w}" in icons), None)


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


def has_control(text):
    """True when text holds any Unicode control character, C0, DEL or C1, as Rust's char::is_control counts them."""
    return any(unicodedata.category(ch) == "Cc" for ch in text)


def theme_name(raw):
    """A theme folder name as typed or configured, spaces trimmed; None for one that could leave the icon roots.

    Spaces are allowed, as some installed themes use them; a slash, backslash, '..', or any control character
    (C0, DEL or C1) anywhere, edges included, or more than MAX_THEME_NAME characters, is refused. Controls are
    checked before trimming, so none is ever trimmed away into an accepted name.
    """
    if not isinstance(raw, str) or has_control(raw):
        return None
    name = raw.strip(" ")
    if not name or len(name) > MAX_THEME_NAME or name in (".", "..") or ".." in name:
        return None
    if any(ch in "/\\" for ch in name):
        return None
    return name


def custom_candidates(raw, variant):
    """Folder names to try for a typed custom theme: its variant folder first, then the theme itself."""
    name = theme_name(raw)
    if name is None:
        return []
    found = {"dark": [f"{name}-Dark", f"{name}-dark"], "light": [f"{name}-Light", f"{name}-light"]}.get(variant, [])
    return [(n, False) for n in dict.fromkeys(found + [name])]
