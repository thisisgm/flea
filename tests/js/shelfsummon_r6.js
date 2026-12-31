.pragma library

.import "../../shelf/Summon.js" as Summon
.import "shelfsummon_r7.js" as SummonR7

// Round 6 regression coverage: unresolved confirmation after err/malformed reads,
// null-prototype __proto__ disabled tracking, and shadowed duplicate lone-surrogate rejection.
function run(check, stateOf) {
  function doc(count, epoch, from) {
    var parts = ['"summon":' + count]
    if (epoch) parts.push('"epoch":' + JSON.stringify(epoch))
    if (from !== undefined && from !== null) parts.push('"from":' + JSON.stringify(from))
    return "{" + parts.join(",") + "}"
  }

  function makeHost() {
    var active = null, disk = null, queue = []
    return {
      setDisk: function (text) { disk = text },
      queueLen: function () { return queue.length },
      flushAt: function (idx, kindOverride, textOverride) {
        if (idx < 0 || idx >= queue.length) return "empty"
        var job = queue.splice(idx, 1)[0]
        if (kindOverride) return Summon.confirm(job.panel, job.id, kindOverride, textOverride || "", job.focus)
        return disk === null
          ? Summon.confirm(job.panel, job.id, "missing", "", job.focus)
          : Summon.confirm(job.panel, job.id, "ok", disk, job.focus)
      },
      flushAll: function () {
        var out = []
        while (queue.length > 0) out.push(this.flushAt(0))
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
        Summon.register(p, svc, function () { return p.screenName }, function (id) {
          queue.push({ panel: p, id: id, focus: undefined })
        })
        return p
      }
    }
  }

  function failConfirm(h, mode) {
    return mode === "err" ? h.flushAt(0, "err") : h.flushAt(0, "ok", "{bad")
  }

  // 1a. HIGH-1: 32-case disabled matrix: delayed forward count after err or malformed confirm
  // must confirm against disk instead of advancing lastRing or clearing disabled E2/1.
  var starts = ["E1", ""]
  var failModes = ["err", "badjson"]
  var disTotal = 0, disFail = []
  for (var si = 0; si < starts.length; si++) {
    for (var so = 0; so < 2; so++) {
      for (var dc = 8; dc <= 9; dc++) {
        for (var sw = 0; sw < 2; sw++) {
          for (var fm = 0; fm < failModes.length; fm++) {
            disTotal += 1
            Summon.reset()
            var h = makeHost()
            var a = h.makePanel("DP-2", false), b = h.makePanel("DP-3", false)
            var first = sw ? b : a, second = sw ? a : b
            var startEp = starts[si], startOpen = so === 1
            h.setDisk(doc(7, startEp))
            Summon.ringText(doc(7, startEp), "DP-2", a)
            Summon.ringText(doc(7, startEp), "DP-2", b)
            if (startOpen) a.open()
            h.setDisk(doc(1, "E2"))
            Summon.ringText(doc(1, "E2"), "DP-2", first)
            var f1 = failConfirm(h, failModes[fm])
            // Delayed forward count arrives while still disabled after inconclusive confirm.
            var delayedRes = Summon.ringText(doc(dc, startEp), "DP-2", second)
            a.service.shelfSettings.enabled = true
            b.service.shelfSettings.enabled = true
            var pollRes = Summon.ringText(doc(1, "E2"), "DP-2", first)
            var fl = h.flushAll()
            var confRes = fl[fl.length - 1]
            var dupRes = Summon.ringText(doc(1, "E2"), "DP-2", second)
            var openAfter1 = a.opened || b.opened
            h.setDisk(doc(2, "E2"))
            var nextRes = Summon.ringText(doc(2, "E2"), "DP-2", first)
            var openAfter2 = a.opened || b.opened
            var wantNext = startOpen ? "closed" : "opened"
            if (f1 !== "ignored" || delayedRes !== "confirming" || pollRes !== "confirming"
                || confRes !== "disabled" || dupRes !== "stale" || openAfter1 !== startOpen
                || nextRes !== wantNext || openAfter2 !== !startOpen
                || Summon.currentEpoch() !== "E2" || Summon.currentRing() !== 2) {
              disFail.push([startEp || "leg", so, dc, sw, failModes[fm], delayedRes, confRes, nextRes].join(":"))
            }
          }
        }
      }
    }
  }
  check("all 32 disabled delayed-forward-after-err/malformed cases preserve disabled E2/1 and flip on E2/2",
        disTotal + "|" + disFail.length + (disFail.length ? "|" + disFail[0] : ""), "32|0")

  // 1b. HIGH-1: 32-case enabled-throughout matrix: delayed forward count after err/malformed
  // checks disk E2/1 instead of fast-path toggling at 8/9 and inverting E2/1 and E2/2.
  var enTotal = 0, enFail = []
  for (var esi = 0; esi < starts.length; esi++) {
    for (var eso = 0; eso < 2; eso++) {
      for (var edc = 8; edc <= 9; edc++) {
        for (var esw = 0; esw < 2; esw++) {
          for (var efm = 0; efm < failModes.length; efm++) {
            enTotal += 1
            Summon.reset()
            var he = makeHost()
            var ea = he.makePanel("DP-2", true), eb = he.makePanel("DP-3", true)
            var efirst = esw ? eb : ea, esecond = esw ? ea : eb
            var estartEp = starts[esi], estartOpen = eso === 1
            he.setDisk(doc(7, estartEp))
            Summon.ringText(doc(7, estartEp), "DP-2", ea)
            Summon.ringText(doc(7, estartEp), "DP-2", eb)
            if (estartOpen) ea.open()
            he.setDisk(doc(1, "E2"))
            Summon.ringText(doc(1, "E2"), "DP-2", efirst)
            var ef1 = failConfirm(he, failModes[efm])
            var edelayed = Summon.ringText(doc(edc, estartEp), "DP-2", esecond)
            var econf = he.flushAll().join(",")
            var edup = Summon.ringText(doc(1, "E2"), "DP-2", efirst)
            var eopen1 = ea.opened || eb.opened
            he.setDisk(doc(2, "E2"))
            var enext = Summon.ringText(doc(2, "E2"), "DP-2", esecond)
            var eopen2 = ea.opened || eb.opened
            var want1 = estartOpen ? "closed" : "opened"
            var want2 = estartOpen ? "opened" : "closed"
            if (ef1 !== "ignored" || edelayed !== "confirming" || econf !== want1
                || edup !== "stale" || eopen1 !== !estartOpen || enext !== want2 || eopen2 !== estartOpen
                || Summon.currentEpoch() !== "E2" || Summon.currentRing() !== 2) {
              enFail.push([estartEp || "leg", eso, edc, esw, failModes[efm], edelayed, econf, enext].join(":"))
            }
          }
        }
      }
    }
  }
  check("all 32 enabled delayed-forward-after-err/malformed cases confirm disk E2/1 without inverting E2/2",
        enTotal + "|" + enFail.length + (enFail.length ? "|" + enFail[0] : ""), "32|0")

  // 1c. HIGH-1: Genuine E1/8 or legacy 8 on disk after err/malformed confirms cleanly and advances to 8.
  var genTotal = 0, genFail = []
  for (var gsi = 0; gsi < starts.length; gsi++) {
    for (var gso = 0; gso < 2; gso++) {
      for (var gsw = 0; gsw < 2; gsw++) {
        for (var gfm = 0; gfm < failModes.length; gfm++) {
          genTotal += 1
          Summon.reset()
          var hg = makeHost()
          var ga = hg.makePanel("DP-2", true), gb = hg.makePanel("DP-3", true)
          var gfirst = gsw ? gb : ga, gsecond = gsw ? ga : gb
          var gstartEp = starts[gsi], gstartOpen = gso === 1
          hg.setDisk(doc(7, gstartEp))
          Summon.ringText(doc(7, gstartEp), "DP-2", ga)
          Summon.ringText(doc(7, gstartEp), "DP-2", gb)
          if (gstartOpen) ga.open()
          Summon.ringText(doc(1, "E2"), "DP-2", gfirst)
          failConfirm(hg, failModes[gfm])
          // Disk genuinely holds start/8 (no E2/1 on disk).
          hg.setDisk(doc(8, gstartEp))
          var g8Req = Summon.ringText(doc(8, gstartEp), "DP-2", gsecond)
          var g8Conf = hg.flushAll().join(",")
          var gopen8 = ga.opened || gb.opened
          hg.setDisk(doc(9, gstartEp))
          var g9 = Summon.ringText(doc(9, gstartEp), "DP-2", gfirst)
          var gopen9 = ga.opened || gb.opened
          var gwant8 = gstartOpen ? "closed" : "opened"
          var gwant9 = gstartOpen ? "opened" : "closed"
          if (g8Req !== "confirming" || g8Conf !== gwant8 || gopen8 !== !gstartOpen
              || g9 !== gwant9 || gopen9 !== gstartOpen
              || Summon.currentEpoch() !== gstartEp || Summon.currentRing() !== 9) {
            genFail.push([gstartEp || "leg", gso, gsw, failModes[gfm], g8Req, g8Conf, g9].join(":"))
          }
        }
      }
    }
  }
  check("all 16 genuine E1/8 and legacy-8 outcomes after err/malformed confirm cleanly and advance",
        genTotal + "|" + genFail.length + (genFail.length ? "|" + genFail[0] : ""), "16|0")

  // 2. MEDIUM-2: Null-prototype disabledObs.epochs handles __proto__, constructor, toString on first use, clear, and reuse.
  function runSpecialEpochCycle(epName) {
    try {
      Summon.reset()
      var hp = makeHost()
      var pa = hp.makePanel("DP-2", false), pb = hp.makePanel("DP-3", false)
      hp.setDisk(doc(7, "E1"))
      Summon.ringText(doc(7, "E1"), "DP-2", pa)
      Summon.ringText(doc(7, "E1"), "DP-2", pb)
      hp.setDisk(doc(1, epName))
      var req1 = Summon.ringText(doc(1, epName), "DP-2", pa)
      pa.service.shelfSettings.enabled = true; pb.service.shelfSettings.enabled = true
      var c1 = hp.flushAll().join(",")
      var s1 = Summon.ringText(doc(1, epName), "DP-2", pb)
      hp.setDisk(doc(2, epName))
      var o1 = Summon.ringText(doc(2, epName), "DP-2", pa)
      // Clear already ran; switch away, disable again, and reuse the exact same epoch name.
      hp.setDisk(doc(1, "E3"))
      Summon.ringText(doc(1, "E3"), "DP-2", pa)
      hp.flushAll()
      pa.service.shelfSettings.enabled = false; pb.service.shelfSettings.enabled = false
      hp.setDisk(doc(1, epName))
      var req2 = Summon.ringText(doc(1, epName), "DP-2", pb)
      pa.service.shelfSettings.enabled = true; pb.service.shelfSettings.enabled = true
      var c2 = hp.flushAll().join(",")
      hp.setDisk(doc(2, epName))
      var o2 = Summon.ringText(doc(2, epName), "DP-2", pa)
      return [req1, c1, s1, o1, req2, c2, o2, stateOf([pa, pb]), Summon.currentEpoch(), Summon.currentRing()].join("|")
    } catch (e) {
      return "THREW:" + String(e)
    }
  }

  check("__proto__ epoch records, clears, and reuses disabled observations without throwing",
        runSpecialEpochCycle("__proto__"),
        "confirming|disabled|stale|opened|confirming|disabled|opened|DP-2:1|DP-3:0|__proto__|2")
  check("constructor and toString epochs record, clear, and reuse disabled observations cleanly",
        runSpecialEpochCycle("constructor") + " / " + runSpecialEpochCycle("toString"),
        "confirming|disabled|stale|opened|confirming|disabled|opened|DP-2:1|DP-3:0|constructor|2 / confirming|disabled|stale|opened|confirming|disabled|opened|DP-2:1|DP-3:0|toString|2")

  // 3. MEDIUM-3: Raw lone-surrogate rejection parity on shadowed duplicate JSON fields in both orders.
  var badShadowed = [
    '{"summon":1,"epoch":"\\ud800","epoch":"E2"}',
    '{"summon":1,"epoch":"E2","epoch":"\\ud800"}',
    '{"summon":1,"epoch":"\\udc00","epoch":"E2"}',
    '{"summon":1,"epoch":"E2","epoch":"\\udc00"}',
    '{"summon":1,"epoch":"E2","from":"\\udc00","from":"E0"}',
    '{"summon":1,"epoch":"E2","from":"E0","from":"\\udc00"}',
    '{"summon":1,"epoch":"E2","from":"\\ud800","from":"E0"}',
    '{"summon":1,"epoch":"E2","from":"E0","from":"\\ud800"}',
    '{"summon":1,"epoch":"\\\\\\ud800","epoch":"E2"}',
    '{"summon":1,"epoch":"\\"\\ud800","epoch":"E2"}'
  ]
  var badOk = 0
  for (var bi = 0; bi < badShadowed.length; bi++) {
    if (Summon.parse(badShadowed[bi]) === null) badOk += 1
  }
  check("shadowed raw lone surrogates rejected in both duplicate-field orders for epoch and from",
        badOk + "/" + badShadowed.length, badShadowed.length + "/" + badShadowed.length)

  var okShadowed = [
    ['{"summon":1,"epoch":"\\\\ud800","epoch":"E2"}', "E2", null],
    ['{"summon":1,"epoch":"E2","epoch":"\\\\ud800"}', "\\ud800", null],
    ['{"summon":1,"epoch":"E2","from":"\\\\udc00","from":"E0"}', "E2", "E0"],
    ['{"summon":1,"epoch":"E2","from":"E0","from":"\\\\udc00"}', "E2", "\\udc00"],
    ['{"summon":1,"epoch":"\\ud83d\\ude00","epoch":"E2"}', "E2", null],
    ['{"summon":1,"epoch":"E2","epoch":"\\uD83D\\uDE00"}', "\uD83D\uDE00", null],
    ['{"summon":1,"epoch":"E2","from":"\\ud83d\\ude00","from":"E0"}', "E2", "E0"],
    ['{"summon":1,"epoch":"E2","from":"E0","from":"\\ud83d\\ude00"}', "E2", "\uD83D\uDE00"],
    ['{"summon":1,"epoch":"\\ufffd","epoch":"E2"}', "E2", null],
    ['{"summon":1,"epoch":"E2","epoch":"\\ufffd"}', "\uFFFD", null],
    ['{"summon":1,"epoch":"E2","from":"\\ufffd","from":"E0"}', "E2", "E0"],
    ['{"summon":1,"epoch":"E2","from":"E0","from":"\\ufffd"}', "E2", "\uFFFD"]
  ]
  var goodOk = 0
  for (var gi = 0; gi < okShadowed.length; gi++) {
    var gp = Summon.parse(okShadowed[gi][0])
    if (gp && gp.count === 1 && gp.epoch === okShadowed[gi][1] && gp.from === okShadowed[gi][2]) goodOk += 1
  }
  check("escaped backslashes, valid surrogate pairs, and U+FFFD accepted in both duplicate-field orders",
        goodOk + "/" + okShadowed.length, okShadowed.length + "/" + okShadowed.length)

  // End-to-end ringText check on both audit payloads leaves E1/6 untouched and E1/7 opens cleanly.
  Summon.reset()
  var hs = makeHost()
  var sa = hs.makePanel("DP-2", true), sb = hs.makePanel("DP-3", true)
  hs.setDisk(doc(6, "E1"))
  Summon.ringText(doc(6, "E1"), "DP-2", sa)
  Summon.ringText(doc(6, "E1"), "DP-2", sb)
  var rBad1 = Summon.ringText('{"summon":1,"epoch":"\\ud800","epoch":"E2"}', "DP-2", sa)
  var rBad2 = Summon.ringText('{"summon":1,"epoch":"E2","from":"\\udc00","from":"E0"}', "DP-2", sb)
  var stillPend = Summon.pendingConfirm()
  hs.setDisk(doc(7, "E1"))
  var rGood = Summon.ringText(doc(7, "E1"), "DP-2", sa)
  check("ringText ignores shadowed lone surrogates without mutating state and next E1/7 opens",
        [rBad1, rBad2, stillPend, rGood, stateOf([sa, sb]), Summon.currentEpoch(), Summon.currentRing()].join("|"),
        "ignored|ignored|0|opened|DP-2:1|DP-3:0|E1|7")
  SummonR7.run(check, stateOf)
}
