import QtQuick
import QtQuick.Effects

Item {
    id: card
    property string art
    property string title
    property string subtitle
    property string fallback: "disc-3"
    property bool round: false
    signal clicked()
    signal play()

    width: 180
    height: 180 + 58
    readonly property bool hot: hover.hovered
    HoverHandler { id: hover }

    Item {
        id: body
        width: parent.width
        height: width
        y: card.hot ? -4 : 0
        Behavior on y { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }

        RectangularShadow {
            anchors.fill: parent
            radius: cover.radius
            blur: card.hot ? 28 : 12
            offset.y: card.hot ? 12 : 4
            color: Qt.rgba(0, 0, 0, Theme.dark ? (card.hot ? 0.55 : 0.35) : (card.hot ? 0.22 : 0.1))
            Behavior on blur { NumberAnimation { duration: Theme.normal } }
        }
        Cover {
            id: cover
            anchors.fill: parent
            source: card.art
            fallback: card.fallback
            radius: card.round ? width / 2 : Theme.radiusLarge
        }
    }
    Text {
        anchors { left: parent.left; right: parent.right; top: body.bottom; topMargin: 10 + (card.hot ? 4 : 0) }
        horizontalAlignment: card.round ? Text.AlignHCenter : Text.AlignLeft
        text: card.title
        elide: Text.ElideRight
        color: Theme.ink
        font.family: Theme.font
        font.pixelSize: Theme.text
        font.weight: Font.DemiBold
    }
    Text {
        anchors { left: parent.left; right: parent.right; top: body.bottom; topMargin: 30 + (card.hot ? 4 : 0) }
        horizontalAlignment: card.round ? Text.AlignHCenter : Text.AlignLeft
        text: card.subtitle
        elide: Text.ElideRight
        color: Theme.inkMuted
        font.family: Theme.font
        font.pixelSize: Theme.textSm
    }
    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: card.clicked()
    }
    Rectangle {
        x: body.width - width - 10
        y: body.y + body.height - height - 10 + (card.hot ? 0 : 8)
        width: 44
        height: 44
        radius: 22
        color: playArea.containsMouse ? Theme.primaryHover : Theme.primary
        opacity: card.hot ? 1 : 0
        scale: playArea.pressed ? 0.94 : 1
        Behavior on opacity { NumberAnimation { duration: Theme.normal } }
        Behavior on y { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
        Icon {
            anchors.centerIn: parent
            anchors.horizontalCenterOffset: 1
            icon: "play-fill"
            size: 18
            color: Theme.inkOnPrimary
        }
        MouseArea {
            id: playArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: card.play()
        }
    }
}
