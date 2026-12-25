import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

MenuItem {
    id: item
    property string glyph
    property bool danger: false
    height: visible ? implicitHeight : 0
    implicitHeight: 34
    padding: 0
    hoverEnabled: true
    background: Rectangle {
        radius: Theme.radius
        color: item.highlighted && item.enabled ? (item.danger ? Qt.alpha(Theme.danger, 0.16) : Theme.surface4) : "transparent"
    }
    contentItem: RowLayout {
        spacing: 10
        Item { Layout.preferredWidth: 2 }
        Icon {
            visible: item.glyph !== "" || item.checkable || item.checked
            icon: item.checked ? "check" : item.glyph
            size: 15
            color: item.danger ? Theme.danger : item.checked ? Theme.primary : Theme.inkSecondary
        }
        Text {
            Layout.fillWidth: true
            text: item.text
            elide: Text.ElideRight
            color: !item.enabled ? Theme.inkMuted : item.danger ? Theme.danger : Theme.ink
            font.family: Theme.font
            font.pixelSize: item.enabled ? Theme.text : Theme.textXs
            font.weight: item.enabled ? Font.Normal : Font.Bold
        }
        Icon {
            visible: !!item.subMenu
            icon: "chevron-right"
            size: 14
            color: Theme.inkMuted
        }
        Item { Layout.preferredWidth: 4 }
    }
    indicator: Item {}
    arrow: Item {}
}
