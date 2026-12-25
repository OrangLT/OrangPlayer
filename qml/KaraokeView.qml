import QtQuick
import QtQuick.Effects
import QtQuick.Layouts

Rectangle {
    id: view
    color: "black"
    focus: visible
    Keys.onEscapePressed: Ui.karaoke = false

    Image {
        id: art
        anchors.fill: parent
        source: Player.track.art || ""
        fillMode: Image.PreserveAspectCrop
        sourceSize: Qt.size(256, 256)
        visible: false
    }
    MultiEffect {
        anchors.fill: parent
        source: art
        blurEnabled: true
        blur: 1
        blurMax: 64
        brightness: -0.35
        saturation: 0.3
        visible: art.status === Image.Ready
    }
    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            GradientStop { position: 0; color: Qt.rgba(0, 0, 0, 0.2) }
            GradientStop { position: 1; color: Qt.rgba(0, 0, 0, 0.75) }
        }
    }
    VisualizerBars {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: parent.height * 0.25
        visible: view.visible && Ui.settings.visualizer
        barOpacity: 0.35
        count: 64
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 48
        spacing: 24
        RowLayout {
            Layout.fillWidth: true
            spacing: 16
            Cover { Layout.preferredWidth: 64; Layout.preferredHeight: 64; source: Player.track.art || "" }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                Text { Layout.fillWidth: true; elide: Text.ElideRight; text: Player.track.source ? Ui.title(Player.track) : "Nothing playing"; color: "white"; font.family: Theme.font; font.pixelSize: Theme.textXl; font.weight: Font.Bold }
                Text { Layout.fillWidth: true; elide: Text.ElideRight; text: Ui.artist(Player.track); color: Qt.rgba(1, 1, 1, 0.7); font.family: Theme.font; font.pixelSize: Theme.textLg }
            }
            IconButton { glyph: Player.paused ? "play-fill" : "pause-fill"; color: "white"; size: 22; onClicked: Player.togglePause() }
            IconButton { glyph: "minimize"; color: "white"; size: 20; tip: "Close (Esc)"; onClicked: Ui.karaoke = false }
        }
        LyricsView {
            Layout.fillWidth: true
            Layout.fillHeight: true
            centered: true
            fontSize: Math.max(26, Math.min(44, view.height / 18))
            bright: "white"
            dim: Qt.rgba(1, 1, 1, 0.35)
        }
    }
}
