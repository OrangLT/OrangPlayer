# OrangPlayer

A music and video player for Linux and Windows. It plays your own files and streams YouTube, YouTube Music, SoundCloud and Spotify from one window. Written in Rust with egui and libmpv.

![The home page with a playing song, playlists and album covers](assets/screenshot.webp)

## Features

- One search for your files, YouTube, YouTube Music, SoundCloud and Spotify, or paste a link
- Playlists that mix all of them, liked songs, history, a duplicate finder, export and import as m3u8 or JSON
- Spotify login with your playlists and likes. Premium plays in the app, free accounts get the YouTube version of the song
- YouTube Music login taken from your browser (on Windows only Firefox), with your playlists, likes and home page
- Synced lyrics and a fullscreen karaoke view
- Downloads with tags and covers, they play first and work offline
- Listen together with friends through a link
- Gapless playback, crossfade, equalizer, speed, sleep timer and SponsorBlock
- Themes, four skins and old Windows Media Player skins (`.wmz`)
- Visualizer, mini player, picture in picture, tag editor, media keys and Discord status

## Install

**Arch:** `orangplayer-bin` from the AUR.

```bash
yay -S orangplayer-bin
```

**Windows 10 and 11:** run `OrangPlayer-<version>-setup.exe` from the [latest release](https://github.com/OrangLT/OrangPlayer/releases/latest). It has everything inside.

**Other Linux:** build it from source.

## Build from source

You need Rust 1.95 or newer, a C compiler, pkg-config and the development files of mpv, libpulse and OpenSSL. To play from the internet you also need `ffmpeg` and `yt-dlp` with `deno`. On X11 the player loads `libxkbcommon-x11`.

```bash
git clone https://github.com/OrangLT/OrangPlayer
cd OrangPlayer
cargo build --release --locked --workspace
./target/release/orangplayer
```

To install it for everyone on the computer:

```bash
sudo ./packaging/install.sh /
```

Only for you, when `~/.local/bin` is in your `PATH`:

```bash
PREFIX=$HOME/.local ./packaging/install.sh /
```

The same command with `--uninstall` before the `/` removes it again and keeps your library.

On Arch you can make a package instead with `cd packaging/arch && makepkg -si`.

`cargo test --workspace` runs the tests. `packaging/windows/build.sh <version>` builds the Windows installer on Linux.

## Hyprland

Needs Hyprland 0.55 or newer. This adds shortcuts and window rules:

```bash
cp /usr/share/orangplayer/hyprland/orangplayer.lua ~/.config/hypr/
echo 'require("orangplayer")' >> ~/.config/hypr/hyprland.lua
```

The list of shortcuts and a Waybar module are in [packaging/hyprland](packaging/hyprland/README.md). `orangplayer help` shows the commands for your own scripts.

## Your files

| What | Where on Linux |
| --- | --- |
| Settings | `~/.config/orangplayer/orangplayer.conf` |
| Extra mpv options | `~/.config/orangplayer/mpv.conf` |
| Library, playlists and logins | `~/.local/share/orangplayer/` |
| Your skins | `~/.local/share/orangplayer/skins/` |
| Downloads | `~/Music/OrangPlayer` |

Skins contain code, so the player asks before it loads a new one.

## Folders

- `crates/orang-app`: the window
- `crates/orang-core`: playback, library, search and downloads
- `crates/orang-ytmusic`: the YouTube Music helper
- `spotify`: the Spotify helper
- `relay`: the small server for listening together. `cd relay && npm ci && node relay.js` starts it on `127.0.0.1:8095`. For friends elsewhere put a web server in front that passes `/ws` and `/rooms/` on and sets `X-Real-IP`. Everyone sets `ORANG_RELAY` to its `ws://` or `wss://` address
- `packaging`: Arch, AUR, Hyprland and Windows files

## Old Qt version

The first OrangPlayer, written in C++ and Qt, is on the [qt branch](https://github.com/OrangLT/OrangPlayer/tree/qt).

## License

GPL 3.0 or later, see [LICENSE](LICENSE). The Spotify helper in `spotify` is MIT, see [its license](spotify/LICENSE), and includes a changed copy of librespot-core.

Parts made by others:

- [mpv](https://mpv.io), [FFmpeg](https://ffmpeg.org) and [yt-dlp](https://github.com/yt-dlp/yt-dlp) play and download
- [librespot](https://github.com/librespot-org/librespot) (MIT) plays Spotify, the changed copy of its core is in `spotify/vendor/librespot-core` with its own license
- [ytmusicapi](https://github.com/sigma67/ytmusicapi) (MIT), the YouTube Music helper follows its parsers, license in `crates/orang-ytmusic`
- [glutin-winit](https://github.com/rust-windowing/glutin) (MIT), a changed copy is in `vendor`
- [Inter](https://github.com/rsms/inter) and [Tiny5](https://github.com/Gissio/font_tiny5) fonts (OFL 1.1) and [Lucide](https://lucide.dev) icons (ISC), licenses in `assets`
- What the Windows installer brings along is in [third-party.txt](packaging/windows/third-party.txt)

OrangPlayer is not made or approved by Spotify, YouTube or SoundCloud. The Spotify login uses librespot and is not official.
