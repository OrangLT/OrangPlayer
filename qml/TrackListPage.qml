import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import QtQuick.Layouts

Item {
    id: page
    readonly property string pageName: "list"
    property string kind: "playlist"
    property int playlistId: -1
    property string album
    property string artist
    property var flagged: []
    property string uri
    property string name
    property var remoteTracks: []
    readonly property var service: kind === "spotify" ? Spotify : kind === "youtube" ? YouTube : null
    property bool loading: !!service
    Component.onCompleted: if (service) service.loadPlaylist(uri)
    Connections {
        target: page.service
        enabled: !!page.service
        function onPlaylistLoaded(uri, name, tracks) {
            if (uri !== page.uri) return
            page.remoteTracks = tracks
            if (name) page.name = name
            page.loading = false
        }
        function onPlaylistFailed(uri, error) {
            if (uri !== page.uri) return
            page.loading = false
            Ui.error("Couldn't open that playlist: " + error)
        }
    }

    readonly property string listId: kind === "playlist" ? Ui.listId(kind, playlistId) : kind === "album" ? Ui.listId(kind, album, artist)
                                   : kind === "artist" ? Ui.listId(kind, artist) : page.service ? Ui.listId(kind, uri) : Ui.listId(kind)
    readonly property var info: kind === "playlist" && Library.playlists.length >= 0 ? Library.playlist(playlistId) : ({})
    readonly property var tracks: {
        // the QML compiler drops bare reads, branch on them to keep the dependencies
        if (Library.revision < 0 || Library.likesRevision < 0 || Library.listsRevision < 0 || Library.playlists.length < 0) return []
        switch (kind) {
        case "liked": return Library.likedTracks()
        case "album": return Library.albumTracks(album, artist)
        case "artist": return Library.artistTracks(artist)
        case "spotify":
        case "youtube": return Library.ordered(listId, remoteTracks)
        case "downloads": return Library.downloadedTracks()
        default: return Library.playlistTracks(playlistId)
        }
    }
    readonly property string heading: kind === "liked" ? "Liked Songs" : kind === "album" ? album : kind === "artist" ? artist : service ? name : kind === "downloads" ? "Downloads" : info.name || ""
    readonly property var covers: {
        const image = Library.listsRevision >= 0 && Library.listImage(listId)
        if (image) return [image]
        const c = []
        for (const t of tracks) {
            if (t.art && c.indexOf(t.art) < 0) c.push(t.art)
            if (c.length === 4) break
        }
        return kind === "album" ? c.slice(0, 1) : c
    }
    readonly property bool editable: kind === "playlist" || !!service
    readonly property int offline: tracks.filter(t => t.source === "local" || t.localPath).length
    onTracksChanged: flagged = []
    readonly property real scrolled: list.contentY - list.originY + list.topMargin
    ArtTint { id: tint; source: page.kind === "liked" ? "" : page.covers.length ? page.covers[0] : "" }

    TrackList {
        id: list
        anchors.fill: parent
        leftInset: 24
        rightInset: 16
        topMargin: head.height
        topCover: Math.max(compact.visible ? compact.height : 0, head.height - page.scrolled)
        property real lastTop: 0
        onTopMarginChanged: { contentY -= topMargin - lastTop; lastTop = topMargin }
        tracks: page.tracks
        origin: page.listId
        reorderable: page.editable
        onMoved: (from, to) => {
            if (page.kind === "playlist")
                return Library.movePlaylistItem(page.playlistId, page.tracks[from].position, page.tracks[to].position)
            const keys = page.tracks.map(t => Ui.key(t))
            keys.splice(to, 0, keys.splice(from, 1)[0])
            Library.setOrder(page.listId, keys)
        }
        flagged: page.flagged
        context: page.kind === "playlist" ? { playlistId: page.playlistId } : {}
        emptyText: page.loading ? "Loading" : page.kind === "downloads" ? "Download songs from the ⋯ menu to play them offline" : page.kind === "liked" ? "Tap the heart on any track to save it here" : page.kind === "playlist" ? "" : "Add tracks with the ⋯ menu on any song"
        footer: page.kind === "playlist" ? addMore : null
    }

    // in the list itself so the wheel over it scrolls the list
    ColumnLayout {
        id: head
        parent: list
        width: list.width
        height: implicitHeight
        y: -Math.min(page.scrolled, height)
        spacing: 0

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 300
            gradient: Gradient {
                GradientStop { position: 0; color: Qt.tint(Theme.surface2, Qt.alpha(tint.color, Theme.dark ? 0.45 : 0.3)) }
                GradientStop { position: 1; color: Theme.surface2 }
            }
            RowLayout {
                anchors.fill: parent
                anchors.margins: 32
                anchors.topMargin: 52
                anchors.bottomMargin: 24
                spacing: 24
                Item {
                    Layout.preferredWidth: 220
                    Layout.preferredHeight: 220
                    Layout.alignment: Qt.AlignBottom
                    RectangularShadow {
                        anchors.fill: parent
                        radius: Theme.radiusLarge
                        blur: 36
                        offset.y: 14
                        color: Qt.rgba(0, 0, 0, Theme.dark ? 0.55 : 0.22)
                    }
                    Rectangle {
                        anchors.fill: parent
                        visible: page.kind === "liked"
                        radius: Theme.radiusLarge
                        gradient: Gradient {
                            orientation: Gradient.Horizontal
                            GradientStop { position: 0; color: "#ff7f00" }
                            GradientStop { position: 1; color: "#ff5500" }
                        }
                        Icon { anchors.centerIn: parent; icon: "heart-fill"; size: 72; color: "white" }
                    }
                    Mosaic {
                        anchors.fill: parent
                        visible: page.kind !== "liked"
                        covers: page.covers
                        fallback: page.kind === "artist" ? "user" : page.kind === "album" ? "disc-3" : page.kind === "downloads" ? "download" : "list-music"
                    }
                    Rectangle {
                        anchors.fill: parent
                        visible: page.editable && coverArea.containsMouse
                        radius: Theme.radiusLarge
                        color: Qt.rgba(0, 0, 0, 0.5)
                        Column {
                            anchors.centerIn: parent
                            spacing: 6
                            Icon { anchors.horizontalCenter: parent.horizontalCenter; icon: "image"; size: 36; color: "white" }
                            Text { text: "Choose image"; color: "white"; font.family: Theme.font; font.pixelSize: Theme.text; font.weight: Font.DemiBold }
                        }
                    }
                    MouseArea {
                        id: coverArea
                        anchors.fill: parent
                        enabled: page.editable
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: Ui.pickListImage(page.listId)
                    }
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignBottom
                    spacing: 8
                    Text {
                        text: ({ playlist: "PLAYLIST", liked: "PLAYLIST", album: "ALBUM", artist: "ARTIST", spotify: "SPOTIFY PLAYLIST", youtube: page.uri.startsWith("MPREb") ? "ALBUM" : "YT MUSIC PLAYLIST", downloads: "ON THIS COMPUTER" })[page.kind]
                        color: Theme.ink
                        opacity: 0.8
                        font.family: Theme.font
                        font.pixelSize: Theme.textXs
                        font.weight: Font.Bold
                        font.letterSpacing: 1
                    }
                    Text {
                        Layout.fillWidth: true
                        text: page.heading
                        elide: Text.ElideRight
                        color: Theme.ink
                        font.family: Theme.font
                        font.pixelSize: 56
                        fontSizeMode: Text.HorizontalFit
                        minimumPixelSize: 28
                        font.weight: Font.Black
                        font.letterSpacing: -1
                    }
                    Text {
                        text: [page.kind === "album" ? page.artist : "",
                               Ui.plural(page.tracks.length, "track", "tracks"),
                               Ui.prettyDuration(Ui.duration(page.tracks)),
                               page.offline ? page.offline + " offline" : ""].filter(s => s).join(" · ")
                        color: Theme.inkSecondary
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 32
            Layout.rightMargin: 32
            Layout.topMargin: 4
            Layout.bottomMargin: 12
            spacing: 10
            PlayButton {
                readonly property bool here: Player.origin === page.listId && Player.index >= 0
                diameter: 56
                enabled: page.tracks.length > 0
                playing: here && !Player.paused
                onClicked: here ? Player.togglePause() : Ui.playList(page.tracks, -1, page.listId)
            }
            IconButton {
                glyph: "shuffle"
                active: Ui.shuffled(page.listId)
                tip: "Shuffle"
                enabled: page.tracks.length > 0
                onClicked: {
                    const on = !active
                    Ui.setShuffled(page.listId, on)
                    if (Player.origin === page.listId)
                        Player.shuffle = on
                }
            }
            IconButton { glyph: "list-plus"; tip: "Add all to queue"; enabled: page.tracks.length > 0; onClicked: { for (const t of page.tracks) Player.enqueue(t); Ui.info("Added " + page.tracks.length + " to the queue") } }
            IconButton { glyph: "plus"; tip: "Add all to a playlist"; enabled: page.tracks.length > 0; onClicked: Ui.pickPlaylist(page.tracks) }
            IconButton {
                visible: page.kind !== "downloads" && page.tracks.some(t => Downloads.canDownload(t))
                glyph: "download"
                tip: page.kind === "spotify" ? "Download all (YouTube matches)" : "Download all"
                onClicked: {
                    const todo = page.tracks.filter(t => Downloads.canDownload(t) && !t.localPath)
                    Downloads.addAll(todo)
                    Ui.info(todo.length ? "Downloading " + Ui.plural(todo.length, "track", "tracks") : "Everything here is already downloaded")
                }
            }
            IconButton {
                readonly property string from: page.kind === "youtube" ? "YT Music" : "Spotify"
                visible: !!page.service
                glyph: "refresh-cw"
                tip: "Reload from " + from
                onClicked: {
                    const reload = () => { Library.setOrder(page.listId, []); page.loading = true; page.kind === "spotify" ? Spotify.loadPlaylist(page.uri, true) : YouTube.loadPlaylist(page.uri) }
                    if (Library.hasOrder(page.listId))
                        Ui.confirm("Reload from " + from + "?", "You changed the song order here. Reloading brings back the order from " + from + ", and your own order is lost.", "Reload", reload)
                    else
                        reload()
                }
            }
            IconButton {
                id: moreButton
                visible: page.editable
                glyph: "ellipsis"
                tip: "More"
                onClicked: Ui.playlistMenu(page.service ? { remote: page.kind, uri: page.uri, name: page.name }
                                         : Object.assign({}, page.info, { findDuplicates: () => {
                                               page.flagged = Library.duplicates(page.playlistId)
                                               Ui.info(page.flagged.length ? Ui.plural(page.flagged.length, "duplicate", "duplicates") + " marked" : "No duplicates")
                                           } }))
            }
            Item { Layout.fillWidth: true }
            BrandButton {
                visible: page.flagged.length > 0
                secondary: true
                text: "Remove " + Ui.plural(page.flagged.length, "duplicate", "duplicates")
                onClicked: {
                    const positions = page.flagged.slice().sort((a, b) => b - a)
                    for (const p of positions) Library.removeFromPlaylist(page.playlistId, p)
                    page.flagged = []
                }
            }
        }

        ListView {
            id: queue
            Layout.fillWidth: true
            Layout.leftMargin: 32
            Layout.rightMargin: 32
            Layout.preferredHeight: Math.min(contentHeight, 220)
            visible: page.kind === "downloads" && count > 0
            clip: true
            spacing: 4
            readonly property var items: page.kind === "downloads" ? Downloads.items : []
            onItemsChanged: { const y = contentY; model = items; contentY = y; returnToBounds() }
            header: RowLayout {
                width: queue.width
                height: 32
                Text { Layout.fillWidth: true; text: "Download activity"; color: Theme.inkSecondary; font.family: Theme.font; font.pixelSize: Theme.textSm; font.weight: Font.DemiBold }
                Text {
                    text: "Clear finished"
                    color: Theme.primary
                    font.family: Theme.font
                    font.pixelSize: Theme.textSm
                    MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Downloads.clearFinished() }
                }
            }
            delegate: RowLayout {
                id: dl
                required property var modelData
                width: queue.width
                height: 44
                spacing: 12
                Cover { Layout.preferredWidth: 32; Layout.preferredHeight: 32; source: dl.modelData.art || ""; fallback: "music" }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 4
                    Text {
                        Layout.fillWidth: true
                        text: (dl.modelData.title || "") + (dl.modelData.artist ? " · " + dl.modelData.artist : "")
                        elide: Text.ElideRight
                        color: Theme.ink
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 4
                        radius: 2
                        color: Theme.surface4
                        visible: dl.modelData.state !== "failed"
                        Rectangle {
                            width: parent.width * (dl.modelData.state === "done" ? 1 : dl.modelData.progress)
                            height: parent.height
                            radius: 2
                            color: dl.modelData.state === "done" ? Theme.success : Theme.primary
                            Behavior on width { NumberAnimation { duration: Theme.normal } }
                        }
                    }
                    Text {
                        Layout.fillWidth: true
                        visible: dl.modelData.state === "failed"
                        text: dl.modelData.error || "Failed"
                        elide: Text.ElideRight
                        color: Theme.danger
                        font.family: Theme.font
                        font.pixelSize: Theme.textXs
                    }
                }
                Text {
                    Layout.preferredWidth: 72
                    horizontalAlignment: Text.AlignRight
                    text: ({ queued: "Waiting", downloading: Math.round(dl.modelData.progress * 100) + "%", done: "Done", failed: "Failed" })[dl.modelData.state] || ""
                    color: Theme.inkMuted
                    font.family: Theme.font
                    font.pixelSize: Theme.textXs
                }
                IconButton {
                    glyph: dl.modelData.state === "failed" ? "refresh-cw" : "x"
                    size: 14
                    tip: dl.modelData.state === "failed" ? "Try again" : dl.modelData.state === "done" ? "Dismiss" : "Cancel"
                    onClicked: dl.modelData.state === "failed" ? Downloads.add(dl.modelData.track, dl.modelData.video) : Downloads.cancel(dl.modelData.key)
                }
            }
        }
    }

    Rectangle {
        id: compact
        parent: list
        width: list.width
        height: 64
        opacity: Math.max(0, Math.min(1, (page.scrolled - (head.height - height - 40)) / 40))
        visible: opacity > 0
        color: Qt.tint(Theme.surface2, Qt.alpha(tint.color, Theme.dark ? 0.35 : 0.22))
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 48
            anchors.rightMargin: 32
            spacing: 14
            PlayButton {
                readonly property bool here: Player.origin === page.listId && Player.index >= 0
                diameter: 40
                enabled: page.tracks.length > 0
                playing: here && !Player.paused
                onClicked: here ? Player.togglePause() : Ui.playList(page.tracks, -1, page.listId)
            }
            Text {
                Layout.fillWidth: true
                text: page.heading
                elide: Text.ElideRight
                color: Theme.ink
                font.family: Theme.font
                font.pixelSize: Theme.textLg + 4
                font.weight: Font.Bold
            }
        }
        MouseArea { anchors.fill: parent; z: -1 }
    }

    Component {
        id: addMore
        ColumnLayout {
            id: more
            readonly property string query: field.text.trim().replace(/\s+/g, " ")
            // Search is shared with the search page, only show our own query
            readonly property bool mine: query !== "" && Search.query === query
            readonly property var found: mine ? ["local", "ytmusic", "spotify", "soundcloud"].reduce((all, s) => all.concat(Search.results[s] || []), []).slice(0, 15) : []
            readonly property var have: page.tracks.map(t => Ui.key(t))
            function run() { if (query) Search.run(query, ["local", "ytmusic", "spotify", "soundcloud"]) }
            x: ListView.view ? ListView.view.leftInset : 0
            width: ListView.view ? ListView.view.width - ListView.view.leftInset - ListView.view.rightInset - 12 : 0
            spacing: 8

            Text {
                Layout.topMargin: 28
                Layout.leftMargin: 8
                text: "Add more songs"
                color: Theme.ink
                font.family: Theme.font
                font.pixelSize: Theme.textLg
                font.weight: Font.Bold
            }
            Field {
                id: field
                Layout.fillWidth: true
                Layout.maximumWidth: 480
                Layout.leftMargin: 8
                glyph: "search"
                placeholderText: "Search for songs"
                onTextEdited: debounce.restart()
                onAccepted: { debounce.stop(); more.run() }
            }
            Timer { id: debounce; interval: 450; onTriggered: more.run() }
            Text {
                Layout.leftMargin: 8
                visible: more.mine && more.found.length === 0
                text: Search.pending.length ? "Searching" : "Nothing found"
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
            Repeater {
                model: more.found
                delegate: SongRow {
                    added: more.have.indexOf(Ui.key(modelData)) >= 0
                    onAdd: Library.addToPlaylist(page.playlistId, [modelData])
                }
            }

            property var suggested: []
            function suggest() { Spotify.suggest(page.tracks, [], "list:" + page.listId) }
            Component.onCompleted: suggest()
            Connections {
                target: Spotify
                function onSuggested(tag, tracks) { if (tag === "list:" + page.listId) more.suggested = tracks }
            }
            RowLayout {
                Layout.topMargin: 28
                Layout.leftMargin: 8
                visible: more.suggested.length > 0
                Text {
                    text: "Recommended"
                    color: Theme.ink
                    font.family: Theme.font
                    font.pixelSize: Theme.textLg
                    font.weight: Font.Bold
                }
                IconButton { glyph: "refresh-cw"; size: 15; tip: "More like this"; onClicked: more.suggest() }
            }
            Repeater {
                model: more.suggested
                delegate: SongRow {
                    added: more.have.indexOf(Ui.key(modelData)) >= 0
                    onAdd: Library.addToPlaylist(page.playlistId, [modelData])
                }
            }
            Item { Layout.preferredHeight: 24 }
        }
    }
}
