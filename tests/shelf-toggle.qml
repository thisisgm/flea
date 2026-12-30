//@ pragma ShellId flea-shelf-toggle-test
import QtQuick
import Quickshell
import Quickshell.Io
import "shelf" as Shelf
import "shelf/Summon.js" as Summon

// Real offscreen multi-monitor harness: two real Shelf.Panel + ShelfService instances watching one
// summon.json inside a simulated Omarchy popup host where opening one panel closes the other.
ShellRoot {
  id: shell

  readonly property string dir: Quickshell.env("FLEA_SHELF_TOGGLE_DIR")
  readonly property string mode: Quickshell.env("FLEA_SHELF_TOGGLE_MODE") || "fresh"
  readonly property string summonDir: shell.dir + "/state/omarchy/flea-shelf"
  readonly property string summonPath: shell.summonDir + "/summon.json"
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

  function openCount() { return (panelA.opened ? 1 : 0) + (panelB && panelB.opened ? 1 : 0) }
  function totalOpens() { return panelA.openCalls + (panelB ? panelB.openCalls : 0) }
  function totalCloses() { return panelA.closeCalls + (panelB ? panelB.closeCalls : 0) }
  function epochNow() { return typeof Summon.currentEpoch === "function" ? Summon.currentEpoch() : "" }
  function ringTextNow(text, focus, panel) {
    return typeof Summon.ringText === "function" ? Summon.ringText(text, focus, panel) : "missing-ringText"
  }

  function writeAtomic(path, text) {
    shell.waitMs = 0
    shell.settleMs = 0
    writer.command = ["bash", "-c",
      "mkdir -p \"$(dirname \"$1\")\" && printf '%s\\n' \"$2\" > \"$1.tmp\" && mv \"$1.tmp\" \"$1\"",
      "x", path, text]
    writer.running = true
  }

  function removeFile(path) {
    shell.waitMs = 0
    shell.settleMs = 0
    writer.command = ["bash", "-c", "unlink \"$1\"", "x", path]
    writer.running = true
  }

  property int step: 0
  property int waitMs: 0
  property int settleMs: 0
  readonly property int tickMs: 50
  readonly property int deadlineMs: 5000

  function finish() {
    shell.log("DONE " + shell.mode)
    Quickshell.execDetached(["kill", String(Quickshell.processId)])
  }

  // Wait until cond is true and has settled for minSettleMs; fail cleanly on deadline.
  function ready(label, cond, minSettleMs) {
    if (writer.running) return false
    shell.waitMs += shell.tickMs
    if (!cond) {
      shell.settleMs = 0
      if (shell.waitMs >= shell.deadlineMs) {
        shell.log("FAIL " + label + " timed out (ring=" + Summon.currentRing() + " epoch=" + shell.epochNow() + ")")
        shell.finish()
      }
      return false
    }
    shell.settleMs += shell.tickMs
    return shell.settleMs >= minSettleMs
  }

  function nextStep(n, action) {
    shell.step = n
    shell.waitMs = 0
    shell.settleMs = 0
    if (action) action()
  }

  function advanceFresh() {
    if (shell.step === 0) {
      if (!shell.ready("fresh startup prime", panelA.inBar && !!panelB && panelB.inBar && Summon.registeredCount() === 2 && Summon.currentRing() === 0, 100)) return
      shell.nextStep(1, function () { shell.writeAtomic(shell.summonPath, '{"summon":1,"epoch":"e1"}') })
      return
    }
    if (shell.step === 1) {
      if (!shell.ready("ring 1", Summon.currentRing() === 1 && (typeof Summon.currentEpoch !== "function" || shell.epochNow() === "e1"), 150)) return
      shell.check("fresh missing summon.json opens exactly once without racing both monitors",
                  shell.openCount() + "|" + shell.totalOpens(), "1|1")
      shell.nextStep(2, function () { shell.writeAtomic(shell.summonPath, '{"summon":2,"epoch":"e1"}') })
      return
    }
    if (shell.step === 2) {
      if (!shell.ready("ring 2", Summon.currentRing() === 2, 150)) return
      shell.check("ring 2 closes the open panel with zero extra opens across two monitors",
                  shell.openCount() + "|" + shell.totalOpens() + "|" + shell.totalCloses(), "0|1|1")
      shell.nextStep(3, function () { shell.writeAtomic(shell.summonPath, '{"summon":3,"epoch":"e1"}') })
      return
    }
    if (shell.step === 3) {
      if (!shell.ready("ring 3", Summon.currentRing() === 3, 150)) return
      shell.check("ring 3 opens one panel again", shell.openCount() + "|" + shell.totalOpens(), "1|2")
      shell.nextStep(4, function () { shell.writeAtomic(shell.summonPath, '{"summon":4,"epoch":"e1"}') })
      return
    }
    if (shell.step === 4) {
      if (!shell.ready("ring 4", Summon.currentRing() === 4, 150)) return
      shell.check("ring 4 closes the card again", shell.openCount() + "|" + shell.totalCloses(), "0|2")
      panelB.toggle()
      shell.check("clicking bar mark on second monitor opens second monitor cleanly",
                  panelA.opened + "|" + panelB.opened, "false|true")
      shell.nextStep(5, function () { shell.writeAtomic(shell.summonPath, '{"summon":5,"epoch":"e1"}') })
      return
    }
    if (shell.step === 5) {
      if (!shell.ready("ring 5", Summon.currentRing() === 5, 150)) return
      shell.check("ring 5 closes card opened directly on second monitor", shell.openCount(), 0)
      shell.nextStep(6, function () { shell.writeAtomic(shell.summonPath, '{"summon":7,"epoch":"e1"}') })
      return
    }
    if (shell.step === 6) {
      if (!shell.ready("ring 7 even jump", Summon.currentRing() === 7, 150)) return
      shell.check("even skipped increment 5->7 leaves closed shelf closed", shell.openCount(), 0)
      shell.nextStep(7, function () { shell.writeAtomic(shell.summonPath, '{"summon":10,"epoch":"e1"}') })
      return
    }
    if (shell.step === 7) {
      if (!shell.ready("ring 10 odd jump", Summon.currentRing() === 10, 150)) return
      shell.check("odd skipped increment 7->10 opens shelf once", shell.openCount(), 1)
      shell.nextStep(8, function () { shell.writeAtomic(shell.summonPath, '{"summon":12,"epoch":"e1"}') })
      return
    }
    if (shell.step === 8) {
      if (!shell.ready("ring 12 even open jump", Summon.currentRing() === 12, 150)) return
      shell.check("even skipped increment 10->12 leaves open shelf open", shell.openCount(), 1)
      shell.nextStep(9, function () { shell.writeAtomic(shell.summonPath, '{"summon":13,"epoch":"e1"}') })
      return
    }
    if (shell.step === 9) {
      if (!shell.ready("ring 13 close", Summon.currentRing() === 13, 150)) return
      shell.check("ring 13 closes shelf cleanly", shell.openCount(), 0)
      shell.nextStep(10, function () { shell.writeAtomic(shell.summonPath, '{"summon":13.5,"epoch":"e1"}') })
      return
    }
    if (shell.step === 10) {
      if (!shell.ready("fractional settle", true, 300)) return
      shell.check("fractional summon.json is ignored", shell.openCount() + "|" + Summon.currentRing(), "0|13")
      shell.nextStep(11, function () { shell.writeAtomic(shell.summonPath, '{oh no') })
      return
    }
    if (shell.step === 11) {
      if (!shell.ready("corrupt settle", true, 300)) return
      shell.check("corrupt summon.json does not open either panel", shell.openCount() + "|" + Summon.currentRing(), "0|13")
      shell.nextStep(12, function () { shell.writeAtomic(shell.uiPath, '{"shelf":{"enabled":false,"bar":true}}') })
      return
    }
    if (shell.step === 12) {
      if (!shell.ready("disable ui", !panelA.inBar && !panelB.inBar, 100)) return
      shell.nextStep(13, function () { shell.writeAtomic(shell.summonPath, '{"summon":14,"epoch":"e1"}') })
      return
    }
    if (shell.step === 13) {
      if (!shell.ready("ring 14 disabled", Summon.currentRing() === 14, 150)) return
      shell.check("disabled master switch ignores ring 14", shell.openCount(), 0)
      shell.nextStep(14, function () { shell.writeAtomic(shell.uiPath, '{"shelf":{"enabled":true,"bar":true}}') })
      return
    }
    if (shell.step === 14) {
      if (!shell.ready("re-enable ui", panelA.inBar && panelB.inBar, 150)) return
      shell.check("re-enabling master switch does not replay stale ring 14", shell.openCount(), 0)
      shell.nextStep(15, function () { shell.writeAtomic(shell.summonPath, '{"summon":15,"epoch":"e1"}') })
      return
    }
    if (shell.step === 15) {
      if (!shell.ready("ring 15", Summon.currentRing() === 15, 150)) return
      shell.check("ring 15 after re-enable opens one panel", shell.openCount(), 1)
      if (!panelB.opened) panelB.open()
      loaderB.active = false
      shell.nextStep(16, function () { shell.writeAtomic(shell.summonPath, '{"summon":16,"epoch":"e1"}') })
      return
    }
    if (shell.step === 16) {
      if (!shell.ready("ring 16 unplug", Summon.currentRing() === 16, 150)) return
      shell.check("ring 16 after unplugging the open monitor opens surviving monitor cleanly", panelA.opened, true)
      shell.nextStep(17, function () { shell.writeAtomic(shell.summonPath, '{"summon":17,"epoch":"e1"}') })
      return
    }
    if (shell.step === 17) {
      if (!shell.ready("ring 17 unplug close", Summon.currentRing() === 17, 150)) return
      shell.check("ring 17 after unplugging second monitor closes surviving monitor cleanly", panelA.opened, false)
      shell.finish()
    }
  }

  function advancePrimed() {
    if (shell.step === 0) {
      if (!shell.ready("primed startup", panelA.inBar && !!panelB && panelB.inBar && Summon.registeredCount() === 2 && Summon.currentRing() === 7, 100)) return
      shell.check("existing summon.json at startup leaves both panels closed", shell.openCount(), 0)
      shell.nextStep(1, function () { shell.writeAtomic(shell.summonPath, '{"summon":8}') })
      return
    }
    if (shell.step === 1) {
      if (!shell.ready("primed ring 8", Summon.currentRing() === 8, 150)) return
      shell.check("ring 8 after primed startup opens once without racing both monitors",
                  shell.openCount() + "|" + shell.totalOpens(), "1|1")
      shell.nextStep(2, function () { shell.writeAtomic(shell.summonPath, '{"summon":9}') })
      return
    }
    if (shell.step === 2) {
      if (!shell.ready("primed ring 9", Summon.currentRing() === 9, 150)) return
      shell.check("ring 9 after primed startup closes both panels with zero extra opens",
                  shell.openCount() + "|" + shell.totalOpens() + "|" + shell.totalCloses(), "0|1|1")
      shell.nextStep(3, function () { shell.removeFile(shell.summonPath) })
      return
    }
    if (shell.step === 3) {
      if (!shell.ready("wait missing after delete", true, 1250)) return
      shell.nextStep(4, function () { shell.writeAtomic(shell.summonPath, '{"summon":1}') })
      return
    }
    if (shell.step === 4) {
      if (!shell.ready("recreated legacy ring 1", Summon.currentRing() === 1, 150)) return
      shell.check("recreated legacy summon.json after delete opens immediately on ring 1", shell.openCount(), 1)
      shell.nextStep(5, function () { shell.writeAtomic(shell.summonPath, '{"summon":2}') })
      return
    }
    if (shell.step === 5) {
      if (!shell.ready("recreated legacy ring 2", Summon.currentRing() === 2, 150)) return
      shell.check("recreated legacy summon.json closes cleanly on ring 2", shell.openCount(), 0)
      shell.nextStep(6, function () { shell.writeAtomic(shell.summonPath, '{"summon":1,"epoch":"p2"}') })
      return
    }
    if (shell.step === 6) {
      if (!shell.ready("fast replace p2 ring 1", Summon.currentRing() === 1 && shell.epochNow() === "p2", 150)) return
      shell.check("fast epoched replacement skipping FileNotFound opens immediately on ring 1", shell.openCount(), 1)
      var delayedLegacy = shell.ringTextNow('{"summon":9}', "", panelB)
      shell.check("delayed legacy read after epoched replacement is rejected as stale",
                  delayedLegacy + "|" + shell.openCount() + "|" + Summon.currentRing(), "stale|1|1")
      shell.nextStep(7, function () { shell.writeAtomic(shell.summonPath, '{"summon":1,"epoch":"p3"}') })
      return
    }
    if (shell.step === 7) {
      if (!shell.ready("fast replace p3 ring 1", Summon.currentRing() === 1 && shell.epochNow() === "p3", 150)) return
      shell.check("fast epoched replacement while open closes cleanly on ring 1", shell.openCount(), 0)
      var delayedEpoch = shell.ringTextNow('{"summon":2,"epoch":"p2"}', "", panelB)
      shell.check("delayed read from retired epoch is rejected as stale",
                  delayedEpoch + "|" + shell.openCount() + "|" + shell.epochNow(), "stale|0|p3")
      shell.nextStep(8, function () { shell.writeAtomic(shell.summonPath, '{"summon":2,"epoch":"p3"}') })
      return
    }
    if (shell.step === 8) {
      if (!shell.ready("fast replace p3 ring 2", Summon.currentRing() === 2, 150)) return
      shell.check("ring 2 after fast replacement opens cleanly", shell.openCount(), 1)
      shell.finish()
    }
  }

  function advanceNodir() {
    if (shell.step === 0) {
      if (!shell.ready("nodir startup prime", panelA.inBar && !!panelB && panelB.inBar && Summon.registeredCount() === 2 && Summon.currentRing() === 0, 100)) return
      shell.nextStep(1, function () { shell.writeAtomic(shell.summonPath, '{"summon":2,"epoch":"n1"}') })
      return
    }
    if (shell.step === 1) {
      if (!shell.ready("nodir ring 2", Summon.currentRing() === 2 && (typeof Summon.currentEpoch !== "function" || shell.epochNow() === "n1"), 150)) return
      shell.check("fresh profile without state dir receiving 2 rapid presses stays closed", shell.openCount(), 0)
      shell.nextStep(2, function () { shell.writeAtomic(shell.summonPath, '{"summon":3,"epoch":"n1"}') })
      return
    }
    if (shell.step === 2) {
      if (!shell.ready("nodir ring 3", Summon.currentRing() === 3, 150)) return
      shell.check("fresh profile ring 3 opens once", shell.openCount() + "|" + shell.totalOpens(), "1|1")
      shell.nextStep(3, function () { shell.writeAtomic(shell.summonPath, '{"summon":4,"epoch":"n1"}') })
      return
    }
    if (shell.step === 3) {
      if (!shell.ready("nodir ring 4", Summon.currentRing() === 4, 150)) return
      shell.check("fresh profile ring 4 closes cleanly", shell.openCount() + "|" + shell.totalCloses(), "0|1")
      shell.finish()
    }
  }

  Timer {
    interval: shell.tickMs
    running: true
    repeat: true
    onTriggered: {
      if (shell.mode === "primed") shell.advancePrimed()
      else if (shell.mode === "nodir") shell.advanceNodir()
      else shell.advanceFresh()
    }
  }
}
