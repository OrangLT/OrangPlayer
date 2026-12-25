import QtQuick

IconButton {
    id: control
    property var track
    readonly property bool liked: Library.likesRevision >= 0 && !!track && Library.isLiked(Ui.key(track))
    glyph: liked ? "heart-fill" : "heart"
    active: liked
    size: 16
    tip: liked ? "Remove from Liked Songs" : "Save to Liked Songs"
    visible: !!track && !!track.source
    onClicked: {
        Library.setLiked(track, !liked)
        if (liked) pop.restart()
    }
    SequentialAnimation {
        id: pop
        NumberAnimation { target: control.contentItem; property: "scale"; from: 0.8; to: 1.15; duration: Theme.fast * 1.6 }
        NumberAnimation { target: control.contentItem; property: "scale"; to: 1; duration: Theme.fast * 1.6 }
    }
}
