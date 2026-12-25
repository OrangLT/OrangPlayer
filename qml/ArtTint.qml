import QtQuick

Canvas {
    id: root
    property string source
    property bool found: false
    property color sampled: "transparent"
    property string last
    property color color: found ? sampled : Theme.primary
    Behavior on color { ColorAnimation { duration: Theme.settings.reduceMotion ? 0 : 600 } }

    width: 8
    height: 8
    opacity: 0
    enabled: false

    function sample() {
        if (!available || !source || !isImageLoaded(source))
            return
        const ctx = getContext("2d")
        ctx.clearRect(0, 0, 8, 8)
        ctx.drawImage(source, 0, 0, 8, 8)
        const d = ctx.getImageData(0, 0, 8, 8).data
        const px = []
        for (let i = 0; i < d.length; i += 4) {
            const c = Qt.rgba(d[i] / 255, d[i + 1] / 255, d[i + 2] / 255, 1)
            px.push({ c: c, score: c.hsvValue < 0.15 ? 0 : c.hsvSaturation * c.hsvValue })
        }
        px.sort((a, b) => b.score - a.score)
        const top = px.slice(0, 6)
        if (top[0].score < 0.12) {
            found = false
            return
        }
        let r = 0, g = 0, b = 0
        for (const p of top) { r += p.c.r; g += p.c.g; b += p.c.b }
        const avg = Qt.rgba(r / top.length, g / top.length, b / top.length, 1)
        sampled = Qt.hsla(avg.hslHue, Math.max(0.45, avg.hslSaturation), Math.min(0.62, Math.max(0.45, avg.hslLightness)), 1)
        found = true
    }

    onSourceChanged: {
        // canvas keeps every loaded image, drop the old cover
        if (last && last !== source)
            unloadImage(last)
        last = source
        if (!source)
            found = false
        else if (isImageLoaded(source))
            sample()
        else
            loadImage(source)
    }
    onImageLoaded: sample()
    onAvailableChanged: sample()
}
