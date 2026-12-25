import QtQuick
import QtQuick.Layouts

Rectangle {
    id: row
    required property var modelData
    property bool added: false
    property string addTip: "Add to playlist"
    property string addedTip: "In this playlist"
    signal add()
    Layout.fillWidth: true
    Layout.preferredHeight: 52
    radius: Theme.radius
    color: area.containsMouse ? Theme.surface3 : "transparent"
    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => { if (mouse.button === Qt.RightButton) Ui.trackMenu(row.modelData, {}) }
        onDoubleClicked: Ui.playList([row.modelData], 0)
    }
    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 8
        anchors.rightMargin: 8
        spacing: 12
        Cover { Layout.preferredWidth: 40; Layout.preferredHeight: 40; radius: Theme.radius; source: row.modelData.art || "" }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            Text { Layout.fillWidth: true; text: Ui.title(row.modelData); elide: Text.ElideRight; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
            Text { Layout.fillWidth: true; text: Ui.artist(row.modelData); elide: Text.ElideRight; color: Theme.inkSecondary; font.family: Theme.font; font.pixelSize: Theme.textSm }
        }
        SourceBadge { source: row.modelData.source }
        IconButton {
            glyph: row.added ? "check" : "plus"
            active: row.added
            tip: row.added ? row.addedTip : row.addTip
            onClicked: if (!row.added) row.add()
        }
    }
}
