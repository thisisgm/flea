#!/usr/bin/env bash
set -euo pipefail
SMOKE_TIMEOUT_SEC=30
MAX_TIMEOUT_SEC=300
DEFAULT_CONNECT_TIMEOUT_SEC=15
DEFAULT_STALL_TIMEOUT_SEC=30
MIN_TRANSFER_SPEED_BPS=1024
CURL_TIMEOUT_STATUS=28

usage() {
    cat <<HELP
Usage: install.sh [--stable | --nightly] [--version VERSION] [--prefix DIR]
                  [--dry-run] [--uninstall]

Install the latest stable release by default. --version selects an exact release.
Default data: \${XDG_DATA_HOME:-\$HOME/.local/share}/flea
Default launchers: \${FLEA_BIN_DIR:-\$HOME/.local/bin}
--prefix DIR uses DIR/share/flea and DIR/bin.
The desktop entry, icons, metainfo, portal and D-Bus files go beside the data folder.
--dry-run prints the operation without downloading or writing files.
--uninstall removes the standalone versions, their launchers and desktop files.

Requires curl, Python 3, GNU coreutils and flock.
FLEA_INSTALL_BASE_URL overrides the GitHub releases root (HTTPS).
FLEA_INSTALL_FEED_URL overrides the selected channel's JSON feed URL (HTTPS).
FLEA_INSTALL_TIMEOUT_SEC sets the per-download timeout in seconds (1 to $MAX_TIMEOUT_SEC, default $MAX_TIMEOUT_SEC).
FLEA_INSTALL_ALLOW_NIXOS=1 bypasses the NixOS dynamic-loader guard for custom nix-ld setups.
HELP
}

fail() {
    printf 'flea installer: %s\n' "$*" >&2
    exit 1
}

channel=stable
version=
feed=
prefix=
dry_run=false
uninstall=false
# Sample input: --nightly --version 0.4.4-nightly.20261210.142 --prefix /opt/flea
while (($#)); do
    case "$1" in
        --stable|--nightly) channel=${1#--} ;;
        --version|--prefix)
            [[ ${2:-} && $2 != --* ]] || fail "$1 needs a value"
            case "$1" in
                --version) version=${2#v} ;;
                --prefix) prefix=$2 ;;
            esac
            shift
            ;;
        --dry-run) dry_run=true ;;
        --uninstall) uninstall=true ;;
        -h|--help) usage; exit 0 ;;
        *) fail "unknown argument: $1" ;;
    esac
    shift
done

os=$(uname -s)
[[ $os == Linux ]] || fail "unsupported operating system: $os (requires Linux)"
arch=$(uname -m)
case "$arch" in
    x86_64|aarch64) ;;
    *) fail "unsupported Linux architecture: $arch" ;;
esac

stable_pattern='[0-9]+[.][0-9]+[.][0-9]+'
nightly_pattern="$stable_pattern"'-nightly[.][0-9]{8}[.]([0-9]+|[0-9a-fA-F]{7})'
version_pattern="^($stable_pattern|$nightly_pattern)$"
[[ ! $version || $version =~ $version_pattern ]] || fail "invalid version: $version"

if [[ $prefix ]]; then
    data_parent=$(realpath -m -- "$prefix/share")
    bin_dir=$(realpath -m -- "$prefix/bin")
else
    data_parent=$(realpath -m -- "${XDG_DATA_HOME:-$HOME/.local/share}")
    bin_dir=$(realpath -m -- "${FLEA_BIN_DIR:-$HOME/.local/bin}")
fi
data_dir="${data_parent%/}/flea"
versions="$data_dir/versions"
current="$data_dir/current"

nixos_loader_usable() {
    local loader=$1 resolved version_out
    [[ -e $loader ]] || return 1
    resolved=$(readlink -f -- "$loader" 2>/dev/null || printf '%s' "$loader")
    # Default NixOS stub-ld lives at /nix/store/*-stub-ld and prints nix.dev/permalink/stub-ld while exiting 127.
    [[ $resolved != *-stub-ld && $resolved != *-stub-ld/* ]] || return 1
    if grep -qFa "nix.dev/permalink/stub-ld" "$resolved" 2>/dev/null; then
        return 1
    fi
    if [[ $resolved == *nix-ld* ]]; then
        local nix_ld_loader="${NIX_LD:-/run/current-system/sw/share/nix-ld/lib/ld.so}"
        [[ -e $nix_ld_loader ]] || return 1
        local lib_path="${NIX_LD_LIBRARY_PATH-/run/current-system/sw/share/nix-ld/lib}"
        local required lib_dir found
        local -a lib_dirs=()
        IFS=: read -r -a lib_dirs <<< "$lib_path"
        for required in libwayland-client.so.0 libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb.so.1 libfontconfig.so.1 libvulkan.so.1; do
            found=0
            for lib_dir in "${lib_dirs[@]}"; do
                if [[ -n $lib_dir && -e "$lib_dir/$required" ]]; then
                    found=1
                    break
                fi
            done
            (( found )) || return 1
        done
        return 0
    fi
    version_out=$("$loader" --version 2>&1) || return 1
    [[ $version_out == *"ld.so"* || $version_out == *"GLIBC"* || $version_out == *"GNU C Library"* || $version_out == *"musl"* ]]
}

if ! $uninstall && ! $dry_run && [[ -f /etc/NIXOS && ${FLEA_INSTALL_ALLOW_NIXOS:-0} != 1 ]]; then
    loader=/lib64/ld-linux-x86-64.so.2
    [[ $arch == aarch64 ]] && loader=/lib/ld-linux-aarch64.so.1
    if ! nixos_loader_usable "$loader"; then
        fail "NixOS does not provide a usable FHS dynamic loader at $loader; install Flea with the Nix flake: nix run github:thisisgm/flea"
    fi
fi

if ! $uninstall; then
    base=${FLEA_INSTALL_BASE_URL:-https://github.com/thisisgm/flea/releases}
    base=${base%/}
    [[ $base == https://* ]] || fail "FLEA_INSTALL_BASE_URL must start with https://"
    # Sample input: FLEA_INSTALL_TIMEOUT_SEC=002
    if ! [[ ${FLEA_INSTALL_TIMEOUT_SEC-$MAX_TIMEOUT_SEC} =~ ^0*([1-9][0-9]*)$ ]] ||
        (( ${#BASH_REMATCH[1]} > ${#MAX_TIMEOUT_SEC} || BASH_REMATCH[1] > MAX_TIMEOUT_SEC )); then
        fail "FLEA_INSTALL_TIMEOUT_SEC must be an integer from 1 to $MAX_TIMEOUT_SEC"
    fi
    DOWNLOAD_TIMEOUT_SEC=${BASH_REMATCH[1]}
    CONNECT_TIMEOUT_SEC=$((DOWNLOAD_TIMEOUT_SEC < DEFAULT_CONNECT_TIMEOUT_SEC ? DOWNLOAD_TIMEOUT_SEC : DEFAULT_CONNECT_TIMEOUT_SEC))
    STALL_TIMEOUT_SEC=$((DOWNLOAD_TIMEOUT_SEC < DEFAULT_STALL_TIMEOUT_SEC ? DOWNLOAD_TIMEOUT_SEC : DEFAULT_STALL_TIMEOUT_SEC))
    release="$base/latest/download"
    if [[ $version ]]; then
        release="$base/download/v$version"
    elif [[ $channel == nightly || ${FLEA_INSTALL_FEED_URL:-} ]]; then
        feed=${FLEA_INSTALL_FEED_URL:-"$base/download/update-feed/$channel.json"}
        [[ $feed == https://* ]] || fail "FLEA_INSTALL_FEED_URL must start with https://"
        release=$feed
    fi
fi

if $dry_run; then
    if $uninstall; then
        printf 'Would uninstall Flea from %s and remove its launchers from %s\n' "$data_dir" "$bin_dir"
    else
        printf 'Would install Flea for %s from %s into %s and link launchers in %s\n' \
            "$arch" "$release" "$versions" "$bin_dir"
    fi
    exit
fi

absent() {
    [[ ! -e $1 && ! -L $1 ]]
}

link_target() {
    local target
    target=$(readlink -- "$1") || return 1
    if [[ $target != /* ]]; then
        target="${1%/*}/$target"
    fi
    realpath -ms -- "$target"
}

managed_current() {
    local target
    target=$(link_target "$current") || return 1
    [[ ${target%/*} == "$versions" && ${target##*/} =~ $version_pattern ]]
}

managed_launcher() {
    local target
    target=$(link_target "$bin_dir/$1") || return 1
    [[ $target == "$current/bin/$1" ]] && return 0
    local version_dir=${target%/bin/"$1"}
    [[ $target != "$version_dir" && ${version_dir%/*} == "$versions" && ${version_dir##*/} =~ $version_pattern ]]
}

discard() {
    python3 -I - "$1" "$2" <<'PY'
import os
from pathlib import Path
import stat
import sys

root = Path(sys.argv[1])
marker = root / sys.argv[2]
if not root.is_absolute() or root.is_symlink() or marker.is_symlink() or not marker.is_file():
    sys.exit(f"flea installer: refusing to remove unmarked directory {root}")
# Sample input: a staged tree with regular files, directories and a temporary current symlink.
for _, dirs, files, fd in os.fwalk(root, topdown=False):
    for name in files:
        os.unlink(name, dir_fd=fd)
    for name in dirs:
        if stat.S_ISLNK(os.stat(name, dir_fd=fd, follow_symlinks=False).st_mode):
            os.unlink(name, dir_fd=fd)
        else:
            os.rmdir(name, dir_fd=fd)
os.rmdir(root)
PY
}

# Desktop entry, icons, metainfo, portal and D-Bus files under the data prefix, so the menus, flea --default and flea --picker find them.
desktop_files() {
    python3 -I - "$1" "$data_parent" "$data_dir" "${2:-}" "$bin_dir" "$current" <<'PY'
import hashlib
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
import unicodedata

mode, parent, data_dir, source, bin_dir, current = sys.argv[1:]
parent, manifest = Path(parent), Path(data_dir) / "desktop-files.json"

DESKTOP_REL = "applications/com.thisisgm.flea.desktop"
HICOLOR_ICONS = (
    "icons/hicolor/scalable/apps/com.thisisgm.flea.svg",
    "icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg",
)
DEFAULT_MARK = "# Written by `flea --default`; `flea --default off` removes it."
LEGACY_ICON_MARK = "# Written by flea --default to keep Omarchy's dock icon."
ICON_MARK = "# Icon set by `flea --default`; `flea --default off` restores it."
DEFAULT_ICON = "com.thisisgm.flea"
ICON_NAME_MAX = 256
DESKTOP_BASE_MAX = 65536
DESKTOP_MARKED_MAX = DESKTOP_BASE_MAX + 512
MANIFEST_MAX = 256 * 1024
OWNED_FILE_MAX = 1024 * 1024
SERVICE_MAX = 64 * 1024

def file_identity(st):
    return (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns)

def read_regular_snapshot(path, limit):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except OSError:
        return None
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode) or st.st_size > limit:
            return None
        ident = file_identity(st)
        chunks = []
        total = 0
        with os.fdopen(fd, "rb") as handle:
            fd = -1
            while total <= limit:
                chunk = handle.read(min(65536, limit - total + 1))
                if not chunk:
                    break
                chunks.append(chunk)
                total += len(chunk)
        if total > limit:
            return None
        data = b"".join(chunks)
        if len(data) != st.st_size:
            return None
        return (data, ident)
    except OSError:
        return None
    finally:
        if fd != -1:
            os.close(fd)

def read_regular_bounded(path, limit):
    snap = read_regular_snapshot(path, limit)
    return snap[0] if snap is not None else None

def matches_identity(path, ident):
    try:
        st = os.lstat(path)
    except OSError:
        return False
    return stat.S_ISREG(st.st_mode) and file_identity(st) == ident

def matches_snapshot(path, ident, expected_raw, limit):
    snap = read_regular_snapshot(path, limit)
    if snap is None:
        return False
    current_raw, current_ident = snap
    return (
        current_ident == ident
        and current_raw == expected_raw
        and matches_identity(path, ident)
    )

def split_lines_lf(text):
    if not text:
        return []
    parts = text.split("\n")
    if text.endswith("\n"):
        return [part + "\n" for part in parts[:-1]]
    return [part + "\n" for part in parts[:-1]] + [parts[-1]]

def split_line_ending(line):
    if line.endswith("\r\n"):
        return line[:-2], "\r\n"
    if line.endswith("\n"):
        return line[:-1], "\n"
    return line, ""

def section_header(raw):
    trimmed = raw.strip(" \t")
    return trimmed[1:-1] if trimmed.startswith("[") and trimmed.endswith("]") else None

def has_default_mark(raw):
    if raw is None:
        return False
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return text.partition("\n")[0] in (DEFAULT_MARK, LEGACY_ICON_MARK)

def clean_no_parent_dir(path_str):
    raw = os.fspath(path_str)
    if not raw:
        return None
    is_abs = raw.startswith("/")
    parts = []
    for part in raw.split("/"):
        if part in ("", "."):
            continue
        if part == "..":
            return None
        parts.append(part)
    if is_abs:
        return "/" + "/".join(parts)
    return "/".join(parts)

def link_matches_omarchy_icon(target, raw_link):
    expected = clean_no_parent_dir(
        os.path.join(Path.home(), ".local/state/omarchy/current/icons", target.name)
    )
    clean_link = clean_no_parent_dir(raw_link)
    if expected is None or clean_link is None:
        return False
    if clean_link.startswith("/"):
        resolved = clean_link
    else:
        parent_clean = clean_no_parent_dir(target.parent)
        if parent_clean is None:
            return False
        resolved = parent_clean if not clean_link else (parent_clean.rstrip("/") + "/" + clean_link)
    return resolved == expected

def is_omarchy_icon_symlink(target, name):
    return omarchy_icon_symlink_identity(target, name) is not None

def omarchy_icon_symlink_identity(target, name):
    if name not in HICOLOR_ICONS:
        return None
    try:
        st = os.lstat(target)
    except OSError:
        return None
    if not stat.S_ISLNK(st.st_mode):
        return None
    try:
        raw_link = os.readlink(target)
    except OSError:
        return None
    if not link_matches_omarchy_icon(target, raw_link):
        return None
    return (file_identity(st), raw_link)

def unlink_omarchy_icon_symlink(target, name, expected_ident):
    if name not in HICOLOR_ICONS:
        return False
    try:
        dir_fd = os.open(target.parent, os.O_RDONLY | os.O_DIRECTORY)
    except OSError:
        return False
    try:
        st = os.lstat(target.name, dir_fd=dir_fd)
        if not stat.S_ISLNK(st.st_mode):
            return False
        raw_link = os.readlink(target.name, dir_fd=dir_fd)
        if (
            not link_matches_omarchy_icon(target, raw_link)
            or (file_identity(st), raw_link) != expected_ident
        ):
            return False
        os.unlink(target.name, dir_fd=dir_fd)
        return True
    except OSError:
        return False
    finally:
        os.close(dir_fd)

KNOWN_REPLACED_IDS = ("folio", "org.gnome.Nautilus")
DOCK_RECORD_MAX = 1024

def dock_id(pin):
    return pin[:-len(".desktop")] if pin.endswith(".desktop") else pin

def recorded_replaced_manager():
    xdg_state = os.environ.get("XDG_STATE_HOME") or ""
    state_home = Path(xdg_state) if os.path.isabs(xdg_state) else (Path.home() / ".local/state")
    raw = read_regular_bounded(state_home / "flea/default-dock.txt", DOCK_RECORD_MAX)
    if raw is None:
        return None
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return None
    # Only pre-0.7.0 2-line records authorize legacy desktop icon migration or removal;
    # 0.7.0+ records append `legacy-icon=none` on line 3 and pending co-pins have 3+ lines.
    lines = text[:-1].split("\n") if text.endswith("\n") else text.split("\n")
    if len(lines) != 2 or lines[0] != DEFAULT_MARK:
        return None
    app_id = dock_id(lines[1])
    return app_id if app_id in KNOWN_REPLACED_IDS else None

def read_regular_follow(path, limit):
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
    except OSError:
        return None
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode) or st.st_size > limit:
            return None
        chunks, total = [], 0
        with os.fdopen(fd, "rb") as handle:
            fd = -1
            while total <= limit:
                chunk = handle.read(min(65536, limit - total + 1))
                if not chunk:
                    break
                chunks.append(chunk)
                total += len(chunk)
        return b"".join(chunks) if total <= limit else None
    except OSError:
        return None
    finally:
        if fd != -1:
            os.close(fd)

def desktop_entry_icon(text):
    section = ""
    for raw_line in split_lines_lf(text):
        line, _ = split_line_ending(raw_line)
        trimmed = line.strip(" \t")
        header = section_header(trimmed)
        if header is not None:
            section = header
            continue
        if section != "Desktop Entry" or trimmed.startswith("#"):
            continue
        if "=" in trimmed:
            key, val = trimmed.split("=", 1)
            if key.strip(" \t") == "Icon":
                icon = val.strip(" \t")
                return icon if valid_icon(icon) else None
    return None

def effective_user_data_home():
    xdg_data_home = os.environ.get("XDG_DATA_HOME") or ""
    if xdg_data_home:
        return Path(xdg_data_home) if os.path.isabs(xdg_data_home) else None
    home = os.environ.get("HOME") or ""
    return (Path(home) / ".local/share") if os.path.isabs(home) else None

def same_user_data_root(root):
    user_data = effective_user_data_home()
    if user_data is None:
        return False
    try:
        st_root = os.stat(root)
        st_user = os.stat(user_data)
    except OSError:
        return False
    return (
        stat.S_ISDIR(st_root.st_mode)
        and stat.S_ISDIR(st_user.st_mode)
        and os.path.samestat(st_root, st_user)
    )

def resolve_replaced_icon(app_id):
    if not app_id:
        return None
    data_home = effective_user_data_home()
    if data_home is None:
        return None
    xdg_data_dirs = [d for d in (os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share").split(":") if d]
    roots = [data_home] + [Path(d) for d in xdg_data_dirs]
    for root in roots:
        candidate = root / "applications" / f"{app_id}.desktop"
        try:
            os.stat(candidate)
        except (FileNotFoundError, NotADirectoryError):
            continue
        except OSError:
            return app_id
        raw = read_regular_follow(candidate, DESKTOP_BASE_MAX)
        if raw is None:
            return app_id
        try:
            icon = desktop_entry_icon(raw.decode("utf-8"))
        except UnicodeDecodeError:
            return app_id
        return icon if icon else app_id
    return app_id

def valid_icon(value):
    if not value or len(value.encode("utf-8")) > ICON_NAME_MAX:
        return False
    return not any(
        unicodedata.category(c) == "Cc" or c in ("\u2028", "\u2029")
        for c in value
    )

expected_legacy_icon = resolve_replaced_icon(recorded_replaced_manager())

owned = {}
raw_manifest = read_regular_bounded(manifest, MANIFEST_MAX)
if raw_manifest is not None:
    try:
        owned = json.loads(raw_manifest.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        pass
owned = owned if isinstance(owned, dict) else {}

def digest(data):
    return hashlib.sha256(data).hexdigest()

def strip_route_a_override(data):
    if expected_legacy_icon is None or data is None or len(data) > DESKTOP_MARKED_MAX:
        return None
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return None
    lines = split_lines_lf(text)
    if not lines or lines[0] not in (DEFAULT_MARK + "\n", LEGACY_ICON_MARK + "\n"):
        return None
    out, section, found = [], "", None
    for line in lines[1:]:
        raw, end = split_line_ending(line)
        header = section_header(raw)
        if header is not None:
            section = header
        if found is None and section == "Desktop Entry" and raw.startswith("Icon="):
            icon = raw[len("Icon="):]
            if not valid_icon(icon) or icon != expected_legacy_icon:
                return None
            out.append(f"Icon={DEFAULT_ICON}{end}")
            found = icon
        else:
            out.append(line)
    if found is None:
        return None
    restored = "".join(out).encode("utf-8")
    return (restored, found) if len(restored) <= DESKTOP_BASE_MAX else None

def strip_icon_override(data):
    if expected_legacy_icon is None or len(data) > DESKTOP_MARKED_MAX:
        return None
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return None
    lines = split_lines_lf(text)
    out, section, found, idx = [], "", None, 0
    while idx < len(lines):
        raw, _ = split_line_ending(lines[idx])
        header = section_header(raw)
        if header is not None:
            section = header
        if raw == ICON_MARK:
            if section != "Desktop Entry" or found is not None or idx + 1 >= len(lines):
                return None
            next_raw, next_end = split_line_ending(lines[idx + 1])
            if not next_raw.startswith("Icon="):
                return None
            icon = next_raw[len("Icon="):]
            if not valid_icon(icon) or icon != expected_legacy_icon:
                return None
            out.append(f"Icon={DEFAULT_ICON}{next_end}")
            found = icon
            idx += 2
        else:
            out.append(lines[idx])
            idx += 1
    if found is None:
        return None
    restored = "".join(out).encode("utf-8")
    return (restored, found) if len(restored) <= DESKTOP_BASE_MAX else None

# A file is the installer's while it matches the recorded digest (or with Flea's legacy inline dock icon override stripped).
def inspect_owned(name):
    target = parent / name
    expected = owned.get(name)
    limit = DESKTOP_MARKED_MAX if name == DESKTOP_REL else OWNED_FILE_MAX
    snap = read_regular_snapshot(target, limit)
    if snap is None:
        return (False, None, None, None)
    raw, ident = snap
    if not isinstance(expected, str):
        return (False, ident, raw, None)
    if expected == digest(raw):
        return (True, ident, raw, None)
    if name == DESKTOP_REL:
        stripped = strip_icon_override(raw)
        if stripped is not None and expected == digest(stripped[0]):
            return (True, ident, raw, stripped)
    return (False, ident, raw, None)

def atomic_write(target, data, mode_bits=None, expected_snapshot=None, require_absent=False):
    # Random O_EXCL temp file in the destination folder so a planted symlink is never followed.
    fd, tmp = tempfile.mkstemp(dir=target.parent, prefix=f".{target.name}.", suffix=".tmp")
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
        if mode_bits is not None:
            os.chmod(tmp, mode_bits)
        if expected_snapshot is not None:
            ident, expected_raw, limit = expected_snapshot
            if not matches_snapshot(target, ident, expected_raw, limit):
                os.unlink(tmp)
                return False
        elif require_absent:
            if os.path.lexists(target):
                os.unlink(tmp)
                return False
        os.replace(tmp, target)
        return True
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise

def unlink_if_unchanged(target, ident, expected_raw, limit):
    if not matches_snapshot(target, ident, expected_raw, limit):
        return False
    try:
        os.unlink(target)
        return True
    except FileNotFoundError:
        return False

def save():
    atomic_write(manifest, (json.dumps(owned, sort_keys=True) + "\n").encode("utf-8"))

ASCII_PRINTABLE_MIN = 32
ASCII_DEL = 127

# Sample input: /home/a b/.local/bin/flea is written "/home/a b/.local/bin/flea"; a quote, dollar, backtick, backslash or percent cannot be.
def quoted(path):
    if any(c in '"`$\\%' or ord(c) < ASCII_PRINTABLE_MIN or ord(c) == ASCII_DEL for c in path):
        return None
    plain = all(c.isascii() and (c.isalnum() or c in "/._+@,:=-") for c in path)
    return path if plain else f'"{path}"'

wanted = {}
places = {
    "com.thisisgm.flea.desktop": "applications",
    "com.thisisgm.flea.svg": "icons/hicolor/scalable/apps",
    "com.thisisgm.flea-logo.svg": "icons/hicolor/scalable/apps",
    "com.thisisgm.flea.metainfo.xml": "metainfo",
    "flea.portal": "xdg-desktop-portal/portals",
    "org.freedesktop.impl.portal.desktop.flea.service": "dbus-1/services",
    "com.thisisgm.flea.FileManager1.service": "dbus-1/services",
}
helpers, launcher = quoted(f"{current}/lib/flea"), quoted(f"{bin_dir}/flea")
# Sample input: Exec=/usr/lib/flea/flea-portal -> Exec=<current>/lib/flea/flea-portal
for name, folder in places.items() if mode == "install" else ():
    packaged = Path(source) / name
    # Without a helper path D-Bus can start, the portal and its service are left out together.
    if packaged.is_symlink() or not packaged.is_file() or (helpers is None and folder.startswith(("dbus", "xdg"))):
        continue
    lines = []
    skipped = False
    for line in split_lines_lf(packaged.read_text(encoding="utf-8")):
        if line.startswith("Exec=flea ") and name.endswith(".desktop") and launcher:
            line = line.replace("Exec=flea ", f"Exec={launcher} ", 1)
        elif line.startswith("Exec=") and name.endswith(".service"):
            value = split_line_ending(line[len("Exec="):])[0]
            base = value.rsplit("/", 1)[-1]
            if (not value.startswith("/") or base in ("", ".", "..")
                    or any(c.isspace() or ord(c) < ASCII_PRINTABLE_MIN or ord(c) == ASCII_DEL for c in value)):
                print(f"flea installer: skipped {name}, Exec is not one absolute path: {value!r}", file=sys.stderr)
                skipped = True
                break
            rewritten = quoted(current + "/lib/flea/" + base)
            if rewritten is None:
                print(f"flea installer: skipped {name}, Exec cannot be quoted: {value!r}", file=sys.stderr)
                skipped = True
                break
            line = f"Exec={rewritten}\n"
        # flea --default writes the user's own FileManager1 registration; until then this one answers only its own name.
        elif line.startswith("Name=") and name.endswith("FileManager1.service"):
            line = "Name=com.thisisgm.flea.FileManager1\n"
        lines.append(line)
    if skipped:
        continue
    wanted[f"{folder}/{name}"] = "".join(lines).encode("utf-8")
if "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service" not in wanted:
    wanted.pop("xdg-desktop-portal/portals/flea.portal", None)
def build_desktop_bases(packaged_path, launcher_q, current_bin_q):
    bases = set()
    raw = read_regular_follow(packaged_path, DESKTOP_BASE_MAX)
    if raw is None:
        return bases
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return bases
    bases.add(raw)
    lines = split_lines_lf(text)
    for repl in (launcher_q, current_bin_q):
        if not repl:
            continue
        rewritten = "".join(
            line.replace("Exec=flea ", f"Exec={repl} ", 1) if line.startswith("Exec=flea ") else line
            for line in lines
        ).encode("utf-8")
        if len(rewritten) <= DESKTOP_BASE_MAX:
            bases.add(rewritten)
    return bases

def bundled_packaged_desktop(packaged_path):
    raw = read_regular_follow(packaged_path, DESKTOP_BASE_MAX)
    if raw is None or has_default_mark(raw):
        return set()
    try:
        raw.decode("utf-8")
    except UnicodeDecodeError:
        return set()
    return {raw}

def system_packaged_desktops():
    bases = set()
    xdg_data_dirs = [d for d in (os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share").split(":") if d]
    for d in xdg_data_dirs:
        raw = read_regular_follow(Path(d) / DESKTOP_REL, DESKTOP_BASE_MAX)
        if raw is not None and not has_default_mark(raw):
            bases.add(raw)
    return bases

prev_desktop_digest = owned.get(DESKTOP_REL) if isinstance(owned.get(DESKTOP_REL), str) else None
parent_installed_desktop = (
    read_regular_bounded(parent / DESKTOP_REL, DESKTOP_BASE_MAX) if mode == "remove" else None
)
install_desktop_bases = (
    bundled_packaged_desktop(Path(source) / "com.thisisgm.flea.desktop")
    | system_packaged_desktops()
    if mode == "install"
    else set()
)
parent_desktop_state = None
for name in sorted(set(owned) - set(wanted)):
    target = parent / name
    limit = DESKTOP_MARKED_MAX if name == DESKTOP_REL else OWNED_FILE_MAX
    is_ours, ident, raw, _ = inspect_owned(name)
    link_ident = None if is_ours else omarchy_icon_symlink_identity(target, name)
    if is_ours:
        if unlink_if_unchanged(target, ident, raw, limit):
            if name == DESKTOP_REL:
                parent_desktop_state = "removed"
        elif os.path.lexists(target):
            print(f"flea installer: left {target} in place, changed concurrently", file=sys.stderr)
            if name == DESKTOP_REL:
                parent_desktop_state = "skip"
        elif name == DESKTOP_REL:
            parent_desktop_state = "removed"
    elif link_ident is not None:
        if not unlink_omarchy_icon_symlink(target, name, link_ident) and os.path.lexists(target):
            print(f"flea installer: left {target} in place, changed concurrently", file=sys.stderr)
    elif os.path.lexists(target):
        print(f"flea installer: left {target} in place, Flea did not write it", file=sys.stderr)
        if name == DESKTOP_REL:
            parent_desktop_state = (raw, ident) if ident is not None else "skip"
    elif name == DESKTOP_REL:
        parent_desktop_state = "removed"
    owned.pop(name)
    save()
for name, data in wanted.items():
    target = parent / name
    limit = DESKTOP_MARKED_MAX if name == DESKTOP_REL else OWNED_FILE_MAX
    if name == DESKTOP_REL and len(data) > DESKTOP_BASE_MAX:
        print(
            f"flea installer: skipped {target}, rewritten desktop entry exceeds {DESKTOP_BASE_MAX} bytes",
            file=sys.stderr,
        )
        continue
    is_ours, ident, raw, _ = inspect_owned(name)
    if os.path.lexists(target) and not is_ours:
        if isinstance(owned.get(name), str) and omarchy_icon_symlink_identity(target, name) is not None:
            owned[name] = digest(data)
            save()
            continue
        if name == DESKTOP_REL:
            stripped_a = strip_route_a_override(raw)
            verified_a = (
                stripped_a is not None
                and same_user_data_root(parent)
                and (
                    stripped_a[0] in install_desktop_bases
                    or (prev_desktop_digest is not None and digest(stripped_a[0]) == prev_desktop_digest)
                )
            )
            if verified_a:
                print(
                    f"flea installer: left {target} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
                    file=sys.stderr,
                )
            else:
                print(f"flea installer: left {target} in place, Flea did not write it", file=sys.stderr)
        else:
            print(f"flea installer: left {target} in place, Flea did not write it", file=sys.stderr)
        continue
    on_disk = data
    target.parent.mkdir(parents=True, exist_ok=True)
    if not atomic_write(
        target,
        on_disk,
        0o644,
        expected_snapshot=(ident, raw, limit) if is_ours else None,
        require_absent=not is_ours,
    ):
        print(f"flea installer: left {target} in place, changed concurrently", file=sys.stderr)
        continue
    owned[name] = digest(data)
    save()
# A flea --default FileManager1 or desktop icon override that points into this install would dangle after uninstall.
if mode == "remove":
    effective_data = effective_user_data_home()
    remove_roots = [parent]
    if effective_data is not None and not same_user_data_root(parent):
        user_data = Path(os.path.realpath(effective_data))
        if user_data != parent:
            remove_roots.append(user_data)
    launcher_path = Path(bin_dir) / "flea"
    launcher_ours = False
    if launcher_path.is_symlink():
        try:
            raw_link = os.readlink(launcher_path)
            resolved_link = os.path.normpath(
                raw_link if os.path.isabs(raw_link) else os.path.join(launcher_path.parent, raw_link)
            )
            launcher_ours = (
                resolved_link == f"{current}/bin/flea"
                or resolved_link.startswith(f"{data_dir}/versions/")
            )
        except OSError:
            launcher_ours = False

    def desktop_exec_program(lines):
        section = ""
        for entry_line in lines:
            raw, _ = split_line_ending(entry_line)
            header = section_header(raw)
            if header is not None:
                section = header
                continue
            if section == "Desktop Entry" and raw.startswith("Exec="):
                rest = raw[len("Exec="):].strip(" \t")
                if rest.startswith('"'):
                    end = rest.find('"', 1)
                    return rest[1:end] if end != -1 else ""
                return rest.split(None, 1)[0] if rest else ""
        return ""

    for root in remove_roots:
        service = root / "dbus-1/services" / "org.freedesktop.FileManager1.service"
        service_snap = read_regular_snapshot(service, SERVICE_MAX)
        if service_snap is not None:
            raw_service, service_ident = service_snap
            text = raw_service.decode("utf-8", errors="replace")
            svc_lines = [split_line_ending(l)[0] for l in split_lines_lf(text)]
            line = next((l for l in svc_lines if l.startswith("Exec=")), "")
            target = line[len("Exec="):]
            if len(target) >= 2 and target.startswith('"') and target.endswith('"'):
                target = target[1:-1]
            if DEFAULT_MARK in svc_lines and target.startswith(f"{current}/"):
                if unlink_if_unchanged(service, service_ident, raw_service, SERVICE_MAX):
                    for folder in (service.parent, service.parent.parent):
                        try:
                            folder.rmdir()
                        except OSError:
                            break
        desktop = root / DESKTOP_REL
        if root == parent and parent_desktop_state in ("removed", "skip"):
            desktop_snap = None
        elif root == parent and isinstance(parent_desktop_state, tuple):
            desktop_snap = (
                parent_desktop_state
                if matches_snapshot(desktop, parent_desktop_state[1], parent_desktop_state[0], DESKTOP_MARKED_MAX)
                else read_regular_snapshot(desktop, DESKTOP_MARKED_MAX)
            )
        else:
            desktop_snap = read_regular_snapshot(desktop, DESKTOP_MARKED_MAX)
        if desktop_snap is not None:
            raw_desktop, desk_ident = desktop_snap
            stripped_a = strip_route_a_override(raw_desktop)
            if stripped_a is not None:
                remove_bases = build_desktop_bases(
                    Path(current) / "share/flea/packaging/com.thisisgm.flea.desktop",
                    launcher,
                    quoted(f"{current}/bin/flea"),
                )
                if parent_installed_desktop is not None:
                    remove_bases.add(parent_installed_desktop)
                desk_lines = split_lines_lf(raw_desktop.decode("utf-8"))
                prog = desktop_exec_program(desk_lines)
                points_here = prog.startswith(f"{current}/") or (
                    launcher_ours and prog == f"{bin_dir}/flea"
                )
                verified_base = (
                    stripped_a[0] in remove_bases
                    or (prev_desktop_digest is not None and digest(stripped_a[0]) == prev_desktop_digest)
                )
                if points_here and verified_base:
                    if unlink_if_unchanged(desktop, desk_ident, raw_desktop, DESKTOP_MARKED_MAX):
                        try:
                            desktop.parent.rmdir()
                        except OSError:
                            pass
if not owned:
    manifest.unlink(missing_ok=True)
PY
}

[[ ! -L $data_dir && ! -L $versions ]] || fail "refusing a symlink at $data_dir or $versions"
if ! $uninstall || ! absent "$data_dir"; then
    mkdir -p -- "$data_dir"
    exec {lock_fd}<"$data_dir"
    flock "$lock_fd"
    [[ ! -L $versions ]] || fail "refusing a symlink at $versions"
fi
if $uninstall; then
    desktop_files remove || printf 'flea installer: desktop files were left in %s\n' "$data_parent" >&2
    # Sample input: bin/flea points to ../share/flea/current/bin/flea.
    for program in flea flea-gui flea-airdrop; do
        if managed_launcher "$program"; then
            unlink -- "$bin_dir/$program"
        fi
    done
    if managed_current; then
        unlink -- "$current"
    fi
    # Sample input: share/flea/versions/0.4.4/.flea-install-meta.
    for installed in "$versions"/*; do
        if [[ ! -L $installed && ${installed##*/} =~ $version_pattern && -f $installed/.flea-install-meta ]]; then
            discard "$installed" .flea-install-meta
        fi
    done
    if [[ -d $versions ]]; then
        rmdir --ignore-fail-on-non-empty -- "$versions"
    fi
    printf 'Uninstalled standalone Flea from %s\n' "$data_dir"
    exit
fi

absent "$current" || managed_current || fail "refusing to replace $current"
umask 022
stage=$(mktemp -d "$data_dir/.flea-install.XXXXXX")
: > "$stage/.flea-install-stage"
pending=
publish_started=false
created_launchers=()
cleanup() {
    local program
    if ! $publish_started || [[ -L $stage/current ]]; then
        # Sample input: flea was linked before a failure publishing current.
        for program in "${created_launchers[@]}"; do
            if managed_launcher "$program"; then
                unlink -- "$bin_dir/$program"
            fi
        done
        if [[ $pending ]]; then
            discard "$pending" .flea-install-meta
        fi
    fi
    discard "$stage" .flea-install-stage
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

download() {
    [[ $1 == https://* ]] || fail "download URL must start with https://"
    local status=0
    curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --connect-timeout "$CONNECT_TIMEOUT_SEC" --max-time "$DOWNLOAD_TIMEOUT_SEC" \
        --speed-limit "$MIN_TRANSFER_SPEED_BPS" --speed-time "$STALL_TIMEOUT_SEC" \
        --output "$2" -- "$1" || status=$?
    (( status != CURL_TIMEOUT_STATUS )) || fail "download timed out: $1"
    (( status == 0 )) || fail "download failed: $1"
}

if [[ $feed ]]; then
    download "$feed" "$stage/feed.json"
    # Sample input: {"version":"0.4.4","tag_name":"v0.4.4","channel":"stable"}
    if ! version=$(python3 -I - "$stage/feed.json" "$channel" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as source:
    feed = json.load(source)
version = feed.get("version")
if not isinstance(version, str) or feed.get("tag_name") != "v" + version or feed.get("channel") != sys.argv[2]:
    sys.exit("invalid release feed")
print(version)
PY
    ); then
        fail "could not read $channel release feed"
    fi
    pattern=$stable_pattern
    if [[ $channel == nightly ]]; then
        pattern=$nightly_pattern
    fi
    [[ $version =~ ^($pattern)$ ]] || fail "invalid $channel version in release feed"
    release="$base/download/v$version"
fi

download "$release/SHASUMS256.txt" "$stage/SHASUMS256.txt"
archive_pattern="^flea-v$stable_pattern-linux-${arch}[.]tar[.]gz$"
if [[ $version ]]; then
    archive_pattern="^flea-v${version//./[.]}-linux-${arch}[.]tar[.]gz$"
fi
# Sample input: <64 hex digits>  flea-v0.4.4-linux-x86_64.tar.gz
entry=
matches=0
while IFS= read -r line || [[ $line ]]; do
    read -r _sum name _rest <<< "$line"
    if [[ ${name#\*} =~ $archive_pattern ]]; then
        entry=$line
        matches=$((matches + 1))
    fi
done < "$stage/SHASUMS256.txt"
checksum_pattern='^([a-fA-F0-9]{64}) [ *](flea-v[0-9a-zA-Z._-]+[.]tar[.]gz)$'
[[ $matches == 1 && $entry =~ $checksum_pattern ]] ||
    fail "SHASUMS256.txt must contain exactly one valid checksum for the selected $arch tarball"
digest=${BASH_REMATCH[1],,}
archive=${BASH_REMATCH[2]}
version=${archive#flea-v}
version=${version%-linux-"$arch".tar.gz}
download "$base/download/v$version/$archive" "$stage/$archive"
(
    cd "$stage"
    printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --strict -
) || fail "SHA-256 verification failed for $archive"

destination="$versions/$version"
if absent "$destination"; then
    python3 -I - "$stage" "$archive" "flea-$version-linux-$arch" <<'PY'
import os
from pathlib import Path
import sys
import tarfile

MAX_ARCHIVE_MEMBERS = 4096
MAX_ARCHIVE_BYTES = 256 * 1024 * 1024
MAX_EXTENDED_HEADER_BYTES = 4096
EXTRACT_CHUNK_BYTES = 64 * 1024

class ReleaseMember(tarfile.TarInfo):
    def _proc_member(self, bundle):
        extended = (self.type in (tarfile.GNUTYPE_LONGNAME, tarfile.XHDTYPE)
                    and self.offset == bundle.offset and 0 <= self.size <= MAX_EXTENDED_HEADER_BYTES)
        if not (self.isdir() or self.type in (tarfile.REGTYPE, tarfile.AREGTYPE) or extended):
            sys.exit(f"flea installer: unexpected archive member {self.name!r}")
        return super()._proc_member(bundle)

    def _refuse_sparse(self, *_):
        sys.exit(f"flea installer: unexpected sparse archive member {self.name!r}")

    _proc_gnusparse_00 = _proc_gnusparse_01 = _proc_gnusparse_10 = _refuse_sparse

stage, archive, root = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
unpacked = stage / "unpacked"
unpacked.mkdir()
total_bytes = actual_bytes = 0
seen = set()
with tarfile.open(stage / archive, "r|gz", tarinfo=ReleaseMember) as bundle:
    # Sample input: a regular file named flea-0.4.4-linux-x86_64/flea.
    for member_count, member in enumerate(bundle, 1):
        if member_count > MAX_ARCHIVE_MEMBERS:
            sys.exit("flea installer: archive exceeds member limit")
        parts = member.name.split("/")
        if (parts[0] != root or any(part in ("", ".", "..") for part in parts)
                or not (member.isdir() or member.isfile()) or member.size < 0):
            sys.exit(f"flea installer: unexpected archive member {member.name!r}")
        total_bytes += member.size
        if total_bytes > MAX_ARCHIVE_BYTES:
            sys.exit("flea installer: archive exceeds expanded byte limit")
        target = unpacked.joinpath(*parts)
        if target in seen or target.is_symlink():
            sys.exit(f"flea installer: duplicate or symlinked archive path {member.name!r}")
        seen.add(target)
        if member.isdir():
            target.mkdir(mode=0o755, parents=True, exist_ok=True)
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        mode = 0o755 if member.mode & 0o111 else 0o644
        flags = os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW
        fd = os.open(target, flags, mode)
        written = 0
        with os.fdopen(fd, "wb") as output, bundle.extractfile(member) as payload:
            while chunk := payload.read(EXTRACT_CHUNK_BYTES):
                if actual_bytes + len(chunk) > MAX_ARCHIVE_BYTES:
                    sys.exit("flea installer: archive stream exceeds expanded byte limit")
                count = output.write(chunk)
                actual_bytes += count
                written += count
        if written != member.size:
            sys.exit(f"flea installer: incorrect archive member size for {member.name!r}")

source = unpacked / root
prepared = stage / "version"
bin_dir = prepared / "bin"
share = prepared / "share/flea"
lib = prepared / "lib"
for directory in (bin_dir, share, lib):
    directory.mkdir(parents=True)
(source / "flea").rename(bin_dir / "flea")
for program in ("flea-gui", "flea-airdrop"):
    if (source / program).is_file():
        (source / program).rename(bin_dir / program)
(source / "tools").rename(lib / "flea")
if (source / "flea-airdropd").is_file():
    (source / "flea-airdropd").rename(lib / "flea/flea-airdropd")
# Sample input: ui moves from the release archive root into share/flea/ui.
for name in ("ui", "i18n", "shelf", "packaging", "LICENSE", "THIRD-PARTY-LICENSES.txt"):
    (source / name).rename(share / name)
bundled = source / "examples/plugins"
if bundled.is_dir():
    bundled.rename(share / "plugins")
PY
    printf 'sha256=%s\n' "$digest" > "$stage/version/.flea-install-meta"
    mkdir -p -- "$versions"
    mv -T -- "$stage/version" "$destination"
    pending=$destination
elif [[ -L $destination || -L $destination/.flea-install-meta ||
        ! -f $destination/.flea-install-meta || $(< "$destination/.flea-install-meta") != "sha256=$digest" ]]; then
    fail "refusing to replace existing version directory $destination"
fi

printed=$(timeout "$SMOKE_TIMEOUT_SEC" "$destination/bin/flea" --version) ||
    fail "$destination/bin/flea --version smoke test failed"
[[ $printed == "$version" ]] || fail "--version smoke test expected $version, got '$printed'"

mkdir -p -- "$bin_dir"
# Companion launchers follow the current release when that release ships them.
for program in flea flea-gui flea-airdrop; do
    [[ -f $destination/bin/$program ]] || continue
    launcher="$bin_dir/$program"
    if [[ $(link_target "$launcher" 2>/dev/null || :) == "$current/bin/$program" ]]; then
        continue
    fi
    absent "$launcher" || fail "refusing to replace $launcher"
    target=$(realpath -ms --relative-to="$bin_dir" -- "$current/bin/$program")
    ln -s -- "$target" "$launcher"
    created_launchers+=("$program")
done
ln -s -- "versions/$version" "$stage/current"
publish_started=true
mv -Tf -- "$stage/current" "$current"
for program in flea-gui flea-airdrop; do
    if [[ ! -f $destination/bin/$program ]] && managed_launcher "$program"; then
        unlink -- "$bin_dir/$program"
    fi
done
desktop_files install "$destination/share/flea/packaging" ||
    printf 'flea installer: desktop files could not be written under %s\n' "$data_parent" >&2
printf 'Installed Flea %s. Launch it with %s/flea\n' "$version" "$bin_dir"
