#!/bin/bash
# Local release-path checks. No real credentials, network, signing or app execution.
set -euo pipefail
cd "$(dirname "$0")/.."
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir -p bin scripts resources/icons target/aarch64-apple-darwin/release
cp "$OLDPWD/scripts/package-macos.sh" scripts/
touch resources/{Info.plist,MiniRunner.entitlements,icons/icon.icns} target/aarch64-apple-darwin/release/minirunner
export MINIRUNNER_DMG_PATH="$scratch/output.dmg" TEST_LOG="$scratch/calls"
export PATH="$scratch/bin:/usr/bin:/bin"
cat > bin/stub <<'STUB'
#!/bin/bash
set -eu
echo "${0##*/} $*" >> "$TEST_LOG"
case "${0##*/} $1" in
  "diskutil image") exit 1 ;;
  "hdiutil create") echo new > "${!#}" ;;
  "codesign --display") echo "Authority=${TEST_AUTHORITY:-Developer ID Application: Test}" >&2 ;;
  "xcrun notarytool")
    [[ "$2" == submit && "$4" == --keychain-profile && "$5" == test-profile ]]
    printf '<plist version="1.0"><dict><key>id</key><string>test-id</string><key>status</key><string>%s</string></dict></plist>' "$TEST_STATUS"
    ;;
  "xcrun stapler") [[ "$2" != validate || "$TEST_STATUS" == Accepted ]] ;;
  "spctl --assess") [[ "${FAIL_ASSESS:-0}" == 0 ]] ;;
esac
STUB
chmod +x bin/stub
for tool in cargo diskutil hdiutil codesign xcrun spctl; do ln -s stub "bin/$tool"; done
package() {
  : > "$TEST_LOG"
  echo previous > "$MINIRUNNER_DMG_PATH"
  bash scripts/package-macos.sh "$@" > "$scratch/log" 2>&1
}
reject() {
  if package --notarize test-profile; then echo "Unexpected success" >&2; exit 1; fi
  grep -qx previous "$MINIRUNNER_DMG_PATH"
}
absent() {
  if grep -q "$1" "$TEST_LOG"; then echo "Unexpected call to $1" >&2; exit 1; fi
}
export APPLE_SIGNING_IDENTITY=- TEST_STATUS=Accepted
package
absent xcrun
reject
absent xcrun
export APPLE_SIGNING_IDENTITY=fixture
package
absent xcrun
TEST_AUTHORITY="Apple Development" reject
absent xcrun
TEST_STATUS=Invalid reject
absent stapler
FAIL_ASSESS=1 reject
package --notarize test-profile
grep -qx new "$MINIRUNNER_DMG_PATH"
grep -q 'xcrun stapler validate' "$TEST_LOG"
grep -q 'spctl --assess' "$TEST_LOG"
echo "7 packaging scenarios passed"
