#!/usr/bin/env bash
# Drive the actual handler on a private bus with a stub picker. Synthetic unpacking missed
# PyGObject 3.56.3 delivering D-Bus ay as an integer list, which left SaveFiles unanswered.
set -u
set -o pipefail

# The re-exec comes before everything, including the guard: every case needs a session bus and this
# suite must never borrow the operator's, where owning the backend's name would shadow the real one.
if [ -z "${FLEA_PORTAL_PRIVATE_BUS:-}" ]; then
    command -v dbus-run-session >/dev/null 2>&1 || {
        printf 'portal.sh: dbus-run-session is missing, and this suite will not run on the session bus\n' >&2
        exit 1
    }
    export FLEA_PORTAL_PRIVATE_BUS=1
    exec dbus-run-session -- "$0" "$@"
fi

# Hard rule 9's guard, which owns FIXTURE_ROOT and every create and delete below.
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1

backend=tools/flea-portal
[ -f "$backend" ] || { printf 'portal.sh: %s is missing, refusing to report on nothing\n' "$backend" >&2; exit 1; }
python3 -c 'import gi; gi.require_version("Gio", "2.0")' 2>/dev/null || {
    printf 'portal.sh: python-gobject is missing, which is the backend the suite drives\n' >&2
    exit 1
}
python3 tests/portal-labels.py || exit 1

dir="$FIXTURE_ROOT/flea-portal-$$"
# The one child this suite starts, so the one it may signal: the pid came from its own spawn.
portal=0
mounts=""
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo -n "$@"; fi; }
cleanup() {
    if [ "$portal" != 0 ] && kill -0 "$portal" 2>/dev/null; then
        kill "$portal" 2>/dev/null
        wait "$portal" 2>/dev/null
    fi
    for mounted in $mounts; do
        as_root umount "$dir/mount-$mounted" || { printf 'portal.sh: %s stays mounted, so its sandbox stays too\n' "$mounted" >&2; return; }
    done
    sandbox_remove "$dir"
}
trap cleanup EXIT HUP INT TERM
sandbox_make "$dir"
mkdir -p "$dir/run" "$dir/folder" "$dir/stalled" "$dir/gate" "$dir/slow"

# Each of these file systems has its own rule for which two names are one file. CI may not be allowed to mount them.
mount_image() {
    local name=$1 options=$2 point="$dir/mount-$1"
    shift 2
    mkdir "$point" && truncate -s 32M "$dir/$name.img" && "$@" "$dir/$name.img" >/dev/null 2>&1 \
        && as_root mount -o "loop$options" "$dir/$name.img" "$point" 2>/dev/null \
        || { printf 'skip %s: this machine cannot make or mount it\n' "$name"; return; }
    mounts="$mounts $name"
}
own=",uid=$(id -u),gid=$(id -g)"
mount_image casefold "" mkfs.ext4 -q -O casefold
mount_image exfat "$own" mkfs.exfat
mount_image vfat "$own,codepage=437,iocharset=iso8859-1" mkfs.vfat
mount_image nonumtail "$own,nonumtail" mkfs.vfat
mount_image utf8 "$own,codepage=437,utf8" mkfs.vfat
# Only an empty folder can be made to ignore case, and the folders the driver makes in it inherit that.
case "$mounts" in *casefold*)
    as_root rmdir "$dir/mount-casefold/lost+found"
    as_root chattr +F "$dir/mount-casefold"
    as_root chown "$(id -u)" "$dir/mount-casefold" ;;
esac

capture="$dir/request.json"
cat > "$dir/flea" <<'STUB'
#!/bin/sh
printf '%s' "$FLEA_PICKER" > "$FLEA_PORTAL_CAPTURE"
cat "$FLEA_PORTAL_ANSWER" > "$2"
# A window still open after its reply is written: the backend answers its caller only once it is gone.
if [ -s "$FLEA_PORTAL_LINGER" ]; then
    sleep "$(cat "$FLEA_PORTAL_LINGER")"
    printf gone > "$FLEA_PORTAL_LINGER"
fi
STUB
chmod +x "$dir/flea"

# Hold or fail the worker at a name of its request, and slow down each step on the slow- names.
cat > "$dir/sitecustomize.py" <<'PY'
import errno
import fcntl
import os
import time

real_open = os.open
real_unlink = os.unlink
gate = os.environ["FLEA_PORTAL_GATE"]


def slow(path):
    if isinstance(path, bytes) and path.startswith(b"slow-"):
        time.sleep(.16)


def hooked_open(path, *args, **kwargs):
    slow(path)
    if path == b"refused":
        raise OSError(errno.ENOSPC, "No space left on device")
    if path == b"blocked":
        with open(gate + "/entered", "w"):
            pass
        with open(gate + "/lock") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
    return real_open(path, *args, **kwargs)


def hooked_unlink(path, *args, **kwargs):
    slow(path)
    return real_unlink(path, *args, **kwargs)


os.open = hooked_open
os.unlink = hooked_unlink
PY
env PYTHONPATH="$dir" FLEA_PORTAL_GATE="$dir/gate" XDG_RUNTIME_DIR="$dir/run" \
    FLEA_BIN="$dir/flea" FLEA_PORTAL_CAPTURE="$capture" FLEA_PORTAL_ANSWER="$dir/answer.json" FLEA_PORTAL_LINGER="$dir/linger" \
    python3 -c 'import runpy, sys; p = runpy.run_path(sys.argv[1]); p["main"].__globals__["SAVE_LOOKUP_TIMEOUT_MS"] = 500; sys.exit(p["main"]())' \
    "$backend" > "$dir/portal.log" 2>&1 &
portal=$!

fail=0
check() {
  local label="$1" expected="$2" actual="$3"
  if [ "$expected" != "$actual" ]; then
    echo "FAIL $label"
    echo "  expected: $expected"
    echo "  actual:   $actual"
    fail=1
  else
    echo "ok   $label"
  fi
}

out=$(env FLEA_PORTAL_CAPTURE="$capture" FLEA_PORTAL_FOLDER="$dir/folder" FLEA_PORTAL_PID="$portal" FLEA_PORTAL_MOUNTS="$mounts" \
    python3 tests/portal-calls.py
)
ask_status=$?

line() { printf '%s\n' "$out" | grep "^$1 " | head -1; }

check "the backend owned its name" "0" "$(printf '%s\n' "$out" | grep -c '^ready never$')"
check "the D-Bus driver completed" "0" "$ask_status"
check "OpenFile decodes current_folder" "open 1 $dir/folder" "$(line open)"
for method in OpenFile SaveFile SaveFiles; do
    for option in true false absent again string number; do
        value='"absent"'
        case "$option" in true|false) value=$option ;; esac
        token="hidden$method$option"
        check "$method preserves optional show_hidden $option" "$token 1 $value" "$(line "$token")"
    done
done
for method in OpenFile SaveFile SaveFiles; do
    handle=wayland:0f1c6c0a-6a0e-4b57-9d0e-3f5b8c1d2e4f
    check "$method forwards its caller's Wayland window as a modal parent" "parent${method}wayland 1 $handle True" "$(line "parent${method}wayland")"
    check "$method keeps a parent the caller does not want modal" "parent${method}modeless 1 $handle False" "$(line "parent${method}modeless")"
    for option in x11 control none; do
        check "$method opens unparented for a $option parent" "parent$method$option 1 (none) True" "$(line "parent$method$option")"
    done
done
check "the answer follows the window's end and carries only its URI" "access 0 gone True" "$(line access)"
check "SaveFile decodes current_folder and current_file" "save 1 $dir/folder $dir/folder/notes.md" "$(line save)"
check "SaveFiles answers its caller and decodes files" "savefiles 1 one.txt,two.txt" "$(line savefiles)"
for token in saveorder savecollisions saveduplicates savedistinct savelong; do
    check "$token returns the expected file URIs and leaves no file" "$token 0 True True True" "$(line "$token")"
done
for token in savebadslash savebadabsolute savebadempty savebaddot savebaddotdot savebadnul savebadlong saveunterminated savebadtype savenonames savemissingnames; do
    check "$token refuses before opening the picker" "$token 2 True True True" "$(line "$token")"
done
for name in $mounts; do
    check "every app write survives on $name, and nothing else is left" "mount$name True" "$(line "mount$name")"
done
check "a name that cannot be made fails the request and leaves no file" "savefault 2 True True True" "$(line savefault)"
check "SaveFiles times out, and the worker leaves no file" "savestall 2 True True True" "$(line savestall)"
check "each chosen and removed name restarts the timeout" "saveprogress 0 True" "$(line saveprogress)"
check "files that others save under chosen names survive a success" "saveforeign 0 True True True" "$(line saveforeign)"
check "Close ends a live lookup, files of others survive, and the worker leaves no file" "closeworker 2 True True True" "$(line closeworker)"
check "four stopped workers refuse SaveFiles before the picker, and only SaveFiles" "limit 2 2 2 2 2 {} 0 4" "$(line limit)"
check "SaveFiles works again once they have ended, and nothing is left" "limitends True True" "$(line limitends)"
check "Close retires the request" "closeagain True" "$(line closeagain)"
check "SIGTERM ends an active lookup, and the worker leaves no file" "termworker unanswered True True True" "$(line termworker)"
check "SIGTERM releases the bus" "termname False" "$(line termname)"
check "SaveFiles cancellation yields no results" "savecancel 1 True True True" "$(line savecancel)"
check "a current_folder that is not a bytestring is refused" "refused 1 (none)" "$(line refused)"
check "filter identity and reviewed URI round-trip" "filters 0 1 True True" "$(line filters)"
check "All files is explicit in callback" "allfiles 0 True" "$(line allfiles)"
check "cancelled callback contains no results" "cancel 1 True" "$(line cancel)"
for refused in empty badcode missing badfilter remote nul escape rawspace launcher runtime; do
    check "$refused fails closed" "$refused 2 True" "$(line "$refused")"
done
# The backend elides what it cannot do to a sentence, so a traceback in its log is a defect of its own.
check "the backend raised nothing" "0" "$(grep -c 'Traceback' "$dir/portal.log")"

if [ "$fail" = 0 ]; then
  echo "portal.sh: all checks passed"
else
  echo "portal.sh: FAILED"
  printf '%s\n' "$out" | sed -n '/^  expected .* got /p'
  echo "--- backend log ---"
  cat "$dir/portal.log"
fi
exit "$fail"
