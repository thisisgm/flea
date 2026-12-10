#!/bin/bash
set -euo pipefail
SMOKE_TIMEOUT_SEC=30

usage() {
    cat <<'HELP'
Usage: install.sh [--stable | --nightly] [--version VERSION] [--prefix DIR]
                  [--dry-run] [--uninstall]

Install the latest stable release by default. --version selects an exact release.
Default data: ${XDG_DATA_HOME:-$HOME/.local/share}/flea
Default launchers: ${FLEA_BIN_DIR:-$HOME/.local/bin}
--prefix DIR uses DIR/share/flea and DIR/bin.
--dry-run prints the operation without downloading or writing files.
--uninstall removes the standalone versions and their launchers.

Requires curl, Python 3, GNU coreutils and flock.
FLEA_INSTALL_BASE_URL overrides the GitHub releases root.
FLEA_INSTALL_FEED_URL overrides the selected channel's JSON feed URL.
HELP
}

fail() {
    printf 'flea installer: %s\n' "$*" >&2
    exit 1
}

channel=stable
version=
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

base=${FLEA_INSTALL_BASE_URL:-https://github.com/thisisgm/flea/releases}
base=${base%/}
feed=${FLEA_INSTALL_FEED_URL:-}
release="$base/latest/download"
if [[ $version ]]; then
    release="$base/download/v$version"
elif [[ $channel == nightly || $feed ]]; then
    feed=${feed:-"$base/download/update-feed/$channel.json"}
    release=$feed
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

[[ ! -L $data_dir && ! -L $versions ]] || fail "refusing a symlink at $data_dir or $versions"
if ! $uninstall || ! absent "$data_dir"; then
    mkdir -p -- "$data_dir"
    exec {lock_fd}<"$data_dir"
    flock "$lock_fd"
    [[ ! -L $versions ]] || fail "refusing a symlink at $versions"
fi
if $uninstall; then
    # Sample input: bin/flea points to ../share/flea/current/bin/flea.
    for program in flea flea-gui; do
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
    local protocols='=https'
    case "$1" in
        http://*) protocols='=http,https' ;;
    esac
    curl --disable --fail --silent --show-error --location --proto "$protocols" \
        --proto-redir "$protocols" --output "$2" -- "$1" || fail "download failed: $1"
}

if [[ ! $version && $release == "$feed" ]]; then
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
from pathlib import Path, PurePosixPath
import sys
import tarfile

stage, archive, root = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
unpacked = stage / "unpacked"
unpacked.mkdir()
with tarfile.open(stage / archive, "r:gz") as bundle:
    members = bundle.getmembers()
    # Sample input: flea-0.4.4-linux-x86_64/ui/boot/shell.qml is a regular tar member.
    for member in members:
        parts = PurePosixPath(member.name).parts
        if not parts or parts[0] != root or ".." in parts or not (member.isdir() or member.isfile()):
            sys.exit(f"flea installer: unexpected archive member {member.name!r}")
        member.uid, member.gid = os.getuid(), os.getgid()
        if member.isdir():
            member.mode = 0o755
        else:
            member.mode = 0o755 if member.mode & 0o111 else 0o644
    options = {"filter": "data"} if hasattr(tarfile, "data_filter") else {}
    bundle.extractall(unpacked, members, numeric_owner=True, **options)

source = unpacked / root
prepared = stage / "version"
bin_dir = prepared / "bin"
share = prepared / "share/flea"
lib = prepared / "lib"
for directory in (bin_dir, share, lib):
    directory.mkdir(parents=True)
(source / "flea").rename(bin_dir / "flea")
if (source / "flea-gui").is_file():
    (source / "flea-gui").rename(bin_dir / "flea-gui")
(source / "tools").rename(lib / "flea")
# Sample input: ui moves from the release archive root into share/flea/ui.
for name in ("ui", "i18n", "shelf", "packaging", "LICENSE", "THIRD-PARTY-LICENSES.txt"):
    (source / name).rename(share / name)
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
# Sample input: flea-gui is linked only when the release includes bin/flea-gui.
for program in flea flea-gui; do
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
if [[ ! -f $destination/bin/flea-gui ]] && managed_launcher flea-gui; then
    unlink -- "$bin_dir/flea-gui"
fi
printf 'Installed Flea %s. Launch it with %s/flea\n' "$version" "$bin_dir"
