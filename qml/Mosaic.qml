import QtQuick

Item {
    id: root
    property var covers: []
    property string fallback: "list-music"
    Cover {
        anchors.fill: parent
        visible: root.covers.length < 4
        source: root.covers.length ? root.covers[0] : ""
        fallback: root.fallback
    }
    Grid {
        anchors.fill: parent
        visible: root.covers.length >= 4
        columns: 2
        spacing: 2
        Repeater {
            model: root.covers.length >= 4 ? root.covers.slice(0, 4) : []
            Cover {
                required property string modelData
                width: (root.width - 2) / 2
                height: (root.height - 2) / 2
                source: modelData
                radius: Theme.radius
            }
        }
    }
}
