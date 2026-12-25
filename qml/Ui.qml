pragma Singleton
import QtQuick
import QtCore

QtObject {
    id: ui

    readonly property Settings settings: Settings {
        category: "ui"
        property real volume: 80
        property bool muted: false
        property real speed: 1
        property bool audioOnly: false
        property bool visualizer: true
        property bool barVisualizer: false
        property bool trimSilence: false
        // ten bands in dB, 31 Hz to 16 kHz
        property string eq: "[0,0,0,0,0,0,0,0,0,0]"
        property string songSpeeds: "{}"
        property real crossfade: 0
        property bool sponsorBlock: true
        property string skin: "default"
        property string lastPage: "home"
        property bool onboarded: false
        property string shuffledLists: "[]"
        property string radio: "ytmusic"
        property string recentSearches: "[]"
        property string librarySort: ""
        property bool libraryReverse: false
        property string librarySources: "[]"
    }

    property string page: "home"
    property var pageProps: ({})
    property bool karaoke: false
    property bool queueOpen: false
    property string nowTab: "lyrics"
    property bool nowPlaying: page === "nowplaying"
    property int sleepMinutes: 0

    signal navigate(string page, var props)
    signal back()
    signal toast(string text, string kind)
    signal trackMenu(var track, var context)
    signal pickPlaylist(var tracks)
    signal newPlaylist(var tracks)
    signal openFiles()
    signal importPlaylist()
    signal addFolder()
    signal importLink(string url)
    signal playlistMenu(var playlist)
    signal pickListImage(string list)
    signal confirm(string title, string text, string action, var accepted)
    signal skinRequested(string id)

    property var window: null
    function setSkin(id) { skinRequested(id) }
    property bool fullScreen: false
    property bool controlsHidden: false
    function toggleFullScreen() { fullScreen ? window.showNormal() : window.showFullScreen() }

    readonly property string userName: Spotify.loggedIn && Spotify.name ? Spotify.name : "You"
    readonly property var services: [{ label: "YouTube", on: true }, { label: "SC", on: true },
                                     { label: "Spotify", on: Spotify.loggedIn }]

    function fileUrl(path) { return "file://" + (path.startsWith("/") ? "" : "/") + path }
    function webUrl(t) {
        if (!t) return ""
        switch (t.source) {
        case "youtube": return "https://www.youtube.com/watch?v=" + t.id
        case "ytmusic": return "https://music.youtube.com/watch?v=" + t.id
        case "spotify": return "https://open.spotify.com/track/" + t.id
        case "local": return ""
        default: return t.url || ""
        }
    }

    function go(name, props) { navigate(name, props || {}) }
    function showLyrics() {
        nowTab = "lyrics"
        if (page !== "nowplaying")
            go("nowplaying")
    }

    property bool fading: false
    property real fadeFrom: 0
    property int fadeStep: 0
    readonly property Timer sleepTimer: Timer {
        interval: 60000
        repeat: true
        running: ui.sleepMinutes > 0
        onTriggered: {
            ui.sleepMinutes--
            if (ui.sleepMinutes === 0)
                ui.startFade()
        }
    }
    readonly property Timer fadeTimer: Timer {
        interval: 250
        repeat: true
        onTriggered: {
            ui.fadeStep++
            Player.volume = ui.fadeFrom * (1 - ui.fadeStep / 40)
            if (ui.fadeStep >= 40) {
                stop()
                Player.paused = true
                Player.volume = ui.fadeFrom
                ui.fading = false
            }
        }
    }
    function startFade() {
        fadeFrom = Player.volume
        fadeStep = 0
        fading = true
        fadeTimer.start()
    }
    function error(text) { toast(text, "error") }
    function info(text) { toast(text, "info") }

    function playList(tracks, index, list) {
        if (!tracks || !tracks.length) return
        const shuffle = list ? shuffled(list) : Player.shuffle
        if (index === undefined || index < 0) index = shuffle ? Math.floor(Math.random() * tracks.length) : 0
        Player.playTracks(tracks, index, list || "", list ? (shuffle ? 1 : 0) : -1)
    }
    function listId(kind, a, b) { return kind + ":" + (a === undefined ? "" : a) + (b ? "|" + b : "") }
    function shuffled(list) { return !!list && JSON.parse(settings.shuffledLists).indexOf(list) >= 0 }
    function setShuffled(list, on) {
        if (!list || shuffled(list) === on) return
        const ids = JSON.parse(settings.shuffledLists).filter(id => id !== list)
        if (on) ids.push(list)
        settings.shuffledLists = JSON.stringify(ids)
    }

    function recentSearches() { return JSON.parse(settings.recentSearches) }
    function rememberSearch(q) {
        q = (q || "").trim()
        if (!q || /^(https?:\/\/|spotify:)/.test(q)) return
        settings.recentSearches = JSON.stringify([q].concat(recentSearches().filter(r => r.toLowerCase() !== q.toLowerCase())).slice(0, 10))
    }
    function forgetSearch(q) { settings.recentSearches = JSON.stringify(q === undefined ? [] : recentSearches().filter(r => r !== q)) }

    function artist(t) { return t && t.artist ? t.artist : "" }
    function title(t) { return t && t.title ? t.title : (t && t.path ? t.path.split("/").pop() : "Unknown") }
    function key(t) { return t ? t.source + ":" + t.id : "" }

    function runKey(k) {
        switch (k) {
        case Qt.Key_Space: Player.togglePause(); return true
        case Qt.Key_Right: Player.seek(Player.position + 5); return true
        case Qt.Key_Left: Player.seek(Player.position - 5); return true
        case Qt.Key_Up: Player.volume = Player.volume + 5; return true
        case Qt.Key_Down: Player.volume = Player.volume - 5; return true
        case Qt.Key_M: Player.muted = !Player.muted; return true
        case Qt.Key_L:
            if (!Player.track.source) return false
            Library.setLiked(Player.track, !Library.isLiked(key(Player.track))); return true
        case Qt.Key_F: toggleFullScreen(); return true
        }
        return false
    }
    function duration(list) {
        let s = 0
        for (const t of list) {
            if (!(t.duration > 0)) return -1
            s += t.duration
        }
        return s
    }
    function prettyDuration(s) {
        if (s < 0) return ""
        const h = Math.floor(s / 3600), m = Math.round((s % 3600) / 60)
        return h > 0 ? h + " h " + m + " min" : m + " min"
    }
    // reading Visualizer.bars once is what makes a binding follow it
    function bars(n, peak) { return Visualizer.bars, Visualizer.levels(n, !!peak) }
    function plural(n, one, many) { return n + " " + (n === 1 ? one : many) }

    readonly property var eqGains: JSON.parse(settings.eq)
    function setEq(gains) {
        settings.eq = JSON.stringify(gains.map(g => Math.round(g * 10) / 10))
        eqApply.restart()
    }
    // each filter rebuild clicks, dont rebuild on every drag step
    readonly property Timer eqApply: Timer { interval: 120; onTriggered: Player.setAudioEffects(ui.eqGains, 0) }

    property var songSpeeds: JSON.parse(settings.songSpeeds)
    readonly property bool songHasSpeed: songSpeeds[key(Player.track)] !== undefined
    function setSongSpeed(on) {
        const s = Object.assign({}, songSpeeds), k = key(Player.track)
        if (on) s[k] = Player.speed
        else delete s[k]
        songSpeeds = s
        settings.songSpeeds = JSON.stringify(s)
        if (!on) Player.speed = settings.speed
    }
    function applySongSpeed() {
        const s = songSpeeds[key(Player.track)], want = s !== undefined ? s : settings.speed
        if (Math.abs(Player.speed - want) > 0.001) Player.speed = want
    }

    readonly property Connections playerSync: Connections {
        target: Player
        function onVolumeChanged() { if (!ui.fading) ui.settings.volume = Player.volume }
        function onMutedChanged() { ui.settings.muted = Player.muted }
        function onSpeedChanged() {
            const k = ui.key(Player.track)
            if (ui.songSpeeds[k] === undefined) {
                ui.settings.speed = Player.speed
            } else if (ui.songSpeeds[k] !== Player.speed) {
                ui.songSpeeds[k] = Player.speed
                ui.settings.songSpeeds = JSON.stringify(ui.songSpeeds)
            }
        }
        function onTrackChanged() { ui.applySongSpeed() }
        function onTrimSilenceChanged() { ui.settings.trimSilence = Player.trimSilence }
        function onAudioOnlyChanged() { ui.settings.audioOnly = Player.audioOnly }
        function onCrossfadeChanged() { ui.settings.crossfade = Player.crossfade }
        function onSponsorBlockChanged() { ui.settings.sponsorBlock = Player.sponsorBlock }
        function onShuffleChanged() { ui.setShuffled(Player.origin, Player.shuffle) }
        function onError(message) { ui.error(message) }
        function onSegmentSkipped(category) {
            const names = { sponsor: "sponsor", selfpromo: "self-promo", interaction: "subscribe reminder",
                            intro: "intro", outro: "outro", music_offtopic: "non-music part" }
            ui.info("Skipped " + (names[category] || category) + " · SponsorBlock")
        }
        function onFinished() {
            if (ui.sleepMinutes === -1) {
                ui.sleepMinutes = 0
                ui.startFade()
            }
        }
    }
    Component.onCompleted: {
        Player.volume = settings.volume
        Player.muted = settings.muted
        Player.speed = settings.speed
        Player.audioOnly = settings.audioOnly
        Player.crossfade = settings.crossfade
        Player.sponsorBlock = settings.sponsorBlock
        Player.trimSilence = settings.trimSilence
        Player.setAudioEffects(eqGains, 0)
        applySongSpeed()
    }
}
