import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: page
    readonly property string pageName: "library"
    property string tab: "playlists"
    readonly property int revision: Library.revision + Library.likesRevision + Library.historyRevision + Library.listsRevision
    readonly property var playlists: {
        if (page.revision < 0) return []
        const own = [{ title: "Liked Songs", subtitle: Ui.plural(Library.likedTracks().length, "song", "songs"), fallback: "heart-fill", props: { kind: "liked" } },
                     { title: "Downloads", subtitle: Ui.plural(Library.downloadedTracks().length, "song", "songs"), fallback: "download", props: { kind: "downloads" } }]
        return own.concat(Library.playlists.map(p => ({ title: p.name, subtitle: Ui.plural(p.count, "song", "songs"), art: p.covers[0] || "",
                                                        props: { kind: "playlist", playlistId: p.id } })),
                          Spotify.playlists.map(p => ({ title: p.name, subtitle: "Spotify", art: Library.listImage(Ui.listId("spotify", p.uri)) || p.picture || "",
                                                        props: { kind: "spotify", uri: p.uri, name: p.name } })))
    }
    readonly property var albums: page.revision >= 0 ? Library.albums().map(a => ({
        title: a.album, subtitle: a.artist + (a.year ? " · " + a.year : ""), art: a.art || "", fallback: "disc-3",
        props: { kind: "album", album: a.album, artist: a.artist } })) : []
    readonly property var artists: page.revision >= 0 ? Library.artists().map(a => ({
        title: a.artist, subtitle: Ui.plural(a.count, "song", "songs"), art: a.art || "", fallback: "user", round: true,
        props: { kind: "artist", artist: a.artist } })) : []
    readonly property var sources: JSON.parse(Ui.settings.librarySources)
    readonly property var tracks: page.revision >= 0 ? Library.localTracks(filter.text, true, Ui.settings.librarySort, Ui.settings.libraryReverse, page.sources) : []
    readonly property var sorts: [{ id: "", label: "Artist and album" }, { id: "title", label: "Title" }, { id: "length", label: "Length" },
                                  { id: "plays", label: "Most played" }, { id: "last", label: "Last played" },
                                  { id: "first", label: "First played" }, { id: "added", label: "Recently added" }]
    readonly property var types: [{ id: "local", label: "Your files" }, { id: "ytmusic", label: "YT Music" }, { id: "youtube", label: "YouTube" },
                                  { id: "soundcloud", label: "SoundCloud" }, { id: "spotify", label: "Spotify" },
                                  { id: "downloaded", label: "Downloaded" }, { id: "liked", label: "Liked" }]
    function toggleSource(id) {
        const on = page.sources.indexOf(id) < 0
        Ui.settings.librarySources = JSON.stringify(on ? page.sources.concat([id]) : page.sources.filter(s => s !== id))
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 32
        anchors.topMargin: 52
        anchors.bottomMargin: 0
        spacing: 16

        RowLayout {
            Layout.fillWidth: true
            spacing: 16
            Text {
                text: "Library"
                color: Theme.ink
                font.family: Theme.font
                font.pixelSize: Theme.textTitle
                font.weight: Font.Bold
            }
            Text {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignBottom
                bottomPadding: 6
                text: Library.scanning ? "Scanning your folders" : "Everything you've played, liked or downloaded, and the music in your folders"
                elide: Text.ElideRight
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
            IconButton { glyph: "refresh-cw"; tip: "Rescan folders"; onClicked: Library.rescan() }
            BrandButton { text: "Add folder"; glyph: "folder"; secondary: true; onClicked: Ui.addFolder() }
        }

        RowLayout {
            Layout.fillWidth: true
            TabStrip {
                Layout.fillWidth: true
                current: page.tab
                tabs: [{ id: "playlists", label: "Playlists", count: page.playlists.length },
                       { id: "albums", label: "Albums", count: page.albums.length },
                       { id: "artists", label: "Artists", count: page.artists.length },
                       { id: "tracks", label: "Songs", count: page.tracks.length }]
                onPicked: id => page.tab = id
            }
        }

        RowLayout {
            visible: page.tab === "tracks"
            Layout.fillWidth: true
            Field {
                id: filter
                visible: page.tab === "tracks"
                Layout.fillWidth: true
                Layout.maximumWidth: 360
                implicitHeight: 34
                glyph: "search"
                placeholderText: "Search songs"
                Accessible.name: "Search library songs"
            }
            BrandButton {
                id: sortButton
                secondary: true
                glyph: "arrow-down-up"
                text: (page.sorts.find(s => s.id === Ui.settings.librarySort) || page.sorts[0]).label
                onClicked: sortMenu.popup(sortButton, 0, sortButton.height + 4)
            }
            BrandButton {
                id: typeButton
                secondary: true
                glyph: "funnel"
                text: page.sources.length ? page.types.filter(t => page.sources.indexOf(t.id) >= 0).map(t => t.label).join(", ") : "All types"
                onClicked: typeMenu.popup(typeButton, 0, typeButton.height + 4)
            }
            Item { Layout.fillWidth: true }
            BrandButton {
                visible: page.tab === "tracks" && page.tracks.length > 0
                text: "Play all"
                glyph: "play-fill"
                onClicked: Ui.playList(page.tracks, 0)
            }
        }

        GridView {
            id: grid
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: page.tab !== "tracks"
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ThinScrollBar {}
            readonly property int columns: Math.max(2, Math.floor(width / 196))
            cellWidth: Math.floor(width / columns)
            cellHeight: cellWidth - 16 + 58 + 20
            topMargin: 6
            model: page.tab === "playlists" ? page.playlists : page.tab === "albums" ? page.albums : page.artists
            delegate: Item {
                required property var modelData
                width: grid.cellWidth
                height: grid.cellHeight
                Card {
                    readonly property var p: parent.modelData.props
                    width: parent.width - 16
                    height: width + 58
                    art: parent.modelData.art || ""
                    round: !!parent.modelData.round
                    fallback: parent.modelData.fallback || "list-music"
                    title: parent.modelData.title
                    subtitle: parent.modelData.subtitle
                    onClicked: Ui.go("list", p)
                    onPlay: {
                        switch (p.kind) {
                        case "album": return Ui.playList(Library.albumTracks(p.album, p.artist), -1, Ui.listId("album", p.album, p.artist))
                        case "artist": return Ui.playList(Library.artistTracks(p.artist), -1, Ui.listId("artist", p.artist))
                        case "liked": return Ui.playList(Library.likedTracks(), -1, Ui.listId("liked"))
                        case "downloads": return Ui.playList(Library.downloadedTracks(), -1, Ui.listId("downloads"))
                        case "playlist": return Ui.playList(Library.playlistTracks(p.playlistId), -1, Ui.listId("playlist", p.playlistId))
                        default: return Ui.go("list", p)
                        }
                    }
                }
            }
            Text {
                anchors.centerIn: parent
                width: parent.width - 64
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                visible: grid.count === 0
                text: Library.scanning ? "Scanning" : "Songs you play, like or download show up here, sorted into albums and artists"
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.text
            }
        }

        TrackList {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: page.tab === "tracks"
            tracks: page.tracks
            emptyText: filter.text || page.sources.length ? "No matches" : "Songs you play, like or download show up here"
        }
    }

    OMenu {
        id: sortMenu
        Repeater {
            model: page.sorts
            OMenuItem {
                required property var modelData
                text: modelData.label
                checked: Ui.settings.librarySort === modelData.id
                onTriggered: Ui.settings.librarySort = modelData.id
            }
        }
        OMenuSeparator {}
        OMenuItem {
            text: "Reverse order"
            checked: Ui.settings.libraryReverse
            onTriggered: Ui.settings.libraryReverse = !Ui.settings.libraryReverse
        }
    }

    OMenu {
        id: typeMenu
        OMenuItem {
            text: "All types"
            checked: page.sources.length === 0
            onTriggered: Ui.settings.librarySources = "[]"
        }
        OMenuSeparator {}
        Repeater {
            model: page.types
            OMenuItem {
                required property var modelData
                text: modelData.label
                checked: page.sources.indexOf(modelData.id) >= 0
                onTriggered: page.toggleSource(modelData.id)
            }
        }
    }
}
