import QtQuick
import Quickshell.Io

// Dedicated non-watched reader for fresh ordered confirmation reads of summon.json.
Item {
  id: root
  visible: false

  property string path: ""
  property int activeId: 0
  property int queuedId: 0
  property bool busy: false
  property bool draining: false
  property bool inSignal: false
  property bool tornDown: false

  signal finished(int id, string kind, string text)

  Component.onDestruction: {
    root.tornDown = true
    root.activeId = 0
    root.queuedId = 0
    root.busy = false
    root.draining = false
  }

  function scheduleDrain() {
    if (root.draining || root.tornDown) return
    root.draining = true
    Qt.callLater(root.drainQueued)
  }

  function startRead(id) {
    root.activeId = id
    root.queuedId = 0
    root.busy = true
    if (reader.path !== root.path) {
      reader.path = root.path
    } else {
      reader.reload()
    }
  }

  function emitFinished(id, kind, text) {
    if (root.tornDown || id <= 0) return
    var prev = root.inSignal
    root.inSignal = true
    try {
      root.finished(id, kind, text)
    } finally {
      root.inSignal = prev
    }
  }

  function request(id) {
    if (root.tornDown || id <= 0) return
    if (root.busy || root.inSignal) {
      root.queuedId = id
      if (root.inSignal && root.activeId === 0) {
        root.busy = true
        root.scheduleDrain()
      }
      return
    }
    if (!root.path) {
      root.emitFinished(id, "err", "")
      return
    }
    root.startRead(id)
  }

  function drainQueued() {
    root.draining = false
    if (root.tornDown || root.activeId > 0) return
    var next = root.queuedId
    root.queuedId = 0
    if (next <= 0) {
      root.busy = false
      return
    }
    if (!root.path) {
      root.busy = false
      root.emitFinished(next, "err", "")
      return
    }
    root.startRead(next)
  }

  function complete(kind, text) {
    if (root.tornDown) return
    var id = root.activeId
    if (id <= 0) return
    root.activeId = 0
    if (root.queuedId > 0) {
      root.busy = true
      root.scheduleDrain()
      return
    }
    root.busy = false
    root.emitFinished(id, kind, text)
  }

  FileView {
    id: reader
    path: ""
    watchChanges: false
    printErrors: false
    onLoaded: root.complete("ok", reader.text())
    onLoadFailed: function (error) {
      root.complete(error === FileViewError.FileNotFound ? "missing" : "err", "")
    }
  }
}
