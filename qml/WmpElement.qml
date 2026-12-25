import QtQuick
import QtQuick.Controls
import QtQuick.Effects
import Orang

// wmp properties are lowercase, the script proxy lowercases any case
Item {
    id: el
    property var rt
    property string tag
    readonly property string kind: rt ? rt.kindOf(tag) : ""
    property var handlers: ({})
    property var expando: ({})
    property var watched: ({})
    property var proxy
    property var local
    property string binding
    property string wmpid

    // Item already has a final "left", WmpSkin maps the names
    property real wmpleft
    property real wmptop
    property real zindex
    property real alphablend: 255
    property string tooltip
    property string uptooltip
    property string downtooltip
    property string cursor
    property bool passthrough
    property string image
    property string hoverimage
    property string downimage
    property string hoverdownimage
    property string disabledimage
    property string backgroundimage
    property bool backgroundtiled
    property string foregroundimage
    property string thumbimage
    property string thumbhoverimage
    property string thumbdownimage
    property string thumbdisabledimage
    property string mappingimage
    property string mappingcolor
    property string transparencycolor
    property string clippingcolor
    property string backgroundcolor: "none"
    property string foregroundcolor
    property string hoverforegroundcolor
    property var value: ""
    property real min: 0
    property real max: 100
    property string direction: "horizontal"
    property real bordersize
    property string fontface
    property real fontsize: 8
    property string fontstyle
    property string justification: "left"
    property bool scrolling
    property bool wordwrap
    property real scrollingdelay: 50
    property real scrollingamount: 1
    property real textwidth
    property bool down
    property bool sticky
    property bool moving
    property bool alphablending
    property string currenteffecttype
    property var currentpreset: 0
    property bool fullscreen
    property real timerinterval
    property string horizontalalignment
    property var items: []
    property int selecteditem: -1
    readonly property int itemcount: items.length
    property string verticalalignment

    property bool hover
    property bool pressed
    property bool dragging

    x: wmpleft
    y: wmptop
    z: zindex
    // wmp subviews clip children, but one without a size would clip everything
    clip: kind === "container" && width > 0 && height > 0
    opacity: alphablend / 255
    implicitWidth: body.item ? body.item.implicitWidth : 0
    implicitHeight: body.item ? body.item.implicitHeight : 0

    // wmp keys out the view transparency colour in every image
    readonly property string keys: rt ? rt.keysOf(transparencycolor || "#ff00ff", kind === "container" ? clippingcolor : "",
                                                   rt.root && rt.root !== el ? rt.root.transparencycolor : "") : ""
    readonly property string tip: down && downtooltip ? downtooltip : uptooltip || tooltip
    readonly property bool interactive: !!(rt && rt.action(tag)) || sticky
                                        || !!(handlers.onclick || handlers.ondblclick || handlers.onmousedown || handlers.onmouseup)
    readonly property string currentimage: !enabled && disabledimage ? disabledimage
                                         : (pressed && hover) || down ? (hover && hoverdownimage ? hoverdownimage : downimage || image)
                                         : hover && hoverimage ? hoverimage : image

    property real pw: -1
    property real ph: -1
    function follow() {
        if (!parent)
            return
        const dw = pw < 0 ? 0 : parent.width - pw, dh = ph < 0 ? 0 : parent.height - ph
        pw = parent.width
        ph = parent.height
        if (!rt || rt.loading)
            return
        const h = horizontalalignment.toLowerCase(), v = verticalalignment.toLowerCase()
        if (dw && h === "right") wmpleft += dw
        else if (dw && h === "center") wmpleft += dw / 2
        else if (dw && h === "stretch") width = Math.max(0, width + dw)
        if (dh && v === "bottom") wmptop += dh
        else if (dh && v === "center") wmptop += dh / 2
        else if (dh && v === "stretch") height = Math.max(0, height + dh)
    }
    Connections {
        target: el.parent
        function onWidthChanged() { el.follow() }
        function onHeightChanged() { el.follow() }
    }
    Component.onCompleted: follow()

    function moveto(x, y, ms) {
        move.stop()
        moveX.to = Number(x) || 0
        moveY.to = Number(y) || 0
        moveX.duration = moveY.duration = Math.max(0, Number(ms) || 0)
        moving = true
        move.start()
    }
    function alphablendto(level, ms) {
        blend.stop()
        blend.to = Math.max(0, Math.min(255, Number(level) || 0))
        blend.duration = Math.max(0, Number(ms) || 0)
        alphablending = true
        blend.start()
    }
    function appenditem(s) { items = items.concat([String(s)]) }
    function insertitem(i, s) { const a = items.slice(); a.splice(Number(i) || 0, 0, String(s)); items = a }
    function deleteitem(i) { const a = items.slice(); a.splice(Number(i) || 0, 1); items = a }
    function deleteall() { items = []; selecteditem = -1 }
    function getitem(i) { const v = items[Number(i)]; return v === undefined ? "" : v }
    function finditem(start, s) { return items.indexOf(String(s), Number(start) || 0) }
    function next() { currentpreset = (Number(currentpreset) || 0) + 1 }
    function previous() { currentpreset = Math.max(0, (Number(currentpreset) || 0) - 1) }
    function close() { rt.closeSelf() }
    function minimize() { rt.minimizeSelf() }
    function returntomediacenter() { Ui.setSkin("default") }
    function returntomedia() { Ui.setSkin("default") }

    ParallelAnimation {
        id: move
        NumberAnimation { id: moveX; target: el; property: "wmpleft" }
        NumberAnimation { id: moveY; target: el; property: "wmptop" }
        onFinished: { el.moving = false; el.rt.fire(el, "onendmove") }
    }
    NumberAnimation {
        id: blend
        target: el
        property: "alphablend"
        onFinished: { el.alphablending = false; el.rt.fire(el, "onendalphablend") }
    }

    component Pic: Item {
        property string src
        readonly property bool gif: src.startsWith("file:")
        implicitWidth: gif ? anim.implicitWidth : still.implicitWidth
        implicitHeight: gif ? anim.implicitHeight : still.implicitHeight
        Image { id: still; source: parent.gif ? "" : parent.src; smooth: false }
        AnimatedImage { id: anim; source: parent.gif ? parent.src : "" }
    }

    // in wmp the clipping colour is the shape and cuts the children too
    readonly property bool shaped: kind === "container" && !!backgroundimage && !!clippingcolor && clippingcolor.toLowerCase() !== "none"
    layer.enabled: shaped
    layer.effect: MultiEffect { maskEnabled: true; maskSource: shape }
    Item {
        id: shape
        // a mask cant be part of the layer it masks
        parent: el.parent
        x: el.x
        y: el.y
        width: el.width
        height: el.height
        visible: false
        layer.enabled: el.shaped
        Image { source: el.shaped ? el.rt.shapeOf(el.backgroundimage, el.clippingcolor) : ""; smooth: false }
    }

    // wmp draws playlists over every image whatever the zIndex, skins rely on it
    readonly property bool windowed: kind === "playlist" || kind === "listbox"
    readonly property real absx: (parent && parent.absx !== undefined ? parent.absx : 0) + x
    readonly property real absy: (parent && parent.absy !== undefined ? parent.absy : 0) + y

    // created first at z 0, negative zIndex children go under it like in wmp
    Loader {
        id: body
        parent: el.windowed && el.rt ? el.rt.overlay : el
        x: el.windowed ? el.absx : 0
        y: el.windowed ? el.absy : 0
        width: el.width
        height: el.height
        visible: !el.windowed || el.visible
        opacity: el.windowed ? el.opacity : 1
        sourceComponent: ({ container: containerKind, button: buttonKind, group: groupKind, groupitem: groupItemKind, slider: sliderKind,
                            text: textKind, effects: effectsKind, video: videoKind, playlist: playlistKind, listbox: listboxKind })[el.kind] || null
    }

    MouseArea {
        anchors.fill: parent
        z: -1e5
        enabled: el.interactive && !el.passthrough && !["group", "groupitem", "slider"].includes(el.kind)
        hoverEnabled: enabled
        cursorShape: el.cursor.toLowerCase() === "hand" ? Qt.PointingHandCursor : Qt.ArrowCursor
        onContainsMouseChanged: { el.hover = containsMouse; el.rt.fire(el, containsMouse ? "onmouseover" : "onmouseout") }
        onPressedChanged: { el.pressed = pressed; el.rt.fire(el, pressed ? "onmousedown" : "onmouseup") }
        onClicked: el.rt.click(el)
        onDoubleClicked: el.rt.fire(el, "ondblclick")
        ToolTip.visible: containsMouse && el.tip !== ""
        ToolTip.text: el.tip
        ToolTip.delay: 600
    }

    MouseArea {
        id: groupMouse
        anchors.fill: parent
        z: 1e5
        enabled: el.kind === "group"
        hoverEnabled: enabled
        property Item hit: null
        function find(mx, my) {
            const c = el.rt.mapPixel(el.mappingimage, mx, my)
            for (let i = el.children.length - 1; i >= 0; --i) {
                const k = el.children[i]
                if (k.kind === "groupitem" && k.visible && k.enabled && el.rt.sameColor(k.mappingcolor, c))
                    return k
            }
            return null
        }
        function setHit(k) {
            if (hit === k)
                return
            if (hit) {
                hit.hover = false
                el.rt.fire(hit, "onmouseout")
            }
            hit = k
            if (k) {
                k.hover = true
                el.rt.fire(k, "onmouseover")
            }
        }
        onPositionChanged: mouse => setHit(find(mouse.x, mouse.y))
        onExited: setHit(null)
        onPressed: mouse => {
            setHit(find(mouse.x, mouse.y))
            if (hit)
                hit.pressed = true
            else
                mouse.accepted = false
        }
        onReleased: mouse => {
            const k = hit
            if (!k)
                return
            k.pressed = false
            if (find(mouse.x, mouse.y) === k)
                el.rt.click(k)
        }
        cursorShape: hit && hit.cursor.toLowerCase() === "hand" ? Qt.PointingHandCursor : Qt.ArrowCursor
        ToolTip.visible: hit !== null && hit.tip !== ""
        ToolTip.text: hit ? hit.tip : ""
        ToolTip.delay: 600
    }

    Component {
        id: containerKind
        Item {
            implicitWidth: bg.implicitWidth
            implicitHeight: bg.implicitHeight
            Rectangle {
                anchors.fill: parent
                visible: !el.backgroundimage
                color: el.rt.color(el.backgroundcolor, "transparent")
            }
            Pic { id: bg; visible: !el.backgroundtiled; src: el.rt.img(el.backgroundimage, el.keys) }
            Image {
                anchors.fill: parent
                visible: el.backgroundtiled
                fillMode: Image.Tile
                horizontalAlignment: Image.AlignLeft
                verticalAlignment: Image.AlignTop
                smooth: false
                source: el.backgroundtiled ? bg.src : ""
            }
        }
    }
    Component {
        id: buttonKind
        Pic { src: el.rt.img(el.currentimage, el.keys) }
    }
    Component {
        id: groupKind
        Pic { src: el.rt.img(el.image, el.keys) }
    }
    Component {
        id: groupItemKind
        Pic {
            readonly property Item g: el.parent
            readonly property string name: !el.enabled ? g.disabledimage
                                          : el.pressed || el.down ? (el.hover && g.hoverdownimage ? g.hoverdownimage : g.downimage)
                                          : el.hover ? g.hoverimage : ""
            src: name ? el.rt.img(name, g.keys, g.mappingimage, el.mappingcolor) : ""
        }
    }
    Component {
        id: sliderKind
        Item {
            id: s
            readonly property bool vertical: el.direction.toLowerCase() === "vertical"
            implicitWidth: Math.max(bg.implicitWidth, fg.implicitWidth, vertical ? thumb.implicitWidth : 0)
            implicitHeight: Math.max(bg.implicitHeight, fg.implicitHeight, vertical ? 0 : thumb.implicitHeight)
            readonly property real span: vertical ? height : width
            readonly property real thumbLength: vertical ? thumb.implicitHeight : thumb.implicitWidth
            readonly property real lo: el.bordersize
            readonly property real hi: Math.max(lo, span - el.bordersize - thumbLength)
            readonly property real fraction: el.max > el.min ? Math.max(0, Math.min(1, (Number(el.value) - el.min) / (el.max - el.min))) : 0
            readonly property real pos: vertical ? hi - fraction * (hi - lo) : lo + fraction * (hi - lo)

            Pic { id: bg; src: el.rt.img(el.backgroundimage, el.keys) }
            Item {
                clip: true
                y: s.vertical ? s.pos + s.thumbLength / 2 : 0
                width: s.vertical ? s.width : s.pos + s.thumbLength / 2
                height: s.vertical ? s.height - y : s.height
                Pic { id: fg; y: -parent.y; src: el.rt.img(el.foregroundimage, el.keys) }
            }
            Pic {
                id: thumb
                x: s.vertical ? (s.width - implicitWidth) / 2 : s.pos
                y: s.vertical ? s.pos : (s.height - implicitHeight) / 2
                src: el.rt.img(!el.enabled && el.thumbdisabledimage ? el.thumbdisabledimage
                               : el.dragging && el.thumbdownimage ? el.thumbdownimage
                               : el.hover && el.thumbhoverimage ? el.thumbhoverimage : el.thumbimage, el.keys)
            }
            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                function valueAt(mx, my) {
                    const p = (s.vertical ? my : mx) - s.thumbLength / 2
                    const f = Math.max(0, Math.min(1, s.hi > s.lo ? (p - s.lo) / (s.hi - s.lo) : 0))
                    return el.min + (s.vertical ? 1 - f : f) * (el.max - el.min)
                }
                onContainsMouseChanged: el.hover = containsMouse
                onPressed: mouse => {
                    el.dragging = true
                    el.rt.fire(el, "ondragbegin")
                    el.rt.userValue(el, valueAt(mouse.x, mouse.y), false)
                }
                onPositionChanged: mouse => { if (pressed) el.rt.userValue(el, valueAt(mouse.x, mouse.y), false) }
                onReleased: mouse => {
                    el.rt.userValue(el, valueAt(mouse.x, mouse.y), true)
                    el.dragging = false
                    el.rt.fire(el, "ondragend")
                    el.rt.fire(el, "onclick")
                }
                ToolTip.visible: containsMouse && el.tip !== ""
                ToolTip.text: el.tip
                ToolTip.delay: 600
            }
        }
    }
    Component {
        id: textKind
        Item {
            clip: true
            implicitWidth: label.implicitWidth
            implicitHeight: label.implicitHeight
            Rectangle { anchors.fill: parent; color: el.rt.color(el.backgroundcolor, "transparent") }
            Text {
                id: label
                readonly property bool marquee: el.scrolling && implicitWidth > parent.width
                width: marquee ? implicitWidth : parent.width
                text: el.value === undefined || el.value === null ? "" : String(el.value)
                color: el.rt.color(el.hover && el.hoverforegroundcolor ? el.hoverforegroundcolor : el.foregroundcolor, "black")
                font.family: el.fontface || "Tahoma"
                font.pixelSize: Math.max(6, Math.round(el.fontsize * 4 / 3)) // points at 96 dpi
                font.bold: /bold/i.test(el.fontstyle)
                font.italic: /italic/i.test(el.fontstyle)
                font.underline: /underline/i.test(el.fontstyle)
                horizontalAlignment: ({ center: Text.AlignHCenter, right: Text.AlignRight })[el.justification.toLowerCase()] || Text.AlignLeft
                wrapMode: el.wordwrap ? Text.WordWrap : Text.NoWrap
                onImplicitWidthChanged: el.textwidth = implicitWidth
                Component.onCompleted: el.textwidth = implicitWidth
                onMarqueeChanged: if (!marquee) x = 0
                NumberAnimation on x {
                    running: label.marquee
                    loops: Animation.Infinite
                    from: label.parent.width
                    to: -label.implicitWidth
                    duration: Math.max(0, label.parent.width + label.implicitWidth) / Math.max(1, el.scrollingamount) * Math.max(10, el.scrollingdelay)
                }
            }
        }
    }
    Component {
        id: effectsKind
        Rectangle {
            color: "black"
            VisualizerBars {
                anchors.fill: parent
                anchors.margins: 2
                count: Math.max(8, Math.round(width / 6))
                mirrored: (Number(el.currentpreset) || 0) % 2 === 1
                snowy: false
            }
        }
    }
    Component {
        id: videoKind
        Rectangle { color: el.rt.color(el.backgroundcolor, "black") }
    }
    Component {
        id: listboxKind
        Rectangle {
            color: el.rt.color(el.backgroundcolor, "white")
            ListView {
                anchors.fill: parent
                clip: true
                model: el.items
                delegate: Rectangle {
                    required property var modelData
                    required property int index
                    width: ListView.view.width
                    height: 14
                    color: index === el.selecteditem ? "#3399ff" : "transparent"
                    Text {
                        anchors.fill: parent
                        anchors.leftMargin: 2
                        verticalAlignment: Text.AlignVCenter
                        text: parent.modelData
                        color: parent.index === el.selecteditem ? "white" : el.rt.color(el.foregroundcolor, "black")
                        font.family: el.fontface || "Tahoma"
                        font.pixelSize: Math.max(6, Math.round(el.fontsize * 4 / 3))
                        elide: Text.ElideRight
                    }
                    MouseArea {
                        anchors.fill: parent
                        onClicked: el.selecteditem = parent.index
                        onDoubleClicked: el.rt.fire(el, "ondblclick")
                    }
                }
            }
        }
    }
    Component {
        id: playlistKind
        Rectangle {
            color: el.rt.color(el.backgroundcolor, "white")
            ListView {
                anchors.fill: parent
                anchors.margins: 2
                clip: true
                model: Player.queue
                delegate: Text {
                    required property var modelData
                    required property int index
                    width: ListView.view.width
                    text: (index + 1) + ". " + Ui.title(modelData)
                    color: el.rt.color(el.foregroundcolor, "black")
                    font.family: "Tahoma"
                    font.pixelSize: 11
                    font.bold: index === Player.index
                    elide: Text.ElideRight
                    MouseArea { anchors.fill: parent; onDoubleClicked: Player.playAt(parent.index) }
                }
            }
        }
    }
}
