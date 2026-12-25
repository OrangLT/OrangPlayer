import QtCore
import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Effects
import QtQuick.Layouts
import QtQuick.Templates as T

ApplicationWindow {
    id: win
    width: 1360
    height: 860
    minimumWidth: skinned ? (skin.minWidth || 200) : 980
    minimumHeight: skinned ? (skin.minHeight || 80) : 600
    visible: true
    title: Player.track.source ? Ui.title(Player.track) + " · OrangPlayer" : "OrangPlayer"
    color: skinned && skin.transparent ? "transparent" : Theme.surface0
    flags: skinned && skin.frameless ? Qt.Window | Qt.FramelessWindowHint | (skin.onTop ? Qt.WindowStaysOnTopHint : 0) : Qt.Window

    readonly property var skin: { Skins.skins; return Skins.skin(Ui.settings.skin) }
    readonly property bool skinned: skin.id !== "default"
    // all .wmz skins load WmpSkin.qml, so the loader source alone doesnt change
    readonly property string skinId: skin.id
    onSkinIdChanged: if (skinLoader.active) { skinLoader.active = false; skinLoader.active = Qt.binding(() => win.skinned) }
    property size normalSize: Qt.size(1360, 860)
    function applySkin(id) {
        const s = Skins.skin(id)
        if (!Skins.trusted(s.id))
            return trustDialog.ask(s)
        if (!skinned)
            normalSize = Qt.size(width, height)
        // kwin keeps the old frame or shows black on reshow, a new window doesnt
        const fresh = !!s.frameless !== !!skin.frameless || !!s.onTop !== !!skin.onTop || !!s.transparent !== !!skin.transparent
        Ui.settings.skin = s.id
        if (s.id === "default") {
            width = normalSize.width
            height = normalSize.height
        } else if (s.width && s.height) {
            width = s.width
            height = s.height
        }
        if (fresh)
            Skins.remakeWindow(win)
    }
    Component.onCompleted: {
        navigate("home", {})
        Ui.window = win
        if (!Skins.trusted(Ui.settings.skin))
            Ui.settings.skin = "default"
        else if (skinned && skin.width && skin.height) {
            width = skin.width
            height = skin.height
        }
        if (!Ui.settings.onboarded && !skinned)
            Qt.callLater(onboarding.open)
    }
    font.family: Theme.font
    font.pixelSize: Theme.text

    palette.window: Theme.surface2
    palette.windowText: Theme.ink
    palette.base: Theme.surface3
    palette.alternateBase: Theme.surface2
    palette.text: Theme.ink
    palette.button: Theme.surface3
    palette.buttonText: Theme.ink
    palette.highlight: Theme.primary
    palette.highlightedText: Theme.inkOnPrimary
    palette.toolTipBase: Theme.surface4
    palette.toolTipText: Theme.ink
    palette.placeholderText: Theme.inkMuted
    palette.mid: Theme.border
    palette.dark: Theme.surface0
    palette.light: Theme.surface4

    property var history: []
    readonly property var pages: ({ home: homePage, search: searchPage, library: libraryPage, list: listPage,
                                    nowplaying: nowPlayingPage, settings: settingsPage })
    function navigate(name, props) {
        if (name === "back") {
            if (stack.depth > 1) {
                stack.pop()
                history.pop()
                syncPage()
            }
            return
        }
        if (!pages[name])
            return
        const top = history[history.length - 1]
        if (top && top.name === name && JSON.stringify(top.props) === JSON.stringify(props) && !props.query) {
            syncPage()
            return
        }
        if (stack.depth >= 12) {
            stack.replace(null, pages[name], props)
            history = [{ name: name, props: props }]
        } else {
            stack.push(pages[name], props)
            history.push({ name: name, props: props })
        }
        syncPage()
    }
    function syncPage() {
        const top = history[history.length - 1] || { name: "home", props: {} }
        if (stack.currentItem)
            // a hidden search field would keep eating space and arrows
            stack.currentItem.forceActiveFocus()
        Ui.pageProps = top.props
        Ui.page = top.name
    }
    function openSearch() {
        win.navigate("search", {})
        if (stack.currentItem && stack.currentItem.focusSearch)
            stack.currentItem.focusSearch()
    }
    function typing() {
        const f = win.activeFocusItem
        return !!f && (f instanceof TextInput || f instanceof TextEdit)
    }
    readonly property bool modalOpen: onboarding.visible || nameDialog.visible || picker.visible
                                      || tagEditor.visible || confirmDialog.visible || trustDialog.visible
    readonly property bool playbackKeysEnabled: !modalOpen && !typing()
                                               && !(activeFocusItem instanceof T.Control)
    function addTracks(tracks, play) {
        if (!tracks.length)
            return
        if (play || Player.idle) {
            Player.playTracks(tracks, 0)
        } else {
            for (const t of tracks) Player.enqueue(t)
            Ui.info("Added " + Ui.plural(tracks.length, "track", "tracks") + " to the queue")
        }
    }

    Connections {
        target: Ui
        function onNavigate(name, props) { win.navigate(name, props) }
        function onBack() { win.navigate("back", {}) }
        function onToast(text, kind) { toasts.append({ text: text, kind: kind }) }
        function onTrackMenu(track, context) { trackMenu.show(track, context) }
        function onPickPlaylist(tracks) { picker.open(tracks) }
        function onNewPlaylist(tracks) { nameDialog.pending = tracks; nameDialog.mode = "create"; nameDialog.ask("New playlist", "Create", "") }
        function onPlaylistMenu(playlist) { playlistMenu.show(playlist) }
        function onPickListImage(list) { imageDialog.list = list; imageDialog.open() }
        function onConfirm(title, text, action, accepted) { confirmDialog.ask(title, text, action, accepted) }
        function onOpenFiles() { openDialog.open() }
        function onAddFolder() { folderDialog.open() }
        function onImportPlaylist() { importDialog.open() }
        function onSkinRequested(id) { win.applySkin(id) }
        function onImportLink(url) {
            const m = url.match(/(?:open\.spotify\.com\/(?:intl-\w+\/)?playlist\/|spotify:playlist:)(\w+)/)
            // signed in, youtube lists come through the api so private ones work
            const yt = url.match(/youtube\.com\/playlist\?list=([\w-]+)/)
            if (m) {
                if (!Spotify.loggedIn)
                    return Ui.error("Log in to Spotify in Settings to import Spotify playlists")
                win.remoteImports.push("spotify:playlist:" + m[1])
                Spotify.loadPlaylist("spotify:playlist:" + m[1])
            } else if (yt && YouTube.loggedIn) {
                win.remoteImports.push(yt[1])
                YouTube.loadPlaylist(yt[1])
            } else {
                Search.resolveLink(url)
            }
            Ui.info("Importing, this can take a moment")
        }
        function onKaraokeChanged() {
            if (Ui.karaoke) {
                win.wasFullScreen = win.visibility === Window.FullScreen
                win.showFullScreen()
            } else if (!win.wasFullScreen) {
                win.showNormal()
            }
        }
    }
    property bool wasFullScreen: false

    Connections {
        target: Search
        function onLinkResolved(url, title, tracks) {
            const id = Library.createPlaylist(title || "Imported", tracks)
            const image = Library.listImage(url)
            if (image)
                Library.setListImage(Ui.listId("playlist", id), image)
            Ui.info("Imported " + Ui.plural(tracks.length, "track", "tracks"))
            Ui.go("list", { kind: "playlist", playlistId: id })
        }
        function onLinkFailed(url, error) { Ui.error("Couldn't import that link" + (error ? ": " + error : "")) }
    }
    property var remoteImports: []
    function remoteLoaded(service, uri, name, tracks) {
        const i = win.remoteImports.indexOf(uri)
        if (i < 0) return
        win.remoteImports.splice(i, 1)
        Search.linkResolved(Ui.listId(service, uri), name, Library.ordered(Ui.listId(service, uri), tracks))
    }
    function remoteFailed(uri, error) {
        const i = win.remoteImports.indexOf(uri)
        if (i < 0) return
        win.remoteImports.splice(i, 1)
        Search.linkFailed(uri, error)
    }
    Connections {
        target: Spotify
        function onPlaylistLoaded(uri, name, tracks) { win.remoteLoaded("spotify", uri, name, tracks) }
        function onPlaylistFailed(uri, error) { win.remoteFailed(uri, error) }
    }
    Connections {
        target: YouTube
        function onPlaylistLoaded(id, name, tracks) { win.remoteLoaded("youtube", id, name, tracks) }
        function onPlaylistFailed(id, error) { win.remoteFailed(id, error) }
    }

    ArtTint { id: nowTint; source: Player.track.art || "" }
    Binding { target: Theme; property: "art"; value: nowTint.color }
    Binding { target: Ui; property: "fullScreen"; value: win.visibility === Window.FullScreen }

    readonly property bool videoFull: Ui.fullScreen && Ui.nowPlaying && Player.hasVideo && !Player.audioOnly && !skinned && !Ui.karaoke
    onVideoFullChanged: {
        Ui.controlsHidden = false
        videoFull ? idleTimer.restart() : idleTimer.stop()
    }
    Timer { id: idleTimer; interval: 3000; onTriggered: transport.held ? restart() : Ui.controlsHidden = true }
    HoverHandler {
        id: windowHover
        property real lastX: -1
        property real lastY: -1
        onPointChanged: {
            const p = point.position
            // qt sends a fake hover when controls slide under a still mouse
            if (!win.videoFull || (p.x === lastX && p.y === lastY))
                return
            lastX = p.x
            lastY = p.y
            Ui.controlsHidden = false
            idleTimer.restart()
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.bottomMargin: win.videoFull ? 0 : transport.height
        spacing: 0
        visible: !win.skinned
        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0
            Sidebar {
                Layout.fillHeight: true
                Layout.preferredWidth: Ui.nowPlaying ? 0 : implicitWidth
                visible: Layout.preferredWidth > 0
                clip: true
                Behavior on Layout.preferredWidth { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
            }
            Rectangle {
                id: content
                Layout.fillWidth: true
                Layout.fillHeight: true
                color: Theme.surface2
                clip: true
                Rectangle {
                    width: parent.width
                    height: 380
                    gradient: Gradient {
                        GradientStop { position: 0; color: Qt.alpha(Theme.art, (Theme.dark ? 0.20 : 0.14) * (nowTint.found ? 1 : 0.4)) }
                        GradientStop { position: 1; color: "transparent" }
                    }
                }
                StackView {
                    id: stack
                    anchors.fill: parent
                    pushEnter: Transition {
                        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.normal }
                        NumberAnimation { property: "y"; from: 8; to: 0; duration: Theme.normal; easing.type: Easing.OutCubic }
                    }
                    pushExit: Transition { NumberAnimation { property: "opacity"; to: 0; duration: Theme.fast } }
                    popEnter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.normal } }
                    popExit: Transition { NumberAnimation { property: "opacity"; to: 0; duration: Theme.fast } }
                    replaceEnter: pushEnter
                    replaceExit: pushExit
                }
                IconButton {
                    id: backButton
                    anchors.left: parent.left
                    anchors.top: parent.top
                    anchors.margins: 6
                    visible: stack.depth > 1 && Ui.page !== "nowplaying"
                    glyph: "chevron-left"
                    tip: "Back (Alt+Left)"
                    onClicked: win.navigate("back", {})
                }
                // a MouseArea here would cover every cursor in the pages
                TapHandler {
                    acceptedButtons: Qt.BackButton
                    onTapped: win.navigate("back", {})
                }

                RectangularShadow {
                    anchors.fill: queuePanel
                    visible: queuePanel.visible
                    blur: 32
                    color: Qt.rgba(0, 0, 0, Theme.dark ? 0.5 : 0.18)
                }
                Rectangle {
                    id: queuePanel
                    // animate how far its open, not x, so resizing never slides it in
                    property real open: Ui.queueOpen ? 1 : 0
                    width: 380
                    height: parent.height
                    x: parent.width - width * open
                    visible: open > 0 && !Ui.nowPlaying
                    color: Theme.surface1
                    Behavior on open { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
                    MouseArea { anchors.fill: parent }
                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 0
                        RowLayout {
                            Layout.fillWidth: true
                            Layout.leftMargin: 20
                            Layout.rightMargin: 8
                            Layout.preferredHeight: 56
                            Text {
                                Layout.fillWidth: true
                                text: "Up next"
                                color: Theme.ink
                                font.family: Theme.font
                                font.pixelSize: Theme.textLg + 1
                                font.weight: Font.Bold
                            }
                            IconButton { glyph: "x"; size: 16; tip: "Close"; onClicked: Ui.queueOpen = false }
                        }
                        QueueView { Layout.fillWidth: true; Layout.fillHeight: true }
                    }
                }
            }
        }
    }
    TransportBar {
        id: transport
        anchors.bottom: parent.bottom
        width: parent.width
        visible: !win.skinned
        transform: Translate {
            y: Ui.controlsHidden ? transport.height : 0
            Behavior on y { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
        }
    }

    Loader {
        anchors.fill: parent
        anchors.bottomMargin: transport.height
        active: Theme.snowing && !win.skinned && !win.videoFull && !Ui.controlsHidden
        sourceComponent: Snow {
            amount: Theme.settings.heavySnow ? 2.5 : 1
            calm: Theme.settings.reduceMotion
            cursor: windowHover.hovered ? windowHover.point.position : Qt.point(-1e6, -1e6)
        }
    }

    Loader {
        id: skinLoader
        anchors.fill: parent
        active: win.skinned
        source: win.skinned ? win.skin.source : ""
        onStatusChanged: {
            if (status === Loader.Error) {
                Ui.error("That skin has an error, back to the default look")
                Ui.settings.skin = "default"
            }
        }
    }

    Item { id: parking; width: 2; height: 2; opacity: 0 }
    VideoItem {
        readonly property var page: stack.currentItem
        readonly property Item slot: Ui.karaoke ? null
                                   : win.skinned ? (skinLoader.item && skinLoader.item.videoSlot ? skinLoader.item.videoSlot : null)
                                   : page && page.pageName === "nowplaying" && page.video ? page.videoSlot
                                   : transport.video ? transport.videoSlot : null
        parent: slot || parking
        anchors.fill: parent
        MouseArea {
            anchors.fill: parent
            enabled: parent.slot !== null && !win.skinned
            cursorShape: Ui.controlsHidden ? Qt.BlankCursor : Ui.nowPlaying ? Qt.ArrowCursor : Qt.PointingHandCursor
            onDoubleClicked: {
                if (!Ui.nowPlaying)
                    return
                Player.togglePause()
                Ui.toggleFullScreen()
            }
            onClicked: Ui.nowPlaying ? Player.togglePause() : Ui.go("nowplaying")
        }
    }

    Loader {
        anchors.fill: parent
        active: Ui.karaoke
        sourceComponent: KaraokeView {}
        onLoaded: item.forceActiveFocus()
    }

    ListModel { id: toasts }
    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: win.skinned ? 12 : transport.height + 16
        spacing: 8
        z: 10
        Repeater {
            model: toasts
            Rectangle {
                id: toast
                required property string text
                required property string kind
                required property int index
                width: Math.min(560, label.implicitWidth + 44)
                height: Math.max(40, label.implicitHeight + 20)
                radius: Theme.radiusLarge
                color: Theme.surface4
                border.width: 1
                border.color: Theme.borderStrong
                opacity: 0
                Component.onCompleted: opacity = 1
                Behavior on opacity { NumberAnimation { duration: Theme.normal } }
                Rectangle {
                    x: 8
                    anchors.verticalCenter: parent.verticalCenter
                    width: 3
                    height: parent.height - 18
                    radius: 2
                    color: toast.kind === "error" ? "#f25c5c" : toast.kind === "success" ? "#3bc652" : "#74c0fc"
                }
                Text {
                    id: label
                    x: 22
                    width: Math.min(implicitWidth, 516)
                    anchors.verticalCenter: parent.verticalCenter
                    text: toast.text
                    wrapMode: Text.WordWrap
                    color: Theme.ink
                    font.family: Theme.font
                    font.pixelSize: Theme.textSm
                }
                Timer { running: true; interval: toast.kind === "error" ? 6000 : 3500; onTriggered: toasts.remove(toast.index) }
            }
        }
    }

    OMenu {
        id: trackMenu
        property var track: ({})
        property var context: ({})
        readonly property bool local: track.source === "local"
        readonly property bool liked: Library.likesRevision >= 0 && Library.isLiked(Ui.key(track))
        property string download: ""
        function show(t, c) {
            track = t || {}
            context = c || {}
            download = Downloads.state(Ui.key(track))
            popup()
        }
        OMenuItem { text: "Play now"; glyph: "play"; onTriggered: Player.playTracks([trackMenu.track], 0) }
        OMenuItem { text: "Play next"; glyph: "list-plus"; onTriggered: Player.playNext(trackMenu.track) }
        OMenuItem { text: "Add to queue"; glyph: "list-music"; onTriggered: Player.enqueue(trackMenu.track) }
        OMenuSeparator {}
        OMenuItem { text: "Add to playlist"; glyph: "plus"; onTriggered: Ui.pickPlaylist([trackMenu.track]) }
        OMenuItem {
            text: trackMenu.liked ? "Remove from Liked Songs" : "Save to Liked Songs"
            glyph: trackMenu.liked ? "heart-fill" : "heart"
            onTriggered: Library.setLiked(trackMenu.track, !trackMenu.liked)
        }
        OMenuItem {
            visible: trackMenu.download === "" && Downloads.canDownload(trackMenu.track)
            text: trackMenu.track.source === "spotify" ? "Download the YouTube match" : "Download"
            glyph: "download"
            onTriggered: Downloads.add(trackMenu.track)
        }
        OMenuItem {
            visible: trackMenu.download === "" && trackMenu.track.source === "youtube"
            text: "Download with video"
            glyph: "video"
            onTriggered: Downloads.add(trackMenu.track, true)
        }
        OMenuItem {
            visible: trackMenu.download === "done"
            text: "Remove download"
            glyph: "cloud-off"
            onTriggered: Downloads.removeCopy(trackMenu.track)
        }
        OMenuItem {
            visible: trackMenu.local || trackMenu.download === "done"
            text: "Edit tags"
            glyph: "sliders-horizontal"
            onTriggered: tagEditor.edit(trackMenu.local ? trackMenu.track : Object.assign({}, trackMenu.track, Library.track(Ui.key(trackMenu.track))))
        }
        OMenuItem {
            visible: trackMenu.context.playlistId !== undefined
            text: "Remove from this playlist"
            glyph: "trash-2"
            danger: true
            onTriggered: Library.removeFromPlaylist(trackMenu.context.playlistId, trackMenu.context.position)
        }
        OMenuItem {
            visible: trackMenu.context.queueIndex !== undefined
            text: "Remove from queue"
            glyph: "x"
            onTriggered: Player.removeAt(trackMenu.context.queueIndex)
        }
        OMenuSeparator {}
        OMenuItem {
            visible: !!trackMenu.track.artist
            text: "Search for " + (trackMenu.track.artist || "")
            glyph: "search"
            onTriggered: Ui.go("search", { query: trackMenu.track.artist })
        }
        OMenuItem {
            visible: trackMenu.local || trackMenu.download === "done"
            text: "Show in folder"
            glyph: "folder"
            onTriggered: {
                const path = trackMenu.local ? trackMenu.track.path : Library.localCopy(Ui.key(trackMenu.track))
                Qt.openUrlExternally(Ui.fileUrl((path || "").replace(/\/[^\/]*$/, "")))
            }
        }
        OMenuItem {
            visible: !trackMenu.local && Ui.webUrl(trackMenu.track) !== ""
            text: "Open in browser"
            glyph: "external-link"
            onTriggered: Qt.openUrlExternally(Ui.webUrl(trackMenu.track))
        }
        OMenuItem {
            visible: !trackMenu.local && Ui.webUrl(trackMenu.track) !== ""
            text: "Copy link"
            glyph: "link"
            onTriggered: { Player.copyText(Ui.webUrl(trackMenu.track)); Ui.info("Link copied") }
        }
    }

    OMenu {
        id: playlistMenu
        property var playlist: ({})
        readonly property string remote: playlist.remote || ""
        readonly property string list: remote ? Ui.listId(remote, playlist.uri) : Ui.listId("playlist", playlist.id)
        function show(p) {
            playlist = p || {}
            popup()
        }
        OMenuItem { visible: !playlistMenu.remote; text: "Play"; glyph: "play"; onTriggered: Ui.playList(Library.playlistTracks(playlistMenu.playlist.id), -1, playlistMenu.list) }
        OMenuItem { visible: !!playlistMenu.remote; text: "Import to OrangPlayer"; glyph: "list-plus"
                    onTriggered: Ui.importLink(playlistMenu.remote === "youtube" ? "https://www.youtube.com/playlist?list=" + playlistMenu.playlist.uri : playlistMenu.playlist.uri) }
        OMenuItem { text: "Choose image"; glyph: "image"; onTriggered: Ui.pickListImage(playlistMenu.list) }
        OMenuItem {
            visible: Library.listsRevision >= 0 && Library.listImage(playlistMenu.list) !== ""
            text: "Remove image"
            glyph: "x"
            onTriggered: Library.setListImage(playlistMenu.list, "")
        }
        OMenuItem {
            visible: !playlistMenu.remote
            text: "Rename"
            glyph: "sliders-horizontal"
            onTriggered: { nameDialog.mode = "rename"; nameDialog.target = playlistMenu.playlist.id; nameDialog.ask("Rename playlist", "Save", playlistMenu.playlist.name) }
        }
        OMenuItem {
            visible: !playlistMenu.remote
            text: playlistMenu.playlist.pinned ? "Unpin" : "Pin to top"
            glyph: "pin"
            onTriggered: Library.setPinned(playlistMenu.playlist.id, !playlistMenu.playlist.pinned)
        }
        OMenuItem { visible: !!playlistMenu.playlist.findDuplicates; text: "Find duplicates"; glyph: "circle-alert"; onTriggered: playlistMenu.playlist.findDuplicates() }
        OMenuSeparator { visible: !playlistMenu.remote }
        OMenuItem { visible: !playlistMenu.remote; text: "Export as M3U8"; glyph: "download"; onTriggered: exportDialog.start(playlistMenu.playlist, "m3u8") }
        OMenuItem { visible: !playlistMenu.remote; text: "Export as JSON"; glyph: "download"; onTriggered: exportDialog.start(playlistMenu.playlist, "json") }
        OMenuSeparator { visible: playlistMenu.remote !== "youtube" }
        OMenuItem {
            visible: playlistMenu.remote !== "youtube"
            text: playlistMenu.remote ? "Remove from your library" : "Delete playlist"
            glyph: "trash-2"
            danger: true
            onTriggered: {
                const p = playlistMenu.playlist, list = playlistMenu.list
                const leave = () => { if (Ui.page === "list" && (p.remote ? Ui.pageProps.uri === p.uri : Ui.pageProps.playlistId === p.id)) Ui.go("home") }
                if (p.remote)
                    Ui.confirm("Remove " + p.name + "?", "It leaves your Spotify library on every device. You can follow it again on Spotify.", "Remove",
                               () => { Spotify.removePlaylist(p.uri); Library.setListImage(list, ""); Library.setOrder(list, []); leave() })
                else
                    Ui.confirm("Delete " + p.name + "?", "The playlist and its song order are gone for good. The songs stay in your library.", "Delete",
                               () => { Library.deletePlaylist(p.id); leave(); Ui.info("Deleted " + p.name) })
            }
        }
    }

    FileDialog {
        id: imageDialog
        property string list
        title: "Choose a playlist image"
        nameFilters: ["Images (*.jpg *.jpeg *.png *.webp *.gif *.bmp)"]
        onAccepted: if (!Library.setListImage(list, selectedFile.toString())) Ui.error("Couldn't read that image")
    }

    Popup {
        id: confirmDialog
        focus: true
        property string title
        property string text
        property string action
        property var accepted: null
        function ask(title, text, action, accepted) {
            confirmDialog.title = title
            confirmDialog.text = text
            confirmDialog.action = action
            confirmDialog.accepted = accepted
            open()
        }
        anchors.centerIn: Overlay.overlay
        width: 420
        modal: true
        padding: 20
        Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.55) }
        background: Rectangle { radius: Theme.radiusLarge; color: Theme.surface2; border.width: 1; border.color: Theme.borderStrong }
        contentItem: ColumnLayout {
            spacing: 12
            Text { Layout.fillWidth: true; text: confirmDialog.title; elide: Text.ElideRight; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.textLg; font.weight: Font.Bold }
            Text {
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                text: confirmDialog.text
                color: Theme.inkSecondary
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
            RowLayout {
                Layout.alignment: Qt.AlignRight
                spacing: 8
                BrandButton { text: "Cancel"; secondary: true; onClicked: confirmDialog.close() }
                BrandButton {
                    text: confirmDialog.action
                    onClicked: {
                        confirmDialog.close()
                        if (confirmDialog.accepted) confirmDialog.accepted()
                    }
                }
            }
        }
    }

    PlaylistPicker {
        id: picker
        onCreateRequested: tracks => Ui.newPlaylist(tracks)
    }
    TagEditor { id: tagEditor }
    Onboarding { id: onboarding }

    Popup {
        id: trustDialog
        focus: true
        property var pending: ({})
        function ask(s) { pending = s; open() }
        anchors.centerIn: Overlay.overlay
        width: 420
        modal: true
        padding: 20
        Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.55) }
        background: Rectangle { radius: Theme.radiusLarge; color: Theme.surface2; border.width: 1; border.color: Theme.borderStrong }
        contentItem: ColumnLayout {
            spacing: 12
            Text { text: "Load " + (trustDialog.pending.name || "this skin") + "?"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.textLg; font.weight: Font.Bold }
            Text {
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                text: "Skins are small programs. This one comes from your skins folder" + (trustDialog.pending.author ? ", made by " + trustDialog.pending.author : "")
                      + ". It can do anything the player can, so only load skins from people you trust."
                color: Theme.inkSecondary
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
            RowLayout {
                Layout.alignment: Qt.AlignRight
                spacing: 8
                BrandButton { text: "Cancel"; secondary: true; onClicked: trustDialog.close() }
                BrandButton {
                    text: "Load skin"
                    onClicked: {
                        trustDialog.close()
                        Skins.trust(trustDialog.pending.id)
                        win.applySkin(trustDialog.pending.id)
                    }
                }
            }
        }
    }

    NameDialog {
        id: nameDialog
        property string mode: "create"
        property var pending: []
        property int target: -1
        onAccepted: name => {
            if (mode === "rename") {
                Library.renamePlaylist(target, name)
            } else {
                const id = Library.createPlaylist(name, pending)
                if (pending.length)
                    Ui.info("Added " + Ui.plural(pending.length, "track", "tracks") + " to " + name)
                else
                    Ui.go("list", { kind: "playlist", playlistId: id })
                pending = []
            }
        }
    }

    FileDialog {
        id: openDialog
        title: "Open files"
        fileMode: FileDialog.OpenFiles
        nameFilters: ["Media and playlists (*.mp3 *.flac *.ogg *.opus *.m4a *.aac *.wav *.wv *.ape *.aiff *.mka *.mp4 *.mkv *.webm *.avi *.mov *.m3u *.m3u8 *.pls)", "All files (*)"]
        onAccepted: win.addTracks(Player.expand(selectedFiles.map(u => u.toString())), true)
    }
    FolderDialog {
        id: folderDialog
        title: "Add a music folder"
        onAccepted: Library.addFolder(selectedFolder.toString())
    }
    FileDialog {
        id: importDialog
        title: "Import a playlist"
        nameFilters: ["Playlists (*.m3u *.m3u8 *.pls *.json)"]
        onAccepted: {
            const id = Library.importPlaylistFile(selectedFile.toString())
            if (id < 0)
                Ui.error("Nothing playable in that file")
            else
                Ui.go("list", { kind: "playlist", playlistId: id })
        }
    }
    FileDialog {
        id: exportDialog
        property int playlistId: -1
        fileMode: FileDialog.SaveFile
        function start(p, format) {
            playlistId = p.id
            defaultSuffix = format
            nameFilters = format === "json" ? ["OrangPlayer playlist (*.json)"] : ["M3U8 playlist (*.m3u8)"]
            selectedFile = "file://" + StandardPaths.writableLocation(StandardPaths.MusicLocation).toString().replace("file://", "") + "/" + p.name + "." + format
            open()
        }
        onAccepted: Library.exportPlaylist(playlistId, selectedFile.toString()) ? Ui.info("Exported") : Ui.error("Couldn't write that file")
    }

    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list", "text/plain"]
        onDropped: drop => {
            const items = drop.hasUrls ? drop.urls.map(u => u.toString()) : drop.text.split(/\s+/)
            const tracks = Player.expand(items)
            if (!tracks.length)
                Ui.error("Nothing playable in that drop")
            win.addTracks(tracks, false)
        }
    }

    Component { id: homePage; HomePage {} }
    Component { id: searchPage; SearchPage {} }
    Component { id: libraryPage; LibraryPage {} }
    Component { id: listPage; TrackListPage {} }
    Component { id: nowPlayingPage; NowPlayingPage {} }
    Component { id: settingsPage; SettingsPage {} }

    Shortcut { sequences: ["Ctrl+K", "Ctrl+F"]; enabled: !win.modalOpen; onActivated: win.openSearch() }
    Shortcut { sequence: "Ctrl+O"; onActivated: openDialog.open() }
    Shortcut { sequence: "Ctrl+L"; onActivated: Ui.nowPlaying && Ui.nowTab === "lyrics" ? win.navigate("back", {}) : Ui.showLyrics() }
    Shortcut { sequence: "Ctrl+U"; onActivated: Ui.nowPlaying ? Ui.nowTab = "queue" : Ui.queueOpen = !Ui.queueOpen }
    Shortcut { sequence: "Ctrl+Q"; onActivated: Qt.quit() }
    Shortcut { sequence: "Alt+Left"; onActivated: win.navigate("back", {}) }
    Shortcut { sequence: "Ctrl+Right"; onActivated: Player.next() }
    Shortcut { sequence: "Ctrl+Left"; onActivated: Player.previous() }
    Shortcut { sequence: "Space"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_Space) }
    Shortcut { sequence: "Right"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_Right) }
    Shortcut { sequence: "Left"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_Left) }
    Shortcut { sequence: "Up"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_Up) }
    Shortcut { sequence: "Down"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_Down) }
    Shortcut { sequence: "M"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_M) }
    Shortcut { sequence: "L"; enabled: win.playbackKeysEnabled && !!Player.track.source; onActivated: Ui.runKey(Qt.Key_L) }
    Shortcut { sequence: "F"; enabled: win.playbackKeysEnabled; onActivated: Ui.runKey(Qt.Key_F) }
    Shortcut {
        sequence: "Escape"
        enabled: !win.modalOpen
        onActivated: {
            if (Ui.karaoke) Ui.karaoke = false
            else if (win.visibility === Window.FullScreen) win.showNormal()
            else if (Ui.queueOpen && !Ui.nowPlaying) Ui.queueOpen = false
            else if (Ui.nowPlaying) win.navigate("back", {})
        }
    }
    Timer { interval: 600; running: true; onTriggered: { for (const a of Qt.application.arguments) if (a.startsWith("--test-seek=")) Player.seek(Number(a.slice(12))) } }
}
