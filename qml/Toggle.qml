import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

RowLayout {
    id: row
    property string text
    property string hint
    property bool checked
    signal toggled(bool on)
    spacing: 12
    opacity: enabled ? 1 : 0.5
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 2
        Text {
            Layout.fillWidth: true
            text: row.text
            wrapMode: Text.WordWrap
            color: Theme.ink
            font.family: Theme.font
            font.pixelSize: Theme.text
        }
        Text {
            Layout.fillWidth: true
            visible: row.hint !== ""
            text: row.hint
            wrapMode: Text.WordWrap
            color: Theme.inkMuted
            font.family: Theme.font
            font.pixelSize: Theme.textSm
        }
        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: row.toggled(!row.checked) }
    }
    Switch {
        id: control
        checked: row.checked
        onToggled: row.toggled(checked)
        focusPolicy: Qt.TabFocus
        Accessible.name: row.text
        Accessible.description: row.hint
        implicitWidth: 44
        implicitHeight: 32
        padding: 2
        contentItem: Item {}
        indicator: Rectangle {
            x: 2
            y: (control.height - height) / 2
            width: 40
            height: 22
            radius: Theme.radius > 0 ? 11 : 0
            color: control.checked ? Theme.primary : Theme.surface4
            border.width: control.visualFocus ? 2 : 0
            border.color: Theme.ink
            Behavior on color { ColorAnimation { duration: Theme.fast } }
            Rectangle {
                width: 16
                height: 16
                radius: Theme.radius > 0 ? 8 : 0
                y: 3
                x: control.checked ? parent.width - width - 3 : 3
                color: control.checked ? Theme.inkOnPrimary : Theme.inkSecondary
                Behavior on x { NumberAnimation { duration: Theme.fast } }
            }
        }
    }
}
