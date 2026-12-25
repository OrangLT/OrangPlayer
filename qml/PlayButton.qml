import QtQuick
import QtQuick.Controls

AbstractButton {
    id: play
    property bool playing: false
    property bool busy: false
    property int diameter: 44
    implicitWidth: diameter
    implicitHeight: diameter
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    opacity: enabled ? 1 : 0.5
    Accessible.name: busy ? "Loading" : playing ? "Pause" : "Play"
    background: Rectangle {
        radius: play.diameter / 2
        border.width: play.visualFocus ? 2 : 0
        border.color: Theme.ink
        color: play.pressed ? Theme.primaryActive : play.hovered ? Theme.primaryHover : Theme.primary
        scale: play.pressed ? 0.95 : play.hovered ? 1.06 : 1
        Behavior on scale { NumberAnimation { duration: Theme.fast } }
    }
    contentItem: Item {
        Icon {
            anchors.centerIn: parent
            anchors.horizontalCenterOffset: play.playing ? 0 : 1
            visible: !play.busy
            icon: play.playing ? "pause-fill" : "play-fill"
            size: Math.round(play.diameter * 0.45)
            color: Theme.inkOnPrimary
        }
        // own icon so the play icon never stays tilted where the spin stopped
        Icon {
            anchors.centerIn: parent
            visible: play.busy
            icon: "loader-circle"
            size: Math.round(play.diameter * 0.45)
            color: Theme.inkOnPrimary
            RotationAnimator on rotation { running: play.busy; from: 0; to: 360; duration: 900; loops: Animation.Infinite }
        }
    }
}
