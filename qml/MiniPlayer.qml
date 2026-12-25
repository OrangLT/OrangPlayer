import QtQuick
import QtQuick.Layouts

Rectangle {
    id: mini
    color: Theme.surface1
    border.width: 1
    border.color: Theme.borderStrong

    MouseArea {
        anchors.fill: parent
        onPressed: Ui.window.startSystemMove()
        onDoubleClicked: Ui.setSkin("default")
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 12
        spacing: 12
        Cover {
            Layout.preferredWidth: 72
            Layout.preferredHeight: 72
            source: Player.track.art || ""
            fallback: "music"
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            Text {
                Layout.fillWidth: true
                text: Player.track.source ? Ui.title(Player.track) : "Nothing playing"
                elide: Text.ElideRight
                color: Theme.ink
                font.family: Theme.font
                font.pixelSize: Theme.text
                font.weight: Font.DemiBold
            }
            Text {
                Layout.fillWidth: true
                text: Ui.artist(Player.track)
                elide: Text.ElideRight
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
            RowLayout {
                spacing: 2
                IconButton { glyph: "skip-back-fill"; size: 16; color: Theme.ink; onClicked: Player.previous() }
                Rectangle {
                    width: 32
                    height: 32
                    radius: Theme.radius > 0 ? 16 : 0
                    color: playArea.pressed ? Theme.primaryActive : playArea.containsMouse ? Theme.primaryHover : Theme.primary
                    Icon {
                        anchors.centerIn: parent
                        anchors.horizontalCenterOffset: Player.paused || Player.idle ? 1 : 0
                        icon: Player.paused || Player.idle ? "play-fill" : "pause-fill"
                        size: 15
                        color: Theme.inkOnPrimary
                    }
                    MouseArea { id: playArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: Player.togglePause() }
                }
                IconButton { glyph: "skip-forward-fill"; size: 16; color: Theme.ink; onClicked: Player.next() }
                LikeButton { track: Player.track; visible: !!Player.track.source }
            }
        }
        ColumnLayout {
            Layout.alignment: Qt.AlignTop
            spacing: 0
            IconButton { glyph: "x"; size: 14; tip: "Quit"; onClicked: Qt.quit() }
            IconButton { glyph: "maximize"; size: 14; tip: "Full player"; onClicked: Ui.setSkin("default") }
        }
    }

    Rectangle {
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        anchors.margins: 1
        height: 2
        width: (parent.width - 2) * (Player.duration > 0 ? Player.position / Player.duration : 0)
        color: Theme.primary
    }
}
