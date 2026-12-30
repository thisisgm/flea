.pragma library

.import "../../shelf/Summon.js" as Summon
.import "shelfsummon_r5.js" as SummonR5

// Round 4 regression coverage: pending-safe forward rings + coalescing, UTF-8 byte-length and
// safe-integer parity, and disabled-at-observation context preservation across async confirmation.
function run(check, makeDiskHost, stateOf) {
  function doc(count, epoch) {
    return epoch ? ('{"summon":' + count + ',"epoch":"' + epoch + '"}') : ('{"summon":' + count + '}')
  }

  function repeat(str, n) {
    var out = ""
    for (var i = 0; i < n; i++) out += str
    return out
  }

  // 1a. HIGH-1: Delayed forward count (8 or E1/8) while replacement (1 or E3/1) is confirming
  // must produce identical final visibility and exact open/close counts in both completion orders
  // across all 16 (startEpoch x nextEpoch x panelOrder x startOpen) combinations.
  function runPendingForward(startEpoch, nextEpoch, swapPanels, startOpen, delayedBeforeFlush) {
    Summon.reset()
    var h = makeDiskHost(true)
    var a = h.makePanel("DP-2", true)
    var b = h.makePanel("DP-3", true)
    var first = swapPanels ? b : a
    var second = swapPanels ? a : b
    h.setDisk(doc(7, startEpoch))
    Summon.ringText(doc(7, startEpoch), "DP-2", a)
    Summon.ringText(doc(7, startEpoch), "DP-2", b)
    if (startOpen) a.open()
    var opens0 = a.opens + b.opens
    var closes0 = a.closes + b.closes

    h.setDisk(doc(1, nextEpoch))
    var rReset = Summon.ringText(doc(1, nextEpoch), "DP-2", first)
    var rDelayed
    if (delayedBeforeFlush) {
      rDelayed = Summon.ringText(doc(8, startEpoch), "DP-2", second)
      h.flushAll()
    } else {
      h.flushAll()
      rDelayed = Summon.ringText(doc(8, startEpoch), "DP-2", second)
      h.flushAll()
    }
    var openAfter1 = a.opened || b.opened
    var opensAfter1 = (a.opens + b.opens) - opens0
    var closesAfter1 = (a.closes + b.closes) - closes0

    // Duplicate poll of 1 and flush must not cause an extra toggle.
    Summon.ringText(doc(1, nextEpoch), "DP-2", first)
    h.flushAll()

    // Next press 2 and flush must toggle cleanly back to initial visibility.
    h.setDisk(doc(2, nextEpoch))
    Summon.ringText(doc(2, nextEpoch), "DP-2", second)
    h.flushAll()

    var finalOpen = a.opened || b.opened
    var opensDelta = (a.opens + b.opens) - opens0
    var closesDelta = (a.closes + b.closes) - closes0
    return [rReset, rDelayed, openAfter1, opensAfter1, closesAfter1,
            finalOpen, opensDelta, closesDelta, Summon.currentEpoch(), Summon.currentRing()].join("|")
  }

  var starts = ["", "E1"]
  var nexts = ["", "E3"]
  var mismatches = []
  var totalPairs = 0
  for (var si = 0; si < starts.length; si++) {
    for (var ni = 0; ni < nexts.length; ni++) {
      for (var sw = 0; sw < 2; sw++) {
        for (var so = 0; so < 2; so++) {
          totalPairs += 1
          var startOpen = so === 1
          var want = ["confirming", "confirming", !startOpen, startOpen ? 0 : 1, startOpen ? 1 : 0,
                      startOpen, 1, 1, nexts[ni], 2].join("|")
          var ordA = runPendingForward(starts[si], nexts[ni], sw === 1, startOpen, true)
          var ordB = runPendingForward(starts[si], nexts[ni], sw === 1, startOpen, false)
          if (ordA !== want || ordB !== want) {
            mismatches.push([starts[si] || "leg", nexts[ni] || "leg", sw, so, ordA, ordB].join(":"))
          }
        }
      }
    }
  }
  check("delayed forward count during pending reset matches across both orders in all 16 combinations",
        totalPairs + "|" + mismatches.length + (mismatches.length ? "|" + mismatches[0] : ""),
        "16|0")

  // 1b. HIGH-1: Alternating identical ambiguous reads from A and B coalesce without starvation.
  Summon.reset()
  var hc = makeDiskHost(true)
  var ca = hc.makePanel("DP-2", true)
  var cb = hc.makePanel("DP-3", true)
  hc.setDisk('{"summon":7,"epoch":"E1"}')
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", ca)
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", cb)
  hc.setDisk('{"summon":1,"epoch":"E2"}')
  var allConfirming = true
  for (var k = 0; k < 50; k++) {
    if (Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", ca) !== "confirming") allConfirming = false
    if (Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", cb) !== "confirming") allConfirming = false
  }
  var queuedCount = hc.pendingCount()
  var firstFlush = hc.flushOne()
  check("100 alternating identical ambiguous reads coalesce to 1 confirm and open without starvation",
        [allConfirming, queuedCount, firstFlush, Summon.currentEpoch(), Summon.currentRing(), stateOf([ca, cb])].join("|"),
        "true|1|opened|E2|1|DP-2:1|DP-3:0")

  // Alternating identical missing() calls also coalesce into one confirmation without starvation.
  hc.setDisk(null)
  for (var mk = 0; mk < 10; mk++) {
    Summon.missing(ca)
    Summon.missing(cb)
  }
  check("alternating missing() calls coalesce into 1 confirm and reset cleanly",
        [hc.pendingCount(), hc.flushOne(), Summon.currentRing(), Summon.currentEpoch()].join("|"),
        "1|reset|0|")

  // 2a. HIGH-2: UTF-8 byte-length parity (32x U+00E9 = 64 bytes accepted; 33x U+00E9 = 66 bytes rejected)
  // plus 3-byte, 4-byte surrogate pairs, lone surrogates, and confirmation-path non-mutation.
  Summon.reset()
  var hu = makeDiskHost(false)
  var ua = hu.makePanel("DP-2", true)
  var ub = hu.makePanel("DP-3", true)
  var e32 = repeat(String.fromCharCode(233), 32)
  var e33 = repeat(String.fromCharCode(233), 33)
  var c21 = repeat("\u20ac", 21)
  var c22 = repeat("\u20ac", 22)
  var a16 = repeat("\ud800\udc00", 16)
  var a17 = repeat("\ud800\udc00", 17)
  hu.setDisk('{"summon":6,"epoch":"E1"}')
  Summon.ringText('{"summon":6,"epoch":"E1"}', "DP-2", ua)
  Summon.ringText('{"summon":6,"epoch":"E1"}', "DP-2", ub)

  hu.setDisk(doc(1, e33))
  var bad33Ring = Summon.ringText(doc(1, e33), "DP-2", ua)
  var bad33Direct = Summon.ring(1, "DP-2", ua, e33)
  // Trigger confirmation path while disk holds the 66-byte UTF-8 epoch; active E1/6 must stay intact.
  var bad33Confirm = Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", ua)
  hu.setDisk('{"summon":6,"epoch":"E1"}')
  var restoreE1 = Summon.ringText('{"summon":6,"epoch":"E1"}', "DP-2", ua)
  hu.setDisk('{"summon":7,"epoch":"E1"}')
  var nextE1 = Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", ua)
  hu.setDisk(doc(1, e32))
  var ok32Close = Summon.ringText(doc(1, e32), "DP-2", ua)
  check("UTF-8 64-byte epoch is accepted and 66-byte epoch is rejected in parse, ring, and confirm",
        [Summon.parse(doc(1, e32)) !== null, Summon.parse(doc(1, e33)) === null,
         Summon.parse(doc(1, c21)) !== null, Summon.parse(doc(1, c22)) === null,
         Summon.parse(doc(1, a16)) !== null, Summon.parse(doc(1, a17)) === null,
         Summon.parse('{"summon":1,"epoch":"\\ud800"}') === null,
         Summon.parse('{"summon":1,"epoch":"\\udc00"}') === null,
         bad33Ring, bad33Direct, bad33Confirm, restoreE1, nextE1, ok32Close,
         Summon.currentEpoch() === e32, ua.opened].join("|"),
        "true|true|true|true|true|true|true|true|ignored|ignored|ignored|stale|opened|closed|true|false")

  // 2b. HIGH-2: Safe-integer parity (9007199254740991 accepted + epoch rollover; 9007199254740992 rejected).
  Summon.reset()
  var hn = makeDiskHost(false)
  var na = hn.makePanel("DP-2", true)
  hn.setDisk('{"summon":9007199254740991,"epoch":"Emax"}')
  var primeMax = Summon.ringText('{"summon":9007199254740991,"epoch":"Emax"}', "DP-2", na)
  hn.setDisk('{"summon":9007199254740992,"epoch":"Emax"}')
  var badOver = Summon.ringText('{"summon":9007199254740992,"epoch":"Emax"}', "DP-2", na)
  var badOverConfirm = Summon.ringText('{"summon":1,"epoch":"Eprobe"}', "DP-2", na)
  hn.setDisk('{"summon":1,"epoch":"Erot"}')
  var rotOpen = Summon.ringText('{"summon":1,"epoch":"Erot"}', "DP-2", na)
  check("MAX_SAFE_INTEGER primes and rotates to fresh epoch 1 while MAX_SAFE_INTEGER+1 is rejected",
        [Summon.parse('{"summon":9007199254740991,"epoch":"Emax"}') !== null,
         Summon.parse('{"summon":9007199254740992,"epoch":"Emax"}') === null,
         primeMax, badOver, badOverConfirm, rotOpen,
         Summon.currentEpoch(), Summon.currentRing(), na.opened].join("|"),
        "true|true|primed|ignored|ignored|opened|Erot|1|true")

  // 3. MEDIUM-3: Disabled press observed before re-enable must NOT replay when confirmation completes,
  // while a distinct newer enabled increment toggles normally.
  Summon.reset()
  var hd = makeDiskHost(true)
  var da = hd.makePanel("DP-2", false)
  var db = hd.makePanel("DP-3", false)
  hd.setDisk('{"summon":7,"epoch":"E1"}')
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", da)
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", db)
  hd.setDisk('{"summon":1,"epoch":"E2"}')
  var reqDis = Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", da)
  da.service.shelfSettings.enabled = true
  db.service.shelfSettings.enabled = true
  var confDis = hd.flushOne()
  var dupAfter = Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", db)
  var closedState = stateOf([da, db])
  var ringAfterDis = Summon.currentRing()
  hd.setDisk('{"summon":2,"epoch":"E2"}')
  var nextEnabled = Summon.ringText('{"summon":2,"epoch":"E2"}', "DP-2", da)
  check("disabled press confirmed after re-enable consumes without replay and next press opens",
        [reqDis, confDis, dupAfter, closedState, Summon.currentEpoch(), ringAfterDis,
         nextEnabled, Summon.currentRing(), stateOf([da, db])].join("|"),
        "confirming|disabled|stale|DP-2:0|DP-3:0|E2|1|opened|2|DP-2:1|DP-3:0")

  // 3b. Distinct newer enabled press arriving on disk before disabled E2/1 confirms toggles once (delta 1).
  Summon.reset()
  var hd2 = makeDiskHost(true)
  var d2a = hd2.makePanel("DP-2", false)
  var d2b = hd2.makePanel("DP-3", false)
  hd2.setDisk('{"summon":7,"epoch":"E1"}')
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", d2a)
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", d2b)
  hd2.setDisk('{"summon":1,"epoch":"E2"}')
  Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", d2a)
  d2a.service.shelfSettings.enabled = true
  d2b.service.shelfSettings.enabled = true
  hd2.setDisk('{"summon":2,"epoch":"E2"}')
  var newerOpen = hd2.flushOne()
  check("distinct newer enabled press E2/2 on disk after disabled E2/1 observation opens cleanly",
        [newerOpen, Summon.currentEpoch(), Summon.currentRing(), stateOf([d2a, d2b])].join("|"),
        "opened|E2|2|DP-2:1|DP-3:0")

  // 3c. Unplugging the confirming panel preserves disabled-at-observation context on handoff.
  Summon.reset()
  var hd3 = makeDiskHost(true)
  var d3a = hd3.makePanel("DP-2", false)
  var d3b = hd3.makePanel("DP-3", false)
  hd3.setDisk('{"summon":7,"epoch":"E1"}')
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", d3a)
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", d3b)
  hd3.setDisk('{"summon":1,"epoch":"E2"}')
  Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", d3a)
  Summon.unregister(d3a)
  d3b.service.shelfSettings.enabled = true
  var handoffDis = hd3.flushAll().join(",")
  check("monitor unplug handoff preserves disabled-at-observation context without replay",
        [handoffDis, Summon.currentEpoch(), Summon.currentRing(), d3b.opened].join("|"),
        "stale,disabled|E2|1|false")

  SummonR5.run(check, stateOf)
}
