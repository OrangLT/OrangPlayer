import QtQuick
import QtQuick.Layouts

ColumnLayout {
    spacing: 12
    Repeater {
        model: [
            { label: "Audio format", key: "audioFormat", options: ["mp3", "flac", "m4a", "wav"],
              hints: { mp3: "Plays on anything. Highest quality VBR.",
                       flac: "Lossless, bigger files. YouTube audio is already compressed, so it won't sound better than the source.",
                       m4a: "Keeps YouTube's own AAC stream when there is one, so no re-encoding.",
                       wav: "Uncompressed. Much bigger files, same quality as the source." } },
            { label: "Video format", key: "videoFormat", options: ["mp4", "mkv"],
              hints: { mp4: "Plays on anything. Picks H.264 video with AAC sound, up to 1080p.",
                       mkv: "Best quality streams as they come, up to 1080p. Some phones and TVs won't play it." } }
        ]
        RowLayout {
            required property var modelData
            readonly property string value: Downloads[modelData.key]
            Layout.fillWidth: true
            spacing: 12
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                Text { text: modelData.label; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                Text {
                    Layout.fillWidth: true
                    text: modelData.hints[value]
                    wrapMode: Text.WordWrap
                    color: Theme.inkMuted
                    font.family: Theme.font
                    font.pixelSize: Theme.textSm
                }
            }
            Segmented {
                options: modelData.options
                current: value
                onPicked: v => Downloads[modelData.key] = v
            }
        }
    }
}
