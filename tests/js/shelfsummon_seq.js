.pragma library

.import "../../shelf/Model.js" as Shelf
.import "../../shelf/Summon.js" as Summon
.import "shelfsummon_r3.js" as SummonR3

// Sequence-reset, parity, schema, lazy-focus, and screen-fallback tests.
function run(check, makeHost, stateOf) {
  function ringText(text, focus, panel) {
    return typeof Summon.ringText === "function" ? Summon.ringText(text, focus, panel) : "missing-ringText"
  }
  function parseSummon(text) {
    return typeof Summon.parse === "function" ? Summon.parse(text) : "missing-parse"
  }

  // Virtual-disk host that wires Summon.register's confirm callback to live disk reads.
  function makeDiskHost(asyncMode) {
    var active = null
    var disk = null
    var queue = []
    return {
      setDisk: function (text) { disk = text },
      pendingCount: function () { return queue.length },
      flushOne: function () {
        if (queue.length === 0) return "empty"
        var job = queue.shift()
        if (typeof Summon.confirm !== "function") return "missing-confirm"
        return disk === null
          ? Summon.confirm(job.panel, job.id, "missing", "", job.focus)
          : Summon.confirm(job.panel, job.id, "ok", disk, job.focus)
      },
      flushAll: function () {
        var out = []
        while (queue.length > 0) out.push(this.flushOne())
        return out
      },
      makePanel: function (screen, enabled) {
        var svc = { shelfSettings: { enabled: enabled !== false } }
        var p = {
          screenName: screen,
          opened: false,
          opens: 0,
          closes: 0,
          service: svc,
          open: function () {
            p.opens += 1
            if (active && active !== p) active.opened = false
            active = p
            p.opened = true
          },
          close: function () {
            p.closes += 1
            if (active === p) active = null
            p.opened = false
          },
          toggle: function () { p.opened ? p.close() : p.open() }
        }
        var confirmCb = function (id) {
          if (asyncMode) {
            queue.push({ panel: p, id: id, focus: undefined })
            return
          }
          if (typeof Summon.confirm !== "function") return
          if (disk === null) Summon.confirm(p, id, "missing", "")
          else Summon.confirm(p, id, "ok", disk)
        }
        Summon.register(p, svc, function () { return p.screenName }, confirmCb)
        return p
      }
    }
  }

  // 1. Recreated summon.json after count 7 across 1, 2, 3, and 4 panels (with missing()).
  var counts = [1, 2, 3, 4]
  for (var idx = 0; idx < counts.length; idx++) {
    var n = counts[idx]
    Summon.reset()
    var h = makeDiskHost(false)
    var ps = []
    for (var m = 0; m < n; m++) ps.push(h.makePanel("DP-" + (m + 1), true))
    h.setDisk('{"summon":7}')
    Summon.ring(7, "DP-1", ps[0])
    for (var m2 = 1; m2 < n; m2++) Summon.ring(7, "DP-1", ps[m2])
    h.setDisk(null)
    for (var m3 = 0; m3 < n; m3++) Summon.missing(ps[m3])
    h.setDisk('{"summon":1}')
    var openRes = Summon.ring(1, "DP-1", ps[0])
    var dupOpen = n > 1 ? Summon.ring(1, "DP-1", ps[1]) : "stale"
    var pollOpen = Summon.ring(1, "DP-1", ps[0])
    var openCount1 = ps.filter(function (p) { return p.opened }).length
    h.setDisk('{"summon":2}')
    var closeRes = Summon.ring(2, "DP-1", ps[n - 1])
    var dupClose = n > 1 ? Summon.ring(2, "DP-1", ps[0]) : "stale"
    var openCount2 = ps.filter(function (p) { return p.opened }).length
    check("recreated legacy summon.json after 7 toggles 1->2 cleanly with " + n + " panel(s)",
          [openRes, dupOpen, pollOpen, openCount1, closeRes, dupClose, openCount2].join("|"),
          "opened|stale|stale|1|closed|stale|0")
  }

  // 1b. Zero-arg missing() + 2-arg ring() compatibility (7 -> missing() -> 1 -> 2, and open card closes on 1).
  Summon.reset()
  var h0 = makeDiskHost(false)
  var p0 = h0.makePanel("DP-1", true)
  h0.setDisk('{"summon":7}')
  Summon.ring(7, "DP-1")
  h0.setDisk(null)
  Summon.missing()
  var delayedSevenWhileMissing = Summon.ring(7, "DP-1")
  h0.setDisk('{"summon":1}')
  var r1 = Summon.ring(1, "DP-1")
  var o1 = p0.opened
  h0.setDisk('{"summon":2}')
  var r2 = Summon.ring(2, "DP-1")
  check("zero-arg missing() allows recreated 1->2 and rejects stale 7 while missing",
        (delayedSevenWhileMissing === "missing" || delayedSevenWhileMissing === "stale") + "|"
        + r1 + "|" + o1 + "|" + r2 + "|" + p0.opened,
        "true|opened|true|closed|false")
  h0.setDisk('{"summon":5}')
  Summon.ring(5, "DP-1")
  p0.open()
  h0.setDisk(null)
  Summon.missing()
  h0.setDisk('{"summon":1}')
  var closeRec = Summon.ring(1, "DP-1")
  var closedState = p0.opened
  h0.setDisk('{"summon":2}')
  var reopenRec = Summon.ring(2, "DP-1")
  check("recreated 1 closes an already-open panel and 2 opens it again",
        closeRec + "|" + closedState + "|" + reopenRec + "|" + p0.opened,
        "closed|false|opened|true")

  // 2. Fast replacement skipping missing() via epoch + delayed old-epoch rejection.
  Summon.reset()
  var he = makeDiskHost(false)
  var e1 = he.makePanel("DP-2", true)
  var e2 = he.makePanel("DP-3", true)
  he.setDisk('{"summon":7,"epoch":"ep-1"}')
  var epA = ringText('{"summon":7,"epoch":"ep-1"}', "DP-2", e1)
  var epB = ringText('{"summon":7,"epoch":"ep-1"}', "DP-2", e2)
  he.setDisk('{"summon":1,"epoch":"ep-2"}')
  var epC = ringText('{"summon":1,"epoch":"ep-2"}', "DP-3", e1)
  var epD = ringText('{"summon":7,"epoch":"ep-1"}', "DP-2", e2)
  var epE = ringText('{"summon":1,"epoch":"ep-2"}', "DP-3", e2)
  var st1 = stateOf([e1, e2])
  he.setDisk('{"summon":2,"epoch":"ep-2"}')
  var epF = ringText('{"summon":2,"epoch":"ep-2"}', "DP-2", e2)
  var epG = ringText('{"summon":2,"epoch":"ep-2"}', "DP-2", e1)
  check("epoched prime + fast replacement opens on 1, rejects delayed old 7, dedups 1, closes on 2",
        [epA, epB, epC, epD, epE, st1, epF, epG, stateOf([e1, e2])].join("|"),
        "primed|stale|opened|stale|stale|DP-2:0|DP-3:1|closed|stale|DP-2:0|DP-3:0")

  // 2b. Legacy epoch-less file replaced by epoched file rejects delayed legacy 7 via fresh confirm.
  Summon.reset()
  var hl = makeDiskHost(false)
  var l1 = hl.makePanel("DP-2", true)
  var l2 = hl.makePanel("DP-3", true)
  hl.setDisk('{"summon":7}')
  ringText('{"summon":7}', "DP-2", l1)
  ringText('{"summon":7}', "DP-2", l2)
  hl.setDisk('{"summon":1,"epoch":"ep-new"}')
  check("epoched replacement after legacy file opens on 1 and rejects delayed legacy 7",
        ringText('{"summon":1,"epoch":"ep-new"}', "DP-2", l1) + "|"
        + ringText('{"summon":7}', "DP-2", l2) + "|"
        + ringText('{"summon":1,"epoch":"ep-new"}', "DP-2", l2) + "|"
        + stateOf([l1, l2]),
        "opened|stale|stale|DP-2:1|DP-3:0")

  // 2c. Legacy fast replacement skipping missing() confirms on disk and toggles cleanly.
  Summon.reset()
  var hlf = makeDiskHost(false)
  var lf1 = hlf.makePanel("DP-2", true)
  var lf2 = hlf.makePanel("DP-3", true)
  hlf.setDisk('{"summon":7}')
  Summon.ring(7, "DP-2", lf1)
  Summon.ring(7, "DP-2", lf2)
  hlf.setDisk('{"summon":1}')
  var lfOpen = Summon.ring(1, "DP-2", lf1)
  var lfDup = Summon.ring(1, "DP-2", lf2)
  hlf.setDisk('{"summon":2}')
  var lfClose = Summon.ring(2, "DP-2", lf2)
  check("legacy fast replacement to 1 toggles once and second monitor 1 is stale",
        lfOpen + "|" + lfDup + "|" + lfClose + "|" + stateOf([lf1, lf2]),
        "opened|stale|closed|DP-2:0|DP-3:0")

  // 3. Skipped-increment parity (7->9 and 7->10) from BOTH closed and open, BOTH delivery orders.
  function runParity(startOpen, seq) {
    Summon.reset()
    var hp = makeHost()
    var a = hp.makePanel("DP-2", true)
    var b = hp.makePanel("DP-3", true)
    Summon.ring(7, "DP-2", a, "p1")
    Summon.ring(7, "DP-2", b, "p1")
    if (startOpen) a.open()
    var out = []
    for (var i = 0; i < seq.length; i++) {
      out.push(Summon.ring(seq[i], "DP-2", i % 2 === 0 ? a : b, "p1"))
    }
    return out.join(",") + "|" + (a.opened || b.opened ? "open" : "closed") + "|" + Summon.currentRing()
  }

  check("closed 7->8->9 and 7->9->8 end in identical closed state",
        runParity(false, [8, 9]) + " / " + runParity(false, [9, 8]),
        "opened,closed|closed|9 / noop,stale|closed|9")
  check("open 7->8->9 and 7->9->8 end in identical open state",
        runParity(true, [8, 9]) + " / " + runParity(true, [9, 8]),
        "closed,opened|open|9 / noop,stale|open|9")
  check("closed 7->10 opens once and late 8, 9, duplicate 10 stay stale",
        runParity(false, [10, 8, 9, 10]), "opened,stale,stale,stale|open|10")
  check("open 7->10 closes once and late 8, 9 stay stale",
        runParity(true, [10, 8, 9]), "closed,stale,stale|closed|10")
  check("O(1) parity handles large gaps cleanly without looping",
        runParity(false, [1000007, 2000008]), "noop,opened|open|2000008")

  // 3b. Fresh profile missing() -> 2 rapid presses -> noop, then 3 -> opens.
  Summon.reset()
  var hf = makeHost()
  var fp = hf.makePanel("DP-2", true)
  Summon.missing(fp)
  check("fresh profile jumping 0->2 stays closed and 3 opens once",
        Summon.ring(2, "DP-2", fp, "f1") + "|" + fp.opened + "|"
        + Summon.ring(3, "DP-2", fp, "f1") + "|" + fp.opened,
        "noop|false|opened|true")

  // 3c. Disabled interval with even and odd deltas advances watermark without toggling.
  Summon.reset()
  var hd = makeHost()
  var dp = hd.makePanel("DP-2", false)
  Summon.ring(7, "DP-2", dp, "d1")
  check("disabled even and odd deltas advance watermark without toggling and never replay",
        Summon.ring(9, "DP-2", dp, "d1") + "|" + Summon.ring(12, "DP-2", dp, "d1") + "|"
        + Summon.currentRing() + "|" + dp.opened,
        "disabled|disabled|12|false")
  dp.service.shelfSettings.enabled = true
  check("re-enabling after skipped disabled rings does not replay 12 and toggles on 13",
        Summon.ring(12, "DP-2", dp, "d1") + "|" + Summon.ring(13, "DP-2", dp, "d1") + "|" + dp.opened,
        "stale|opened|true")

  // 4. Fractional summon values and invalid epochs are rejected everywhere.
  check("Model.ringsOf and Summon.parse reject fractional summon and malformed epochs",
        [Shelf.ringsOf('{"summon":7.5}'), Shelf.ringsOf('{"summon":7}'),
         parseSummon('{"summon":7.5}') === null,
         parseSummon('{"summon":1,"epoch":""}') === null,
         parseSummon('{"summon":1,"epoch":null}') === null,
         parseSummon('{"summon":1,"epoch":1.5}') === null,
         Summon.ring(7.5, "DP-2")].join("|"),
        "-1|7|true|true|true|true|ignored")

  // 5. Lazy focusedMonitor getter runs ONLY on open, never on prime/stale/noop/disabled/close/ignored.
  Summon.reset()
  var hz = makeHost()
  var z1 = hz.makePanel("DP-2", true)
  var z2 = hz.makePanel("DP-3", true)
  var focusCalls = 0
  var getFocus = function () { focusCalls += 1; return "DP-3" }
  Summon.ring(7, getFocus, z1, "z1")
  Summon.ring(7, getFocus, z2, "z1")
  Summon.ring(7.5, getFocus, z1, "z1")
  Summon.ring(9, getFocus, z1, "z1")
  z1.service.shelfSettings.enabled = false
  z2.service.shelfSettings.enabled = false
  Summon.ring(10, getFocus, z1, "z1")
  z1.service.shelfSettings.enabled = true
  z2.service.shelfSettings.enabled = true
  var beforeOpen = focusCalls
  var openedRes = Summon.ring(11, getFocus, z1, "z1")
  var afterOpen = focusCalls
  var closedRes = Summon.ring(12, getFocus, z1, "z1")
  var afterClose = focusCalls
  check("focusedMonitor getter is invoked lazily only when opening a closed shelf",
        [beforeOpen, openedRes, afterOpen, closedRes, afterClose, z2.opens].join("|"),
        "0|opened|1|closed|1|1")

  // 6. Nameless truthy bar.screen falls through to panel.screen and window.screen.
  check("screenOf falls through truthy nameless bar.screen to panel and window screens",
        [Summon.screenOf({ screen: {} }, { screen: { name: "DP-3" } }, { screen: { name: "eDP-1" } }),
         Summon.screenOf({ screen: { name: "" } }, { screen: {} }, { screen: { name: "eDP-1" } }),
         Summon.screenOf({ screen: {} }, { screen: {} }, { screen: {} })].join("|"),
        "DP-3|eDP-1|")

  SummonR3.run(check, makeDiskHost, stateOf)
  Summon.reset()
}
