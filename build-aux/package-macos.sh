#!/bin/sh
# Builds Vocalis.dmg for both Apple Silicon and Intel. Run on a Mac.
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/macos/Vocalis.app
export MACOSX_DEPLOYMENT_TARGET=11.0

rm -rf target/macos
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

for arch in aarch64 x86_64; do
    cargo build --release --locked --target "$arch-apple-darwin"
done
lipo -create -output "$app/Contents/MacOS/vocalis" \
    target/aarch64-apple-darwin/release/vocalis \
    target/x86_64-apple-darwin/release/vocalis

sed "s/@VERSION@/$version/" build-aux/Info.plist > "$app/Contents/Info.plist"
cp data/icons/vocalis.icns "$app/Contents/Resources/"

# Ad-hoc: Apple Silicon refuses to run an unsigned binary at all. It does not
# satisfy Gatekeeper, which needs a paid Developer ID.
codesign --force --sign - "$app"

ln -s /Applications target/macos/Applications
hdiutil create -volname Vocalis -srcfolder target/macos -format UDZO -ov Vocalis.dmg
