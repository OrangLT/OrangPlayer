import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

FocusScope {
    id: page
    readonly property string pageName: "search"
    property string query: ""
    property string tab: "all"
    readonly property var link: Player.trackFromUrl(field.text)
    readonly property bool isLink: /^(https?:\/\/|spotify:)/.test(field.text.trim())
    readonly property bool single: isLink && !!link.source && !/[?&]list=|\/sets\/|\/playlist\//.test(field.text)
    property var preview: ({})
    property bool inspecting: false
    readonly property var shown: preview.source ? preview : link
    readonly property bool wide: link.source === "youtube" || link.source === "ytmusic"
    function inspect() {
        preview = {}
        inspecting = single && link.source !== "local" && link.source !== "spotify"
        if (inspecting)
            Search.inspect(field.text.trim())
    }
    Connections {
        target: Search
        function onInspected(url, track) {
            if (url !== field.text.trim()) return
            page.preview = track
            page.inspecting = false
        }
    }
    readonly property var order: ["local", "spotify", "ytmusic", "youtube", "soundcloud"]
    readonly property var names: ({ local: "On this computer", spotify: Spotify.searchEnabled ? "Spotify" : "Your Spotify library", ytmusic: "YT Music", youtube: "YouTube", soundcloud: "SoundCloud" })

    function results(src) { return Search.results[src] || [] }
    function focusSearch() {
        field.forceActiveFocus()
        field.selectAll()
    }
    Component.onCompleted: {
        if (query) {
            field.text = query
            Search.run(query)
        } else if (Search.query) {
            field.text = Search.query
        }
    }

    Connections {
        target: Player
        enabled: Ui.page === "search"
        function onQueueChanged() { Ui.rememberSearch(Search.query) }
    }
    function searchFor(q) {
        field.text = q
        debounce.stop()
        Search.run(q)
        Ui.rememberSearch(q)
    }

    Timer {
        id: debounce
        interval: 450
        onTriggered: page.isLink ? page.inspect() : Search.run(field.text)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 32
        anchors.topMargin: 52
        anchors.bottomMargin: 0
        spacing: 16

        Field {
            id: field
            focus: true
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            implicitHeight: 48
            glyph: "search"
            font.pixelSize: Theme.textLg
            placeholderText: "Songs, artists, videos, or paste a YouTube, SoundCloud or Spotify link"
            onTextEdited: debounce.restart()
            onAccepted: { debounce.stop(); page.isLink ? page.inspect() : (Search.run(text), Ui.rememberSearch(text)) }

            Accessible.name: "Search songs, artists, videos or links"

            property double lastKey: 0
            property var held: null
            Keys.onPressed: event => {
                const now = Date.now(), typing = now - lastKey < 1000
                lastKey = now
                held = null
                keyWait.stop()
                if (typing || event.modifiers & ~Qt.KeypadModifier || event.isAutoRepeat)
                    return
                const k = event.key
                if ([Qt.Key_Space, Qt.Key_Right, Qt.Key_Left, Qt.Key_Up, Qt.Key_Down, Qt.Key_M, Qt.Key_L, Qt.Key_F].includes(k)) {
                    held = { key: k, text: text, cursor: cursorPosition }
                    keyWait.restart()
                }
            }
            Timer {
                id: keyWait
                interval: 250
                onTriggered: {
                    const h = field.held
                    field.held = null
                    if (!h || field.text.length > h.text.length + 1)
                        return
                    if (field.text !== h.text) {
                        field.text = h.text
                        debounce.restart()
                    }
                    field.cursorPosition = h.cursor
                    Ui.runKey(h.key)
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.maximumWidth: 760
            Layout.preferredHeight: linkRow.implicitHeight + 32
            visible: page.isLink
            radius: Theme.radiusLarge + 4
            color: Qt.alpha(Theme.ink, 0.05)
            RowLayout {
                id: linkRow
                anchors.fill: parent
                anchors.margins: 16
                spacing: 18
                Item {
                    visible: page.single
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: page.wide ? 240 : 135
                    Layout.preferredHeight: 135
                    Cover {
                        anchors.fill: parent
                        source: page.shown.art || (page.wide && page.link.id ? "https://i.ytimg.com/vi/" + page.link.id + "/hqdefault.jpg" : "")
                        fallback: page.wide ? "video" : "music"
                    }
                    Rectangle {
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.margins: 6
                        visible: page.shown.duration > 0
                        width: linkLength.implicitWidth + 10
                        height: 18
                        radius: 4
                        color: Qt.rgba(0, 0, 0, 0.78)
                        Text {
                            id: linkLength
                            anchors.centerIn: parent
                            text: page.shown.duration ? Player.formatTime(page.shown.duration) : ""
                            color: "white"
                            font.family: Theme.font
                            font.pixelSize: Theme.textXs
                            font.weight: Font.DemiBold
                            font.features: { "tnum": 1 }
                        }
                    }
                }
                Icon { visible: !page.single; Layout.alignment: Qt.AlignTop; icon: "link"; size: 22; color: Theme.primary }
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignTop
                    spacing: 6
                    RowLayout {
                        spacing: 8
                        SourceBadge { visible: !!page.link.source; source: page.link.source || "" }
                        Text {
                            text: !page.single ? "Playlist or profile link" : page.inspecting ? "Fetching details" : page.preview.source ? (page.wide ? "Video" : "Track") : "Couldn't fetch details, it may still play"
                            color: Theme.inkMuted
                            font.family: Theme.font
                            font.pixelSize: Theme.textXs
                        }
                        Icon {
                            visible: page.inspecting
                            icon: "loader-circle"
                            size: 12
                            color: Theme.inkMuted
                            RotationAnimator on rotation { running: page.inspecting; from: 0; to: 360; duration: 900; loops: Animation.Infinite }
                        }
                    }
                    Text {
                        Layout.fillWidth: true
                        text: page.preview.title || field.text.trim()
                        wrapMode: page.preview.title ? Text.WordWrap : Text.NoWrap
                        maximumLineCount: 2
                        elide: page.preview.title ? Text.ElideRight : Text.ElideMiddle
                        color: Theme.ink
                        font.family: Theme.font
                        font.pixelSize: page.preview.title ? Theme.textLg + 2 : Theme.text
                        font.weight: Font.Bold
                    }
                    Text {
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: Ui.artist(page.preview)
                        elide: Text.ElideRight
                        color: Theme.inkSecondary
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                    Text {
                        Layout.fillWidth: true
                        visible: text !== ""
                        text: page.preview.description || ""
                        wrapMode: Text.WordWrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                    Row {
                        Layout.topMargin: 6
                        spacing: 8
                        BrandButton {
                            visible: page.single
                            text: "Play"
                            glyph: "play-fill"
                            onClicked: Player.playTracks([page.shown], 0)
                        }
                        BrandButton {
                            secondary: true
                            text: "Import as playlist"
                            glyph: "list-plus"
                            onClicked: Ui.importLink(field.text.trim())
                        }
                    }
                }
            }
        }

        Item { Layout.fillHeight: true; visible: page.isLink }

        TabStrip {
            Layout.fillWidth: true
            visible: !page.isLink && Search.query !== ""
            current: page.tab
            tabs: {
                const t = [{ id: "all", label: "All" }]
                for (const s of page.order) {
                    if (Search.results[s] === undefined && Search.pending.indexOf(s) < 0)
                        continue
                    t.push({ id: s, label: page.names[s], busy: Search.pending.indexOf(s) >= 0, count: page.results(s).length })
                }
                return t
            }
            onPicked: id => page.tab = id
        }

        Flickable {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !page.isLink && page.tab === "all" && Search.query !== ""
            contentHeight: allColumn.implicitHeight + 32
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ThinScrollBar {}
            ColumnLayout {
                id: allColumn
                width: parent.width
                spacing: 8
                Repeater {
                    model: page.order
                    ColumnLayout {
                        id: group
                        required property string modelData
                        readonly property var items: page.results(modelData)
                        Layout.fillWidth: true
                        visible: items.length > 0 || !!Search.errors[modelData]
                        spacing: 4
                        SectionTitle {
                            Layout.fillWidth: true
                            Layout.topMargin: 12
                            text: page.names[group.modelData]
                            action: group.items.length > 5 ? "Show all " + group.items.length : ""
                            onActionClicked: page.tab = group.modelData
                        }
                        Text {
                            Layout.fillWidth: true
                            visible: !!Search.errors[group.modelData]
                            text: "Search failed: " + (Search.errors[group.modelData] || "")
                            wrapMode: Text.Wrap
                            color: Theme.danger
                            font.family: Theme.font
                            font.pixelSize: Theme.textSm
                        }
                        Repeater {
                            model: group.modelData === "youtube" ? group.items.slice(0, 5) : []
                            VideoRow {
                                required property var modelData
                                required property int index
                                Layout.fillWidth: true
                                track: modelData
                                onActivated: Ui.playList(group.items, index)
                            }
                        }
                        Repeater {
                            model: group.modelData === "youtube" ? [] : group.items.slice(0, 5)
                            TrackRow {
                                required property var modelData
                                required property int index
                                Layout.fillWidth: true
                                track: modelData
                                number: index + 1
                                showAlbum: page.width > 900
                                onActivated: Ui.playList(group.items, index)
                            }
                        }
                    }
                }
                Text {
                    Layout.fillWidth: true
                    Layout.topMargin: 24
                    visible: Search.pending.length === 0 && page.order.every(s => page.results(s).length === 0)
                    text: "Nothing found for “" + Search.query + "”"
                    wrapMode: Text.Wrap
                    color: Theme.inkMuted
                    font.family: Theme.font
                    font.pixelSize: Theme.text
                }
            }
        }

        TrackList {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !page.isLink && page.tab === "youtube"
            tracks: page.results("youtube")
            emptyText: Search.pending.indexOf("youtube") >= 0 ? "Searching" : Search.errors.youtube || "No results"
            delegate: VideoRow {
                required property var modelData
                required property int index
                width: ListView.view.width - 12
                track: modelData
                onActivated: Ui.playList(page.results("youtube"), index)
            }
        }

        TrackList {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: !page.isLink && page.tab !== "all" && page.tab !== "youtube"
            tracks: page.results(page.tab)
            emptyText: Search.pending.indexOf(page.tab) >= 0 ? "Searching" : Search.errors[page.tab] || "No results"
        }

        ListView {
            id: recents
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            Layout.fillHeight: true
            visible: Search.query === "" && !page.isLink
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: Ui.settings.recentSearches && Ui.recentSearches()
            header: SectionTitle {
                width: recents.width
                visible: recents.count > 0
                height: visible ? implicitHeight + 8 : 0
                text: "Recent searches"
                action: "Clear"
                onActionClicked: Ui.forgetSearch()
            }
            delegate: Rectangle {
                id: recent
                required property string modelData
                width: recents.width
                height: 40
                radius: Theme.radius
                color: recentHover.hovered ? Theme.surface3 : "transparent"
                HoverHandler { id: recentHover }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: page.searchFor(recent.modelData) }
                Icon { x: 12; anchors.verticalCenter: parent.verticalCenter; icon: "clock"; size: 16; color: Theme.inkMuted }
                Text {
                    x: 40
                    width: parent.width - 84
                    anchors.verticalCenter: parent.verticalCenter
                    text: recent.modelData
                    elide: Text.ElideRight
                    color: Theme.ink
                    font.family: Theme.font
                    font.pixelSize: Theme.text
                }
                IconButton {
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    visible: recentHover.hovered
                    glyph: "x"; size: 14; tip: "Remove from recent searches"
                    onClicked: Ui.forgetSearch(recent.modelData)
                }
            }
        }
    }
}
