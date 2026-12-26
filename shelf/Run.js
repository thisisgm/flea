.pragma library

.import "Model.js" as Model

// What an action says while it runs and when it lands. The shelf inherits the transfer surface it
// already has rather than growing a second one: these are the same wire lines ui/TransferCard.qml
// reads, off the same backend, and the words are the Actions board's own.

// Whole sentences with "%1" for a value, filled by Model.fill so each translates as one; one per count, because the noun changes with it.
var WORDS = {
  zippedOne: "Zipped %1 item into one archive",
  zippedMany: "Zipped %1 items into one archive",
  sentOne: "Sent %1 item to %2",
  sentMany: "Sent %1 items to %2",
  moveFailed: "The items could not be moved.",
  copyFailed: "The items could not be copied.",
  clippedOne: "Copied %1 item to the clipboard",
  clippedMany: "Copied %1 items to the clipboard",
  clipFailed: "The items could not be copied to the clipboard.",
  trashedOne: "Moved %1 item to the Trash",
  trashedMany: "Moved %1 items to the Trash",
  trashFailed: "The items could not be moved to the Trash.",
  sendFailed: "The items could not be sent.",
  sendingOne: "Sending %1 item to %2",
  sendingMany: "Sending %1 items to %2",
  scanning: "Looking for LocalSend devices",
  noDevices: "No LocalSend devices found",
  scanFailed: "LocalSend could not look for devices."
}

function idle() {
  return { running: false, verb: "", index: 0, count: 0, name: "", bytes: 0, total: 0 }
}

// Sample input, the lines `flea shelf move|copy` prints, which are the pane's own:
// {"t":"transferstarted","id":0,"n":4,"moving":true}
// {"t":"transferprogress","id":0,"index":1,"name":"plate-2.raw","bytes":36,"total":94,"scanned":0}
// {"t":"transferdone","id":0,"ok":3,"failed":1,"skipped":0,"cancelled":false,"retryPaths":[]}
function sampled(state, line, peer) {
  var wire
  try {
    wire = JSON.parse(line)
  } catch (e) {
    return state
  }
  if (!wire || typeof wire.t !== "string") {
    return state
  }
  if (wire.t === "transferstarted") {
    return { running: true, verb: wire.moving ? "Moving" : "Copying", index: 0, count: Number(wire.n) || 0,
             name: "", bytes: 0, total: 0 }
  }
  if (wire.t === "transferprogress") {
    return { running: true, verb: state.verb, index: Number(wire.index) || 0, count: state.count,
             name: String(wire.name || ""), bytes: Number(wire.bytes) || 0, total: Number(wire.total) || 0 }
  }
  // Sample input: {"t":"sendstarted","n":2}, a send that says no more until it ends; the card knows to whom.
  if (wire.t === "sendstarted") {
    return { running: true, verb: "Sending", index: 0, count: Number(wire.n) || 0,
             name: String(peer || ""), bytes: 0, total: 0 }
  }
  if (wire.t === "transferdone") {
    return idle()
  }
  return state
}

// The one line the body draws above the file, with the item being worked on counted from one.
function runText(state) {
  if (!state.running || state.count === 0) {
    return ""
  }
  if (sending(state)) {
    return Model.fill(state.count === 1 ? WORDS.sendingOne : WORDS.sendingMany, Model.grouped(state.count), state.name)
  }
  return state.verb + " " + Model.grouped(Math.min(state.count, state.index + 1)) + " of " + Model.grouped(state.count)
}

// A send reports no bytes, so the card draws it without a bar or a file name.
function sending(state) {
  return state.verb === "Sending"
}

function runFraction(state) {
  return state.total > 0 ? Math.max(0, Math.min(1, state.bytes / state.total)) : 0
}

// Rule 5: the footer is still one slot, and while an action runs it carries the keyboard's own half.
function runFooter(state) {
  var head = runText(state)
  return head.length === 0 ? "" : head + " · esc cancels"
}

// The flyout's own title, which says what is about to happen to how many.
function flyoutTitle(pending, count) {
  var verb = pending === "copy" ? "Copy" : pending === "move" ? "Move" : "Send"
  var n = Number(count)
  if (pending === "localsend") {
    return verb + " " + Model.grouped(n) + (n === 1 ? " item" : " items") + " via LocalSend"
  }
  return verb + " " + Model.grouped(n) + (n === 1 ? " item" : " items") + " to"
}

// One line per row, which is how every flea shelf listing answers. Only the line ending is stripped,
// because a path may legally begin or end with a space and these lines carry paths.
function lines(text) {
  var out = []
  var split = String(text || "").split("\n")
  for (var i = 0; i < split.length; i++) {
    var line = split[i].replace(/\r$/, "")
    if (line.length > 0) {
      out.push(line)
    }
  }
  return out
}

// ---- what each action says when it lands, Actions rules 4 and 5 ----

// A move empties what it moved, so a clean one says where they went and that it can be undone.
function movedText(verb, ok, failed, total, dest, firstError) {
  if (ok === 0 && failed === 0) {
    return ""
  }
  if (failed > 0) {
    // Rule 5: a partial failure is a result and an error at once, so it is one sentence, not two.
    return verb + " " + Model.grouped(ok) + " of " + Model.grouped(total) + (firstError ? " · " + firstError : "")
  }
  var landed = verb + " " + Model.grouped(ok) + (ok === 1 ? " item" : " items") + " to " + dest
  return verb === "Moved" ? landed + " · z undoes" : landed
}

// A run that exited before reporting a single item, so the counts above have nothing to say.
function runFailedText(verb) {
  return verb === "Moved" ? WORDS.moveFailed : WORDS.copyFailed
}

function zippedText(count) {
  var n = Number(count)
  if (!isFinite(n) || n <= 0) {
    return ""
  }
  return Model.fill(n === 1 ? WORDS.zippedOne : WORDS.zippedMany, Model.grouped(n))
}

// The files themselves went to the clipboard, so the line counts items, as the window's own copy does.
function clippedText(count) {
  var n = Number(count)
  if (!isFinite(n) || n <= 0) {
    return ""
  }
  return Model.fill(n === 1 ? WORDS.clippedOne : WORDS.clippedMany, Model.grouped(n))
}

// A send reports only by notification, so the shelf says what it handed over and keeps the pile.
function sentText(count, peer) {
  var n = Number(count)
  if (!isFinite(n) || n <= 0) {
    return ""
  }
  return Model.fill(n === 1 ? WORDS.sentOne : WORDS.sentMany, Model.grouped(n), peer)
}

// Sample input, one device per line, its address, a tab, then its name: 192.0.2.7\tTwin
// Two devices can carry one name, so a name that repeats is drawn with the address that tells them apart.
function devices(text) {
  var out = lines(text).map(function (line) {
    var cut = line.indexOf("\t")
    return { address: line.substring(0, cut), name: line.substring(cut + 1) }
  }).filter(function (device) { return device.address.length > 0 && device.name.length > 0 })
  out.forEach(function (device) {
    var twins = out.filter(function (other) { return other.name === device.name }).length
    device.label = twins > 1 ? device.name + " (" + device.address + ")" : device.name
  })
  return out
}

// What an empty send flyout says: a scan still out has found nothing yet, which is not the same as nobody.
function emptyText(pending, scanning, error) {
  if (pending !== "localsend") {
    return "Nothing to send to from this computer"
  }
  return scanning ? WORDS.scanning : error.length > 0 ? error : WORDS.noDevices
}

function errorText(text) {
  return String(text || "").trim().replace(/^flea: /, "")
}

function trashedText(count) {
  var n = Number(count)
  if (!isFinite(n) || n <= 0) {
    return ""
  }
  return Model.fill(n === 1 ? WORDS.trashedOne : WORDS.trashedMany, Model.grouped(n))
}

// The destination as the card names it: the leaf, because the flyout already said the whole path.
function destName(path) {
  var text = String(path || "").replace(/\/+$/, "")
  var cut = text.lastIndexOf("/")
  return cut < 0 ? text : text.substring(cut + 1)
}
