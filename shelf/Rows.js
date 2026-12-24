.pragma library

// Two listings that say the same thing. A Repeater throws away every row it drew when its list is
// assigned again, and the drag or the press on one of them goes with it, so an unchanged answer has
// to leave the list it already has.
function same(a, b) {
  return JSON.stringify(a) === JSON.stringify(b)
}

// Which files the card draws and in what order, whatever their sizes and marks say.
function order(rows) {
  return rows.map(function (row) { return row.section + "\n" + row.path }).join("\n")
}

// Where the cursor belongs in a new listing: on the file it was sent to, else on its own row, else on its
// own file in another section. -1 says that file is gone, and no neighbor takes its place.
function cursorAt(rows, held, sentTo) {
  var paths = rows.map(function (row) { return row.path })
  var sent = sentTo === "" ? -1 : paths.indexOf(sentTo)
  if (sent >= 0 || !held) {
    return sent
  }
  for (var i = 0; i < rows.length; i++) {
    if (rows[i].path === held.path && rows[i].section === held.section) {
      return i
    }
  }
  return paths.indexOf(held.path)
}

// The file the cursor goes to when its own row is taken off the shelf: the next one, or the one before the last.
function beside(rows, index) {
  var row = rows[index + 1] || rows[index - 1]
  return row ? row.path : ""
}
