"""Omarchy's Papercraft icons where no Papercraft freedesktop theme is installed.

Omarchy keeps them in its own folders, read in this order: the icons it rendered for the current theme, the user's
overlay, then its stock set. A folder holds <name>.svg files and <name>.svg.tpl templates whose {{ icon_* }} colors
Omarchy fills in; a template with no rendered SVG is filled here from the accent and variant, into the plugin's cache.
"""
import hashlib
import os
from pathlib import Path
import re

import iconsets

PRESET = "papercraft"
TEMPLATE = ".svg.tpl"
TOKEN_RE = re.compile(r"\{\{\s*([a-z_]{1,32})\s*\}\}")
# Each variant's neutral colors, as Omarchy's dark and light themes paint a Papercraft tile.
GROUNDS = {
    "dark": {"icon_body": "#1d1f24", "icon_paper": "#e6e8ec", "icon_edge": "#464b55",
             "icon_ink": "#6e7480", "icon_shadow": "#0e0f12"},
    "light": {"icon_body": "#f5f5f7", "icon_paper": "#2b2d31", "icon_edge": "#c5c8ce",
              "icon_ink": "#7c818a", "icon_shadow": "#c9ccd2"},
}
# The accent when none is chosen, Omarchy's blue.
DEFAULT_ACCENT = iconsets.COLORS["blue"]


def _base(variable, fallback):
    raw = os.environ.get(variable, "")
    return Path(raw) if raw and Path(raw).is_absolute() else fallback


def folders():
    """Omarchy's Papercraft folders, best first: rendered for the current theme, the user's overlay, then stock."""
    home = Path.home()
    state = _base("XDG_STATE_HOME", home / ".local/state")
    config = _base("XDG_CONFIG_HOME", home / ".config")
    omarchy = _base("OMARCHY_PATH", Path("/usr/share/omarchy"))
    return [state / "omarchy/current/icons", config / "omarchy/icons" / PRESET, omarchy / "icons" / PRESET]


def variant_of(variant):
    """Dark or light; Automatic follows Omarchy's current theme, light only when it carries light.mode."""
    if variant in GROUNDS:
        return variant
    state = _base("XDG_STATE_HOME", Path.home() / ".local/state")
    return "light" if (state / "omarchy/current/theme/light.mode").is_file() else "dark"


def _mix(hex_text, toward, amount):
    a = [int(hex_text[i:i + 2], 16) for i in (1, 3, 5)]
    b = [int(toward[i:i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(x + (y - x) * amount):02x}" for x, y in zip(a, b))


def _luminance(hex_text):
    def channel(value):
        value /= 255
        return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4
    r, g, b = (channel(int(hex_text[i:i + 2], 16)) for i in (1, 3, 5))
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def palette(color, variant):
    """Every {{ icon_* }} color a Papercraft template uses, from the accent and the dark or light variant."""
    accent = iconsets.COLORS.get(color, DEFAULT_ACCENT)
    ground = GROUNDS[variant_of(variant)]
    light = ground is GROUNDS["light"]
    pole = "#000000" if light else "#ffffff"
    dark_ink, light_ink = GROUNDS["dark"]["icon_shadow"], "#ffffff"
    contrast = dark_ink if _luminance(accent) > 0.18 else light_ink
    return dict(ground, icon_main=accent, icon_main_end=_mix(accent, pole, 0.25),
                icon_mark=_mix(accent, ground["icon_paper"], 0.45), icon_contrast=contrast,
                icon_red=iconsets.COLORS["red"], icon_orange=iconsets.COLORS["orange"])


def palette_key(colors):
    """A short digest of a palette, part of each cached name, so a new palette renders new files."""
    text = "\0".join(f"{k}={v}" for k, v in sorted(colors.items()))
    return "papercraft:" + hashlib.sha256(text.encode("utf-8")).hexdigest()[:16]


def render(text, colors):
    """The template with every {{ icon_* }} filled; None when it names a color the palette lacks."""
    unknown = []

    def fill(match):
        value = colors.get(match.group(1))
        if value is None:
            unknown.append(match.group(1))
            return match.group(0)
        return value

    out = TOKEN_RE.sub(fill, text)
    return None if unknown or "{{" in out or "}}" in out else out


def _split(name):
    """(icon name, is a template) for an SVG or SVG template file name; None for anything else."""
    if name.endswith(TEMPLATE):
        stem, template = name[: -len(TEMPLATE)], True
    elif name.endswith(".svg"):
        stem, template = name[:-4], False
    else:
        return None
    return (stem, template) if iconsets.ICON_NAME_RE.fullmatch(stem) else None


def _links_to_template(entry):
    """True for a link whose resolved file is a template, whatever the link's own name says."""
    try:
        return entry.is_symlink() and os.path.realpath(entry.path).endswith(".tpl")
    except OSError:
        return True


def icons(dirs):
    """Icon name to (file, is a template): an earlier folder wins, and in one folder an SVG beats its template.

    A link counts only when it resolves to a regular file inside one of these folders, and it is a template when
    that file is one, so an SVG name linked to a template is filled like any template, never answered raw.
    """
    allowed = tuple(sorted({str(d) for d in dirs} | {os.path.realpath(d) for d in dirs}))
    found, scanned = {}, 0
    for rank, folder in enumerate(dirs):
        if scanned >= iconsets.MAX_SCANNED:
            break
        entries = iconsets._listed(folder, iconsets.MAX_SCANNED - scanned)
        scanned += len(entries)
        for entry in entries:
            split = _split(entry.name)
            if split is None:
                continue
            stem, template = split
            held = found.get(stem)
            if held and held[2] < rank or not iconsets._icon_file(entry, True, allowed):
                continue
            template = template or _links_to_template(entry)
            if held and (not held[1] or template):
                continue
            found[stem] = (entry.path, template, rank)
    return {stem: (path, template) for stem, (path, template, _) in found.items()}


def entries(color, apps):
    """(mime, file, recolor name, is a template) in answer order; None when Omarchy's Papercraft is not here.

    The set's folder and MIME icons come first, then each default app's own Papercraft icon for its types.
    A plain SVG is recolored to a chosen accent; a template is always filled, with the accent or Omarchy's blue.
    """
    found = icons(folders())
    if not found:
        return None
    recolor = color != "default"
    ranked = iconsets.ranked_mimes({stem: path for stem, (path, _) in found.items()})
    answer = [(mime, path, stem, found[stem][1]) for mime, stem, path in ranked]
    mapped = {mime for mime, *_ in answer}
    for mime, icon in apps:
        if mime not in mapped and icon in found:
            mapped.add(mime)
            answer.append((mime, found[icon][0], icon, found[icon][1]))
    answer = [(mime, path, stem if recolor or template else None, template) for mime, path, stem, template in answer]
    return answer or None
