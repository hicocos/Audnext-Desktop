#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --locked -p audnext-desktop --release
app=build/macos/Audnext.app
mkdir -p "$app/Contents/MacOS"
cp apps/macos/Info.plist "$app/Contents/"
plutil -lint "$app/Contents/Info.plist"
xcrun swiftc -swift-version 5 -parse-as-library -O \
  -target "$(uname -m)-apple-macosx${MACOSX_DEPLOYMENT_TARGET}" \
  -import-objc-header include/audnext.h apps/macos/*.swift \
  "${CARGO_TARGET_DIR:-target}/release/libaudnext_desktop.a" \
  -framework AppKit -framework CoreAudio -framework AudioToolbox -framework CoreFoundation -framework Security -framework SystemConfiguration \
  -o "$app/Contents/MacOS/Audnext"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
