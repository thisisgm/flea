import QtQuick
import Quickshell
import Quickshell.Io
import "Exact.js" as Exact
import "Model.js" as Model
import "Rows.js" as Rows

// The only thing here that touches the outside world: the pile file the `flea shelf` backend writes.
Item {
  id: root
  visible: false

  property var settings: ({})

  readonly property string home: Quickshell.env("HOME") || ""
  // XDG_STATE_HOME is what the driven tests point at a sandbox.
  readonly property string stateDir: (Quickshell.env("XDG_STATE_HOME") || root.home + "/.local/state") + "/omarchy/flea-shelf"
  readonly property string statePath: root.stateDir + "/shelf.json"

  property var pile: Model.empty()
  readonly property int count: root.pile.count
  readonly property bool holding: root.pile.count > 0
  // The first read is not a growth, however much it holds, so it is the one that raises nothing.
  property bool read: false

  // Re-clamped on read, so a hand-edited shell.json cannot poison the timer.
  function intSetting(name, fallback, minValue, maxValue) {
    var raw = root.settings ? root.settings[name] : undefined
    var n = parseInt(raw, 10)
    if (!isFinite(n)) n = fallback
    return Math.max(minValue, Math.min(maxValue, n))
  }

  readonly property int refreshIntervalSec: root.intSetting("refreshIntervalSec", 5, 1, 120)
  // EdgeRail rule 3: how long a drag rests on the rail before the card opens.
  readonly property int railDwellMs: 120
  property string barPosition: "top"
  // SettingsRest rule 2: the edge is Flea's own setting, and the master takes the rail away with it.
  readonly property string railEdge: root.shelfSettings.enabled ? root.shelfSettings.rail : "off"
  // The command that owns the pile: "flea" installed, a path on a development tree.
  readonly property string fleaCommand: {
    var raw = root.settings ? root.settings["fleaCommand"] : undefined
    var name = String(raw === undefined || raw === null ? "" : raw).trim()
    return name.length > 0 ? name : "flea"
  }
  readonly property int millisecondsPerSecond: 1000

  // BarMark's Land: the pile grew; the first read of an already holding shelf raises nothing.
  signal grew()

  // An action changed the pile under us, so the file is read again rather than waited for.
  function reread() {
    file.reload()
    if (root.drawing) {
      root.askCaptures()
      downloadsList.ask()
    }
  }

  function load(text) {
    var next = Model.parse(text)
    if (root.read && next.count > root.pile.count) {
      root.grew()
    }
    root.pile = next
    root.read = true
  }

  FileView {
    id: file
    path: root.statePath
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.load(file.text())
    // A pile nobody has started yet has no file at all, which is the empty shelf and not an error.
    onLoadFailed: root.load("")
  }

  // DragOut rule 1: the token is minted before the loop, bound to these entries and this intent.
  signal minted(string token, bool moving)
  signal failed(string why)

  property bool moving: true

  // The card says what is carried: pinned, capture and download rows are draggable without join.
  function mintDrag(wantsMove, paths) {
    if (mint.running || !paths || paths.length === 0) {
      return false
    }
    root.moving = wantsMove
    var argv = [root.fleaCommand, "shelf", "drag-begin", wantsMove ? "move" : "copy"]
    for (var i = 0; i < paths.length; i++) {
      argv.push(Exact.arg(paths[i]))
    }
    mint.command = argv
    mint.running = true
    return true
  }

  // One queue for status-only verbs: a Process ignores command while running.
  property var queued: []

  function runQuiet(argv, complaint) {
    root.queued = root.queued.concat([{ argv: [root.fleaCommand].concat(argv), complaint: complaint }])
    root.nextQuiet()
  }

  function nextQuiet() {
    if (quiet.running || root.queued.length === 0) {
      return
    }
    var next = root.queued[0]
    root.queued = root.queued.slice(1)
    root.complaint = next.complaint
    quiet.command = next.argv
    quiet.running = true
  }

  property string complaint: ""

  Process {
    id: quiet
    running: false
    onExited: function (code) {
      if (code !== 0) {
        root.failed(root.complaint)
      } else {
        root.reread()
      }
      root.nextQuiet()
    }
  }

  // Main rule 10: `p` on a row, whichever section it is in.
  function pin(path, pinned) {
    root.pinAll([path], pinned)
  }

  function pinAll(paths, pinned) {
    if (paths.length === 0) {
      return
    }
    root.runQuiet(["shelf", pinned ? "pin" : "unpin"].concat(Exact.args(paths)), "The shelf could not pin that item.")
  }

  // Main rule 6: the reference leaves the pile and the file it names is not touched.
  function forget(path) {
    root.runQuiet(["shelf", "forget", Exact.arg(path)], "The shelf kept that row.")
  }

  property string token: ""

  Process {
    id: mint
    running: false
    // Sample input, the whole of stdout: 9f2c1d0e7a4b5c6d8e9f0a1b2c3d4e5f
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.token = String(text).trim()
    }
    stderr: StdioCollector { id: mintError; waitForEnd: true }
    // The status decides, not the text: a refused drag can still have printed something.
    onExited: function (code) {
      if (code === 0 && root.token.length > 0) {
        root.minted(root.token, root.moving)
      } else {
        root.failed(mintError.text.length > 0 ? String(mintError.text).trim()
                                              : "The shelf could not start that drag.")
      }
      root.token = ""
    }
  }

  // Rule 11 and directive 59: key hints and Shelf settings are read from Flea's file.
  readonly property string fleaStatePath: (Quickshell.env("XDG_STATE_HOME") || root.home + "/.local/state") + "/flea/ui.json"
  property string fleaSettings: ""
  readonly property bool keyHints: Model.keyHintsOf(root.fleaSettings)
  readonly property bool hyprlandIcons: {
    var display = Model.parsedOr(root.fleaSettings).display
    return !!display && display.hyprlandIcons === true
  }
  readonly property var shelfSettings: Model.shelfOf(root.fleaSettings)

  FileView {
    id: fleaState
    path: root.fleaStatePath
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.fleaSettings = fleaState.text()
    // No Flea has ever run here, so every setting is its own default.
    onLoadFailed: root.fleaSettings = ""
  }

  // Main rule 4's budget: a size is asked only while drawing, one path at a time, never twice.
  property bool drawing: false
  property var sizes: ({})
  property string asking: ""

  // Main rule 9: the captures are listed before the card's first frame, so the ask rides the open.
  onDrawingChanged: {
    if (root.drawing) {
      root.thumbs = Model.thumbsFound(root.thumbs)
    }
    root.askCaptures()
    root.askSize()
    root.askThumbs()
    fast.running = root.drawing
  }
  onPileChanged: root.askSize()

  // What the card is drawing, which sizes and thumbnails follow.
  readonly property var downloads: downloadsList.downloads
  readonly property var drawnRows: Model.rows(root.pile, root.captures, undefined, downloadsList.downloads)
  onDrawnRowsChanged: {
    root.sizes = Model.keep(root.sizes, root.drawnRows)
    root.thumbs = Model.keep(root.thumbs, root.drawnRows)
    root.askSize()
    root.askThumbs()
  }

  // Main rule 4: one path-addressed thumbnail request while drawing and none closed.
  property var thumbs: ({})

  property var asked: []

  function askThumbs() {
    if (thumber.running || !root.drawing) {
      return
    }
    var wanted = Model.thumbWanted(root.drawnRows, root.thumbs)
    if (wanted.length === 0) {
      return
    }
    root.asked = wanted
    thumber.command = [root.fleaCommand, "shelf", "thumb"].concat(Exact.args(wanted))
    thumber.running = true
  }

  Process {
    id: thumber
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.thumbs = Model.thumbsFrom(text, root.thumbs)
    }
    stderr: StdioCollector { waitForEnd: true }
    // A path the run did not answer for becomes none, so a failed run does not respawn forever.
    onExited: {
      root.thumbs = Model.thumbsNone(root.asked, root.thumbs)
      root.asked = []
      root.askThumbs()
    }
  }

  function askSize() {
    if (measure.running || !root.drawing) {
      return
    }
    var path = Model.nextSize(root.drawnRows, root.sizes)
    if (path.length === 0) {
      return
    }
    root.asking = path
    measure.command = [root.fleaCommand, "shelf", "size", Exact.arg(path)]
    measure.running = true
  }

  // Sample input: `4096 1`, bytes then cut-short; an unreadable path answers -1 and is not re-asked.
  function answered(text) {
    var fields = String(text).trim().split(" ")
    var bytes = Number(fields[0])
    var next = {}
    for (var path in root.sizes) {
      next[path] = root.sizes[path]
    }
    next[root.asking] = isFinite(bytes) && fields.length === 2
      ? { bytes: bytes, partial: fields[1] === "1" }
      : { bytes: -1, partial: false }
    root.sizes = next
    root.asking = ""
    root.askSize()
  }

  // ShelfEmpty rule 4: the backend resolves the capture directories; the widget stays a display.
  property var captures: []

  function askCaptures() {
    // Neither kind checked is no captures; an in-flight listing is not re-asked.
    if (!Model.wantsCaptures(root.shelfSettings)) {
      if (root.captures.length > 0) {
        root.captures = []
      }
      return
    }
    if (list.running || !root.drawing) {
      return
    }
    list.command = [root.fleaCommand, "shelf", "captures",
                    String(root.shelfSettings.recent), Model.kindsArg(root.shelfSettings), "--identity"]
    list.running = true
  }

  // Rule 9 and directive 58: captures and downloads refresh within a second while the card is up.
  ShelfDownloads {
    id: downloadsList
    fleaCommand: root.fleaCommand
    settings: root.shelfSettings
    drawing: root.drawing
  }

  Timer {
    id: fast
    interval: root.millisecondsPerSecond
    running: false
    repeat: true
    onTriggered: {
      root.askCaptures()
      downloadsList.ask()
    }
  }

  Process {
    id: list
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        var next = Model.parseCaptures(text)
        if (!Rows.same(root.captures, next)) root.captures = next
      }
    }
    stderr: StdioCollector { waitForEnd: true }
  }

  // Keys: enter opens or reveals; Actions rule 1: every action is a flea shelf call.
  function open(path) {
    root.runQuiet(["shelf", "open", Exact.arg(path)], "That item could not be opened.")
  }

  function reveal(path) {
    root.runQuiet(["shelf", "reveal", Exact.arg(path)], "That item could not be revealed.")
  }

  // ShelfEmpty rule 5: a capture click is the drop call, with one path.
  function add(path) {
    root.addAll([path])
  }

  function addAll(paths) {
    if (paths.length === 0) {
      return
    }
    root.runQuiet(["shelf", "add"].concat(Exact.args(paths)), "The shelf could not take that item.")
  }

  Process {
    id: measure
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.answered(text)
    }
    stderr: StdioCollector { waitForEnd: true }
  }

  // Summon: keybind, CLI and card meet in the state directory; every write is one ring.
  signal summoned(string text)
  signal summonMissing()
  signal summonChecked(int id, string kind, string text)
  signal cleared(int count)
  function confirmBell(id) { bellConfirm.request(id) }

  SummonConfirm {
    id: bellConfirm
    path: root.stateDir + "/summon.json"
    onFinished: function (id, kind, text) { root.summonChecked(id, kind, text) }
  }

  FileView {
    id: bell
    path: root.stateDir + "/summon.json"
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: root.summoned(bell.text())
    onLoadFailed: function (error) {
      if (error === FileViewError.FileNotFound) {
        root.summonMissing()
      }
    }
  }

  // The verbs that change the pile and answer with one number: how many the shelf cleared or put back.
  property string pending: ""

  function clear() {
    root.runVerb("clear", ["shelf", "clear"])
  }

  function restore(index) {
    root.runVerb("restore", ["shelf", "restore", String(index + 1)])
  }

  // Keys board: z undoes; the backend says which of clear and move is newer.
  signal undone(string kind, int count)

  function undo() {
    root.runVerb("undo", ["shelf", "undo"])
  }

  function runVerb(name, argv) {
    if (verb.running) {
      return
    }
    root.pending = name
    verb.command = [root.fleaCommand].concat(argv)
    verb.running = true
  }

  Process {
    id: verb
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        var count = parseInt(String(text).trim(), 10)
        if (root.pending === "clear" && isFinite(count)) {
          root.cleared(count)
        }
        // Empty stdout is a partial reversal; the error slot speaks instead.
        if (root.pending === "undo" && String(text).trim().length > 0) {
          var said = Model.undone(String(text))
          root.undone(said.kind, said.count)
        }
        root.pending = ""
        file.reload()
        root.askPiles()
      }
    }
    stderr: StdioCollector { waitForEnd: true }
    onExited: function (code) { if (code !== 0) root.failed("That action could not be completed.") }
  }

  // Summon rule 4: one shelf, plus the last five piles, which the card's own menu lists.
  property var piles: []

  function askPiles() {
    if (pileList.running) {
      return
    }
    pileList.command = [root.fleaCommand, "shelf", "piles"]
    pileList.running = true
  }

  Process {
    id: pileList
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.piles = Model.parsePiles(text)
    }
    stderr: StdioCollector { waitForEnd: true }
  }

  // A watch cannot fire for a file that does not exist yet, so the first drop is found by this.
  Timer {
    interval: root.refreshIntervalSec * root.millisecondsPerSecond
    running: true
    repeat: true
    onTriggered: {
      file.reload()
      bell.reload()
      // ShelfEmpty rule 4: the tray is listed while the card is up, within one poll.
      root.askCaptures()
    }
  }
}
