import QtQuick
import QtQuick.Controls

Flickable {
    id: strip
    property var tabs: []
    property string current
    signal picked(string id)
    implicitWidth: row.implicitWidth
    implicitHeight: 36
    contentWidth: row.implicitWidth
    contentHeight: height
    flickableDirection: Flickable.HorizontalFlick
    boundsBehavior: Flickable.StopAtBounds
    clip: true

    Row {
        id: row
        spacing: 4
        Repeater {
            model: strip.tabs
            delegate: AbstractButton {
                id: tab
                required property var modelData
                readonly property bool selected: strip.current === modelData.id
                implicitWidth: contents.implicitWidth + 24
                implicitHeight: 36
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.label
                Accessible.selected: selected
                onClicked: strip.picked(modelData.id)
                onActiveFocusChanged: if (activeFocus) strip.contentX = Math.max(0, Math.min(x, strip.contentWidth - strip.width))
                background: Rectangle {
                    color: "transparent"
                    radius: Theme.radius
                    border.width: tab.visualFocus ? 2 : 0
                    border.color: Theme.primary
                    Rectangle {
                        anchors.bottom: parent.bottom
                        anchors.horizontalCenter: parent.horizontalCenter
                        width: tab.selected ? parent.width - 16 : 0
                        height: 2
                        radius: 1
                        color: Theme.primary
                        Behavior on width { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
                    }
                }
                contentItem: Item {
                    Row {
                        id: contents
                        anchors.centerIn: parent
                        spacing: 6
                        Text {
                            text: tab.modelData.label
                            color: tab.selected ? Theme.ink : tab.hovered ? Theme.inkSecondary : Theme.inkMuted
                            font.family: Theme.font
                            font.pixelSize: Theme.text
                            font.weight: tab.selected ? Font.DemiBold : Font.Medium
                        }
                        Icon {
                            visible: !!tab.modelData.busy
                            icon: "loader-circle"
                            size: 12
                            color: Theme.inkMuted
                            anchors.verticalCenter: parent.verticalCenter
                            RotationAnimator on rotation { from: 0; to: 360; duration: 900; loops: Animation.Infinite; running: parent.visible }
                        }
                        Text {
                            visible: tab.modelData.count !== undefined && !tab.modelData.busy
                            text: tab.modelData.count !== undefined ? tab.modelData.count : ""
                            color: Theme.inkMuted
                            font.family: Theme.font
                            font.pixelSize: Theme.textXs
                            anchors.verticalCenter: parent.verticalCenter
                        }
                    }
                }
            }
        }
    }
}
