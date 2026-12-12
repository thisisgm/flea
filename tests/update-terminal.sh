# shellcheck shell=bash
# shellcheck disable=SC2016
# Sourced by update.sh after the Nightly feed and package stubs are set up.
terminal_done="$D/terminal.done"
terminal_package="$D/terminal.package"
terminal_release="$D/terminal.release"
mkfifo "$terminal_release" || exit 1
exec {release_fd}<>"$terminal_release" || exit 1

stub xdg-terminal-exec '
[ "$1" = --app-id=org.omarchy.terminal ] && [ "$2" = --title=Flea ] && [ "$3" = -e ] || exit 89
shift 3
[ "$1" = /bin/sh ] || exit 88
shift
"$STUB_TERMINAL_SHELL" "$@"
printf "%s\n" "$?" > "$STUB_DONE"'
stub sudo '
[ "$1" = -- ] && [ "$2" = /usr/bin/pacman ] && [ "$3" = -U ] &&
  [ "$4" = --noconfirm ] && [ "$5" = --ask ] && [ "$6" = 4 ] && [ "$#" = 7 ] || exit 90
printf "%s\n" "$7" > "$STUB_PACKAGE"
IFS= read -r _ < "$STUB_RELEASE" || exit 91
[ "$(/usr/bin/cat "$7")" = abc ] || exit 92
if [ "$STUB_TERMINAL_CODE" = kill ]; then
  exec 9<&-
  kill -KILL "$PPID"
  exit 0
fi
case "$STUB_TERMINAL_CODE" in
  129) kill -HUP "$PPID"; exit 42 ;;
  130) kill -INT "$PPID"; exit 42 ;;
  143) kill -TERM "$PPID"; exit 42 ;;
esac
exit "$STUB_TERMINAL_CODE"'

terminal_case() {
  local terminal_shell="$1" terminal_code="$2" package
  local label="${1##*/} $2"
  : > "$terminal_package"
  : > "$terminal_done"
  "${cli_env[@]}" "${release_env[@]}" STUB_FEED="$feed" STUB_NO_POLKIT=1 \
    STUB_PACKAGE="$terminal_package" STUB_RELEASE="$terminal_release" \
    STUB_DONE="$terminal_done" STUB_TERMINAL_CODE="$terminal_code" \
    STUB_TERMINAL_SHELL="$terminal_shell" "$BIN" --update 2>"$D/stderr"
  check "Nightly falls back to a terminal ($label)" "0" "$?"
  wait_for_line "$terminal_package" '^/' || { echo "FAIL terminal did not reach sudo"; exit 1; }
  IFS= read -r package < "$terminal_package"
  if [ "$terminal_code" = 0 ]; then
    "${cli_env[@]}" "${release_env[@]}" STUB_FEED="$feed" "$BIN" --update 2>"$D/stderr"
    check "a second update can finish while the terminal holds the package" "0" "$?"
    check "the sweep left the delayed consumer's package" "abc" "$(cat "$package")"
  fi
  printf 'go\n' >&"$release_fd"
  wait_for_line "$terminal_done" '^[0-9]' || { echo "FAIL terminal did not exit"; exit 1; }
  if [ "$terminal_code" = kill ]; then
    check "a killed terminal leaves a package for the next sweep" "137|abc" "$(cat "$terminal_done")|$(cat "$package")"
    "${cli_env[@]}" "${release_env[@]}" STUB_FEED="$feed" "$BIN" --update 2>"$D/stderr"
    check "the next update reclaims a killed terminal's package" "0" "$?"
  else
    check "terminal preserved the install exit status ($label)" "$terminal_code" "$(cat "$terminal_done")"
  fi
  check "the terminal package and marked directory are gone ($label)" "" \
    "$(test ! -e "${package%/*}" || printf '%s\n' "${package%/*}")"
}

for terminal_code in 0 1 129 130 143 kill; do
  terminal_case /bin/bash "$terminal_code"
done
if dash_path=$(command -v dash); then
  for terminal_code in 0 1 129 130 143; do
    terminal_case "$dash_path" "$terminal_code"
  done
fi
exec {release_fd}>&-

# Exercise Stable downgrade backups through the package authorization path.
stable_state="$D/downgrade-state"
stable_ui="$stable_state/flea/ui.json"
"${cli_env[@]}" XDG_STATE_HOME="$stable_state" "$BIN" --channel stable >"$D/stdout"; rc=$?
check "the downgrade fixture selects Stable" "stable (user)|0" "$(cat "$D/stdout")|$rc"
cp "$stable_ui" "$D/first-ui.json"
stub pkexec '
[ "$#" = 7 ] && [ "$*" = "--disable-internal-agent /usr/bin/pacman -S --noconfirm --ask 4 flea" ] || exit 90
exit 126'

refuse_stable_switch() {
  local label="$1" status
  : > "$calls"
  (
    if [ "$#" -eq 2 ]; then umask "$2" || exit 1; fi
    "${cli_env[@]}" XDG_STATE_HOME="$stable_state" STUB_OWNER=flea-nightly \
      STUB_INSTALLED=0.4.4nightly.20261210.42-1 STUB_VALIDATED=None STUB_STABLE_VERSION=0.4.3-1 \
      "$BIN" --update
  ) 2>"$D/stderr"; status=$?
  check "$label reaches authorization and propagates refusal" "2|1|1" \
    "$status|$(called pkexec)|$(grep -Fxc 'flea: pkexec/pacman could not install flea (exit status: 126)' "$D/stderr")"
  # Sample input: flea: backed up settings to /state/flea/ui.json.1765400000000000000.pre-downgrade.bak
  reported_backup=$(sed -n 's/^flea: backed up settings to //p' "$D/stderr")
  check "$label reports a complete backup of current settings" "0" "$(cmp -s "$stable_ui" "$reported_backup"; printf '%s' "$?")"
}

refuse_stable_switch "first Stable switch"
first_backup=$reported_backup
for attempt in 2 3; do
  refuse_stable_switch "Stable switch retry $attempt"
  check "retry $attempt reports the original backup" "$first_backup" "$reported_backup"
done
backups=("$stable_ui".*.pre-downgrade.bak)
check "three refusals left exactly one backup" "1" "${#backups[@]}"

# Trailing whitespace changes the saved bytes while preserving the selected channel.
printf '\n' >> "$stable_ui"
refuse_stable_switch "Stable switch after settings change"
backups=("$stable_ui".*.pre-downgrade.bak)
check "changed settings left two backups" "2" "${#backups[@]}"
check "the first backup still holds the original settings" "0" "$(cmp -s "$D/first-ui.json" "$first_backup"; printf '%s' "$?")"
second_backup=$reported_backup
cp "$stable_ui" "$D/second-ui.json"

partial_backup="$stable_ui.1.pre-downgrade.bak"
printf '{' > "$partial_backup"
printf '\n' >> "$stable_ui"
refuse_stable_switch "Stable switch beside a partial backup"
backups=("$stable_ui".*.pre-downgrade.bak)
check "partial backup required a fourth file" "4" "${#backups[@]}"
check "the partial backup stays untouched" "{" "$(cat "$partial_backup")"
check "the second backup still holds the changed settings" "0" "$(cmp -s "$D/second-ui.json" "$second_backup"; printf '%s' "$?")"

stable_state="$D/masked-downgrade-state"
stable_ui="$stable_state/flea/ui.json"
mkdir -p "${stable_ui%/*}" && cp "$D/first-ui.json" "$stable_ui" || exit 1
for attempt in 1 2 3 4; do
  refuse_stable_switch "Stable switch under umask 0477 (attempt $attempt)" 0477
done
mapfile -d '' -t backups < <(find "${stable_ui%/*}" -maxdepth 1 -name 'ui.json.*.pre-downgrade.bak' -print0)
check "umask 0477 refusals left exactly one backup" "1" "${#backups[@]}"
check "umask 0477 backup modes are 0600" "600" "$(stat -c '%a' -- "${backups[@]}")"
check "umask 0477 backup matches ui.json" "0" "$(cmp -s "$stable_ui" "${backups[0]:-}"; printf '%s' "$?")"
check "umask 0477 refusals left ui.json unchanged" "0" "$(cmp -s "$D/first-ui.json" "$stable_ui"; printf '%s' "$?")"
check "umask 0477 refusals left no staging files" "" "$(find "${stable_ui%/*}" -maxdepth 1 -name '*.tmp' -print)"
