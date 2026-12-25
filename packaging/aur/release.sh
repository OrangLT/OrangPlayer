#!/bin/bash
# libmpv comes from the mpv package, so it fits the system ffmpeg
set -euo pipefail
ver=${1:?version}
root=$(realpath "$(dirname "$0")/../..")
work=${WORK:-/tmp/orangplayer-release}
mkdir -p "$work"
cd "$work"

rm -rf stage
# panic messages would carry the builders home folder
export RUSTFLAGS="--remap-path-prefix=$HOME=/build" CFLAGS="-ffile-prefix-map=$HOME=/build"
(cd "$root" && cargo fetch --locked && cargo build --release --frozen --workspace && cargo test --release --frozen --workspace)
"$root/packaging/licenses.py" x86_64-unknown-linux-gnu > "${CARGO_TARGET_DIR:-$root/target}/release/rust-libraries.txt"
"$root/packaging/install.sh" "$work/stage"
tar -C stage -c --zstd --owner=0 --group=0 -f orangplayer-$ver-x86_64.tar.zst usr
sum=$(sha256sum orangplayer-$ver-x86_64.tar.zst | cut -d' ' -f1)
# arch moves to a new openssl now and then, the package has to ask for the one in the programs
ssl=$(objdump -p stage/usr/lib/orangplayer/orang-ytmusic | sed -n 's/.*NEEDED *libssl.so.//p')
cd "$root/packaging/aur"
sed -i "s/^pkgver=.*/pkgver=$ver/; s/^pkgrel=.*/pkgrel=1/; s/libssl.so=[0-9]*-64/libssl.so=${ssl:?}-64/; s/^sha256sums=.*/sha256sums=('$sum')/" PKGBUILD
# a build box has no makepkg.conf, and only these two are needed
makepkg --config <(printf 'PKGEXT=.pkg.tar\nSRCEXT=.src.tar\n') --printsrcinfo > .SRCINFO
echo "$work/orangplayer-$ver-x86_64.tar.zst $sum"
