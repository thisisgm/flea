import QtQuick
import QtQuick.Layouts
import qs.Commons
import qs.Ui
import "Exact.js" as Exact
import "Model.js" as Model

// One row of the card, Main board rules 3, 4 and 6: a separator and a section header when the row
// opens a group, then the row itself in the shape panels/dropbox gives its FileRow, a CursorSurface
// with the mark slot on the centre line, the name, the size and one trailing control.
Column {
  id: row
  // The card this row belongs to: its palette, its cursor, its chosen set and its signals.
  required property var card
  required property int index
  required property var modelData
  width: parent ? parent.width : 0
  spacing: Style.space(10)
  readonly property bool picked: row.card.chosen[row.modelData.path] === true
  readonly property string caption: Model.captionFor(row.card.rows, row.index, row.card.kinds)
  // Rule 4: a thumbnail path may be evicted before decode; the failed Image falls back to its kind.
  readonly property string thumb: Model.thumbFor(row.card.thumbs, row.modelData)
  readonly property bool thumbDrawn: row.thumb.length > 0 && shot.status === Image.Ready

  PanelSeparator {
    visible: row.caption.length > 0 && (row.index > 0 || row.card.emptyShown)
    width: parent.width
    foreground: row.card.foreground
  }

  PanelSectionHeader {
    visible: row.caption.length > 0
    width: parent.width
    text: row.caption.toUpperCase()
    foreground: row.card.foreground
    fontFamily: row.card.fontFamily
  }

  // Directive 68: Flea's own list row, square and full width; ui/Row.qml is where the fills come from.
  Item {
    id: lift
    width: parent.width
    // The cursor paints one row whichever hand moved it; hover sets cursorIndex on the way in.
    readonly property bool hasCursor: row.card.cursorIndex === row.index
    implicitHeight: Math.max(name.implicitHeight, trailing.implicitHeight) + Style.spacing.rowPaddingX

    Rectangle {
      anchors.fill: parent
      color: lift.hasCursor ? Util.alpha(row.card.accent, Style.selectedFillAlpha)
           : row.picked ? Style.selectionFillFor(row.card.foreground, row.card.accent)
           : "transparent"
    }

    // Twice the hairline, the cursor mark a list row carries against its own left edge.
    Rectangle {
      visible: lift.hasCursor
      width: Style.spacing.hairline * 2
      height: parent.height
      color: row.card.accent
    }

    MouseArea {
      id: rowMouse
      anchors.fill: parent
      hoverEnabled: true
      preventStealing: true
      cursorShape: Qt.PointingHandCursor
      acceptedButtons: Qt.LeftButton
      // Rule 11: the token is minted on press; the carry waits for the drag distance.
      property point pressAt: Qt.point(0, 0)
      // A ctrl or shift press is a marking gesture, so it mints nothing and carries nothing.
      property bool marking: false
      onPressed: function (mouse) {
        rowMouse.pressAt = Qt.point(mouse.x, mouse.y)
        rowMouse.marking = (mouse.modifiers & (Qt.ControlModifier | Qt.ShiftModifier)) !== 0
        if (rowMouse.marking) {
          return
        }
        row.card.pressing = true
        row.card.carriedPaths = Model.carryPaths(row.card.chosen, row.card.rows, row.index)
      }
      onPositionChanged: function (mouse) {
        if (!rowMouse.pressed || rowMouse.marking) {
          return
        }
        var dx = mouse.x - rowMouse.pressAt.x
        var dy = mouse.y - rowMouse.pressAt.y
        if (Math.abs(dx) + Math.abs(dy) >= Qt.styleHints.startDragDistance) {
          row.card.wantCarry()
        }
      }
      onReleased: row.card.dropCarry()
      onCanceled: row.card.dropCarry()
      onDoubleClicked: function (mouse) {
        if ((mouse.modifiers & (Qt.ControlModifier | Qt.ShiftModifier)) !== 0) {
          return
        }
        row.card.resting = false
        row.card.cursorIndex = row.index
        row.card.openRequested(row.modelData.path)
      }
      // Rule 3: ctrl, shift and plain click, Flea's own listing contract.
      onClicked: function (mouse) {
        if ((mouse.modifiers & Qt.ControlModifier) !== 0) {
          row.card.markRow(row.index)
        } else if ((mouse.modifiers & Qt.ShiftModifier) !== 0) {
          row.card.markRange(row.index)
        } else {
          row.card.clearMarks(row.index)
          if (row.modelData.section === Model.CAPTURE) {
            row.card.captureAddRequested(row.index)
          }
        }
      }

      // Rule 9: the row's own full path is its tooltip, so the card never spends a line on it.
      PanelToolTip {
        visible: parent.containsMouse
        text: Exact.shown(row.modelData.path)
        fontFamily: row.card.fontFamily
      }
    }

    // One hover source for the whole lift, so the buttons keep the row while the pointer is on them.
    HoverHandler {
      id: rowHover
      onHoveredChanged: {
        if (rowHover.hovered) {
          // The strip's own focus keeps the row it was opened for, even as rows slide under the pointer.
          if (row.card.stripIndex < 0) {
            row.card.resting = false
            row.card.cursorIndex = row.index
            row.card.held = row.card.rows[row.index] || null
          }
          row.card.hoveredIndex = row.index
        } else if (row.card.hoveredIndex === row.index) {
          row.card.hoveredIndex = -1
        }
      }
    }

    RowLayout {
      anchors.left: parent.left
      anchors.right: parent.right
      anchors.verticalCenter: parent.verticalCenter
      anchors.leftMargin: Style.spacing.rowPaddingX
      anchors.rightMargin: Style.spacing.rowPaddingX
      spacing: Style.spacing.rowGap

      // Rules 3 and 4: one slot for both kind and mark.
      Item {
        id: slot
        Layout.alignment: Qt.AlignVCenter
        implicitWidth: row.card.slotSize
        implicitHeight: row.card.slotSize
        // Rule 3: the mark box is there under hover or while anything is marked; otherwise the kind.
        readonly property bool choosing: row.card.chosenCount > 0 || row.card.hoveredIndex === row.index

        Image {
          id: shot
          anchors.fill: parent
          visible: !slot.choosing && row.thumbDrawn
          source: row.thumb.length > 0 ? "file://" + row.thumb : ""
          // Capped to the slot, the way ui/Row.qml sizes it, never the cache file's own 256.
          sourceSize.width: row.card.slotSize * Screen.devicePixelRatio
          sourceSize.height: row.card.slotSize * Screen.devicePixelRatio
          fillMode: Image.PreserveAspectFit
          // A synchronous decode would land on the bar's own frame.
          asynchronous: true
        }

        ShelfGlyph {
          anchors.fill: parent
          visible: !slot.choosing && !row.thumbDrawn
          path: Model.glyphFor(row.modelData)
          roundedCut: row.card.roundedCut
          color: row.card.foreground
        }

        ShelfCheck {
          anchors.centerIn: parent
          visible: slot.choosing
          on: row.picked
          roundedCut: row.card.roundedCut
          foreground: row.card.foreground

          // A click on the box marks the row and nothing else: it never moves the cursor.
          MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton
            onClicked: row.card.markRow(row.index)
          }
        }
      }

      Text {
        id: name
        Layout.fillWidth: true
        text: row.modelData.name
        color: row.card.foreground
        font.family: row.card.fontFamily
        font.pixelSize: Style.font.body
        elide: Text.ElideMiddle
        textFormat: Text.PlainText
      }

      // Rule 3: the family is monospace, so the sizes are tabular without a font feature. The hover
      // actions exist only on the row under the pointer, so every other name keeps its full width.
      Item {
        id: meta
        Layout.alignment: Qt.AlignVCenter
        implicitWidth: Math.max(sizeLabel.implicitWidth, hoverActions.implicitWidth)
        implicitHeight: Math.max(sizeLabel.implicitHeight, hoverActions.implicitHeight)

        Text {
          id: sizeLabel
          anchors.right: parent.right
          anchors.verticalCenter: parent.verticalCenter
          visible: !hoverActions.active
          text: Model.sizeText(row.modelData)
          color: row.card.muted
          font.family: row.card.fontFamily
          font.pixelSize: Style.font.caption
          horizontalAlignment: Text.AlignRight
          textFormat: Text.PlainText
        }

        Loader {
          id: hoverActions
          anchors.right: parent.right
          anchors.verticalCenter: parent.verticalCenter
          active: row.card.hoveredIndex === row.index && !row.card.run.running
          sourceComponent: ShelfRowActions {
            card: row.card
            onRequested: function (action) {
              row.card.rowActionRequested(action, row.modelData.path)
            }
          }
        }
      }

      // Rules 3 and 6: a capture or download keeps the width and spends it on nothing, so sizes line up.
      // Under the pointer there is no size to line up, so the name takes that width back.
      ShelfActionButton {
        id: trailing
        Layout.alignment: Qt.AlignVCenter
        enabled: row.modelData.section !== Model.CAPTURE && row.modelData.section !== Model.DOWNLOAD
        opacity: enabled ? 1 : 0
        visible: enabled || !hoverActions.active
        path: row.modelData.pinned ? Model.ACTION_GLYPHS.pin : Model.ACTION_GLYPHS.remove
        roundedCut: row.card.roundedCut
        tooltipText: row.modelData.pinned ? "Unpin" : "Take off the shelf"
        foreground: row.card.foreground
        onClicked: row.modelData.pinned ? row.card.pinRequested(row.index)
                                        : row.card.removeRequested(row.index)
      }
    }
  }
}
