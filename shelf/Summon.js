.pragma library

// Shared summon.json ring coordinator across all monitor Panel instances in omarchy-shell.

var panels = []
var lastRing = -1
var lastEpoch = ""
var primedMissing = false
var sawMissing = false
var retiredEpochs = []
var legacyRetired = false
var MAX_RETIRED = 64

function clearState() {
  lastRing = -1
  lastEpoch = ""
  primedMissing = false
  sawMissing = false
  retiredEpochs = []
  legacyRetired = false
}

function register(panel, service, screenOf) {
  if (!panel) return
  for (var i = 0; i < panels.length; i++) {
    if (panels[i].panel === panel) {
      panels[i].service = service
      panels[i].screenOf = screenOf
      return
    }
  }
  panels.push({ panel: panel, service: service, screenOf: screenOf, seen: -1, missing: false })
}

function unregister(panel) {
  for (var i = panels.length - 1; i >= 0; i--) {
    if (panels[i].panel === panel) panels.splice(i, 1)
  }
  if (panels.length === 0) clearState()
}

function reset() {
  panels = []
  clearState()
}

function registeredCount() { return panels.length }
function currentRing() { return lastRing }
function currentEpoch() { return lastEpoch }

function screenOf(bar, panel, win) {
  var sources = [bar, panel, win]
  for (var i = 0; i < sources.length; i++) {
    var screen = sources[i] && sources[i].screen
    if (screen && screen.name) return String(screen.name)
  }
  return ""
}

function monitorName(monitor) {
  return monitor && monitor.name ? String(monitor.name) : ""
}

function isValidCount(n) {
  return typeof n === "number" && isFinite(n) && n >= 0 && Math.floor(n) === n
}

function parse(text) {
  var doc
  try { doc = JSON.parse(String(text || "")) } catch (e) { return null }
  if (!doc || typeof doc !== "object" || Array.isArray(doc) || !isValidCount(doc.summon)) return null
  var epoch = ""
  if (doc.epoch !== undefined) {
    if (typeof doc.epoch === "string" && doc.epoch.length > 0) epoch = doc.epoch
    else if (isValidCount(doc.epoch)) epoch = String(doc.epoch)
    else return null
  }
  return { count: doc.summon, epoch: epoch }
}

function findEntry(panel) {
  if (!panel) return null
  for (var i = 0; i < panels.length; i++) {
    if (panels[i].panel === panel) return panels[i]
  }
  return null
}

function markSequence(entry, count, clearOtherSeen) {
  for (var i = 0; i < panels.length; i++) {
    panels[i].missing = false
    if (clearOtherSeen && panels[i] !== entry) panels[i].seen = -1
  }
  if (entry) entry.seen = count
}

function isRetired(ep) {
  if (ep === "") return legacyRetired
  return retiredEpochs.indexOf(ep) >= 0
}

function retire(ep) {
  if (ep === "") {
    legacyRetired = true
    return
  }
  if (retiredEpochs.indexOf(ep) >= 0) return
  retiredEpochs.push(ep)
  if (retiredEpochs.length > MAX_RETIRED) retiredEpochs.shift()
}

// Prime baseline 0 on initial FileNotFound, or record deletion on a panel that already loaded a ring.
function missing(panel) {
  if (lastRing < 0) {
    lastRing = 0
    lastEpoch = ""
    primedMissing = true
    return true
  }
  var entry = findEntry(panel)
  if (entry) {
    if (entry.seen >= 0) entry.missing = true
  } else if (!primedMissing) {
    sawMissing = true
  }
  return false
}

function isEnabled(entry) {
  return !!entry && !!entry.service && !!entry.service.shelfSettings && entry.service.shelfSettings.enabled === true
}

function screenName(entry) {
  if (!entry || typeof entry.screenOf !== "function") return ""
  try {
    var name = entry.screenOf()
    return name ? String(name) : ""
  } catch (e) {
    return ""
  }
}

function pickTarget(enabled, focusedMonitor) {
  var raw = typeof focusedMonitor === "function" ? focusedMonitor() : focusedMonitor
  var want = raw ? String(raw) : ""
  if (want.length > 0) {
    for (var i = 0; i < enabled.length; i++) {
      if (screenName(enabled[i]) === want) return enabled[i]
    }
  }
  return enabled.length > 0 ? enabled[0] : null
}

function ringText(text, focusedMonitor, panel) {
  var parsed = parse(text)
  if (!parsed) return "ignored"
  return ring(parsed.count, focusedMonitor, panel, parsed.epoch)
}

// Handle a parsed ring count. Returns: "ignored", "primed", "stale", "disabled", "noop", "closed", "opened".
function ring(count, focusedMonitor, panel, epoch) {
  if (!isValidCount(count)) return "ignored"
  var ep = epoch === undefined || epoch === null ? ""
    : (typeof epoch === "string" ? epoch : (isValidCount(epoch) ? String(epoch) : null))
  if (ep === null) return "ignored"
  var entry = findEntry(panel)

  if (lastRing < 0) {
    lastRing = count
    lastEpoch = ep
    primedMissing = false
    sawMissing = false
    markSequence(entry, count, false)
    return "primed"
  }

  var delta = 0
  if (primedMissing) {
    primedMissing = false
    sawMissing = false
    lastEpoch = ep
    lastRing = count
    markSequence(entry, count, true)
    if (count === 0) return "primed"
    delta = count
  } else if (ep !== lastEpoch) {
    if (isRetired(ep)) return "stale"
    retire(lastEpoch)
    lastEpoch = ep
    lastRing = count
    sawMissing = false
    markSequence(entry, count, true)
    if (count === 0) return "primed"
    delta = count
  } else {
    var legacyReset = ep === "" && (
      ((entry ? entry.missing : sawMissing) && (count < lastRing || count === 1))
      || (!!entry && entry.seen === lastRing && count === 1 && count < lastRing)
    )
    if (legacyReset) {
      lastRing = count
      sawMissing = false
      markSequence(entry, count, true)
      if (count === 0) return "primed"
      delta = count
    } else if (count <= lastRing) {
      if (entry && count > entry.seen) entry.seen = count
      return "stale"
    } else {
      delta = count - lastRing
      lastRing = count
      sawMissing = false
      markSequence(entry, count, false)
    }
  }

  var live = panels.slice()
  var enabled = []
  for (var i = 0; i < live.length; i++) {
    if (live[i].panel && isEnabled(live[i])) enabled.push(live[i])
  }
  if (enabled.length === 0) return "disabled"
  if (delta % 2 === 0) return "noop"

  var open = []
  for (var j = 0; j < live.length; j++) {
    if (live[j].panel && live[j].panel.opened === true) open.push(live[j])
  }
  if (open.length > 0) {
    for (var k = 0; k < open.length; k++) {
      if (open[k].panel && open[k].panel.opened === true) open[k].panel.close()
    }
    return "closed"
  }

  var target = pickTarget(enabled, focusedMonitor)
  if (!target) return "disabled"
  target.panel.open()
  return "opened"
}
