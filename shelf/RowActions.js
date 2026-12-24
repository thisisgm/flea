.pragma library

// The hover actions on a row, in the order the buttons appear. LocalSend is offered only when its
// CLI was detected on the machine, the same way Taildrop's Send hides on a box without Tailscale.
var ACTIONS = [
  { id: "open", label: "Open", glyph: "open" },
  { id: "reveal", label: "Reveal in Flea", glyph: "reveal" },
  { id: "copy", label: "Copy to clipboard", glyph: "clipboard" },
  { id: "localsend", label: "Send via LocalSend", glyph: "", brand: "localsend", local: true },
  { id: "trash", label: "Move to Trash", glyph: "trash" }
]

function actions(localAvailable) {
  return ACTIONS.filter(function (action) { return action.local !== true || localAvailable })
}

// The strip's Reveal and Trash act on one row the way a hover button does, so with nothing marked they
// take the row under the cursor and never the whole pile. Reveal shows one place, so it is always the
// cursor's row, and the first marked one only when the card has no cursor.
function stripPaths(id, marked, row) {
  var under = row ? [row.path] : []
  if (id === "reveal") {
    return under.length > 0 ? under : marked.slice(0, 1)
  }
  return marked.length > 0 ? marked : under
}

// What one hover button asks the shelf to do with its row path, kept here so the dispatch is pure.
function dispatch(action, path) {
  if (action === "open" || action === "reveal" || action === "copy"
      || action === "localsend" || action === "trash") {
    return { kind: action === "copy" ? "clip" : action, paths: [path] }
  }
  return null
}
