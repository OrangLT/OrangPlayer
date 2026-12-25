import QtQuick

Rectangle {
    property string source
    readonly property var info: Theme.sources[source] || Theme.sources.url
    implicitWidth: label.implicitWidth + 10
    implicitHeight: 18
    radius: Theme.radius > 0 ? 3 : 0
    color: Qt.alpha(info.color, 0.14)
    Text {
        id: label
        anchors.centerIn: parent
        text: parent.info.label
        color: parent.info.color
        font.family: Theme.font
        font.pixelSize: 10
        font.weight: Font.Bold
        font.letterSpacing: 0.4
    }
}
