import QtQuick
import QtQuick.Layouts

Rectangle {
    id: row
    property var track
    property var context: ({})
    readonly property bool current: !!track && Ui.key(track) === Ui.key(Player.track)
    signal activated()

    height: 116
    radius: Theme.radiusLarge
    color: area.pressed ? Theme.surface4 : hover.hovered ? Theme.surface3 : "transparent"

    HoverHandler { id: hover }
    MouseArea {
        id: area
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => {
            if (mouse.button === Qt.RightButton)
                Ui.trackMenu(row.track, row.context)
            else
                row.current ? Player.togglePause() : row.activated()
        }
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 16

        Item {
            Layout.preferredWidth: 176
            Layout.preferredHeight: 99
            Cover {
                anchors.fill: parent
                source: row.track ? row.track.art || "" : ""
                fallback: "video"
            }
            Rectangle {
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 6
                visible: !!row.track && row.track.duration > 0
                width: length.implicitWidth + 10
                height: 18
                radius: 4
                color: Qt.rgba(0, 0, 0, 0.78)
                Text {
                    id: length
                    anchors.centerIn: parent
                    text: row.track && row.track.duration ? Player.formatTime(row.track.duration) : ""
                    color: "white"
                    font.family: Theme.font
                    font.pixelSize: Theme.textXs
                    font.weight: Font.DemiBold
                    font.features: { "tnum": 1 }
                }
            }
            PlayButton {
                id: play
                anchors.centerIn: parent
                diameter: 40
                visible: hover.hovered || row.current
                playing: row.current && !Player.paused
                onClicked: row.current ? Player.togglePause() : row.activated()
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignTop
            Layout.topMargin: 2
            spacing: 4
            Text {
                Layout.fillWidth: true
                text: Ui.title(row.track)
                wrapMode: Text.WordWrap
                maximumLineCount: 2
                elide: Text.ElideRight
                color: row.current ? Theme.primary : Theme.ink
                font.family: Theme.font
                font.pixelSize: Theme.text + 1
                font.weight: Font.DemiBold
            }
            Text {
                Layout.fillWidth: true
                visible: text !== ""
                text: Ui.artist(row.track)
                elide: Text.ElideRight
                color: Theme.inkSecondary
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
            Text {
                Layout.fillWidth: true
                visible: text !== ""
                text: row.track && row.track.description ? row.track.description : ""
                wrapMode: Text.WordWrap
                maximumLineCount: 2
                elide: Text.ElideRight
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
        }

        LikeButton {
            track: row.track
            opacity: hover.hovered || liked ? 1 : 0
        }
        IconButton {
            glyph: "ellipsis"
            size: 16
            opacity: hover.hovered ? 1 : 0
            onClicked: Ui.trackMenu(row.track, row.context)
        }
    }
}
