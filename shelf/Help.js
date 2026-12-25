.pragma library

// The in-shelf keyboard overview, one row per gesture a hand on the card can use. Keys and labels
// stay together here so the card and the pure test read the same list.
function rows() {
  return [
    { keys: ["j", "k"], label: "Move down or up" },
    { keys: ["v"], label: "Choose a row" },
    { keys: ["Shift+J", "Shift+K"], label: "Choose a range" },
    { keys: ["Ctrl+A"], label: "Choose all" },
    { keys: ["Enter"], label: "Open the selected row" },
    { keys: ["Tab"], label: "Reach the row actions" },
    { keys: ["m", "c"], label: "Move or copy chosen rows" },
    { keys: ["a", "y"], label: "Zip or copy to clipboard" },
    { keys: ["t"], label: "Send by Taildrop" },
    { keys: ["p", "x"], label: "Pin or take off the shelf" },
    { keys: ["z"], label: "Undo the last move" },
    { keys: ["?", "Esc"], label: "Shortcuts / close" }
  ]
}

// Qt.Key_Question is 0x3f, Qt.Key_Slash is 0x2f; the helper is pure so the toggle and the Esc
// return can be pinned without loading the card.
function isShortcut(keyCode, text, shift) {
  return keyCode === 63 || (keyCode === 47 && shift) || String(text) === "?"
}

function toggle(shown) {
  return !shown
}

function escape(_shown) {
  return false
}
