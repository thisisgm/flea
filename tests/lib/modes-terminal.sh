#!/bin/bash
# Sourced by tests/modes.sh.

# --terminal resolves the directory, refuses anything that is not one, and hands the canonical path
# to xdg-terminal-exec as one --dir= argument. src/terminal.rs is its own copy of the stdio, process
# group and huge page guards --open carries, so each one is pinned here rather than assumed to have
# travelled with the code; see "Opening a file".
D="$FIXTURE_ROOT/flea-terminal-test-$$"
sandbox_make "$D"
mkdir -p "$D/dir" "$D/bin"
printf 'hello' > "$D/file.txt"
ln -s "$D/dir" "$D/linkdir"
ln -s "$D/nowhere" "$D/broken"
# Its stdio is detached, so everything the terminal has to say goes to this log, not to our stdout.
ran="$D/ran.log"
# Sample input: xdg-terminal-exec --dir=/home/flea-sandbox/flea-terminal-test-123/dir
# No strip-to-paren here: cut reads its OWN stat, comm is bare "cut", and its pgid is the stub's by fork.
{
  printf '#!/bin/sh\n'
  printf '[ "${1-}" = "--print-cmd=\\0" ] && exit 1\n'
  printf 'printf "FD1 %%s\\n" "$(readlink /proc/$$/fd/1)" >> %q\n' "$ran"
  printf 'exec >> %q 2>&1\n' "$ran"
  printf 'printf "NARGS %%s\\n" "$#"\n'
  printf 'printf "ICD %%s\\n" "${VK_ICD_FILENAMES-unset}"\n'
  printf 'printf "DRIVER_FILES %%s\\n" "${VK_DRIVER_FILES-unset}"\n'
  printf 'printf "PIN %%s\\n" "${FLEA_VK_PIN-unset}"\n'
  printf 'printf "DRIVERS_DISABLE %%s\\n" "${VK_LOADER_DRIVERS_DISABLE-unset}"\n'
  printf 'printf "DISABLE_MARKER %%s\\n" "${FLEA_VK_DISABLE-unset}"\n'
  printf 'printf "THEME %%s\\n" "${QT_QPA_PLATFORMTHEME-unset}"\n'
  printf 'printf "ICON_THEME %%s\\n" "${QS_ICON_THEME-unset}"\n'
  printf 'printf "THEME_MARKER %%s\\n" "${FLEA_QT_THEME-unset}"\n'
  printf 'printf "TAB_PID %%s\\n" "${FLEA_TAB_SOURCE_PID-unset}"\n'
  printf 'printf "TAB_CURSOR %%s\\n" "${FLEA_TAB_CURSOR-unset}"\n'
  printf 'printf "TAB_TOKEN %%s\\n" "${FLEA_TAB_TOKEN-unset}"\n'
  printf 'printf "ARGV %%s\\n" "$*"\n'
  printf 'P=$(cut -d" " -f5 /proc/self/stat)\n'
  printf '[ "$$" = "$P" ] && printf "PGID MATCH pid=%%s pgid=%%s\\n" "$$" "$P" || printf "PGID MISMATCH pid=%%s pgid=%%s\\n" "$$" "$P"\n'
  printf 'grep -i "^THP_enabled" /proc/self/status\n'
} > "$D/bin/$terminal_handoff"
chmod +x "$D/bin/$terminal_handoff"

: > "$ran"
# Quickshell hands flea --terminal a pipe and closes it, so a pipe is what the terminal must not inherit.
PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
# --terminal spawns and returns without waiting: against a stub that slept half a second before its
# first write it returned with the log still empty, so every line below arrives after it has exited.
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "--terminal hands the directory to xdg-terminal-exec" "1" "$(echo "$out" | grep -c -- "^ARGV --dir=$D/dir$")"
check "and it is given that one argument and nothing else" "1" "$(echo "$out" | grep -c '^NARGS 1$')"
# A pipe here dies with the flea that made it, and the terminal dies with it on its first write.
check "the terminal got no inherited pipe" "1" "$(echo "$out" | grep -c '^FD1 /dev/null$')"
check "and the stub reported its first descriptor at all" "1" "$(echo "$out" | grep -c '^FD1 ')"
# Field five of /proc/self/stat is the process group; it equals the pid only after setpgid(0, 0).
check "the terminal leads its own process group" "1" "$(echo "$out" | grep -c '^PGID MATCH')"
check "and the stub reported its process group at all" "1" "$(echo "$out" | grep -c '^PGID ')"
# Nothing disabled huge pages in this process, so 1 is the untouched state and a stray disable would show.
check "a plain --terminal leaves huge pages on" "1" "$(echo "$out" | grep -c '^THP_enabled:[[:space:]]*1')"
check "and the stub reported its THP state at all" "1" "$(echo "$out" | grep -c 'THP_enabled')"

: > "$ran"
# Flea's own pin carries a marker, and only a marked pin is taken back off a terminal Flea opens.
VK_ICD_FILENAMES=/tmp/flea-pin-icd.json VK_DRIVER_FILES=/tmp/flea-pin-driver.json FLEA_VK_PIN=1 \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
# Same reason as the open path's marker arms: cat's status says nothing about the launcher.
check "the marked-pin terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "a marked pin is dropped from a terminal" "1" "$(echo "$out" | grep -c '^ICD unset$')"
check "and its driver file list goes with it" "1" "$(echo "$out" | grep -c '^DRIVER_FILES unset$')"
check "and the marker does not leak into the terminal" "1" "$(echo "$out" | grep -c '^PIN unset$')"

: > "$ran"
# Flea's own driver exclusion is taken back off a terminal Flea opens, the same as its pin.
VK_LOADER_DRIVERS_DISABLE=flea-absent_icd.json FLEA_VK_DISABLE=flea-absent_icd.json \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the marked-exclusion terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "a marked driver exclusion is dropped from a terminal" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE unset$')"
check "and its marker does not leak into the terminal" "1" "$(echo "$out" | grep -c '^DISABLE_MARKER unset$')"

: > "$ran"
# The terminal path reaches the same ownership test, so it needs the leaked-marker arm of its own.
VK_LOADER_DRIVERS_DISABLE=flea-operator_icd.json FLEA_VK_DISABLE=flea-absent_icd.json \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the leaked-marker terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "an operator's filter beside a leaked marker reaches the terminal" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE flea-operator_icd.json$')"
check "and the leaked marker does not reach the terminal" "1" "$(echo "$out" | grep -c '^DISABLE_MARKER unset$')"

: > "$ran"
# An operator's own list carries no marker, so it must survive into the terminal they open.
VK_ICD_FILENAMES=/tmp/flea-operator-icd.json VK_DRIVER_FILES=/tmp/flea-operator-driver.json \
  VK_LOADER_DRIVERS_DISABLE=flea-operator_icd.json PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the operator-list terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "an operator's own ICD list reaches the terminal" "1" "$(echo "$out" | grep -c '^ICD /tmp/flea-operator-icd.json$')"
check "and so does their own driver file list" "1" "$(echo "$out" | grep -c '^DRIVER_FILES /tmp/flea-operator-driver.json$')"
check "and so does their own driver filter in a terminal" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE flea-operator_icd.json$')"

: > "$ran"
# Both spawn sites reach one shared guard, pin_is_marked, so each needs this arm of its own.
VK_ICD_FILENAMES=/tmp/flea-operator-icd.json VK_DRIVER_FILES=/tmp/flea-operator-driver.json FLEA_VK_PIN= \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the empty-marker terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "an empty marker leaves an operator's ICD list alone in a terminal" "1" "$(echo "$out" | grep -c '^ICD /tmp/flea-operator-icd.json$')"
check "and leaves their driver file list alone in a terminal" "1" "$(echo "$out" | grep -c '^DRIVER_FILES /tmp/flea-operator-driver.json$')"

: > "$ran"
# The same hand-back on the terminal path, which carries its own copy of these guards.
env -u QT_QPA_PLATFORMTHEME QS_ICON_THEME=Yaru-blue FLEA_QT_THEME=gtk3 \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the traded-theme terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "a terminal gets the traded platform theme back" "THEME gtk3" "$(echo "$out" | grep '^THEME ')"
check "and not the icon theme Flea named for Quickshell" "ICON_THEME unset" "$(echo "$out" | grep '^ICON_THEME ')"
check "and not the marker that said so" "THEME_MARKER unset" "$(echo "$out" | grep '^THEME_MARKER ')"

: > "$ran"
# The terminal path takes the same refusal: a tab lift replayed in a shell Flea started would move a cursor it never asked for.
FLEA_TAB_SOURCE_PID=111 FLEA_TAB_CURSOR=same.txt FLEA_TAB_TOKEN=old-lift \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the tear-off terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "a terminal does not inherit the tab source pid" "TAB_PID unset" "$(echo "$out" | grep '^TAB_PID ')"
check "and not the tab cursor name" "TAB_CURSOR unset" "$(echo "$out" | grep '^TAB_CURSOR ')"
check "and not the tab lift token" "TAB_TOKEN unset" "$(echo "$out" | grep '^TAB_TOKEN ')"

: > "$ran"
# No marker is no trade here either, and an exported empty one is absent.
env QT_QPA_PLATFORMTHEME=qt6ct QS_ICON_THEME=Papirus \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the untraded terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "an unmarked terminal keeps the platform theme" "THEME qt6ct" "$(echo "$out" | grep '^THEME ')"
check "and keeps an operator's own icon theme" "ICON_THEME Papirus" "$(echo "$out" | grep '^ICON_THEME ')"

: > "$ran"
env QT_QPA_PLATFORMTHEME=qt6ct QS_ICON_THEME=Papirus FLEA_QT_THEME= \
  PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/dir" 2>&1 | cat >/dev/null
check "the empty-theme-marker terminal returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$ran" '^THP_enabled'
out=$(cat "$ran")
check "an empty theme marker hands nothing back to a terminal" "THEME qt6ct" "$(echo "$out" | grep '^THEME ')"
check "and leaves the icon theme it found alone" "ICON_THEME Papirus" "$(echo "$out" | grep '^ICON_THEME ')"

: > "$ran"
PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/linkdir" >/dev/null 2>&1
wait_for_line "$ran" '^THP_enabled'
check "a symlink to a directory is resolved to its target" "1" "$(grep -c -- "^ARGV --dir=$D/dir$" "$ran")"

: > "$ran"
out=$(PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/file.txt" 2>&1)
rc=$?
check "a file opens its listing folder in a terminal" "0" "$rc"
wait_for_line "$ran" '^THP_enabled'
check "the terminal receives the file parent" "1" "$(grep -c -- "^ARGV --dir=$D$" "$ran")"

: > "$ran"
out=$(PATH="$D/bin:/usr/bin:/bin" $BIN --terminal "$D/broken" 2>&1)
rc=$?
check "a dangling link opens its listing folder in a terminal" "0" "$rc"
wait_for_line "$ran" '^THP_enabled'
check "the terminal receives the dangling link parent" "1" "$(grep -c -- "^ARGV --dir=$D$" "$ran")"

out=$(env -u TERMINAL PATH="$D/no-terminal-bin" "$BIN" --terminal "$D/dir" 2>&1)
rc=$?
check "an absent terminal launcher is an error status" "2" "$rc"
check "and reports the directory and attempted launcher" "1" \
  "$(grep -cF "flea: could not open $D/dir with $terminal_handoff:" <<<"$out")"

out=$($BIN --terminal 2>&1 </dev/null)
check "--terminal with no path is a usage error" "1" "$(echo "$out" | grep -c -- '--terminal')"

# exec_window starts the stub flea-gui with huge pages off, so only this arm proves --terminal hands them back.
printf '#!/bin/sh\nexec %s --terminal %s\n' "$BIN_REAL" "$D/dir" > "$D/bin/flea-gui"
chmod +x "$D/bin/flea-gui"
: > "$ran"
env WAYLAND_DISPLAY=flea-modes-test-display PATH="$D/bin:/usr/bin:/bin" $BIN --gui >/dev/null 2>&1 </dev/null
# The sandbox is removed below and src/terminal.rs:40 is a spawn, so this wait is what keeps the stub
# from being deleted out from under the chain that is still starting it.
wait_for_line "$ran" '^THP_enabled'
check "the terminal got its huge pages back through the shell" "1" "$(grep -c '^THP_enabled:[[:space:]]*1' "$ran")"
sandbox_remove "$D"
