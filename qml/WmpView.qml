import QtQuick
import Orang

Item {
    id: rt
    property var host
    property var node
    property string script
    property string viewId
    readonly property Item videoSlot: videos.find(v => v.visible && v.width > 0) || null
    property var videos: []
    property var ids: ({})
    property var lowerIds: ({})
    property var watches: []
    property var playerWatches: []
    property var run: null
    property Item root: null
    property bool loading: true
    property bool hadVideo: false

    readonly property var stub: host.stub
    readonly property var player: host.player
    readonly property var controls: host.controls
    readonly property var eq: host.eq
    readonly property var videoSettings: host.videoSettings
    readonly property var mediacenter: host.mediacenter
    function available(name) { return host.available(name) }

    // hidden from handlers so their "state" or "x" means the script one
    readonly property var hidden: ({ parent: 1, children: 1, data: 1, resources: 1, state: 1, states: 1, transitions: 1,
        x: 1, y: 1, z: 1, clip: 1, focus: 1, scale: 1, rotation: 1, opacity: 1, smooth: 1, antialiasing: 1, anchors: 1,
        layer: 1, transform: 1, transformorigin: 1, objectname: 1, activefocus: 1, implicitwidth: 1, implicitheight: 1,
        childrenrect: 1, baselineoffset: 1, containmentmask: 1, activefocusontab: 1, visiblechildren: 1, rt: 1, tag: 1,
        kind: 1, handlers: 1, expando: 1, watched: 1, proxy: 1, local: 1, binding: 1, wmpid: 1, hover: 1, pressed: 1,
        dragging: 1, keys: 1, tip: 1, interactive: 1, currentimage: 1, windowed: 1, absx: 1, absy: 1, items: 1 })

    readonly property var themeObject: host.ci({
        loadpreference(key) { return host.loadPreference(key) },
        savepreference(key, value) { host.savePreference(key, value) },
        get currentviewid() { return rt.viewId },
        set currentviewid(id) { host.switchView(rt, String(id)) },
        // later, or a view opened in onload gets created inside this one
        openview(id) { Qt.callLater(() => host.openView(String(id))) },
        closeview(id) { host.closeView(String(id)) },
        opendialog() { return "" },
        playsound() {},
        logstring(s) { console.warn("wmp skin:", s) },
        showerrordialog(s) { Ui.error(String(s)) }
    })

    function scope() {
        const G = new Function("return this")()
        const vars = {}, named = {}
        for (const [k, v] of Object.entries(Object.assign({ player: player, theme: themeObject, mediacenter: mediacenter }, host.constants)))
            named[k.toLowerCase()] = v
        return new Proxy({}, {
            has: (t, k) => typeof k === "string" && !(k in G),
            get: (t, k) => {
                if (typeof k !== "string")
                    return undefined
                const l = k.toLowerCase()
                return k in ids ? ids[k] : l in lowerIds ? lowerIds[l] : l in named ? named[l] : vars[k]
            },
            set: (t, k, v) => { vars[k] = v; return true }
        })
    }
    // handlers are evaled inside the closure so they see script vars
    function compile(src) {
        const evaluator = "return function (__c, __el) { with (__el || {}) { return eval(__c) } }"
        try {
            return new Function("__s", "with (__s) { return (function () {\n" + src + "\n;" + evaluator + " })() }")(scope())
        } catch (e) {
            console.warn("wmp skin script:", e)
            return new Function("__s", "with (__s) { " + evaluator + " }")(scope())
        }
    }
    function exec(code, el, quiet) {
        code = String(code).replace(/^\s*jscript:/i, "")
        try {
            return run(code, el ? el.local : null)
        } catch (e) {
            if (!quiet)
                console.warn("wmp skin:", e, "in:", code.slice(0, 100))
            throw e
        }
    }
    function fire(el, name) {
        const code = el.handlers[name]
        if (!code || (loading && name.endsWith("_onchange")))
            return
        try { exec(code, el) } catch (e) {}
    }

    readonly property var renamed: ({ left: "wmpleft", top: "wmptop" })
    function lower(k) { const l = k.toLowerCase(); return renamed[l] || l }
    function wrap(el) {
        const get = (t, k) => {
            if (typeof k !== "string")
                return undefined
            const l = lower(k)
            if (l.startsWith("on") || l.endsWith("_onchange"))
                return t.handlers[l] || ""
            return l in t.expando ? t.expando[l] : l in t && !(l in hidden) ? t[l] : stub
        }
        const set = (t, k, v) => { setProp(t, lower(String(k)), v); return true }
        el.proxy = new Proxy(el, { get: get, set: set })
        el.local = new Proxy(el, { get: get, set: set,
            has: (t, k) => typeof k === "string" && (lower(k) in t.expando || (lower(k) in t && !(lower(k) in hidden))) })
    }
    function setProp(el, l, v) {
        if (l.startsWith("on") || l.endsWith("_onchange"))
            return setHandler(el, l, v)
        if (!(l in el) || l in hidden) {
            el.expando[l] = v
            return
        }
        const cur = el[l]
        if (typeof cur === "number" || (l === "value" && el.kind === "slider"))
            v = Number(v) || 0
        else if (typeof cur === "boolean")
            v = v === true || v === 1 || String(v).toLowerCase() === "true"
        else if (typeof cur === "string")
            v = v === undefined || v === null ? "" : String(v)
        if (el[l] !== v)
            el[l] = v
    }
    function setHandler(el, l, v) {
        const h = Object.assign({}, el.handlers)
        h[l] = String(v).replace(/^\s*jscript:/i, "")
        el.handlers = h
        const prop = l.endsWith("_onchange") ? l.slice(0, -9) : ""
        if (prop && el[prop + "Changed"] && !el.watched[prop]) {
            el.watched[prop] = true
            el[prop + "Changed"].connect(() => fire(el, l))
        }
    }
    function register(id, obj) {
        ids[id] = obj
        lowerIds[id.toLowerCase()] = obj
    }

    function kindOf(tag) {
        return tag === "view" || tag === "subview" ? "container"
             : tag === "buttongroup" ? "group"
             : tag.endsWith("element") ? "groupitem"
             : tag.endsWith("button") ? "button"
             : tag.endsWith("slider") || tag === "progressbar" ? "slider"
             : tag.endsWith("text") ? "text"
             : tag === "effects" ? "effects"
             : tag === "video" ? "video"
             : tag.endsWith("playlist") ? "playlist"
             : tag === "listbox" ? "listbox"
             : "container"
    }
    function action(tag) {
        const actions = {
            play: () => controls.play(), pause: () => controls.pause(), stop: () => controls.stop(),
            prev: () => controls.previous(), previous: () => controls.previous(), next: () => controls.next(),
            rew: () => controls.fastreverse(), ffwd: () => controls.fastforward(), mute: () => { Player.muted = !Player.muted },
            return: () => Ui.setSkin("default"), close: () => closeSelf(), minimize: () => minimizeSelf()
        }
        return actions[tag.replace(/(button|element)$/, "")] || null
    }
    function defaultsFor(tag) {
        const enabled = { play: "play", pause: "pause", stop: "stop", prev: "previous", previous: "previous", next: "next" }[tag.replace(/(button|element)$/, "")]
        return tag === "seekslider" ? { min: "0", max: "wmpprop:player.currentMedia.duration", value: "wmpprop:player.controls.currentPosition",
                                        enabled: "wmpenabled:player.controls.currentPosition" }
             : tag === "volumeslider" ? { min: "0", max: "100", value: "wmpprop:player.settings.volume" }
             : tag === "balanceslider" ? { min: "-100", max: "100", value: "wmpprop:player.settings.balance" }
             : tag === "statustext" ? { value: "wmpprop:player.status" }
             : tag === "currentpositiontext" ? { value: "wmpprop:player.controls.currentPositionString" }
             : tag === "mutebutton" || tag === "muteelement" ? { down: "wmpprop:player.settings.mute" }
             : enabled && tag !== "button" ? { enabled: "wmpenabled:player.controls." + enabled }
             : {}
    }
    function click(el) {
        const a = action(el.tag)
        if (a)
            a()
        if (el.sticky)
            el.down = !el.down
        fire(el, "onclick")
    }
    function userValue(el, v, final) {
        el.value = v
        // wmpprop sliders are two way, but seeking waits for release
        if (el.binding && (final || !/currentposition/i.test(el.binding)))
            try { exec(el.binding + " = " + Number(v)) } catch (e) {}
    }
    function closeSelf() { host.closeView(viewId, true) }
    function minimizeSelf() { if (rt.Window.window) rt.Window.window.showMinimized() }

    function file(name) { return host.file(name) }
    function hex(c) { return host.hex(c) }
    function keysOf(...colors) { return host.keysOf(...colors) }
    function color(c, fallback) { return host.color(c, fallback) }
    function img(name, keys, map, mapColor) { return host.img(name, keys, map, mapColor) }
    function shapeOf(name, clip) { return host.shapeOf(name, clip) }
    function mapPixel(map, x, y) { return host.mapPixel(map, x, y) }
    function sameColor(c, pixel) { return host.sameColor(c, pixel) }

    property var built: []
    function build(node, parent) {
        const tag = node.tag, attrs = {}
        for (const a of node.attrs || [])
            attrs[a[0]] = a[1]
        if (tag === "player" || tag === "equalizersettings" || tag === "videosettings") {
            if (attrs.id)
                register(attrs.id, tag === "player" ? player : tag === "equalizersettings" ? eq : videoSettings)
            for (const k in attrs)
                if (tag === "player" && k.endsWith("_onchange"))
                    playerWatches.push({ expr: k.slice(0, -9), code: attrs[k], last: playerValue(k.slice(0, -9)) })
            return null
        }
        const el = elementComponent.createObject(parent, { rt: rt, tag: tag })
        wrap(el)
        // jscript attributes read view.width while the tree builds
        if (parent === rt && !("view" in lowerIds))
            lowerIds.view = el.proxy
        if (el.kind === "groupitem")
            el.anchors.fill = parent
        if (el.kind === "slider")
            el.value = 0
        if (attrs.id) {
            el.wmpid = attrs.id
            register(attrs.id, el.proxy)
        }
        const all = Object.assign(defaultsFor(tag), attrs)
        for (const k in all)
            if (k !== "id")
                apply(el, k, all[k])
        if (el.kind === "video")
            built.push(el)
        for (const child of node.children || [])
            build(child, el)
        return el
    }
    function apply(el, k, v) {
        v = String(v)
        const m = /^\s*(wmpprop|wmpenabled|wmpdisabled|jscript):([\s\S]*)$/i.exec(v)
        k = lower(k)
        if (!m || k.startsWith("on") || k.endsWith("_onchange"))
            return setProp(el, k, v)
        const mode = m[1].toLowerCase(), expr = m[2].trim().replace(/;+$/, "")
        if (mode === "jscript") {
            try { setProp(el, k, exec(expr, el)) } catch (e) {}
            return
        }
        const w = { el: el, prop: k, expr: expr, mode: mode, dead: false }
        watches.push(w)
        poll(w)
        if (k === "value" && mode === "wmpprop")
            el.binding = expr
    }
    function poll(w) {
        if (w.el.dragging)
            return
        let v
        try {
            v = w.mode === "wmpprop" ? exec(w.expr, null, true) : (w.mode === "wmpenabled") === available(w.expr.split(".").pop())
        } catch (e) {
            if (loading) // the element it reads may come later in the file
                return
            w.dead = true // say it once, not ten times a second
            console.warn("wmp skin: dropping binding", w.expr, e)
            return
        }
        if (v !== undefined && v !== stub)
            setProp(w.el, w.prop, v)
    }
    function playerValue(expr) {
        try { return expr === "currentmedia" ? Player.track.url + Player.track.title : exec("player." + expr, null, true) } catch (e) {}
    }
    function tick() {
        for (const w of watches)
            if (!w.dead)
                poll(w)
        for (const w of playerWatches) {
            const v = playerValue(w.expr)
            if (v !== w.last)
                try { exec(w.code) } catch (e) {}
            w.last = v
        }
        if ((Player.canVideo && !Player.audioOnly) !== hadVideo) {
            hadVideo = Player.canVideo && !Player.audioOnly
            for (const v of videos)
                fire(v, hadVideo ? "onvideostart" : "onvideoend")
        }
    }

    Component { id: elementComponent; WmpElement {} }

    width: root ? root.width : 0
    height: root ? root.height : 0

    MouseArea {
        anchors.fill: parent
        onPressed: if (rt.Window.window) rt.Window.window.startSystemMove()
    }

    Timer {
        interval: 100
        repeat: true
        running: rt.root !== null
        onTriggered: rt.tick()
    }
    Timer {
        interval: rt.root ? Math.max(50, rt.root.timerinterval) : 1000
        repeat: true
        running: rt.root !== null && rt.root.timerinterval > 0 && !!rt.root.handlers.ontimer
        onTriggered: rt.fire(rt.root, "ontimer")
    }

    readonly property Item overlay: overlayItem
    Item { id: overlayItem; anchors.fill: parent; z: 1e5 }

    MouseArea {
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        width: 14
        height: 14
        z: 1e6
        visible: rt.root !== null && String(rt.root.expando.resizable).toLowerCase() === "true"
        cursorShape: Qt.SizeFDiagCursor
        onPressed: if (rt.Window.window) rt.Window.window.startSystemResize(Qt.RightEdge | Qt.BottomEdge)
    }
    function resized() { if (!loading) fire(root, "onresize") }
    Connections {
        target: rt.root
        function onWidthChanged() { Qt.callLater(rt.resized) }
        function onHeightChanged() { Qt.callLater(rt.resized) }
    }

    Component.onCompleted: {
        run = compile(script || "")
        root = build(node, rt)
        if (!root)
            return
        videos = built
        loading = false
        tick()
        fire(root, "onload")
    }
}
