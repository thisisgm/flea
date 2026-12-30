.pragma library

.import "../../shelf/Summon.js" as Summon

// Round 7 regression coverage: RFC 8259 number grammar, underflow-to-zero parity,
// and exact MAX_DEPTH = 32 nesting parity with src/jsondoc_parse.rs and src/persistdoc.rs.
function run(check, stateOf) {
  function doc(count, epoch, from) {
    var parts = ['"summon":' + count]
    if (epoch) parts.push('"epoch":' + JSON.stringify(epoch))
    if (from !== undefined && from !== null) parts.push('"from":' + JSON.stringify(from))
    return "{" + parts.join(",") + "}"
  }

  function rep(str, n) {
    var out = ""
    for (var i = 0; i < n; i++) out += str
    return out
  }

  function makeHost() {
    var active = null, disk = null, queue = []
    return {
      setDisk: function (text) { disk = text },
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

  function runInvalidMatrix(payloads) {
    var total = 0, bad = []
    for (var pi = 0; pi < payloads.length; pi++) {
      for (var ri = 0; ri < 2; ri++) {
        for (var oi = 0; oi < 2; oi++) {
          total += 1
          Summon.reset()
          var h = makeHost()
          var a = h.makePanel("DP-2", true), b = h.makePanel("DP-3", true)
          var startOpen = oi === 1, useConfirm = ri === 1
          h.setDisk(doc(7, "E1"))
          Summon.ringText(doc(7, "E1"), "DP-2", a)
          Summon.ringText(doc(7, "E1"), "DP-2", b)
          if (startOpen) a.open()

          var resBad
          if (!useConfirm) {
            resBad = Summon.ringText(payloads[pi], "DP-2", a)
          } else {
            Summon.ringText(doc(1, "E2"), "DP-2", a)
            resBad = h.flushAt(0, "ok", payloads[pi])
          }
          var keptState = Summon.currentEpoch() === "E1" && Summon.currentRing() === 7
            && (a.opened || b.opened) === startOpen

          h.setDisk(doc(8, "E1"))
          var r8 = Summon.ringText(doc(8, "E1"), "DP-2", b)
          var c8 = useConfirm ? h.flushAll().join(",") : r8
          var open8 = a.opened || b.opened
          h.setDisk(doc(9, "E1"))
          var r9 = Summon.ringText(doc(9, "E1"), "DP-2", a)
          var open9 = a.opened || b.opened
          var want8 = startOpen ? "closed" : "opened"
          var want9 = startOpen ? "opened" : "closed"
          var reqOk = useConfirm ? (r8 === "confirming") : (r8 === want8)
          if (resBad !== "ignored" || !keptState || !reqOk || c8 !== want8 || open8 !== !startOpen
              || r9 !== want9 || open9 !== startOpen
              || Summon.currentEpoch() !== "E1" || Summon.currentRing() !== 9) {
            bad.push([pi, ri, oi, resBad, r8, c8, r9, Summon.currentRing()].join(":"))
          }
        }
      }
    }
    return total + "|" + bad.length + (bad.length ? "|" + bad[0] : "")
  }

  // 1a. HIGH-1: RFC 8259 malformed numbers, underflow-to-zero, and shadowed invalid numbers rejected.
  var badNums = [
    '{"summon":99.,"epoch":"E1"}',
    '{"summon":99.e0,"epoch":"E1"}',
    '{"summon":0.,"epoch":"E1"}',
    '{"summon":-0.,"epoch":"E1"}',
    '{"summon":.5,"epoch":"E1"}',
    '{"summon":.0,"epoch":"E1"}',
    '{"summon":-.5,"epoch":"E1"}',
    '{"summon":+1,"epoch":"E1"}',
    '{"summon":01,"epoch":"E1"}',
    '{"summon":-01,"epoch":"E1"}',
    '{"summon":1e,"epoch":"E1"}',
    '{"summon":1e+,"epoch":"E1"}',
    '{"summon":1e-,"epoch":"E1"}',
    '{"summon":9007199254740991.,"epoch":"E1"}',
    '{"summon":1e-400,"epoch":"E1"}',
    '{"summon":-1e-400,"epoch":"E1"}',
    '{"summon":2.4e-324,"epoch":"E1"}',
    '{"summon":0.' + rep("0", 400) + '1,"epoch":"E1"}',
    '{"summon":1e400,"epoch":"E1"}',
    '{"summon":1,"epoch":99.,"epoch":"E1"}',
    '{"summon":1,"epoch":99.e0,"epoch":"E1"}',
    '{"summon":1,"epoch":.5,"epoch":"E1"}',
    '{"summon":1,"epoch":1e-400,"epoch":"E1"}',
    '{"summon":99.,"summon":99,"epoch":"E1"}'
  ]
  var badNumOk = 0
  for (var ni = 0; ni < badNums.length; ni++) {
    if (Summon.parse(badNums[ni]) === null) badNumOk += 1
  }
  check("Summon.parse rejects malformed RFC 8259 numbers, underflow-to-zero, and shadowed bad numbers",
        badNumOk + "/" + badNums.length, badNums.length + "/" + badNums.length)

  // 1b. HIGH-1: Valid RFC 8259 numbers, zero exponents, subnormal shadowed value, and strings with dots accepted.
  var goodNums = [
    ['{"summon":99.0,"epoch":"E1"}', 99, "E1"],
    ['{"summon":99e0,"epoch":"E1"}', 99, "E1"],
    ['{"summon":0,"epoch":"E1"}', 0, "E1"],
    ['{"summon":-0,"epoch":"E1"}', 0, "E1"],
    ['{"summon":0.0,"epoch":"E1"}', 0, "E1"],
    ['{"summon":0e0,"epoch":"E1"}', 0, "E1"],
    ['{"summon":0e-400,"epoch":"E1"}', 0, "E1"],
    ['{"summon":0.0e-400,"epoch":"E1"}', 0, "E1"],
    ['{"summon":0e400,"epoch":"E1"}', 0, "E1"],
    ['{"summon":1,"epoch":2.5e-324,"epoch":"E1"}', 1, "E1"],
    ['{"summon":99,"epoch":"a.99..1e-400","from":"0.5."}', 99, "a.99..1e-400"]
  ]
  var goodNumOk = 0
  for (var gi = 0; gi < goodNums.length; gi++) {
    var gp = Summon.parse(goodNums[gi][0])
    if (gp && gp.count === goodNums[gi][1] && gp.epoch === goodNums[gi][2]) goodNumOk += 1
  }
  check("Summon.parse accepts valid 99.0, 99e0, zero exponents, shadowed subnormal, and dotted strings",
        goodNumOk + "/" + goodNums.length, goodNums.length + "/" + goodNums.length)

  // 1c. HIGH-1: End-to-end 16-case matrix (direct + confirm, open + closed) preserves E1/7 and needsConfirm.
  check("malformed and underflowing payloads ignored in direct and confirm paths without locking out E1/8",
        runInvalidMatrix([
          '{"summon":99.,"epoch":"E1"}',
          '{"summon":99.e0,"epoch":"E1"}',
          '{"summon":9007199254740991.,"epoch":"E1"}',
          '{"summon":1e-400,"epoch":"E1"}'
        ]),
        "16|0")

  // 1d. HIGH-1: Startup 1e-400 is ignored, then E1/1 primes and E1/2 opens.
  Summon.reset()
  var hs = makeHost()
  var sa = hs.makePanel("DP-2", true), sb = hs.makePanel("DP-3", true)
  var r0 = Summon.ringText('{"summon":1e-400,"epoch":"E1"}', "DP-2", sa)
  var ringAfter0 = Summon.currentRing()
  var r1 = Summon.ringText(doc(1, "E1"), "DP-2", sa)
  var r2 = Summon.ringText(doc(2, "E1"), "DP-2", sb)
  check("startup 1e-400 is ignored before E1/1 primes and E1/2 opens",
        [r0, ringAfter0, r1, r2, stateOf([sa, sb]), Summon.currentRing()].join("|"),
        "ignored|-1|primed|opened|DP-2:1|DP-3:0|2")

  // 2a. MEDIUM-2: Exact MAX_DEPTH = 32 boundary accepted vs rejected cases.
  var okDepth = [
    '{"summon":99,"epoch":' + rep("[", 30) + "0" + rep("]", 30) + ',"epoch":"E1"}',
    '{"epoch":' + rep("[", 30) + "0" + rep("]", 30) + ',"epoch":"E1","summon":99}',
    '{"summon":' + rep("[", 30) + "0" + rep("]", 30) + ',"summon":99,"epoch":"E1"}',
    '{"summon":99,"epoch":"E1","from":' + rep("[", 30) + "0" + rep("]", 30) + ',"from":"E0"}',
    '{"summon":99,"epoch":' + rep("[", 31) + rep("]", 31) + ',"epoch":"E1"}',
    '{"summon":99,"epoch":' + rep("[", 31) + " \n\t\r " + rep("]", 31) + ',"epoch":"E1"}',
    '{"summon":99,"epoch":' + rep('{"a":', 30) + "{}" + rep("}", 30) + ',"epoch":"E1"}',
    '{"summon":99,"epoch":"' + rep("[", 40) + rep("]", 40) + '","epoch":"E1"}',
    '{"summon":99,"epoch":"\\"' + rep("[", 40) + rep("]", 40) + '","epoch":"E1"}',
    '{"summon":1,"summon":99,"epoch":"E0","epoch":"E1"}'
  ]
  var okDepthCount = 0
  for (var od = 0; od < okDepth.length; od++) {
    var odp = Summon.parse(okDepth[od])
    if (odp && odp.count === 99 && odp.epoch === "E1") okDepthCount += 1
  }
  check("MAX_DEPTH boundary accepts 30-array scalar, 31-empty containers, string brackets, and valid duplicates",
        okDepthCount + "/" + okDepth.length, okDepth.length + "/" + okDepth.length)

  var badDepth = [
    '{"summon":99,"epoch":' + rep("[", 31) + "0" + rep("]", 31) + ',"epoch":"E1"}',
    '{"epoch":' + rep("[", 31) + "0" + rep("]", 31) + ',"epoch":"E1","summon":99}',
    '{"summon":' + rep("[", 31) + "0" + rep("]", 31) + ',"summon":99,"epoch":"E1"}',
    '{"summon":99,"epoch":"E1","from":' + rep("[", 31) + "0" + rep("]", 31) + ',"from":"E0"}',
    '{"summon":99,"epoch":' + rep("[", 32) + rep("]", 32) + ',"epoch":"E1"}',
    '{"summon":99,"epoch":' + rep('{"a":', 31) + "{}" + rep("}", 31) + ',"epoch":"E1"}',
    '{"summon":99,"epoch":' + rep('{"a":', 30) + '{"b":0}' + rep("}", 30) + ',"epoch":"E1"}',
    '{"summon":99,"epoch":' + rep('{"a":', 15) + rep("[", 16) + "0" + rep("]", 16) + rep("}", 15) + ',"epoch":"E1"}'
  ]
  var badDepthCount = 0
  for (var bd = 0; bd < badDepth.length; bd++) {
    if (Summon.parse(badDepth[bd]) === null) badDepthCount += 1
  }
  check("MAX_DEPTH boundary rejects 31-array scalar, 32-empty arrays, and depth-32 objects in all positions",
        badDepthCount + "/" + badDepth.length, badDepth.length + "/" + badDepth.length)

  // 2b. MEDIUM-2: End-to-end direct and confirmation matrix at depth 32 + epoch-switch refusal + depth-31 accept.
  check("depth-32 shadowed payloads rejected in direct and confirm paths without mutating E1/7",
        runInvalidMatrix([
          '{"summon":99,"epoch":' + rep("[", 31) + "0" + rep("]", 31) + ',"epoch":"E1"}',
          '{"epoch":' + rep("[", 31) + "0" + rep("]", 31) + ',"epoch":"E1","summon":99}',
          '{"summon":99,"epoch":' + rep("[", 32) + rep("]", 32) + ',"epoch":"E1"}'
        ]),
        "12|0")

  Summon.reset()
  var hd = makeHost()
  var da = hd.makePanel("DP-2", true), db = hd.makePanel("DP-3", true)
  hd.setDisk(doc(6, "E1"))
  Summon.ringText(doc(6, "E1"), "DP-2", da)
  Summon.ringText(doc(6, "E1"), "DP-2", db)
  var swReq = Summon.ringText(doc(1, "E2"), "DP-2", da)
  var swBad = hd.flushAt(0, "ok", '{"summon":1,"epoch":' + rep("[", 31) + "0" + rep("]", 31) + ',"epoch":"E2"}')
  var ok30 = '{"summon":7,"epoch":' + rep("[", 30) + "0" + rep("]", 30) + ',"epoch":"E1"}'
  hd.setDisk(ok30)
  var r7Req = Summon.ringText(ok30, "DP-2", db)
  var r7Conf = hd.flushAll().join(",")
  check("epoch-switch depth-32 confirm is ignored and valid depth-31 E1/7 confirms and opens cleanly",
        [swReq, swBad, r7Req, r7Conf, stateOf([da, db]), Summon.currentEpoch(), Summon.currentRing()].join("|"),
        "confirming|ignored|confirming|opened|DP-2:1|DP-3:0|E1|7")
}
