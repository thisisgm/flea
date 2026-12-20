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
import sys
import tempfile

mode, parent, data_dir, source, bin_dir, current = sys.argv[1:]
parent, manifest = Path(parent), Path(data_dir) / "desktop-files.json"
owned = {}
if manifest.is_file() and not manifest.is_symlink():
    try:
        owned = json.loads(manifest.read_text(encoding="utf-8"))
    except ValueError:
        pass
owned = owned if isinstance(owned, dict) else {}

def digest(data):
    return hashlib.sha256(data).hexdigest()

# A file is the installer's only while it still holds exactly what the installer wrote.
def ours(name):
    if name not in owned:
        return False
    target = parent / name
    return not target.is_symlink() and target.is_file() and owned.get(name) == digest(target.read_bytes())

def atomic_write(target, data, mode_bits=None):
    # Random O_EXCL temp file in the destination folder so a planted symlink is never followed.
    fd, tmp = tempfile.mkstemp(dir=target.parent, prefix=f".{target.name}.", suffix=".tmp")
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
        if mode_bits is not None:
            os.chmod(tmp, mode_bits)
        os.replace(tmp, target)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise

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
    for line in packaged.read_text(encoding="utf-8").splitlines(keepends=True):
        if line.startswith("Exec=flea ") and name.endswith(".desktop") and launcher:
            line = line.replace("Exec=flea ", f"Exec={launcher} ", 1)
        elif line.startswith("Exec=") and name.endswith(".service"):
            value = line[len("Exec="):].rstrip("\r\n")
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
for name in sorted(set(owned) - set(wanted)):
    target = parent / name
    if ours(name):
        target.unlink()
    elif target.exists() or target.is_symlink():
        print(f"flea installer: left {target} in place, Flea did not write it", file=sys.stderr)
    owned.pop(name)
    save()
for name, data in wanted.items():
    target = parent / name
    if (target.exists() or target.is_symlink()) and not ours(name):
        print(f"flea installer: left {target} in place, Flea did not write it", file=sys.stderr)
        continue
    target.parent.mkdir(parents=True, exist_ok=True)
    atomic_write(target, data, 0o644)
    owned[name] = digest(data)
    save()
# A flea --default FileManager1 override that points into this install would dangle after uninstall.
if mode == "remove":
    user_data = Path(os.environ.get("XDG_DATA_HOME") or (Path.home() / ".local/share"))
    mark = "# Written by `flea --default`; `flea --default off` removes it."
    for root in dict.fromkeys((parent, user_data)):
        service = root / "dbus-1/services" / "org.freedesktop.FileManager1.service"
        if not service.is_file() or service.is_symlink():
            continue
        text = service.read_text(encoding="utf-8", errors="replace")
        line = next((l for l in text.splitlines() if l.startswith("Exec=")), "")
        target = line[len("Exec="):]
        if len(target) >= 2 and target.startswith('"') and target.endswith('"'):
            target = target[1:-1]
        if mark in text.splitlines() and target.startswith(f"{current}/"):
            service.unlink()
            for folder in (service.parent, service.parent.parent):
                try:
                    folder.rmdir()
                except OSError:
                    break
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
