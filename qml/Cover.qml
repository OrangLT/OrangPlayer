import QtQuick
import QtQuick.Effects

Item {
    id: root
    property string source
    property string fallback: "music"
    property int radius: Theme.radiusLarge

    Rectangle {
        anchors.fill: parent
        radius: root.radius
        color: Theme.surface3
        Icon {
            anchors.centerIn: parent
            visible: img.status !== Image.Ready
            icon: root.fallback
            size: Math.max(12, Math.min(root.width, root.height) * 0.4)
            color: Theme.inkMuted
        }
    }
    Image {
        id: img
        anchors.fill: parent
        source: root.source
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: true
        // power of two steps, so a resize or animation doesnt reload every size
        readonly property int px: {
            const n = Math.max(root.width, root.height) * 2
            let p = 64
            while (p < n && p < 1024) p *= 2
            return p
        }
        sourceSize: Qt.size(px, px)
        visible: false
    }
    MultiEffect {
        anchors.fill: parent
        source: img
        visible: img.status === Image.Ready
        maskEnabled: root.radius > 0
        maskSource: mask
        maskThresholdMin: 0.5
        maskSpreadAtMin: 1.0
    }
    Rectangle {
        id: mask
        anchors.fill: parent
        radius: root.radius
        visible: false
        layer.enabled: true
        layer.smooth: true
    }
}
