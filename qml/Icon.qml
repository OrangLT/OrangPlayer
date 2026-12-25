import QtQuick
import QtQuick.Controls.impl

IconImage {
    property string icon
    property int size: 18
    source: icon ? Theme.icon(icon) : ""
    sourceSize: Qt.size(size, size)
    color: Theme.ink
}
