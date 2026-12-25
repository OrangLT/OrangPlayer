import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Popup {
    id: dialog
    property string title: "New playlist"
    property string action: "Create"
    signal accepted(string name)
    anchors.centerIn: Overlay.overlay
    width: 380
    modal: true
    focus: true
    padding: 20
    Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.55) }
    background: Rectangle { radius: Theme.radiusLarge; color: Theme.surface2; border.width: 1; border.color: Theme.borderStrong }
    onOpened: { field.forceActiveFocus(); field.selectAll() }

    function ask(title, action, initial) {
        dialog.title = title
        dialog.action = action
        field.text = initial || ""
        open()
    }
    function done() {
        if (field.text.trim() === "") return
        close()
        accepted(field.text.trim())
    }

    contentItem: ColumnLayout {
        spacing: 14
        Text { text: dialog.title; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.textLg; font.weight: Font.Bold }
        Field { id: field; Layout.fillWidth: true; placeholderText: "Name"; onAccepted: dialog.done() }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 8
            BrandButton { text: "Cancel"; secondary: true; onClicked: dialog.close() }
            BrandButton { text: dialog.action; enabled: field.text.trim() !== ""; onClicked: dialog.done() }
        }
    }
}
