import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import QtQuick.Layouts

Flickable {
    id: page
    readonly property string pageName: "home"
    contentHeight: column.implicitHeight + 88
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: ThinScrollBar {}

    readonly property var recent: Library.historyRevision >= 0 && Library.revision >= 0 ? Library.recentTracks(16) : []
    readonly property var albums: { Library.revision; return Library.albums().slice(0, 16) }
    readonly property var shortcuts: [{ name: "Liked Songs", liked: true }].concat(Library.playlists.slice(0, 7))
    property string pendingList
    Connections {
        target: YouTube
        function onPlaylistLoaded(id, name, tracks) {
            if (id !== page.pendingList) return
            page.pendingList = ""
            Ui.playList(tracks, -1, Ui.listId("youtube", id))
        }
        function onPlaylistFailed(id, error) {
            if (id !== page.pendingList) return
            page.pendingList = ""
            Ui.error("Couldn't play that: " + error)
        }
    }
    readonly property string greeting: {
        const h = new Date().getHours()
        return h < 5 ? "Up late" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening"
    }

    ColumnLayout {
        id: column
        x: 32
        y: 52
        width: page.width - 64
        spacing: 28

        Text {
            text: page.greeting
            color: Theme.ink
            font.family: Theme.font
            font.pixelSize: 30
            font.weight: Font.Bold
            font.letterSpacing: -0.4
        }

        Item {
            id: hero
            readonly property bool live: !!Player.track.source
            readonly property var track: live ? Player.track : page.recent.length ? page.recent[0] : null
            Layout.fillWidth: true
            Layout.preferredHeight: 224
            visible: !!track
            Item {
                anchors.fill: parent
                layer.enabled: true
                layer.effect: MultiEffect {
                    maskEnabled: true
                    maskSource: heroMask
                    maskThresholdMin: 0.5
                    maskSpreadAtMin: 1.0
                }
                Rectangle { anchors.fill: parent; color: Theme.surface3 }
                Image {
                    id: heroArt
                    anchors.fill: parent
                    source: hero.track ? hero.track.art || "" : ""
                    fillMode: Image.PreserveAspectCrop
                    sourceSize: Qt.size(256, 256)
                    visible: false
                }
                MultiEffect {
                    anchors.fill: parent
                    source: heroArt
                    blurEnabled: true
                    blur: 1
                    blurMax: 64
                    saturation: 0.6
                    opacity: Theme.dark ? 0.75 : 0.5
                    visible: heroArt.status === Image.Ready
                }
                Rectangle {
                    anchors.fill: parent
                    gradient: Gradient {
                        orientation: Gradient.Horizontal
                        GradientStop { position: 0; color: Qt.alpha(Theme.surface1, 0.15) }
                        GradientStop { position: 1; color: Qt.alpha(Theme.surface1, 0.8) }
                    }
                }
            }
            Rectangle { id: heroMask; anchors.fill: parent; radius: Theme.radiusLarge + 6; visible: false; layer.enabled: true }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: hero.live ? Ui.go("nowplaying") : Ui.playList(page.recent, 0)
            }
            RowLayout {
                anchors.fill: parent
                anchors.margins: 28
                spacing: 28
                Item {
                    Layout.preferredWidth: 168
                    Layout.preferredHeight: 168
                    RectangularShadow {
                        anchors.fill: parent
                        radius: Theme.radiusLarge
                        blur: 28
                        offset.y: 10
                        color: Qt.rgba(0, 0, 0, Theme.dark ? 0.55 : 0.22)
                    }
                    Cover { anchors.fill: parent; source: hero.track ? hero.track.art || "" : ""; fallback: "disc-3" }
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    Text {
                        text: hero.live ? (Player.paused ? "Paused" : "Now playing") : "Jump back in"
                        color: Theme.primary
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                        font.weight: Font.Bold
                    }
                    Text {
                        Layout.fillWidth: true
                        text: Ui.title(hero.track)
                        elide: Text.ElideRight
                        color: Theme.ink
                        font.family: Theme.font
                        font.pixelSize: 32
                        font.weight: Font.Black
                        font.letterSpacing: -0.5
                    }
                    Text {
                        Layout.fillWidth: true
                        text: [Ui.artist(hero.track), hero.track && hero.track.album ? hero.track.album : ""].filter(s => s).join(" · ")
                        elide: Text.ElideRight
                        color: Theme.inkSecondary
                        font.family: Theme.font
                        font.pixelSize: Theme.textLg
                    }
                    Row {
                        Layout.topMargin: 12
                        spacing: 12
                        PlayButton {
                            diameter: 52
                            playing: hero.live && !Player.paused
                            busy: hero.live && Player.buffering
                            onClicked: hero.live ? Player.togglePause() : Ui.playList(page.recent, 0)
                        }
                        LikeButton { anchors.verticalCenter: parent.verticalCenter; track: hero.track; size: 20 }
                    }
                }
            }
        }

        GridLayout {
            Layout.fillWidth: true
            columns: Math.max(2, Math.min(4, Math.floor(page.width / 280)))
            columnSpacing: 12
            rowSpacing: 12
            Repeater {
                model: page.shortcuts
                Rectangle {
                    id: tile
                    required property var modelData
                    Layout.fillWidth: true
                    Layout.preferredHeight: 60
                    radius: Theme.radiusLarge
                    color: tileArea.containsMouse ? Qt.alpha(Theme.ink, 0.12) : Qt.alpha(Theme.ink, 0.06)
                    clip: true
                    Behavior on color { ColorAnimation { duration: Theme.fast } }
                    RowLayout {
                        anchors.fill: parent
                        spacing: 14
                        Item {
                            Layout.preferredWidth: 60
                            Layout.fillHeight: true
                            Rectangle {
                                anchors.fill: parent
                                visible: !!tile.modelData.liked
                                radius: Theme.radiusLarge
                                gradient: Gradient {
                                    orientation: Gradient.Horizontal
                                    GradientStop { position: 0; color: "#ff7f00" }
                                    GradientStop { position: 1; color: "#ff5500" }
                                }
                                Icon { anchors.centerIn: parent; icon: "heart-fill"; size: 22; color: "white" }
                            }
                            Mosaic { anchors.fill: parent; visible: !tile.modelData.liked; covers: tile.modelData.covers || [] }
                        }
                        Text {
                            Layout.fillWidth: true
                            text: tile.modelData.name
                            elide: Text.ElideRight
                            color: Theme.ink
                            font.family: Theme.font
                            font.pixelSize: Theme.text
                            font.weight: Font.DemiBold
                        }
                    }
                    MouseArea {
                        id: tileArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: tile.modelData.liked ? Ui.go("list", { kind: "liked" }) : Ui.go("list", { kind: "playlist", playlistId: tile.modelData.id })
                    }
                }
            }
        }

        SectionTitle { Layout.fillWidth: true; text: "Recently played"; visible: page.recent.length > 0 }
        CardRow {
            Layout.fillWidth: true
            visible: page.recent.length > 0
            items: page.recent
            onOpened: (item, index) => Ui.playList(page.recent, index)
            onPlayed: (item, index) => Ui.playList(page.recent, index)
        }

        Repeater {
            model: YouTube.loggedIn ? YouTube.home : []
            ColumnLayout {
                id: shelf
                required property var modelData
                readonly property var items: modelData.items.map(i => i.source ? i : Object.assign({ art: i.picture, cardSubtitle: i.subtitle }, i))
                readonly property var songs: items.filter(i => i.source)
                Layout.fillWidth: true
                spacing: 28
                SectionTitle { Layout.fillWidth: true; text: shelf.modelData.title }
                CardRow {
                    Layout.fillWidth: true
                    items: shelf.items
                    onOpened: item => {
                        if (item.source) Ui.playList(shelf.songs, shelf.songs.indexOf(item))
                        else if (item.id === "LM") Ui.go("list", { kind: "liked" })
                        else Ui.go("list", { kind: "youtube", uri: item.id, name: item.name })
                    }
                    onPlayed: item => {
                        if (item.source) return Ui.playList(shelf.songs, shelf.songs.indexOf(item))
                        page.pendingList = item.id
                        YouTube.loadPlaylist(item.id)
                    }
                }
            }
        }

        SectionTitle {
            Layout.fillWidth: true
            text: "Your albums"
            action: "Show all"
            visible: page.albums.length > 0
            onActionClicked: Ui.go("library", { tab: "albums" })
        }
        CardRow {
            Layout.fillWidth: true
            visible: page.albums.length > 0
            items: page.albums
            onOpened: item => Ui.go("list", { kind: "album", album: item.album, artist: item.artist })
            onPlayed: item => Ui.playList(Library.albumTracks(item.album, item.artist), -1, Ui.listId("album", item.album, item.artist))
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 180
            visible: page.recent.length === 0 && page.albums.length === 0
            radius: Theme.radiusLarge + 6
            color: Qt.alpha(Theme.ink, 0.05)
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 20
                spacing: 12
                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                    text: "Start with a search or your music folder"
                    color: Theme.ink
                    font.family: Theme.font
                    font.pixelSize: Theme.textLg
                    font.weight: Font.DemiBold
                }
                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                    text: "YouTube, YT Music and SoundCloud work right away. Spotify connects in Settings."
                    color: Theme.inkMuted
                    font.family: Theme.font
                    font.pixelSize: Theme.textSm
                }
                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: 10
                    BrandButton { text: "Search"; glyph: "search"; onClicked: Ui.go("search") }
                    BrandButton { text: "Add folder"; glyph: "folder"; secondary: true; onClicked: Ui.addFolder() }
                }
            }
        }
    }
}
