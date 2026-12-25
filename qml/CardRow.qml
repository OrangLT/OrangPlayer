import QtQuick
import QtQuick.Controls

ListView {
    id: strip
    property var items: []
    property bool round: false
    signal opened(var item, int index)
    signal played(var item, int index)
    orientation: ListView.Horizontal
    height: 250
    spacing: 16
    clip: true
    model: items
    boundsBehavior: Flickable.StopAtBounds
    topMargin: 6
    ScrollBar.horizontal: ThinScrollBar {}

    delegate: Card {
        required property var modelData
        required property int index
        art: modelData.art || (modelData.covers && modelData.covers.length ? modelData.covers[0] : "")
        title: modelData.cardTitle || modelData.title || modelData.album || modelData.name || modelData.artist || ""
        subtitle: modelData.cardSubtitle || modelData.artist || ""
        round: strip.round
        onClicked: strip.opened(modelData, index)
        onPlay: strip.played(modelData, index)
    }
}
