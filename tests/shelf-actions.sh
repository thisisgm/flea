#!/usr/bin/env bash
. "$(dirname "$0")/headless-commons.sh"
# The shelf card's hover, strip, capture and LocalSend actions under synthetic hands; offscreen, no display or lock.
set -u
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1

if ! command -v qs >/dev/null; then
    echo "FAIL shelf-actions.sh: qs is not installed"
    exit 1
fi

# A dangling link resolves to nothing, and "/." would then copy the whole system into the fixture.
ui_kit=$(readlink -f ui/boot/Ui)
commons_kit=$(readlink -f ui/boot/Commons)
if [ ! -f "$ui_kit/PanelToolTip.qml" ] || [ ! -f "$commons_kit/Style.qml" ]; then
    echo "FAIL shelf-actions.sh: Omarchy's shell is not installed, so ui/boot leads nowhere"
    exit 1
fi

test_root=$(mktemp -d "$FIXTURE_ROOT/flea-shelf-actions-XXXXXX") || exit 1
sandbox_require "$test_root" || exit 1
: > "$test_root/$SANDBOX_MARKER" || exit 1
cleanup() { sandbox_remove "$test_root"; }
trap cleanup EXIT

# One part is one window with files of its own, so the parts run side by side.
prepare() {
    local dir=$1
    mkdir -p "$dir/config/shelf" "$dir/config/Ui" "$dir/bin" "$dir/home" "$dir/cache" "$dir/runtime" "$dir/old" \
        "$dir/state/flea" "$dir/state/omarchy/flea-shelf" || return 1
    chmod 700 "$dir/runtime" || return 1
    cp shelf/*.qml shelf/*.js "$dir/config/shelf/" || return 1
    cp -a "$ui_kit/." "$dir/config/Ui/" || return 1
    headless_commons "$test_root" "$dir/config/Commons" >/dev/null || return 1
    cp tests/shelf-actions.qml "$dir/config/shell.qml" || return 1
    cp tests/shelf-actions-mouse.js "$dir/config/" || return 1
    # The popup host and the rail are layer-shell windows, which offscreen Qt cannot map.
    cat > "$dir/config/Ui/KeyboardPanel.qml" <<'QML' || return 1
import QtQuick
Item {
  property Item anchorItem
  property var bar
  property var owner
  property bool open: false
  property Item focusTarget
  property int contentWidth
  property int contentHeight
  property QtObject mask
  readonly property real screenW: 2560
  readonly property real screenH: 1440
  function fittedContentWidth(w) { return w }
  function fittedContentHeight(h) { return h }
  width: contentWidth
  height: Math.max(560, contentHeight)
  visible: open
  onOpenChanged: if (open && focusTarget) focusTarget.forceActiveFocus()
}
QML
    cat > "$dir/config/shelf/ShelfRail.qml" <<'QML' || return 1
import QtQuick
Item {
  property string edge
  property int dwellMs
  property int held
  property int incoming: 0
  property color foreground
  signal dropped(var paths)
  signal dwelled()
  signal opened()
}
QML
    printf '%s\n' '{"shelf":{"enabled":true,"downloads":true,"recent":5}}' > "$dir/state/flea/ui.json" || return 1
    # What the shelf holds, written the way flea writes shelf.json.
    cat > "$dir/pile" <<'STUB' || return 1
#!/bin/bash
cd "$(dirname "$0")" || exit 1
rows=; clean=()
for path in "$@"; do
    pin=false
    case $path in pin:*) pin=true; path=${path#pin:} ;; esac
    clean+=("$path")
    rows="$rows${rows:+,}{\"path\":\"$path\",\"folder\":false,\"pinned\":$pin}"
done
printf '%s\n' "${clean[@]}" > now/held
printf '{"items":[%s]}\n' "$rows" > next.json
mv next.json state/omarchy/flea-shelf/shelf.json
STUB
    # The last case's files are set aside, so nothing here ever deletes.
    cat > "$dir/reset" <<'STUB' || return 1
#!/bin/bash
cd "$(dirname "$0")" || exit 1
[ -d now ] && mv now "old/$(date +%s%N)"
mkdir -p now/dl now/captures now/files now/trash
touch now/files/a now/files/b
./pile
STUB
    # Sample log line: "shelf trash --listed 66306:131:32768 /sandbox/now/dl/dl1".
    cat > "$dir/bin/flea" <<'STUB' || return 1
#!/bin/bash
cd "$(dirname "$0")/../now" || exit 1
printf '%s\n' "$*" >> ../calls.log
verb=$2
shift 2
# The identity flea prints for a regular file, and none for a file that is gone.
id() { stat -c '%d:%i:32768' "$1" 2>/dev/null || echo none; }
asked() { [ "$1" != --identity ] || echo "$(id "$2") "; }
held() { mapfile -t kept < <(grep . held); }
case $verb in
downloads)
    at=900
    for file in dl/*; do [ -e "$file" ] && [ $((900 - at)) -lt "$1" ] && { echo "$at $(asked "$2" "$file")$PWD/$file"; at=$((at - 1)); }; done
    [ -e exact ] && printf '1 0:0:32768 %s/dl/col\xef\xbf\xbd\x00636f6cff\n' "$PWD" ;;
captures)
    files=(captures/*); n=0; at=600
    for ((i=${#files[@]}-1; i>=0 && n<$1; i--)); do
        file=${files[i]}
        [ -e "$file" ] && { echo "$at $(asked "$3" "$file")$PWD/$file"; n=$((n + 1)); at=$((at - 1)); }
    done ;;
identity) for path in "$@"; do id "$path"; done ;;
add) held; ../pile "${kept[@]}" "$@" ;;
forget) held; mapfile -t kept < <(printf '%s\n' "${kept[@]}" | grep -vxF -- "$1"); ../pile "${kept[@]}" ;;
clear) ../pile; echo 1 ;;
piles) echo '1789426925000 1' ;;
restore) ../pile "$PWD/files/b"; echo 1 ;;
undo) ../pile "$PWD/files/b"; echo 'pile 1' ;;
size) echo "10 0" ;;
thumb) for path in "$@"; do printf 'none\t%s\n' "$path"; done ;;
trash)
    [ "$1" = --listed ] || { echo 'flea: a row came without its identity' >&2; exit 2; }
    shift
    paths=()
    while [ "$#" -gt 0 ]; do
        case $2 in file://*) ;; *) [ "$1" = "$(id "$2")" ] || { echo 'flea: changed since the shelf listed it' >&2; exit 2; } ;; esac
        paths+=("$2")
        shift 2
    done
    set -- "${paths[@]}"
    [ -z "$(printf '%s\n' "$@" | sort | uniq -d)" ] || { echo 'flea: those items are already gone' >&2; exit 2; }
    for path in "$@"; do [ -e "$path" ] && mv "$path" trash/; done
    mapfile -t kept < <(printf '%s\n' "$@" | grep -vxFf - held | grep .)
    ../pile "${kept[@]}"
    echo "$#" ;;
localsend-peers)
    sleep 0.8
    [ -e scanfail ] && { echo "flea: $(cat scanfail)" >&2; exit 2; }
    [ -e peers ] && cat peers ;;
localsend-send)
    [ -e refuse ] && { echo "flea: $(cat refuse)" >&2; exit 2; }
    printf '{"t":"sendstarted","n":%d}\n' "$(($# - 2))"
    for _ in $(seq 100); do
        [ -e stop ] && { echo '{"t":"sendcancelled"}'; echo 'flea: Send cancelled.' >&2; exit 2; }
        sleep 0.05
    done ;;
cancel) touch stop ;;
esac
exit 0
STUB
    chmod +x "$dir/pile" "$dir/reset" "$dir/bin/flea" || return 1
    "$dir/reset"
}

drive() {
    local dir=$1 part=$2
    env -u DISPLAY -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE \
        HOME="$dir/home" XDG_STATE_HOME="$dir/state" XDG_CACHE_HOME="$dir/cache" XDG_RUNTIME_DIR="$dir/runtime" \
        FLEA_SHELF_ACTIONS_DIR="$dir" FLEA_SHELF_ACTIONS_PART="$part" \
        QT_QPA_PLATFORM=offscreen QT_QPA_PLATFORMTHEME=generic QT_FORCE_STDERR_LOGGING=1 QT_SCALE_FACTOR=1 \
        timeout 45 qs -p "$dir/config" > "$dir/out.log" 2>&1
}

declare -A checks=([hoverTrash]=3 [stripTargets]=4 [stillRows]=5 [captureClicks]=2 [localSend]=6 [localSendRefused]=2 [exactAndMissing]=4 [refreshTarget]=6 [replacedFile]=3 [clearedCapture]=5 [helpCard]=6 [helpLong]=6 [mouseTarget]=8)
for part in "${!checks[@]}"; do
    prepare "$test_root/$part" || { echo "FAIL shelf-actions.sh: $part could not be prepared"; exit 1; }
    # Sample input: label: "Choose a row" becomes label: "[Choose a row one two three]".
    [ "$part" != helpLong ] || sed -i 's/label: "\([^"]*\)"/label: "[\1 one two three]"/' "$test_root/$part/config/shelf/Help.js" || exit 1
    # The window ends by its own kill, which the shell would report here.
    { drive "$test_root/$part" "$part"; } 2>/dev/null &
done
wait

verdict=0
for part in "${!checks[@]}"; do
    log=$test_root/$part/out.log
    # Sample input: "SHELFACT PASS and says one item moved".
    grep -ao 'SHELFACT \(PASS\|FAIL\).*' "$log"
    passed=$(grep -ac 'SHELFACT PASS' "$log")
    if [ "$passed" -ne "${checks[$part]}" ] || grep -aq 'SHELFACT FAIL' "$log" || ! grep -aq "SHELFACT DONE $part" "$log"; then
        printf 'FAIL shelf-actions.sh: %s passed %s of %s\n' "$part" "$passed" "${checks[$part]}"
        # Sample input: "  ERROR:   caused by @shell.qml[4:1]: module "QtTest" is not installed".
        grep -a 'caused by' "$log"
        verdict=1
    fi
    if grep -aE 'TypeError|ReferenceError|is not a type|Unable to assign|Failed to load' "$log"; then
        printf 'FAIL shelf-actions.sh: %s raised a QML error\n' "$part"
        verdict=1
    fi
done
[ "$verdict" -eq 0 ] && echo "PASS shelf-actions.sh"
exit "$verdict"
