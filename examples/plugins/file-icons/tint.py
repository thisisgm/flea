"""Recolors a set's SVG icons into a small cache when the chosen accent has no folders of its own."""
import colorsys
import os
from pathlib import Path
import re
import shutil
import stat
import tempfile

MAX_SVG_BYTES = 256 * 1024
# Cached configurations kept beside the one in use; older ones are removed.
KEEP_CONFIGS = 3
SLUG_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$")
# Only color values are touched: fill, stroke, stop and flood colors and CSS color, never ids such as url(#a).
COLOR_RE = re.compile(
    r"((?:stop-color|flood-color|lighting-color|fill|stroke|color)\s*[:=]\s*[\"']?\s*)"
    r"#([0-9a-fA-F]{6}|[0-9a-fA-F]{3})([0-9a-fA-F]{2})?\b"
)


def cache_root():
    base = os.environ.get("XDG_CACHE_HOME") or str(Path.home() / ".cache")
    return Path(base) / "flea" / "file-icons"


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


def _plain_dir(path):
    try:
        return path.is_dir() and not path.is_symlink()
    except OSError:
        return False


class Cache:
    """One configuration's folder under the cache root, created owner-only, with no symlink on the way in."""

    def __init__(self, slug, root=None):
        if not SLUG_RE.match(slug):
            raise ValueError("bad cache slug")
        self.root = root or cache_root()
        self.dir = self.root / slug
        if not self.dir.is_absolute():
            raise ValueError("cache must be absolute")

    def prepare(self):
        # Each level is checked before the next is made, so a planted symlink is never followed.
        try:
            self.root.parent.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            for part in (self.root.parent, self.root, self.dir):
                if not os.path.lexists(part):
                    part.mkdir(mode=0o700)
                if not _plain_dir(part):
                    return False
        except OSError:
            return False
        try:
            os.utime(self.dir)
            for entry in os.scandir(self.dir):
                if entry.name.startswith(".tmp-") and entry.is_file(follow_symlinks=False):
                    os.unlink(entry.path)
            self._prune()
        except OSError:
            return False
        return True

    def _prune(self):
        others = []
        for entry in os.scandir(self.root):
            path = Path(entry.path)
            if path != self.dir and SLUG_RE.match(entry.name) and _plain_dir(path):
                others.append((entry.stat(follow_symlinks=False).st_mtime, path))
        for _, path in sorted(others, reverse=True)[KEEP_CONFIGS:]:
            if path.parent == self.root and _plain_dir(path):
                shutil.rmtree(path)

    def target(self, name):
        """Where a recolored icon goes; None for a name that could leave the folder."""
        if not NAME_RE.match(name):
            return None
        path = self.dir / f"{name}.svg"
        return path if path.parent == self.dir else None

    def write(self, source, name, color):
        """The recolored copy of one SVG, written atomically and reused while newer than its source."""
        dest = self.target(name)
        if dest is None:
            return None
        try:
            info = os.stat(source)
            if info.st_size > MAX_SVG_BYTES:
                return None
            done = os.lstat(dest) if os.path.lexists(dest) else None
            if done and stat.S_ISREG(done.st_mode) and done.st_size > 0 and done.st_mtime >= info.st_mtime:
                return dest
            with open(source, "rb") as handle:
                raw = handle.read(MAX_SVG_BYTES + 1)
            text = raw.decode("utf-8")
        except (OSError, UnicodeDecodeError):
            return None
        if len(raw) > MAX_SVG_BYTES:
            return None
        fd, temp = tempfile.mkstemp(prefix=".tmp-", suffix=".svg", dir=self.dir)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as out:
                out.write(recolor(text, color))
            os.replace(temp, dest)
        except OSError:
            if os.path.exists(temp):
                os.unlink(temp)
            return None
        return dest
