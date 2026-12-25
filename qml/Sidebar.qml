import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: side
    implicitWidth: 232

    component NavItem: Rectangle {
        id: item
        property string glyph
        property string label
        property bool selected: false
        property string badge
        property bool playing: false
        signal clicked()
        Layout.fillWidth: true
        Layout.preferredHeight: 38
        radius: Theme.radiusLarge
        color: selected ? Theme.surface3 : area.containsMouse ? Qt.alpha(Theme.surface3, 0.5) : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.fast } }
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 12
            anchors.rightMargin: 12
            spacing: 14
            Icon { icon: item.glyph; size: 18; color: item.selected ? Theme.primary : Theme.inkSecondary }
            Text {
                Layout.fillWidth: true
                text: item.label
                elide: Text.ElideRight
                color: item.selected ? Theme.ink : Theme.inkSecondary
                font.family: Theme.font
                font.pixelSize: Theme.text
                font.weight: item.selected ? Font.DemiBold : Font.Medium
            }
            PlayingBars { visible: item.playing; running: !Player.paused }
            Text {
                visible: item.badge !== "" && !item.playing
                text: item.badge
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textXs
            }
        }
        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: item.clicked()
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 10
        spacing: 2

        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: 64
            Row {
                x: 8
                anchors.verticalCenter: parent.verticalCenter
                spacing: 10
                Image {
                    anchors.verticalCenter: parent.verticalCenter
                    source: "qrc:/qt/qml/Orang/assets/logo.svg"
                    sourceSize: Qt.size(30, 30)
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "OrangPlayer"
                    color: Theme.ink
                    font.family: Theme.font
                    font.pixelSize: Theme.textLg + 1
                    font.weight: Font.Bold
                    font.letterSpacing: -0.2
                }
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: Ui.go("home")
            }
        }

        NavItem { glyph: "house"; label: "Home"; selected: Ui.page === "home"; onClicked: Ui.go("home") }
        NavItem { glyph: "search"; label: "Search"; selected: Ui.page === "search"; onClicked: Ui.go("search") }
        NavItem {
            glyph: "library"; label: "Library"; selected: Ui.page === "library"
            badge: Library.scanning ? "scanning" : ""
            onClicked: Ui.go("library")
        }
        NavItem {
            glyph: "heart"; label: "Liked Songs"
            selected: Ui.page === "list" && Ui.pageProps.kind === "liked"
            playing: Player.origin === Ui.listId("liked")
            onClicked: Ui.go("list", { kind: "liked" })
        }
        NavItem {
            glyph: "download"; label: "Downloads"
            selected: Ui.page === "list" && Ui.pageProps.kind === "downloads"
            playing: Player.origin === Ui.listId("downloads")
            badge: Downloads.active > 0 ? String(Downloads.active) : ""
            onClicked: Ui.go("list", { kind: "downloads" })
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.topMargin: 18
            spacing: 0
            Text {
                Layout.fillWidth: true
                text: "Playlists"
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
                font.weight: Font.DemiBold
            }
            IconButton { glyph: "file-audio"; size: 14; tip: "Import a playlist file"; onClicked: Ui.importPlaylist() }
            IconButton { glyph: "plus"; size: 16; tip: "New playlist"; onClicked: Ui.newPlaylist([]) }
        }

        ListView {
            id: playlists
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            spacing: 2
            function remote(service, list) {
                return list.map(p => {
                    const uri = p.uri || p.id
                    const image = Library.listImage(Ui.listId(service, uri)) || p.picture
                    return Object.assign({}, p, { remote: service, group: service, uri: uri, covers: image ? [image] : [] })
                })
            }
            model: { if (Library.listsRevision < 0) return []; return Library.playlists.concat(remote("spotify", Spotify.playlists), remote("youtube", YouTube.playlists.concat(YouTube.albums))) }
            section.property: "group"
            section.delegate: Text {
                required property string section
                visible: section === "spotify" || section === "youtube"
                height: visible ? 34 : 0
                leftPadding: 12
                verticalAlignment: Text.AlignBottom
                bottomPadding: 8
                text: section === "youtube" ? "From YT Music" : "From Spotify"
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
                font.weight: Font.DemiBold
            }
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ThinScrollBar {}
            delegate: Rectangle {
                id: pl
                required property var modelData
                readonly property bool selected: Ui.page === "list" && (modelData.remote ? Ui.pageProps.uri === modelData.uri : Ui.pageProps.playlistId === modelData.id)
                readonly property bool playing: Player.origin === (modelData.remote ? Ui.listId(modelData.remote, modelData.uri) : Ui.listId("playlist", modelData.id))
                width: ListView.view.width
                height: 52
                radius: Theme.radiusLarge
                color: selected ? Theme.surface3 : plArea.containsMouse ? Qt.alpha(Theme.surface3, 0.5) : "transparent"
                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 6
                    anchors.rightMargin: 8
                    spacing: 10
                    Mosaic { Layout.preferredWidth: 40; Layout.preferredHeight: 40; covers: pl.modelData.covers || []; fallback: "list-music" }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Text {
                            Layout.fillWidth: true
                            text: pl.modelData.name
                            elide: Text.ElideRight
                            color: pl.selected || pl.playing ? Theme.primary : Theme.ink
                            font.family: Theme.font
                            font.pixelSize: Theme.text
                            font.weight: Font.Medium
                        }
                        Text {
                            Layout.fillWidth: true
                            text: pl.modelData.subtitle || (pl.modelData.owner === "spotify" ? "By Spotify · " : "") + Ui.plural(pl.modelData.count, "track", "tracks")
                            elide: Text.ElideRight
                            color: Theme.inkMuted
                            font.family: Theme.font
                            font.pixelSize: Theme.textXs
                        }
                    }
                    PlayingBars { visible: pl.playing; running: !Player.paused }
                    Icon { visible: !!pl.modelData.pinned; icon: "pin"; size: 13; color: Theme.inkMuted }
                }
                MouseArea {
                    id: plArea
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton | Qt.RightButton
                    cursorShape: Qt.PointingHandCursor
                    onClicked: mouse => {
                        if (mouse.button === Qt.RightButton)
                            Ui.playlistMenu(pl.modelData)
                        else if (pl.modelData.remote)
                            Ui.go("list", { kind: pl.modelData.remote, uri: pl.modelData.uri, name: pl.modelData.name })
                        else
                            Ui.go("list", { kind: "playlist", playlistId: pl.modelData.id })
                    }
                }
            }
            Text {
                anchors.centerIn: parent
                width: parent.width - 24
                visible: playlists.count === 0
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: "Playlists can mix Spotify, YouTube, SoundCloud and your own files."
                color: Theme.inkMuted
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
        }

        NavItem {
            Layout.topMargin: 6
            Layout.bottomMargin: 10
            glyph: "settings"; label: "Settings"; selected: Ui.page === "settings"
            onClicked: Ui.go("settings")
        }
    }
}
