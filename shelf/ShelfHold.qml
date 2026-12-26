import QtQuick
import "Rows.js" as Rows

// The second press of a double-click lands on whatever row has moved under the pointer by then, so a
// row action waits while a trash is out, and for one double-click after the rows move or an action runs.
Item {
  id: root
  visible: false

  property var rows: []
  property bool busy: false
  readonly property bool held: root.busy || settle.running
  property string order: ""

  // True when the action may run, and the wait it starts is what stops the press after it.
  function take() {
    if (root.held) {
      return false
    }
    settle.restart()
    return true
  }

  onBusyChanged: settle.restart()
  onRowsChanged: {
    var now = Rows.order(root.rows)
    if (now !== root.order) {
      root.order = now
      settle.restart()
    }
  }

  Timer {
    id: settle
    interval: Qt.styleHints.mouseDoubleClickInterval
  }
}
