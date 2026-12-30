.pragma library

// Pure summon.json schema validation, rollover parity, disabled observation tracking, and screen helpers.

var MAX_EPOCH_BYTES = 64
var MAX_SAFE_SUMMON = 9007199254740991
var MAX_DISABLED_OBS = 32

function isValidCount(n) {
  return typeof n === "number" && isFinite(n) && n >= 0 && n <= MAX_SAFE_SUMMON && Math.floor(n) === n
}

// Count UTF-8 bytes up to limit, short-circuiting past limit and rejecting lone UTF-16 surrogates.
function utf8Bytes(s, limit) {
  var max = limit === undefined ? MAX_EPOCH_BYTES : limit
  var bytes = 0
  for (var i = 0; i < s.length; i++) {
    var c = s.charCodeAt(i)
    if (c <= 0x7f) bytes += 1
    else if (c <= 0x7ff) bytes += 2
    else if (c >= 0xd800 && c <= 0xdbff) {
      if (i + 1 >= s.length) return -1
      var lo = s.charCodeAt(i + 1)
      if (lo < 0xdc00 || lo > 0xdfff) return -1
      bytes += 4
      i += 1
    } else if (c >= 0xdc00 && c <= 0xdfff) return -1
    else bytes += 3
    if (bytes > max) return -1
  }
  return bytes
}

function isValidEpoch(ep) {
  if (typeof ep !== "string") return false
  var n = utf8Bytes(ep, MAX_EPOCH_BYTES)
  return n > 0 && n <= MAX_EPOCH_BYTES
}

function isValidFrom(from, ep) {
  if (typeof from !== "string" || ep === "" || from === ep) return false
  var n = utf8Bytes(from, MAX_EPOCH_BYTES)
  return n >= 0 && n <= MAX_EPOCH_BYTES
}

function parse(text) {
  var doc
  try { doc = JSON.parse(String(text || "")) } catch (e) { return null }
  if (!doc || typeof doc !== "object" || Array.isArray(doc)) return null
  var keys = Object.keys(doc)
  if (keys.length < 1 || keys.length > 3) return null
  for (var i = 0; i < keys.length; i++) {
    if (keys[i] !== "summon" && keys[i] !== "epoch" && keys[i] !== "from") return null
  }
  if (!Object.prototype.hasOwnProperty.call(doc, "summon") || !isValidCount(doc.summon)) return null
  var epoch = ""
  if (Object.prototype.hasOwnProperty.call(doc, "epoch")) {
    if (!isValidEpoch(doc.epoch)) return null
    epoch = doc.epoch
  }
  var from = null
  if (Object.prototype.hasOwnProperty.call(doc, "from")) {
    if (!isValidFrom(doc.from, epoch)) return null
    from = doc.from
  }
  return { count: doc.summon, epoch: epoch, from: from }
}

// Exact O(1) parity of (MAX_SAFE_SUMMON - baseCount) + nextCount without exceeding MAX_SAFE_SUMMON.
function rolloverDelta(baseCount, nextCount) {
  return (((MAX_SAFE_SUMMON - baseCount) % 2) + (nextCount % 2)) % 2 === 0 ? 2 : 1
}

function emptyDisabled() { return { epochs: {}, keys: [], legacy: [] } }

function clearDisabled(dis) {
  if (dis.keys.length > 0) { dis.epochs = {}; dis.keys = [] }
  if (dis.legacy.length > 0) dis.legacy = []
}

function recordDisabled(dis, ep, count) {
  if (ep === "") {
    if (dis.legacy.indexOf(count) !== -1) return
    if (dis.legacy.length >= MAX_DISABLED_OBS) dis.legacy.shift()
    dis.legacy.push(count)
    return
  }
  if (Object.prototype.hasOwnProperty.call(dis.epochs, ep)) {
    if (count > dis.epochs[ep]) dis.epochs[ep] = count
    return
  }
  if (dis.keys.length >= MAX_DISABLED_OBS) delete dis.epochs[dis.keys.shift()]
  dis.keys.push(ep)
  dis.epochs[ep] = count
}

function disabledCountFor(dis, ep, floor, ceiling) {
  if (ep === "") {
    if (dis.legacy.length === 0) return -1
    var best = -1
    for (var i = 0; i < dis.legacy.length; i++) {
      var c = dis.legacy[i]
      if (c > floor && c <= ceiling && c > best) best = c
    }
    return best
  }
  if (dis.keys.length === 0 || !Object.prototype.hasOwnProperty.call(dis.epochs, ep)) return -1
  var d = dis.epochs[ep]
  return d > floor ? d : -1
}

function resolveDisabled(dis, ep, count, observed) {
  if (count < observed) { clearDisabled(dis); recordDisabled(dis, ep, observed) } else clearDisabled(dis)
  return count <= observed ? -1 : (count - observed)
}

function screenOf(bar, panel, win) {
  var sources = [bar, panel, win]
  for (var i = 0; i < sources.length; i++) {
    var screen = sources[i] && sources[i].screen
    if (screen && screen.name) return String(screen.name)
  }
  return ""
}

function monitorName(monitor) { return monitor && monitor.name ? String(monitor.name) : "" }

function isEnabled(entry) {
  return !!entry && !!entry.service && !!entry.service.shelfSettings && entry.service.shelfSettings.enabled === true
}

function screenName(entry) {
  if (!entry || typeof entry.screenOf !== "function") return ""
  try { var name = entry.screenOf(); return name ? String(name) : "" } catch (e) { return "" }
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
