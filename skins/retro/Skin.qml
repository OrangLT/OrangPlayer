import QtQuick
import QtQuick.Layouts
import Orang

Rectangle {
    id: skin
    color: "#2b2b33"
    border.width: 1
    border.color: "#0e0e12"

    readonly property color lcd: "#00e25b"
    readonly property string mono: "monospace"
    readonly property bool live: !Player.paused && !Player.idle
    readonly property var levels: live ? Ui.bars(19) : []

    component Bevel: Rectangle {
        id: b
        property string label
        property string glyph
        property bool lit: false
        signal clicked()
        implicitWidth: 44
        implicitHeight: 32
        color: ma.pressed ? "#1d1d22" : "#3c3c46"
        border.width: 1
        border.color: ma.pressed ? "#101014" : "#5c5c68"
        Rectangle {
            anchors { right: parent.right; bottom: parent.bottom; left: parent.left }
            height: 1
            color: "#101014"
        }
        Icon { anchors.centerIn: parent; visible: b.glyph !== ""; icon: b.glyph; size: 15; color: "#d8d8e0" }
        Row {
            anchors.centerIn: parent
            visible: b.label !== ""
            spacing: 4
            Rectangle { width: 6; height: 6; radius: 3; anchors.verticalCenter: parent.verticalCenter; color: b.lit ? skin.lcd : "#15151a" }
            Text { text: b.label; color: "#d8d8e0"; font.family: skin.mono; font.pixelSize: 10; font.bold: true }
        }
        MouseArea { id: ma; anchors.fill: parent; onClicked: b.clicked() }
    }

    Component.onCompleted: Visualizer.hold(skin, live)
    onLiveChanged: Visualizer.hold(skin, live)

    Item {
        id: titleBar
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 4 }
        height: 22
        MouseArea { anchors.fill: parent; onPressed: Ui.window.startSystemMove(); onDoubleClicked: Ui.setSkin("default") }
        Column {
            anchors { left: parent.left; right: name.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
            spacing: 2
            Repeater { model: 4; Rectangle { width: parent.width; height: 2; color: index % 2 ? "#6b4a12" : Theme.primary; required property int index } }
        }
        Text {
            id: name
            anchors.centerIn: parent
            text: "ORANGPLAYER"
            color: "#e0e0e8"
            font.family: skin.mono
            font.pixelSize: 11
            font.bold: true
            font.letterSpacing: 2
        }
        Column {
            anchors { left: name.right; right: buttons.left; leftMargin: 8; rightMargin: 8; verticalCenter: parent.verticalCenter }
            spacing: 2
            Repeater { model: 4; Rectangle { width: parent.width; height: 2; color: index % 2 ? "#6b4a12" : Theme.primary; required property int index } }
        }
        Row {
            id: buttons
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            spacing: 3
            Bevel { implicitWidth: 18; implicitHeight: 16; glyph: "minimize-2"; onClicked: Ui.window.showMinimized() }
            Bevel { implicitWidth: 18; implicitHeight: 16; glyph: "maximize"; onClicked: Ui.setSkin("default") }
            Bevel { implicitWidth: 18; implicitHeight: 16; glyph: "x"; onClicked: Qt.quit() }
        }
    }

    Rectangle {
        id: screen
        anchors { left: parent.left; top: titleBar.bottom; leftMargin: 10; topMargin: 8 }
        width: 200
        height: 88
        color: "black"
        border.width: 2
        border.color: "#15151a"
        Text {
            x: 12; y: 8
            text: Player.idle ? "" : Player.paused ? "❚❚" : "▶"
            color: skin.lcd
            font.pixelSize: 14
        }
        Text {
            x: 44; y: 2
            text: Player.formatTime(Player.position).padStart(5, "0")
            color: skin.lcd
            font.family: skin.mono
            font.pixelSize: 34
            font.bold: true
        }
        Row {
            anchors { left: parent.left; bottom: parent.bottom; leftMargin: 10; bottomMargin: 6 }
            spacing: 2
            Repeater {
                model: 19
                Rectangle {
                    required property int index
                    readonly property real level: skin.levels[index] || 0
                    width: 7
                    height: Math.max(1, level * 30)
                    anchors.bottom: parent.bottom
                    gradient: Gradient {
                        GradientStop { position: 0; color: "#e8412c" }
                        GradientStop { position: 0.5; color: "#e8d42c" }
                        GradientStop { position: 1; color: skin.lcd }
                    }
                }
            }
        }
    }

    ColumnLayout {
        anchors { left: screen.right; right: parent.right; top: screen.top; leftMargin: 10; rightMargin: 10 }
        spacing: 8
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 26
            color: "black"
            clip: true
            Text {
                id: marquee
                readonly property string line: Player.track.source
                    ? (Player.index + 1) + ". " + [Ui.artist(Player.track), Ui.title(Player.track)].filter(s => s).join(" - ") + "  (" + Player.formatTime(Player.duration) + ")  ***  "
                    : "OrangPlayer  ***  "
                y: 4
                text: line + line
                color: skin.lcd
                font.family: skin.mono
                font.pixelSize: 14
                NumberAnimation on x {
                    from: 0
                    to: -marquee.implicitWidth / 2
                    duration: Math.max(4000, marquee.line.length * 180)
                    loops: Animation.Infinite
                    running: marquee.implicitWidth / 2 > marquee.parent.width
                }
            }
        }
        RowLayout {
            spacing: 10
            Text { text: (Player.track.source ? Theme.sources[Player.track.source].label : "----").padEnd(4, " ") + " STEREO"; color: skin.lcd; font.family: skin.mono; font.pixelSize: 12; font.bold: true }
            Item { Layout.fillWidth: true }
            Text { text: "VOL"; color: "#a8a8b4"; font.family: skin.mono; font.pixelSize: 11 }
        }
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 12
            color: "#101014"
            border.width: 1
            border.color: "#45454f"
            Rectangle {
                width: (parent.width - 2) * Player.volume / 100
                height: parent.height - 2
                x: 1; y: 1
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0; color: "#0c5a2a" }
                    GradientStop { position: 1; color: skin.lcd }
                }
            }
            MouseArea {
                anchors.fill: parent
                onPressed: mouse => Player.volume = mouse.x / width * 100
                onPositionChanged: mouse => Player.volume = Math.max(0, Math.min(100, mouse.x / width * 100))
            }
        }
    }

    Rectangle {
        id: seek
        anchors { left: parent.left; right: parent.right; top: screen.bottom; leftMargin: 10; rightMargin: 10; topMargin: 10 }
        height: 14
        color: "#101014"
        border.width: 1
        border.color: "#45454f"
        Rectangle {
            x: Math.max(1, (seek.width - width) * (Player.duration > 0 ? Player.position / Player.duration : 0))
            y: 1
            width: 40
            height: seek.height - 2
            color: "#8a8a96"
            border.width: 1
            border.color: "#c8c8d2"
        }
        MouseArea {
            anchors.fill: parent
            onClicked: mouse => { if (Player.duration > 0) Player.seek(mouse.x / width * Player.duration) }
        }
    }

    Row {
        anchors { left: parent.left; top: seek.bottom; leftMargin: 10; topMargin: 10 }
        spacing: 2
        Bevel { glyph: "skip-back-fill"; onClicked: Player.previous() }
        Bevel { glyph: "play-fill"; onClicked: Player.paused = false }
        Bevel { glyph: "pause-fill"; onClicked: Player.togglePause() }
        Bevel { glyph: "x"; onClicked: Player.stop() }
        Bevel { glyph: "skip-forward-fill"; onClicked: Player.next() }
        Item { width: 8; height: 1 }
        Bevel { glyph: "folder"; onClicked: Ui.openFiles() }
    }
    Row {
        anchors { right: parent.right; top: seek.bottom; rightMargin: 10; topMargin: 10 }
        spacing: 2
        Bevel { implicitWidth: 76; label: "SHUFFLE"; lit: Player.shuffle; onClicked: Player.shuffle = !Player.shuffle }
        Bevel { implicitWidth: 52; label: "REP"; lit: Player.repeat !== "off"; onClicked: Player.repeat = Player.repeat === "off" ? "all" : "off" }
    }
}
