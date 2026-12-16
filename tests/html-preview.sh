#!/usr/bin/env bash
# Drive the real backend HTML renderer and verify its sandbox and output.
set -uo pipefail
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1
for tool in qml6 magick python3; do
    command -v "$tool" >/dev/null || { printf 'FAIL html-preview: %s is required\n' "$tool"; exit 1; }
done
bin=${FLEA_BIN:-$PWD/target/debug/flea}
[ -x "$bin" ] || { printf 'FAIL html-preview: no backend %s\n' "$bin"; exit 1; }
test_root=$(mktemp -d "$FIXTURE_ROOT/flea-html-preview.XXXXXXXX") || exit 1
[ -n "$test_root" ] && [[ "$test_root" = /* ]] || exit 1
: > "$test_root/.flea-test-sandbox"
cleanup() { sandbox_remove "$test_root"; }
trap cleanup EXIT
mkdir -p "$test_root"/{fixture,home,state/flea,cache,runtime} || exit 1
chmod 700 "$test_root/runtime" || exit 1
printf '{}\n' > "$test_root/state/flea/ui.json"
magick -size 32x32 xc:'#12ab34' "$test_root/fixture/local.png" || exit 1
magick -size 32x32 xc:'#3412ab' "$test_root/outside.png" || exit 1
magick -size 32x32 xc:'#ab1234' "$test_root/remote.png" || exit 1
ln -s ../outside.png "$test_root/fixture/escape.png" || exit 1
python3 tests/html-fixture.py "$test_root/fixture" || exit 1
cp "$test_root/fixture/notes.md" "$test_root/fixture/other.md" || exit 1
python3 tests/html-specimen.py "$test_root/specimen" || exit 1
cp "$test_root/specimen/index.html" "$test_root/fixture/board.html" || exit 1
mkdir -p "$test_root/cache #?"
export HOME="$test_root/home" XDG_STATE_HOME="$test_root/state" XDG_CACHE_HOME="$test_root/cache #?"
export XDG_RUNTIME_DIR="$test_root/runtime"
python3 tests/html-engine.py "$bin" "$test_root" || exit 1
printf 'html-preview: backend isolation passed\n'
