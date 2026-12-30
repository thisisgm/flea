.pragma library

// Process-wide coordinator for summon.json rings across all monitor Panel instances.
// One Panel and one ShelfService live on each monitor in omarchy-shell; without this shared
// registry, every monitor handles the same ring independently and a toggle with one card open
// closes it on that monitor while opening another on the other monitor.

var panels = []
var lastRing = -1

// Register a live monitor panel. Idempotent so re-registering the same panel never duplicates it.
function register(panel, service, screenOf) {
  if (!panel) {
    return
  }
  for (var i = 0; i < panels.length; i++) {
    if (panels[i].panel === panel) {
      panels[i].service = service
      panels[i].screenOf = screenOf
      return
    }
  }
  panels.push({ panel: panel, service: service, screenOf: screenOf })
}

// Unregister a panel on destruction. Dropping the last panel resets the baseline so disabling and
// re-enabling the plugin inside the same shell process cleanly re-primes from summon.json.
function unregister(panel) {
  for (var i = panels.length - 1; i >= 0; i--) {
    if (panels[i].panel === panel) {
      panels.splice(i, 1)
    }
  }
  if (panels.length === 0) {
    lastRing = -1
  }
}

// Test helper: clear all registered panels and reset the ring watermark.
function reset() {
  panels = []
  lastRing = -1
}

function registeredCount() {
  return panels.length
}

function currentRing() {
  return lastRing
}

// Extract the screen name for one Panel instance from its bar, panel, or enclosing Quickshell window.
function screenOf(bar, panel, win) {
  var screen = (bar && bar.screen) || (panel && panel.screen) || (win && win.screen)
  return screen && screen.name ? String(screen.name) : ""
}

// Extract the focused monitor name from a HyprlandMonitor object when available.
function monitorName(monitor) {
  return monitor && monitor.name ? String(monitor.name) : ""
}

// Prime the baseline to 0 when summon.json is absent on initial load (FileNotFound).
// Never resets an established baseline (>= 0), so later polls or transient errors never replay a ring.
function missing() {
  if (lastRing < 0) {
    lastRing = 0
    return true
  }
  return false
}

function isEnabled(entry) {
  if (!entry || !entry.service || !entry.service.shelfSettings) {
    return false
  }
  return entry.service.shelfSettings.enabled === true
}

function screenName(entry) {
  if (!entry || typeof entry.screenOf !== "function") {
    return ""
  }
  try {
    var name = entry.screenOf()
    return name ? String(name) : ""
  } catch (e) {
    return ""
  }
}

function pickTarget(enabled, focusedMonitor) {
  var want = focusedMonitor ? String(focusedMonitor) : ""
  if (want.length > 0) {
    for (var i = 0; i < enabled.length; i++) {
      if (screenName(enabled[i]) === want) {
        return enabled[i]
      }
    }
  }
  return enabled.length > 0 ? enabled[0] : null
}

// Handle a parsed ring count from summon.json.
// Returns one of: "ignored", "primed", "stale", "disabled", "closed", "opened".
function ring(count, focusedMonitor) {
  if (typeof count !== "number" || !isFinite(count) || count < 0) {
    return "ignored"
  }
  if (lastRing < 0) {
    lastRing = count
    return "primed"
  }
  if (count <= lastRing) {
    return "stale"
  }
  lastRing = count

  var live = panels.slice()
  var enabled = []
  for (var i = 0; i < live.length; i++) {
    if (live[i].panel && isEnabled(live[i])) {
      enabled.push(live[i])
    }
  }
  if (enabled.length === 0) {
    return "disabled"
  }

  var open = []
  for (var j = 0; j < live.length; j++) {
    if (live[j].panel && live[j].panel.opened === true) {
      open.push(live[j])
    }
  }
  if (open.length > 0) {
    for (var k = 0; k < open.length; k++) {
      if (open[k].panel && open[k].panel.opened === true) {
        open[k].panel.close()
      }
    }
    return "closed"
  }

  var target = pickTarget(enabled, focusedMonitor)
  if (!target) {
    return "disabled"
  }
  target.panel.open()
  return "opened"
}
