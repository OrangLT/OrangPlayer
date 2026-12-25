import QtQuick
import QtQuick.Layouts
import Orang

Item {
    id: skin

    Rectangle {
        id: glass
        anchors.fill: parent
        anchors.margins: 6
        radius: 14
        border.width: 1
        border.color: "#3a3d48"
        gradient: Gradient {
            GradientStop { position: 0; color: "#2a2d36" }
            GradientStop { position: 0.12; color: "#15161b" }
            GradientStop { position: 1; color: "#050507" }
        }
        Rectangle {
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 1 }
            height: parent.height * 0.45
            radius: 13
            gradient: Gradient {
                GradientStop { position: 0; color: Qt.rgba(1, 1, 1, 0.09) }
                GradientStop { position: 1; color: Qt.rgba(1, 1, 1, 0) }
            }
        }

        MouseArea {
            anchors { left: parent.left; right: parent.right; top: parent.top }
            height: 30
            onPressed: Ui.window.startSystemMove()
        }
        Text {
            x: 16; y: 8
            text: "OrangPlayer"
            color: "#9aa0ad"
            font.family: Theme.font
            font.pixelSize: 11
            font.weight: Font.DemiBold
        }
        Row {
            anchors { right: parent.right; top: parent.top; margins: 4 }
            IconButton { glyph: "minimize-2"; size: 12; tip: "Minimize"; onClicked: Ui.window.showMinimized() }
            IconButton { glyph: "maximize"; size: 12; tip: "Full player"; onClicked: Ui.setSkin("default") }
            IconButton { glyph: "x"; size: 12; tip: "Quit"; onClicked: Qt.quit() }
        }

        RowLayout {
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 18; topMargin: 36 }
            spacing: 18
            Item {
                Layout.preferredWidth: 150
                Layout.preferredHeight: 190
                Cover {
                    id: art
                    width: 150; height: 150
                    radius: 4
                    source: Player.track.art || ""
                    fallback: "disc-3"
                }
                Item {
                    y: 152
                    width: 150; height: 40
                    clip: true
                    Cover {
                        width: 150; height: 150
                        radius: 4
                        source: Player.track.art || ""
                        fallback: "disc-3"
                        opacity: 0.25
                        transform: Scale { yScale: -1; origin.y: 75 }
                    }
                }
                Rectangle {
                    y: 152
                    width: 150; height: 40
                    gradient: Gradient {
                        GradientStop { position: 0; color: Qt.rgba(0.02, 0.02, 0.03, 0.2) }
                        GradientStop { position: 1; color: "#08090b" }
                    }
                }
            }
            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignTop
                spacing: 4
                Text {
                    Layout.fillWidth: true
                    text: Player.track.source ? Ui.title(Player.track) : "Nothing playing"
                    elide: Text.ElideRight
                    color: "#f2f3f6"
                    font.family: Theme.font
                    font.pixelSize: 20
                    font.weight: Font.DemiBold
                }
                Text {
                    Layout.fillWidth: true
                    text: [Ui.artist(Player.track), Player.track.album || ""].filter(s => s).join(" — ")
                    elide: Text.ElideRight
                    color: "#8d93a1"
                    font.family: Theme.font
                    font.pixelSize: 13
                }
                VisualizerBars {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 70
                    Layout.topMargin: 10
                    count: 32
                    color: Theme.primary
                }
            }
        }

        RowLayout {
            anchors { left: parent.left; right: parent.right; bottom: controls.top; leftMargin: 18; rightMargin: 18; bottomMargin: 4 }
            Text { text: Player.formatTime(Player.position); color: "#8d93a1"; font.family: Theme.font; font.pixelSize: 11 }
            SeekSlider {
                Layout.fillWidth: true
                from: 0
                to: Math.max(1, Player.duration)
                value: Player.position
                onMoved: Player.seek(value)
            }
            Text { text: Player.formatTime(Player.duration); color: "#8d93a1"; font.family: Theme.font; font.pixelSize: 11 }
        }

        Rectangle {
            id: controls
            anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 12 }
            width: 300
            height: 56
            radius: 28
            border.width: 1
            border.color: "#3a3d48"
            gradient: Gradient {
                GradientStop { position: 0; color: "#30333d" }
                GradientStop { position: 0.5; color: "#15161b" }
                GradientStop { position: 1; color: "#0c0d10" }
            }
            Row {
                anchors.centerIn: parent
                spacing: 6
                IconButton { anchors.verticalCenter: parent.verticalCenter; glyph: "shuffle"; size: 14; active: Player.shuffle; onClicked: Player.shuffle = !Player.shuffle }
                IconButton { anchors.verticalCenter: parent.verticalCenter; glyph: "skip-back-fill"; size: 16; color: "#e6e8ee"; onClicked: Player.previous() }
                Rectangle {
                    width: 48; height: 48; radius: 24
                    border.width: 2
                    border.color: "#1d1e24"
                    gradient: Gradient {
                        GradientStop { position: 0; color: Qt.lighter(Theme.primary, 1.35) }
                        GradientStop { position: 0.5; color: Theme.primary }
                        GradientStop { position: 1; color: Qt.darker(Theme.primary, 1.5) }
                    }
                    Rectangle {
                        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 4 }
                        height: parent.height / 2 - 4
                        radius: height / 2
                        color: Qt.rgba(1, 1, 1, 0.22)
                    }
                    Icon {
                        anchors.centerIn: parent
                        anchors.horizontalCenterOffset: Player.paused || Player.idle ? 2 : 0
                        icon: Player.paused || Player.idle ? "play-fill" : "pause-fill"
                        size: 20
                        color: "white"
                    }
                    MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Player.togglePause() }
                }
                IconButton { anchors.verticalCenter: parent.verticalCenter; glyph: "skip-forward-fill"; size: 16; color: "#e6e8ee"; onClicked: Player.next() }
                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: Player.repeat === "one" ? "repeat-1" : "repeat"
                    size: 14
                    active: Player.repeat !== "off"
                    onClicked: Player.repeat = Player.repeat === "off" ? "all" : Player.repeat === "all" ? "one" : "off"
                }
            }
        }
        RowLayout {
            anchors { right: parent.right; bottom: parent.bottom; rightMargin: 18; bottomMargin: 28 }
            Icon { icon: Player.muted || Player.volume === 0 ? "volume-x" : "volume-2"; size: 14; color: "#8d93a1" }
            SeekSlider {
                Layout.preferredWidth: 80
                from: 0; to: 100
                value: Player.volume
                onMoved: Player.volume = value
            }
        }
    }
}
