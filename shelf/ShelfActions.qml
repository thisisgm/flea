import QtQuick
import Quickshell.Io
import "Exact.js" as Exact
import "Run.js" as Run

// The doing half of the shelf. Actions rule 1: every action is a `flea shelf` call, so this starts
// processes and parses their lines and knows nothing else about files.
Item {
  id: root
  visible: false

  // The flea that owns the pile, which the service resolved from the plugin's own setting.
  property string fleaCommand: "flea"
  property var run: Run.idle()
  signal landed(string sentence)
  // An action asked for while one is already running: the card says so rather than losing it.
  signal refused(string why)
  // The pile changed under an action, so whoever owns the file is told to read it again.
  signal ran()
  // What the running action is, so its result can be named when it lands.
  property string runVerb: ""
  property string runDest: ""
  property int runFailed: 0
  property string runError: ""

  // One file action at a time, a trash included: two of them on one pile would race for its rows.
  readonly property bool busy: action.busy || trashCall.busy
  readonly property bool trashing: trashCall.busy

  function start(verb, dest, argv, paths) {
    if (paths.length === 0) {
      return
    }
    if (root.busy) {
      root.refused("The shelf is still busy with the last one.")
      return
    }
    root.runVerb = verb
    root.runDest = dest
    // What this run handed over, which is the chosen rows and not the whole pile.
    root.sending = paths.length
    root.runFailed = 0
    root.runError = ""
    action.ask([root.fleaCommand, "shelf"].concat(argv, Exact.args(paths)))
  }

  function transfer(moving, dest, paths) {
    root.start(moving ? "Moved" : "Copied", dest, [moving ? "move" : "copy", Exact.arg(dest)], paths)
  }

  function zip(date, paths) {
    root.start("Zipped", String(paths.length), ["zip", date], paths)
  }

  function send(peer, paths) {
    root.start("Sent", peer, ["send", peer], paths)
  }

  // The address says which device, because two of them can carry one name.
  function sendLocal(device, paths) {
    root.start("Sent", device.label, ["localsend-send", device.address, device.name], paths)
  }

  // Move to Trash is its own short process, not a transfer: it never reports progress lines. Each path
  // comes with the identity its row was listed with, which Listed.js pairs up.
  function trash(paths, listed) {
    if (paths.length === 0) {
      return
    }
    if (root.busy) {
      root.refused("The shelf is still busy with the last one.")
      return
    }
    trashCall.ask([root.fleaCommand, "shelf", "trash"].concat(listed))
  }

  ShelfCall {
    id: trashCall
    // Sample input, the whole of stdout: 2, how many items moved.
    onAnswered: function (code, out, err) {
      root.ran()
      if (code === 0) {
        root.landed(Run.trashedText(Number(out)))
      } else {
        root.refused(Run.errorText(err) || Run.WORDS.trashFailed)
      }
    }
  }

  // LocalSend is offered only when localsend-cli is detected, and its peers are discovered on open.
  property bool localAvailable: false
  property var localPeers: []
  property string localError: ""
  readonly property bool localScanning: localScan.busy

  function askLocalAvailable() {
    if (localCheck.running) {
      return
    }
    localCheck.command = [root.fleaCommand, "shelf", "localsend"]
    localCheck.running = true
  }

  function askLocalPeers() {
    if (localScan.busy) {
      return
    }
    root.localPeers = []
    root.localError = ""
    localScan.ask([root.fleaCommand, "shelf", "localsend-peers"])
  }

  Process {
    id: localCheck
    running: false
    stderr: StdioCollector { waitForEnd: true }
    onExited: function (code) { root.localAvailable = code === 0 }
  }

  ShelfCall {
    id: localScan
    onAnswered: function (code, out, err) {
      root.localError = code === 0 ? "" : Run.errorText(err) || Run.WORDS.scanFailed
      root.localPeers = code === 0 ? Run.devices(out) : []
    }
  }

  // esc while an action runs, which the transfer reads as its own cancel rather than a kill.
  function cancelRun() {
    if (stop.running) {
      return
    }
    stop.command = [root.fleaCommand, "shelf", "cancel"]
    stop.running = true
  }

  ShelfCall {
    id: action
    parts: 2
    stdout: SplitParser {
      splitMarker: "\n"
      onRead: function (line) { root.sampled(line) }
    }
    onAnswered: function (code, _out, err) { root.finished(code, err) }
  }

  Process {
    id: stop
    running: false
    onExited: function (code) {
      if (code !== 0) {
        root.refused("The transfer could not be cancelled.")
      }
    }
  }

  // Sample input, one JSON object per line:
  //   {"t":"transferitem","ok":false,"err":"drafts is read-only for cover-grade.jpg"}
  //   {"t":"transferdone","ok":3,"cancelled":false}
  function sampled(line) {
    var next = Run.sampled(root.run, line, root.runDest)
    root.run = next
    var wire
    try {
      wire = JSON.parse(line)
    } catch (e) {
      return
    }
    // The one sentence a partial failure gets: the first thing that could not be done, named.
    if (wire && wire.t === "transferitem" && wire.ok === false) {
      root.runFailed += 1
      if (root.runError.length === 0) {
        root.runError = String(wire.err || "")
      }
    }
    // A send counts nothing, so this line is all that tells a cancel from a refusal.
    if (wire && wire.t === "sendcancelled") {
      root.cancelled = true
    }
    if (wire && wire.t === "transferdone") {
      root.ok = Number(wire.ok) || 0
      root.cancelled = wire.cancelled === true
    }
  }

  property int ok: 0
  property int sending: 0
  property bool cancelled: false

  function finished(code, err) {
    root.run = Run.idle()
    root.ran()
    if (root.runVerb === "Zipped") {
      root.landed(code === 0 ? Run.zippedText(Number(root.runDest)) : "That pile could not be zipped.")
    } else if (root.runVerb === "Sent") {
      if (code === 0) {
        root.landed(Run.sentText(root.sending, root.runDest))
      } else if (root.cancelled) {
        root.landed("Cancelled")
      } else {
        root.refused(Run.errorText(err) || Run.WORDS.sendFailed)
      }
    } else if (root.runVerb.length > 0) {
      var sentence = root.cancelled
                     ? "Cancelled"
                     : Run.movedText(root.runVerb, root.ok, root.runFailed, root.ok + root.runFailed,
                                     Run.destName(root.runDest), root.runError)
      // A run that died before its first item reports no counts at all, so the exit status is the
      // only thing left that knows a copy did not happen.
      root.landed(sentence.length > 0 || code === 0 ? sentence : Run.runFailedText(root.runVerb))
    }
    root.runVerb = ""
    root.ok = 0
    root.runFailed = 0
    root.cancelled = false
  }

  // The flyouts' own rows: Flea's places, and Taildrop's peers.
  property var places: []
  property var peers: []
  // Actions rule 3: unavailable by configuration disappears, so a box whose peers call fails has
  // no Tailscale and loses the Send action rather than being offered an empty flyout.
  property bool peerable: true

  function askPlaces() {
    if (placeList.running) {
      return
    }
    placeList.command = [root.fleaCommand, "shelf", "places"]
    placeList.running = true
  }

  function askPeers() {
    if (peerList.running) {
      return
    }
    peerList.command = [root.fleaCommand, "shelf", "peers"]
    peerList.running = true
  }

  Process {
    id: placeList
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.places = Run.lines(text)
    }
    stderr: StdioCollector { waitForEnd: true }
    onExited: function (code) {
      if (code !== 0) {
        root.refused("Flea could not list its places.")
      }
    }
  }

  Process {
    id: peerList
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.peers = Run.lines(text)
    }
    stderr: StdioCollector { waitForEnd: true }
    onExited: function (code) { root.peerable = code === 0 }
  }

  // The chooser, which is Flea's own picker: it answers with a directory or with nothing.
  signal browsed(string dest)

  function choose(title, start) {
    if (chooser.running) {
      return
    }
    chooser.command = [root.fleaCommand, "shelf", "choose", title, start]
    chooser.running = true
  }

  Process {
    id: chooser
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        var dest = String(text).trim()
        if (dest.length > 0) {
          root.browsed(dest)
        }
      }
    }
    stderr: StdioCollector { waitForEnd: true }
    // A chooser that never opened answers with nothing, which is the same silence as a cancel.
    onExited: function (code) {
      if (code !== 0) {
        root.refused("The folder chooser could not open.")
      }
    }
  }

  // The window's clipboard owner offers files and paths without occupying the transfer's slot.
  function clip(paths) {
    if (paths.length === 0 || clipper.running) {
      return
    }
    clipper.count = paths.length
    clipper.command = [root.fleaCommand, "shelf", "clip"].concat(Exact.args(paths))
    clipper.running = true
  }

  Process {
    id: clipper
    property int count: 0
    running: false
    stderr: StdioCollector { waitForEnd: true }
    onExited: function (code) {
      if (code === 0) {
        root.landed(Run.clippedText(clipper.count))
      } else {
        root.refused(Run.WORDS.clipFailed)
      }
    }
  }
}
