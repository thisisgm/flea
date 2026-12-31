.pragma library

.import "../../shelf/Model.js" as Shelf
.import "../../shelf/Summon.js" as Summon
.import "shelfsummon_seq.js" as SummonSeq

// Issue #1133: multi-monitor summon coordination and missing summon.json startup prime.
function run(check) {
  // Simulates Omarchy's shared popup host: opening one panel synchronously closes any other open panel.
  function makeHost() {
    var active = null
    return {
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
            if (active && active !== p) {
              active.opened = false
            }
            active = p
            p.opened = true
          },
          close: function () {
            p.closes += 1
            if (active === p) {
              active = null
            }
            p.opened = false
          },
          toggle: function () {
            p.opened ? p.close() : p.open()
          }
        }
        Summon.register(p, svc, function () { return p.screenName })
        return p
      }
    }
  }

  function stateOf(panels) {
    return panels.map(function (p) { return p.screenName + ":" + (p.opened ? "1" : "0") }).join("|")
  }

  // 1. Exact #1133 two-monitor toggle loop: both delivery orders, popup host side effect, missing summon.json prime.
  Summon.reset()
  var host = makeHost()
  var dp2 = host.makePanel("DP-2", true)
  var dp3 = host.makePanel("DP-3", true)
  check("first FileNotFound primes baseline 0 and a second FileNotFound is a no-op",
        Summon.missing() + "|" + Summon.missing() + "|" + Summon.currentRing(), "true|false|0")

  // Ring 1: DP-2 and DP-3 both fire; focused is DP-3 so ONLY DP-3 opens.
  var r1a = Summon.ring(1, "DP-3")
  var r1b = Summon.ring(1, "DP-3")
  check("ring 1 from fresh missing summon.json opens exactly one panel on focused monitor",
        r1a + "|" + r1b + "|" + stateOf([dp2, dp3]) + "|" + dp2.opens + "," + dp3.opens,
        "opened|stale|DP-2:0|DP-3:1|0,1")

  // Ring 2: closed monitor DP-2 delivers FIRST, then open monitor DP-3. Both must end closed.
  var r2a = Summon.ring(2, "DP-2")
  var r2b = Summon.ring(2, "DP-2")
  check("ring 2 delivered by closed monitor first closes the open panel and opens nothing",
        r2a + "|" + r2b + "|" + stateOf([dp2, dp3]) + "|" + dp2.opens + "," + dp3.closes,
        "closed|stale|DP-2:0|DP-3:0|0,1")

  // Ring 3: DP-3 delivers first, focused is DP-2 so ONLY DP-2 opens.
  var r3a = Summon.ring(3, "DP-2")
  var r3b = Summon.ring(3, "DP-2")
  check("ring 3 opens the newly focused monitor once",
        r3a + "|" + r3b + "|" + stateOf([dp2, dp3]) + "|" + dp2.opens + "," + dp3.opens,
        "opened|stale|DP-2:1|DP-3:0|1,1")

  // Ring 4: open monitor DP-2 delivers FIRST, then closed monitor DP-3. Both must end closed.
  var r4a = Summon.ring(4, "DP-3")
  var r4b = Summon.ring(4, "DP-3")
  check("ring 4 delivered by open monitor first closes it and second monitor does not reopen",
        r4a + "|" + r4b + "|" + stateOf([dp2, dp3]), "closed|stale|DP-2:0|DP-3:0")

  // Manual open via bar mark on DP-3, then summon toggle from DP-2 closes DP-3.
  dp3.toggle()
  var r5a = Summon.ring(5, "DP-2")
  var r5b = Summon.ring(5, "DP-2")
  check("summon toggle closes a card that was opened by clicking the bar mark on another monitor",
        r5a + "|" + r5b + "|" + stateOf([dp2, dp3]), "closed|stale|DP-2:0|DP-3:0")

  // 2. Startup with pre-existing summon.json {"summon":7}, corrupt JSON, and stale out-of-order ring.
  Summon.reset()
  var h2 = makeHost()
  var m1 = h2.makePanel("DP-2", true)
  var m2 = h2.makePanel("DP-3", true)
  check("pre-existing summon count 7 primes on first monitor and is stale on second without opening",
        Summon.ring(7, "DP-2") + "|" + Summon.ring(7, "DP-3") + "|" + stateOf([m1, m2]),
        "primed|stale|DP-2:0|DP-3:0")
  check("FileNotFound or corrupt readings never reset an established baseline",
        Summon.missing() + "|" + Summon.ring(Shelf.ringsOf("{oh no"), "DP-2") + "|"
        + Summon.ring(Shelf.ringsOf('{"summon":null}'), "DP-2") + "|"
        + Summon.ring(null, "DP-2") + "|" + Summon.currentRing() + "|" + stateOf([m1, m2]),
        "false|ignored|ignored|ignored|7|DP-2:0|DP-3:0")
  check("ring 8 opens once and an out-of-order stale ring 7 or duplicate 8 does nothing",
        Summon.ring(8, "") + "|" + Summon.ring(7, "") + "|" + Summon.ring(8, "") + "|" + stateOf([m1, m2]),
        "opened|stale|stale|DP-2:1|DP-3:0")

  // 3. Single monitor and three monitors with focused selection and deterministic fallback.
  Summon.reset()
  var h1 = makeHost()
  var solo = h1.makePanel("eDP-1", true)
  Summon.missing()
  check("single monitor toggles open then closed cleanly",
        Summon.ring(1, "eDP-1") + "|" + solo.opened + "|" + Summon.ring(2, "eDP-1") + "|" + solo.opened,
        "opened|true|closed|false")

  Summon.reset()
  var h3 = makeHost()
  var a = h3.makePanel("DP-1", true)
  var b = h3.makePanel("DP-2", true)
  var c = h3.makePanel("DP-3", true)
  Summon.missing()
  check("three monitors open only the focused monitor and close cleanly across all three",
        Summon.ring(1, "DP-3") + "|" + Summon.ring(1, "DP-1") + "|" + Summon.ring(1, "DP-2")
        + "|" + stateOf([a, b, c]) + "|" + Summon.ring(2, "DP-1") + "|" + Summon.ring(2, "DP-2")
        + "|" + Summon.ring(2, "DP-3") + "|" + stateOf([a, b, c]),
        "opened|stale|stale|DP-1:0|DP-2:0|DP-3:1|closed|stale|stale|DP-1:0|DP-2:0|DP-3:0")
  check("unknown focused monitor falls back deterministically to the first enabled panel",
        Summon.ring(3, "HDMI-A-1") + "|" + stateOf([a, b, c]), "opened|DP-1:1|DP-2:0|DP-3:0")

  // 4. Master switch disabled, partial enablement, hot-unplug, and all-unregistered reset.
  Summon.ring(4, "")
  a.service.shelfSettings.enabled = false
  b.service.shelfSettings.enabled = false
  c.service.shelfSettings.enabled = false
  check("disabled master switch ignores rings while advancing watermark so re-enable does not replay",
        Summon.ring(5, "DP-2") + "|" + Summon.currentRing() + "|" + stateOf([a, b, c]),
        "disabled|5|DP-1:0|DP-2:0|DP-3:0")
  b.service.shelfSettings.enabled = true
  check("re-enabling does not replay stale ring 5 and partial enablement picks the enabled monitor",
        Summon.ring(5, "DP-1") + "|" + Summon.ring(6, "DP-1") + "|" + stateOf([a, b, c]),
        "stale|opened|DP-1:0|DP-2:1|DP-3:0")

  Summon.unregister(b)
  a.service.shelfSettings.enabled = true
  check("unregistering a destroyed monitor preserves watermark and leaves surviving monitor working",
        Summon.registeredCount() + "|" + Summon.currentRing() + "|" + Summon.ring(7, "DP-1") + "|" + a.opened,
        "2|6|opened|true")
  Summon.unregister(a)
  Summon.unregister(c)
  check("unregistering the last panel resets watermark so plugin reload re-primes cleanly",
        Summon.registeredCount() + "|" + Summon.currentRing(), "0|-1")

  // 5. Screen and focused-monitor extraction helpers.
  check("screenOf reads bar screen, then panel screen, then window screen, else empty",
        [Summon.screenOf({ screen: { name: "DP-2" } }, { screen: { name: "DP-3" } }, { screen: { name: "eDP-1" } }),
         Summon.screenOf({}, { screen: { name: "DP-3" } }, { screen: { name: "eDP-1" } }),
         Summon.screenOf(null, null, { screen: { name: "eDP-1" } }),
         Summon.screenOf(null, null, null)].join("|"),
        "DP-2|DP-3|eDP-1|")
  check("monitorName reads a HyprlandMonitor name safely",
        Summon.monitorName({ name: "DP-3" }) + "|" + Summon.monitorName(null) + "|" + Summon.monitorName({}),
        "DP-3||")
  SummonSeq.run(check, makeHost, stateOf)
  Summon.reset()
}
