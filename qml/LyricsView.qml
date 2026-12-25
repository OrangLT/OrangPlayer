import QtQuick
import QtQuick.Controls

Item {
    id: root
    property int fontSize: 17
    property bool centered: false
    property color dim: Theme.inkMuted
    property color bright: Theme.ink

    ListView {
        id: view
        anchors.fill: parent
        model: Lyrics.lines
        visible: Lyrics.status === "found"
        clip: true
        spacing: 2
        property bool follow: true
        function showsCurrent() {
            const line = itemAtIndex(Lyrics.current)
            return !!line && line.y + line.height > contentY && line.y < contentY + height
        }
        onMovementStarted: follow = false
        onMovementEnded: follow = showsCurrent()
        Connections {
            target: Lyrics
            function onCurrentChanged() { if (!view.follow && !view.moving && view.showsCurrent()) view.follow = true }
            function onLinesChanged() { view.follow = true }
        }
        currentIndex: Lyrics.synced && follow ? Lyrics.current : -1
        highlightRangeMode: Lyrics.synced && follow ? ListView.ApplyRange : ListView.NoHighlightRange
        preferredHighlightBegin: height * 0.3
        preferredHighlightEnd: height * 0.45
        highlightMoveDuration: 450
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ThinScrollBar {}
        header: Item { height: 16 }
        footer: Item {
            width: view.width
            height: 64
            Text {
                anchors.centerIn: parent
                text: ({ lrclib: "Lyrics from LRCLIB", spotify: "Lyrics from Spotify (Musixmatch)", youtube: "Lyrics from the YouTube captions", ytmusic: "Lyrics from YouTube Music (Musixmatch)" })[Lyrics.source] || "Lyrics from the file"
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textXs
            }
        }
        delegate: Text {
            id: line
            required property var modelData
            required property int index
            readonly property bool now: Lyrics.synced && index === Lyrics.current
            width: ListView.view.width
            leftPadding: root.centered ? 24 : 16
            rightPadding: leftPadding
            topPadding: 6
            bottomPadding: 6
            wrapMode: Text.WordWrap
            horizontalAlignment: root.centered ? Text.AlignHCenter : Text.AlignLeft
            text: modelData.text || "♪"
            color: !Lyrics.synced ? Theme.inkSecondary : now ? root.bright : index < Lyrics.current ? root.dim : Qt.alpha(root.bright, 0.55)
            font.family: Theme.font
            font.pixelSize: root.fontSize
            font.weight: now ? Font.Bold : Font.DemiBold
            scale: now && root.centered ? 1.04 : 1
            Behavior on color { ColorAnimation { duration: Theme.normal } }
            Behavior on scale { NumberAnimation { duration: Theme.normal } }
            MouseArea {
                anchors.fill: parent
                enabled: Lyrics.synced
                cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                onClicked: Player.seek(line.modelData.time)
            }
        }
    }

    Column {
        anchors.centerIn: parent
        width: parent.width - 48
        spacing: 10
        visible: Lyrics.status !== "found"
        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: Lyrics.status !== "loading"
            icon: "mic-vocal"
            size: 28
            color: Theme.inkMuted
        }
        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: Lyrics.status === "loading"
            icon: "loader-circle"
            size: 28
            color: Theme.inkMuted
            RotationAnimator on rotation { running: Lyrics.status === "loading"; from: 0; to: 360; duration: 900; loops: Animation.Infinite }
        }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: Lyrics.status === "loading" ? "Looking for lyrics" : Lyrics.status === "none" ? "No lyrics for this one" : "Lyrics show up here while something plays"
            color: Theme.inkMuted
            font.family: Theme.font
            font.pixelSize: Theme.text
        }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: Lyrics.status === "none"
            text: "Try again"
            color: Theme.primary
            font.family: Theme.font
            font.pixelSize: Theme.textSm
            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Lyrics.reload() }
        }
    }
}
