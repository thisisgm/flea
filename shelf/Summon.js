.pragma library

// Shared summon.json ring coordinator across all monitor Panel instances in omarchy-shell.

var MAX_EPOCH_LEN = 64
var panels = []
var lastRing = -1
var lastEpoch = ""
var primedMissing = false
var seqGen = 0
var confirmSeq = 0
var pending = null
var pendingResult = null
var invalidReads = 0
var missingReads = 0
var confirmedMissings = 0

function clearState() {
  lastRing = -1; lastEpoch = ""; primedMissing = false; seqGen = 0; pending = null; pendingResult = null
}

function register(panel, service, screenOf, confirmBell) {
  if (!panel) return
  var cb = typeof confirmBell === "function" ? confirmBell : null
  for (var i = 0; i < panels.length; i++) {
    if (panels[i].panel === panel) {
      panels[i].service = service; panels[i].screenOf = screenOf; panels[i].confirm = cb
      return
    }
  }
  panels.push({ panel: panel, service: service, screenOf: screenOf, confirm: cb })
}

function unregister(panel) {
  for (var i = panels.length - 1; i >= 0; i--) {
    if (panels[i].panel === panel) panels.splice(i, 1)
  }
  if (panels.length === 0) { clearState(); return }
  if (pending && pending.panel === panel) {
    var focus = pending.focus
    pending = null
    requestConfirm(null, focus)
  }
}

function reset() {
  panels = []; clearState()
  confirmSeq = 0; invalidReads = 0; missingReads = 0; confirmedMissings = 0
}

function registeredCount() { return panels.length }
function currentRing() { return lastRing }
function currentEpoch() { return lastEpoch }
function pendingConfirm() { return pending ? pending.id : 0 }
function invalidCount() { return invalidReads }
function missingCount() { return missingReads }
function confirmedMissingCount() { return confirmedMissings }

function screenOf(bar, panel, win) {
  var sources = [bar, panel, win]
  for (var i = 0; i < sources.length; i++) {
    var screen = sources[i] && sources[i].screen
    if (screen && screen.name) return String(screen.name)
  }
  return ""
}

function monitorName(monitor) { return monitor && monitor.name ? String(monitor.name) : "" }

function isValidCount(n) {
  return typeof n === "number" && isFinite(n) && n >= 0 && n <= 9007199254740991 && Math.floor(n) === n
}

function isValidEpoch(ep) {
  return typeof ep === "string" && ep.length > 0 && ep.length <= MAX_EPOCH_LEN
}

function parse(text) {
  var doc
  try { doc = JSON.parse(String(text || "")) } catch (e) { return null }
  if (!doc || typeof doc !== "object" || Array.isArray(doc)) return null
  var keys = Object.keys(doc)
  if (keys.length < 1 || keys.length > 2) return null
  for (var i = 0; i < keys.length; i++) {
    if (keys[i] !== "summon" && keys[i] !== "epoch") return null
  }
  if (!Object.prototype.hasOwnProperty.call(doc, "summon") || !isValidCount(doc.summon)) return null
  var epoch = ""
  if (Object.prototype.hasOwnProperty.call(doc, "epoch")) {
    if (!isValidEpoch(doc.epoch)) return null
    epoch = doc.epoch
  }
  return { count: doc.summon, epoch: epoch }
}

function pickConfirmRunner(panel) {
  var fallback = null
  for (var i = 0; i < panels.length; i++) {
    if (!panels[i].confirm) continue
    if (panel && panels[i].panel === panel) return panels[i]
    if (!fallback) fallback = panels[i]
  }
  return fallback
}

function requestConfirm(panel, focusedMonitor) {
  confirmSeq += 1
  var id = confirmSeq
  var runner = pickConfirmRunner(panel)
  pending = { id: id, panel: runner ? runner.panel : null, focus: focusedMonitor }
  pendingResult = null
  if (!runner) return "confirming"
  runner.confirm(id)
  if (!pending || pending.id !== id) {
    var res = pendingResult
    pendingResult = null
    return res
  }
  return "confirming"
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

function applyDelta(delta, focusedMonitor) {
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

// Prime baseline 0 on initial FileNotFound, or confirm deletion against a fresh ordered read.
function missing(panel, focusedMonitor) {
  missingReads += 1
  if (lastRing < 0) {
    lastRing = 0; lastEpoch = ""; primedMissing = true; seqGen = 1
    return true
  }
  if (primedMissing && lastRing === 0 && lastEpoch === "") return false
  requestConfirm(panel, focusedMonitor === undefined ? null : focusedMonitor)
  return false
}

function confirmText(panel, id, text, focusedMonitor) { return confirm(panel, id, "ok", text, focusedMonitor) }
function confirmMissing(panel, id) { return confirm(panel, id, "missing", "", null) }

// Apply the authoritative result of a fresh ordered disk read for pending.id.
function confirm(panel, id, kind, text, focusedMonitor) {
  if (!id || !pending || id !== pending.id) return "stale"
  var focus = focusedMonitor !== undefined && focusedMonitor !== null ? focusedMonitor : pending.focus
  pending = null
  function finish(res) { pendingResult = res; return res }

  if (kind === "missing") {
    confirmedMissings += 1
    if (lastRing < 0 || !primedMissing || lastRing !== 0 || lastEpoch !== "") {
      lastRing = 0; lastEpoch = ""; primedMissing = true; seqGen += 1
      return finish("reset")
    }
    return finish("missing")
  }
  if (kind !== "ok") return finish("ignored")

  var parsed = parse(text)
  if (!parsed) { invalidReads += 1; return finish("ignored") }
  var count = parsed.count
  var ep = parsed.epoch

  if (lastRing < 0) {
    lastRing = count; lastEpoch = ep; primedMissing = false; seqGen += 1
    return finish("primed")
  }

  var delta = 0
  if (primedMissing || ep !== lastEpoch || (ep === "" && count < lastRing)) {
    primedMissing = false; lastEpoch = ep; lastRing = count; seqGen += 1
    if (count === 0) return finish("primed")
    delta = count
  } else if (count <= lastRing) {
    return finish("stale")
  } else {
    delta = count - lastRing
    lastRing = count
  }
  return finish(applyDelta(delta, focus))
}

function ringText(text, focusedMonitor, panel) {
  var parsed = parse(text)
  if (!parsed) { invalidReads += 1; return "ignored" }
  return ring(parsed.count, focusedMonitor, panel, parsed.epoch)
}

// Handle a parsed ring count. Returns: "ignored", "primed", "stale", "confirming", "disabled", "noop", "closed", "opened".
function ring(count, focusedMonitor, panel, epoch) {
  if (!isValidCount(count)) { invalidReads += 1; return "ignored" }
  var ep = ""
  if (epoch !== undefined) {
    if (typeof epoch !== "string" || epoch.length > MAX_EPOCH_LEN) { invalidReads += 1; return "ignored" }
    ep = epoch
  }

  if (lastRing < 0) {
    lastRing = count; lastEpoch = ep; primedMissing = false; seqGen = 1
    return "primed"
  }
  if (primedMissing && seqGen === 1) {
    primedMissing = false; lastEpoch = ep; lastRing = count; pending = null
    return count === 0 ? "primed" : applyDelta(count, focusedMonitor)
  }
  if (primedMissing || ep !== lastEpoch) return requestConfirm(panel, focusedMonitor)

  if (ep === "") {
    if (count < lastRing) return pickConfirmRunner(panel) ? requestConfirm(panel, focusedMonitor) : "stale"
    if (count === lastRing) return "stale"
    if (seqGen > 1) return requestConfirm(panel, focusedMonitor)
  } else if (count <= lastRing) {
    return "stale"
  }

  var delta = count - lastRing
  lastRing = count
  pending = null
  return applyDelta(delta, focusedMonitor)
}
