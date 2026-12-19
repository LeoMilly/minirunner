#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
target=aarch64-apple-darwin
cargo build --locked --release --target "$target" -p minirunner-app
out="target/$target/release"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/MiniRunner.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$out/minirunner" "$app/Contents/MacOS/"
cp resources/icons/icon.icns "$app/Contents/Resources/"
cp resources/Info.plist "$app/Contents/"
identity=${APPLE_SIGNING_IDENTITY:--}
codesign --force --options runtime --sign "$identity" "$app"
codesign --verify --strict "$app"
ln -s /Applications "$stage/Applications"
hdiutil create -ov -fs HFS+ -volname MiniRunner -srcfolder "$stage" -format UDZO "$out/MiniRunner-arm64.dmg"
