import QtQuick
import QtQuick.Controls

Menu {
    id: menu
    padding: 6
    implicitWidth: 248
    background: Rectangle {
        implicitWidth: 248
        radius: Theme.radiusLarge
        color: Theme.surface3
        border.width: 1
        border.color: Theme.borderStrong
    }
    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fast }
        NumberAnimation { property: "scale"; from: 0.97; to: 1; duration: Theme.fast; easing.type: Easing.OutCubic }
    }
    // no exit fade, a popup() during it gets dropped
    delegate: OMenuItem {}
}
