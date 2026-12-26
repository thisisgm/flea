//@ pragma ShellId flea-shelf-actions-test
import QtQuick
import QtTest
import Quickshell
import Quickshell.Io
import qs.Commons
import "shelf" as Shelf
import "shelf-actions-mouse.js" as MouseCases

// tests/shelf-actions.sh harness: the real Panel, body, card and rows under synthetic hands, over a stub
// flea that logs every call. Only the popup host and the edge rail are stand-ins: both need a compositor.
ShellRoot {
    id: shell

    readonly property string root: Quickshell.env("FLEA_SHELF_ACTIONS_DIR")
    readonly property string dl: shell.root + "/now/dl/"

    function log(line) { console.log("SHELFACT " + line) }
    function check(name, got, want) {
        if (String(got) === String(want)) shell.log("PASS " + name)
        else shell.log("FAIL " + name + " got " + JSON.stringify(String(got)) + " want " + JSON.stringify(String(want)))
    }

    FloatingWindow {
        id: win
        implicitWidth: 420
        implicitHeight: 700
        color: "#303030"

        Shelf.Panel {
            id: panel
            anchors.fill: parent
            settings: ({ fleaCommand: shell.root + "/bin/flea" })
        }

        TestCase { id: hand; when: false; name: "hand" }
    }

    FileView { id: calls; path: shell.root + "/calls.log"; blockLoading: true; printErrors: false }
    Process { id: sh }

    // What the stub was asked since the mark, one call per line.
    property int seen: 0
    function said() {
        calls.reload()
        calls.waitForJob()
        return String(calls.text()).split("\n").filter(function (l) { return l.length > 0 })
    }
    // Sample input: "shelf trash --listed 66306:131:32768 /d/a" reads as "shelf trash /d/a"; a row sent without an identity keeps its "none".
    function since(verb) {
        return shell.said().slice(shell.seen).filter(function (l) { return l.indexOf("shelf " + verb + " ") === 0 || l === "shelf " + verb })
            .map(function (l) { return l.replace(" --listed", "").replace(/ \d+:\d+:\d+(?= )/g, "") })
    }
    function run(script) {
        sh.command = ["bash", "-c", "cd \"$1\" && " + script, "x", shell.root]
        sh.running = true
        while (sh.running) hand.wait(10)
    }

    function all(item, test, out) {
        if (test(item)) out.push(item)
        for (var i = 0; i < item.children.length; i++) shell.all(item.children[i], test, out)
        return out
    }
    function find(test) { return shell.all(panel, test, [])[0] || null }
    property var card: null
    property int redrawn: 0
    Connections { target: shell.card; function onRowsChanged() { shell.redrawn += 1 } }
    function rowOf(path) {
        return shell.find(function (i) { return i.card !== undefined && i.modelData !== undefined && i.modelData.path === path })
    }
    function button(within, tip) {
        return shell.all(within, function (i) { return i.tooltipText === tip && i.visible && i.enabled }, [])[0] || null
    }
    function drawn(text) {
        return shell.all(panel, function (i) { return i.text === text && i.visible && i.textFormat !== undefined }, []).length > 0
    }
    function until(test, ms) {
        for (var left = ms; left > 0; left -= 20) {
            if (test()) return true
            hand.wait(20)
        }
        return test()
    }
    function hover(path) {
        var row = shell.rowOf(path)
        hand.mouseMove(row, 60, row.height - 8)
        hand.wait(60)
        return row
    }
    function press(item) { hand.mouseClick(item, item.width / 2, item.height / 2) }
    function hoverPress(path, tip) { shell.press(shell.button(shell.hover(path), tip)) }
    // The strip is the last thing on the card, so its button is the last one with that name.
    function stripPress(tip) {
        shell.press(shell.all(shell.card, function (i) { return i.tooltipText === tip && i.visible }, []).slice(-1)[0])
    }

    // One card in one state: the stub starts from empty folders and the card is opened on them.
    function open(setup) {
        if (panel.opened) panel.close()
        hand.wait(60)
        shell.run("./reset && cd now && " + setup)
        panel.open()
        shell.card = shell.find(function (i) { return i.stripIndex !== undefined && i.rows !== undefined })
        shell.until(function () { return shell.card.rows.length > 0 }, 3000)
        hand.wait(900)
        shell.seen = shell.said().length
    }

    function hoverTrash() {
        shell.open("touch dl/dl1 dl/dl2 dl/dl3")
        var at = shell.button(shell.hover(shell.dl + "dl1"), "Move to Trash")
        var spot = at.mapToItem(win.contentItem, at.width / 2, at.height / 2)
        hand.mouseClick(win.contentItem, spot.x, spot.y)
        hand.wait(200)
        hand.mouseClick(win.contentItem, spot.x, spot.y)
        hand.wait(900)
        shell.check("a double-click on a hover Trash takes one file", shell.since("trash").join(";"), "shelf trash " + shell.dl + "dl1")
        shell.check("and says one item moved", panel.result, "Moved 1 item to the Trash")
        shell.hoverPress(shell.dl + "dl3", "Move to Trash")
        hand.wait(300)
        shell.check("and another row's Trash works once the rows settle", shell.since("trash").slice(-1)[0], "shelf trash " + shell.dl + "dl3")
    }

    function stripTargets() {
        shell.open("touch dl/dl1 dl/dl2 dl/dl3; ../pile \"$PWD/files/a\" \"$PWD/files/b\"")
        shell.card.cursorIndex = 3
        shell.stripPress("Reveal in Flea")
        hand.wait(200)
        shell.check("the strip reveals the cursor's row", shell.since("reveal").join(";"), "shelf reveal " + shell.dl + "dl2")
        shell.card.cursorIndex = 3
        shell.stripPress("Move to Trash")
        hand.wait(200)
        shell.stripPress("Move to Trash")
        hand.wait(900)
        shell.check("the strip trashes the cursor's row once and never the pile", shell.since("trash").join(";"), "shelf trash " + shell.dl + "dl2")

        shell.open("touch dl/both; ../pile \"$PWD/dl/both\"")
        shell.check("a download on the shelf is drawn twice", shell.card.rows.length, 2)
        shell.card.markRow(0)
        shell.stripPress("Move to Trash")
        hand.wait(400)
        shell.check("and is trashed as one path", shell.since("trash").join(";") + "|" + panel.error, "shelf trash " + shell.dl + "both|")
    }

    function stillRows() {
        shell.open("touch dl/dl1 dl/dl2 captures/shot.png; ../pile \"$PWD/files/a\"")
        shell.rowOf(shell.dl + "dl1").objectName = "held"
        shell.redrawn = 0
        hand.wait(2400)
        var now = shell.rowOf(shell.dl + "dl1")
        shell.check("an unchanged listing keeps its rows through two reads",
                    (shell.since("downloads").length >= 2) + "|" + now.objectName + "|" + shell.redrawn, "true|held|0")
        var built = function () { return shell.all(shell.card, function (i) { return i.tooltipText === "Open" }, []).length }
        hand.mouseMove(win.contentItem, 1, win.height - 2)
        hand.wait(60)
        var name = shell.all(now, function (i) { return i.text === "dl1" && i.elide !== undefined }, [])[0]
        shell.check("a row at rest builds no hover buttons", built(), 0)
        shell.check("and leaves its name most of the card", name.width > shell.card.width * 0.6, true)
        shell.hover(shell.dl + "dl1")
        shell.check("and the row under the pointer builds its own", built(), 1)
        var spots = shell.all(now, function (i) { return i.tooltipText !== undefined && i.iconSize !== undefined && i.visible && i.enabled }, [])
        var small = spots.filter(function (i) { return i.width < 24 || i.height < 24 }).length
        shell.check("its name keeps half the card beside buttons no smaller than 24 px",
                    (name.width > shell.card.width * 0.5) + "|" + spots.length + "|" + small, "true|5|0")
    }

    // What the shortcuts card draws: words that do not fit, pairs of keys apart, and labels off their column.
    function shortcuts() {
        var body = shell.find(function (i) { return i.pageCard !== undefined && i.pageMenu !== undefined })
        var texts = shell.all(panel, function (i) { return i.textFormat !== undefined && i.visible && i.text !== "" }, [])
        var cut = texts.filter(function (i) {
            return i.truncated || i.paintedWidth > i.width + 1 || i.paintedHeight > i.height + 1
                || i.mapToItem(body, i.width, 0).x > body.width + 1
        })
        var caps = shell.all(panel, function (i) { return i.modelData !== undefined && i.modelData.keys !== undefined && i.spacing !== undefined }, [])
        var gaps = {}, lines = {}
        caps.forEach(function (i) {
            lines["key" + Math.round(i.mapToItem(panel, 0, 0).x)] = true
            if (i.modelData.keys.length === 2) gaps[Math.round(i.children[1].x - i.children[0].x - i.children[0].width)] = true
        })
        texts.filter(function (i) { return i.modelData !== undefined && i.modelData.label !== undefined }).forEach(function (i) {
            lines["label" + Math.round(i.mapToItem(panel, 0, 0).x)] = true
        })
        return { cut: cut.map(function (i) { return i.text }).join(","), rows: caps.length, gaps: Object.keys(gaps), lines: Object.keys(lines).length }
    }

    function helpCard() {
        shell.open("touch dl/dl1")
        panel.help = true
        var sizes = [12, 14, 20]
        for (var i = 0; i < sizes.length; i++) {
            Style.fontBaseSize = sizes[i]
            hand.wait(200)
            var seen = shell.shortcuts()
            shell.check("text size " + sizes[i] + " cuts no shortcut and keeps one key and one label column",
                        seen.cut + "|" + seen.rows + "|" + seen.lines, "|12|2")
            shell.check("text size " + sizes[i] + " keeps a pair of keys together",
                        seen.gaps.length + "|" + (Number(seen.gaps[0]) <= Style.space(4)), "1|true")
        }
    }

    // The same card with every label half as long again, the length a translation reaches.
    function helpLong() { shell.helpCard() }

    function captureClicks() {
        var shot = shell.root + "/now/captures/shot.png"
        shell.open("touch captures/shot.png")
        var row = shell.rowOf(shot)
        hand.mouseDoubleClickSequence(row, 60, row.height - 8)
        hand.wait(900)
        shell.check("a double-click on a capture opens it and adds nothing",
                    shell.since("add").length + "|" + shell.since("open").join(";"), "0|shelf open " + shot)
        shell.open("touch captures/shot.png")
        row = shell.rowOf(shot)
        hand.mouseClick(row, 60, row.height - 8)
        hand.wait(900)
        shell.check("and one click still adds it", shell.since("add").join(";"), "shelf add " + shot)
    }

    // The keyboard's own way to the strip's Trash: Tab, then the arrows.
    function tabToTrash() {
        hand.keyClick(Qt.Key_Tab)
        hand.keyClick(Qt.Key_Left)
        return shell.card.stripIndex >= 0 ? shell.card.actions[shell.card.stripIndex].id : ""
    }
    function cursorPath() {
        var row = shell.card.rows[shell.card.cursorIndex]
        return row ? row.path : "none"
    }

    function refreshTarget() {
        shell.open("touch dl/dl1 dl/dl2")
        shell.card.cursorIndex = 0
        var at = shell.tabToTrash()
        shell.run("touch now/dl/a0")
        shell.until(function () { return shell.card.rows.length === 3 }, 3000)
        shell.check("a newer download leaves the strip on the file it was opened for",
                    at + "|" + shell.card.rows[0].path + "|" + shell.cursorPath(), "trash|" + shell.dl + "a0|" + shell.dl + "dl1")
        hand.wait(600)
        hand.keyClick(Qt.Key_Return)
        hand.wait(400)
        shell.check("and Enter trashes that file", shell.since("trash").join(";"), "shelf trash " + shell.dl + "dl1")

        // The pointer rests on the row the whole time, so the rows slide under it, and x on another row is not a new target.
        shell.open("touch dl/dl1 dl/dl2; ../pile \"$PWD/files/a\" \"$PWD/files/b\"")
        shell.hover(shell.dl + "dl1")
        shell.tabToTrash()
        shell.card.removeRequested(0)
        shell.run("touch now/dl/a0")
        shell.until(function () { return shell.card.rows.length === 4 }, 3000)
        hand.wait(600)
        hand.keyClick(Qt.Key_Return)
        hand.wait(400)
        shell.check("a pointer resting on the list does not take the target, nor does a row taken off it",
                    shell.since("trash").join(";"), "shelf trash " + shell.dl + "dl1")

        shell.open("touch dl/dl1 dl/dl2 dl/dl3; ../pile \"$PWD/files/a\"")
        hand.mouseMove(win.contentItem, 1, win.height - 2)
        shell.card.cursorIndex = 2
        shell.tabToTrash()
        shell.run("mv now/dl/dl2 now/trash/")
        shell.until(function () { return shell.card.rows.length === 3 }, 3000)
        shell.check("a file that is gone takes the strip's focus and the cursor with it",
                    shell.card.stripIndex + "|" + shell.cursorPath(), "-1|none")
        hand.wait(600)
        hand.keyClick(Qt.Key_Return)
        hand.wait(400)
        shell.check("and Enter then touches no other file", shell.since("trash").length + "|" + shell.since("open").length, "0|0")

        shell.open("touch dl/dl1 dl/dl2 dl/dl3")
        shell.card.markRow(1)
        shell.card.cursorIndex = 0
        shell.tabToTrash()
        shell.run("mv now/dl/dl2 now/trash/")
        shell.until(function () { return shell.card.rows.length === 2 }, 3000)
        hand.wait(600)
        hand.keyClick(Qt.Key_Return)
        hand.wait(400)
        shell.check("nor does a marked file that is gone hand Trash to the cursor's row", shell.since("trash").length, 0)
    }

    function replacedFile() {
        shell.open("../pile \"$PWD/files/a\"")
        shell.run("cd now/files && echo new > other && mv other a")
        // A window that has seen no pointer hovers its first row, and that row's tooltip covers the strip.
        hand.mouseMove(win.contentItem, 1, win.height - 2)
        shell.card.cursorIndex = 0
        shell.stripPress("Move to Trash")
        hand.wait(400)
        shell.check("a file replaced after its row was listed is refused",
                    panel.error + "|" + shell.card.rows.length, "changed since the shelf listed it|1")
        shell.run("[ -s now/files/a ] && ./pile \"$PWD/now/files/a\" \"$PWD/now/files/b\"")
        shell.until(function () { return shell.card.rows.length === 2 }, 3000)
        shell.check("and the replacement stays where it is", shell.card.rows.length, 2)
        hand.wait(600)
        shell.card.cursorIndex = 0
        shell.stripPress("Move to Trash")
        hand.wait(400)
        shell.check("the refusal reads the rows again, so a second press means the new file",
                    panel.result + "|" + shell.since("trash").length, "Moved 1 item to the Trash|2")
    }

    function clearedCapture() {
        var shot = shell.root + "/now/captures/shot.png"
        var ways = [
            ["Shift+X", function () { hand.keyClick(Qt.Key_X, Qt.ShiftModifier) }, 1],
            ["a pile from the menu", function () { shell.card.menuRequested(); hand.wait(100); hand.keyClick(Qt.Key_1) }, 2],
            ["the bar mark's restore", function () { shell.find(function (i) { return i.iconComponent !== undefined }).pressed(Qt.RightButton) }, 2],
            ["z", function () { hand.keyClick(Qt.Key_Z) }, 2]
        ]
        ways.forEach(function (way) {
            shell.open("touch captures/shot.png; ../pile \"$PWD/files/a\"")
            var row = shell.rowOf(shot)
            hand.mouseClick(row, 60, row.height - 8)
            way[1]()
            hand.wait(1000)
            shell.check(way[0] + " drops a click still waiting to add its capture",
                        shell.since("add").length + "|" + shell.card.rows.length, "0|" + way[2])
        })
        shell.open("touch captures/shot.png")
        var row = shell.rowOf(shot)
        hand.mouseClick(row, 60, row.height - 8)
        panel.close()
        hand.wait(900)
        shell.check("while closing the card keeps it", shell.since("add").join(";"), "shelf add " + shot)
    }

    function localSend() {
        var files = shell.root + "/now/files/"
        shell.open("touch dl/dl1; ../pile \"$PWD/files/a\" \"$PWD/files/b\"; printf '192.0.2.7\\tTwin\\n192.0.2.8\\tTwin\\n' > peers")
        shell.hoverPress(shell.dl + "dl1", "Send via LocalSend")
        hand.wait(200)
        shell.check("a scan still out does not say nobody is there",
                    shell.drawn("No LocalSend devices found") + "|" + shell.drawn("Looking for LocalSend devices"), "false|true")
        hand.keyClick(Qt.Key_Escape)
        hand.wait(100)
        var left = panel.pendingPaths.length
        shell.stripPress("Send via LocalSend")
        hand.wait(100)
        shell.check("a dismissed flyout takes its row with it", left + "|" + shell.drawn("Send 2 items via LocalSend"), "0|true")
        shell.until(function () { return panel.flyoutRows.length > 0 }, 3000)
        shell.check("two devices with one name are two rows",
                    shell.drawn("Twin (192.0.2.7)") + "|" + shell.drawn("Twin (192.0.2.8)"), "true|true")
        hand.keyClick(Qt.Key_2)
        hand.wait(400)
        shell.check("the send names the address that was picked", shell.since("localsend-send").join(";"),
                    "shelf localsend-send 192.0.2.8 Twin " + files + "a " + files + "b")
        shell.check("the card shows the send running", shell.card.run.running + "|" + shell.drawn("Sending 2 items to Twin (192.0.2.8)"), "true|true")
        hand.keyClick(Qt.Key_Escape)
        shell.until(function () { return !shell.card.run.running && panel.result !== "" }, 3000)
        shell.check("esc cancels the send and keeps the card", shell.since("cancel").length + "|" + panel.opened + "|" + panel.result, "1|true|Cancelled")
    }

    function localSendRefused() {
        var refusal = "dir is a folder, and LocalSend sends only files."
        shell.open("touch dl/dl1; printf '192.0.2.7\\tTwin\\n' > peers; echo '" + refusal + "' > refuse")
        shell.hoverPress(shell.dl + "dl1", "Send via LocalSend")
        shell.until(function () { return panel.flyoutRows.length > 0 }, 3000)
        hand.keyClick(Qt.Key_1)
        hand.wait(400)
        shell.check("a refused send says why, as an error", panel.error + "|" + panel.result, refusal + "|")

        var held = "LocalSend is already running. Close it, then try again."
        shell.open("touch dl/dl1; echo '" + held + "' > scanfail")
        shell.hoverPress(shell.dl + "dl1", "Send via LocalSend")
        shell.until(function () { return shell.drawn(held) }, 2500)
        shell.check("a scan that could not run says why", shell.drawn(held), true)
    }

    function exactAndMissing() {
        shell.open("touch dl/dl1 exact")
        var row = shell.card.rows[shell.card.rows.length - 1]
        shell.check("a name that is not UTF-8 is read without its exact tail", row.name, "col\ufffd")
        shell.hoverPress(row.path, "Move to Trash")
        hand.wait(300)
        shell.check("and reaches flea as its own bytes", shell.since("trash").join(";"), "shelf trash file://" + shell.dl + "%63%6f%6c%ff")

        shell.open("touch dl/dl1 dl/dl2")
        panel.settings = { fleaCommand: "/no/such/flea" }
        for (var i = 1; i < 3; i++) {
            panel.error = ""
            shell.hoverPress(shell.dl + "dl" + i, "Move to Trash")
            hand.wait(700)
            shell.check("a flea that cannot start fails the action and frees it, press " + i, panel.error, "The items could not be moved to the Trash.")
        }
    }

    function mouseTarget() { MouseCases.run(shell, panel, win, hand) }
    Timer {
        interval: 600
        running: true
        onTriggered: {
            var part = Quickshell.env("FLEA_SHELF_ACTIONS_PART")
            try { shell[part]() } catch (e) { shell.log("FAIL " + part + " threw " + e + " " + e.stack) }
            shell.log("DONE " + part)
            Quickshell.execDetached(["kill", String(Quickshell.processId)])
        }
    }
}
