import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs

Flickable {
    id: page
    readonly property string pageName: "settings"
    contentHeight: column.implicitHeight + 88
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: ThinScrollBar {}

    ColumnLayout {
        id: column
        x: 32
        y: 52
        width: Math.min(page.width - 64, 860)
        spacing: 20

        Text { text: "Settings"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.textTitle; font.weight: Font.Bold }

        SettingsCard {
            title: "Appearance"
            subtitle: "Colours come from the other Orang apps."
            GridLayout {
                Layout.fillWidth: true
                columns: Math.max(2, Math.floor(width / 190))
                columnSpacing: 12
                rowSpacing: 12
                Repeater {
                    model: Theme.presetIds
                    Rectangle {
                        id: swatch
                        required property string modelData
                        readonly property var p: Object.assign({}, Theme.presets["orang-dark"], Theme.presets[modelData])
                        readonly property bool selected: Theme.settings.preset === modelData
                        Layout.fillWidth: true
                        Layout.preferredHeight: 92
                        radius: Theme.radiusLarge
                        color: p.surface1
                        border.width: selected ? 2 : 1
                        border.color: selected ? Theme.primary : Theme.border
                        Row {
                            x: 12
                            y: 12
                            spacing: 4
                            Repeater {
                                model: [swatch.p.surface0, swatch.p.surface2, swatch.p.surface4, swatch.p.primary]
                                Rectangle {
                                    required property string modelData
                                    width: 22; height: 22
                                    radius: swatch.p.radius > 0 ? 5 : 0
                                    color: modelData
                                    border.width: 1
                                    border.color: swatch.p.border
                                }
                            }
                        }
                        Column {
                            x: 12
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: 10
                            Text { text: swatch.p.name; color: swatch.p.ink; font.family: Theme.font; font.pixelSize: Theme.text; font.weight: Font.DemiBold }
                            Text { text: "from " + swatch.p.from; color: swatch.p.inkMuted; font.family: Theme.font; font.pixelSize: Theme.textXs }
                        }
                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: Theme.settings.preset = swatch.modelData }
                    }
                }
            }
            Toggle {
                Layout.fillWidth: true
                visible: !!Theme.p.snow
                text: "Snowfall"
                hint: "Snow falls over the window and piles up on the player bar."
                checked: Theme.settings.snow
                onToggled: on => Theme.settings.snow = on
            }
            Toggle {
                Layout.fillWidth: true
                visible: Theme.snowing
                text: "Heavy snow"
                checked: Theme.settings.heavySnow
                onToggled: on => Theme.settings.heavySnow = on
            }
            Toggle {
                Layout.fillWidth: true
                text: "Reduce motion"
                hint: "Turns off hover lifts and slides."
                checked: Theme.settings.reduceMotion
                onToggled: on => Theme.settings.reduceMotion = on
            }
        }

        SettingsCard {
            id: skinsCard
            property bool expanded: false
            readonly property var shown: expanded ? Skins.skins : Skins.skins.filter(s => s.builtin || s.id === Ui.settings.skin)
            readonly property int hidden: Skins.skins.length - shown.length
            title: "Skins"
            subtitle: "A skin swaps the whole window for a different player. Windows Media Player skins work too, you can download them <a href=\"https://wmpskinsarchive.neocities.org/\">here</a>. Drop a .wmz, or a folder with skin.json and Skin.qml, into the skins folder and it shows up here."
            GridLayout {
                Layout.fillWidth: true
                columns: Math.max(2, Math.floor(width / 190))
                columnSpacing: 12
                rowSpacing: 12
                Repeater {
                    model: skinsCard.shown
                    Rectangle {
                        id: skinCard
                        required property var modelData
                        readonly property bool selected: Ui.settings.skin === modelData.id
                        Layout.fillWidth: true
                        Layout.preferredHeight: 92
                        radius: Theme.radiusLarge
                        color: skinArea.containsMouse ? Theme.surface3 : Theme.surface2
                        border.width: selected ? 2 : 1
                        border.color: selected ? Theme.primary : Theme.border
                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: 12
                            spacing: 2
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 6
                                Icon { icon: skinCard.modelData.id === "mini" ? "picture-in-picture-2" : "palette"; size: 15; color: skinCard.selected ? Theme.primary : Theme.inkSecondary }
                                Text { Layout.fillWidth: true; text: skinCard.modelData.name; elide: Text.ElideRight; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text; font.weight: Font.DemiBold }
                            }
                            Text {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                text: skinCard.modelData.description || ""
                                wrapMode: Text.WordWrap
                                elide: Text.ElideRight
                                color: Theme.inkMuted
                                font.family: Theme.font
                                font.pixelSize: Theme.textXs
                            }
                            Text {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                text: (skinCard.modelData.builtin ? "Built in" : "Your skins folder") + (skinCard.modelData.author ? " · " + skinCard.modelData.author : "")
                                color: Theme.inkMuted
                                font.family: Theme.font
                                font.pixelSize: 10
                            }
                        }
                        MouseArea { id: skinArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: Ui.setSkin(skinCard.modelData.id) }
                        ToolTip.visible: skinArea.containsMouse && skinCard.modelData.name.length > 20
                        ToolTip.text: skinCard.modelData.name
                        ToolTip.delay: 600
                    }
                }
            }
            RowLayout {
                spacing: 10
                BrandButton {
                    visible: skinsCard.expanded || skinsCard.hidden > 0
                    text: skinsCard.expanded ? "Show fewer" : "Show " + Ui.plural(skinsCard.hidden, "more skin", "more skins")
                    glyph: skinsCard.expanded ? "chevron-down" : "chevron-right"
                    secondary: true
                    onClicked: skinsCard.expanded = !skinsCard.expanded
                }
                BrandButton { text: "Open skins folder"; glyph: "folder"; secondary: true; onClicked: Qt.openUrlExternally(Ui.fileUrl(Skins.userDir)) }
                BrandButton { text: "Rescan"; glyph: "refresh-cw"; secondary: true; onClicked: Skins.rescan() }
            }
        }

        SettingsCard {
            title: "Spotify"
            subtitle: !Spotify.available ? "The orang-spotify helper isn't installed, so Spotify links play their YouTube match."
                    : Spotify.loggedIn ? "Your playlists and liked songs show up in the sidebar and Liked Songs."
                    : "Log in with your Spotify account in the browser. Nothing to register."
            RowLayout {
                visible: Spotify.available
                Layout.fillWidth: true
                spacing: 12
                Rectangle {
                    Layout.preferredWidth: 36
                    Layout.preferredHeight: 36
                    radius: 18
                    color: Spotify.loggedIn ? Qt.alpha(Theme.sources.spotify.color, 0.15) : Theme.surface3
                    Cover {
                        id: spotifyPfp
                        anchors.fill: parent
                        visible: Spotify.loggedIn && Spotify.image !== ""
                        source: visible ? Spotify.image : ""
                        radius: 18
                    }
                    Text {
                        anchors.centerIn: parent
                        visible: !spotifyPfp.visible
                        text: Spotify.loggedIn ? Ui.userName.charAt(0).toUpperCase() : "?"
                        color: Spotify.loggedIn ? Theme.sources.spotify.color : Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textLg
                        font.weight: Font.Bold
                    }
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 1
                    Text { Layout.fillWidth: true; text: Spotify.loggedIn ? Spotify.name : "Not logged in"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text; font.weight: Font.DemiBold }
                    Text {
                        text: !Spotify.loggedIn ? "" : Spotify.premium ? "Premium · plays in the app" : "Free · plays the YouTube match"
                        visible: text !== ""
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textXs
                    }
                }
                BrandButton {
                    visible: !Spotify.loggedIn
                    text: Spotify.busy ? "Waiting for the browser" : "Log in"
                    glyph: "log-in"
                    enabled: !Spotify.busy
                    onClicked: Spotify.login()
                }
                IconButton { visible: Spotify.loggedIn; glyph: "refresh-cw"; tip: "Reload playlists and likes"; onClicked: Spotify.refresh() }
                BrandButton { visible: Spotify.loggedIn; secondary: true; text: "Log out"; glyph: "log-out"; onClicked: Spotify.logout() }
            }
            Toggle {
                visible: Spotify.loggedIn
                Layout.fillWidth: true
                text: "Search the Spotify catalog"
                hint: Spotify.searchEnabled ? "On. Search looks through all of Spotify."
                    : "Off, search only looks through your Spotify library. Turning it on asks for a second login that shows up as \"ncspot\", the client Spotify allows to search."
                checked: Spotify.searchEnabled
                enabled: !Spotify.busy
                onToggled: on => on ? Spotify.searchLogin() : Spotify.searchLogout()
            }
        }

        SettingsCard {
            visible: YouTube.available
            title: "YouTube Music"
            subtitle: YouTube.loggedIn ? "Your playlists show up in the sidebar, and likes sync both ways with Liked Songs."
                    : "Uses the YouTube Music login in your browser to bring in your playlists and liked songs. Sign in there first."
            RowLayout {
                Layout.fillWidth: true
                spacing: 12
                Rectangle {
                    Layout.preferredWidth: 36
                    Layout.preferredHeight: 36
                    radius: 18
                    color: YouTube.loggedIn ? Qt.alpha(Theme.sources.ytmusic.color, 0.15) : Theme.surface3
                    Cover {
                        id: ytPfp
                        anchors.fill: parent
                        visible: YouTube.loggedIn && YouTube.image !== ""
                        source: visible ? YouTube.image : ""
                        radius: 18
                    }
                    Text {
                        anchors.centerIn: parent
                        visible: !ytPfp.visible
                        text: YouTube.loggedIn && YouTube.name ? YouTube.name.charAt(0).toUpperCase() : "?"
                        color: YouTube.loggedIn ? Theme.sources.ytmusic.color : Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textLg
                        font.weight: Font.Bold
                    }
                }
                Text { Layout.fillWidth: true; text: YouTube.loggedIn ? YouTube.name || "Connected" : "Not connected"; elide: Text.ElideRight; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text; font.weight: Font.DemiBold }
                BrandButton {
                    visible: !YouTube.loggedIn
                    text: YouTube.busy ? "Connecting" : "Connect"
                    glyph: "log-in"
                    enabled: !YouTube.busy
                    onClicked: YouTube.login()
                }
                IconButton { visible: YouTube.loggedIn; glyph: "refresh-cw"; tip: "Reload playlists and likes"; onClicked: YouTube.refresh() }
                BrandButton { visible: YouTube.loggedIn; secondary: true; text: "Disconnect"; glyph: "log-out"; onClicked: YouTube.logout() }
            }
        }

        SettingsCard {
            title: "Library"
            subtitle: "Folders are scanned for audio and video, and watched for new files."
            Repeater {
                model: Library.folders
                RowLayout {
                    required property string modelData
                    Layout.fillWidth: true
                    Icon { icon: "folder"; color: Theme.inkSecondary }
                    Text { Layout.fillWidth: true; text: modelData; elide: Text.ElideMiddle; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                    IconButton { glyph: "x"; size: 15; tip: "Remove folder"; onClicked: Library.removeFolder(parent.modelData) }
                }
            }
            RowLayout {
                spacing: 10
                BrandButton { text: "Add folder"; glyph: "folder"; secondary: true; onClicked: Ui.addFolder() }
                BrandButton { text: Library.scanning ? "Scanning" : "Rescan"; glyph: "refresh-cw"; secondary: true; enabled: !Library.scanning; onClicked: Library.rescan() }
            }
        }

        SettingsCard {
            title: "Downloads"
            subtitle: "Offline copies play first, so downloaded songs work without a connection. Spotify songs download their YouTube match."
            RowLayout {
                Layout.fillWidth: true
                Icon { icon: "hard-drive"; color: Theme.inkSecondary }
                Text { Layout.fillWidth: true; text: Downloads.folder; elide: Text.ElideMiddle; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                BrandButton { text: "Open"; glyph: "folder"; secondary: true; onClicked: Qt.openUrlExternally(Ui.fileUrl(Downloads.folder)) }
                BrandButton { text: "Change"; secondary: true; onClicked: downloadFolder.open() }
            }
            DownloadFormats { Layout.fillWidth: true }
            Toggle {
                Layout.fillWidth: true
                text: "Download liked songs"
                hint: "Every song you like is saved for offline listening."
                checked: Downloads.autoLiked
                onToggled: on => Downloads.autoLiked = on
            }
            FolderDialog {
                id: downloadFolder
                title: "Folder for downloads"
                onAccepted: Downloads.folder = selectedFolder
            }
        }

        SettingsCard {
            title: "Playback"
            Toggle {
                Layout.fillWidth: true
                text: "Audio only for YouTube"
                hint: "Streams just the sound. Switch any time with the Video | Audio toggle, playback keeps its place."
                checked: Player.audioOnly
                onToggled: on => Player.audioOnly = on
            }
            Toggle {
                Layout.fillWidth: true
                text: "Visualizer"
                hint: "Spectrum bars on Now Playing and in fullscreen lyrics."
                checked: Ui.settings.visualizer
                onToggled: on => Ui.settings.visualizer = on
            }
            Toggle {
                Layout.fillWidth: true
                text: "Visualizer behind the player bar"
                hint: "Faint spectrum bars behind the controls at the bottom."
                checked: Ui.settings.barVisualizer
                onToggled: on => Ui.settings.barVisualizer = on
            }
            Toggle {
                Layout.fillWidth: true
                text: "Skip silence at the start and end"
                hint: "Quiet lead-ins and long silent endings fly past. Pauses in the middle of a song stay."
                checked: Player.trimSilence
                onToggled: on => Player.trimSilence = on
            }
            RowLayout {
                Layout.fillWidth: true
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Text { text: "Crossfade"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                    Text {
                        Layout.fillWidth: true
                        text: "Blends the end of one song into the next. Off means gapless: albums flow straight through."
                        wrapMode: Text.WordWrap
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                }
                SeekSlider {
                    Layout.preferredWidth: 220
                    Accessible.name: "Crossfade in seconds"
                    from: 0; to: 12; stepSize: 1
                    value: Player.crossfade
                    onMoved: Player.crossfade = value
                }
                Text { Layout.preferredWidth: 48; text: Player.crossfade > 0 ? Player.crossfade + " s" : "Off"; color: Theme.inkSecondary; font.family: Theme.font; font.pixelSize: Theme.textSm }
            }
            RowLayout {
                Layout.fillWidth: true
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Text { text: "Speed"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                    Text {
                        Layout.fillWidth: true
                        text: Ui.songHasSpeed ? "This song has its own speed, changes here only apply to it."
                                              : "For every song. To give one song its own speed, pick \"Keep for this song\" from the speed button."
                        wrapMode: Text.WordWrap
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                }
                SeekSlider {
                    Layout.preferredWidth: 220
                    Accessible.name: "Playback speed"
                    from: 0.5; to: 2; stepSize: 0.05
                    value: Player.speed
                    onMoved: Player.speed = value
                }
                Text { Layout.preferredWidth: 48; text: Player.speed.toFixed(2) + "×"; color: Theme.inkSecondary; font.family: Theme.font; font.pixelSize: Theme.textSm }
            }
            RowLayout {
                Layout.fillWidth: true
                readonly property var names: ({ ytmusic: "YT Music", spotify: "Spotify", off: "Off" })
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Text { text: "Radio when the queue ends"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
                    Text {
                        Layout.fillWidth: true
                        text: Ui.settings.radio === "spotify" ? "Spotify radio of the last few Spotify songs. Needs your Spotify login, and only follows Spotify songs."
                              : Ui.settings.radio === "off" ? "Playback stops after the last song."
                              : "YT Music's radio of the last song, from any source. No login needed."
                        wrapMode: Text.WordWrap
                        color: Theme.inkMuted
                        font.family: Theme.font
                        font.pixelSize: Theme.textSm
                    }
                }
                Segmented {
                    options: Object.values(parent.names)
                    current: parent.names[Ui.settings.radio] || ""
                    onPicked: value => Ui.settings.radio = Object.keys(parent.names).find(k => parent.names[k] === value)
                }
            }
            Toggle {
                Layout.fillWidth: true
                text: "Skip with SponsorBlock"
                hint: "Skips sponsor, intro, outro and off-topic parts of YouTube videos. Ads never play either way: streams come through yt-dlp and never load youtube.com."
                checked: Player.sponsorBlock
                onToggled: on => Player.sponsorBlock = on
            }
        }

        SettingsCard {
            id: eqCard
            readonly property var bands: ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"]
            readonly property var presets: ({
                "Flat": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                "Bass": [6, 5, 4, 2, 0, 0, 0, 0, 0, 0],
                "Vocal": [-2, -2, -1, 1, 3, 4, 3, 1, 0, -1],
                "Treble": [0, 0, 0, 0, 0, 1, 2, 4, 5, 6],
                "Loud": [5, 4, 1, 0, -1, -1, 0, 2, 4, 5]
            })
            readonly property string preset: Object.keys(presets).find(k => JSON.stringify(presets[k]) === JSON.stringify(Ui.eqGains)) || ""
            title: "Equalizer"
            subtitle: "Shapes the sound of everything that plays, Spotify included. Windows Media Player skins with their own equalizer take over while they're on."
            Segmented {
                options: Object.keys(eqCard.presets)
                current: eqCard.preset
                onPicked: value => Ui.setEq(eqCard.presets[value])
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 0
                Repeater {
                    model: 10
                    ColumnLayout {
                        id: band
                        required property int index
                        Layout.fillWidth: true
                        spacing: 6
                        Text {
                            Layout.fillWidth: true
                            horizontalAlignment: Text.AlignHCenter
                            text: (Ui.eqGains[band.index] > 0 ? "+" : "") + Ui.eqGains[band.index].toFixed(0)
                            color: Ui.eqGains[band.index] !== 0 ? Theme.primary : Theme.inkMuted
                            font.family: Theme.font
                            font.pixelSize: Theme.textXs
                            font.features: { "tnum": 1 }
                        }
                        SeekSlider {
                            Accessible.name: eqCard.bands[band.index] + " Hz equalizer gain"
                            Layout.fillWidth: true
                            Layout.preferredHeight: 120
                            orientation: Qt.Vertical
                            from: -12; to: 12; stepSize: 0.5
                            value: Ui.eqGains[band.index]
                            onMoved: {
                                const g = Ui.eqGains.slice()
                                g[band.index] = value
                                Ui.setEq(g)
                            }
                        }
                        Text {
                            Layout.fillWidth: true
                            horizontalAlignment: Text.AlignHCenter
                            text: eqCard.bands[band.index]
                            color: Theme.inkSecondary
                            font.family: Theme.font
                            font.pixelSize: Theme.textXs
                        }
                    }
                }
            }
        }

        SettingsCard {
            title: "Listen together"
            subtitle: !Together.active ? "Start a room and send the link to a friend. You hear the same song at the same moment, and both of you can pick, pause, seek and change the speed. Spotify songs play their YouTube match so both sides hear the same file."
                    : Together.connecting ? "Connecting…"
                    : Together.members > 1 ? (Together.members - 1) + (Together.members === 2 ? " other person is listening with you." : " other people are listening with you.")
                    : "Waiting for someone to join. Send them the link."
            RowLayout {
                visible: !Together.active
                Layout.fillWidth: true
                spacing: 8
                BrandButton { text: "Start a room"; glyph: "users"; onClicked: Together.start() }
                Field {
                    id: roomCode
                    Layout.fillWidth: true
                    placeholderText: "Paste a link or code to join"
                    onAccepted: joinButton.clicked()
                }
                BrandButton {
                    id: joinButton
                    secondary: true
                    text: "Join"
                    glyph: "log-in"
                    enabled: roomCode.text.trim() !== ""
                    onClicked: {
                        if (Together.join(roomCode.text))
                            roomCode.text = ""
                        else
                            Player.error("That isn't a room code")
                    }
                }
            }
            RowLayout {
                visible: Together.active && !Together.connecting
                Layout.fillWidth: true
                spacing: 8
                Text {
                    Layout.fillWidth: true
                    text: Together.room
                    elide: Text.ElideMiddle
                    color: Theme.ink
                    font.family: "monospace"
                    font.pixelSize: Theme.text
                }
                IconButton { glyph: "copy"; tip: "Copy the link to send"; onClicked: { Player.copyText(Together.link); Ui.info("Link copied, anyone who opens it joins") } }
                BrandButton { secondary: true; text: "Leave"; glyph: "log-out"; onClicked: Together.leave() }
            }
        }

        SettingsCard {
            title: "Discord"
            subtitle: "Shows what you're listening to on your Discord profile."
            Toggle {
                Layout.fillWidth: true
                text: "Show what's playing"
                hint: !Discord.enabled ? "" : Discord.connected ? "Connected to Discord." : "Waiting for Discord to start."
                checked: Discord.enabled
                onToggled: on => Discord.enabled = on
            }
        }

        SettingsCard {
            title: "About"
            Text {
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                text: "OrangPlayer " + Qt.application.version + " by OrangLT. Playback by mpv, streams by yt-dlp, lyrics by LRCLIB. Inter font and Lucide icons."
                color: Theme.inkSecondary
                font.family: Theme.font
                font.pixelSize: Theme.textSm
            }
        }
    }
}
