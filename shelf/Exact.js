.pragma library

// A name that is not UTF-8 reaches the card as Flea's exact text: the spelling a person reads, a NUL,
// then the name's own bytes in hex. No argument list can carry a NUL, so a command given that text
// would be cut there and act on whatever file really has the spelling in front of it.

// Sample input: "/d/col\ufffd\u0000636f6cff/x" reads as "/d/col\ufffd/x".
function shown(path) {
  return String(path).replace(/\u0000[0-9a-f]*/g, "")
}

// One path segment as a URI writes it, with the exact bytes when the segment carries them.
function segment(part) {
  var cut = part.indexOf("\u0000")
  return cut < 0 ? encodeURIComponent(part) : part.substring(cut + 1).replace(/../g, "%$&")
}

function uriPath(path) {
  return String(path).split("/").map(segment).join("/")
}

// What a `flea shelf` argument says for a path: itself, or its file:// URI when it is not UTF-8.
function arg(path) {
  return String(path).indexOf("\u0000") < 0 ? path : "file://" + uriPath(path)
}

function args(paths) {
  return paths.map(arg)
}
