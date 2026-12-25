import QtQuick
import QtQuick.Controls

ScrollBar {
    id: bar
    minimumSize: 0.05
    contentItem: Rectangle {
        implicitWidth: 6
        radius: Theme.radius > 0 ? 3 : 0
        color: bar.pressed ? Theme.borderStrong : Theme.surface4
        opacity: bar.active || bar.hovered ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.normal } }
    }
}
