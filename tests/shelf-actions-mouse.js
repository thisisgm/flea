.pragma library

// Mouse interaction paths for row 0 and the bottom action strip when the card reopens with existing rows.
function run(shell, panel, win, hand) {
  var cap = shell.root + "/now/captures/"
  var files = shell.root + "/now/files/"

  function park() {
    hand.mouseMove(win.contentItem, 1, win.height - 2)
    hand.wait(60)
  }

  function stripTrash() {
    return shell.all(shell.card, function (i) { return i.tooltipText === "Move to Trash" && i.visible }, []).slice(-1)[0] || null
  }

  function setRecent(n) {
    shell.run("printf '%s\\n' '{\"shelf\":{\"enabled\":true,\"downloads\":true,\"recent\":" + n + "}}' > state/flea/ui.json")
    hand.wait(120)
  }

  // Open once so rows load, park pointer off the card, then reopen so cursorIndex=0 starts with resting=true.
  function reopen(recent, setup) {
    setRecent(recent)
    shell.open(setup)
    park()
    panel.close()
    hand.wait(60)
    panel.open()
    shell.until(function () { return shell.card.rows.length > 0 }, 3000)
    hand.wait(120)
    shell.seen = shell.said().length
  }

  // Control: an untouched freshly opened card still stays on row 0 when a newer capture lands.
  reopen(1, "touch captures/shot1.png")
  shell.run("touch now/captures/shot2.png")
  shell.until(function () { return shell.card.rows.length === 1 && shell.card.rows[0].path === cap + "shot2.png" }, 3000)
  shell.check("an untouched freshly opened card stays on row 0 when a newer capture arrives",
              shell.card.cursorIndex + "|" + shell.cursorPath() + "|" + shell.card.resting,
              "0|" + cap + "shot2.png|true")

  // Case 1: Show=1, hover row 0, move to strip Trash, newer capture lands -> strip disarms, newer capture not trashed.
  reopen(1, "touch captures/shot1.png")
  shell.hover(cap + "shot1.png")
  var hoverCleared = !shell.card.resting
  var btn = stripTrash()
  var spot = btn.mapToItem(win.contentItem, btn.width / 2, btn.height / 2)
  hand.mouseMove(win.contentItem, spot.x, spot.y)
  hand.wait(60)
  shell.run("touch now/captures/shot2.png")
  shell.until(function () { return shell.card.rows.length === 1 && shell.card.rows[0].path === cap + "shot2.png" }, 3000)
  hand.wait(600)
  hand.mouseClick(win.contentItem, spot.x, spot.y)
  hand.wait(400)
  shell.check("hovering row 0 then moving to strip Trash disarms when a newer Show=1 capture replaces it",
              hoverCleared + "|" + shell.card.cursorIndex + "|" + shell.card.stripShown + "|" + shell.since("trash").length,
              "true|-1|false|0")

  // Case 2a: click row 0 (top pin), move to strip Trash, file added above -> cursor follows clicked pin, trashes pin.
  reopen(5, "../pile \"pin:$PWD/files/a\"")
  shell.card.clearMarks(0)
  var clickCleared = !shell.card.resting
  var row0 = shell.rowOf(files + "a")
  hand.mouseClick(row0, 60, row0.height - 8)
  hand.wait(60)
  btn = stripTrash()
  spot = btn.mapToItem(win.contentItem, btn.width / 2, btn.height / 2)
  hand.mouseMove(win.contentItem, spot.x, spot.y)
  hand.wait(60)
  shell.run("./pile \"$PWD/now/files/b\" \"pin:$PWD/now/files/a\"")
  shell.until(function () { return shell.card.rows.length === 2 }, 3000)
  hand.wait(600)
  var followed = shell.card.cursorIndex + "|" + shell.cursorPath()
  shell.stripPress("Move to Trash")
  hand.wait(400)
  shell.check("clicking row 0 pin follows that file when another arrives above it",
              clickCleared + "|" + followed + "|" + shell.since("trash").join(";"),
              "true|1|" + files + "a|shelf trash " + files + "a")

  // Case 2b: click row 0 (top pin), swapped for another pin -> strip disarms, replacement not trashed.
  reopen(5, "../pile \"pin:$PWD/files/a\"")
  row0 = shell.rowOf(files + "a")
  hand.mouseClick(row0, 60, row0.height - 8)
  hand.wait(60)
  btn = stripTrash()
  spot = btn.mapToItem(win.contentItem, btn.width / 2, btn.height / 2)
  hand.mouseMove(win.contentItem, spot.x, spot.y)
  hand.wait(60)
  shell.run("./pile \"pin:$PWD/now/files/b\"")
  shell.until(function () { return shell.card.rows.length === 1 && shell.card.rows[0].path === files + "b" }, 3000)
  hand.wait(600)
  hand.mouseClick(win.contentItem, spot.x, spot.y)
  hand.wait(400)
  shell.check("clicking row 0 pin disarms the strip when that pin is swapped out",
              shell.card.cursorIndex + "|" + shell.card.stripShown + "|" + shell.since("trash").length,
              "-1|false|0")

  // Case 3a: open card, move straight to strip without touching row 0, newer Show=1 capture lands -> disarmed.
  reopen(1, "touch captures/shot1.png")
  btn = stripTrash()
  spot = btn.mapToItem(win.contentItem, btn.width / 2, btn.height / 2)
  hand.mouseMove(win.contentItem, spot.x, spot.y)
  hand.wait(60)
  shell.run("touch now/captures/shot2.png")
  shell.until(function () { return shell.card.rows.length === 1 && shell.card.rows[0].path === cap + "shot2.png" }, 3000)
  hand.wait(600)
  hand.mouseClick(win.contentItem, spot.x, spot.y)
  hand.wait(400)
  shell.check("moving straight to the strip without touching row 0 disarms when a newer capture replaces row 0",
              shell.card.cursorIndex + "|" + shell.card.stripShown + "|" + shell.since("trash").length,
              "-1|false|0")

  // Case 3b: open card on top pin, move straight to strip without touching row 0, file added -> follows pin.
  reopen(5, "../pile \"pin:$PWD/files/a\"")
  btn = stripTrash()
  spot = btn.mapToItem(win.contentItem, btn.width / 2, btn.height / 2)
  hand.mouseMove(win.contentItem, spot.x, spot.y)
  hand.wait(60)
  shell.run("./pile \"$PWD/now/files/b\" \"pin:$PWD/now/files/a\"")
  shell.until(function () { return shell.card.rows.length === 2 }, 3000)
  hand.wait(600)
  followed = shell.card.cursorIndex + "|" + shell.cursorPath()
  shell.stripPress("Move to Trash")
  hand.wait(400)
  shell.check("moving straight to the strip without touching row 0 keeps the original pin when a file is added",
              followed + "|" + shell.since("trash").join(";"),
              "1|" + files + "a|shelf trash " + files + "a")

  // Case 4: empty pile + captures off; close clears Downloads, reopen loads them async -> row 0 gets cursor and Tab works.
  shell.run("printf '%s\\n' '{\"shelf\":{\"enabled\":true,\"screenshots\":false,\"recordings\":false,\"downloads\":true,\"recent\":5}}' > state/flea/ui.json")
  hand.wait(120)
  shell.open("touch dl/late.pdf")
  park()
  panel.close()
  hand.wait(60)
  panel.open()
  var onOpen = shell.card.cursorIndex + "|" + shell.card.resting
  shell.until(function () { return shell.card.rows.length === 1 && shell.card.rows[0].path === shell.dl + "late.pdf" }, 3000)
  hand.wait(120)
  var landed = shell.card.cursorIndex + "|" + shell.cursorPath()
  hand.keyClick(Qt.Key_Tab)
  hand.wait(60)
  shell.check("async Downloads arriving into a freshly opened empty card take row 0 cursor and accept Tab",
              onOpen + "|" + landed + "|" + shell.card.stripIndex,
              "-1|true|0|" + shell.dl + "late.pdf|0")

  // Case 5: marked Download with Show=1 opens LocalSend from strip; newer download arrives before picking peer -> sends only marked Download, never whole pile.
  setRecent(1)
  shell.open("../pile \"$PWD/files/secret\"; touch dl/dl1; printf '192.0.2.7\\tPeer\\n' > peers")
  var dl1 = shell.dl + "dl1"
  shell.card.markRow(shell.card.rows.findIndex(function (r) { return r.path === dl1 }))
  hand.wait(60)
  shell.seen = shell.said().length
  shell.stripPress("Send via LocalSend")
  shell.until(function () { return panel.pending === "localsend" && panel.flyoutRows.length > 0 }, 3000)
  shell.run("touch now/dl/dl0")
  shell.until(function () { return shell.card.rows.some(function (r) { return r.path === shell.dl + "dl0" }) }, 3000)
  hand.wait(120)
  panel.runChosen(panel.flyoutRows[0])
  hand.wait(400)
  shell.check("strip LocalSend keeps the marked download when a newer download scrolls it off Show=1",
              shell.since("localsend-send").join(";"),
              "shelf localsend-send 192.0.2.7 Peer " + dl1)
}
