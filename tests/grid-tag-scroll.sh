#!/usr/bin/env bash
. "$(dirname "$0")/headless-commons.sh"
# A folder's first tag grows its Grid tiles and keeps the top row on screen; offscreen, no display or lock.
set -u
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1

if ! command -v qs >/dev/null; then
    echo "FAIL grid-tag-scroll.sh: qs is not installed"
    exit 1
fi

test_root=$(mktemp -d "$FIXTURE_ROOT/flea-grid-tag-scroll-XXXXXX") || exit 1
case $test_root in
    /*/*) ;;
    *) echo "FAIL grid-tag-scroll.sh: mktemp returned a relative or empty path"; exit 1 ;;
esac
sandbox_require "$test_root" || exit 1
: > "$test_root/$SANDBOX_MARKER" || exit 1
cleanup() { sandbox_remove "$test_root"; }
trap cleanup EXIT

mkdir -p "$test_root/config" "$test_root/home" "$test_root/state" "$test_root/cache" "$test_root/runtime" || exit 1
chmod 700 "$test_root/runtime" || exit 1
# The probe imports ui/ as Flea, and ui/'s qs.Commons resolves against this root, as it does from ui/boot.
ln -s "$PWD/ui" "$test_root/config/flea" || exit 1
headless_commons "$test_root" || exit 1
ln -s "$(readlink -f ui/boot/Ui)" "$test_root/config/Ui" || exit 1
cp tests/grid-tag-scroll.qml "$test_root/config/shell.qml" || exit 1

output=$(env -u DISPLAY -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE \
    HOME="$test_root/home" XDG_STATE_HOME="$test_root/state" XDG_CACHE_HOME="$test_root/cache" \
    XDG_RUNTIME_DIR="$test_root/runtime" FLEA_BIN=/bin/true \
    QT_QPA_PLATFORM=offscreen QT_QPA_PLATFORMTHEME=generic QT_FORCE_STDERR_LOGGING=1 QT_SCALE_FACTOR=1 \
    timeout 20 qs -p "$test_root/config" 2>&1)
qs_status=$?

# Sample input: "GRIDTAG PASS compact chooser keeps its top row"; four checks at each of four densities.
passes=$(printf '%s\n' "$output" | grep -c 'GRIDTAG PASS')
# Sample input: "GRIDTAG FAIL compact chooser keeps its top row: 600 +10 then 618 +8".
failures=$(printf '%s\n' "$output" | grep -c 'GRIDTAG FAIL')
receipts=$(printf '%s\n' "$output" | grep -c 'GRIDTAG DONE')
if [ "$qs_status" -ne 143 ] || [ "$passes" -ne 16 ] || [ "$failures" -ne 0 ] || [ "$receipts" -ne 1 ]; then
    printf 'FAIL grid-tag-scroll.sh: qs_exit=%s passes=%s failures=%s receipts=%s\n' "$qs_status" "$passes" "$failures" "$receipts"
    printf '%s\n' "$output"
    exit 1
fi
printf '%s\n' "$output" | grep -o 'GRIDTAG \(PASS\|DONE\).*'
