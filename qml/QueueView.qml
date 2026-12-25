import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root
    spacing: 0

    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: 16
        Layout.rightMargin: 8
        Layout.topMargin: 8
        Text {
            Layout.fillWidth: true
            text: Player.queue.length ? [Ui.plural(Player.queue.length, "track", "tracks"), Ui.prettyDuration(Ui.duration(Player.queue))].filter(s => s).join(" · ") : "Queue is empty"
            color: Theme.inkMuted
            font.family: Theme.font
            font.pixelSize: Theme.textSm
        }
        IconButton { glyph: "trash-2"; size: 15; tip: "Clear upcoming"; enabled: Player.queue.length > 1; onClicked: Player.clearQueue() }
    }

    ListView {
        id: view
        Layout.fillWidth: true
        Layout.fillHeight: true
        clip: true
        model: Player.queue
        spacing: 2
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ThinScrollBar {}
        currentIndex: Player.index
        highlightRangeMode: ListView.ApplyRange
        preferredHighlightBegin: 40
        preferredHighlightEnd: 120
        property var suggested: []
        footer: ColumnLayout {
            width: view.width - 16
            x: 8
            spacing: 2
            visible: view.suggested.length > 0
            Text {
                Layout.topMargin: 16
                Layout.leftMargin: 8
                Layout.bottomMargin: 4
                text: "Suggested"
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
                font.weight: Font.Medium
            }
            Repeater {
                model: view.suggested
                delegate: SongRow {
                    added: Player.queue.some(t => Ui.key(t) === Ui.key(modelData))
                    addTip: "Add to queue"
                    addedTip: "In the queue"
                    onAdd: Player.enqueue(modelData)
                }
            }
        }
        // the queue changes in bursts while a list loads, wait for it to settle
        Timer {
            id: suggestLater
            interval: 1500
            onTriggered: Spotify.suggest(Player.queue.slice(Math.max(0, Player.index - 2), Player.index + 3), Player.queue, "queue")
        }
        Connections {
            target: Player
            function onQueueChanged() { suggestLater.restart() }
        }
        Connections {
            target: Spotify
            function onSuggested(tag, tracks) { if (tag === "queue") view.suggested = tracks.slice(0, 10) }
        }
        Component.onCompleted: suggestLater.start()
        delegate: Rectangle {
            id: q
            required property var modelData
            required property int index
            readonly property bool current: index === Player.index
            width: ListView.view.width - 16
            x: 8
            height: 52
            radius: Theme.radius
            color: current ? Theme.primarySoft : qHover.hovered ? Theme.surface3 : "transparent"
            opacity: index < Player.index ? 0.5 : 1
            HoverHandler { id: qHover }
            MouseArea {
                id: qArea
                anchors.fill: parent
                acceptedButtons: Qt.LeftButton | Qt.RightButton
                onClicked: mouse => mouse.button === Qt.RightButton ? Ui.trackMenu(q.modelData, { queueIndex: q.index }) : Player.playAt(q.index)
            }
            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 8
                anchors.rightMargin: 4
                spacing: 10
                Cover { Layout.preferredWidth: 36; Layout.preferredHeight: 36; source: q.modelData.art || ""; radius: Theme.radius }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 1
                    Text {
                        Layout.fillWidth: true
                        text: Ui.title(q.modelData)
                        elide: Text.ElideRight
                        color: q.current ? Theme.primary : Theme.ink
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                        font.weight: Font.Medium
                    }
                    Text {
                        Layout.fillWidth: true
                        text: Ui.artist(q.modelData)
                        elide: Text.ElideRight
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textXs
                    }
                }
                IconButton { glyph: "x"; size: 14; opacity: qHover.hovered ? 1 : 0; onClicked: Player.removeAt(q.index) }
            }
        }
    }
}
