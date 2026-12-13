#!/bin/bash
# Sourced by tests/modes.sh.

# Sample input: let finished = Command::new("gio")
# Each mode's stub is named from that mode's own exec target, because a stub named by hand goes stale
# the day the target is renamed, and the run then resolves the operator's real launcher instead: that
# is what left three editors running on this box.
# Not the qs stubs: a renamed qs reaches real quickshell, which their dead WAYLAND_DISPLAY kills with nothing left behind.
handoff_in() {
  grep -ho 'Command::new("[a-z0-9-]\+")' "$1" | cut -d'"' -f2 | sort -u
}
open_handoff=$(handoff_in src/open.rs)
# The terminal resolver looks up the XDG helper by name before building argv.
terminal_handoff=$(sed -n 's/^const XDG: &str = "\([a-z0-9-]\+\)";$/\1/p' src/terminal_launch.rs)
# Sample input: copier.command = ["sh", "-c", "printf '%s' \"$1\" | wl-copy", "_", text]
# The window has a handoff of its own and it is a pipeline inside an sh -c string, not a Command::new,
# so it is derived from the pipeline's last word instead; the grep above cannot see a QML caller at all.
qml_handoff_in() {
  grep -ho '| [a-z0-9-]\+"' "$1" | cut -d' ' -f2 | tr -d '"' | sort -u
}
opener_qml_handoff=$(qml_handoff_in ui/Opener.qml)
# Fail closed rather than name a stub from an empty or two-name derivation: that stub is one nothing
# calls, which is the fall-through this exists to prevent, and a check would report it after the fact.
for derived in "$open_handoff" "$terminal_handoff" "$opener_qml_handoff"; do
  case "$derived" in
    ''|*[!a-z0-9-]*)
      echo "FAIL modes: src/open.rs, src/terminal_launch.rs and ui/Opener.qml must each name one handoff; got '$derived'"
      exit 1 ;;
  esac
done

# --open resolves the target, refuses a directory, and hands anything else to gio open, which is
# the route that reads the desktop database and so honours Terminal=true; see "Opening a file".
D="$FIXTURE_ROOT/flea-open-test-$$"
sandbox_make "$D"
mkdir -p "$D/dir" "$D/bin" "$D/failbin" "$D/lingerbin"
printf 'hello' > "$D/file.txt"
ln -s "$D/file.txt" "$D/linkfile"
ln -s "$D/dir" "$D/linkdir"
ln -s "$D/nowhere" "$D/broken"
# The two names an argv bug shows up on, as real files, so what is checked is what the child was
# handed rather than what a quoting rule promises.
printf 'hello' > "$D/-dash.txt"
newline_name=$(printf 'two\nlines.txt')
printf 'hello' > "$D/$newline_name"
# Its stdio is detached, so everything it has to say goes to this log rather than to our stdout.
opened="$D/opened.log"
# The last argument on its own, because a name with a newline in it cannot be read back off a line.
last_arg="$D/last-arg"
# Sample input: gio open /home/flea-sandbox/flea-open-test-123/file.txt
# No strip-to-paren here: cut reads its OWN stat, comm is bare "cut", and its pgid is the stub's by fork.
{
  printf '#!/bin/sh\n'
  printf 'printf "FD1 %%s\\n" "$(readlink /proc/$$/fd/1)" >> %q\n' "$opened"
  printf 'exec >> %q 2>&1\n' "$opened"
  printf 'printf "PID %%s\\n" "$$"\n'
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
  printf 'shift $(($# - 1)); printf "%%s" "$1" > %q\n' "$last_arg"
  printf 'P=$(cut -d" " -f5 /proc/self/stat)\n'
  printf '[ "$$" = "$P" ] && printf "PGID MATCH pid=%%s pgid=%%s\\n" "$$" "$P" || printf "PGID MISMATCH pid=%%s pgid=%%s\\n" "$$" "$P"\n'
  printf 'grep -i "^THP_enabled" /proc/self/status\n'
} > "$D/bin/$open_handoff"
chmod +x "$D/bin/$open_handoff"
# The same handoff, refusing. gio open answers nonzero when it cannot reach a handler, and --open
# has to report that rather than the 0 a fire-and-forget spawn reports whatever happens next.
printf '#!/bin/sh\nexit 3\n' > "$D/failbin/$open_handoff"
chmod +x "$D/failbin/$open_handoff"

: > "$opened"
# Quickshell hands flea --open a pipe and closes it, so a pipe is exactly what the handler must not inherit.
PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
# THP_enabled is the stub's last line, so waiting for it is waiting for the whole record.
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "--open hands the file to gio open" "1" "$(echo "$out" | grep -c "^ARGV open $D/file.txt$")"
check "and gio is given the subcommand and the path and nothing else" "1" "$(echo "$out" | grep -c '^NARGS 2$')"
# A pipe here dies with the flea that made it, and the handler dies with it on its first write.
check "the opened program got no inherited pipe" "1" "$(echo "$out" | grep -c '^FD1 /dev/null$')"
check "and the stub reported its first descriptor at all" "1" "$(echo "$out" | grep -c '^FD1 ')"
# Field five of /proc/self/stat is the process group; it equals the pid only after setpgid(0, 0).
check "the opened program leads its own process group" "1" "$(echo "$out" | grep -c '^PGID MATCH')"
check "and the stub reported its process group at all" "1" "$(echo "$out" | grep -c '^PGID ')"
# Nothing disabled huge pages in this process, so 1 is the untouched state and a stray disable would show.
check "a plain --open leaves huge pages on" "1" "$(echo "$out" | grep -c '^THP_enabled:[[:space:]]*1')"
check "and the stub reported its THP state at all" "1" "$(echo "$out" | grep -c 'THP_enabled')"

# --open waits for the launcher, so by the time it returns the launcher has been reaped; a pid that
# is still signalable is a gio left running for the life of the application it started.
launcher_pid=$(echo "$out" | sed -n 's/^PID //p' | head -1)
check "the launcher reported a pid at all" "1" "$([ -n "$launcher_pid" ] && echo 1 || echo 0)"
check "and --open left no launcher behind" "1" "$(kill -0 "$launcher_pid" 2>/dev/null && echo 0 || echo 1)"

# That pair cannot go red on its own: the wait above is for the stub's LAST write, so the stub is
# exiting whatever --open did. gio open really does outlive its own last write while a DBusActivatable
# handler starts, measured at 0.32 to 0.75 s on this box, and this stub is that case in miniature.
# Half a second, because a --open that did not wait reaches the check below in milliseconds.
linger_s=0.5
lingered="$D/lingered.log"
printf '#!/bin/sh\nprintf "PID %%s\\n" "$$" >> %q\nsleep %s\n' "$lingered" "$linger_s" > "$D/lingerbin/$open_handoff"
chmod +x "$D/lingerbin/$open_handoff"
PATH="$D/lingerbin:/usr/bin:/bin" $BIN --open "$D/file.txt" >/dev/null 2>&1
lingering_pid=$(sed -n 's/^PID //p' "$lingered" | head -1)
check "the lingering launcher reported a pid at all" "1" "$([ -n "$lingering_pid" ] && echo 1 || echo 0)"
check "and --open waited for a launcher that outlived its own last write" "1" \
  "$([ -n "$lingering_pid" ] && ! kill -0 "$lingering_pid" 2>/dev/null && echo 1 || echo 0)"

: > "$opened"
# Flea's own pin carries a marker, and only a marked pin is taken back off a program Flea opens.
VK_ICD_FILENAMES=/tmp/flea-pin-icd.json VK_DRIVER_FILES=/tmp/flea-pin-driver.json FLEA_VK_PIN=1 \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
# The status wanted is the launcher's own, not cat's, which is 0 whatever happened upstream.
check "the marked-pin open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "a marked pin is dropped from an opened program" "1" "$(echo "$out" | grep -c '^ICD unset$')"
check "and its driver file list goes with it" "1" "$(echo "$out" | grep -c '^DRIVER_FILES unset$')"
check "and the marker itself does not leak onward" "1" "$(echo "$out" | grep -c '^PIN unset$')"

: > "$opened"
# Flea's own driver exclusion is marked with its exact value, and is taken back off a program Flea opens.
VK_LOADER_DRIVERS_DISABLE=flea-absent_icd.json FLEA_VK_DISABLE=flea-absent_icd.json \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the marked-exclusion open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "a marked driver exclusion is dropped from an opened program" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE unset$')"
check "and its marker does not leak onward" "1" "$(echo "$out" | grep -c '^DISABLE_MARKER unset$')"

: > "$opened"
# A leaked marker naming another filter makes the filter beside it the operator's, so only the marker goes.
VK_LOADER_DRIVERS_DISABLE=flea-operator_icd.json FLEA_VK_DISABLE=flea-absent_icd.json \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the leaked-marker open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an operator's filter beside a leaked marker reaches the opened program" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE flea-operator_icd.json$')"
check "and the leaked marker does not" "1" "$(echo "$out" | grep -c '^DISABLE_MARKER unset$')"

: > "$opened"
# An operator's own list carries no marker, so it must survive into the program they open.
VK_ICD_FILENAMES=/tmp/flea-operator-icd.json VK_DRIVER_FILES=/tmp/flea-operator-driver.json \
  VK_LOADER_DRIVERS_DISABLE=flea-operator_icd.json PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the operator-list open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an operator's own ICD list reaches the opened program" "1" "$(echo "$out" | grep -c '^ICD /tmp/flea-operator-icd.json$')"
check "and so does their own driver file list" "1" "$(echo "$out" | grep -c '^DRIVER_FILES /tmp/flea-operator-driver.json$')"
check "and so does their own driver filter" "1" "$(echo "$out" | grep -c '^DRIVERS_DISABLE flea-operator_icd.json$')"

: > "$opened"
# An exported but empty marker is absent, so it must not turn an operator's own list into a pin.
VK_ICD_FILENAMES=/tmp/flea-operator-icd.json VK_DRIVER_FILES=/tmp/flea-operator-driver.json FLEA_VK_PIN= \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the empty-marker open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an empty marker leaves an operator's ICD list alone" "1" "$(echo "$out" | grep -c '^ICD /tmp/flea-operator-icd.json$')"
check "and leaves their driver file list alone" "1" "$(echo "$out" | grep -c '^DRIVER_FILES /tmp/flea-operator-driver.json$')"

: > "$opened"
# What the launcher traded for its own startup, the program it opens gets back, and nothing else.
env -u QT_QPA_PLATFORMTHEME QS_ICON_THEME=Yaru-blue FLEA_QT_THEME=gtk3 \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the traded-theme open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an opened program gets the traded platform theme back" "THEME gtk3" "$(echo "$out" | grep '^THEME ')"
check "and not the icon theme Flea named for Quickshell" "ICON_THEME unset" "$(echo "$out" | grep '^ICON_THEME ')"
check "and not the marker that said so" "THEME_MARKER unset" "$(echo "$out" | grep '^THEME_MARKER ')"

: > "$opened"
# The tear-off hand-off belongs to the one window ui/TabBar.qml starts, so nothing this window launches replays it.
FLEA_TAB_SOURCE_PID=111 FLEA_TAB_CURSOR=same.txt FLEA_TAB_TOKEN=old-lift \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the tear-off open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an opened program does not inherit the tab source pid" "TAB_PID unset" "$(echo "$out" | grep '^TAB_PID ')"
check "and not the tab cursor name" "TAB_CURSOR unset" "$(echo "$out" | grep '^TAB_CURSOR ')"
check "and not the tab lift token" "TAB_TOKEN unset" "$(echo "$out" | grep '^TAB_TOKEN ')"

: > "$opened"
# No marker is no trade, so an operator's own platform theme reaches the program they opened.
env QT_QPA_PLATFORMTHEME=qt6ct QS_ICON_THEME=Papirus \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the untraded open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an unmarked launch leaves the platform theme alone" "THEME qt6ct" "$(echo "$out" | grep '^THEME ')"
check "and leaves an operator's own icon theme alone" "ICON_THEME Papirus" "$(echo "$out" | grep '^ICON_THEME ')"

: > "$opened"
# An exported but empty marker is absent, the rule the pin marker beside it already follows.
env QT_QPA_PLATFORMTHEME=qt6ct QS_ICON_THEME=Papirus FLEA_QT_THEME= \
  PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1 | cat >/dev/null
check "the empty-theme-marker open returned success" "0" "${PIPESTATUS[0]}"
wait_for_line "$opened" '^THP_enabled'
out=$(cat "$opened")
check "an empty theme marker hands nothing back" "THEME qt6ct" "$(echo "$out" | grep '^THEME ')"
check "and leaves the icon theme it found alone" "ICON_THEME Papirus" "$(echo "$out" | grep '^ICON_THEME ')"

: > "$opened"
PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/linkfile" >/dev/null 2>&1
wait_for_line "$opened" '^THP_enabled'
check "a symlink to a file is resolved to its target" "1" "$(grep -c "^ARGV open $D/file.txt$" "$opened")"

# A leading dash and an embedded newline both survive canonicalization as one absolute argument.
: > "$opened"; : > "$last_arg"
PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/-dash.txt" >/dev/null 2>&1
wait_for_line "$opened" '^THP_enabled'
check "a name starting with a dash is handed over absolute, so it is never read as a flag" \
  "$D/-dash.txt" "$(cat "$last_arg")"
check "and it is still exactly two arguments" "1" "$(grep -c '^NARGS 2$' "$opened")"
: > "$opened"; : > "$last_arg"
PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/$newline_name" >/dev/null 2>&1
wait_for_line "$opened" '^THP_enabled'
check "a name with a newline in it arrives whole and unsplit" \
  "$D/$newline_name" "$(cat "$last_arg")"
check "and it is still exactly two arguments too" "1" "$(grep -c '^NARGS 2$' "$opened")"

PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/dir" >/dev/null 2>&1
check "a directory is refused with its own status" "3" "$?"
PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/linkdir" >/dev/null 2>&1
check "and so is a symlink to one" "3" "$?"

out=$(PATH="$D/bin:/usr/bin:/bin" $BIN --open "$D/broken" 2>&1)
rc=$?
check "a broken symlink is an error status" "2" "$rc"
check "and one sentence, with no errno" "0" "$(echo "$out" | grep -c 'os error')"
check "and that sentence names the file" "1" "$(echo "$out" | grep -c 'could not be opened')"

out=$(env PATH=/nonexistent-flea-test-path $BIN --open "$D/file.txt" 2>&1)
rc=$?
check "a missing gio is an error status" "2" "$rc"
check "and is elided too" "0" "$(echo "$out" | grep -c 'os error')"
# Without this the pair cannot tell a failed spawn from a --open that was never implemented.
check "and that sentence names the handler" "1" "$(echo "$out" | grep -c 'nothing on this system could be asked')"

# The launcher's own refusal. A spawn that is never waited on reports 0 here, which is what put a
# green status on an open that never happened.
out=$(env PATH="$D/failbin:/usr/bin:/bin" $BIN --open "$D/file.txt" 2>&1)
rc=$?
check "a launcher that refuses is an error status, not a green handoff" "2" "$rc"
# canonicalize already proved the file is there, so the refusal sentence says no application took it.
check "and its refusal is one sentence saying no application opened it" "1" \
  "$(echo "$out" | grep -c 'no application on this system opened that file')"
check "with no errno in it" "0" "$(echo "$out" | grep -c 'os error')"

out=$($BIN --open 2>&1 </dev/null)
rc=$?
check "--open with no path exits 2" "2" "$rc"
check "--open usage names its path and optional gallery" "1" "$(echo "$out" | grep -F -c -- '--open <path> [images...]')"

# Every program the openers hand off to by name must be shipped by a PKGBUILD dependency, or the
# package installs and the button it belongs to does nothing at all. The three sources are src/open.rs,
# src/terminal_launch.rs and ui/Opener.qml, derived above; wl-copy shipped undeclared until this check saw it.
# The table is here rather than from pacman so the check runs off the box too, and a handoff with no
# row in it is itself a failure.
handoff_package() {
  case "$1" in
    gio) printf 'glib2' ;;
    xdg-terminal-exec) printf 'xdg-terminal-exec' ;;
    wl-copy) printf 'wl-clipboard' ;;
    *) printf '' ;;
  esac
}
handoffs=$(printf '%s\n%s\n%s\n' "$open_handoff" "$terminal_handoff" "$opener_qml_handoff" | sort -u)
# The denominator, because a derived loop over nothing reports green having checked nothing: a
# renamed file or a handoff name this grep cannot match would otherwise pass in silence.
check "the three openers hand off to three programs by name" "3" "$(printf '%s\n' "$handoffs" | grep -c .)"
for handoff in $handoffs; do
  package=$(handoff_package "$handoff")
  check "$handoff is a handoff this suite knows the package for" "1" "$([ -n "$package" ] && echo 1 || echo 0)"
  check "PKGBUILD depends on $package, which ships $handoff" "1" "$( (. ./PKGBUILD && printf '%s\n' "${depends[@]}") | grep -cxF "$package")"
done

# The stub flea-gui is what exec_window launched, so it inherits huge pages off; --open must hand them back.
: > "$last_arg"
printf '#!/bin/sh\ngrep -i "^THP_enabled" /proc/self/status | sed "s/^/QS /"\nexec %s --open %s\n' "$BIN_REAL" "$D/file.txt" > "$D/bin/flea-gui"
chmod +x "$D/bin/flea-gui"
: > "$opened"
out=$(env WAYLAND_DISPLAY=flea-modes-test-display PATH="$D/bin:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
# src/open.rs:43 waits for the launcher, so the stub's record is whole when the chain returns and this wait returns at once.
wait_for_line "$opened" '^THP_enabled'
check "the shell inherited huge pages off" "1" "$(echo "$out" | grep -c '^QS THP_enabled:[[:space:]]*0')"
check "and the opened program got them back" "1" "$(grep -c '^THP_enabled:[[:space:]]*1' "$opened")"
sandbox_remove "$D"
