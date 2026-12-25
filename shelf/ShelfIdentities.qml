import QtQuick
import "Exact.js" as Exact
import "Listed.js" as Listed

// Which file each of the pile's rows stands for, asked while the card draws them. It is not polled: a
// file replaced under an open card is refused once, and the refusal is what asks again.
Item {
  id: root
  visible: false

  property string fleaCommand: "flea"
  property bool drawing: false
  property var rows: []
  property var held: ({})
  property var asked: []
  // The rows changed while an answer was out, so it is asked for once more when that lands.
  property bool again: false
  readonly property string wanted: root.drawing ? Listed.unknown(root.rows).join("\n") : ""
  onWantedChanged: root.refresh()

  function refresh() {
    var paths = root.drawing ? Listed.unknown(root.rows) : []
    if (paths.length === 0) {
      root.held = ({})
      return
    }
    if (call.ask([root.fleaCommand, "shelf", "identity"].concat(Exact.args(paths)))) {
      root.asked = paths
    } else {
      root.again = true
    }
  }

  ShelfCall {
    id: call
    onAnswered: function (code, out, _err) {
      root.held = code === 0 && root.drawing ? Listed.answers(root.asked, out) : ({})
      if (root.again) {
        root.again = false
        root.refresh()
      }
    }
  }
}
