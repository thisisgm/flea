import QtQuick
import qs.Commons
import qs.Commons as Commons
import "Listed.js" as Listed
import "Model.js" as Model
import "Rows.js" as Rows
import "Run.js" as Run

// What sits inside the popup host: the card, the menu, the destination flyout and the `?` overview.
// The panel keeps the keys and the state; this component only draws one of the four bodies.
Item {
  id: stage

  property var host
  property var service
  property var doing
  property var rail

  readonly property var pageCard: card
  readonly property var pageFlyout: flyout
  readonly property var pageMenu: pileMenu

  // The service reads its files again every second, and an answer that changed nothing must not redraw
  // the rows: that would end the drag, the hover or the double-click a hand has on one of them.
  readonly property var freshRows: Model.rows(service.pile, service.captures, service.sizes, service.downloads)
  property var rows: []
  onFreshRowsChanged: if (!Rows.same(stage.rows, stage.freshRows)) stage.rows = stage.freshRows

  ShelfHold {
    id: hold
    rows: stage.rows
    busy: doing.trashing
  }

  ShelfIdentities {
    id: identities
    fleaCommand: service.fleaCommand
    drawing: service.drawing
    rows: stage.rows
  }
  Connections {
    target: doing
    function onRan() { identities.refresh() }
  }

  // The file the card drew is the one that goes: another at the same path is refused.
  function trash(paths) {
    doing.trash(paths, Listed.trashArgs(paths, stage.rows, identities.held))
  }

  // A click on a capture adds it and a double-click opens it, so the add waits to hear which it was.
  property string heldCapture: ""

  function addCapture() {
    var path = stage.heldCapture
    captureClick.stop()
    stage.heldCapture = ""
    if (path !== "") {
      host.error = ""
      service.add(path)
    }
  }

  // The pile the click was meant for has been cleared or replaced, so the capture must not land on the new one.
  function cancelPendingCapture() {
    captureClick.stop()
    stage.heldCapture = ""
  }

  Timer {
    id: captureClick
    interval: Qt.styleHints.mouseDoubleClickInterval
    onTriggered: stage.addCapture()
  }

  implicitHeight: host.help ? helpCard.implicitHeight
                : host.menu ? pileMenu.implicitHeight
                : host.pending.length > 0 ? flyout.implicitHeight
                : card.implicitHeight

  ShelfHelp {
    id: helpCard
    visible: host.help
    width: parent.width
    accent: host.bar ? host.bar.foreground : Commons.Color.accent
    muted: host.muted
    foreground: host.foreground
    fontFamily: host.fontFamily
    onDismissed: host.help = false
  }

  ShelfMenu {
    id: pileMenu
    visible: host.menu && !host.help
    width: parent.width
    muted: host.muted
    piles: service.piles
    foreground: host.foreground
    fontFamily: host.fontFamily
    onChosen: function (index) {
      stage.cancelPendingCapture()
      service.restore(index)
      host.menu = false
    }
    onDismissed: host.menu = false
    onHelpRequested: {
      host.menu = false
      host.help = true
    }
  }

  ShelfFlyout {
    id: flyout
    visible: host.pending.length > 0 && !host.help
    width: parent.width
    muted: host.muted
    title: Run.flyoutTitle(host.pending, host.pendingPaths.length > 0
                           ? host.pendingPaths.length : Model.actionPaths(card.chosen, card.rows).length)
    rows: host.flyoutRows
    browsable: host.pending === "move" || host.pending === "copy"
    emptyText: Run.emptyText(host.pending, doing.localScanning, doing.localError)
    foreground: host.foreground
    fontFamily: host.fontFamily
    onChosen: function (index) { host.runChosen(host.flyoutRows[index]) }
    onBrowse: doing.choose(flyout.title, host.flyoutRows.length > 0 ? host.flyoutRows[0] : "")
    onDismissed: host.pending = ""
  }

  ShelfCard {
    id: card
    visible: !host.menu && host.pending.length === 0 && !host.help
    anchors.fill: parent
    pile: service.pile
    rows: stage.rows
    thumbs: service.thumbs
    kinds: service.shelfSettings
    keyHints: service.keyHints
    hyprlandIcons: service.hyprlandIcons
    incoming: rail.incoming
    sendable: doing.peerable
    localSendAvailable: doing.localAvailable
    foreground: host.foreground
    muted: host.muted
    urgent: host.urgentColor
    fontFamily: host.fontFamily
    result: host.result
    error: host.error
    onRemoveRequested: function (index) {
      var row = card.rows[index]
      if (!row || row.section === "capture" || row.section === "download") {
        return
      }
      host.error = ""
      if (index === card.cursorIndex) card.followPath = Rows.beside(card.rows, index)
      service.forget(row.path)
    }
    onPinRequested: function (index) {
      var row = card.rows[index]
      if (!row) {
        return
      }
      host.error = ""
      if (index === card.cursorIndex) card.followPath = row.path
      service.pin(row.path, !row.pinned)
    }
    onCaptureAddRequested: function (index) {
      var row = card.rows[index]
      if (!row) {
        return
      }
      stage.addCapture()
      stage.heldCapture = row.path
      captureClick.restart()
    }
    onOpenRequested: function (path) {
      if (stage.heldCapture === path) {
        stage.cancelPendingCapture()
      }
      host.error = ""
      service.open(path)
    }
    onMenuRequested: {
      service.askPiles()
      host.help = false
      host.menu = true
    }
    onActionRequested: function (id) { if (id !== "trash" || hold.take()) host.actOn(id) }
    onRowActionRequested: function (action, path) { if (hold.take()) host.rowAction(action, path) }
    onHelpRequested: {
      host.pending = ""
      host.menu = false
      host.help = true
    }
    onCancelRequested: doing.cancelRun()
    run: doing.run
    onLiftRequested: {
      var carried = card.carriedPaths
      service.mintDrag(Model.dragMoves(carried, card.rows, true), carried)
    }
    onCarried: function (carrying) { host.carrying = carrying }
  }
}
