import QtQuick

Item {
    id: root
    property int count: 48
    property color color: Theme.primary
    property bool mirrored: false
    property real barOpacity: 1
    property bool snowy: Theme.snowing && !mirrored
    property bool on: Ui.settings.visualizer
    readonly property bool live: visible && on && !Player.paused && !Player.idle
    readonly property var levels: live ? Ui.bars(count) : []

    Component.onCompleted: Visualizer.hold(root, live)
    onLiveChanged: Visualizer.hold(root, live)

    SpectrumBars {
        anchors.fill: parent
        opacity: root.barOpacity
        count: root.count
        levels: root.levels
        mirrored: root.mirrored
        topColor: Theme.primaryHover
        bottomColor: Qt.alpha(root.color, 0.35)
    }

    Loader {
        anchors.fill: parent
        active: root.snowy && root.visible && root.on
        sourceComponent: Snow {
            amount: 0
            depth: 0
            loose: Math.round(width / 12)
            levels: root.levels
            calm: Theme.settings.reduceMotion
        }
    }
}
