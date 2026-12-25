.pragma library

.import "Exact.js" as Exact

// The identity a row was listed with, so Move to Trash takes the file the card drew and never one that
// has replaced it at the same path. A capture or download row carries its own; the pile's rows are asked for.

// What flea prints for a file it could not find, and what it refuses for one that is there.
var NONE = "none"

// Sample input, one row after its time: "66306:131:32768:1766604000:12 /home/gm/Downloads/a b.zip", or the path alone.
function split(text) {
  var found = /^(none|\d+:\d+:\d+(?::\d+:\d+)?) /.exec(text)
  return found ? { identity: found[1], path: text.substring(found[0].length) } : { identity: "", path: text }
}

// The rows whose listing says nothing about the file: the pile and its pins, one path each.
function unknown(rows) {
  var out = []
  for (var i = 0; i < rows.length; i++) {
    if (!rows[i].identity && out.indexOf(rows[i].path) < 0) {
      out.push(rows[i].path)
    }
  }
  return out
}

// Sample input, the whole answer for two paths: "66306:131:32768:1766604000:12\nnone\n", in the order asked.
function answers(paths, text) {
  var said = String(text || "").split("\n")
  var out = {}
  for (var i = 0; i < paths.length; i++) {
    out[paths[i]] = said[i] || NONE
  }
  return out
}

// A file drawn twice is trashed as its first row says, and one nobody has answered for is refused.
function identityOf(path, rows, held) {
  for (var i = 0; i < rows.length; i++) {
    if (rows[i].path === path) {
      return rows[i].identity || held[path] || NONE
    }
  }
  return NONE
}

// What `flea shelf trash` is given: each path after the identity its row was listed with.
function trashArgs(paths, rows, held) {
  var out = ["--listed"]
  for (var i = 0; i < paths.length; i++) {
    out.push(identityOf(paths[i], rows, held), Exact.arg(paths[i]))
  }
  return out
}
