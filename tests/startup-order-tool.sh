#!/bin/bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
root=$(mktemp -d /tmp/flea-startup-order-test.XXXXXX)
touch "$root/.flea-test-sandbox"
trap '[[ -n "$root" && "$root" == /tmp/flea-startup-order-test.?* && -f "$root/.flea-test-sandbox" ]] && rm -rf -- "$root"' EXIT
mkdir -p "$root/tools" "$root/crates/flea-gui" "$root/bin" "$root/traces" "$root/inherited"
cp "$repo/tools/flea-startup-order" "$root/tools/flea-startup-order"
printf 'must survive\n' > "$root/inherited/sentinel"
printf 'original list\n' > "$root/crates/flea-gui/startup-order.txt"
cat > "$root/bin/nm" <<'SH'
#!/bin/bash
printf '0 T main\n'
SH
cat > "$root/bin/readelf" <<'SH'
#!/bin/bash
printf '  [     0]  rustc version 1.100.0 (0ef1bc386 2026-11-09)\n'
SH
cat > "$root/bin/perf" <<'SH'
#!/bin/bash
set -euo pipefail
case $1 in
  record)
    while [ "$#" -gt 0 ]; do
      # An address filter drops the threads flea-gui spawns, so the recorder traces every thread.
      if [ "$1" = --filter ]; then echo 'record filtered by address' >&2; exit 3; fi
      if [ "$1" = -o ]; then printf 'trace\n' > "$2"; exit 0; fi
      shift
    done
    exit 2
    ;;
  script)
    # Called as: perf script -i TRACE ...; each trace names its own launch so the test sees every one joined.
    [ -s "$3" ] && printf '0 launch_%s (/fixture/flea-gui) => 0 [unknown] (/other)\n' "$(basename "$3" .data)"
    fixture_count=${FLEA_ORDER_TEST_COUNT:-1200}
    for ((fixture_index = 0; fixture_index < fixture_count; fixture_index++)); do
      printf '0 function%s (/fixture/flea-gui) => 0 [unknown] (/other)\n' "$fixture_index"
    done
    printf '0 _RNvMs4_NtCs1a2b_5alloc7raw_vec8grow_one (/fixture/flea-gui) => 0 _RNvXsb_NtB2_4core3fmt (/fixture/flea-gui)\n'
    printf '0 _RNvNtCs4DBIyMs5Nn_5taffy4tree (/fixture/flea-gui) => 0 [unknown] (/other)\n'
    printf '0 _RNvNtCs1a2b_4core9write_str.10126 (/fixture/flea-gui) => 0 [unknown] (/other)\n'
    ;;
  *) exit 2 ;;
esac
SH
touch "$root/bin/flea" "$root/bin/flea-gui"
chmod +x "$root/bin/"* "$root/tools/flea-startup-order"
export TMPDIR="$root/traces" tmp="$root/inherited" PATH="$root/bin:$PATH"
"$root/tools/flea-startup-order" record "$root/bin" /fixture/files
test -f "$root/inherited/sentinel" || { echo 'inherited tmp was deleted' >&2; exit 1; }
test -z "$(find "$root/traces" -mindepth 1 -maxdepth 1 -print)" || { echo 'trace leaked after success' >&2; exit 1; }
grep -qx '# rustc 1.100.0' "$root/crates/flea-gui/startup-order.txt" || { echo 'the list does not name its rustc' >&2; exit 1; }
grep -qxF '_RNvMs*_NtCs*_5alloc7raw_vec8grow_one' "$root/crates/flea-gui/startup-order.txt" || { echo 'an impl number was kept' >&2; exit 1; }
grep -qxF '_RNvXs*_NtB*_4core3fmt' "$root/crates/flea-gui/startup-order.txt" || { echo 'a trait impl number was kept' >&2; exit 1; }
grep -qxF '_RNvNtCs*_5taffy4tree' "$root/crates/flea-gui/startup-order.txt" || { echo 'part of a crate hash was kept' >&2; exit 1; }
grep -qxF '_RNvNtCs*_4core9write_str.*' "$root/crates/flea-gui/startup-order.txt" || { echo 'a link-time copy number was kept' >&2; exit 1; }
for launch in launch_pt1 launch_pt2 launch_pt3; do
  grep -qx "$launch" "$root/crates/flea-gui/startup-order.txt" || { echo "$launch was not joined into the list" >&2; exit 1; }
done
cp "$root/crates/flea-gui/startup-order.txt" "$root/expected-list"
if FLEA_ORDER_TEST_COUNT=2 "$root/tools/flea-startup-order" record "$root/bin" /fixture/files > "$root/refused.log" 2>&1; then
  echo 'a short trace was accepted' >&2
  exit 1
fi
cmp "$root/expected-list" "$root/crates/flea-gui/startup-order.txt"
test -f "$root/inherited/sentinel"
test -z "$(find "$root/traces" -mindepth 1 -maxdepth 1 -print)" || { echo 'trace leaked after refusal' >&2; exit 1; }
cat > "$root/bin/readelf" <<'SH'
#!/bin/bash
printf '  [     0]  GCC: (GNU) 15.2.1 20250813\n'
SH
if "$root/tools/flea-startup-order" record "$root/bin" /fixture/files > "$root/no-rustc.log" 2>&1; then
  echo 'a binary naming no rustc was accepted' >&2
  exit 1
fi
grep -q 'names no rustc version' "$root/no-rustc.log" || { echo 'a binary naming no rustc was refused for another reason' >&2; exit 1; }
cmp "$root/expected-list" "$root/crates/flea-gui/startup-order.txt"
echo 'PASS startup order cleanup: inherited directory preserved, own traces removed, every launch joined, short trace and unnamed rustc refused'
