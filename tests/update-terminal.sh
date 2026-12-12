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
