#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
target=aarch64-apple-darwin
out="target/$target/release"
dmg=${MINIRUNNER_DMG_PATH:-"$out/MiniRunner-arm64.dmg"}
identity=${APPLE_SIGNING_IDENTITY:--}
profile=""
# A custom build may offer a public identifier after explicit opt-in. Reject credentials,
# paths and malformed profiles before Cargo sees the value.
if [[ -n "${MINIRUNNER_PUBLIC_APP:-}" ]]; then
  public_profile='^[a-zA-Z0-9]([a-zA-Z0-9-]{0,98}[a-zA-Z0-9])?@Iv[a-zA-Z0-9.]{8,62}$'
  if [[ -n "${MINIRUNNER_POOL_APP:-}" || ( "$MINIRUNNER_PUBLIC_APP" != prompt && ! "$MINIRUNNER_PUBLIC_APP" =~ $public_profile ) ]]; then
    echo "For a shared shortcut set only MINIRUNNER_PUBLIC_APP to app-name@public-client-id." >&2
    exit 2
  fi
fi
if [[ -n "${MINIRUNNER_POOL_APP:-}" ]]; then
  team_profile='^[a-zA-Z0-9]([a-zA-Z0-9-]{0,37}[a-zA-Z0-9])?/[a-zA-Z0-9]([a-zA-Z0-9-]{0,98}[a-zA-Z0-9])?(@Iv[a-zA-Z0-9.]{8,62})?$'
  if [[ ! "$MINIRUNNER_POOL_APP" =~ $team_profile ]]; then
    echo "Set MINIRUNNER_POOL_APP to org/app-name or org/app-name@public-client-id." >&2
    exit 2
  fi
fi
if [[ $# -ne 0 ]]; then
  if [[ $# -ne 2 || "$1" != --notarize || -z "${2:-}" || "$2" == -* ]]; then
    echo "Usage: $0 [--notarize KEYCHAIN_PROFILE]" >&2
    exit 2
  fi
  if [[ "$identity" == "-" ]]; then
    echo "Notarization requires an explicit Developer ID Application identity." >&2
    exit 2
  fi
  profile=$2
fi
if [[ "$dmg" != *.dmg || -d "$dmg" || -L "$dmg" ]]; then
  echo "Choose a regular .dmg output path." >&2
  exit 2
fi

cargo build --locked --release --target "$target" -p minirunner-app
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/image/MiniRunner.app"
image="$stage/MiniRunner-arm64.dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$out/minirunner" "$app/Contents/MacOS/"
cp resources/icons/icon.icns "$app/Contents/Resources/"
cp resources/Info.plist "$app/Contents/"
if [[ "$identity" == "-" ]]; then
  codesign --force --options runtime --entitlements resources/MiniRunner.entitlements --sign - "$app"
else
  codesign --force --timestamp --options runtime --entitlements resources/MiniRunner.entitlements --sign "$identity" "$app"
fi
codesign --verify --deep --strict "$app"
ln -s /Applications "$stage/image/Applications"
# Include the same mode selection guide in every edition.
cp output/pdf/MiniRunner-Modes.ko.pdf "$stage/image/"
if diskutil image create from --help 2>&1 | grep -q 'diskutil image create from'; then
  diskutil image create from --volumeName MiniRunner --format UDZO "$stage/image" "$image"
else
  hdiutil create -fs HFS+ -volname MiniRunner -srcfolder "$stage/image" -format UDZO "$image"
fi
if [[ "$identity" != "-" ]]; then
  codesign --timestamp --sign "$identity" "$image"
  codesign --verify --strict "$image"
fi

# Upload only through the explicit local command. A Keychain profile keeps
# credentials out of the repository, arguments and build logs.
if [[ -n "$profile" ]]; then
  for item in "$app" "$image"; do
    if ! codesign --display --verbose=4 "$item" 2>&1 | grep -q '^Authority=Developer ID Application:'; then
      echo "Expected a Developer ID Application signature. Nothing was uploaded." >&2
      exit 1
    fi
  done
  xcrun notarytool submit "$image" --keychain-profile "$profile" --wait --output-format plist > "$stage/result.plist"
  submission=$(plutil -extract id raw -o - "$stage/result.plist")
  status=$(plutil -extract status raw -o - "$stage/result.plist")
  echo "Notarization $submission · $status"
  if [[ "$status" != Accepted ]]; then
    echo "Review the notarytool log for this submission before distributing." >&2
    exit 1
  fi
  xcrun stapler staple "$image"
  xcrun stapler validate "$image"
  spctl --assess --type open --context context:primary-signature "$image"
fi
hdiutil verify "$image"
mv -f "$image" "$dmg"
echo "Created $dmg"
