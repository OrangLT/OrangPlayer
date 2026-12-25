import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Popup {
    id: dialog
    property var track: ({})
    readonly property var fields: [
        { key: "title", label: "Title" }, { key: "artist", label: "Artist" }, { key: "album", label: "Album" },
        { key: "albumArtist", label: "Album artist" }, { key: "genre", label: "Genre" },
        { key: "year", label: "Year", narrow: true }, { key: "trackNo", label: "Track", narrow: true }
    ]
    anchors.centerIn: Overlay.overlay
    width: 460
    modal: true
    focus: true
    padding: 20
    Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.55) }
    background: Rectangle { radius: Theme.radiusLarge; color: Theme.surface2; border.width: 1; border.color: Theme.borderStrong }

    function edit(t) {
        track = t
        for (let i = 0; i < inputs.count; ++i) {
            const f = inputs.itemAt(i)
            const v = t[f.key]
            f.field.text = v === undefined || v === 0 ? "" : String(v)
        }
        open()
        inputs.itemAt(0).field.forceActiveFocus()
    }
    function save() {
        const changed = {}
        for (let i = 0; i < inputs.count; ++i) {
            const f = inputs.itemAt(i)
            const old = track[f.key] === undefined || track[f.key] === 0 ? "" : String(track[f.key])
            if (f.field.text.trim() !== old)
                changed[f.key] = f.key === "year" || f.key === "trackNo" ? (parseInt(f.field.text) || 0) : f.field.text.trim()
        }
        close()
        if (Object.keys(changed).length === 0)
            return
        if (Library.editTags(track, changed))
            Ui.info("Tags saved")
        else
            Ui.error("Couldn't write tags to that file")
    }

    contentItem: ColumnLayout {
        spacing: 12
        Text { text: "Edit tags"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.textLg; font.weight: Font.Bold }
        Text {
            Layout.fillWidth: true
            text: dialog.track.source === "local" ? (dialog.track.path || "") : "Downloaded copy of " + (dialog.track.title || "")
            elide: Text.ElideMiddle
            color: Theme.inkMuted
            font.family: Theme.font
            font.pixelSize: Theme.textXs
        }
        GridLayout {
            Layout.fillWidth: true
            columns: 2
            columnSpacing: 12
            rowSpacing: 8
            Repeater {
                id: inputs
                model: dialog.fields
                ColumnLayout {
                    required property var modelData
                    readonly property string key: modelData.key
                    property alias field: input
                    Layout.fillWidth: true
                    Layout.columnSpan: modelData.narrow ? 1 : 2
                    spacing: 4
                    Text { text: modelData.label; color: Theme.inkSecondary; font.family: Theme.font; font.pixelSize: Theme.textXs }
                    Field {
                        id: input
                        Layout.fillWidth: true
                        inputMethodHints: modelData.narrow ? Qt.ImhDigitsOnly : Qt.ImhNone
                        onAccepted: dialog.save()
                    }
                }
            }
        }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 8
            BrandButton { text: "Cancel"; secondary: true; onClicked: dialog.close() }
            BrandButton { text: "Save"; onClicked: dialog.save() }
        }
    }
}
