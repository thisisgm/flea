.pragma library

.import "../../shelf/Summon.js" as Summon
.import "shelfsummon_r4.js" as SummonR4

// Round 3 regression coverage: delayed legacy snapshots, legacy recovery after named epochs,
// unseen older epoch rejection in both orders, async confirmation handoff, and strict schema parity.
function run(check, makeDiskHost, stateOf) {
  function repeat(ch, n) {
    var out = ""
    for (var i = 0; i < n; i++) out += ch
    return out
  }

  // 1a. Delayed legacy 7 after missing(A) -> recreated 1 must NOT restore watermark 7 (both orders).
  function runDelayedLegacy(skipMissing, deliver2First) {
    Summon.reset()
    var h = makeDiskHost(false)
    var a = h.makePanel("DP-2", true)
    var b = h.makePanel("DP-3", true)
    h.setDisk('{"summon":7}')
    Summon.ringText('{"summon":7}', "DP-2", a)
    Summon.ringText('{"summon":7}', "DP-2", b)
    if (!skipMissing) {
      h.setDisk(null)
      Summon.missing(a)
    }
    h.setDisk('{"summon":1}')
    var r1 = Summon.ringText('{"summon":1}', "DP-2", a)
    var rLate7 = Summon.ringText('{"summon":7}', "DP-2", b)
    var rLate8 = Summon.ringText('{"summon":8}', "DP-2", b)
    var ringAfterLate = Summon.currentRing()
    h.setDisk('{"summon":2}')
    var first2 = deliver2First === "B" ? b : a
    var second2 = deliver2First === "B" ? a : b
    var r2a = Summon.ringText('{"summon":2}', "DP-2", first2)
    var r2b = Summon.ringText('{"summon":2}', "DP-2", second2)
    return [r1, rLate7, rLate8, ringAfterLate, r2a, r2b, stateOf([a, b]), Summon.currentRing()].join("|")
  }

  check("delayed legacy 7 after missing(A) and recreated 1 never locks out 2 (A then B)",
        runDelayedLegacy(false, "A"), "opened|stale|stale|1|closed|stale|DP-2:0|DP-3:0|2")
  check("delayed legacy 7 after missing(A) and recreated 1 never locks out 2 (B then A)",
        runDelayedLegacy(false, "B"), "opened|stale|stale|1|closed|stale|DP-2:0|DP-3:0|2")
  check("delayed legacy 7 after fast replacement skipping missing(A) never locks out 2",
        runDelayedLegacy(true, "B"), "opened|stale|stale|1|closed|stale|DP-2:0|DP-3:0|2")

  // 1a-reverse. Delayed legacy 7 arriving right after missing(A) when disk already holds recreated 1.
  Summon.reset()
  var hRev = makeDiskHost(false)
  var ra = hRev.makePanel("DP-2", true)
  var rb = hRev.makePanel("DP-3", true)
  hRev.setDisk('{"summon":7}')
  Summon.ringText('{"summon":7}', "DP-2", ra)
  Summon.ringText('{"summon":7}', "DP-2", rb)
  hRev.setDisk(null)
  Summon.missing(ra)
  hRev.setDisk('{"summon":1}')
  var revLate7 = Summon.ringText('{"summon":7}', "DP-2", rb)
  var revA1 = Summon.ringText('{"summon":1}', "DP-2", ra)
  hRev.setDisk('{"summon":2}')
  var revB2 = Summon.ringText('{"summon":2}', "DP-2", rb)
  check("delayed legacy 7 arriving before recreated 1 confirms disk 1 and closes on 2",
        [revLate7, revA1, revB2, stateOf([ra, rb]), Summon.currentRing()].join("|"),
        "opened|stale|closed|DP-2:0|DP-3:0|2")

  // 1b. Legacy recovery after named epoch (both via missing(A,B) and via direct replacement).
  function runLegacyAfterNamed(withMissing, reverseOrder) {
    Summon.reset()
    var h = makeDiskHost(false)
    var a = h.makePanel("DP-2", true)
    var b = h.makePanel("DP-3", true)
    h.setDisk('{"summon":7}')
    Summon.ringText('{"summon":7}', "DP-2", a)
    Summon.ringText('{"summon":7}', "DP-2", b)
    h.setDisk('{"summon":1,"epoch":"E1"}')
    var openE1 = Summon.ringText('{"summon":1,"epoch":"E1"}', "DP-2", a)
    Summon.ringText('{"summon":1,"epoch":"E1"}', "DP-2", b)
    if (withMissing) {
      h.setDisk(null)
      Summon.missing(a)
      Summon.missing(b)
    }
    var p1 = reverseOrder ? b : a
    var p2 = reverseOrder ? a : b
    h.setDisk('{"summon":1}')
    var l1 = Summon.ringText('{"summon":1}', "DP-2", p1)
    h.setDisk('{"summon":2}')
    var l2 = Summon.ringText('{"summon":2}', "DP-2", p2)
    h.setDisk('{"summon":8}')
    var l8 = Summon.ringText('{"summon":8}', "DP-2", p1)
    h.setDisk('{"summon":9}')
    var l9 = Summon.ringText('{"summon":9}', "DP-2", p2)
    return [openE1, l1, l2, l8, l9, Summon.currentEpoch(), Summon.currentRing(), stateOf([a, b])].join("|")
  }

  check("recreated legacy file after E1 and missing(A,B) recovers on 1, 2, 8, 9 (A then B)",
        runLegacyAfterNamed(true, false), "opened|closed|opened|noop|closed||9|DP-2:0|DP-3:0")
  check("recreated legacy file after E1 and missing(A,B) recovers on 1, 2, 8, 9 (B then A)",
        runLegacyAfterNamed(true, true), "opened|closed|opened|noop|closed||9|DP-2:0|DP-3:0")
  check("fast legacy replacement after E1 without missing recovers cleanly",
        runLegacyAfterNamed(false, false), "opened|closed|opened|noop|closed||9|DP-2:0|DP-3:0")

  // 2. Unseen older epoch E2/1 arriving after E3/1 (and before E3/1) must NOT retire live E3.
  function runUnseenEpoch(order) {
    Summon.reset()
    var h = makeDiskHost(false)
    var a = h.makePanel("DP-2", true)
    var b = h.makePanel("DP-3", true)
    h.setDisk('{"summon":7,"epoch":"E1"}')
    Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", a)
    Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", b)
    // File was replaced twice: E1/7 -> E2/1 -> E3/1; disk now holds E3/1.
    h.setDisk('{"summon":1,"epoch":"E3"}')
    var rFirst, rSecond
    if (order === "E3_first") {
      rFirst = Summon.ringText('{"summon":1,"epoch":"E3"}', "DP-3", a)
      rSecond = Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-2", b)
    } else {
      rFirst = Summon.ringText('{"summon":1,"epoch":"E2"}', "DP-3", b)
      rSecond = Summon.ringText('{"summon":1,"epoch":"E3"}', "DP-2", a)
    }
    var rDup = Summon.ringText('{"summon":1,"epoch":"E3"}', "DP-2", a)
    h.setDisk('{"summon":2,"epoch":"E3"}')
    var r2 = Summon.ringText('{"summon":2,"epoch":"E3"}', "DP-2", b)
    h.setDisk('{"summon":3,"epoch":"E3"}')
    var r3 = Summon.ringText('{"summon":3,"epoch":"E3"}', "DP-2", a)
    return [rFirst, rSecond, rDup, r2, r3, Summon.currentEpoch(), Summon.currentRing(), stateOf([a, b])].join("|")
  }

  check("unseen older epoch E2/1 after E3/1 cannot retire live E3",
        runUnseenEpoch("E3_first"), "opened|stale|stale|closed|opened|E3|3|DP-2:1|DP-3:0")
  check("unseen older epoch E2/1 before E3/1 confirms live E3 on disk and stays healthy",
        runUnseenEpoch("E2_first"), "opened|stale|stale|closed|opened|E3|3|DP-2:1|DP-3:0")

  // 2b. Async confirmation: delayed E2/1 arriving while A's E3/1 confirm is in flight + unplug handoff.
  Summon.reset()
  var ha = makeDiskHost(true)
  var aa = ha.makePanel("DP-2", true)
  var ab = ha.makePanel("DP-3", true)
  var focusCalls = 0
  var lazyFocus = function () { focusCalls += 1; return "DP-3" }
  ha.setDisk('{"summon":7,"epoch":"E1"}')
  Summon.ringText('{"summon":7,"epoch":"E1"}', lazyFocus, aa)
  Summon.ringText('{"summon":7,"epoch":"E1"}', lazyFocus, ab)
  ha.setDisk('{"summon":1,"epoch":"E3"}')
  var c1 = Summon.ringText('{"summon":1,"epoch":"E3"}', lazyFocus, aa)
  var c2 = Summon.ringText('{"summon":1,"epoch":"E2"}', lazyFocus, ab)
  var focusBeforeFlush = focusCalls
  var f1 = ha.flushOne()
  var f2 = ha.flushOne()
  ha.setDisk('{"summon":2,"epoch":"E3"}')
  var afterAsyncClose = Summon.ringText('{"summon":2,"epoch":"E3"}', lazyFocus, ab)
  check("async confirm supersedes older job, evaluates focus lazily once on open, and closes on E3/2",
        [c1, c2, focusBeforeFlush, f1, f2, focusCalls, afterAsyncClose, Summon.currentEpoch(), stateOf([aa, ab])].join("|"),
        "confirming|confirming|0|stale|opened|1|closed|E3|DP-2:0|DP-3:0")

  // 2c. Unplugging the panel running an in-flight confirmation hands it off to a surviving panel.
  ha.setDisk('{"summon":1,"epoch":"E4"}')
  var cHandoff = Summon.ringText('{"summon":1,"epoch":"E4"}', lazyFocus, ab)
  Summon.unregister(ab)
  var handoffRes = ha.flushAll().join(",")
  check("unregistering the confirming panel hands off pending confirmation to a surviving panel",
        [cHandoff, handoffRes, Summon.currentEpoch(), aa.opened].join("|"),
        "confirming|stale,opened|E4|true")

  // 3. Strict schema parity in Summon.parse and Summon.ringText (reject before any state mutation).
  Summon.reset()
  var hs = makeDiskHost(false)
  var sa = hs.makePanel("DP-2", true)
  var sb = hs.makePanel("DP-3", true)
  hs.setDisk('{"summon":7,"epoch":"E1"}')
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", sa)
  Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", sb)
  var overlong = '{"summon":1,"epoch":"' + repeat("a", 65) + '"}'
  var maxLen = '{"summon":1,"epoch":"' + repeat("a", 64) + '"}'
  var badInt = Summon.ringText('{"summon":1,"epoch":123}', "DP-2", sa)
  var badSchema = Summon.ringText('{"schemaVersion":999,"summon":0}', "DP-2", sb)
  var badOverlong = Summon.ringText(overlong, "DP-2", sa)
  var badBool = Summon.ringText('{"summon":1,"epoch":true}', "DP-2", sa)
  var badExtra = Summon.ringText('{"summon":1,"epoch":"E2","extra":1}', "DP-2", sa)
  var badDirectInt = Summon.ring(1, "DP-2", sa, 123)
  var badDirectNull = Summon.ring(1, "DP-2", sa, null)
  var intactAfterBad = Summon.currentEpoch() + ":" + Summon.currentRing() + ":" + stateOf([sa, sb])
  var e1Same = Summon.ringText('{"summon":7,"epoch":"E1"}', "DP-2", sa)
  hs.setDisk('{"summon":8,"epoch":"E1"}')
  var e1Open = Summon.ringText('{"summon":8,"epoch":"E1"}', "DP-2", sa)
  hs.setDisk('{"summon":9,"epoch":"E1"}')
  var e1Close = Summon.ringText('{"summon":9,"epoch":"E1"}', "DP-2", sb)
  check("strict schema rejects integer epoch, foreign keys, and overlong epoch without mutating active E1",
        [badInt, badSchema, badOverlong, badBool, badExtra, badDirectInt, badDirectNull,
         Summon.parse(maxLen) !== null, Summon.parse(overlong) === null,
         intactAfterBad, e1Same, e1Open, e1Close, stateOf([sa, sb])].join("|"),
        "ignored|ignored|ignored|ignored|ignored|ignored|ignored|true|true|E1:7:DP-2:0|DP-3:0|stale|opened|closed|DP-2:0|DP-3:0")

  // 3b. Invalid document encountered during a fresh confirm read leaves active epoch untouched.
  hs.setDisk('{"schemaVersion":999,"summon":0}')
  var badConfirm = Summon.ringText('{"summon":1,"epoch":"E9"}', "DP-2", sa)
  hs.setDisk('{"summon":10,"epoch":"E1"}')
  var recoverAfterBadConfirm = Summon.ringText('{"summon":10,"epoch":"E1"}', "DP-2", sa)
  check("invalid document read during confirmation leaves active E1 intact for next press",
        [badConfirm, recoverAfterBadConfirm, Summon.currentEpoch(), Summon.currentRing(), sa.opened].join("|"),
        "ignored|opened|E1|10|true")

  SummonR4.run(check, makeDiskHost, stateOf)
}
