#!/bin/bash
# after cargo build --release, install.sh DESTDIR [TARGET_DIR] or install.sh --uninstall DESTDIR
# PREFIX=$HOME/.local installs for one user
set -euo pipefail
remove=; if [ "${1:-}" = --uninstall ]; then remove=1; shift; fi
dest=${1:?destdir}
prefix=${dest%/}${PREFIX:-/usr}
root=$(realpath "$(dirname "$0")/..")
bin=${2:-${CARGO_TARGET_DIR:-$root/target}}/release
desktop=$prefix/share/applications
licenses=$prefix/share/licenses/orangplayer

# a package manager does this itself, so only for a running system
refresh() {
    [ "$dest" = / ] || return 0
    ! command -v update-desktop-database >/dev/null || update-desktop-database -q "$desktop"
    ! command -v gtk-update-icon-cache >/dev/null || gtk-update-icon-cache -qtf "$prefix/share/icons/hicolor" || true
}

if [ -n "$remove" ]; then
    rm -f "$prefix/bin/orangplayer" "$desktop/orangplayer.desktop" "$prefix/share/icons/hicolor/scalable/apps/orangplayer.svg"
    rm -rf "$prefix/lib/orangplayer" "$prefix/share/orangplayer/hyprland" "$licenses"
    # in a home folder the library and the playlists live here too
    rmdir "$prefix/share/orangplayer" 2>/dev/null || true
    refresh
    exit
fi

install -Dm755 "$bin/orangplayer" "$prefix/bin/orangplayer"
install -Dm755 -t "$prefix/lib/orangplayer" "$bin/orang-spotify" "$bin/orang-ytmusic"
install -Dm644 "$root/packaging/orangplayer.desktop" "$desktop/orangplayer.desktop"
install -Dm644 "$root/assets/logo.svg" "$prefix/share/icons/hicolor/scalable/apps/orangplayer.svg"
install -Dm644 -t "$prefix/share/orangplayer/hyprland" "$root"/packaging/hyprland/*
install -Dm644 -t "$licenses" "$root/LICENSE"
install -Dm644 "$root/assets/fonts/OFL.txt" "$licenses/Inter.txt"
install -Dm644 "$root/assets/fonts/OFL-Tiny5.txt" "$licenses/Tiny5.txt"
install -Dm644 "$root/assets/icons/LICENSE" "$licenses/Lucide.txt"
install -Dm644 "$root/crates/orang-ytmusic/LICENSE-ytmusicapi" "$licenses/ytmusicapi.txt"
install -Dm644 "$root/spotify/LICENSE" "$licenses/orang-spotify.txt"
install -Dm644 "$root/spotify/vendor/librespot-core/LICENSE" "$licenses/librespot-core.txt"
install -Dm644 "$root/vendor/glutin-winit/LICENSE" "$licenses/glutin-winit.txt"
# made by release.sh, only builds for other people need it
if [ -f "$bin/rust-libraries.txt" ]; then install -Dm644 -t "$licenses" "$bin/rust-libraries.txt"; fi
refresh
