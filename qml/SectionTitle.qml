import QtQuick
import QtQuick.Layouts

RowLayout {
    property string text
    property string action
    signal actionClicked()
    spacing: 8
    Text {
        Layout.fillWidth: true
        text: parent.text
        color: Theme.ink
        font.family: Theme.font
        font.pixelSize: Theme.textXl
        font.weight: Font.Bold
    }
    Text {
        visible: parent.action !== ""
        text: parent.action
        color: actionArea.containsMouse ? Theme.primary : Theme.inkMuted
        font.family: Theme.font
        font.pixelSize: Theme.textSm
        font.weight: Font.DemiBold
        MouseArea { id: actionArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: parent.parent.actionClicked() }
    }
}
