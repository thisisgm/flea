import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Ui/PanelActionButton's shape with Flea's own mark as its ink: the OEM button draws a nerd glyph
// from a string, and this project's icon language is the Omarchy cut.
BorderSurface {
  id: root

  property string path: ""
  property string brand: "tailscale"
  property string text: ""
  property bool roundedCut: false
  property string tooltipText: ""
  property color foreground: Commons.Color.popups.text
  property bool hasCursor: false
  property real iconSize: Style.font.icon
  property real size: Math.max(Style.space(22), iconSize + Style.spacing.sm * 2)

  signal clicked()

  readonly property bool hot: (mouse.containsMouse || root.hasCursor) && root.enabled

  implicitWidth: size
  implicitHeight: size
  radius: Style.cornerRadius
  color: root.hot ? Style.hoverFillFor(root.foreground, root.foreground) : "transparent"
  borderSpec: Border.none()

  Behavior on color { ColorAnimation { duration: 60 } }

  readonly property color ink: root.enabled ? root.foreground : Qt.darker(root.foreground, 2.0)

  // Only the ink this button draws is built. With no path and no text that is the brand's own mark:
  // Taildrop's or LocalSend's.
  Loader {
    anchors.centerIn: parent
    sourceComponent: root.text !== "" ? word : root.path !== "" ? glyph
                   : root.brand === "localsend" ? localSendMark : tailscaleMark
  }

  Component {
    id: word
    Text {
      text: root.text
      color: root.ink
      font.family: Style.font.family
      font.pixelSize: Style.font.bodySmall
      font.bold: true
      textFormat: Text.PlainText
    }
  }

  Component {
    id: glyph
    ShelfGlyph {
      width: root.iconSize
      height: root.iconSize
      path: root.path
      roundedCut: root.roundedCut
      color: root.ink
    }
  }

  Component {
    id: tailscaleMark
    ShelfTailscaleMark { iconSize: root.iconSize; color: root.ink }
  }

  Component {
    id: localSendMark
    ShelfLocalSendMark { iconSize: root.iconSize; color: root.ink }
  }

  MouseArea {
    id: mouse
    anchors.fill: parent
    hoverEnabled: true
    cursorShape: Qt.PointingHandCursor
    onClicked: root.clicked()
  }

  PanelToolTip {
    visible: root.tooltipText !== "" && mouse.containsMouse
    text: root.tooltipText
  }
}
