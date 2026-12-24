#!/bin/bash
# Drives the real binary and asserts the mode contract, since main() is only reachable here.
set -u
# Hard rule 9's guard, which owns FIXTURE_ROOT and every create and delete below.
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1

BIN=${FLEA_BIN:-./target/debug/flea}
# Without this every case below drives a missing binary and reports the result as a product failure.
[ -x "$BIN" ] || { echo "modes.sh: $BIN is missing, run cargo build" >&2; exit 1; }
# current_exe() answers with the kernel's own resolved path, so the expectation is resolved the same way.
BIN_REAL=$(readlink -f "$BIN")
# Isolate the executable from a real sibling flea-gui so only the recording child can run.
MODE_BIN=$(mktemp -d "$FIXTURE_ROOT/flea-modes-bin.XXXXXXXX") || exit 1
: > "$MODE_BIN/.flea-test-sandbox"
cp "$BIN_REAL" "$MODE_BIN/flea" || exit 1
BIN="$MODE_BIN/flea"
BIN_REAL=$(readlink -f "$BIN")
trap 'sandbox_remove "$MODE_BIN"' EXIT
# Named, not re-derived from ui_dir's own walk, which an installed /usr/share/flea/ui outranks.
UI_REAL=$(readlink -f .)/ui
# An operator exporting any of these would answer for src/gui.rs, which is the thing under test here.
unset FLEA_FRONTEND QSG_RHI_BACKEND FLEA_RENDERER_AUTOMATIC QT_VK_PHYSICAL_DEVICE_INDEX VK_DRIVER_FILES VK_ICD_FILENAMES QS_ICON_THEME FLEA_QT_THEME \
  FLEA_PREFETCH FLEA_PREFETCH_SHELL VK_ADD_DRIVER_FILES VK_LOADER_DRIVERS_SELECT VK_LOADER_DRIVERS_DISABLE FLEA_VK_DISABLE \
  NODEVICE_SELECT FLEA_NODEVICE_SELECT
fail=0
# Every --gui launch below may cache its Vulkan probe under XDG_CACHE_HOME or ~/.cache, so none of them reaches the operator's own.
CACHE_ROOT="$FIXTURE_ROOT/flea-modes-cache-$$"
sandbox_make "$CACHE_ROOT"
export XDG_CACHE_HOME="$CACHE_ROOT"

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

# A handoff that spawns returns before its child has written anything, so the suite waits for the
# child's own line instead of for a fixed time. The 0.2 s guess it replaced survived 20 runs under
# twenty-four spinners here and failed 2 of 2 once the child's first write was delayed by 0.4 s, and
# every failure that run recorded was a check reading a log the child had not written to yet. The wait is
# bounded and gives up silently: the check that follows reads the same log and fails on the missing line.
wait_for_line() {
  local file="$1" pattern="$2" waited=0
  while [ "$waited" -lt 200 ]; do
    grep -q "$pattern" "$file" 2>/dev/null && return 0
    waited=$((waited + 1))
    sleep 0.05
  done
  return 1
}

. ./tests/lib/modes-startup.sh || exit 1
. ./tests/lib/modes-open.sh || exit 1
. ./tests/lib/modes-terminal.sh || exit 1

# Issue 41. A handler declaring Terminal=true has to be run inside a terminal or it maps no window
# at all, and which programs need one is the desktop database's judgement, never Flea's. This drives
# the real gio against an isolated XDG_DATA_HOME and XDG_CONFIG_HOME, so the operator's own MIME
# state is neither read nor written, and a stub xdg-terminal-exec records whether it was reached.
T="$FIXTURE_ROOT/flea-terminal-entry-$$"
sandbox_make "$T"
mkdir -p "$T/data/applications" "$T/config" "$T/bin"
terminal_log="$T/ran.log"
{ printf '#!/bin/sh\n'; printf 'printf "HANDLER %%s\\n" "$*" >> %q\n' "$terminal_log"; } > "$T/bin/flea-t41-handler"
chmod +x "$T/bin/flea-t41-handler"
# What glib runs a Terminal=true entry inside; glib names this one, not src/terminal.rs, so it is
# not derived, and it records the call and then runs the command itself.
{ printf '#!/bin/sh\n'; printf 'printf "TERMINAL %%s\\n" "$*" >> %q\n' "$terminal_log"; printf 'exec "$@"\n'; } > "$T/bin/xdg-terminal-exec"
chmod +x "$T/bin/xdg-terminal-exec"
{
  printf '[Desktop Entry]\n'
  printf 'Type=Application\n'
  printf 'Name=Flea issue 41 handler\n'
  printf 'Exec=flea-t41-handler %%f\n'
  printf 'Terminal=true\n'
  printf 'NoDisplay=true\n'
  printf 'MimeType=text/plain;\n'
} > "$T/data/applications/flea-t41.desktop"
printf '[Default Applications]\ntext/plain=flea-t41.desktop\n' > "$T/config/mimeapps.list"
printf 'hello\n' > "$T/note.txt"
# Built if the tool is here and skipped if it is not; the checks below read the run, not this.
update-desktop-database "$T/data/applications" >/dev/null 2>&1
: > "$terminal_log"
env XDG_DATA_HOME="$T/data" XDG_CONFIG_HOME="$T/config" XDG_DATA_DIRS=/usr/share \
  PATH="$T/bin:/usr/bin:/bin" $BIN --open "$T/note.txt" >/dev/null 2>&1
rc=$?
# The handler runs inside the terminal wrapper, so its own line arrives after gio has been reaped.
wait_for_line "$terminal_log" '^HANDLER '
check "a Terminal=true handler is reached at all" "1" "$(grep -c '^HANDLER ' "$terminal_log")"
check "and it is run inside a terminal, which is the window the operator never saw" "1" \
  "$(grep -c '^TERMINAL ' "$terminal_log")"
check "and --open reports the launcher's own success" "0" "$rc"
sandbox_remove "$T"

# The existing modes must not have moved.
out=$(printf '{"c":"quit"}\n' | $BIN --backend)
check "--backend still runs" "0" "$?"

D="$FIXTURE_ROOT/flea-modes-test-$$"
sandbox_make "$D"
mkdir -p "$D"; : > "$D/a.txt"
$BIN --prewarm "$D" 1 "$D/out.json" >/dev/null 2>&1
check "--prewarm still runs" "0" "$?"
sandbox_remove "$D"

# A bad second argument to --default is a usage error, not a silent no-op.
out=$($BIN --default bogus 2>&1 >/dev/null </dev/null)
rc=$?
check "--default bogus is a usage error" "2" "$rc"
check "and names the accepted shape" "1" "$(echo "$out" | grep -c -- '--default takes nothing, off, or --no-udiskie')"

out=$($BIN --udiskie bogus 2>&1 >/dev/null </dev/null)
rc=$?
check "--udiskie bogus is a usage error" "2" "$rc"
check "and names the accepted shape" "1" "$(echo "$out" | grep -c -- '--udiskie takes nothing, or off')"

out=$($BIN --icons bogus 2>&1 >/dev/null </dev/null)
rc=$?
check "--icons bogus is a usage error" "2" "$rc"
check "and names the accepted shapes" "1" "$(echo "$out" | grep -c -- '--icons takes nothing, sync, or off')"

# A launch syncs the icons of its own home, and a run whose state lives elsewhere writes none.
D="$FIXTURE_ROOT/flea-icons-sync-test-$$"
sandbox_make "$D"
mkdir -p "$D/home" "$D/bin" "$D/omarchy/icons/papercraft"
printf '#!/bin/sh\nexit 0\n' > "$D/bin/omarchy-theme-set-icons"
chmod +x "$D/bin/omarchy-theme-set-icons"
icons() { env HOME="$D/home" XDG_STATE_HOME="$1" OMARCHY_PATH="$D/omarchy" PATH="$D/bin:$PATH" "$BIN" --icons "${@:2}" 2>&1; }
check "a run with its state outside the home syncs no icons" "icons: skipped, XDG_STATE_HOME is outside this home" "$(icons "$D/state" sync)"
check "and writes no overlay" "0" "$([ -e "$D/home/.config" ] && echo 1 || echo 0)"
check "a first sync installs the icons" "icons: installed 2 templates (papercraft)" "$(icons "$D/home/.local/state" sync)"
check "a second sync changes nothing" "icons: up to date" "$(icons "$D/home/.local/state" sync)"
check "--icons off removes them" "icons: removed 2 templates" "$(icons "$D/home/.local/state" off)"
check "and a later sync leaves them off" "icons: off, run flea --icons to turn them on" "$(icons "$D/home/.local/state" sync)"
check "--icons turns them back on" "icons: installed 2 templates (papercraft)" "$(icons "$D/home/.local/state")"
sandbox_remove "$D"

# With no desktop entry installed, --default must refuse and touch nothing: pointing
# xdg-mime or Hyprland's bindings at an uninstalled binary would be a claim on nothing.
D="$FIXTURE_ROOT/flea-default-missing-test-$$"
sandbox_make "$D"
mkdir -p "$D/data" "$D/config/hypr"
printf -- '-- stock omarchy bindings\n' > "$D/config/hypr/bindings.lua"
out=$(env XDG_DATA_HOME="$D/data" XDG_DATA_DIRS="$D/no-such-data-dir" XDG_CONFIG_HOME="$D/config" \
  $BIN --default 2>&1)
rc=$?
check "--default refuses when its desktop entry is not installed, with the status the Settings row reads" "3" "$rc"
check "and names what is missing" "1" "$(echo "$out" | grep -c 'is not installed')"
check "and mimeapps.list is never created" "0" "$([ -e "$D/config/mimeapps.list" ] && echo 1 || echo 0)"
check "and bindings.lua is left untouched" "-- stock omarchy bindings" "$(cat "$D/config/hypr/bindings.lua")"
sandbox_remove "$D"

# At a terminal --picker restarts the portal as Settings does; piped, it leaves that to its caller.
sandbox_root_ok
D=$(mktemp -d "$SANDBOX_ROOT/flea-portal-restart-test.XXXXXX") || exit 1
: > "$D/$SANDBOX_MARKER"
mkdir -p "$D/data/xdg-desktop-portal/portals" "$D/config/hypr" "$D/bin"
: > "$D/data/xdg-desktop-portal/portals/flea.portal"
printf -- '-- stock omarchy bindings\n' > "$D/config/hypr/bindings.lua"
# Sample input: systemctl --user try-restart xdg-desktop-portal.service
printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> "%s/restarts"\nexit "$(cat "%s/restart-status")"\n' "$D" "$D" > "$D/bin/systemctl"
# Only the real readiness command is accepted, and the reply and exit status belong to this fixture.
printf '#!/bin/sh\ncase "$*" in\n  "--user --auto-start=no --timeout=5s get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.FileChooser version") ;;\n  *) exit 9 ;;\nesac\ncat "%s/probe-reply"\nexit "$(cat "%s/probe-status")"\n' "$D" "$D" > "$D/bin/busctl"
# hyprctl unreachable, so the float block is written but the operator's own Hyprland is never reloaded.
printf '#!/bin/sh\nexit 1\n' > "$D/bin/hyprctl"
chmod 755 "$D/bin/systemctl" "$D/bin/busctl" "$D/bin/hyprctl"
echo 0 > "$D/restart-status"
echo 0 > "$D/probe-status"
printf 'u 4\n' > "$D/probe-reply"
picker_env=(env XDG_DATA_HOME="$D/data" XDG_DATA_DIRS="$D/no-such-data-dir" XDG_CONFIG_HOME="$D/config" XDG_CURRENT_DESKTOP=Hyprland
  PATH="$D/bin:/usr/bin:/bin")
# script(1) runs the command on a pseudo-terminal; the first argument is shell redirection applied inside it.
at_terminal() { local redirect=$1; shift; script -qec "$(printf '%q ' "${picker_env[@]}" "$BIN_REAL" "$@") $redirect" /dev/null </dev/null | tr -d '\r'; }
restarts() { cat "$D/restarts" 2>/dev/null | wc -l | tr -d ' '; }
restarted="xdg-desktop-portal restarted if it was running, so file dialogs follow now"
at_startup="xdg-desktop-portal reads this at startup: systemctl --user restart xdg-desktop-portal"
command -v script >/dev/null || check "script(1) is installed for the terminal cases" "yes" "no"
out=$("${picker_env[@]}" "$BIN_REAL" --picker 2>&1 </dev/null)
check "a piped --picker claims" "1" "$(grep -c 'flea;gtk, written to' <<<"$out")"
check "a piped --picker restarts nothing" "0" "$(restarts)"
check "and ends on the restart command instead" "$at_startup" "$(grep '^xdg-desktop-portal ' <<<"$out")"
out=$(at_terminal "" --picker off)
check "--picker off at a terminal restarts the portal once, with the switch's exact command" \
  "--user try-restart xdg-desktop-portal.service" "$(cat "$D/restarts" 2>/dev/null)"
check "and says file dialogs follow now" "$restarted" "$(grep '^xdg-desktop-portal ' <<<"$out")"
# Only stdout decides: a terminal on stdin and stderr with stdout in a file is a script capturing it.
at_terminal "> $(printf '%q' "$D/captured")" --picker >/dev/null
check "a terminal run whose stdout is redirected restarts nothing" "1" "$(restarts)"
check "and its captured output names the restart command" "$at_startup" "$(grep '^xdg-desktop-portal ' "$D/captured")"
out=$(at_terminal "</dev/null 2>/dev/null" --picker off)
check "stdout on a terminal restarts, whatever stdin and stderr are" "2" "$(restarts)"
check "and says so" "$restarted" "$(grep '^xdg-desktop-portal ' <<<"$out")"
echo 1 > "$D/restart-status"
out=$(at_terminal "" --picker)
check "a refused restart is still tried once" "3" "$(restarts)"
check "and ends on the restart command, not a claim it happened" "$at_startup" "$(grep '^xdg-desktop-portal ' <<<"$out")"
# A desktop-specific portals.conf is the one user file the portal reads, so the claim edits it and off restores it.
echo 0 > "$D/restart-status"
shadow="$D/config/xdg-desktop-portal/hyprland-portals.conf"
nautilus=$'[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=gnome;gtk\n'
printf '%s' "$nautilus" > "$shadow"
out=$(at_terminal "" --picker)
check "the claim names the desktop file it wrote" "1" "$(grep -c 'written to .*hyprland-portals.conf, the file xdg-desktop-portal reads on this desktop' <<<"$out")"
check "and the backend it replaced" "1" "$(grep -c 'it named gnome;gtk before, and the undo below puts that back' <<<"$out")"
check "the desktop file now routes the chooser to flea" "1" "$(grep -cx 'org.freedesktop.impl.portal.FileChooser=flea;gtk' "$shadow")"
check "and keeps the note naming what it replaced" "1" "$(grep -cx '# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk' "$shadow")"
check "and keeps its default line" "1" "$(grep -cx 'default=hyprland;gtk' "$shadow")"
check "a routed claim at a terminal restarts the portal" "4" "$(restarts)"
check "and says file dialogs follow now" "$restarted" "$(grep '^xdg-desktop-portal ' <<<"$out")"
check "an older Flea's portals.conf line is still there before the undo" "1" "$(grep -cx 'org.freedesktop.impl.portal.FileChooser=flea;gtk' "$D/config/xdg-desktop-portal/portals.conf")"
# The undo reads the directory, not the session: an off run over ssh has no XDG_CURRENT_DESKTOP.
no_desktop=(env -u XDG_CURRENT_DESKTOP)
for setting in "${picker_env[@]:1}"; do [ "$setting" = XDG_CURRENT_DESKTOP=Hyprland ] || no_desktop+=("$setting"); done
out=$(script -qec "$(printf '%q ' "${no_desktop[@]}" "$BIN_REAL" --picker off)" /dev/null </dev/null | tr -d '\r')
check "--picker off puts the replaced backend back byte for byte" "${nautilus}x" "$(cat "$shadow"; printf x)"
check "and says so, without the session's desktop to name the file" "1" "$(grep -c 'gnome;gtk put back in .*hyprland-portals.conf' <<<"$out")"
check "and removes the portals.conf an older Flea left, naming it" "1" "$(grep -c "Flea's override in .*portals[.]conf was removed" <<<"$out")"
check "which is gone" "no" "$([ -e "$D/config/xdg-desktop-portal/portals.conf" ] && echo yes || echo no)"
check "and restarts the portal once more" "5" "$(restarts)"
# Without the session's desktop a claim cannot tell which file the portal reads, so it refuses before either half writes.
binds_before=$(cat "$D/config/hypr/bindings.lua"; printf x)
out=$(script -qec "$(printf '%q ' "${no_desktop[@]}" "$BIN_REAL" --picker); echo rc=\$?" /dev/null </dev/null | tr -d '\r')
check "a claim with no desktop named beside a desktop file refuses" "1" "$(grep -c 'The desktop is unknown, so Flea cannot tell whether this desktop reads .*hyprland-portals.conf' <<<"$out")"
check "and exits 1" "1" "$(grep -cx 'rc=1' <<<"$out")"
check "and leaves that file as it was" "${nautilus}x" "$(cat "$shadow"; printf x)"
check "and writes no picker window rule into bindings.lua" "$binds_before" "$(cat "$D/config/hypr/bindings.lua"; printf x)"
check "and writes no portals.conf behind it" "no" "$([ -e "$D/config/xdg-desktop-portal/portals.conf" ] && echo yes || echo no)"
check "and restarts nothing" "5" "$(restarts)"
# With no desktop named and no desktop file, portals.conf is the only user file the portal can read.
[ -n "$D" ] && [[ "$D" = /* ]] && [ -f "$D/$SANDBOX_MARKER" ] && [[ "$shadow" = "$D/"* ]] && rm -- "$shadow"
out=$(script -qec "$(printf '%q ' "${no_desktop[@]}" "$BIN_REAL" --picker); echo rc=\$?" /dev/null </dev/null | tr -d '\r')
check "a claim with no desktop named and no desktop file writes portals.conf" "1" "$(grep -c 'flea;gtk, written to .*/xdg-desktop-portal/portals.conf' <<<"$out")"
check "and exits 0" "1" "$(grep -cx 'rc=0' <<<"$out")"
check "and restarts the portal" "6" "$(restarts)"
[ -n "$D" ] && [[ "$D" = /* ]] && [ -f "$D/$SANDBOX_MARKER" ] && rm -- "$D/config/hypr/bindings.lua"
out=$("${picker_env[@]}" "$BIN_REAL" --picker 2>&1 </dev/null)
rc=$?
check "a non-Omarchy picker claim routes the chooser and exits 0" "0" "$rc"
check "and skips the window rule without an Omarchy loader" "1" \
  "$(grep -cxF 'window: skipped (not an Omarchy Hyprland session)' <<<"$out")"
check "and leaves bindings.lua absent" "no" "$([ -e "$D/config/hypr/bindings.lua" ] && echo yes || echo no)"
# A routed Omarchy claim whose window half fails still restarts the portal.
printf '%s\n' 'require("default.hypr.omarchy")' > "$D/config/hypr/hyprland.lua"
out=$(at_terminal '; echo rc=$?' --picker)
check "a routed claim whose window half failed names that failure" "1" "$(grep -c 'bindings.lua could not be read' <<<"$out")"
check "and exits 1" "1" "$(grep -cx 'rc=1' <<<"$out")"
check "and still restarts the portal" "7" "$(restarts)"
check "and says file dialogs follow now" "$restarted" "$(grep '^xdg-desktop-portal ' <<<"$out")"
# An accepted restart still needs a working frontend, and a missing or unready one gets recovery commands.
printf -- '-- stock omarchy bindings\n' > "$D/config/hypr/bindings.lua"
echo 1 > "$D/probe-status"
out=$(at_terminal "" --picker)
check "a successful restart with a failed readiness call is tried once" "8" "$(restarts)"
check "and gives the restart command instead of claiming success" "$at_startup" "$(grep '^xdg-desktop-portal ' <<<"$out")"
check "and gives the journal command for the failed frontend" "1" "$(grep -c 'journalctl --user -u xdg-desktop-portal.service -b --no-pager' <<<"$out")"
echo 0 > "$D/probe-status"
printf 'u 0\n' > "$D/probe-reply"
out=$(at_terminal "" --picker)
check "a zero interface version still restarts only once" "9" "$(restarts)"
check "and is not reported as a ready frontend" "$at_startup" "$(grep '^xdg-desktop-portal ' <<<"$out")"
sandbox_remove "$D"

# An unknown flag is a usage error naming the flag, never a silent fallthrough.
out=$($BIN --nonsense 2>&1 </dev/null)
check "unknown flag names itself" "1" "$(echo "$out" | grep -c -- '--nonsense')"

# --select takes a file and opens its directory; --print-target is test-only, resolving the pair without a window.
out=$($BIN --select "file:///etc/hostname" --print-target 2>&1)
check "select: a file uri resolves to its parent and target" "/etc /etc/hostname" "$out"

out=$($BIN --select "/etc/hostname" --print-target 2>&1)
check "select: a bare path is accepted too" "/etc /etc/hostname" "$out"

out=$($BIN --select "file:///etc/does-not-exist" --print-target 2>&1)
check "select: a missing target still opens its directory" "/etc /etc/does-not-exist" "$out"

out=$($BIN --select "file:///home/gm/My%20Files/note.txt" --print-target 2>&1)
check "select: a percent-encoded uri decodes" "/home/gm/My Files /home/gm/My Files/note.txt" "$out"

# A relative --select names a child of the launch directory, so the pair is absolute before the window sees it.
D="$FIXTURE_ROOT/flea-relselect-$$"
sandbox_make "$D"
mkdir -p "$D/deep/er"
D_REAL=$(cd "$D" && pwd -P)
out=$(cd "$D" && "$BIN_REAL" --select note.txt --print-target 2>&1)
check "select: a bare relative name resolves against the launch directory" "$D_REAL $D_REAL/note.txt" "$out"
out=$(cd "$D/deep/er" && "$BIN_REAL" --select ../x --print-target 2>&1)
check "select: a dot dot name folds into an absolute pair" "$D_REAL/deep $D_REAL/deep/x" "$out"
out=$(cd "$D/deep/er" && "$BIN_REAL" --select ./sub/note.txt --print-target 2>&1)
check "select: a dot slash name drops the dot" "$D_REAL/deep/er/sub $D_REAL/deep/er/sub/note.txt" "$out"
# A stand-in flea-gui prints the start and select arguments the window is handed.
mkdir -p "$D/bin" "$D/home" "$D/data" "$D/cache"
cat > "$D/bin/flea-gui" <<'START_STUB'
#!/bin/sh
start=""; select=unset
while [ "$#" -gt 0 ]; do
  case "$1" in
    --select) select=$2; shift 2 ;;
    --) shift; start=$1; break ;;
    *) exit 2 ;;
  esac
done
printf 'START %s\nSELECT %s\n' "$start" "$select"
START_STUB
chmod +x "$D/bin/flea-gui"
relstart_launch() {
  local cwd="$1"; shift
  (cd "$cwd" && env -u FLEA_PATH -u FLEA_SELECT HOME="$D/home" XDG_DATA_HOME="$D/data" XDG_CACHE_HOME="$D/cache" \
    WAYLAND_DISPLAY=flea-modes-test-display PATH="$D/bin:/usr/bin:/bin" "$BIN_REAL" --gui "$@" 2>"$D/relstart.err" </dev/null)
}
relstart_check() {
  check "$1" "$2" "$3"
  [ "$2" = "$3" ] || sed 's/^/  launcher stderr: /' "$D/relstart.err"
}
out=$(relstart_launch "$D/deep" .)
relstart_check "start: a dot is handed over as the launch directory" "START $D_REAL/deep
SELECT unset" "$out"
out=$(relstart_launch "$D/deep" er/../er)
relstart_check "start: a relative folder is absolute and folded" "START $D_REAL/deep/er
SELECT unset" "$out"
out=$(relstart_launch "$D/deep" "$D_REAL/deep//er/")
relstart_check "start: an absolute folder is handed over byte for byte" "START $D_REAL/deep//er/
SELECT unset" "$out"
out=$(relstart_launch "$D/deep/er" --select ../x)
relstart_check "start: a relative reveal hands over an absolute pair" "START $D_REAL/deep
SELECT $D_REAL/deep/x" "$out"
sandbox_remove "$D"

# u1-nopin: a GPUI launch leaves adapter choice to GPUI, so the launcher hands its child no driver pin.
VKD="$FIXTURE_ROOT/flea-nopin-$$"
sandbox_make "$VKD"
mkdir -p "$VKD/bin" "$VKD/cache" "$VKD/data" "$VKD/home"
cat > "$VKD/bin/flea-gui" <<'STUB'
#!/bin/sh
printf 'DRIVER_FILES %s\n' "${VK_DRIVER_FILES-unset}"
STUB
chmod +x "$VKD/bin/flea-gui"
out=$(env XDG_CACHE_HOME="$VKD/cache" XDG_DATA_HOME="$VKD/data" HOME="$VKD/home" \
  WAYLAND_DISPLAY=flea-modes-test-display PATH="$VKD/bin:/usr/bin:/bin" $BIN --gui 2>&1 </dev/null)
check "a GPUI launch reaches the GPUI child with no driver pin" "1" "$(echo "$out" | grep -c '^DRIVER_FILES unset$')"
sandbox_remove "$VKD"
sandbox_remove "$CACHE_ROOT"

[ "$fail" -eq 0 ] && echo "modes: all checks passed"
exit $fail
