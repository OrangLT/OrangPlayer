import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Popup {
    id: picker
    property var tracks: []
    signal createRequested(var tracks)
    anchors.centerIn: Overlay.overlay
    width: 380
    height: Math.min(520, list.contentHeight + 120)
    modal: true
    focus: true
    padding: 0
    Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.55) }
    background: Rectangle { radius: Theme.radiusLarge; color: Theme.surface2; border.width: 1; border.color: Theme.borderStrong }
    enter: Transition { NumberAnimation { property: "scale"; from: 0.97; to: 1; duration: Theme.fast } NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fast } }

    function open(t) {
        tracks = t
        visible = true
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 10
        Text {
            text: picker.tracks.length === 1 ? "Add “" + Ui.title(picker.tracks[0]) + "” to" : "Add " + picker.tracks.length + " tracks to"
            Layout.fillWidth: true
            elide: Text.ElideRight
            color: Theme.ink
            font.family: Theme.font
            font.pixelSize: Theme.textLg
            font.weight: Font.Bold
        }
        ListView {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 2
            model: [{ create: true, name: "New playlist" }].concat(Library.playlists)
            ScrollBar.vertical: ThinScrollBar {}
            delegate: Rectangle {
                id: row
                required property var modelData
                width: ListView.view.width
                height: 48
                radius: Theme.radius
                color: rowArea.containsMouse ? Theme.surface3 : "transparent"
                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 8
                    spacing: 10
                    Rectangle {
                        visible: !!row.modelData.create
                        Layout.preferredWidth: 34; Layout.preferredHeight: 34
                        radius: Theme.radius
                        color: Theme.surface4
                        Icon { anchors.centerIn: parent; icon: "plus"; color: Theme.success }
                    }
                    Mosaic { visible: !row.modelData.create; Layout.preferredWidth: 34; Layout.preferredHeight: 34; covers: row.modelData.covers || [] }
                    Text { Layout.fillWidth: true; text: row.modelData.name; elide: Text.ElideRight; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                    Text {
                        visible: !row.modelData.create
                        rightPadding: 10
                        text: row.modelData.count !== undefined ? row.modelData.count : ""
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textXs
                    }
                }
                MouseArea {
                    id: rowArea
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        picker.close()
                        if (row.modelData.create) {
                            picker.createRequested(picker.tracks)
                        } else {
                            const n = Library.addToPlaylist(row.modelData.id, picker.tracks)
                            Ui.info("Added " + (n === 1 ? "1 track" : n + " tracks") + " to " + row.modelData.name)
                        }
                    }
                }
            }
        }
    }
}
