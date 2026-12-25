import QtQuick
import QtQuick.Window
import QtCore
import Orang

Item {
    id: host
    // the skin loads before Ui.window is set, so go by the setting
    readonly property var skin: Skins.skin(Ui.settings.skin)
    readonly property var theme: Skins.wmpTheme(skin.dir)
    readonly property Item videoSlot: mainView ? mainView.videoSlot : null
    property Item mainView: null
    // a hidden view often runs the rest, closing it ends the skin
    property string primary: ""
    // mainView gets the app window even if the skin opens others first
    readonly property string reserved: theme.views.some(v => keyOf(v.id) === "mainview") ? "mainview" : ""
    property var open: ({})
    property var eqGains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    property real balance: 0
    property bool enhanced: true
    property real truBass: 0
    property real wow: 0

    // unknown wmp members give this back, callable, chainable, reads as ""
    readonly property var stub: (function () {
        let p = null
        p = new Proxy(function () {}, {
            get: (t, k) => k === "toString" || k === "valueOf" || k === Symbol.toPrimitive ? () => "" : p,
            apply: () => p
        })
        return p
    })()

    // wmp is COM so names ignore case, keys here are lowercase
    function ci(o) {
        return new Proxy(o, {
            get: (t, k) => typeof k !== "string" ? t[k] : k.toLowerCase() in t ? t[k.toLowerCase()] : stub,
            set: (t, k, v) => { t[String(k).toLowerCase()] = v; return true }
        })
    }

    readonly property var constants: ({
        osUndefined: 0, osPlaylistChanging: 1, osPlaylistLocating: 2, osPlaylistConnecting: 3, osPlaylistLoading: 4,
        osPlaylistOpening: 5, osPlaylistOpenNoMedia: 6, osPlaylistChanged: 7, osMediaChanging: 8, osMediaLocating: 9,
        osMediaConnecting: 10, osMediaLoading: 11, osMediaOpening: 12, osMediaOpen: 13, osBeginCodecAcquisition: 14,
        osEndCodecAcquisition: 15, osBeginLicenseAcquisition: 16, osEndLicenseAcquisition: 17, osBeginIndividualization: 18,
        osEndIndividualization: 19, osMediaWaiting: 20, osOpeningUnknownURL: 21,
        psUndefined: 0, psStopped: 1, psPaused: 2, psPlaying: 3, psScanForward: 4, psScanReverse: 5, psBuffering: 6,
        psWaiting: 7, psMediaEnded: 8, psTransitioning: 9, psReady: 10, psReconnecting: 11
    })

    function available(name) {
        const n = String(name).toLowerCase()
        return n === "play" ? (Player.idle ? Player.queue.length > 0 : Player.paused)
             : n === "pause" ? !Player.idle && !Player.paused
             : ["stop", "next", "previous", "prev", "fastforward", "fastreverse", "currentposition"].includes(n) ? !Player.idle
             : true
    }

    readonly property var media: ci({
        get name() { return Player.track.title || "" },
        get duration() { return Player.duration },
        get durationstring() { return Player.duration > 0 ? Player.formatTime(Player.duration) : "" },
        get sourceurl() { return Player.track.url || Player.track.path || "" },
        // canVideo, not hasVideo, video only draws once the skin shows it
        get imagesourcewidth() { return Player.canVideo && !Player.audioOnly ? 640 : 0 },
        get imagesourceheight() { return Player.canVideo && !Player.audioOnly ? 360 : 0 },
        getiteminfo(attr) {
            const t = Player.track, a = String(attr).toLowerCase()
            return (["author", "artist", "wm/albumartist"].includes(a) ? t.artist
                  : ["title", "name"].includes(a) ? t.title
                  : ["album", "wm/albumtitle"].includes(a) ? t.album : "") || ""
        }
    })
    function itemOf(t) {
        return ci({
            name: t.title || "", duration: Number(t.duration) || 0, sourceurl: t.url || t.path || "",
            getiteminfo(attr) {
                const a = String(attr).toLowerCase()
                return (["author", "artist", "wm/albumartist"].includes(a) ? t.artist
                      : ["title", "name"].includes(a) ? t.title
                      : ["album", "wm/albumtitle"].includes(a) ? t.album : "") || ""
            }
        })
    }
    readonly property var currentPlaylist: ci({
        name: "Now Playing",
        get count() { return Player.queue.length },
        item(i) { const t = Player.queue[Number(i)]; return t ? host.itemOf(t) : stub }
    })
    function emptyPlaylist(name) { return ci({ name: String(name || ""), count: 0, item: () => stub, appenditem() {}, clear() {} }) }
    readonly property var controls: ci({
        play() {
            if (!Player.idle)
                Player.paused = false
            else if (Player.queue.length)
                Player.playAt(Math.max(0, Player.index))
        },
        pause() { Player.paused = true },
        stop() { Player.stop() },
        next() { Player.next() },
        previous() { Player.previous() },
        fastforward() { Player.seek(Player.position + 10) },
        fastreverse() { Player.seek(Math.max(0, Player.position - 10)) },
        get currentposition() { return Player.position },
        set currentposition(v) { Player.seek(Number(v) || 0) },
        get currentpositionstring() { return Player.idle ? "" : Player.formatTime(Player.position) },
        isavailable(name) { return host.available(name) }
    })
    readonly property var settings: ci({
        get volume() { return Math.round(Math.min(100, Player.volume)) },
        set volume(v) { Player.volume = Math.max(0, Math.min(100, Number(v) || 0)) },
        get mute() { return Player.muted },
        set mute(v) { Player.muted = v === true || String(v).toLowerCase() === "true" },
        get balance() { return Math.round(host.balance * 100) },
        set balance(v) { host.balance = Math.max(-100, Math.min(100, Number(v) || 0)) / 100 },
        get rate() { return Player.speed },
        set rate(v) { Player.speed = Number(v) || 1 },
        isavailable() { return true }
    })
    readonly property var player: ci({
        get openstate() { return Player.idle ? 0 : Player.duration > 0 ? 13 : 12 },
        get playstate() { return Player.idle ? 1 : Player.buffering ? 6 : Player.paused ? 2 : 3 },
        get status() { return Player.idle ? "Stopped" : Player.buffering ? "Buffering..." : Player.paused ? "Paused" : "Playing" },
        get currentmedia() { return host.media },
        get currentplaylist() { return host.currentPlaylist },
        playlistcollection: ci({
            getbyname(name) { return String(name).toLowerCase() === "now playing" ? host.currentPlaylist : host.emptyPlaylist(name) },
            newplaylist(name) { return host.emptyPlaylist(name) },
            // only the queue, app playlists arent offered to skins
            getall() { return ci({ count: 0, item: () => stub }) }
        }),
        newplaylist(name) { return host.emptyPlaylist(name) },
        get url() { return host.media.sourceurl },
        versioninfo: "11.0.6002.18111",
        controls: controls,
        settings: settings,
        network: ci({ bufferingprogress: 100, bandwidth: 0, bitrate: 0 }),
        launchurl(url) {
            if (/^https?:\/\//i.test(url))
                Qt.openUrlExternally(url)
        }
    })
    readonly property var eq: {
        const o = { enabled: true, bypass: false, reset() { host.eqGains = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
                    get enhancedaudio() { return host.enhanced }, set enhancedaudio(v) { host.enhanced = v === true || String(v).toLowerCase() === "true" },
                    get trubasslevel() { return host.truBass }, set trubasslevel(v) { host.truBass = Math.max(0, Math.min(100, Number(v) || 0)) },
                    get wowlevel() { return host.wow }, set wowlevel(v) { host.wow = Math.max(0, Math.min(100, Number(v) || 0)) } }
        for (let i = 1; i <= 10; ++i)
            Object.defineProperty(o, "gainlevel" + i, {
                get: () => host.eqGains[i - 1],
                set: v => { const g = host.eqGains.slice(); g[i - 1] = Number(v) || 0; host.eqGains = g }
            })
        return ci(o)
    }
    readonly property var videoSettings: {
        const names = ["brightness", "contrast", "saturation", "hue"], o = { reset() { names.forEach(n => o[n] = 0) } }
        for (const n of names) {
            let value = 0
            Object.defineProperty(o, n, { get: () => value, set: v => { value = Math.round(Number(v) || 0); Player.setVideoAdjust(n, value) } })
        }
        return ci(o)
    }
    readonly property var mediacenter: ci({ effecttype: "", effectpreset: 0, videozoom: 100, videostretchtofit: true })

    // wmp returns "--" for a preference that was never saved
    function loadPreference(key) { const v = prefs.value(String(key)); return v === undefined ? "--" : v }
    function savePreference(key, value) { prefs.setValue(String(key), value) }
    Settings { id: prefs; category: "wmp-" + String(host.skin.id).replace(/\W/g, "_") }

    function file(name) {
        const f = String(name || "").split("\\").pop().toLowerCase()
        return f && theme.files.includes(f) ? theme.dir + "/" + f : ""
    }
    function hex(c) { return String(c || "").replace("#", "").toLowerCase() }
    function keysOf(...colors) { return colors.filter(c => c && String(c).toLowerCase() !== "none").map(hex).join(",") }
    function color(c, fallback) { return !c || String(c).toLowerCase() === "none" ? fallback : c }
    function img(name, keys, map, mapColor) {
        const path = file(name)
        if (!path)
            return ""
        // gifs play as is, without the transparency colour keyed out
        if (path.endsWith(".gif") && !map)
            return Ui.fileUrl(path)
        let url = "image://wmp/i?f=" + encodeURIComponent(path) + "&k=" + keys
        if (map && file(map))
            url += "&m=" + encodeURIComponent(file(map)) + "&c=" + hex(mapColor)
        return url
    }
    function shapeOf(name, clip) { return file(name) ? "image://wmp/i?f=" + encodeURIComponent(file(name)) + "&s=" + hex(clip) : "" }
    function mapPixel(map, x, y) { return file(map) ? Skins.wmpPixel(file(map), Math.floor(x), Math.floor(y)) : -1 }
    function sameColor(c, pixel) { return pixel >= 0 && parseInt(hex(c), 16) === pixel }

    function viewAttr(node, name) { const a = (node.attrs || []).find(a => a[0] === name); return a ? a[1] : "" }
    function keyOf(id) { return String(id).toLowerCase() }
    function openView(id) {
        const key = keyOf(id)
        if (open[key]) {
            if (open[key].window)
                open[key].window.raise()
            return
        }
        const v = theme.views.find((v, i) => keyOf(v.id || "#" + i) === key)
        if (!v)
            return
        // a view with no size and no background only runs scripts
        const sized = (Number(viewAttr(v.node, "width")) > 0 && Number(viewAttr(v.node, "height")) > 0) || !!viewAttr(v.node, "backgroundimage")
        const toMain = sized && !mainView && (!reserved || key === reserved || !primary)
        const window = sized && !toMain ? viewWindow.createObject(host) : null
        const view = viewComponent.createObject(window ? window.contentItem : host, {
            host: host, node: v.node, script: v.script, viewId: v.id || key, visible: sized })
        if (window)
            window.view = view
        const next = Object.assign({}, open)
        next[key] = { view: view, window: window }
        open = next
        if (!primary)
            primary = key
        if (toMain) {
            mainView = view
            if (Ui.window && view.width > 0 && view.height > 0) {
                Ui.window.width = view.width
                Ui.window.height = view.height
            }
        }
    }
    function closeView(id, quit) {
        const key = keyOf(id), o = open[key]
        if (!o)
            return
        o.view.fire(o.view.root, "onclose")
        const next = Object.assign({}, open)
        delete next[key]
        open = next
        if (quit && (o.view === mainView || key === primary))
            return Qt.quit()
        if (o.view === mainView)
            mainView = null
        o.view.destroy()
        if (o.window)
            o.window.destroy()
    }
    function switchView(from, id) {
        Qt.callLater(() => {
            if (keyOf(from.viewId) === primary)
                primary = keyOf(id)
            closeView(from.viewId, false)
            openView(id)
        })
    }

    // the script sets view.width and the user drags the window, keep both in step
    function size(o, key) { const v = Number(o.expando[key]); return v > 0 ? v : 0 }
    Connections {
        target: host.mainView
        function onWidthChanged() { if (Ui.window && host.mainView.width > 0) Ui.window.width = host.mainView.width }
        function onHeightChanged() { if (Ui.window && host.mainView.height > 0) Ui.window.height = host.mainView.height }
    }
    onWidthChanged: { const r = mainView && mainView.root; if (r && width > 0) r.width = Math.max(size(r, "minwidth"), width) }
    onHeightChanged: { const r = mainView && mainView.root; if (r && height > 0) r.height = Math.max(size(r, "minheight"), height) }

    Component { id: viewComponent; WmpView {} }
    Component {
        id: viewWindow
        Window {
            property Item view
            flags: Qt.Window | Qt.FramelessWindowHint
            color: "transparent"
            width: view && view.width > 0 ? view.width : 1
            height: view && view.height > 0 ? view.height : 1
            visible: true
            title: Ui.window ? Ui.window.title : ""
        }
    }

    Timer {
        id: effects
        interval: 120
        onTriggered: {
            const bass = host.enhanced ? host.truBass / 100 * 9 : 0
            Player.setAudioEffects(host.eqGains.map((g, i) => g + (i < 2 ? bass : i === 2 ? bass / 2 : 0)), host.balance,
                                   host.enhanced ? 1 + host.wow / 100 * 1.5 : 1)
        }
    }
    onEqGainsChanged: effects.restart()
    onBalanceChanged: effects.restart()
    onEnhancedChanged: effects.restart()
    onTruBassChanged: effects.restart()
    onWowChanged: effects.restart()

    Component.onCompleted: if (theme.views.length) openView(theme.views[0].id || "#0")
    Component.onDestruction: {
        Player.setAudioEffects(Ui.eqGains, 0)
        for (const n of ["brightness", "contrast", "saturation", "hue"])
            Player.setVideoAdjust(n, 0)
    }
}
