import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts

Popup {
    id: dialog
    property int step: 0
    readonly property int steps: 3
    anchors.centerIn: Overlay.overlay
    width: Math.min(560, (Overlay.overlay ? Overlay.overlay.width : 560) - 48)
    height: Math.min(implicitHeight, (Overlay.overlay ? Overlay.overlay.height : 600) - 48)
    modal: true
    focus: true
    padding: 28
    closePolicy: Popup.NoAutoClose
    Overlay.modal: Rectangle { color: Qt.rgba(0, 0, 0, 0.6) }
    background: Rectangle { radius: Theme.radiusLarge; color: Theme.surface2; border.width: 1; border.color: Theme.borderStrong }
    onClosed: Ui.settings.onboarded = true

    component Heading: Text {
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
        color: Theme.ink
        font.family: Theme.font
        font.pixelSize: Theme.textXl
        font.weight: Font.Bold
    }
    component Body: Text {
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
        color: Theme.inkSecondary
        font.family: Theme.font
        font.pixelSize: Theme.textSm
    }

    contentItem: ColumnLayout {
        spacing: 22

        ScrollView {
            id: bodyScroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: stepsLayout.implicitHeight
            contentWidth: availableWidth
            clip: true

            ColumnLayout {
                id: stepsLayout
                width: bodyScroll.availableWidth

                ColumnLayout {
                    visible: dialog.step === 0
                    spacing: 14
                    Image {
                        Layout.alignment: Qt.AlignHCenter
                        source: "qrc:/qt/qml/Orang/assets/logo.svg"
                        sourceSize: Qt.size(64, 64)
                    }
                    Heading { text: "Welcome to OrangPlayer"; horizontalAlignment: Text.AlignHCenter; font.pixelSize: Theme.textXl + 4 }
                    Body {
                        horizontalAlignment: Text.AlignHCenter
                        text: "Your files, YouTube, YT Music, SoundCloud and Spotify in one player, with synced lyrics, offline downloads and skins. No ads and no accounts to make."
                    }
                    Body {
                        horizontalAlignment: Text.AlignHCenter
                        color: Theme.inkMuted
                        text: "A few quick choices and you're set. Everything here can be changed later in Settings."
                    }
                }

                ColumnLayout {
                    visible: dialog.step === 1
                    spacing: 14
                    Heading { text: "Your music" }
                    Body { text: "Folders are scanned for audio and video, and watched for new files." }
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
                    BrandButton { text: "Add folder"; glyph: "folder"; secondary: true; onClicked: Ui.addFolder() }

                    Rectangle { Layout.fillWidth: true; Layout.topMargin: 6; height: 1; color: Theme.border }

                    RowLayout {
                        visible: Spotify.available
                        Layout.fillWidth: true
                        spacing: 12
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Text { text: "Spotify"; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text; font.weight: Font.DemiBold }
                            Body {
                                color: Theme.inkMuted
                                text: !Spotify.loggedIn ? "Optional. Brings in your playlists, liked songs and lyrics. Free accounts play the YouTube match."
                                    : (Spotify.name || "Logged in") + (Spotify.premium ? " · Premium, plays in the app" : " · Free, plays the YouTube match")
                            }
                        }
                        BrandButton {
                            visible: !Spotify.loggedIn
                            text: Spotify.busy ? "Waiting for the browser" : "Log in"
                            glyph: "log-in"
                            secondary: true
                            enabled: !Spotify.busy
                            onClicked: Spotify.login()
                        }
                        Icon { visible: Spotify.loggedIn; icon: "check"; color: Theme.sources.spotify.color }
                    }
                }

                ColumnLayout {
                    visible: dialog.step === 2
                    spacing: 14
                    Heading { text: "Downloads" }
                    Body { text: "Downloaded songs and videos play first, so they work without a connection." }
                    RowLayout {
                        Layout.fillWidth: true
                        Icon { icon: "hard-drive"; color: Theme.inkSecondary }
                        Text { Layout.fillWidth: true; text: Downloads.folder; elide: Text.ElideMiddle; color: Theme.ink; font.family: Theme.font; font.pixelSize: Theme.text }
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
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Row {
                spacing: 6
                Repeater {
                    model: dialog.steps
                    Rectangle {
                        required property int index
                        width: index === dialog.step ? 18 : 6
                        height: 6
                        radius: 3
                        color: index === dialog.step ? Theme.primary : Theme.surface4
                        Behavior on width { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
                    }
                }
            }
            Item { Layout.fillWidth: true }
            BrandButton { visible: dialog.step === 0; text: "Skip"; secondary: true; onClicked: dialog.close() }
            BrandButton { visible: dialog.step > 0; text: "Back"; secondary: true; onClicked: dialog.step-- }
            BrandButton {
                text: dialog.step === dialog.steps - 1 ? "Start listening" : dialog.step === 0 ? "Get started" : "Next"
                onClicked: dialog.step === dialog.steps - 1 ? dialog.close() : dialog.step++
            }
        }
    }
}
