import QtQuick
import QtQuick.Effects
import QtQuick.Layouts

Rectangle {
    id: page
    readonly property string pageName: "nowplaying"
    readonly property var track: Player.track
    readonly property bool video: Player.hasVideo && !Player.audioOnly
    property alias videoSlot: videoArea
    color: video ? "black" : Theme.surface1
    clip: true

    Item {
        id: videoArea
        anchors.fill: parent
        visible: page.video
    }

    Item {
        anchors.fill: parent
        visible: !page.video
        Image {
            id: backdrop
            anchors.fill: parent
            source: page.track.art || ""
            fillMode: Image.PreserveAspectCrop
            sourceSize: Qt.size(256, 256)
            visible: false
        }
        MultiEffect {
            anchors.fill: parent
            source: backdrop
            blurEnabled: true
            blur: 1
            blurMax: 64
            saturation: 0.7
            opacity: Theme.dark ? 0.6 : 0.45
            visible: backdrop.status === Image.Ready
        }
        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                GradientStop { position: 0; color: Qt.alpha(Qt.tint(Theme.surface1, Qt.alpha(Theme.art, 0.35)), 0.35) }
                GradientStop { position: 0.7; color: Qt.alpha(Theme.surface1, 0.75) }
                GradientStop { position: 1; color: Theme.surface1 }
            }
        }
    }

    Item {
        id: topControls
        width: parent.width
        height: 64
        z: 2
        transform: Translate {
            y: Ui.controlsHidden ? -topControls.height : 0
            Behavior on y { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
        }
        Rectangle {
            anchors.fill: parent
            visible: page.video
            gradient: Gradient {
                GradientStop { position: 0; color: Qt.rgba(0, 0, 0, 0.45) }
                GradientStop { position: 1; color: "transparent" }
            }
        }
        IconButton {
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.margins: 14
            glyph: "chevron-down"
            size: 22
            color: page.video ? "white" : Theme.ink
            tip: "Back (Esc)"
            onClicked: {
                if (page.video && Ui.fullScreen)
                    Ui.window.showNormal()
                Ui.go("back")
            }
        }
        IconButton {
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 14
            visible: page.video
            glyph: Ui.fullScreen ? "minimize" : "maximize"
            size: 22
            color: "white"
            tip: Ui.fullScreen ? "Exit fullscreen (F)" : "Fullscreen (F)"
            onClicked: Ui.toggleFullScreen()
        }
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 56
        anchors.topMargin: 64
        anchors.bottomMargin: 40
        visible: !page.video
        spacing: 56

        ColumnLayout {
            id: left
            Layout.fillHeight: true
            Layout.preferredWidth: parent.width * 0.48
            Layout.maximumWidth: parent.width * 0.48
            spacing: 22
            Item { Layout.fillHeight: true }
            Item {
                id: art
                Layout.alignment: Qt.AlignHCenter
                readonly property int size: Math.max(140, Math.min(520, left.width, page.height - 310))
                Layout.preferredWidth: size
                Layout.preferredHeight: size
                RectangularShadow {
                    anchors.fill: parent
                    radius: frame.radius
                    blur: 48
                    offset.y: 18
                    color: Qt.rgba(0, 0, 0, Theme.dark ? 0.6 : 0.25)
                }
                Rectangle {
                    id: frame
                    anchors.fill: parent
                    radius: Theme.radiusLarge + 4
                    gradient: Gradient {
                        orientation: Gradient.Horizontal
                        GradientStop { position: 0; color: "#ff7f00" }
                        GradientStop { position: 1; color: "#ff5500" }
                    }
                    Cover {
                        anchors.fill: parent
                        anchors.margins: 3
                        radius: Theme.radiusLarge + 1
                        source: page.track.art || ""
                        fallback: "disc-3"
                    }
                }
            }
            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                Layout.fillWidth: false
                Layout.preferredWidth: left.width
                Layout.maximumWidth: left.width
                spacing: 12
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    Text {
                        Layout.fillWidth: true
                        text: page.track.source ? Ui.title(page.track) : "Nothing playing"
                        elide: Text.ElideRight
                        color: Theme.ink
                        font.family: Theme.font
                        font.pixelSize: 28
                        font.weight: Font.Bold
                        font.letterSpacing: -0.3
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        SourceBadge { visible: !!page.track.source; source: Player.stream || page.track.source || "" }
                        Text {
                            Layout.fillWidth: true
                            text: [Ui.artist(page.track), page.track.album || ""].filter(s => s).join(" · ")
                            elide: Text.ElideRight
                            color: Theme.inkSecondary
                            font.family: Theme.font
                            font.pixelSize: Theme.textLg
                        }
                    }
                }
                LikeButton { track: page.track; size: 22 }
            }
            VisualizerBars {
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: art.size
                Layout.preferredHeight: 64
                visible: Ui.settings.visualizer
                count: 48
            }
            Item { Layout.fillHeight: true }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 8
            RowLayout {
                Layout.fillWidth: true
                TabStrip {
                    Layout.fillWidth: true
                    tabs: [{ id: "lyrics", label: "Lyrics" }, { id: "queue", label: "Up next", count: Player.queue.length || undefined }]
                    current: Ui.nowTab
                    onPicked: id => Ui.nowTab = id
                }
                IconButton {
                    visible: Ui.nowTab === "lyrics"
                    glyph: "maximize"
                    tip: "Fullscreen lyrics"
                    onClicked: Ui.karaoke = true
                }
            }
            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: Ui.nowTab === "queue" ? 1 : 0
                LyricsView { fontSize: 24 }
                QueueView {}
            }
        }
    }
}
