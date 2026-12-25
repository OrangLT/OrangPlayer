import QtQuick
import QtQuick.Controls

Slider {
    id: control
    property color fill: Theme.primary
    readonly property bool upright: orientation === Qt.Vertical
    implicitHeight: upright ? 120 : 20
    implicitWidth: upright ? 20 : 16
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    padding: 0
    opacity: enabled ? 1 : 0.45

    background: Rectangle {
        x: control.leftPadding + (control.upright ? control.availableWidth / 2 - width / 2 : 0)
        y: control.topPadding + (control.upright ? 0 : control.availableHeight / 2 - height / 2)
        width: control.upright ? 6 : control.availableWidth
        height: control.upright ? control.availableHeight : 6
        radius: 3
        color: Theme.surface4
        Rectangle {
            y: control.upright ? control.handle.y - control.topPadding + control.handle.height / 2 : 0
            width: control.upright ? parent.width : control.handle.x - control.leftPadding + control.handle.width / 2
            height: control.upright ? parent.height - y : parent.height
            radius: 3
            color: control.fill
        }
    }
    handle: Rectangle {
        x: control.leftPadding + (control.upright ? control.availableWidth / 2 - width / 2 : control.visualPosition * (control.availableWidth - width))
        y: control.topPadding + (control.upright ? control.visualPosition * (control.availableHeight - height) : control.availableHeight / 2 - height / 2)
        width: 16
        height: 16
        radius: 8
        color: control.fill
        scale: control.hovered || control.pressed || control.visualFocus ? 1 : 0.75
        border.width: control.visualFocus ? 2 : 0
        border.color: Theme.ink
        Behavior on scale { NumberAnimation { duration: Theme.fast } }
    }
}
