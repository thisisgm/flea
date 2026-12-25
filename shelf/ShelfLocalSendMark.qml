import QtQuick
import QtQuick.Shapes
import qs.Commons

// LocalSend's own mark, reproduced from the official artwork the way ui/LocalSendMark.qml draws it:
// a solid disc inside a ring of eight dashes, monochrome and palette-tinted. The shelf carries its
// own copy because it ships as its own repository at release.
Item {
  id: root

  property real iconSize: Style.font.icon
  property color color: "transparent"

  readonly property real discRadius: 0.276
  readonly property real ringRadius: 0.466
  readonly property real dashStroke: 0.069
  readonly property real dashArc: 22.5
  readonly property int dashes: 8
  readonly property real drawn: Math.min(Style.font.icon * 1.4, root.iconSize)

  implicitWidth: root.drawn
  implicitHeight: root.drawn
  width: root.drawn
  height: root.drawn

  readonly property string ring: {
    var centre = root.drawn / 2
    var radius = root.ringRadius * root.drawn
    var half = root.dashArc / 2
    var out = ""
    for (var i = 0; i < root.dashes; i++) {
      var from = (i * 360 / root.dashes - half) * Math.PI / 180
      var to = (i * 360 / root.dashes + half) * Math.PI / 180
      out += "M " + (centre + radius * Math.cos(from)) + " " + (centre + radius * Math.sin(from))
           + " A " + radius + " " + radius + " 0 0 1 "
           + (centre + radius * Math.cos(to)) + " " + (centre + radius * Math.sin(to)) + " "
    }
    return out
  }

  Rectangle {
    anchors.centerIn: parent
    width: 2 * root.discRadius * root.drawn
    height: width
    radius: width / 2
    color: root.color
  }

  Shape {
    anchors.fill: parent
    preferredRendererType: Shape.CurveRenderer

    ShapePath {
      fillColor: "transparent"
      strokeColor: root.color
      strokeWidth: root.dashStroke * root.drawn
      capStyle: ShapePath.RoundCap

      PathSvg { path: root.ring }
    }
  }
}
