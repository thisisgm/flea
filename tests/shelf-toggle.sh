#!/usr/bin/env bash
# Proves shelf summon coordination across monitors: pure JS suite under qml6 and real FileView + Panel under offscreen qs.
set -u
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1

if ! command -v qml6 >/dev/null; then
    echo "FAIL shelf-toggle.sh: qml6 is not installed"
    exit 1
fi
if ! command -v qs >/dev/null; then
    echo "FAIL shelf-toggle.sh: qs is not installed"
    exit 1
fi

test_root=$(mktemp -d "$FIXTURE_ROOT/flea-shelf-toggle-XXXXXX") || exit 1
case $test_root in
    /*/*) ;;
    *) echo "FAIL shelf-toggle.sh: mktemp returned a relative or empty path"; exit 1 ;;
esac
sandbox_require "$test_root" || exit 1
: > "$test_root/$SANDBOX_MARKER" || exit 1
cleanup() { sandbox_remove "$test_root"; }
trap cleanup EXIT

verdict=0

# Part 1: pure JS shelf model and summon coordinator suite under qml6.
cat > "$test_root/js-harness.qml" <<QML || exit 1
import QtQuick
import "${PWD}/tests/js/shelfmodel.js" as Suite

QtObject {
    Component.onCompleted: {
        var passed = 0
        var failed = 0
        Suite.run(function (name, got, want) {
            if (String(got) === String(want)) {
                passed += 1
            } else {
                failed += 1
                console.log("FAIL " + name + " got " + JSON.stringify(String(got)) + " want " + JSON.stringify(String(want)))
            }
        })
        console.log("SHELFJS " + passed + " checks, " + failed + " failed")
        Qt.quit()
    }
}
QML

js_out=$(env -u DISPLAY -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE \
    QT_QPA_PLATFORM=offscreen QT_QPA_PLATFORMTHEME=generic QT_FORCE_STDERR_LOGGING=1 \
    timeout 30 qml6 "$test_root/js-harness.qml" 2>&1)
js_rc=$?
if [ "$js_rc" -ne 0 ] || ! printf '%s\n' "$js_out" | grep -qE 'SHELFJS [1-9][0-9]* checks, 0 failed$'; then
    printf 'FAIL shelf-toggle.sh: pure JS shelf suite failed (exit=%s)\n%s\n' "$js_rc" "$js_out"
    verdict=1
else
    printf '%s\n' "$js_out" | grep -oE 'SHELFJS [0-9]+ checks, [0-9]+ failed'
fi

# Part 2: real offscreen multi-monitor Panel + ShelfService + FileView suite under qs.
prepare_qs() {
    local dir=$1 mode=$2
    mkdir -p "$dir/config/shelf" "$dir/config/Ui" "$dir/config/Commons" "$dir/bin" \
        "$dir/home" "$dir/cache" "$dir/runtime" "$dir/state/flea" || return 1
    if [ "$mode" != nodir ]; then
        mkdir -p "$dir/state/omarchy/flea-shelf" || return 1
    fi
    chmod 700 "$dir/runtime" || return 1
    cp shelf/*.qml shelf/*.js "$dir/config/shelf/" || return 1
    cp tests/shelf-toggle.qml "$dir/config/shell.qml" || return 1
    cp tests/shelf-toggle-confirm.qml "$dir/config/ShelfConfirmTest.qml" || return 1
    cat > "$dir/config/Commons/qmldir" <<'QML' || return 1
singleton Border 1.0 Border.qml
singleton Color 1.0 Color.qml
singleton Style 1.0 Style.qml
singleton Util 1.0 Util.qml
QML
    cat > "$dir/config/Commons/Border.qml" <<'QML' || return 1
pragma Singleton
import QtQuick
QtObject {
  function none() { return null }
}
QML
    cat > "$dir/config/Commons/Util.qml" <<'QML' || return 1
pragma Singleton
import QtQuick
QtObject {
  function alpha(c, a) { return Qt.rgba(c.r, c.g, c.b, a) }
}
QML
    cat > "$dir/config/Commons/Color.qml" <<'QML' || return 1
pragma Singleton
import QtQuick
QtObject {
  readonly property color accent: "#89b4fa"
  readonly property color urgent: "#f38ba8"
  readonly property QtObject popups: QtObject {
    readonly property color text: "#cdd6f4"
    readonly property color background: "#1e1e2e"
  }
}
QML
    cat > "$dir/config/Commons/Style.qml" <<'QML' || return 1
pragma Singleton
import QtQuick
QtObject {
  readonly property real cornerRadius: 4
  readonly property color hoverFill: "#20ffffff"
  readonly property real selectedFillAlpha: 0.2
  readonly property QtObject font: QtObject {
    readonly property string family: "monospace"
    readonly property int body: 14
    readonly property int bodySmall: 13
    readonly property int caption: 12
    readonly property int icon: 16
  }
  readonly property QtObject spacing: QtObject {
    readonly property int hairline: 1
    readonly property int sm: 4
    readonly property int rowGap: 4
    readonly property int rowPaddingX: 8
    readonly property int controlGap: 6
  }
  function space(n) { return n }
  function hoverFillFor(a, b) { return "#20ffffff" }
  function selectionFillFor(a, b) { return "#30ffffff" }
}
QML
    cat > "$dir/config/Ui/PopupHost.js" <<'JS' || return 1
.pragma library
var active = null
function open(panel) {
  if (active && active !== panel) {
    active.opened = false
  }
  active = panel
  panel.opened = true
}
function close(panel) {
  if (active === panel) {
    active = null
  }
  panel.opened = false
}
JS
    cat > "$dir/config/Ui/Panel.qml" <<'QML' || return 1
import QtQuick
import "PopupHost.js" as Host
Item {
  id: p
  property string moduleName: ""
  property bool opened: false
  property var bar: null
  property var settings: ({})
  property color barForeground: "#cdd6f4"
  property int openCalls: 0
  property int closeCalls: 0
  function open() { openCalls += 1; Host.open(p) }
  function close() { closeCalls += 1; Host.close(p) }
  function toggle() { opened ? close() : open() }
}
QML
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
}
QML
    cat > "$dir/config/Ui/BarIconButton.qml" <<'QML' || return 1
import QtQuick
Item {
  property var bar
  property string tooltipText: ""
  property Component iconComponent
  signal pressed(int buttonCode)
  implicitWidth: 28
  implicitHeight: 28
}
QML
    cat > "$dir/config/Ui/PanelToolTip.qml" <<'QML' || return 1
import QtQuick
Item { property string text: ""; property string fontFamily: "monospace"; visible: false }
QML
    cat > "$dir/config/Ui/PanelSectionHeader.qml" <<'QML' || return 1
import QtQuick
Item { property string text: ""; property color foreground: "#cdd6f4"; property string fontFamily: "monospace" }
QML
    cat > "$dir/config/Ui/PanelSeparator.qml" <<'QML' || return 1
import QtQuick
Item { property color foreground: "#cdd6f4" }
QML
    cat > "$dir/config/Ui/Button.qml" <<'QML' || return 1
import QtQuick
Item {
  property string text: ""
  property bool bordered: false
  property color foreground: "#cdd6f4"
  property string fontFamily: "monospace"
  signal clicked()
  implicitWidth: 64
  implicitHeight: 24
}
QML
    cat > "$dir/config/Ui/BorderSurface.qml" <<'QML' || return 1
import QtQuick
Rectangle { property var borderSpec: null }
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
    cat > "$dir/bin/flea" <<'STUB' || return 1
#!/bin/bash
exit 0
STUB
    chmod +x "$dir/bin/flea" || return 1
    printf '%s\n' '{"shelf":{"enabled":true,"bar":true,"recent":0,"downloads":false}}' > "$dir/state/flea/ui.json" || return 1
    if [ "$mode" = primed ]; then
        printf '%s\n' '{"summon":7}' > "$dir/state/omarchy/flea-shelf/summon.json" || return 1
    fi
}

run_qs_case() {
    local mode=$1 expected=$2 dir=$test_root/$1 out rc passed failed done_n warnings
    prepare_qs "$dir" "$mode" || { echo "FAIL shelf-toggle.sh: could not prepare $mode"; verdict=1; return; }
    out=$(env -u DISPLAY -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE \
        HOME="$dir/home" XDG_STATE_HOME="$dir/state" XDG_CACHE_HOME="$dir/cache" XDG_RUNTIME_DIR="$dir/runtime" \
        FLEA_SHELF_TOGGLE_DIR="$dir" FLEA_SHELF_TOGGLE_MODE="$mode" \
        QT_QPA_PLATFORM=offscreen QT_QPA_PLATFORMTHEME=generic QT_FORCE_STDERR_LOGGING=1 \
        timeout 30 qs -p "$dir/config" 2>&1)
    rc=$?
    passed=$(printf '%s\n' "$out" | grep -c 'SHELFTOGGLE PASS')
    failed=$(printf '%s\n' "$out" | grep -c 'SHELFTOGGLE FAIL')
    done_n=$(printf '%s\n' "$out" | grep -c "SHELFTOGGLE DONE $mode")
    printf '%s\n' "$out" | grep -o 'SHELFTOGGLE \(PASS\|FAIL\).*'
    if [ "$rc" -ne 143 ] || [ "$done_n" -ne 1 ] || [ "$passed" -ne "$expected" ] || [ "$failed" -ne 0 ]; then
        printf 'FAIL shelf-toggle.sh: %s qs_exit=%s passes=%s/%s fails=%s done=%s\n' \
            "$mode" "$rc" "$passed" "$expected" "$failed" "$done_n"
        printf '%s\n' "$out" | grep -aE 'caused by|TypeError|ReferenceError|WARN|ERROR|SHELFTOGGLE'
        verdict=1
    fi
    warnings=$(printf '%s\n' "$out" | grep -aE 'TypeError|ReferenceError|is not a type|Unable to assign|Failed to load|WARN|ERROR' \
        | grep -vF 'This plugin does not support setting window masks' || true)
    if [ -n "$warnings" ]; then
        printf 'FAIL shelf-toggle.sh: %s logged unexpected QML warnings\n%s\n' "$mode" "$warnings"
        verdict=1
    fi
}

run_qs_case fresh 21
run_qs_case primed 13
run_qs_case nodir 3
run_qs_case confirm 9

[ "$verdict" -eq 0 ] && echo "PASS shelf-toggle.sh"
exit "$verdict"
