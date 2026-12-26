"""Decode FileChooser requests and replies, and resolve SaveFiles destinations."""
from contextlib import suppress
from itertools import chain
import json
import os
import re
import resource
import signal
import sys
from urllib.parse import quote_from_bytes, unquote_to_bytes, urlsplit

NAME_MAX = 255
RESERVE = os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_CLOEXEC | os.O_NOFOLLOW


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
def byte_array(value):
    if isinstance(value, bytes):
        return value
    if isinstance(value, list):
        # bytes() is the range and type check: a non-int raises TypeError, one outside 0-255 ValueError.
        try:
            return bytes(value)
        except (TypeError, ValueError):
            pass
    return b""


def bytestring(value):
    return byte_array(value).split(b"\0", 1)[0].decode("utf-8", "replace")


def save_names(files):
    if not isinstance(files, list) or not files:
        raise ValueError("SaveFiles requires an array of file names")
    names = []
    for value in files:
        raw = byte_array(value)
        name = raw[:-1]
        if not raw.endswith(b"\0") or name in (b"", b".", b"..") or b"/" in name or b"\0" in name:
            raise ValueError("SaveFiles requires NUL-terminated basenames")
        if len(name) > NAME_MAX:
            raise ValueError("SaveFiles names may have at most 255 bytes")
        names.append(name)
    return names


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


def cut_stem(stem, limit):
    limit = min(limit, len(stem))
    # Like ops::utf8_cut, back up over at most three continuation bytes.
    for end in range(limit, max(-1, limit - 4), -1):
        if end == len(stem) or stem[end] & 0xC0 != 0x80:
            return stem[:end]
    return stem[:limit]


def copy_name(name, number):
    # Match ops::copy_name: last extension, Linux NAME_MAX, and a bare "copy" on the first try.
    suffix = b" copy" if number == 1 else b" copy %d" % number
    dot = name.rfind(b".")
    room = NAME_MAX - len(suffix)
    ext = name[dot:] if dot > 0 and len(name) - dot < room else b""
    stem = cut_stem(name[:dot] if ext else name, room - len(ext))
    return stem + suffix + ext if stem else cut_stem(name, room) + suffix


def reserve_names(folder, directory, names, reserved):
    # Every chosen name exists until all are chosen, so the folder's file system says which names are one file.
    seen = set(names)
    for name in names:
        copies = (copy_name(name, number) for number in range(1, 1000))
        for candidate in chain([name], (copy for copy in copies if copy not in seen)):
            seen.add(candidate)
            try:
                created = os.open(candidate, RESERVE, 0o600, dir_fd=directory)
            except FileExistsError:
                continue
            reserved.append((candidate, created))
            # O_PATH keeps the inode number from being reused, and holds no open file on a server.
            reserved[-1] = candidate, os.open(f"/proc/self/fd/{created}", os.O_PATH)
            os.close(created)
            yield "file://" + quote_from_bytes(os.path.join(folder, candidate))
            break
        else:
            raise ValueError("every copy name for a requested file is taken")


def remove_reserved(directory, reserved):
    fault = None
    for name, pin in reserved:
        try:
            try:
                found = os.lstat(name, dir_fd=directory)
                if found.st_size or not os.path.samestat(os.fstat(pin), found):
                    raise FileExistsError("another program used a reserved name")
            finally:
                os.close(pin)
            os.unlink(name, dir_fd=directory)
        except FileNotFoundError:
            pass
        except OSError as error:
            fault = error
        # An empty line restarts the portal's timeout. The portal may have closed the pipe.
        with suppress(OSError):
            os.write(1, b"\n")
    if fault:
        raise fault


def valid_uri(uri):
    if not isinstance(uri, str) or any(ord(char) <= 32 or ord(char) == 127 for char in uri):
        return False
    try:
        parsed = urlsplit(uri)
    except ValueError:
        return False
    if parsed.scheme != "file" or parsed.netloc or not parsed.path.startswith("/") or parsed.query or parsed.fragment:
        return False
    # A literal percent is encoded by the picker; malformed escapes and encoded NUL cannot name its reviewed file.
    for suffix in parsed.path.split("%")[1:]:
        if len(suffix) < 2 or any(char not in "0123456789abcdefABCDEF" for char in suffix[:2]):
            return False
    return b"\0" not in unquote_to_bytes(parsed.path)


def read_picker_reply(path):
    try:
        with open(path, "r", encoding="utf-8") as handle:
            reply = json.load(handle)
    except (OSError, ValueError):
        return None
    return reply if isinstance(reply, dict) else None


def read_lookup_results(fd, pending):
    data = os.read(fd, 65536)
    if not data:
        return None, pending
    *lines, pending = (pending + data).split(b"\n")
    uris = [line.decode("ascii") for line in lines if line]
    if not all(map(valid_uri, uris)):
        raise ValueError("invalid SaveFiles lookup URI")
    return uris, pending


def spawn_lookup(launcher, argv, folder_uri, names):
    folder = unquote_to_bytes(urlsplit(folder_uri).path)
    with os.fdopen(os.memfd_create("flea-save-files"), "w+b") as source:
        source.write(b"\0".join([folder, *names]))
        source.seek(0)
        launcher.take_stdin_fd(os.dup(source.fileno()))
    return launcher.spawnv(argv)


def say(message):
    print(f"flea-portal: {message}", file=sys.stderr, flush=True)


def save_lookup_main():
    # Only a closed pipe ends a running lookup, so a SIGTERM cannot leave a reserved name behind.
    signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM})
    limit = resource.getrlimit(resource.RLIMIT_NOFILE)[1]
    resource.setrlimit(resource.RLIMIT_NOFILE, (limit, limit))
    reserved = []
    try:
        with sys.stdin.buffer as source:
            folder, *names = source.read().split(b"\0")
        directory = os.open(folder, os.O_PATH | os.O_DIRECTORY)
        try:
            for uri in reserve_names(folder, directory, names, reserved):
                os.write(1, uri.encode("ascii") + b"\n")
        finally:
            remove_reserved(directory, reserved)
    except (OSError, ValueError) as error:
        say(f"could not choose SaveFiles destinations ({error})")
        return 1
    return 0
