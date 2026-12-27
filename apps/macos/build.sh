#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --locked -p audnext-desktop --release
app=build/macos/Audnext.app
icons=build/macos/Audnext.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
cp apps/assets/Glass/*.png apps/assets/Audnext.png apps/assets/Brand.png apps/assets/Bay.jpg apps/assets/Coast.jpg "$app/Contents/Resources/"
mkdir -p "$app/Contents/Resources/Controls"
cp apps/assets/Controls/*.png "$app/Contents/Resources/Controls/"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" apps/assets/Audnext.png --out "$icons/icon_${size}x${size}.png" >/dev/null
  sips -z "$((2*size))" "$((2*size))" apps/assets/Audnext.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Audnext.icns"
cp apps/macos/Info.plist "$app/Contents/"
plutil -lint "$app/Contents/Info.plist"
xcrun swiftc -swift-version 5 -parse-as-library -O \
  -target "$(uname -m)-apple-macosx${MACOSX_DEPLOYMENT_TARGET}" \
  -import-objc-header include/audnext.h apps/macos/*.swift \
  "${CARGO_TARGET_DIR:-target}/release/libaudnext_desktop.a" \
  -framework AppKit -framework WebKit -framework MediaPlayer -framework CoreAudio -framework AudioToolbox -framework CoreFoundation -framework Security -framework SystemConfiguration \
  -o "$app/Contents/MacOS/Audnext"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
