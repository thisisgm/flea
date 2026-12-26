"""Decode FileChooser options into Flea picker requests."""
import os
import re


def text_option(options, key):
    value = options.get(key)
    return value if isinstance(value, str) else ""


def action_label(options):
    # Sample: "Save _As" -> "Save As", "Under__score" -> "Under_score", "literal_" -> "literal_".
    # GTK 4's rule (pango_parse_markup, "_" marker): a non-final underscore drops and its next character shows literally.
    label = text_option(options, "accept_label")
    shown = []
    index = 0
    while index < len(label):
        if label[index] == "_" and index + 1 < len(label):
            index += 1
        shown.append(label[index])
        index += 1
    return "".join(shown)


def flag_option(options, key):
    return options.get(key) is True


# current_folder, current_file and each files element are D-Bus `ay`, which PyGObject 3.56.3 on
# Python 3.14 unpacks as a list of ints and older ones as bytes; anything else is refused, not guessed.
def bytestring(value):
    if isinstance(value, bytes):
        raw = value
    elif isinstance(value, list):
        # bytes() is the range and type check: a non-int raises TypeError, one outside 0-255 ValueError.
        try:
            raw = bytes(value)
        except (TypeError, ValueError):
            return ""
    else:
        return ""
    return raw.split(b"\0", 1)[0].decode("utf-8", "replace")


def path_option(options, key):
    return bytestring(options.get(key))


# Sample input: [('Images', [(0, '*.png'), (1, 'image/jpeg')])], where 0 is a glob and 1 a mime type.
def filters_option(options, key):
    value = options.get(key)
    if not isinstance(value, list):
        return []
    out = []
    for entry in value:
        if not isinstance(entry, tuple) or len(entry) != 2:
            continue
        label, rules = entry
        if not isinstance(label, str) or not isinstance(rules, list):
            continue
        rules = [rule for rule in rules if isinstance(rule, tuple) and len(rule) == 2
                 and type(rule[0]) is int and isinstance(rule[1], str)]
        globs = [rule[1] for rule in rules if rule[0] == 0]
        mimes = [rule[1] for rule in rules if rule[0] == 1]
        out.append({"label": label, "globs": globs, "mimes": mimes})
    return out


def current_filter_label(options):
    value = options.get("current_filter")
    if not isinstance(value, tuple) or len(value) != 2:
        return ""
    return value[0]


# Sample: "wayland:0f1c6c0a-6a0e-4b57-9d0e-3f5b8c1d2e4f"; X11 and malformed parents leave the picker a plain window.
def parent_option(parent_window):
    if isinstance(parent_window, str) and re.fullmatch(r"wayland:[!-~]{1,256}", parent_window):
        return parent_window
    return ""


def request_for(method, title, app_id, options, parent_window=""):
    # One shape for all three methods: the picker reads mode and ignores the fields that mode has no use for.
    mode = {"OpenFile": "open", "SaveFile": "save", "SaveFiles": "savefiles"}[method]
    files = options.get("files")
    filters = options.get("filters")
    request = {
        "mode": mode,
        "title": title,
        "app": app_id,
        "parent_window": parent_option(parent_window),
        # The portal defines an absent modal as true.
        "modal": options.get("modal") is not False,
        "accept": action_label(options),
        "multiple": flag_option(options, "multiple"),
        "directory": flag_option(options, "directory"),
        "folder": path_option(options, "current_folder"),
        "file": path_option(options, "current_file"),
        "name": text_option(options, "current_name"),
        "files": [bytestring(name) for name in files] if isinstance(files, list) else [],
        "filters": filters_option(options, "filters"),
        "current": current_filter_label(options),
        "currentIndex": next((index for index, value in enumerate(filters if isinstance(filters, list) else [])
                              if value == options.get("current_filter")), -1),
    }
    # Visibility is optional: missing or malformed values leave the picker's saved default intact.
    if type(options.get("show_hidden")) is bool:
        request["hidden"] = flag_option(options, "show_hidden")
    if mode == "save" and os.path.isabs(request["file"]):
        request["folder"], request["name"] = os.path.split(request["file"])
    return request
