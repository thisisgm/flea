//@ pragma ShellId flea-grid-tag-scroll-test

import QtQuick
import Quickshell
import "flea" as Flea
import "flea/js/GridGeometry.js" as GridGeometry

// tests/grid-tag-scroll.sh harness: a first tag in a scrolled folder grows the tiles, and the laid-out views keep their top row and its offset.
ShellRoot {
    id: shell

    readonly property int rowsDown: 100
    readonly property int into: 10
    readonly property var densities: ["tight", "compact", "normal", "comfortable"]
    property int at: 0
    property int step: 0
    property var before: []
    property var plainRows: []
    property var taggedRows: []

    function log(line) { console.log("GRIDTAG " + line) }
    function check(name, ok, detail) { shell.log((ok ? "PASS " : "FAIL ") + name + (ok ? "" : ": " + detail)) }

    // The first tile a laid-out view shows and how far past its top the view starts.
    function top(view) {
        var index = view.indexAt(view.leftMargin + 1, view.contentY)
        var tile = view.itemAtIndex(index)
        return tile ? index + " +" + Math.round(view.contentY - tile.y) : "none at " + view.contentY
    }

    QtObject {
        id: worker
        property int asked: -1
        property var thumbs: []
        function window(start, count) { worker.asked = start }
        function thumbcancel(drop) {}
        function thumb(ask, cacheOnly) { worker.thumbs = ask }
    }
    QtObject {
        id: chooser
        property int total: 12000
        property int held: 0
        property var rows: []
        property int cursorIndex: 0
        property var marks: ({})
        property bool marksAllowed: false
        property bool folderMode: false
        property bool recent: false
        property bool backendUnavailable: false
        property bool storageKnown: true
        property string storageClass: "local"
        property string path: "/d"
        property int pendingListings: 0
        property int windowSize: 128
        readonly property real windowLead: 0.25
        readonly property int coalesceMs: 16
        property var thumbState: ({ file: {}, order: [] })
        function rowFor(index) { return chooser.rows[index - chooser.held] || null }
    }

    FloatingWindow {
        implicitWidth: 908
        implicitHeight: 560
        Flea.PickerGrid { id: picker; anchors.fill: parent; picker: chooser; backend: worker }
        // The main grid's own view settings where they differ from the chooser's.
        GridView {
            id: main
            property bool tagged: false
            anchors.fill: parent
            model: 12000
            boundsBehavior: Flickable.StopAtBounds
            highlightFollowsCurrentItem: false
            reuseItems: true
            cacheBuffer: main.cellHeight * GridGeometry.cacheRows
            leftMargin: picker.leftMargin
            topMargin: picker.topMargin
            bottomMargin: picker.topMargin
            cellWidth: picker.cellWidth
            cellHeight: Flea.Theme.grid.tileHeight(main.tagged)
            delegate: Item { width: main.cellWidth; height: main.cellHeight }
        }
    }

    Timer {
        interval: 60
        running: true
        repeat: true
        onTriggered: {
            var density = shell.densities[shell.at]
            if (shell.step === 0) {
                if (shell.plainRows.length === 0) {
                    for (var i = 0; i < 900; i++) shell.plainRows.push({ n: "file-" + i + ".txt", d: false, s: 0, m: 0, p: 420, i: "" })
                    shell.taggedRows = shell.plainRows.slice()
                    shell.taggedRows[0] = Object.assign({ tg: ["Red"] }, shell.plainRows[0])
                }
                Flea.ViewState.state = Object.assign({}, Flea.ViewState.state, { density: density })
                chooser.held = 0
                chooser.rows = []
                chooser.rows = shell.plainRows
                GridGeometry.setTagged(main, false)
            } else if (shell.step === 1) {
                picker.contentY = picker.originY + shell.rowsDown * picker.cellHeight + shell.into
                main.contentY = main.originY + shell.rowsDown * main.cellHeight + shell.into
            } else if (shell.step === 2) {
                shell.before = [picker.cellHeight, shell.top(picker), shell.top(main)]
                chooser.rows = shell.taggedRows
                GridGeometry.setTagged(main, true)
            } else if (shell.step === 3) {
                var want = shell.rowsDown * picker.columns + " +" + shell.into
                var grew = picker.cellHeight - shell.before[0]
                shell.check(density + " tiles take their mark's room", shell.at < 2 ? grew > 0 : grew >= 0, grew)
                shell.check(density + " chooser keeps its top row", shell.before[1] === want && shell.top(picker) === want, shell.before[1] + " then " + shell.top(picker))
                shell.check(density + " main grid keeps its top row", shell.before[2] === want && shell.top(main) === want, shell.before[2] + " then " + shell.top(main))
                // With the held rows far below, the window asked for leads the first tile shown by a quarter.
                chooser.held = 5000
                worker.asked = -1
                picker.requestIfDrifted()
                var first = picker.indexAt(picker.leftMargin + 1, picker.contentY) - chooser.windowSize * chooser.windowLead
                shell.check(density + " chooser asks for the rows it shows", worker.asked === first, worker.asked + " want " + first)
            }
            shell.step++
            if (shell.step < 4) return
            shell.step = 0
            shell.at++
            if (shell.at < shell.densities.length) return
            running = false
            shell.log("DONE")
            Quickshell.execDetached(["kill", String(Quickshell.processId)])
        }
    }
}
