import QtQuick
import QtQuick.Shapes
import Orang

Item {
    id: skin
    readonly property real progress: Player.duration > 0 ? Player.position / Player.duration : 0
    readonly property real size: Math.min(width, height) - 8

    Rectangle {
        id: body
        anchors.centerIn: parent
        width: skin.size
        height: skin.size
        radius: width / 2
        color: "#0b0b0e"
        border.width: 1
        border.color: "#2b2c33"

        Shape {
            anchors.fill: parent
            preferredRendererType: Shape.CurveRenderer
            ShapePath {
                strokeColor: "#24252c"
                strokeWidth: 6
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                PathAngleArc { centerX: body.width / 2; centerY: body.height / 2; radiusX: body.width / 2 - 10; radiusY: radiusX; startAngle: -90; sweepAngle: 360 }
            }
            ShapePath {
                strokeColor: Theme.primary
                strokeWidth: 6
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                PathAngleArc { centerX: body.width / 2; centerY: body.height / 2; radiusX: body.width / 2 - 10; radiusY: radiusX; startAngle: -90; sweepAngle: 360 * skin.progress }
            }
        }

        Item {
            id: record
            anchors.centerIn: parent
            width: parent.width - 44
            height: width
            NumberAnimation on rotation {
                from: 0; to: 360; duration: 8000
                loops: Animation.Infinite
                running: true
                paused: Player.paused || Player.idle
            }
            Rectangle {
                anchors.fill: parent
                radius: width / 2
                color: "#121216"
                Repeater {
                    model: 7
                    Rectangle {
                        required property int index
                        anchors.centerIn: parent
                        width: parent.width - 18 - index * 14
                        height: width
                        radius: width / 2
                        color: "transparent"
                        border.width: 1
                        border.color: Qt.rgba(1, 1, 1, 0.05)
                    }
                }
            }
            Cover {
                anchors.centerIn: parent
                width: parent.width * 0.52
                height: width
                radius: width / 2
                source: Player.track.art || ""
                fallback: "disc-3"
            }
            Rectangle { anchors.centerIn: parent; width: 10; height: 10; radius: 5; color: "#0b0b0e" }
        }

        HoverHandler { id: hover }
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onPressed: mouse => { if (mouse.button === Qt.LeftButton) Ui.window.startSystemMove() }
            onClicked: mouse => { if (mouse.button === Qt.RightButton) Ui.setSkin("default") }
            onDoubleClicked: Player.togglePause()
            onWheel: wheel => Player.volume = Player.volume + (wheel.angleDelta.y > 0 ? 5 : -5)
        }

        Item {
            anchors.fill: parent
            opacity: hover.hovered ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.normal } }
            Rectangle {
                anchors.centerIn: parent
                width: 150; height: 46
                radius: 23
                color: Qt.rgba(0, 0, 0, 0.72)
                Row {
                    anchors.centerIn: parent
                    spacing: 4
                    IconButton { glyph: "skip-back-fill"; size: 16; color: "white"; onClicked: Player.previous() }
                    IconButton { glyph: Player.paused || Player.idle ? "play-fill" : "pause-fill"; size: 18; color: Theme.primary; onClicked: Player.togglePause() }
                    IconButton { glyph: "skip-forward-fill"; size: 16; color: "white"; onClicked: Player.next() }
                }
            }
            Rectangle {
                anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 34 }
                width: Math.min(parent.width * 0.62, title.implicitWidth + 24)
                height: 26
                radius: 13
                color: Qt.rgba(0, 0, 0, 0.72)
                Text {
                    id: title
                    anchors.centerIn: parent
                    width: parent.width - 20
                    horizontalAlignment: Text.AlignHCenter
                    text: Player.track.source ? Ui.title(Player.track) + " · " + Ui.artist(Player.track) : "Nothing playing"
                    elide: Text.ElideRight
                    color: "white"
                    font.family: Theme.font
                    font.pixelSize: 11
                }
            }
            Row {
                anchors { horizontalCenter: parent.horizontalCenter; top: parent.top; topMargin: 26 }
                IconButton { glyph: "maximize"; size: 12; color: "white"; tip: "Full player"; onClicked: Ui.setSkin("default") }
                IconButton { glyph: "x"; size: 12; color: "white"; tip: "Quit"; onClicked: Qt.quit() }
            }
        }
    }
}
