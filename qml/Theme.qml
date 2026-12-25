pragma Singleton
import QtQuick
import QtCore

QtObject {
    id: theme

    readonly property Settings settings: Settings {
        category: "theme"
        property string preset: "orang-dark"
        property bool reduceMotion: false
        property bool snow: true
        property bool heavySnow: false
    }

    readonly property var presets: ({
        "orang-dark": {
            name: "Orang Dark", from: "OrangChat",
            surface0: "#08090c", surface1: "#0e0f13", surface2: "#14151b", surface3: "#1c1e26", surface4: "#24262f",
            border: "#21232c", borderStrong: "#353845",
            ink: "#f3f4f7", inkSecondary: "#b0b3bf", inkMuted: "#71747f", inkOnPrimary: "#1c0e02",
            primary: "#ff6a1a", primaryHover: "#ff8340", primaryActive: "#ee5d0e", primarySoft: "#29ff6a1a",
            success: "#3fbd6e", warning: "#e2ab35", danger: "#f0554c", info: "#4f9ff2",
            dark: true, radius: 5, radiusLarge: 7, radiusIcon: 8
        },
        "orang-light": {
            name: "Orang Light", from: "OrangChat",
            surface0: "#e6e7ec", surface1: "#eef0f4", surface2: "#f5f6f9", surface3: "#fbfbfd", surface4: "#ffffff",
            border: "#e2e4ea", borderStrong: "#c7cad4",
            ink: "#14161c", inkSecondary: "#51535f", inkMuted: "#82848f", inkOnPrimary: "#ffffff",
            primary: "#e85d04", primaryHover: "#f56c12", primaryActive: "#cf5203", primarySoft: "#1ce85d04",
            success: "#2e9e4f", warning: "#b3821d", danger: "#d13b32", info: "#2f7fc2",
            dark: false
        },
        "amoled": {
            name: "AMOLED", from: "OrangChat",
            surface0: "#000000", surface1: "#000000", surface2: "#050506", surface3: "#111216", surface4: "#1a1b21",
            border: "#17181d", borderStrong: "#2a2c35"
        },
        "hyprland": {
            name: "Hyprland", from: "OrangTheme",
            surface0: "#101010", surface1: "#141414", surface2: "#1a1a1a", surface3: "#2b2b2b", surface4: "#3d3d3d",
            border: "#2b2b2b", borderStrong: "#636363",
            ink: "#ffffff", inkSecondary: "#b8b8b8", inkMuted: "#828282", inkOnPrimary: "#121416",
            primary: "#f17f11", primaryHover: "#ff7f00", primaryActive: "#ff5500", primarySoft: "#55814210"
        },
        "task": {
            name: "Task", from: "OrangTask",
            surface0: "#0f0f0f", surface1: "#141414", surface2: "#161616", surface3: "#1c1c1c", surface4: "#222222",
            border: "#2a2a2a", borderStrong: "#333333",
            ink: "#ffffff", inkSecondary: "#9ca3af", inkMuted: "#6b7280", inkOnPrimary: "#ffffff",
            primary: "#f97316", primaryHover: "#ea580c", primaryActive: "#c2410c", primarySoft: "#29f97316",
            danger: "#ef4444", radius: 0, radiusLarge: 0, radiusIcon: 0
        },
        "lib": {
            name: "Lib", from: "OrangLib",
            surface0: "#0f0f14", surface1: "#141417", surface2: "#1a1a1f", surface3: "#252528", surface4: "#2a2a2e",
            border: "#3a3a3e", borderStrong: "#4a4a4e",
            ink: "#e0e0e0", inkSecondary: "#a0a0a0", inkMuted: "#707070", inkOnPrimary: "#1a1a1f",
            primary: "#ff8c00", primaryHover: "#ffa333", primaryActive: "#e67e00", primarySoft: "#26ff8c00",
            radius: 6, radiusLarge: 12, radiusIcon: 8
        },
        "christmas": {
            name: "Christmas", from: "KoiArt",
            surface0: "#0a1229", surface1: "#0d1733", surface2: "#101d40", surface3: "#1c263b", surface4: "#26324c",
            border: "#1d2946", borderStrong: "#33415f",
            ink: "#f2f6fc", inkSecondary: "#b3c0d6", inkMuted: "#7686a3", inkOnPrimary: "#ffffff",
            primary: "#1f70e0", primaryHover: "#3d86ec", primaryActive: "#1a62c8", primarySoft: "#2e1f70e0",
            info: "#409cff", radius: 6, radiusLarge: 12, radiusIcon: 8, snow: true
        }
    })
    readonly property var presetIds: Object.keys(presets)

    readonly property var p: Object.assign({}, presets["orang-dark"], presets[settings.preset] || {})

    readonly property color surface0: p.surface0
    readonly property color surface1: p.surface1
    readonly property color surface2: p.surface2
    readonly property color surface3: p.surface3
    readonly property color surface4: p.surface4
    readonly property color border: p.border
    readonly property color borderStrong: p.borderStrong
    readonly property color ink: p.ink
    readonly property color inkSecondary: p.inkSecondary
    readonly property color inkMuted: p.inkMuted
    readonly property color inkOnPrimary: p.inkOnPrimary
    readonly property color primary: p.primary
    readonly property color primaryHover: p.primaryHover
    readonly property color primaryActive: p.primaryActive
    readonly property color primarySoft: p.primarySoft
    readonly property color success: p.success
    readonly property color warning: p.warning
    readonly property color danger: p.danger
    readonly property color info: p.info
    readonly property bool dark: p.dark
    readonly property int radius: p.radius
    readonly property int radiusLarge: p.radiusLarge
    readonly property int radiusIcon: p.radiusIcon
    readonly property bool snowing: !!p.snow && settings.snow
    property color art: primary

    readonly property var sources: ({
        local: { label: "FILE", color: info },
        youtube: { label: "YT", color: "#ff3b3b" },
        ytmusic: { label: "YTM", color: "#ff4e45" },
        soundcloud: { label: "SC", color: "#ff7700" },
        spotify: { label: "SPOT", color: "#1ed760" },
        url: { label: "URL", color: inkMuted }
    })

    readonly property string font: "Inter"
    readonly property int textXs: 11
    readonly property int textSm: 12
    readonly property int text: 13
    readonly property int textLg: 15
    readonly property int textXl: 20
    readonly property int textTitle: 34
    readonly property int fast: settings.reduceMotion ? 0 : 90
    readonly property int normal: settings.reduceMotion ? 0 : 200
    readonly property var easing: [0.2, 0, 0, 1, 1, 1]

    function icon(name) { return "qrc:/qt/qml/Orang/assets/icons/" + name + ".svg" }
}
