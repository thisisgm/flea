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

  signal finished(int id, string kind, string text)

  function request(id) {
    if (!root.path) {
      root.finished(id, "err", "")
      return
    }
    if (root.busy) {
      root.queuedId = id
      return
    }
    root.activeId = id
    root.queuedId = 0
    root.busy = true
    if (reader.path !== root.path) {
      reader.path = root.path
    } else {
      reader.reload()
    }
  }

  function complete(kind, text) {
    var id = root.activeId
    root.activeId = 0
    root.busy = false
    if (root.queuedId > 0) {
      var next = root.queuedId
      root.queuedId = 0
      root.request(next)
      return
    }
    if (id > 0) root.finished(id, kind, text)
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
