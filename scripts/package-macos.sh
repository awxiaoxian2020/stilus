#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

APP_NAME="Stilus"
VERSION=$(sed -nE 's/^version = "(.*)"$/\1/p' Cargo.toml | head -n1)
IDENTITY="${CODESIGN_IDENTITY:--}"
DIST="dist"
BUILD="build"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: this script must run on macOS" >&2
  exit 1
fi

for target in aarch64-apple-darwin x86_64-apple-darwin; do
  if ! rustup target list --installed | grep -qx "$target"; then
    echo "info: installing Rust target $target"
    rustup target add "$target"
  fi
done

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  cargo build --release --locked --target aarch64-apple-darwin
  cargo build --release --locked --target x86_64-apple-darwin
fi

APP="$BUILD/$APP_NAME.app"
ICONSET="$BUILD/$APP_NAME.iconset"
rm -rf "$APP" "$ICONSET" "$BUILD/dmg"
mkdir -p "$DIST" "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ICONSET"

lipo -create \
  target/aarch64-apple-darwin/release/stilus \
  target/x86_64-apple-darwin/release/stilus \
  -output "$APP/Contents/MacOS/stilus"
chmod +x "$APP/Contents/MacOS/stilus"

cp LICENSE README.md README.zh-CN.md "$APP/Contents/Resources/"
cp -R assets/licenses "$APP/Contents/Resources/licenses"
if [[ -f THIRD_PARTY_NOTICES.txt ]]; then
  cp THIRD_PARTY_NOTICES.txt "$APP/Contents/Resources/licenses/"
fi
sed "s/__VERSION__/$VERSION/g" assets/macos/Info.plist > "$APP/Contents/Info.plist"

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/icons/stilus-1024.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" assets/icons/stilus-1024.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

codesign --force --sign "$IDENTITY" "$APP"
codesign --verify --deep --strict "$APP"

ZIP="$DIST/stilus-$VERSION-macos-universal.zip"
rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"

STAGE="$BUILD/dmg"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"

DMG="$DIST/stilus-$VERSION-macos-universal.dmg"
rm -f "$DMG"
hdiutil create -volname "$APP_NAME $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null

echo "Created:"
echo "  $DMG"
echo "  $ZIP"