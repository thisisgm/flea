.pragma library

// Pure summon.json schema validation, rollover parity, disabled observation tracking, and screen helpers.

var MAX_EPOCH_BYTES = 64
var MAX_SAFE_SUMMON = 9007199254740991
var MAX_DISABLED_OBS = 32
var MAX_DEPTH = 32
var JSON_NUM_RE = /^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?$/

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

function hex4(s, at) {
  if (at + 4 > s.length) return -1
  var out = 0
  for (var i = 0; i < 4; i++) {
    var c = s.charCodeAt(at + i)
    var d = c >= 48 && c <= 57 ? c - 48
      : c >= 97 && c <= 102 ? c - 87
      : c >= 65 && c <= 70 ? c - 55 : -1
    if (d < 0) return -1
    out = (out << 4) | d
  }
  return out
}

function isNumChar(c) {
  return (c >= 48 && c <= 57) || c === 45 || c === 43 || c === 46 || c === 101 || c === 69
}

function hasNonZeroSignificand(tok) {
  for (var i = 0; i < tok.length; i++) {
    var c = tok.charCodeAt(i)
    if (c === 101 || c === 69) return false
    if (c >= 49 && c <= 57) return true
  }
  return false
}

function isValidJsonNumber(tok) {
  if (!JSON_NUM_RE.test(tok)) return false
  var n = Number(tok)
  if (!isFinite(n)) return false
  return !(n === 0 && hasNonZeroSignificand(tok))
}

// Mirror src/jsondoc_parse.rs and src/persistdoc.rs::parse_summon before JSON.parse:
// reject lone UTF-16 surrogates, non-RFC-8259 numbers, underflow-to-zero, and depth >= 32.
function hasInvalidRawJson(s) {
  var i = 0, depth = 0
  while (i < s.length) {
    var c = s.charCodeAt(i)
    if (c === 32 || c === 9 || c === 10 || c === 13) { i += 1; continue }
    if (c === 125 || c === 93) {
      if (depth === 0) return true
      depth -= 1
      i += 1
      continue
    }
    if (depth >= MAX_DEPTH) return true
    if (c === 123 || c === 91) { depth += 1; i += 1; continue }
    if (c === 44 || c === 58) { i += 1; continue }
    if (c === 34) {
      i += 1
      var closed = false
      while (i < s.length) {
        c = s.charCodeAt(i)
        if (c === 34) { i += 1; closed = true; break }
        if (c !== 92) {
          if (c >= 0xd800 && c <= 0xdbff) {
            if (i + 1 >= s.length) return true
            var nextLo = s.charCodeAt(i + 1)
            if (nextLo < 0xdc00 || nextLo > 0xdfff) return true
            i += 2
          } else if (c >= 0xdc00 && c <= 0xdfff) {
            return true
          } else {
            i += 1
          }
        } else if (i + 1 >= s.length) {
          return true
        } else if (s.charCodeAt(i + 1) !== 117) {
          i += 2
        } else {
          var code = hex4(s, i + 2)
          if (code < 0) return true
          i += 6
          if (code >= 0xd800 && code <= 0xdbff) {
            var lo = i + 5 < s.length && s.charCodeAt(i) === 92 && s.charCodeAt(i + 1) === 117
              ? hex4(s, i + 2) : -1
            if (lo < 0xdc00 || lo > 0xdfff) return true
            i += 6
          } else if (code >= 0xdc00 && code <= 0xdfff) {
            return true
          }
        }
      }
      if (!closed) return true
    } else if (c === 45 || c === 43 || c === 46 || (c >= 48 && c <= 57)) {
      var start = i
      while (i < s.length && isNumChar(s.charCodeAt(i))) i += 1
      if (!isValidJsonNumber(s.slice(start, i))) return true
    } else if (c === 116 && s.slice(i, i + 4) === "true") {
      i += 4
    } else if (c === 102 && s.slice(i, i + 5) === "false") {
      i += 5
    } else if (c === 110 && s.slice(i, i + 4) === "null") {
      i += 4
    } else {
      return true
    }
  }
  return depth !== 0
}

function parse(text) {
  var raw = String(text || "")
  if (hasInvalidRawJson(raw)) return null
  var doc
  try { doc = JSON.parse(raw) } catch (e) { return null }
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

function emptyDisabled() { return { epochs: Object.create(null), keys: [], legacy: [] } }

function clearDisabled(dis) {
  if (dis.keys.length > 0) { dis.epochs = Object.create(null); dis.keys = [] }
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
