#!/usr/bin/env bash
# Drive both forms of d through a real X11 Flea window and a private Trash.
set -euo pipefail
cd "$(dirname "$0")/.."
. tools/flea-sandbox-guard

scratch=$(mktemp -d /tmp/flea-x11-held.XXXXXXXX)
FIXTURE_ROOT=$scratch
root=$scratch/fixture
trap 'sandbox_remove "$root"; rmdir -- "$scratch"' EXIT
mkdir -m 700 "$root"
: > "$root/$SANDBOX_MARKER"

export HOME="$root/home" XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data"
export XDG_CACHE_HOME="$root/cache" XDG_STATE_HOME="$root/state" FLEA_UNDO_DIR="$root/undo"
export XDG_RUNTIME_DIR="$root/runtime" FLEA_FRONTEND=gpui
export FLEA_BIN=${FLEA_BIN:-${CARGO_TARGET_DIR:-$PWD/target}/debug/flea}
mkdir -m 700 "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" \
    "$XDG_STATE_HOME" "$FLEA_UNDO_DIR" "$XDG_RUNTIME_DIR"
unset WAYLAND_DISPLAY WAYLAND_SOCKET XMODIFIERS
"$FLEA_BIN" --ui-state '{"view":"list","keys":"default","trashAutoEmpty":false}' >/dev/null

check_keys() {
    set -euo pipefail
    local dir="$1/files" log="$1/window.log" trash="$XDG_DATA_HOME/Trash/files" window
    # Wait until Trash holds this many files, or for the given tenths of a second.
    reaches() {
        local want=$1 tenths=$2
        while ((tenths-- > 0)); do
            [[ $(trashed) != "$want" ]] || return 0
            sleep 0.1
        done
        return 1
    }
    trashed() { find "$trash" -type f 2>/dev/null | wc -l; }
    fail() { printf 'FAIL x11-held-keys: %s\n' "$1" >&2; cat "$log" >&2; exit 1; }

    mkdir "$dir"
    printf 'first\n' > "$dir/a.txt"
    printf 'second\n' > "$dir/b.txt"
    xset r rate 200 20
    "$FLEA_BIN" --gui --select "$dir/a.txt" "$dir" > "$log" 2>&1 &
    pid=$!
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
    window=$(timeout 30s xdotool search --sync --onlyvisible --pid "$pid") || fail 'no window opened'
    xdotool windowfocus --sync "$window"

    # The first pair also shows that the list takes keys, so it is repeated while the folder loads.
    for _ in 1 2 3 4; do
        sleep 1
        xdotool key --delay 60 d d
        ! reaches 1 40 || break
    done
    [[ $(trashed) == 1 ]] || fail "d d moved $(trashed) files to Trash, not 1"
    sleep 1

    xdotool keydown d
    sleep 1
    xdotool keyup d
    ! reaches 2 10 || fail 'a held d moved a file to Trash'

    # The pair must be two new presses: the arm that the hold left behind lapses after 1.5 s.
    sleep 1
    xdotool key --delay 60 d d
    reaches 2 100 || fail 'd d after the hold moved nothing'
    printf 'x11-held-keys: ok, d d moves one file and a held d none\n'
}
export -f check_keys

dbus-run-session -- python3 -B tests/lib/flea_transport_xvfb.py "$root" bash -c 'check_keys "$1"' bash "$root"
