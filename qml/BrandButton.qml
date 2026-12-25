import QtQuick
import QtQuick.Controls

AbstractButton {
    id: control
    property string glyph
    property bool secondary: false
    implicitHeight: 40
    implicitWidth: row.implicitWidth + 36
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    opacity: enabled ? 1 : 0.5
    Accessible.name: text

    background: Rectangle {
        radius: Theme.radius
        color: control.secondary ? (control.hovered ? Theme.surface4 : Theme.surface3)
                                 : control.pressed ? Theme.primaryActive : control.hovered ? Theme.primaryHover : Theme.primary
        border.width: control.visualFocus ? 2 : control.secondary ? 1 : 0
        border.color: control.visualFocus ? Theme.ink : Theme.borderStrong
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }
    contentItem: Item {
        Row {
            id: row
            anchors.centerIn: parent
            spacing: 8
            Icon {
                visible: control.glyph !== ""
                anchors.verticalCenter: parent.verticalCenter
                icon: control.glyph
                size: 16
                color: label.color
            }
            Text {
                id: label
                anchors.verticalCenter: parent.verticalCenter
                text: control.text.toUpperCase()
                font.family: Theme.font
                font.pixelSize: Theme.textSm
                font.weight: Font.Bold
                font.letterSpacing: 0.8
                color: control.secondary ? Theme.ink : Theme.inkOnPrimary
            }
        }
    }
}
