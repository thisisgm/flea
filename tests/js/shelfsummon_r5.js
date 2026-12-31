.pragma library

.import "../../shelf/Summon.js" as Summon
.import "shelfsummon_r6.js" as SummonR6

// Round 5 regression coverage: per-sequence disabled tracking (delayed epochs, legacy reset,
// transient read error), lone-surrogate and from parity, 32-case rollover parity, and memory/poll hygiene.
function run(check, stateOf) {
  function doc(count, epoch, from) {
    var parts = ['"summon":' + count]
    if (epoch) parts.push('"epoch":' + JSON.stringify(epoch))
    if (from !== undefined && from !== null) parts.push('"from":' + JSON.stringify(from))
    return "{" + parts.join(",") + "}"
  }

  function repeat(str, n) {
    var out = ""
    for (var i = 0; i < n; i++) out += str
    return out
  }

  function makeHost(asyncMode) {
    var active = null, disk = null, queue = []
    return {
      setDisk: function (text) { disk = text },
      queueLen: function () { return queue.length },
      flushAt: function (idx, kindOverride) {
        if (idx < 0 || idx >= queue.length) return "empty"
        var job = queue.splice(idx, 1)[0]
        if (kindOverride) return Summon.confirm(job.panel, job.id, kindOverride, "", job.focus)
        return disk === null
          ? Summon.confirm(job.panel, job.id, "missing", "", job.focus)
          : Summon.confirm(job.panel, job.id, "ok", disk, job.focus)
      },
      flushOrder: function (reverse) {
        var out = []
        while (queue.length > 0) out.push(this.flushAt(reverse ? queue.length - 1 : 0))
        return out
      },
      makePanel: function (screen, enabled) {
        var svc = { shelfSettings: { enabled: enabled !== false } }
        var p = {
          screenName: screen, opened: false, opens: 0, closes: 0, service: svc,
          open: function () {
            p.opens += 1
            if (active && active !== p) active.opened = false
            active = p; p.opened = true
          },
          close: function () {
            p.closes += 1
            if (active === p) active = null
            p.opened = false
          }
        }
        var confirmCb = function (id) {
          if (asyncMode) { queue.push({ panel: p, id: id, focus: undefined }); return }
          if (disk === null) Summon.confirm(p, id, "missing", "")
          else Summon.confirm(p, id, "ok", disk)
        }
        Summon.register(p, svc, function () { return p.screenName }, confirmCb)
        return p
      }
    }
  }

  // 1a. HIGH-1: Delayed E1/8 or E0/8 while disabled must NOT displace disabled E2/1 in either order.
  function runDelayedEpochDisabled(delayedEpoch, reverseFlush) {
    Summon.reset()
    var h = makeHost(true)
    var a = h.makePanel("DP-2", false)
    var b = h.makePanel("DP-3", false)
    h.setDisk(doc(7, "E1"))
    Summon.ringText(doc(7, "E1"), "DP-2", a)
    Summon.ringText(doc(7, "E1"), "DP-2", b)
    h.setDisk(doc(1, "E2"))
    Summon.ringText(doc(1, "E2"), "DP-2", a)
    Summon.ringText(doc(8, delayedEpoch), "DP-2", b)
    a.service.shelfSettings.enabled = true
    b.service.shelfSettings.enabled = true
    var flushed = h.flushOrder(reverseFlush).join(",")
    var dup = Summon.ringText(doc(1, "E2"), "DP-2", a)
    var closedAfter = stateOf([a, b])
    h.setDisk(doc(2, "E2"))
    var nextOpen = Summon.ringText(doc(2, "E2"), "DP-2", b)
    return [flushed, dup, closedAfter, nextOpen, stateOf([a, b]), Summon.currentEpoch(), Summon.currentRing()].join("|")
  }

  check("delayed E1/8 while disabled does not displace disabled E2/1 (forward and reverse flush)",
        runDelayedEpochDisabled("E1", false) + " / " + runDelayedEpochDisabled("E1", true),
        "stale,disabled|stale|DP-2:0|DP-3:0|opened|DP-2:1|DP-3:0|E2|2 / disabled,stale|stale|DP-2:0|DP-3:0|opened|DP-2:1|DP-3:0|E2|2")
  check("delayed E0/8 while disabled does not displace disabled E2/1 (forward and reverse flush)",
        runDelayedEpochDisabled("E0", false) + " / " + runDelayedEpochDisabled("E0", true),
        "stale,disabled|stale|DP-2:0|DP-3:0|opened|DP-2:1|DP-3:0|E2|2 / disabled,stale|stale|DP-2:0|DP-3:0|opened|DP-2:1|DP-3:0|E2|2")

  // 1b. HIGH-1: Obsolete delayed legacy 7 after recreated legacy 1 must NOT suppress enabled 2.
  function runLegacyDelayedDisabled(reverseFlush) {
    Summon.reset()
    var h = makeHost(true)
    var a = h.makePanel("DP-2", false)
    var b = h.makePanel("DP-3", false)
    h.setDisk(doc(7))
    Summon.ringText(doc(7), "DP-2", a)
    Summon.ringText(doc(7), "DP-2", b)
    h.setDisk(doc(1))
    Summon.ringText(doc(1), "DP-2", a)
    h.flushOrder(false)
    // Now at legacy 1 (post-reset), still disabled; deliver delayed 7 before enabling and writing 2.
    Summon.ringText(doc(7), "DP-2", b)
    a.service.shelfSettings.enabled = true
    b.service.shelfSettings.enabled = true
    h.setDisk(doc(2))
    Summon.ringText(doc(2), "DP-2", a)
    var flushed = h.flushOrder(reverseFlush).join(",")
    var dup = Summon.ringText(doc(2), "DP-2", b)
    var openAfter2 = stateOf([a, b])
    h.setDisk(doc(3))
    Summon.ringText(doc(3), "DP-2", a)
    var close3 = h.flushOrder(false).join(",")
    return [flushed, dup, openAfter2, close3, stateOf([a, b]), Summon.currentRing()].join("|")
  }

  check("delayed legacy 7 while disabled does not suppress post-reset enabled 2 in either flush order",
        runLegacyDelayedDisabled(false) + " / " + runLegacyDelayedDisabled(true),
        "stale,opened|stale|DP-2:1|DP-3:0|closed|DP-2:0|DP-3:0|3 / opened,stale|stale|DP-2:1|DP-3:0|closed|DP-2:0|DP-3:0|3")

  // 1c. HIGH-1: Transient confirm kind "err" preserves disabled E2/1 across re-enable and retry.
  Summon.reset()
  var he = makeHost(true)
  var ea = he.makePanel("DP-2", false)
  var eb = he.makePanel("DP-3", false)
  he.setDisk(doc(7, "E1"))
  Summon.ringText(doc(7, "E1"), "DP-2", ea)
  Summon.ringText(doc(7, "E1"), "DP-2", eb)
  he.setDisk(doc(1, "E2"))
  Summon.ringText(doc(1, "E2"), "DP-2", ea)
  var errRes = he.flushAt(0, "err")
  ea.service.shelfSettings.enabled = true
  eb.service.shelfSettings.enabled = true
  var retryReq = Summon.ringText(doc(1, "E2"), "DP-2", ea)
  var retryDone = he.flushAt(0)
  var dupAfterErr = Summon.ringText(doc(1, "E2"), "DP-2", eb)
  var closedAfterErr = stateOf([ea, eb])
  he.setDisk(doc(2, "E2"))
  var nextAfterErr = Summon.ringText(doc(2, "E2"), "DP-2", ea)
  check("transient confirm err preserves disabled E2/1 across re-enable and next E2/2 opens",
        [errRes, retryReq, retryDone, dupAfterErr, closedAfterErr, nextAfterErr, stateOf([ea, eb])].join("|"),
        "ignored|confirming|disabled|stale|DP-2:0|DP-3:0|opened|DP-2:1|DP-3:0")

  // 1d. HIGH-1: Same-epoch disabled E1/8 observed during pending survives kind "err" and confirms on disk.
  Summon.reset()
  var hf = makeHost(true)
  var fa = hf.makePanel("DP-2", false)
  var fb = hf.makePanel("DP-3", false)
  hf.setDisk(doc(7, "E1"))
  Summon.ringText(doc(7, "E1"), "DP-2", fa)
  Summon.ringText(doc(1, "E2"), "DP-2", fa)
  Summon.ringText(doc(8, "E1"), "DP-2", fb)
  hf.flushAt(1, "err")
  fa.service.shelfSettings.enabled = true
  fb.service.shelfSettings.enabled = true
  hf.setDisk(doc(8, "E1"))
  var confReq = Summon.ringText(doc(8, "E1"), "DP-2", fa)
  var confDis = hf.flushAt(hf.queueLen() - 1)
  var fastNext = Summon.ringText(doc(9, "E1"), "DP-2", fb)
  check("same-epoch disabled observation survives kind err and confirms against disk",
        [confReq, confDis, fastNext, stateOf([fa, fb]), Summon.currentRing()].join("|"),
        "confirming|disabled|opened|DP-2:1|DP-3:0|9")

  // 2. MEDIUM-2: Raw escaped lone surrogates rejected in epoch & from; valid pairs & U+FFFD accepted.
  var from64 = repeat(String.fromCharCode(233), 32)
  var from66 = repeat(String.fromCharCode(233), 33)
  check("parse parity rejects lone surrogates and invalid from while accepting valid pairs and U+FFFD",
        [Summon.parse('{"summon":7,"epoch":"\\ud800"}') === null,
         Summon.parse('{"summon":7,"epoch":"\\udc00"}') === null,
         Summon.parse('{"summon":7,"epoch":"\\ud800\\u0041"}') === null,
         Summon.parse('{"summon":7,"epoch":"e2","from":"\\ud800"}') === null,
         Summon.parse('{"summon":7,"epoch":"e2","from":"\\udc00"}') === null,
         Summon.parse('{"summon":7,"from":"e1"}') === null,
         Summon.parse('{"summon":7,"epoch":"e1","from":"e1"}') === null,
         Summon.parse(doc(2, "e2", from66)) === null,
         Summon.parse(doc(2, "e2", from64)) !== null,
         Summon.parse(doc(2, "e2", "")) !== null,
         Summon.parse('{"summon":7,"epoch":"\\ud83d\\ude00"}') !== null,
         Summon.parse('{"summon":7,"epoch":"\\ufffd"}') !== null,
         Summon.parse('{"summon":7,"epoch":"e2","from":"\\ud83d\\ude00"}') !== null,
         Summon.parse('{"summon":7,"epoch":"e2","from":"\\ufffd"}') !== null].join("|"),
        "true|true|true|true|true|true|true|true|true|true|true|true|true|true")

  // 3. MEDIUM-3: All 32 MAX_SAFE_SUMMON rollover combinations preserve exact parity.
  var MAX = 9007199254740991
  var starts = ["E1", ""]
  var rollMismatches = []
  var rollTotal = 0
  for (var si = 0; si < starts.length; si++) {
    for (var so = 0; so < 2; so++) {
      for (var fc = 1; fc <= 4; fc++) {
        for (var skip = 0; skip < 2; skip++) {
          rollTotal += 1
          Summon.reset()
          var hr = makeHost(false)
          var ra = hr.makePanel("DP-2", true)
          var rb = hr.makePanel("DP-3", true)
          var startEp = starts[si]
          var startOpen = so === 1
          hr.setDisk(doc(MAX - 1, startEp))
          Summon.ringText(doc(MAX - 1, startEp), "DP-2", ra)
          Summon.ringText(doc(MAX - 1, startEp), "DP-2", rb)
          if (startOpen) ra.open()
          if (skip === 0) {
            hr.setDisk(doc(MAX, startEp))
            Summon.ringText(doc(MAX, startEp), "DP-2", ra)
          }
          var rolled = doc(fc, "E2", startEp)
          hr.setDisk(rolled)
          Summon.ringText(rolled, "DP-2", rb)
          var wantOpen = ((1 + fc) % 2 === 1) ? !startOpen : startOpen
          var gotOpen = ra.opened || rb.opened
          // Next increment on E2 must flip visibility cleanly.
          var nextDoc = doc(fc + 1, "E2", startEp)
          hr.setDisk(nextDoc)
          Summon.ringText(nextDoc, "DP-2", ra)
          var gotAfterNext = ra.opened || rb.opened
          if (gotOpen !== wantOpen || gotAfterNext !== !wantOpen
              || Summon.currentEpoch() !== "E2" || Summon.currentRing() !== fc + 1) {
            rollMismatches.push([startEp || "leg", so, fc, skip, gotOpen, wantOpen, gotAfterNext].join(":"))
          }
        }
      }
    }
  }
  check("all 32 rollover combinations preserve exact parity whether MAX is delivered or skipped",
        rollTotal + "|" + rollMismatches.length + (rollMismatches.length ? "|" + rollMismatches[0] : ""),
        "32|0")

  // 3b. Ordinary recreation without matching from uses new count alone (distinct from rollover).
  Summon.reset()
  var ho = makeHost(false)
  var oa = ho.makePanel("DP-2", true)
  ho.setDisk(doc(MAX - 1, "E1"))
  Summon.ringText(doc(MAX - 1, "E1"), "DP-2", oa)
  ho.setDisk(doc(1, "E2"))
  var recOpen = Summon.ringText(doc(1, "E2"), "DP-2", oa)
  ho.setDisk(doc(1, "E3", "E0"))
  var mismatchClose = Summon.ringText(doc(1, "E3", "E0"), "DP-2", oa)
  check("ordinary recreation without matching from toggles by new count alone",
        [recOpen, mismatchClose, oa.opened, Summon.currentEpoch(), Summon.currentRing()].join("|"),
        "opened|closed|false|E3|1")

  // 4. MEDIUM-4: Zero retained invalid payload string, teardown clears observer, and O(1) steady polls.
  Summon.reset()
  var hm = makeHost(false)
  var panels = []
  var settingsReads = 0
  for (var pi = 0; pi < 10; pi++) {
    var mp = hm.makePanel("DP-" + (pi + 1), true)
    Object.defineProperty(mp.service, "shelfSettings", {
      configurable: true,
      get: function () { settingsReads += 1; return { enabled: true } }
    })
    panels.push(mp)
  }
  hm.setDisk(doc(7, "E1"))
  Summon.ringText(doc(7, "E1"), "DP-1", panels[0])
  settingsReads = 0
  for (var dupRound = 0; dupRound < 2; dupRound++) {
    for (var pj = 0; pj < panels.length; pj++) {
      Summon.ringText(doc(7, "E1"), "DP-1", panels[pj])
    }
  }
  var steadyReads = settingsReads

  var seenInvalid = 0
  var hasObserverApi = typeof Summon.setInvalidObserver === "function"
  if (hasObserverApi) Summon.setInvalidObserver(function () { seenInvalid += 1 })
  var hugeBad = repeat("x", 1048576)
  var hugeRes = Summon.ringText(hugeBad, "DP-1", panels[0])
  var hugeEpoch = '{"summon":1,"epoch":"' + repeat("a", 65536) + '"}'
  var hugeEpRes = Summon.ringText(hugeEpoch, "DP-1", panels[0])
  hm.setDisk(doc(8, "E1"))
  var recoverRes = Summon.ringText(doc(8, "E1"), "DP-1", panels[0])
  for (var pk = 0; pk < panels.length; pk++) Summon.unregister(panels[pk])
  var afterUnregCount = Summon.registeredCount()
  var seenBefore = seenInvalid
  Summon.ringText("{still bad", "DP-1", null)
  check("no lastInvalid retention, observer cleared on last unregister, and 0 service reads on steady polls",
        [typeof Summon.lastInvalid === "undefined", hasObserverApi, steadyReads,
         hugeRes, hugeEpRes, recoverRes, afterUnregCount, seenBefore, seenInvalid].join("|"),
        "true|true|0|ignored|ignored|opened|0|2|2")
  SummonR6.run(check, stateOf)
}
