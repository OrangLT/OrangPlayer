import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ListView {
    id: list
    property var tracks: []
    property var context: ({})
    property string origin
    property var flagged: []
    property bool showAlbum: width - leftInset - rightInset > 720
    property string emptyText: "Nothing here yet"
    property bool reorderable: false
    property real leftInset: 0
    property real rightInset: 0
    property real topCover: 0
    signal activated(int index)
    signal moved(int from, int to)

    property int dragFrom: -1
    property int dropAt: -1
    property point dragPos
    readonly property real rowStep: 56 + spacing
    function dragTo(scenePos) {
        dragPos = scenePos
        // rows can be off index * rowStep, so count from the dragged row
        const y = contentItem.mapFromItem(null, scenePos.x, scenePos.y).y
        dropAt = Math.max(0, Math.min(count, dragFrom + Math.round((y - currentItem.y) / rowStep)))
    }
    Timer {
        interval: 16
        repeat: true
        running: list.dragFrom >= 0
        onTriggered: {
            const y = list.mapFromItem(null, list.dragPos.x, list.dragPos.y).y
            const top = list.topCover + 48
            const step = y < top ? (y - top) / 3 : y > list.height - 48 ? (y - list.height + 48) / 3 : 0
            if (step === 0 || list.contentHeight <= list.height)
                return
            list.contentY = Math.max(list.originY, Math.min(list.contentY + step, list.originY + list.contentHeight - list.height))
            list.dragTo(list.dragPos)
        }
    }
    Rectangle {
        parent: list.contentItem
        visible: list.dragFrom >= 0 && !!list.currentItem
        z: 10
        x: list.leftInset + 8
        y: list.currentItem ? list.currentItem.y + (list.dropAt - list.dragFrom) * list.rowStep - list.spacing / 2 - 1 : 0
        width: list.width - list.leftInset - list.rightInset - 28
        height: 2
        radius: 1
        color: Theme.primary
    }

    // a model change jumps back to the top, keep the spot
    onTracksChanged: { const y = contentY; model = tracks; contentY = y; returnToBounds() }
    clip: true
    spacing: 2
    boundsBehavior: Flickable.StopAtBounds
    reuseItems: true
    ScrollBar.vertical: ThinScrollBar {}
    onActivated: index => Ui.playList(list.tracks, index, list.origin)

    delegate: TrackRow {
        required property var modelData
        required property int index
        x: list.leftInset
        width: list.width - list.leftInset - list.rightInset - 12
        track: modelData
        origin: list.origin
        number: index + 1
        showAlbum: list.showAlbum
        flagged: list.flagged.indexOf(modelData.position !== undefined ? modelData.position : -2) >= 0
        context: Object.assign({ position: modelData.position }, list.context)
        onActivated: list.activated(index)
        reorderable: list.reorderable
        // the current item stays alive off screen, so the drag keeps going
        onDragStarted: { list.currentIndex = index; list.dragFrom = index; list.dropAt = index }
        onDragMoved: pos => list.dragTo(pos)
        onDragEnded: drop => {
            const from = list.dragFrom, to = list.dropAt > from ? list.dropAt - 1 : list.dropAt
            list.dragFrom = -1
            list.currentIndex = -1
            if (drop && to !== from)
                list.moved(from, to)
        }
    }

    Text {
        anchors.centerIn: parent
        anchors.verticalCenterOffset: list.topMargin / 2
        visible: list.count === 0
        width: Math.max(0, list.width - list.leftInset - list.rightInset - 32)
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        text: list.emptyText
        color: Theme.inkMuted
        font.family: Theme.font
        font.pixelSize: Theme.text
    }
}
