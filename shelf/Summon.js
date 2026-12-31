.pragma library
.import "SummonDoc.js" as Doc

// Shared summon.json ring coordinator across all monitor Panel instances in omarchy-shell.

var panels = []
var lastRing = -1, lastEpoch = "", primedMissing = false, seqGen = 0
var confirmSeq = 0, pending = null, pendingResult = null, needsConfirm = false
var disabledObs = Doc.emptyDisabled()
var invalidReads = 0, invalidObserver = null, missingReads = 0, confirmedMissings = 0

function clearState() {
  lastRing = -1; lastEpoch = ""; primedMissing = false; seqGen = 0
  pending = null; pendingResult = null; needsConfirm = false
  Doc.clearDisabled(disabledObs)
  invalidObserver = null
}

function register(panel, service, screenOfFn, confirmBell) {
  if (!panel) return
  var cb = typeof confirmBell === "function" ? confirmBell : null
  for (var i = 0; i < panels.length; i++) {
    if (panels[i].panel === panel) {
      panels[i].service = service; panels[i].screenOf = screenOfFn; panels[i].confirm = cb
      return
    }
  }
  panels.push({ panel: panel, service: service, screenOf: screenOfFn, confirm: cb })
}

function unregister(panel) {
  for (var i = panels.length - 1; i >= 0; i--) {
    if (panels[i].panel === panel) panels.splice(i, 1)
  }
  if (panels.length === 0) { clearState(); return }
  if (pending && pending.panel === panel) {
    var prev = pending
    pending = null
    if (!pickConfirmRunner(null)) needsConfirm = true
    else requestConfirm(null, prev.focus, prev.key)
  }
}

function reset() {
  panels = []; clearState()
  confirmSeq = 0; invalidReads = 0; missingReads = 0; confirmedMissings = 0
}

function setInvalidObserver(fn) { invalidObserver = typeof fn === "function" ? fn : null }
function registeredCount() { return panels.length }
function currentRing() { return lastRing }
function currentEpoch() { return lastEpoch }
function pendingConfirm() { return pending ? pending.id : 0 }
function invalidCount() { return invalidReads }
function missingCount() { return missingReads }
function confirmedMissingCount() { return confirmedMissings }
function parse(text) { return Doc.parse(text) }
function screenOf(bar, panel, win) { return Doc.screenOf(bar, panel, win) }
function monitorName(monitor) { return Doc.monitorName(monitor) }

function noteInvalid(text) {
  invalidReads += 1
  if (invalidObserver) invalidObserver(text)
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

function anyEnabled() {
  for (var i = 0; i < panels.length; i++) {
    if (panels[i].panel && Doc.isEnabled(panels[i])) return true
  }
  return false
}

function requestConfirm(panel, focusedMonitor, key, obsEpoch, obsCount) {
  var runner = pickConfirmRunner(panel)
  if (!runner) return "confirming"
  if (obsCount !== undefined && !anyEnabled()) Doc.recordDisabled(disabledObs, obsEpoch, obsCount)
  if (pending && pending.key === key) {
    if ((pending.focus === undefined || pending.focus === null) && focusedMonitor !== undefined && focusedMonitor !== null) {
      pending.focus = focusedMonitor
    }
    return "confirming"
  }
  confirmSeq += 1
  var id = confirmSeq
  pending = { id: id, panel: runner.panel, focus: focusedMonitor, key: key }
  pendingResult = null
  runner.confirm(id)
  if (!pending || pending.id !== id) {
    var res = pendingResult
    pendingResult = null
    return res
  }
  return "confirming"
}

function applyDelta(delta, focusedMonitor) {
  var live = panels.slice(), enabled = [], open = []
  for (var i = 0; i < live.length; i++) {
    if (!live[i].panel) continue
    if (Doc.isEnabled(live[i])) enabled.push(live[i])
    if (live[i].panel.opened === true) open.push(live[i])
  }
  if (enabled.length === 0) return "disabled"
  if (delta % 2 === 0) return "noop"
  if (open.length > 0) {
    for (var k = 0; k < open.length; k++) {
      if (open[k].panel && open[k].panel.opened === true) open[k].panel.close()
    }
    return "closed"
  }
  var target = Doc.pickTarget(enabled, focusedMonitor)
  if (!target) return "disabled"
  target.panel.open()
  return "opened"
}

// Prime baseline 0 on initial FileNotFound, or confirm deletion against a fresh ordered read.
function missing(panel, focusedMonitor) {
  missingReads += 1
  if (lastRing < 0) {
    lastRing = 0; lastEpoch = ""; primedMissing = true; seqGen = 1; needsConfirm = false
    Doc.clearDisabled(disabledObs)
    return true
  }
  if (primedMissing && lastRing === 0 && lastEpoch === "" && !pending && !needsConfirm) return false
  requestConfirm(panel, focusedMonitor === undefined ? null : focusedMonitor, "m")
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
    needsConfirm = false
    confirmedMissings += 1
    Doc.clearDisabled(disabledObs)
    if (lastRing < 0 || !primedMissing || lastRing !== 0 || lastEpoch !== "") {
      lastRing = 0; lastEpoch = ""; primedMissing = true; seqGen += 1
      return finish("reset")
    }
    return finish("missing")
  }
  if (kind !== "ok") { needsConfirm = true; return finish("ignored") }

  var parsed = Doc.parse(text)
  if (!parsed) { needsConfirm = true; noteInvalid(text); return finish("ignored") }
  needsConfirm = false
  var count = parsed.count, ep = parsed.epoch, from = parsed.from
  if (lastRing < 0) {
    lastRing = count; lastEpoch = ep; primedMissing = false; seqGen += 1
    Doc.clearDisabled(disabledObs)
    return finish("primed")
  }

  var wasMissing = primedMissing, prevEpoch = lastEpoch, prevRing = lastRing, delta = 0
  if (wasMissing || ep !== prevEpoch || (ep === "" && count < prevRing)) {
    primedMissing = false; lastEpoch = ep; lastRing = count; seqGen += 1
    if (count === 0) { Doc.clearDisabled(disabledObs); return finish("primed") }
    var disNew = Doc.disabledCountFor(disabledObs, ep, 0, count)
    if (disNew >= 0) {
      delta = Doc.resolveDisabled(disabledObs, ep, count, disNew)
      if (delta < 0) return finish("disabled")
    } else if (!wasMissing && from !== null && from === prevEpoch) {
      var disFrom = Doc.disabledCountFor(disabledObs, prevEpoch, prevRing, Doc.MAX_SAFE_SUMMON)
      Doc.clearDisabled(disabledObs)
      var base = disFrom > prevRing ? Math.min(Doc.MAX_SAFE_SUMMON, disFrom) : prevRing
      delta = Doc.rolloverDelta(base, count)
    } else {
      Doc.clearDisabled(disabledObs)
      delta = count
    }
  } else if (count <= prevRing) {
    Doc.clearDisabled(disabledObs)
    return finish("stale")
  } else {
    var disSame = Doc.disabledCountFor(disabledObs, ep, prevRing, count)
    lastRing = count
    if (disSame >= 0) {
      delta = Doc.resolveDisabled(disabledObs, ep, count, disSame)
      if (delta < 0) return finish("disabled")
    } else {
      Doc.clearDisabled(disabledObs)
      delta = count - prevRing
    }
  }
  return finish(applyDelta(delta, focus))
}

function ringParsed(count, ep, focusedMonitor, panel) {
  if (lastRing < 0) {
    lastRing = count; lastEpoch = ep; primedMissing = false; seqGen = 1; needsConfirm = false
    Doc.clearDisabled(disabledObs)
    return "primed"
  }
  if (primedMissing && seqGen === 1 && !needsConfirm) {
    primedMissing = false; lastEpoch = ep; lastRing = count; pending = null
    Doc.clearDisabled(disabledObs)
    return count === 0 ? "primed" : applyDelta(count, focusedMonitor)
  }
  if (primedMissing || ep !== lastEpoch) {
    return requestConfirm(panel, focusedMonitor, "r:" + count + ":" + ep, ep, count)
  }
  if (ep === "") {
    if (count === lastRing) return "stale"
    if (count < lastRing) {
      return pickConfirmRunner(panel) ? requestConfirm(panel, focusedMonitor, "r:" + count + ":", ep, count) : "stale"
    }
    if (seqGen > 1 || pending || needsConfirm) return requestConfirm(panel, focusedMonitor, "r:" + count + ":", ep, count)
  } else {
    if (count <= lastRing) return "stale"
    if (pending || needsConfirm) return requestConfirm(panel, focusedMonitor, "r:" + count + ":" + ep, ep, count)
  }
  var prevRing = lastRing
  var dis = Doc.disabledCountFor(disabledObs, ep, prevRing, count)
  lastRing = count
  if (dis >= 0) {
    var delta = Doc.resolveDisabled(disabledObs, ep, count, dis)
    return delta < 0 ? "disabled" : applyDelta(delta, focusedMonitor)
  }
  Doc.clearDisabled(disabledObs)
  return applyDelta(count - prevRing, focusedMonitor)
}

function ringText(text, focusedMonitor, panel) {
  var parsed = Doc.parse(text)
  if (!parsed) { noteInvalid(text); return "ignored" }
  return ringParsed(parsed.count, parsed.epoch, focusedMonitor, panel)
}

// Handle a parsed ring count. Returns: "ignored", "primed", "stale", "confirming", "disabled", "noop", "closed", "opened".
function ring(count, focusedMonitor, panel, epoch) {
  if (!Doc.isValidCount(count)) { invalidReads += 1; return "ignored" }
  var ep = ""
  if (epoch !== undefined && epoch !== "") {
    if (!Doc.isValidEpoch(epoch)) { invalidReads += 1; return "ignored" }
    ep = epoch
  }
  return ringParsed(count, ep, focusedMonitor, panel)
}
