#!/bin/bash
# The committed Rust keymap must match the generator output from keys.toml.
set -u
cd "$(dirname "$0")/.." || exit 1

probe_dir=$(mktemp -d /tmp/flea-keymap.XXXXXXXX) || exit 1
: > "$probe_dir/.flea-test-sandbox"
tmp=$probe_dir/Keymap.js
cleanup() {
  # The test owns this mktemp root; every deletion must still pass its absolute-path guard.
  case "$probe_dir" in /tmp/flea-keymap.?*) ;; *) return 1 ;; esac
  local path=$probe_dir
  case "$path" in "$probe_dir"|"$probe_dir"/*) [ -f "$probe_dir/.flea-test-sandbox" ] && rm -rf -- "${path:?}" ;; *) return 1 ;; esac
}
trap cleanup EXIT

./tools/flea-keymap-gen "$tmp" --rust "$probe_dir/keys_generated.rs" || { echo "FAIL the generator did not run"; exit 1; }
if ! cmp -s src/keys_generated.rs "$probe_dir/keys_generated.rs"; then
  echo "FAIL src/keys_generated.rs is stale, run ./tools/flea-keymap-gen"
  exit 1
fi
echo "ok   src/keys_generated.rs matches keys.toml"

# SettingsKeys.html says conflicts fail the build, and until now they did not: a second mac ctrl-1
# claiming viewGrid emitted two overlay rows, exited 0, and let the first silently win. The broken
# table is a copy inside the probe dir, so the one this repo ships is never edited to prove this.
conflict=$probe_dir/conflict.toml
cp keys.toml "$conflict"
cat >> "$conflict" <<'CONFLICT'

[[preset]]
name = "mac"
mods = "ctrl"
key = "1"
keys = "ctrl-1"
action = "viewGrid"
label = "grid view"
CONFLICT
if ./tools/flea-keymap-gen "$probe_dir/conflict.js" "$conflict" 2>"$probe_dir/conflict.err"; then
  echo "FAIL the generator accepted a preset claiming ctrl-1 twice"
  exit 1
fi
if grep -q 'the mac preset claims ctrl-1 twice, for viewList and viewGrid' "$probe_dir/conflict.err"; then
  echo "ok   a chord claimed twice inside one preset fails the build, naming both actions"
else
  echo "FAIL the duplicate chord was refused without naming the preset, the chord and both actions:"
  cat "$probe_dir/conflict.err"
  exit 1
fi

# Shared rows bind every frontend, so a scoped one once dropped its frontend and reached the TUI.
scoped=$probe_dir/scoped.toml
for scope in 'frontend = "gui"' 'context = "media"'; do
  cp keys.toml "$scoped"
  printf '\n[[shift]]\nkey = "Insert"\naction = "extendRight"\n%s\n' "$scope" >> "$scoped"
  if ./tools/flea-keymap-gen "$probe_dir/scoped.js" "$scoped" 2>"$probe_dir/scoped.err"; then
    echo "FAIL the generator accepted a shared row scoped by $scope"
    exit 1
  fi
  if ! grep -qF 'a scoped binding belongs in [[preset]]' "$probe_dir/scoped.err"; then
    echo "FAIL the shared row scoped by $scope was refused without saying where it belongs:"
    cat "$probe_dir/scoped.err"
    exit 1
  fi
done
echo "ok   a shared row scoped to a frontend or context fails the build"

legend=$(sed -n 's/^# does   *//p' keys.toml | tr ' ' '\n' | grep -v '^$' | sort -u | tr '\n' ' ')
effects=$(sed -n 's/^does = "\(.*\)"$/\1/p' keys.toml | sort -u | tr '\n' ' ')
# The denominator, because both extractions are sed against a format: shift either line's spelling
# and that side yields nothing, and with both shifted empty equalled empty and this printed ok.
effect_count=$(printf '%s' "$effects" | wc -w)
if [ "$effect_count" -eq 0 ]; then
  echo "FAIL the pointer rows yielded no 'does' value at all, so the legend check compared nothing"
  exit 1
fi
if [ "$legend" = "$effects" ]; then
  echo "ok   the pointer legend names exactly the effects its own rows use"
else
  echo "FAIL the pointer legend reads '$legend' and the rows use '$effects'"
  exit 1
fi
