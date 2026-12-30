//@ pragma ShellId flea-shelf-toggle-test
import QtQuick
import Quickshell
import Quickshell.Io
import "shelf" as Shelf

// Real offscreen multi-monitor harness: two real Shelf.Panel + ShelfService instances watching one
// summon.json inside a simulated Omarchy popup host where opening one panel closes the other.
ShellRoot {
  id: shell

  readonly property string dir: Quickshell.env("FLEA_SHELF_TOGGLE_DIR")
  readonly property string mode: Quickshell.env("FLEA_SHELF_TOGGLE_MODE") || "fresh"
  readonly property string summonPath: shell.dir + "/state/omarchy/flea-shelf/summon.json"
  readonly property string uiPath: shell.dir + "/state/flea/ui.json"

  function log(line) { console.log("SHELFTOGGLE " + line) }
  function check(name, got, want) {
    if (String(got) === String(want)) shell.log("PASS " + name)
    else shell.log("FAIL " + name + " got " + JSON.stringify(String(got)) + " want " + JSON.stringify(String(want)))
  }

  QtObject {
    id: barA
    property var screen: ({ name: "DP-2" })
    property color foreground: "#cdd6f4"
    property color urgent: "#f38ba8"
    property string fontFamily: "monospace"
    property string position: "top"
  }

  QtObject {
    id: barB
    property var screen: ({ name: "DP-3" })
    property color foreground: "#cdd6f4"
    property color urgent: "#f38ba8"
    property string fontFamily: "monospace"
    property string position: "top"
  }

  FloatingWindow {
    id: win
    implicitWidth: 420
    implicitHeight: 600
    color: "#1e1e2e"

    Shelf.Panel {
      id: panelA
      bar: barA
      settings: ({ refreshIntervalSec: 1, fleaCommand: shell.dir + "/bin/flea" })
    }

    Loader {
      id: loaderB
      active: true
      sourceComponent: Shelf.Panel {
        bar: barB
        settings: ({ refreshIntervalSec: 1, fleaCommand: shell.dir + "/bin/flea" })
      }
    }
  }

  readonly property var panelB: loaderB.item

  Process { id: writer }

  function openCount() {
    return (panelA.opened ? 1 : 0) + (panelB && panelB.opened ? 1 : 0)
  }

  function totalOpens() {
    return panelA.openCalls + (panelB ? panelB.openCalls : 0)
  }

  function totalCloses() {
    return panelA.closeCalls + (panelB ? panelB.closeCalls : 0)
  }

  function writeAtomic(path, text) {
    writer.command = ["bash", "-c", "printf '%s\\n' \"$2\" > \"$1.tmp\" && mv \"$1.tmp\" \"$1\"", "x", path, text]
    writer.running = true
  }

  property int step: 0

  function finish() {
    shell.log("DONE " + shell.mode)
    Quickshell.execDetached(["kill", String(Quickshell.processId)])
  }

  function advanceFresh() {
    if (shell.step === 0) {
      if (!panelA.inBar || !panelB || !panelB.inBar) return
      shell.step = 1
      shell.writeAtomic(shell.summonPath, '{"summon":1}')
      return
    }
    if (shell.step === 1) {
      shell.check("fresh missing summon.json opens exactly once without racing both monitors",
                  shell.openCount() + "|" + shell.totalOpens(), "1|1")
      shell.step = 2
      shell.writeAtomic(shell.summonPath, '{"summon":2}')
      return
    }
    if (shell.step === 2) {
      shell.check("ring 2 closes the open panel with zero extra opens across two monitors",
                  shell.openCount() + "|" + shell.totalOpens() + "|" + shell.totalCloses(), "0|1|1")
      shell.step = 3
      shell.writeAtomic(shell.summonPath, '{"summon":3}')
      return
    }
    if (shell.step === 3) {
      shell.check("ring 3 opens one panel again", shell.openCount() + "|" + shell.totalOpens(), "1|2")
      shell.step = 4
      shell.writeAtomic(shell.summonPath, '{"summon":4}')
      return
    }
    if (shell.step === 4) {
      shell.check("ring 4 closes the card again", shell.openCount() + "|" + shell.totalCloses(), "0|2")
      panelB.toggle()
      shell.check("clicking bar mark on second monitor opens second monitor cleanly",
                  panelA.opened + "|" + panelB.opened, "false|true")
      shell.step = 5
      shell.writeAtomic(shell.summonPath, '{"summon":5}')
      return
    }
    if (shell.step === 5) {
      shell.check("ring 5 closes card opened directly on second monitor", shell.openCount(), 0)
      shell.step = 6
      shell.writeAtomic(shell.summonPath, '{oh no')
      return
    }
    if (shell.step === 6) {
      shell.check("corrupt summon.json does not open either panel", shell.openCount(), 0)
      shell.step = 7
      shell.writeAtomic(shell.uiPath, '{"shelf":{"enabled":false,"bar":true}}')
      return
    }
    if (shell.step === 7) {
      if (panelA.inBar || panelB.inBar) return
      shell.step = 8
      shell.writeAtomic(shell.summonPath, '{"summon":6}')
      return
    }
    if (shell.step === 8) {
      shell.check("disabled master switch ignores ring 6", shell.openCount(), 0)
      shell.step = 9
      shell.writeAtomic(shell.uiPath, '{"shelf":{"enabled":true,"bar":true}}')
      return
    }
    if (shell.step === 9) {
      if (!panelA.inBar || !panelB.inBar) return
      shell.check("re-enabling master switch does not replay stale ring 6", shell.openCount(), 0)
      shell.step = 10
      shell.writeAtomic(shell.summonPath, '{"summon":7}')
      return
    }
    if (shell.step === 10) {
      shell.check("ring 7 after re-enable opens one panel", shell.openCount(), 1)
      if (!panelB.opened) panelB.open()
      loaderB.active = false
      shell.step = 11
      shell.writeAtomic(shell.summonPath, '{"summon":8}')
      return
    }
    if (shell.step === 11) {
      shell.check("ring 8 after unplugging the open monitor opens surviving monitor cleanly", panelA.opened, true)
      shell.step = 12
      shell.writeAtomic(shell.summonPath, '{"summon":9}')
      return
    }
    if (shell.step === 12) {
      shell.check("ring 9 after unplugging second monitor closes surviving monitor cleanly", panelA.opened, false)
      shell.finish()
    }
  }

  function advancePrimed() {
    if (shell.step === 0) {
      if (!panelA.inBar || !panelB || !panelB.inBar) return
      shell.check("existing summon.json at startup leaves both panels closed", shell.openCount(), 0)
      shell.step = 1
      shell.writeAtomic(shell.summonPath, '{"summon":8}')
      return
    }
    if (shell.step === 1) {
      shell.check("ring 8 after primed startup opens once without racing both monitors",
                  shell.openCount() + "|" + shell.totalOpens(), "1|1")
      shell.step = 2
      shell.writeAtomic(shell.summonPath, '{"summon":9}')
      return
    }
    if (shell.step === 2) {
      shell.check("ring 9 after primed startup closes both panels with zero extra opens",
                  shell.openCount() + "|" + shell.totalOpens() + "|" + shell.totalCloses(), "0|1|1")
      shell.finish()
    }
  }

  Timer {
    interval: 350
    running: true
    repeat: true
    onTriggered: {
      if (shell.mode === "primed") shell.advancePrimed()
      else shell.advanceFresh()
    }
  }
}
