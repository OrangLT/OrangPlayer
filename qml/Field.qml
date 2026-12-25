import QtQuick
import QtQuick.Controls

TextField {
    id: control
    property string glyph
    implicitHeight: 40
    leftPadding: glyph ? 38 : 12
    rightPadding: 12
    color: Theme.ink
    placeholderTextColor: Theme.inkMuted
    selectionColor: Theme.primarySoft
    selectedTextColor: Theme.ink
    font.family: Theme.font
    font.pixelSize: Theme.text
    background: Rectangle {
        radius: Theme.radius
        color: Theme.surface3
        border.width: 1
        border.color: control.activeFocus ? Theme.primary : Theme.border
        Behavior on border.color { ColorAnimation { duration: Theme.fast } }
        Icon {
            visible: control.glyph !== ""
            anchors.left: parent.left
            anchors.leftMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            icon: control.glyph
            size: 16
            color: Theme.inkMuted
        }
    }
}
