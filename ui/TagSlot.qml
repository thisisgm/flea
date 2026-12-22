pragma ComponentBehavior: Bound

import QtQuick
import "js/Tags.js" as Tags

// One row's tag marks: 8 px dots at 4 px gaps, or the fallback's framed 14 px digits at 3 px gaps.
Item {
    id: root
    property var tags: []
    // A row reserves the 88 px slot and a tile its own cell, so only the whole marks that fit are drawn, with no counter.
    readonly property real room: root.below && root.parent ? root.parent.width : Theme.tagSlotWidth
    readonly property var plan: Tags.slotPlan(root.tags.length, root.room, Theme.tag.fallback)
    // The item this slot follows on a row, or the caption it sits under on a tile; hug follows a text's own end.
    property Item after: null
    property Item below: null
    property bool hug: false
    visible: root.tags.length > 0
    width: root.plan.width
    height: root.plan.size
    anchors.left: root.after ? (root.hug ? root.after.left : root.after.right) : undefined
    anchors.leftMargin: root.after && root.hug ? root.after.contentWidth + Theme.spacing.gap : Theme.spacing.gap
    anchors.verticalCenter: root.after ? root.after.verticalCenter : undefined
    anchors.top: root.below ? root.below.bottom : undefined
    // A tile's marks end inside its own plate, one hairline in from the cell.
    anchors.topMargin: root.below && root.parent
        ? Tags.tileMarkTop(root.parent.height - Theme.spacing.hairline - root.below.y - root.below.height, root.plan.size) : 0
    anchors.horizontalCenter: root.below ? parent.horizontalCenter : undefined

    Repeater {
        model: root.tags.slice(0, root.plan.count)
        delegate: TagSwatch {
            id: cell
            required property int index
            required property string modelData
            x: cell.index * (root.plan.size + root.plan.gap)
            size: root.plan.size
            swatch: cell.modelData
            fallback: Theme.tag.fallback
            digit: Tags.keyFor(cell.modelData)
            tagColors: Theme.tag.colors
        }
    }
}
