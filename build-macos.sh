#!/usr/bin/env bash
# Builds RustWisp on macOS (Apple Silicon & Intel), creates dist/RustWisp.app with Logo 03 .icns,
# and packages dist/RustWisp-macOS.dmg when hdiutil is available.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

VERSION="$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)"
: "${VERSION:?Missing RustWisp version}"
echo "Building RustWisp v${VERSION} for macOS (release, native GPUI/Metal + HD webcam + libopus VoIP, zero WebView)..."
cargo build --locked --release --features voip-camera,voip-opus

BIN="$SCRIPT_DIR/target/release/rustwisp"
if [[ ! -f "$BIN" ]]; then
    echo "Expected binary not found at $BIN" >&2
    exit 1
fi

DIST_DIR="$SCRIPT_DIR/dist"
APP_BUNDLE="$DIST_DIR/RustWisp.app"
rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN" "$APP_BUNDLE/Contents/MacOS/rustwisp"
chmod +x "$APP_BUNDLE/Contents/MacOS/rustwisp"
cp "$SCRIPT_DIR/installer/Info.plist" "$APP_BUNDLE/Contents/Info.plist"
cp "$SCRIPT_DIR/assets/rustwisp.icns" "$APP_BUNDLE/Contents/Resources/rustwisp.icns"

if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$APP_BUNDLE" || true
fi
echo "macOS app bundle ready: $APP_BUNDLE"

if command -v hdiutil >/dev/null 2>&1; then
    DMG_PATH="$DIST_DIR/RustWisp-macOS.dmg"
    rm -f "$DMG_PATH"
    hdiutil create -volname "RustWisp" -srcfolder "$APP_BUNDLE" -ov -format UDZO "$DMG_PATH"
    echo "macOS DMG ready: $DMG_PATH"
fi
