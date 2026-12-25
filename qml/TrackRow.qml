import QtQuick
import QtQuick.Layouts

Rectangle {
    id: row
    property var track
    property int number: 0
    property bool showAlbum: true
    property bool flagged: false
    property var context: ({})
    property string origin
    readonly property bool current: !!track && Ui.key(track) === Ui.key(Player.track) && (origin === "" || origin === Player.origin)
    property bool reorderable: false
    signal activated()
    signal dragStarted()
    signal dragMoved(point scenePos)
    signal dragEnded(bool drop)

    height: 56
    opacity: area.dragging ? 0.45 : 1
    radius: Theme.radius
    color: area.pressed ? Theme.surface4 : hover.hovered ? Theme.surface3 : "transparent"

    // a MouseArea loses hover to the buttons on top of it, a handler keeps it
    HoverHandler { id: hover }
    MouseArea {
        id: area
        property real pressY
        property bool dragging: false
        // stays set past release so the click after a drop doesnt play the song
        property bool dragged: false
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        // or the list takes the drag as a flick
        preventStealing: row.reorderable
        onPressed: mouse => { pressY = mouse.y; dragging = false; dragged = false }
        onPositionChanged: mouse => {
            if (!row.reorderable || !(mouse.buttons & Qt.LeftButton))
                return
            if (!dragging && !dragged && Math.abs(mouse.y - pressY) > 6) {
                dragging = dragged = true
                row.dragStarted()
            }
            if (dragging)
                row.dragMoved(mapToItem(null, mouse.x, mouse.y))
        }
        onReleased: if (dragging) { dragging = false; row.dragEnded(true) }
        onCanceled: if (dragging) { dragging = false; row.dragEnded(false) }
        onClicked: mouse => {
            if (dragged)
                return
            if (mouse.button === Qt.RightButton)
                Ui.trackMenu(row.track, row.context)
            else
                row.current ? Player.togglePause() : row.activated()
        }
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 8
        anchors.rightMargin: 8
        spacing: 12

        Item {
            Layout.preferredWidth: 28
            Layout.fillHeight: true
            Text {
                anchors.centerIn: parent
                visible: !hover.hovered && !row.current
                text: row.number
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.text
                font.features: { "tnum": 1 }
            }
            PlayingBars {
                anchors.centerIn: parent
                visible: row.current && !hover.hovered
                running: visible && !Player.paused
            }
            IconButton {
                anchors.centerIn: parent
                visible: hover.hovered
                glyph: row.current && !Player.paused ? "pause-fill" : "play-fill"
                size: 14
                color: Theme.ink
                onClicked: row.current ? Player.togglePause() : row.activated()
            }
        }
        Cover {
            Layout.preferredWidth: 40
            Layout.preferredHeight: 40
            source: row.track ? row.track.art || "" : ""
            radius: Theme.radius
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 3
            spacing: 2
            Text {
                Layout.fillWidth: true
                text: Ui.title(row.track)
                elide: Text.ElideRight
                color: row.current ? Theme.primary : Theme.ink
                font.family: Theme.font
                font.pixelSize: Theme.text
                font.weight: Font.Medium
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
        }
        Text {
            visible: row.showAlbum
            Layout.fillWidth: true
            Layout.preferredWidth: 2
            text: row.track && row.track.album ? row.track.album : ""
            elide: Text.ElideRight
            color: Theme.inkSecondary
            font.family: Theme.font
            font.pixelSize: Theme.textSm
        }
        Item {
            Layout.preferredWidth: 44
            Layout.fillHeight: true
            SourceBadge {
                anchors.verticalCenter: parent.verticalCenter
                source: row.track ? row.track.source : ""
            }
        }
        Icon {
            Layout.preferredWidth: 16
            icon: row.flagged ? "circle-alert" : "check"
            size: 14
            color: row.flagged ? Theme.warning : Theme.success
            visible: row.flagged || (!!row.track && (row.track.source === "local" || !!row.track.localPath))
            opacity: row.flagged ? 1 : 0.8
        }
        LikeButton {
            track: row.track
            opacity: hover.hovered || liked ? 1 : 0
        }
        Text {
            Layout.preferredWidth: 44
            horizontalAlignment: Text.AlignRight
            text: row.track && row.track.duration ? Player.formatTime(row.track.duration) : ""
            color: Theme.inkMuted
            font.family: Theme.font
            font.pixelSize: Theme.textSm
            font.features: { "tnum": 1 }
        }
        IconButton {
            glyph: "ellipsis"
            size: 16
            opacity: hover.hovered ? 1 : 0
            onClicked: Ui.trackMenu(row.track, row.context)
        }
    }
}
