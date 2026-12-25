import QtQuick
import QtQuick.Controls

AbstractButton {
    id: control
    property string glyph
    property int size: 18
    property color color: Theme.inkSecondary
    property bool active: false
    property string tip
    implicitWidth: size + 16
    implicitHeight: size + 16
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    opacity: enabled ? 1 : 0.4
    Accessible.name: tip || glyph
    Accessible.checked: active

    background: Rectangle {
        radius: Theme.radius
        border.width: control.visualFocus ? 2 : 0
        border.color: Theme.primary
        color: control.pressed ? Theme.surface4 : control.hovered ? Theme.surface3 : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }
    contentItem: Item {
        Icon {
            anchors.centerIn: parent
            icon: control.glyph
            size: control.size
            color: control.active ? Theme.primary : control.hovered ? Theme.ink : control.color
        }
    }
    ToolTip.visible: tip !== "" && (hovered || visualFocus)
    ToolTip.text: tip
    ToolTip.delay: 600
}
