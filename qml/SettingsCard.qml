import QtQuick
import QtQuick.Layouts

Rectangle {
    id: card
    property string title
    property string subtitle
    default property alias content: body.data
    Layout.fillWidth: true
    implicitHeight: body.implicitHeight + head.implicitHeight + 48
    radius: Theme.radiusLarge
    color: Theme.surface1
    border.width: 1
    border.color: Theme.border
    ColumnLayout {
        id: head
        x: 20
        y: 18
        width: parent.width - 40
        spacing: 2
        Text { text: card.title; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.textLg; font.weight: Font.Bold }
        Text {
            Layout.fillWidth: true
            visible: card.subtitle !== ""
            text: card.subtitle
            wrapMode: Text.WordWrap
            color: Theme.inkMuted
            linkColor: Theme.primary
            font.family: Theme.font
            font.pixelSize: Theme.textSm
            onLinkActivated: link => Qt.openUrlExternally(link)
            HoverHandler { cursorShape: parent.hoveredLink ? Qt.PointingHandCursor : Qt.ArrowCursor }
        }
    }
    ColumnLayout {
        id: body
        x: 20
        y: head.y + head.implicitHeight + 14
        width: parent.width - 40
        spacing: 12
    }
}
