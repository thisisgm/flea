import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Help.js" as Help

// The `?` overview inside the card: the same keyboard the card already answers, in one calm list.
Item {
  id: root

  property color foreground: Commons.Color.popups.text
  property color muted: Qt.darker(foreground, 1.55)
  property color accent: Commons.Color.accent
  property string fontFamily: Style.font.family
  property real pad: Style.spacing.rowPaddingX
  readonly property var shortcuts: Help.rows()
  signal dismissed()

  implicitHeight: column.implicitHeight

  Column {
    id: column
    width: parent.width
    spacing: Style.space(6)

    Item {
      width: parent.width
      height: Style.space(23)

      Text {
        anchors.verticalCenter: parent.verticalCenter
        x: root.pad
        text: "KEYBOARD SHORTCUTS"
        color: root.foreground
        font.family: root.fontFamily
        font.pixelSize: Style.font.caption
        textFormat: Text.PlainText
      }

      Text {
        anchors.verticalCenter: parent.verticalCenter
        anchors.right: parent.right
        anchors.rightMargin: root.pad
        text: "?  esc"
        color: root.foreground
        font.family: root.fontFamily
        font.pixelSize: Style.font.caption
        textFormat: Text.PlainText

        TapHandler { onSingleTapped: root.dismissed() }
      }
    }

    // One grid, so the widest pair of keys sets the key column and every label starts on one line. The
    // keys sit in a Row: a nested layout fills by default, which pulled a pair apart and starved the label.
    GridLayout {
      x: root.pad
      width: parent.width - root.pad * 2
      columns: 2
      columnSpacing: Style.space(12)
      rowSpacing: Style.space(6)

      Repeater {
        model: root.shortcuts

        Row {
          id: caps
          required property int index
          required property var modelData
          Layout.row: caps.index
          Layout.column: 0
          Layout.alignment: Qt.AlignLeft | Qt.AlignVCenter
          spacing: Style.space(4)

          Repeater {
            model: caps.modelData.keys

            Rectangle {
              id: cap
              required property string modelData
              implicitWidth: keyText.implicitWidth + Style.space(10)
              implicitHeight: Math.max(Style.space(18), keyText.implicitHeight)
              radius: Math.min(Style.cornerRadius, Style.space(4))
              color: Style.hoverFill
              border.width: 1
              border.color: Util.alpha(root.muted, 0.35)

              Text {
                id: keyText
                anchors.centerIn: parent
                text: cap.modelData
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.caption
                textFormat: Text.PlainText
              }
            }
          }
        }
      }

      // A label too long for its column takes a second line and is never cut.
      Repeater {
        model: root.shortcuts

        Text {
          id: label
          required property int index
          required property var modelData
          Layout.row: label.index
          Layout.column: 1
          Layout.fillWidth: true
          Layout.minimumHeight: Style.space(24)
          text: label.modelData.label
          color: root.foreground
          font.family: root.fontFamily
          font.pixelSize: Style.font.bodySmall
          verticalAlignment: Text.AlignVCenter
          wrapMode: Text.Wrap
          textFormat: Text.PlainText
        }
      }
    }
  }
}
