#!/bin/sh
# Builds Vocalis-x86_64.AppImage. Build on the oldest distro you want to support:
# the result needs a glibc at least as new as the one it was built against.
set -eu
cd "$(dirname "$0")/.."

appdir=target/AppDir
tool=${APPIMAGETOOL:-appimagetool}

cargo build --release --locked
rm -rf "$appdir"
install -Dm755 target/release/vocalis "$appdir/usr/bin/vocalis"
install -Dm644 data/co.dumitres.Vocalis.desktop "$appdir/usr/share/applications/co.dumitres.Vocalis.desktop"
install -Dm644 data/co.dumitres.Vocalis.metainfo.xml "$appdir/usr/share/metainfo/co.dumitres.Vocalis.appdata.xml"
cp -r data/icons/hicolor "$appdir/usr/share/icons/"
ln -s usr/share/applications/co.dumitres.Vocalis.desktop "$appdir/"
ln -s usr/share/icons/hicolor/scalable/apps/co.dumitres.Vocalis.svg "$appdir/"
ln -s usr/bin/vocalis "$appdir/AppRun"

# No libraries are bundled. PipeWire's client library has to match the daemon
# the user runs, and the rest (xcb, xkbcommon) are on every desktop.
ARCH=x86_64 "$tool" --no-appstream "$appdir" Vocalis-x86_64.AppImage
