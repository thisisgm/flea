import QtQuick
import QtQuick.Layouts
import qs.Commons
import "Model.js" as Model
import "RowActions.js" as RowActions

// The calm hover actions a row shows without leaving the card: Open, Reveal in Flea, Copy to
// clipboard, Send via LocalSend when installed, and Move to Trash.
RowLayout {
  id: root

  required property var card
  signal requested(string action)

  // The buttons meet edge to edge: each one's own padding parts the icons, and the name keeps the rest.
  spacing: 0

  readonly property var actions: RowActions.actions(root.card.localSendAvailable)

  Repeater {
    model: root.actions

    Item {
      id: slot
      required property var modelData
      Layout.alignment: Qt.AlignVCenter
      // Never under 24 px a side, which the smallest text size would otherwise give.
      implicitWidth: Math.max(24, button.implicitWidth)
      implicitHeight: Math.max(24, button.implicitHeight)

      ShelfActionButton {
        id: button
        anchors.fill: parent
        path: slot.modelData.glyph === "" ? "" : Model.ACTION_GLYPHS[slot.modelData.glyph]
        brand: slot.modelData.brand || "tailscale"
        roundedCut: root.card.roundedCut
        tooltipText: slot.modelData.label
        foreground: root.card.foreground
        onClicked: root.requested(slot.modelData.id)
      }
    }
  }
}
