#!/bin/bash
# Drive live archive password flows and check that the backend passes the canary to 7z only on stdin.
set -u
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1
BIN=${FLEA_BIN:-./target/debug/flea}
[ -x "$BIN" ] || { echo "archive-threat.sh: $BIN is missing or not executable. Set FLEA_BIN to a built flea" >&2; exit 1; }
CANARY=S3cr3t-canary-1006
WRONG=Not-The-Password-77
readonly AWAIT_POLLS=300 AWAIT_COUNT_POLLS=600
readonly BACKEND_POLL_SECONDS=0.1 SAMPLE_POLL_SECONDS=0.02
D="$FIXTURE_ROOT/flea-archive-threat-$$"
fail=0

check() {
  local label="$1" expected="$2" actual="$3"
  if [ "$expected" != "$actual" ]; then
    echo "FAIL $label"; echo "  expected: $expected"; echo "  actual:   $actual"; fail=1
  else
    echo "ok   $label"
  fi
}

# Sample input: "12345 0" in sample.log. Any missing file is a failure.
count_in() {
  local pattern="$1" f
  shift
  for f in "$@"; do [ -f "$f" ] || { echo "missing:$f"; return; }; done
  cat -- "$@" | grep -c -- "$pattern"
}

sandbox_make "$D" || exit 1
mkdir -p "$D/src" "$D/tmp" || exit 1
printf 'alpha' > "$D/src/a.txt"
printf 'beta' > "$D/src/b.txt"
printf 'not a 7z archive' > "$D/src/locked.7z"
printf 'taken' > "$D/dup.7z"

cleanup() {
  exec 3>&-
  [ -n "${BACKEND_PID:-}" ] && kill "$BACKEND_PID" 2>/dev/null
  [ -n "${SAMPLER:-}" ] && kill "$SAMPLER" 2>/dev/null
  sandbox_remove "$D"
}
trap cleanup EXIT

start_backend() {
  rm -f "$D/out" "$D/err"; : > "$D/out"; : > "$D/err"; rm -f "$D/in"; mkfifo "$D/in"
  TMPDIR="$D/tmp" "$BIN" --backend < "$D/in" > "$D/out" 2> "$D/err" &
  BACKEND_PID=$!
  exec 3> "$D/in"
}
stop_backend() { send '{"c":"quit"}'; exec 3>&-; wait "$BACKEND_PID" 2>/dev/null; BACKEND_PID=""; }
send() { printf '%s\n' "$1" >&3; }
# Sample input: a backend line starting {"t":"formats", followed by the available formats.
await() {
  local pattern="$1" i
  for i in $(seq 1 "$AWAIT_POLLS"); do
    grep -q -- "$pattern" "$D/out" && return 0
    sleep "$BACKEND_POLL_SECONDS"
  done
  echo "  TIMEOUT waiting for: $pattern"; return 1
}
# Sample input: one {"t":"archivedone","ok":true} per completed job. Count replies to wait for the current job.
await_count() {
  local pattern="$1" want="$2" i
  for i in $(seq 1 "$AWAIT_COUNT_POLLS"); do
    [ "$(grep -c -- "$pattern" "$D/out")" -ge "$want" ] 2>/dev/null && return 0
    sleep "$BACKEND_POLL_SECONDS"
  done
  echo "  TIMEOUT waiting for $want lines of: $pattern"; return 1
}

dones=0
# Sample input: {"t":"archivedone","ok":true} on its own line, selected by job order.
job() {
  send "$1"
  dones=$((dones + 1))
  await_count '"t":"archivedone"' "$dones" || fail=1
  ANSWER=$(grep '"t":"archivedone"' "$D/out" | sed -n "${dones}p")
}
compress() { # dest format password encryptNames, then the source names
  local dest="$1" format="$2" pw="$3" enc="$4" paths="" name
  shift 4
  for name in "$@"; do paths="$paths,\"$D/src/$name\""; done
  job "{\"c\":\"archive\",\"op\":\"compress\",\"paths\":[${paths#,}],\"dest\":\"$D/$dest\",\"format\":\"$format\",\"password\":\"$pw\",\"encryptNames\":$enc,\"menuId\":0}"
}
extract() { # archive dest, then the password when there is one
  local pw=""
  [ -n "${3+x}" ] && pw=",\"password\":\"$3\""
  job "{\"c\":\"archive\",\"op\":\"extract\",\"path\":\"$D/$1\",\"dest\":\"$D/$2\"$pw,\"menuId\":0}"
}
# Sample input: {"t":"archivedone","ok":false,"err":"encrypted"} when the archive needs a password.
answered() { printf '%s\n' "$ANSWER" | grep -c -- "$1"; }

# Sample input: NUL-delimited proc data such as "7z\0x\0archive.7z\0" or "LANG=C\0".
sample_7z() {
  local pid="$1" cmdline environ result=unreadable
  if cmdline=$(tr '\0' ' ' 2>/dev/null < "/proc/$pid/cmdline") && [ -n "$cmdline" ] &&
     environ=$(tr '\0' ' ' 2>/dev/null < "/proc/$pid/environ") && [ -n "$environ" ]; then
    result=0
    [[ "$cmdline" == *"$CANARY"* || "$environ" == *"$CANARY"* ]] && result=1
  fi
  printf '%s %s\n' "$pid" "$result" >> "$D/sample.log"
}

# Sample input: a task's children file holds space-separated host PIDs such as "12345 12346 " without a newline.
sample_children() {
  local parent="$1" task_children pid comm children
  for task_children in /proc/"$parent"/task/*/children; do
    children=()
    IFS=' ' read -r -a children 2>/dev/null < "$task_children" || :
    for pid in "${children[@]}"; do
      if IFS= read -r comm 2>/dev/null < "/proc/$pid/comm"; then
        case "$comm" in 7z|7zz|7za) sample_7z "$pid" ;; esac
      fi
      sample_children "$pid"
    done
  done
}
sample_until_stopped() {
  while [ ! -e "$D/sample.stop" ]; do
    sample_children "$BACKEND_PID"
    sleep "$SAMPLE_POLL_SECONDS"
  done
}

check_no_canary() {
  local label="$1" status=0
  shift
  grep -Fl -e "$CANARY" "$@" >/dev/null || status=$?
  case "$status" in
    0) check "$label" "no matches" "match found" ;;
    1) check "$label" "no matches" "no matches" ;;
    *) check "$label" "no matches" "grep exited $status" ;;
  esac
}

check_backend() {
  head -c $((64 * 1024 * 1024)) /dev/urandom > "$D/src/big.bin" || { echo "FAIL archive-threat.sh: cannot write the 64 MiB fixture $D/src/big.bin"; exit 1; }
  # PPMd decodes about 5 MB/s, so slow.7z holds its extract open for over a second where an LZMA2 one closes in 75 ms.
  head -c $((8 * 1024 * 1024)) /dev/urandom > "$D/src/slow.bin" || { echo "FAIL archive-threat.sh: cannot write the 8 MiB fixture $D/src/slow.bin"; exit 1; }
  built=$(7z a -bd -m0=PPMd -p"$CANARY" "$D/slow.7z" "$D/src/slow.bin" 2>&1) || { echo "FAIL archive-threat.sh: 7z could not build the PPMd fixture $D/slow.7z:"; printf '%s\n' "$built" | tail -5; exit 1; }
  start_backend
  send '{"c":"formats"}'
  await '"t":"formats"' || fail=1

  compress out.7z 7z "$CANARY" true a.txt b.txt
  check "a password compress wrote its .7z" "1" "$([ -s "$D/out.7z" ] && answered '"ok":true')"
  compress names.7z 7z "$CANARY" false a.txt
  check "a password compress with plain names wrote its .7z" "1" "$([ -s "$D/names.7z" ] && answered '"ok":true')"
  compress pw.zip zip "$CANARY" false a.txt
  check "a password zip wrote its archive" "1" "$([ -s "$D/pw.zip" ] && answered '"ok":true')"
  # Sample input from 7z l -slt: "Method = AES-256 Deflate".
  check "and it is AES-256, never ZipCrypto" "yes" "$([ "$(7z l -slt "$D/pw.zip" < /dev/null 2>/dev/null | grep -c 'AES-256')" -ge 1 ] && echo yes || echo no)"
  job "{\"c\":\"archive\",\"op\":\"compress\",\"paths\":[\"$D/src/a.txt\"],\"dest\":\"$D/plain.tar.zst\",\"format\":\"tar.zst\",\"menuId\":0}"
  check "the plain control compress wrote its archive" "1" "$([ -s "$D/plain.tar.zst" ] && answered '"ok":true')"

  compress dup.7z 7z "$CANARY" false a.txt
  check "a password compress onto an existing name succeeds" "1" "$(answered '"ok":true')"
  check "and leaves that file as it was" "taken" "$(cat "$D/dup.7z")"
  extract 'dup copy.7z' dup_none
  check "the chosen copy name asks for its password, so it is encrypted" "1" "$(answered '"err":"encrypted"')"
  check "and leaves no destination behind" "0" "$([ -e "$D/dup_none" ] && echo 1 || echo 0)"
  extract 'dup copy.7z' dup_copy "$CANARY"
  check "the chosen copy name extracts with its password" "1" "$(answered '"ok":true')"
  check "and holds the selected bytes" "alpha" "$(cat "$D/dup_copy/a.txt" 2>/dev/null)"

  extract out.7z ex_none
  check "an archive with encrypted names asks for a password before any extract" "1" "$(answered '"err":"encrypted"')"
  extract names.7z ex_none
  check "an archive with encrypted entries asks for one too" "1" "$(answered '"err":"encrypted"')"
  extract out.7z ex_wrong "$WRONG"
  check "a wrong password answers wrong-password" "1" "$(answered '"err":"wrong-password"')"
  check "and names the archive and destination to retry" "1" "$(answered "\"path\":\"$D/out.7z\",\"dest\":\"$D/ex_wrong\"")"
  check "and leaves no destination behind" "0" "$([ -e "$D/ex_wrong" ] && echo 1 || echo 0)"
  extract out.7z ex_ok "$CANARY"
  check "the right password extracts" "1" "$(answered '"ok":true')"
  check "and the files read back whole" "alpha|beta" "$(cat "$D/ex_ok/a.txt" 2>/dev/null)|$(cat "$D/ex_ok/b.txt" 2>/dev/null)"
  printf 'original alpha' > "$D/ex_ok/a.txt"
  printf 'original beta' > "$D/ex_ok/b.txt"
  extract out.7z ex_ok "$CANARY"
  check "a password extract onto an existing folder succeeds" "1" "$(answered '"ok":true')"
  check "and names its archive and requested destination" "1" "$(answered "\"path\":\"$D/out.7z\",\"dest\":\"$D/ex_ok\"")"
  check "the chosen folder copy holds the extracted bytes" "alpha|beta" "$(cat "$D/ex_ok copy/a.txt" 2>/dev/null)|$(cat "$D/ex_ok copy/b.txt" 2>/dev/null)"
  check "and the original folder still holds its files" "original alpha|original beta" "$(cat "$D/ex_ok/a.txt" 2>/dev/null)|$(cat "$D/ex_ok/b.txt" 2>/dev/null)"
  # A zip is bsdtar's to extract plainly, so only the probe and the password path reach 7z for it.
  extract pw.zip zx_none
  check "a password zip asks for its password before any extract" "1" "$(answered '"err":"encrypted"')"
  extract pw.zip zx_wrong "$WRONG"
  check "a wrong password on a zip answers wrong-password" "1" "$(answered '"err":"wrong-password"')"
  extract pw.zip zx_ok "$CANARY"
  check "the right password extracts a zip" "1" "$(answered '"ok":true')"
  check "and the zip's file reads back whole" "alpha" "$(cat "$D/zx_ok/a.txt" 2>/dev/null)"
  extract src/locked.7z ex_locked "$CANARY"
  check "a file that is no archive fails without asking" "1" "$(answered '"ok":false')"
  check "and it returns no password retry error" "0" "$(printf '%s\n' "$ANSWER" | grep -c -e '"err":"encrypted"' -e '"err":"wrong-password"')"
  extract out.7z ex_empty ""
  check "an empty password asks like no password at all" "1" "$(answered '"err":"encrypted"')"
  # 7z reads one stdin line, so a password with a line break is refused before it can lock an archive with half of it.
  compress broken.7z 7z 'pre\npost' true a.txt
  check "a password with a line break is refused naming the archive" "1" "$(answered 'the password for broken.7z cannot hold a line break')"
  check "and no archive is written" "0" "$([ -e "$D/broken.7z" ] && echo 1 || echo 0)"

  # The big job outlives a few samples, so a live 7z child is read while it works.
  rm -f "$D/sample.log" "$D/sample.stop"
  sample_until_stopped &
  SAMPLER=$!
  compress big.7z 7z "$CANARY" true big.bin
  touch "$D/sample.stop"; wait "$SAMPLER" 2>/dev/null
  check "the big password compress finished" "1" "$(answered '"ok":true')"
  # Sample input: "12345 0" for a readable process with no canary, or "12345 unreadable".
  check "a live 7z child was read" "1" "$([ "$(count_in ' 0$' "$D/sample.log")" -ge 1 ] && echo 1 || echo 0)"
  check "no live 7z child carried the secret in argv or environ" "0" "$(grep -c -v -e ' 0$' -e unreadable "$D/sample.log")"
  # The extract gets its own sampler window on the PPMd archive, which outlives many samples, so a -p leak there is read live too.
  rm -f "$D/sample.log" "$D/sample.stop"
  sample_until_stopped &
  SAMPLER=$!
  extract slow.7z ex_slow "$CANARY"
  touch "$D/sample.stop"; wait "$SAMPLER" 2>/dev/null
  check "the slow password extract finished" "1" "$(answered '"ok":true')"
  # Sample input: "12345 0" for a readable process with no canary, or "12345 unreadable".
  check "a live 7z child was read on extract" "1" "$([ "$(count_in ' 0$' "$D/sample.log")" -ge 1 ] && echo 1 || echo 0)"
  check "no sampled extract child carried the secret in argv or environ" "0" "$(grep -c -v -e ' 0$' -e unreadable "$D/sample.log")"

  stop_backend
  check "every job answered" "$dones" "$(count_in '"t":"archivedone"' "$D/out")"
  # Sample input: an archivedone JSON line on stdout, or a diagnostic line on stderr.
  check_no_canary "the wire never repeats the secret" "$D/out"
  check_no_canary "stderr never repeats the secret" "$D/err"
  check_no_canary "no file anywhere under the sandbox root holds the secret" -r -a -D skip "$D"
}
missing=""
for tool in 7z bwrap bsdtar; do command -v "$tool" >/dev/null 2>&1 || missing="${missing:+$missing, }$tool"; done
echo "--- the live backend never repeats the secret ---"
if [ -n "$missing" ]; then
  echo "FAIL archive-threat.sh needs $missing, which is not installed"; fail=1
else
  check_backend
fi

echo
if [ "$fail" = 0 ]; then echo "archive-threat.sh: all checks passed"; else echo "archive-threat.sh: FAILURES above"; fi
exit "$fail"
