import QtQuick
import QtQuick.Controls

Rectangle {
    id: seg
    property var options: []
    property string current
    signal picked(string value)
    implicitWidth: row.implicitWidth + 8
    implicitHeight: 34
    radius: Theme.radius
    color: Theme.surface3
    border.width: 1
    border.color: Theme.border

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 2
        Repeater {
            model: seg.options
            AbstractButton {
                id: pill
                required property string modelData
                readonly property bool selected: seg.current === modelData
                width: Math.max(56, label.implicitWidth + 24)
                height: 26
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                Accessible.name: modelData
                Accessible.role: Accessible.RadioButton
                Accessible.checked: selected
                onClicked: seg.picked(modelData)
                background: Rectangle {
                    radius: Theme.radius > 0 ? Theme.radius - 2 : 0
                    color: pill.selected ? Theme.primary : pill.hovered ? Theme.surface4 : "transparent"
                    border.width: pill.visualFocus ? 2 : 0
                    border.color: Theme.ink
                    Behavior on color { ColorAnimation { duration: Theme.fast } }
                }
                Text {
                    id: label
                    anchors.centerIn: parent
                    text: pill.modelData.toUpperCase()
                    color: pill.selected ? Theme.inkOnPrimary : Theme.inkSecondary
                    font.family: Theme.font
                    font.pixelSize: Theme.textSm
                    font.weight: Font.Bold
                    font.letterSpacing: 0.6
                }
            }
        }
    }
}
