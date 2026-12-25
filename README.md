# OrangPlayer (Qt)

The first OrangPlayer, written in C++ and QML with Qt 6 and libmpv. It stays here for people who want to read it or build on it. New work happens on the [main branch](https://github.com/OrangLT/OrangPlayer/tree/main), which is written in Rust.

It plays your own files and streams YouTube, YouTube Music, SoundCloud and Spotify, with synced lyrics, skins, a visualizer and listening together.

## Build on Linux

You need Qt 6.5 or newer (base, declarative, svg, websockets), mpv, TagLib, libpulse, CMake, Ninja and Cargo.

```bash
cargo build --release --locked --manifest-path spotify/Cargo.toml
cmake -B build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build
./build/orangplayer
```

Streaming uses `yt-dlp` and `ffmpeg`. The YouTube Music account also needs `python-ytmusicapi`.

## Folders

- `src` and `qml`: the app
- `skins`: the skins that come with it
- `spotify`: the Spotify helper, built on librespot
- `tools`: the YouTube Music helper
- `relay`: the small server for listening together

## License

GPL 3.0, see [LICENSE](LICENSE). The icons are from [Lucide](https://lucide.dev) and the font is Inter, their licenses are in `assets`. The Spotify helper is MIT and includes a changed copy of librespot-core.
