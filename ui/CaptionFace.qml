pragma Singleton

import QtQuick

// The caption font's own advances, built on the first tall-script name a Grid tile draws and never for a Latin one.
FontMetrics {
    id: root
    font.family: Theme.font.family
    font.pixelSize: Theme.font.bodySmall

    // A cluster in caption cells of the face that draws it, below 0 with no advance to count by.
    function cellsOf(cluster) { return Theme.bodySmallAdvance > 0 ? root.advanceWidth(cluster) / Theme.bodySmallAdvance : -1 }
}
