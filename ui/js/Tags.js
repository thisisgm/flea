.pragma library

.import "Format.js" as Format
.import "Status.js" as Status

// Flea's seven tag names in menu order, which is also the 1 to 7 key order; src/backend/tags.rs NAMES is the same list.
var NAMES = ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"]

// The round tag mark a menu and the rail draw, and the framed digit's square with its gap, in px.
var SWATCH_SIZE = 14
var SWATCH_GAP = 3

// The dot a listing row or a tile draws for each tag, the gap between two dots, and a tile's gap over them, in px.
var DOT_SIZE = 8
var DOT_GAP = 4
var TILE_DOT_TOP = 6
// A crowded tile's least gap over its marks, the plate kept clear under them, and a tall script's line box past one caption line, as a share.
var TILE_MARK_GAP = 2
var TILE_MARK_FOOT = 2
var TILE_TALL_LEAD = 0.28

// The smaller swatch Properties040's Tags pair draws beside its 14 px text, in px.
var PAIR_SWATCH_SIZE = 10

// The digit each name answers to, "" when no digit names it.
function keyFor(name) {
    var at = NAMES.indexOf(name)
    return at < 0 ? "" : String(at + 1)
}

// A listing row's or a tile's marks: the drawn size, the gap between two, and how many whole ones fit the room.
function slotPlan(count, room, fallback) {
    var size = fallback ? SWATCH_SIZE : DOT_SIZE
    var gap = fallback ? SWATCH_GAP : DOT_GAP
    var fit = Math.min(count, Math.max(0, Math.floor((room + gap) / (size + gap))))
    return { size: size, gap: gap, count: fit, width: Math.max(0, fit * (size + gap) - gap) }
}

// The gap from a caption down to its marks; room runs to the foot of the tile's own plate, which no mark ever crosses.
function tileMarkTop(room, mark) {
    return Math.min(TILE_DOT_TOP, room - mark - TILE_MARK_FOOT)
}

// What a tagged folder adds to every tile, so a mark fits the plate under two caption lines in any script; room is the plate under them.
// Sample input: tileMarkReserve(13, 16.36, 8) is 4, a Compact tile's dots, and tileMarkReserve(20, 16.36, 8) is 0.
function tileMarkReserve(room, captionLine, mark) {
    return Math.max(0, TILE_MARK_GAP + mark + TILE_MARK_FOOT + Math.ceil(TILE_TALL_LEAD * captionLine) - room)
}

var APPLIED = "applied"
var MIXED = "mixed"
var ABSENT = "absent"

// Across a selection: applied when every file carries it, mixed when some do, absent otherwise.
function stateFor(files, name) {
    var have = 0
    for (var i = 0; i < files.length; i++) {
        if (files[i].indexOf(name) >= 0) {
            have++
        }
    }
    if (have === 0) {
        return ABSENT
    }
    return have === files.length ? APPLIED : MIXED
}

function statesFor(files) {
    var states = {}
    for (var i = 0; i < NAMES.length; i++) {
        states[NAMES[i]] = stateFor(files, NAMES[i])
    }
    return states
}

// The same states from a backend read: the names every target carries, then the names only some carry.
function statesFrom(applied, mixed) {
    var states = {}
    for (var i = 0; i < NAMES.length; i++)
        states[NAMES[i]] = applied.indexOf(NAMES[i]) >= 0 ? APPLIED : mixed.indexOf(NAMES[i]) >= 0 ? MIXED : ABSENT
    return states
}

// The status bar's own sentence after a tag change; the count agrees with ui/js/Ops.js nouns.
function statusLine(ok, name) {
    if (ok === 1) return Format.fill("Tagged %1 item %2", ok, name) + Status.undoHint()
    return Format.fill("Tagged %1 items %2", ok, name) + Status.undoHint()
}

// The same sentence for clearing every tag off the named rows.
function clearedLine(ok) {
    if (ok === 1) return Format.fill("Removed all tags from %1 item", ok) + Status.undoHint()
    return Format.fill("Removed all tags from %1 items", ok) + Status.undoHint()
}

// The same sentence for taking one tag off the named rows.
function removedLine(ok, name) {
    if (ok === 1) return Format.fill("Removed %1 from %2 item", name, ok) + Status.undoHint()
    return Format.fill("Removed %1 from %2 items", name, ok) + Status.undoHint()
}

// The line for a settagged answer, read from the op the backend applied rather than from the UI's guess.
function changedLine(op, ok, name) {
    if (op === "clear") return clearedLine(ok)
    return op === "remove" ? removedLine(ok, name) : statusLine(ok, name)
}

// The line when rows were skipped: the backend leaves out every row that is neither a file nor a folder, so the fragment counts items, not links.
function skippedLine(names) {
    if (names.length === 1) return Format.fill("%1 item skipped", Format.count(names.length))
    return Format.fill("%1 items skipped", Format.count(names.length))
}

// The whole answer line: the changed sentence, the skip fragment ahead of its undo hint, only the skip when nothing changed, and empty when neither holds.
function doneLine(op, ok, name, skipped) {
    var skip = skipped && skipped.length > 0 ? skippedLine(skipped) : ""
    if (ok <= 0) return skip
    var changed = changedLine(op, ok, name)
    if (skip === "") return changed
    return changed.replace(/ \u00b7 z undoes$/, function () { return Format.fill(" \u00b7 %1 \u00b7 z undoes", skip) })
}

// The flyout's rows: seven swatches with digit hints, then Remove all tags under a separator.
var CLEAR_ID = "__clear__"
function tagEntries(states, fallback) {
    var out = []
    for (var i = 0; i < NAMES.length; i++) {
        out.push({ id: NAMES[i], label: NAMES[i], glyph: "tag", keyHint: String(i + 1), tagRow: { swatch: NAMES[i], fallback: fallback === true,
                   state: (states || {})[NAMES[i]] || ABSENT, digit: String(i + 1) } })
    }
    out.push({ separator: true })
    out.push({ id: CLEAR_ID, label: "Remove all tags", glyph: "x" })
    return out
}

// One rows reply: every row learns whether the folder's slot stands, and inUse gains the tags seen; fresh starts the latch over.
function stamp(items, latched, inUse, fresh) {
    var tagged = false
    var grew = false
    for (var i = 0; i < items.length; i++) {
        var names = items[i].tg
        if (names === undefined) continue
        tagged = true
        for (var j = 0; j < names.length; j++) {
            if (inUse[names[j]] === true) continue
            inUse[names[j]] = true
            grew = true
        }
    }
    var stands = tagged || (latched && !fresh)
    for (var k = 0; k < items.length; k++) items[k].shown = stands
    return { latched: stands, grew: grew }
}

// The TAGS section lists only tags in use, each row the rail's own entry shape.
function railEntries(inUse) {
    var out = []
    for (var i = 0; i < NAMES.length; i++) {
        if (inUse[NAMES[i]] === true)
            out.push({ label: NAMES[i], kind: "tag", tag: NAMES[i], glyph: "tag", swatch: NAMES[i], digit: String(i + 1) })
    }
    return out
}
