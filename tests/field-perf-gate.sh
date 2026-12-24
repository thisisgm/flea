#!/bin/bash
# Gates tools/flea-field-bench's perf gate on fixture CSVs: a pass, each failure, and the options that select it.
set -u
cd "$(dirname "$0")/.." || exit 1
HARNESS_DIR="$PWD/tools"
bench="$HARNESS_DIR/flea-field-bench"
gate="$HARNESS_DIR/flea_bench_mapped.py"

# The fixture root is a mktemp -d of its own, and its one delete is checked by prefix and marker.
scratch=$(mktemp -d /tmp/flea-perf-gate.XXXXXX) || exit 1
: > "$scratch/.flea-test-sandbox"
trap 'case $scratch in /tmp/flea-perf-gate.?*) [ -f "$scratch/.flea-test-sandbox" ] && rm -rf -- "$scratch" ;; esac' EXIT

fail=0
check() {
  local label="$1" expected="$2" actual="$3"
  if [ "$expected" != "$actual" ]; then
    echo "FAIL $label"; echo "  expected: $expected"; echo "  actual:   $actual"; fail=1
  else
    echo "ok   $label"
  fi
}

# csv NAME ROW...: a results file with the columns the gate reads; rows are id,run,mapped_ms,write_clean,pre_attach_commits.
csv() {
  local out="$scratch/$1.csv"
  shift
  { echo "id,run,mapped_ms,write_clean,pre_attach_commits"; printf '%s\n' "$@"; } > "$out"
}
# verdict NAME OPTION...: the exit code and the last line the gate printed.
verdict() {
  local file="$scratch/$1.csv" text code
  shift
  text=$(python3 -B "$gate" "$@" "$file" 2>&1); code=$?
  printf '%s %s' "$code" "$(printf '%s\n' "$text" | tail -1)"
}

csv good flea,1,180,1,1 flea,2,210,1,1 flea,3,190,1,1 dolphin,1,900,1,7
csv dirty flea,1,180,1,1 flea,2,950,0,1 flea,3,190,1,1 flea,2,185,1,1
csv slow flea,1,199,1,1 flea,2,201,1,1 flea,3,260,1,1
csv commits flea,1,180,1,1 flea,2,180,1,2
csv unmapped flea,1,180,1,1 flea,2,-,1,1
csv others dolphin,1,100,1,1
printf 'id,run,mapped_ms,write_clean\nflea,1,150,1\n' > "$scratch/uncounted.csv"
printf 'id,run,mapped_ms\n\xff\xfe\n' > "$scratch/badutf8.csv"

check "a median under the limit passes" "0 PERF GATE PASS: flea" "$(verdict good --max-mapped-ms 200 --require-single-commit)"
check "a median equal to the limit passes" "0 PERF GATE PASS: flea" "$(verdict good --max-mapped-ms 190)"
check "a row the write guard refused does not count" "0 PERF GATE PASS: flea" "$(verdict dirty --max-mapped-ms 186)"
check "a median over the limit fails" "1 PERF GATE FAIL: flea: median mapped_ms 201 is over the 200 ms limit" "$(verdict slow --max-mapped-ms 200)"
check "a second commit before attach fails" "1 PERF GATE FAIL: flea: pre_attach_commits is not 1 (run 2: 2)" "$(verdict commits --require-single-commit)"
check "the commit count is read only when asked" "0 PERF GATE PASS: flea" "$(verdict commits --max-mapped-ms 200)"
check "a run that never mapped fails" "1 PERF GATE FAIL: flea: no mapped_ms in run 2" "$(verdict unmapped --max-mapped-ms 200)"
check "no flea row fails" "1 PERF GATE FAIL: $scratch/others.csv has no write-clean row for flea" "$(verdict others --max-mapped-ms 200)"
check "a CSV without the column fails closed when required" \
  "1 PERF GATE FAIL: flea: pre_attach_commits was required but this CSV does not measure it" \
  "$(verdict uncounted --require-single-commit)"
check "an undecodable CSV fails cleanly without traceback" "1 1" \
  "$(out=$(python3 -B "$gate" --max-mapped-ms 200 "$scratch/badutf8.csv" 2>&1); rc=$?; printf '%s %s' "$rc" "$(printf '%s\n' "$out" | grep -c '^PERF GATE FAIL:')")"

options=$(sed -n '/^# perf gate options begin$/,/^# perf gate options end$/p' "$bench")
ending=$(sed -n '/^# perf gate begin$/,/^# perf gate end$/p' "$bench")
[ -n "$options" ] && [ -n "$ending" ] || { echo "FAIL: no perf gate blocks in $bench"; exit 1; }
# bench_case LIMIT ARG...: the bench's own option block, then its own ending, in one subshell.
bench_case() {
  ( FLEA_BENCH_MAX_MAPPED_MS=$1; shift
    fail() { printf 'refused: %s\n' "$*" >&2; exit 3; }
    eval "$options"
    eval "$ending" ) > "$scratch/out" 2>&1
  printf '%s' "$?"
}
check "without an option the bench gates nothing" 0 "$(bench_case "" "$scratch/slow.csv")"
check "--max-mapped-ms passes a fast run" 0 "$(bench_case "" --max-mapped-ms 200 "$scratch/good.csv")"
check "--max-mapped-ms fails a slow run" 3 "$(bench_case "" --max-mapped-ms=200 "$scratch/slow.csv")"
check "FLEA_BENCH_MAX_MAPPED_MS fails a slow run" 3 "$(bench_case 200 "$scratch/slow.csv")"
check "--require-single-commit is refused by the bench until it records commits" 1 "$(bench_case "" --require-single-commit "$scratch/commits.csv")"
check "a limit that is no number is refused before the run" 1 "$(bench_case "" --max-mapped-ms fast "$scratch/good.csv")"
check "a limit without its value is refused" 1 "$(bench_case "" "$scratch/good.csv" --max-mapped-ms)"

[ "$fail" -eq 0 ] && echo "FIELD_PERF_GATE PASS"
exit "$fail"
