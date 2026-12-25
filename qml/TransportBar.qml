import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import QtQuick.Layouts

Rectangle {
    id: bar
    implicitHeight: 96
    color: Qt.tint(Theme.surface1, Qt.alpha(Theme.art, bar.hasTrack ? 0.10 : 0.03))
    readonly property var track: Player.track
    readonly property bool hasTrack: !!track && !!track.source
    readonly property bool video: Player.hasVideo && !Player.audioOnly && !Ui.nowPlaying
    readonly property bool compact: width < 1120
    property alias videoSlot: videoHolder
    readonly property bool held: hover.hovered || extras.opened

    HoverHandler { id: hover }

    VisualizerBars {
        anchors.fill: parent
        anchors.topMargin: 8
        on: Ui.settings.barVisualizer
        visible: on
        count: Math.max(24, Math.round(width / 14))
        barOpacity: 0.16
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        spacing: bar.compact ? 8 : 16

        RowLayout {
            Layout.preferredWidth: bar.compact ? 240 : bar.width * 0.28
            Layout.maximumWidth: bar.compact ? 240 : bar.width * 0.28
            spacing: bar.compact ? 8 : 14
            Item {
                id: artSlot
                Layout.preferredWidth: bar.video ? (bar.compact ? 80 : 114) : 64
                Layout.preferredHeight: 64
                RectangularShadow {
                    anchors.fill: parent
                    radius: Theme.radiusLarge
                    blur: 16
                    offset.y: 4
                    color: Qt.rgba(0, 0, 0, Theme.dark ? 0.5 : 0.18)
                }
                Cover {
                    anchors.fill: parent
                    visible: !bar.video
                    source: bar.hasTrack ? bar.track.art || "" : ""
                }
                Rectangle {
                    id: videoHolder
                    anchors.fill: parent
                    visible: bar.video
                    radius: Theme.radiusLarge
                    color: "black"
                    clip: true
                }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Ui.go("nowplaying") }
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 3
                Text {
                    Layout.fillWidth: true
                    text: bar.hasTrack ? Ui.title(bar.track) : "Nothing playing"
                    elide: Text.ElideRight
                    color: Theme.ink
                    font.family: Theme.font
                    font.pixelSize: Theme.text + 1
                    font.weight: Font.DemiBold
                    MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Ui.go("nowplaying") }
                }
                RowLayout {
                    spacing: 6
                    SourceBadge { visible: bar.hasTrack; source: bar.hasTrack ? Player.stream || bar.track.source : "" }
                    Text {
                        Layout.fillWidth: true
                        text: bar.hasTrack ? Ui.artist(bar.track) : "Pick something to play"
                        elide: Text.ElideRight
                        color: Theme.inkSecondary
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                }
            }
            LikeButton { track: bar.hasTrack ? bar.track : null }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 6
            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                spacing: bar.compact ? 8 : 14
                IconButton { glyph: "shuffle"; size: 17; active: Player.shuffle; tip: "Shuffle"; onClicked: Player.shuffle = !Player.shuffle }
                IconButton { glyph: "skip-back-fill"; size: 20; color: Theme.ink; tip: "Previous"; onClicked: Player.previous() }
                PlayButton {
                    playing: !Player.paused && !Player.idle
                    busy: Player.buffering
                    onClicked: Player.togglePause()
                }
                IconButton { glyph: "skip-forward-fill"; size: 20; color: Theme.ink; tip: "Next"; onClicked: Player.next() }
                IconButton {
                    glyph: Player.repeat === "one" ? "repeat-1" : "repeat"
                    size: 17
                    active: Player.repeat !== "off"
                    tip: Player.repeat === "off" ? "Repeat all" : Player.repeat === "all" ? "Repeat one" : "Repeat off"
                    onClicked: Player.repeat = Player.repeat === "off" ? "all" : Player.repeat === "all" ? "one" : "off"
                }
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.maximumWidth: 640
                Layout.alignment: Qt.AlignHCenter
                spacing: 10
                Text {
                    Layout.preferredWidth: 44
                    horizontalAlignment: Text.AlignRight
                    text: Player.formatTime(seek.pressed ? seek.value : Player.position)
                    color: Theme.inkMuted
                    font.family: Theme.font
                    font.pixelSize: Theme.textXs
                    font.features: { "tnum": 1 }
                }
                SeekSlider {
                    id: seek
                    Layout.fillWidth: true
                    from: 0
                    to: Math.max(1, Player.duration)
                    enabled: Player.duration > 0
                    Binding on value { when: !seek.pressed; value: Player.position }
                    onMoved: if (!pressed) Player.seek(value)
                    onPressedChanged: if (!pressed) Player.seek(value)
                    Accessible.name: "Playback position"
                }
                Text {
                    Layout.preferredWidth: 44
                    text: Player.formatTime(Player.duration)
                    color: Theme.inkMuted
                    font.family: Theme.font
                    font.pixelSize: Theme.textXs
                    font.features: { "tnum": 1 }
                }
            }
        }

        RowLayout {
            Layout.preferredWidth: implicitWidth
            spacing: 2
            Item { Layout.fillWidth: true }
            IconButton {
                visible: bar.hasTrack && Player.canVideo
                glyph: "video"
                active: !Player.audioOnly
                tip: Player.audioOnly ? "Show video" : "Audio only"
                onClicked: Player.audioOnly = !Player.audioOnly
            }
            IconButton {
                glyph: "mic-vocal"; tip: "Lyrics (Ctrl+L)"
                active: Ui.nowPlaying && Ui.nowTab === "lyrics"
                onClicked: Ui.nowPlaying && Ui.nowTab === "lyrics" ? Ui.go("back") : Ui.showLyrics()
            }
            IconButton {
                glyph: "list-music"; tip: "Queue (Ctrl+U)"
                active: Ui.nowPlaying ? Ui.nowTab === "queue" : Ui.queueOpen
                onClicked: Ui.nowPlaying ? Ui.nowTab = "queue" : Ui.queueOpen = !Ui.queueOpen
            }
            IconButton {
                visible: bar.hasTrack
                glyph: "ellipsis"; tip: "More for this song"
                onClicked: Ui.trackMenu(bar.track, {})
            }
            IconButton {
                id: more
                glyph: "gauge"; tip: "Speed and sleep timer"
                active: Player.speed !== 1 || Ui.sleepMinutes !== 0 || Ui.songHasSpeed
                onClicked: extras.popup(more, 0, -extras.height)
            }
            IconButton {
                glyph: Player.muted || Player.volume === 0 ? "volume-x" : Player.volume < 50 ? "volume-1" : "volume-2"
                tip: Player.muted ? "Unmute" : "Mute"
                onClicked: Player.muted = !Player.muted
            }
            SeekSlider {
                Layout.preferredWidth: bar.compact ? 68 : 96
                from: 0
                to: 100
                value: Player.muted ? 0 : Player.volume
                fill: Theme.inkSecondary
                onMoved: { Player.muted = false; Player.volume = value }
                Accessible.name: "Volume"
            }
            IconButton { glyph: "picture-in-picture-2"; tip: "Mini player"; onClicked: Ui.setSkin("mini") }
        }
    }

    OMenu {
        id: extras
        OMenuItem { enabled: false; text: "Speed " + Player.speed.toFixed(2).replace(/0$/, "") + "×" }
        Repeater {
            model: [0.75, 1, 1.25, 1.5, 2]
            OMenuItem {
                required property real modelData
                text: modelData + "×"
                checked: Math.abs(Player.speed - modelData) < 0.01
                onTriggered: Player.speed = modelData
            }
        }
        OMenuItem {
            enabled: bar.hasTrack
            text: "Keep for this song"
            glyph: "pin"
            checked: Ui.songHasSpeed
            onTriggered: Ui.setSongSpeed(!Ui.songHasSpeed)
        }
        OMenuSeparator {}
        OMenuItem { enabled: false; text: Ui.sleepMinutes > 0 ? "Sleep in " + Ui.sleepMinutes + " min" : Ui.sleepMinutes < 0 ? "Sleep at end of track" : "Sleep timer" }
        Repeater {
            model: [{ label: "Off", m: 0 }, { label: "15 minutes", m: 15 }, { label: "30 minutes", m: 30 }, { label: "1 hour", m: 60 }, { label: "End of track", m: -1 }]
            OMenuItem {
                required property var modelData
                text: modelData.label
                checked: Ui.sleepMinutes === modelData.m
                onTriggered: Ui.sleepMinutes = modelData.m
            }
        }
    }
}
