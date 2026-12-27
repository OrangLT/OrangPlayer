#!/bin/bash
# build.sh 2.0.0, needs mingw-w64-gcc, 7z, curl, python, wine and xvfb-run
# WORK is the build folder, QUEUE a command that runs the heavy steps
set -euo pipefail
ver=${1:?version}
root=$(realpath "$(dirname "$0")/../..")
win=$root/packaging/windows
work=${WORK:-$HOME/build/orangplayer-win}
read -ra queue <<<"${QUEUE:-}"

rustup=1.29.4 rust=1.97.1 target=x86_64-pc-windows-gnu
mpvbuild=20261021 mpvdev=mpv-dev-x86_64-20261021-git-e471496c56 ffmpeg=ffmpeg-x86_64-git-9a861e968
electron=43.10.1 qjs=0.19.0 inno=6.7.3

have=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")
[ "$have" = "$ver" ] || echo "note: Cargo.toml says $have, thats what the app will show"

mkdir -p "$work/dl"
cd "$work"
# a new version above needs its new sha256 here too
sums="
dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13  rustup-init
efc719eff3dc5954b4a5efc800632808bcec01cc9034940dd14e5eb7fe9ea633  $mpvdev.7z
fc9c135b799b410ffc78517f428904c299bc64cd8144f21f63f84fcd8c35ea19  $ffmpeg.7z
ff9986831bf094c492caa2cfc34c0a8a769841f0973866f23f24388b8041c15a  electron-v$electron-win32-x64.zip
b1315b129faab4fd7fa466946289f33446917476e86cbb5ad523124318e6628c  qjs-windows-x86_64.exe
9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732  innosetup-$inno.exe
"
fetch() {
    local name=${1##*/}
    [ -s "dl/$name" ] || { curl -sSfL --retry 3 -o "dl/$name.part" "$1" && mv "dl/$name.part" "dl/$name"; }
    (cd dl && grep "  $name\$" <<<"$sums" | sha256sum --quiet -c -) || { echo "dl/$name is not the file we expect"; exit 1; }
}
gh=https://github.com

if [ ! -x rustup/toolchains/$rust-x86_64-unknown-linux-gnu/bin/rustc ]; then
    fetch https://static.rust-lang.org/rustup/archive/$rustup/x86_64-unknown-linux-gnu/rustup-init
    chmod +x dl/rustup-init
    export RUSTUP_HOME=$work/rustup
    CARGO_HOME=$work/cargo-rustup dl/rustup-init -y --no-modify-path --profile minimal --default-toolchain none
    CARGO_HOME=$work/cargo-rustup cargo-rustup/bin/rustup toolchain install $rust --profile minimal --target $target
fi
if [ ! -f mpv/libmpv-2.dll ]; then
    fetch $gh/shinchiro/mpv-winbuild-cmake/releases/download/$mpvbuild/$mpvdev.7z
    7z x -y -ompv dl/$mpvdev.7z >/dev/null
fi
# angle draws opengl through direct3d, electron ships a fresh build of it
if [ ! -f angle/vulkan-1.dll ]; then
    zip=electron-v$electron-win32-x64.zip
    fetch $gh/electron/electron/releases/download/v$electron/$zip
    7z e -y -oangle dl/$zip libEGL.dll libGLESv2.dll vulkan-1.dll >/dev/null
    rm dl/$zip
fi
fetch $gh/shinchiro/mpv-winbuild-cmake/releases/download/$mpvbuild/$ffmpeg.7z
fetch $gh/quickjs-ng/quickjs/releases/download/v$qjs/qjs-windows-x86_64.exe
[ -s dl/yt-dlp_win.zip ] || curl -sSfL --retry 3 -o dl/yt-dlp_win.zip $gh/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip
curl -sSfL $gh/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS -o dl/yt-dlp.sums
(cd dl && grep ' yt-dlp_win.zip$' yt-dlp.sums | sha256sum -c -) || { echo "yt-dlp is old or broken, delete dl/yt-dlp_win.zip"; exit 1; }

# the queue copies finished programs to bin-out
if [ ${#queue[@]} -gt 0 ]; then
    bins=$root/bin-out
else
    export CARGO_TARGET_DIR=$work/target
    bins=$CARGO_TARGET_DIR/$target/release
fi
(
    cd "$root"
    export RUSTUP_HOME=$work/rustup PATH=$work/rustup/toolchains/$rust-x86_64-unknown-linux-gnu/bin:$PATH
    export MPV_DIR=$work/mpv CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
    # panic messages would carry the builders home folder
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="--remap-path-prefix=$HOME=/build"
    "${queue[@]}" cargo build --release --target $target -j"${JOBS:-2}" --workspace
)

rm -rf stage
mkdir stage
cp "$bins"/{orangplayer,orang-spotify,orang-ytmusic}.exe mpv/libmpv-2.dll angle/{libEGL,libGLESv2,vulkan-1}.dll stage/
# the single exe unpacks itself on every start, the folder is 3 s faster
7z x -y -ostage/yt-dlp dl/yt-dlp_win.zip >/dev/null
# solving youtubes puzzle takes 20 s on a weak pc, the player asks for it only when its needed
echo "--no-js-runtimes" > stage/yt-dlp/yt-dlp.conf
cp dl/qjs-windows-x86_64.exe stage/qjs.exe
7z x -y -ostage dl/$ffmpeg.7z ffmpeg.exe >/dev/null
cp "$root/LICENSE" stage/LICENSE.txt
cp "$win/third-party.txt" stage/
mkdir stage/licenses
cp "$root/assets/fonts/OFL.txt" stage/licenses/Inter.txt
cp "$root/assets/fonts/OFL-Tiny5.txt" stage/licenses/Tiny5.txt
cp "$root/assets/icons/LICENSE" stage/licenses/Lucide.txt
cp "$root/spotify/LICENSE" stage/licenses/orang-spotify.txt
cp "$root/crates/orang-ytmusic/LICENSE-ytmusicapi" stage/licenses/ytmusicapi.txt
PATH=$work/rustup/toolchains/$rust-x86_64-unknown-linux-gnu/bin:$PATH "$root/packaging/licenses.py" $target > stage/licenses/rust-libraries.txt

# a dll that nobody ships would only be noticed on a users pc
for exe in stage/*.{exe,dll}; do
    for dll in $(x86_64-w64-mingw32-objdump -p "$exe" | sed -n 's/^\s*DLL Name: //p'); do
        case ${dll,,} in lib*|vulkan*) [ -f "stage/$dll" ] || { echo "$exe needs $dll"; exit 1; } ;; esac
    done
done

types() {
    local id=$1 name=$2 e
    shift 2
    local p="Root: HKA; Subkey: \"Software\\Classes"
    echo "$p\\$id\"; ValueType: string; ValueData: \"{cm:$name}\"; Flags: uninsdeletekey; Tasks: filetypes"
    echo "$p\\$id\\DefaultIcon\"; ValueType: string; ValueData: \"{app}\\orangplayer.exe,0\"; Tasks: filetypes"
    echo "$p\\$id\\shell\\open\\command\"; ValueType: string; ValueData: \"\"\"{app}\\orangplayer.exe\"\" \"\"%1\"\"\"; Tasks: filetypes"
    for e; do
        echo "$p\\Applications\\orangplayer.exe\\SupportedTypes\"; ValueName: \".$e\"; ValueType: string; ValueData: \"\""
        echo "$p\\.$e\\OpenWithProgids\"; ValueName: \"$id\"; ValueType: string; ValueData: \"\"; Flags: uninsdeletevalue; Tasks: filetypes"
        echo "Root: HKA; Subkey: \"Software\\OrangLT\\OrangPlayer\\Capabilities\\FileAssociations\"; ValueName: \".$e\"; ValueType: string; ValueData: \"$id\"; Tasks: filetypes"
    done
}
{
    types OrangPlayer.Audio AudioFile mp3 flac ogg oga opus m4a aac wav wv ape aiff mka wma
    types OrangPlayer.Video VideoFile mp4 mkv webm avi mov m4v wmv mpg
    types OrangPlayer.Playlist ListFile m3u m3u8 pls
} > filetypes.iss

# wine would add menu entries and file types to the real home
export WINEPREFIX=$work/wine-inno WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml,winemenubuilder.exe="
inwine=(env -u XDG_DATA_HOME -u XDG_CONFIG_HOME "HOME=$work/wine-home" nice -n 19)
mkdir -p "$work/wine-home"
if [ ! -f "$WINEPREFIX/drive_c/inno/ISCC.exe" ]; then
    fetch $gh/jrsoftware/issrc/releases/download/is-${inno//./_}/innosetup-$inno.exe
    "${inwine[@]}" xvfb-run -a wine dl/innosetup-$inno.exe /VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER '/DIR=C:\inno' >/dev/null 2>&1
    wineserver -w
fi
"${queue[@]}" "${inwine[@]}" wine "$WINEPREFIX/drive_c/inno/ISCC.exe" /Q "/DVersion=$ver" "/DStage=Z:${work//\//\\}\\stage" \
    "/DFileTypes=Z:${work//\//\\}\\filetypes.iss" "/OZ:${work//\//\\}" "Z:${win//\//\\}\\orangplayer.iss"
wineserver -k || true

setup=$work/OrangPlayer-$ver-setup.exe
sha=$(sha256sum "$setup" | cut -d' ' -f1)
rm -rf winget
mkdir winget
for f in "$win"/winget/*.yaml; do
    sed "s/@VERSION@/$ver/g; s/@SHA256@/${sha^^}/g; s/@DATE@/$(date +%F)/" "$f" > "winget/$(basename "$f")"
done
ls -la "$setup"
echo "$sha"
