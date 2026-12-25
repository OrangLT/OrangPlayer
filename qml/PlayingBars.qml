import QtQuick

// fixed box so layouts dont resize it as the bars move
Item {
    id: bars
    property bool running: true
    readonly property bool live: running && visible && Ui.settings.visualizer
    onLiveChanged: Visualizer.hold(bars, live)
    Component.onCompleted: Visualizer.hold(bars, live)
    readonly property var levels: live ? Ui.bars(3, true) : []
    implicitWidth: 13
    implicitHeight: 12
    Repeater {
        model: 3
        Rectangle {
            required property int index
            property real bounce: 4
            readonly property real level: bars.levels[index] || 0
            x: index * 5
            y: bars.height - height
            width: 3
            radius: 1
            color: Theme.primary
            height: bars.live ? 3 + 9 * Math.min(1, level) : bounce
            SequentialAnimation on bounce {
                // hidden ones too, the sidebar has one on every row
                running: bars.running && bars.visible && !bars.live
                loops: Animation.Infinite
                NumberAnimation { to: 12; duration: 260 + index * 90 }
                NumberAnimation { to: 3; duration: 260 + index * 90 }
            }
        }
    }
}
