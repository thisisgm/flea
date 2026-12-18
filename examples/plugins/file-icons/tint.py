"""Recolors a set's SVG icons into a small owned cache when the chosen accent has no folders of its own."""
import colorsys
import hashlib
import os
from pathlib import Path
import re
import secrets
import stat
import time

MAX_SVG_BYTES = 256 * 1024
# Cached configurations kept beside the one in use; older ones the plugin made are removed.
KEEP_CONFIGS = 3
# One configuration's folder keeps at most this many icons and bytes; the least recently used go first.
MAX_FILES = 1200
MAX_BYTES = 64 * 1024 * 1024
# A temporary file younger than this may belong to another plugin process still writing it.
STALE_TEMP_SECONDS = 60
# Bumped when recolor output changes, so every cached name changes with it.
TINT_VERSION = 2
# Written in every folder the plugin makes; only folders holding it are ever pruned.
MARKER = ".flea-file-icons-cache-v1"
SLUG_RE = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")
NAME_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]{0,199}")
CACHED_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]{0,199}-[0-9a-f]{16}\.svg")
# Only color values are touched: fill, stroke, stop and flood colors and CSS color, never ids such as url(#a).
# Each whitespace run has one owner, so a long run before a value that is not hex fails in linear time.
COLOR_RE = re.compile(
    r"((?:stop-color|flood-color|lighting-color|fill|stroke|color)\s*[:=]\s*(?:[\"']\s*)?)"
    r"#([0-9a-fA-F]{6}|[0-9a-fA-F]{3})([0-9a-fA-F]{2})?\b"
)
DIR_FLAGS = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC


def cache_base():
    """$XDG_CACHE_HOME when it is absolute, as the XDG spec requires, else ~/.cache; None without a usable home."""
    raw = os.environ.get("XDG_CACHE_HOME", "")
    base = Path(raw) if raw and Path(raw).is_absolute() else Path.home() / ".cache"
    return base if base.is_absolute() else None


def _rgb(hex_text):
    if len(hex_text) == 3:
        hex_text = "".join(ch * 2 for ch in hex_text)
    return tuple(int(hex_text[i:i + 2], 16) / 255 for i in (0, 2, 4))


def shift(hex_text, target):
    """Moves one chromatic color to the target hue, keeping its lightness; greys, black and white stay."""
    hue, light, sat = colorsys.rgb_to_hls(*_rgb(hex_text))
    if sat < 0.18 or light < 0.08 or light > 0.95:
        return None
    t_hue, _, t_sat = colorsys.rgb_to_hls(*_rgb(target.lstrip("#")))
    r, g, b = colorsys.hls_to_rgb(t_hue, light, min(1.0, sat * t_sat / 0.65))
    return "".join(f"{round(c * 255):02x}" for c in (r, g, b))


def recolor(text, target):
    def swap(match):
        moved = shift(match.group(2), target)
        if moved is None:
            return match.group(0)
        return f"{match.group(1)}#{moved}{match.group(3) or ''}"

    return COLOR_RE.sub(swap, text)


def open_regular(path, limit):
    """(descriptor, stat) of a regular file of at most limit bytes; None for a FIFO, device, folder or larger file.

    The open never blocks, and the type is checked on the opened descriptor, not on the name.
    """
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError:
        return None
    try:
        info = os.fstat(fd)
    except OSError:
        info = None
    if info is None or not stat.S_ISREG(info.st_mode) or info.st_size > limit:
        os.close(fd)
        return None
    return fd, info


def read_fd(fd, limit):
    """Up to limit + 1 bytes from an open file, so a file that grew past limit shows it."""
    chunks, left = [], limit + 1
    while left > 0:
        chunk = os.read(fd, left)
        if not chunk:
            break
        chunks.append(chunk)
        left -= len(chunk)
    return b"".join(chunks)


def identity(source, info, color):
    """A short digest of the source file's identity and revision and the recolor, part of each cached name."""
    real = os.path.realpath(source)
    key = f"{TINT_VERSION}\0{color}\0{real}\0{info.st_dev}\0{info.st_ino}\0{info.st_mtime_ns}\0{info.st_size}"
    return hashlib.sha256(key.encode("utf-8", "surrogateescape")).hexdigest()[:16]


def _child(parent, name, private):
    """A folder under parent, made 0700 when missing, opened without following a link and owned by this user.

    A private folder must also be closed to group and others; the shared flea folder above them need not be.
    """
    try:
        os.mkdir(name, 0o700, dir_fd=parent)
    except FileExistsError:
        pass
    fd = os.open(name, DIR_FLAGS, dir_fd=parent)
    info = os.fstat(fd)
    if info.st_uid != os.geteuid() or (private and info.st_mode & 0o077):
        os.close(fd)
        raise PermissionError(f"{name} is not a private folder")
    return fd


def _entries(fd):
    """(name, lstat) for each entry of an open folder; entries that vanish are skipped."""
    found = []
    for name in os.listdir(fd):
        try:
            found.append((name, os.stat(name, dir_fd=fd, follow_symlinks=False)))
        except OSError:
            continue
    return found


def _new_temp(fd):
    """A fresh owner-only temporary file in the open folder, as (descriptor, name)."""
    name = f".tmp-{os.getpid()}-{secrets.token_hex(8)}.svg"
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
    return os.open(name, flags, 0o600, dir_fd=fd), name


def _unlink(name, fd):
    try:
        os.unlink(name, dir_fd=fd)
    except OSError:
        pass


class Cache:
    """One configuration's folder, reached through descriptors from $XDG_CACHE_HOME/flea/file-icons."""

    def __init__(self, slug, base=None):
        if not SLUG_RE.fullmatch(slug):
            raise ValueError("bad cache slug")
        self.slug = slug
        self.base = base or cache_base()
        self.dir = self.base / "flea" / "file-icons" / slug if self.base and self.base.is_absolute() else None
        self.root_fd = self.fd = None
        self.used = set()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def close(self):
        for fd in (self.fd, self.root_fd):
            if fd is not None:
                os.close(fd)
        self.root_fd = self.fd = None

    def prepare(self):
        """Opens the folder; False leaves icons uncolored. Each level is opened without following a link."""
        if self.dir is None:
            return False
        try:
            os.makedirs(self.base, 0o700, exist_ok=True)
            base = os.open(self.base, os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
            try:
                flea = _child(base, "flea", private=False)
            finally:
                os.close(base)
            try:
                self.root_fd = _child(flea, "file-icons", private=True)
            finally:
                os.close(flea)
            self.fd = _child(self.root_fd, self.slug, private=True)
            marker = os.open(MARKER, os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600, dir_fd=self.fd)
            os.close(marker)
            os.utime(self.fd)
            now = time.time()
            for name, info in _entries(self.fd):
                if name.startswith(".tmp-") and stat.S_ISREG(info.st_mode) and now - info.st_mtime > STALE_TEMP_SECONDS:
                    _unlink(name, self.fd)
            self._prune(now)
        except OSError:
            self.close()
            return False
        return True

    def _prune(self, now):
        """Removes the plugin's own configuration folders beyond the most recent few; nothing else is touched."""
        owned = []
        for name, info in _entries(self.root_fd):
            if name == self.slug or not SLUG_RE.fullmatch(name) or not stat.S_ISDIR(info.st_mode):
                continue
            try:
                marker = os.stat(f"{name}/{MARKER}", dir_fd=self.root_fd, follow_symlinks=False)
            except OSError:
                continue
            if info.st_uid == os.geteuid() and stat.S_ISREG(marker.st_mode):
                owned.append((info.st_mtime, name))
        for _, name in sorted(owned, reverse=True)[KEEP_CONFIGS:]:
            try:
                fd = os.open(name, DIR_FLAGS, dir_fd=self.root_fd)
            except OSError:
                continue
            try:
                self._remove_owned(name, fd, now)
            finally:
                os.close(fd)

    def _remove_owned(self, name, fd, now):
        """Removes one configuration folder the plugin made, unless another process is writing in it."""
        entries = dict(_entries(fd))
        marker = entries.get(MARKER)
        if marker is None or not stat.S_ISREG(marker.st_mode) or os.fstat(fd).st_uid != os.geteuid():
            return
        if any(n.startswith(".tmp-") and now - i.st_mtime <= STALE_TEMP_SECONDS for n, i in entries.items()):
            return
        for entry, info in entries.items():
            if entry != MARKER and stat.S_ISREG(info.st_mode) and (CACHED_RE.fullmatch(entry) or entry.startswith(".tmp-")):
                _unlink(entry, fd)
        if len(os.listdir(fd)) == 1:
            _unlink(MARKER, fd)
            try:
                os.rmdir(name, dir_fd=self.root_fd)
            except OSError:
                pass

    def write(self, source, name, color):
        """The recolored copy of one SVG, named for its source's identity; None keeps the source icon."""
        if self.fd is None or not NAME_RE.fullmatch(name):
            return None
        opened = open_regular(source, MAX_SVG_BYTES)
        if opened is None:
            return None
        src, info = opened
        try:
            leaf = f"{name}-{identity(source, info, color)}.svg"
            if self._reuse(leaf):
                return self.dir / leaf
            raw = read_fd(src, MAX_SVG_BYTES)
            data = recolor(raw.decode("utf-8"), color).encode("utf-8") if len(raw) <= MAX_SVG_BYTES else b""
        except (OSError, UnicodeDecodeError):
            return None
        finally:
            os.close(src)
        if not data or len(data) > MAX_SVG_BYTES:
            return None
        temp = None
        try:
            out, temp = _new_temp(self.fd)
            with os.fdopen(out, "wb") as handle:
                handle.write(data)
            os.replace(temp, leaf, src_dir_fd=self.fd, dst_dir_fd=self.fd)
        except OSError:
            if temp:
                _unlink(temp, self.fd)
            return None
        self.used.add(leaf)
        return self.dir / leaf

    def _reuse(self, leaf):
        """True when this source's recolored copy is already cached; it is marked as recently used."""
        try:
            done = os.stat(leaf, dir_fd=self.fd, follow_symlinks=False)
        except OSError:
            return False
        if not stat.S_ISREG(done.st_mode) or not 0 < done.st_size <= MAX_SVG_BYTES:
            return False
        self.used.add(leaf)
        try:
            os.utime(leaf, dir_fd=self.fd, follow_symlinks=False)
        except OSError:
            pass
        return True

    def trim(self):
        """Keeps this folder within MAX_FILES and MAX_BYTES: icons used in this answer first, then the most recent."""
        if self.fd is None:
            return
        try:
            cached = [(i.st_mtime, n, i.st_size) for n, i in _entries(self.fd)
                      if CACHED_RE.fullmatch(n) and stat.S_ISREG(i.st_mode)]
        except OSError:
            return
        count = size = 0
        for _, entry, bytes_ in sorted(cached, key=lambda c: (c[1] not in self.used, -c[0])):
            count, size = count + 1, size + bytes_
            if count > MAX_FILES or size > MAX_BYTES:
                _unlink(entry, self.fd)
