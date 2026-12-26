import QtQuick
import Quickshell.Io
import "Model.js" as Model
import "Rows.js" as Rows

// The optional recent Downloads listing. It asks the backend only while the card is drawing, on
// open and on each re-read while it is up, so a closed shelf runs no process for it at all.
Item {
  id: root
  visible: false

  property string fleaCommand: "flea"
  property var settings: ({})
  property bool drawing: false
  property var downloads: []

  onDrawingChanged: {
    if (!root.drawing && root.downloads.length > 0) {
      root.downloads = []
    }
    ask()
  }
  onSettingsChanged: ask()

  function ask() {
    if (!Model.wantsDownloads(root.settings)) {
      if (root.downloads.length > 0) {
        root.downloads = []
      }
      return
    }
    if (list.running || !root.drawing) {
      return
    }
    list.command = [root.fleaCommand, "shelf", "downloads", String(root.settings.recent), "--identity"]
    list.running = true
  }

  Process {
    id: list
    running: false
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        var next = root.drawing && Model.wantsDownloads(root.settings) ? Model.parseCaptures(text) : []
        // Asked every second, so the same answer keeps the list and the rows drawn from it.
        if (!Rows.same(root.downloads, next)) {
          root.downloads = next
        }
      }
    }
    stderr: StdioCollector { waitForEnd: true }
  }
}
