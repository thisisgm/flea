#!/usr/bin/env python3
"""Icons plugin: folder and MIME icons from an installed Linux icon set, in its own or a recolored accent."""
import hashlib
import json
import sys

# The plugin folder stays exactly as installed: no bytecode cache beside the sources.
sys.dont_write_bytecode = True
import desktop  # noqa: E402
import iconsets  # noqa: E402
import papercraft  # noqa: E402
import tint  # noqa: E402

PRESETS = ("auto", "desktop-apps") + tuple(iconsets.PRESETS)
MAX_ENTRIES = 1024
MAX_MESSAGE_BYTES = 65536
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
        if (mime in self.mapped or len(mime) > desktop.MAX_MIME_BYTES or not iconsets.MIME_KEY_RE.fullmatch(mime)
                or not desktop.valid_icon(icon)):
            return not self.full()
        ok, pair = self.fits(mime, icon)
        if ok:
            self.mapped[mime] = icon
            self.used += pair
        return ok


def desktop_mime_icons(budget):
    """Adds each type's default app icon; False once the answer is full."""
    for mime, icon in desktop.default_apps():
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
    name = desktop.desktop_icon_theme()
    return [(name, False)] + ([("hicolor", False)] if name != "hicolor" else [])


def set_icons(order, color, automatic=False):
    """(mime, icon or file, cache name, template) in answer order from the first installed folder; None when none is.

    The folder uses the set's own folder in the accent when it ships one, even as the set's only folder icon, else
    its plain folder recolored. Automatic reads ~/.icons first, as Flea does; a named set keeps the documented order.
    An icon linked to a template, as an installed Papercraft theme may ship, is always filled, never answered raw.
    """
    roots = iconsets.icon_roots(automatic) if order else []
    themes = iconsets.installed(roots)
    for name, native in order:
        if name.lower() not in themes:
            continue
        recolor = not native and color != "default"
        found = iconsets.theme_icons(name, themes, roots, color if recolor else None)
        icons = {stem: path for stem, (path, _) in found.items()}
        own = iconsets.colored_folder(icons, color) if recolor else None
        ranked = [row for row in iconsets.ranked_mimes(icons) if not own or row[0] != iconsets.DIRECTORY]
        if not ranked and not own:
            continue
        rows = ([(iconsets.DIRECTORY, own, icons[own])] if own else []) + ranked
        return [(mime, path, stem if found[stem][1] or (recolor and stem != own) else None, found[stem][1])
                for mime, stem, path in rows]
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
    if preset == "desktop-apps" and entries is None:
        desktop_mime_icons(budget)
        return budget.mapped
    if entries is None:
        entries = set_icons(tries(preset, color, variant), color, automatic=preset == "auto")
    if entries is None and preset == papercraft.PRESET:
        entries = papercraft.entries(color, desktop.default_apps())
    if entries is None:
        entries = [(mime, icon, None, False) for mime, icon in iconsets.AUTO_ICONS.items()]
    # The folder is admitted first, so no number or size of default apps can crowd it out; apps then win file types.
    folder = [entry for entry in entries if entry[0] == iconsets.DIRECTORY]
    rest = [entry for entry in entries if entry[0] != iconsets.DIRECTORY]
    colors = papercraft.palette(color, variant)
    key = papercraft.palette_key(colors)
    with tint.Cache(cache_slug(preset, color, variant, custom)) as cache:
        # The cache folder is opened only when some icon needs recoloring or filling in.
        ready = any(stem for _, _, stem, _ in entries) and cache.prepare()
        full = not place(budget, cache, ready, folder, (color, colors, key))
        if use_desktop and not full:
            full = not desktop_mime_icons(budget)
        if not full:
            place(budget, cache, ready, rest, (color, colors, key))
        if ready:
            cache.trim()
    return budget.mapped


def place(budget, cache, ready, entries, paint):
    """Adds entries to the answer, recolored or filled through the cache; False once the answer is full."""
    color, colors, key = paint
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
            return False
    return True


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
