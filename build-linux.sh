#!/usr/bin/env bash
# Builds RustWisp on Linux (Wayland & X11), packages dist/rustwisp-linux.tar.gz,
# and optionally installs binary + Logo 03 icons + .desktop entry locally (--install).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

VERSION="$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)"
: "${VERSION:?Missing RustWisp version}"
echo "Building RustWisp v${VERSION} (release, native GPUI + HD webcam + libopus VoIP, zero WebView)..."
cargo build --locked --release --features voip-camera,voip-opus

BIN="$SCRIPT_DIR/target/release/rustwisp"
if [[ ! -f "$BIN" ]]; then
    echo "Expected binary not found at $BIN" >&2
    exit 1
fi

DIST_DIR="$SCRIPT_DIR/dist"
STAGE="$DIST_DIR/rustwisp-linux"
rm -rf "$STAGE"
mkdir -p "$STAGE/icons/256x256" "$STAGE/icons/512x512" "$STAGE/icons/scalable"

cp "$BIN" "$STAGE/rustwisp"
cp "$SCRIPT_DIR/installer/rustwisp.desktop" "$STAGE/rustwisp.desktop"
cp "$SCRIPT_DIR/assets/rustwisp.png" "$STAGE/icons/256x256/rustwisp.png"
cp "$SCRIPT_DIR/assets/rustwisp_512.png" "$STAGE/icons/512x512/rustwisp.png"
cp "$SCRIPT_DIR/assets/rustwisp.svg" "$STAGE/icons/scalable/rustwisp.svg"

tar -czf "$DIST_DIR/rustwisp-linux.tar.gz" -C "$DIST_DIR" rustwisp-linux
echo "Linux bundle ready: $DIST_DIR/rustwisp-linux.tar.gz"

if [[ "${1:-}" == "--install" ]]; then
    mkdir -p "$HOME/.local/bin" \
        "$HOME/.local/share/applications" \
        "$HOME/.local/share/icons/hicolor/256x256/apps" \
        "$HOME/.local/share/icons/hicolor/512x512/apps" \
        "$HOME/.local/share/icons/hicolor/scalable/apps"
    install -m 755 "$BIN" "$HOME/.local/bin/rustwisp"
    install -m 644 "$SCRIPT_DIR/assets/rustwisp.png" "$HOME/.local/share/icons/hicolor/256x256/apps/rustwisp.png"
    install -m 644 "$SCRIPT_DIR/assets/rustwisp_512.png" "$HOME/.local/share/icons/hicolor/512x512/apps/rustwisp.png"
    install -m 644 "$SCRIPT_DIR/assets/rustwisp.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/rustwisp.svg"
    sed "s|^Exec=rustwisp|Exec=$HOME/.local/bin/rustwisp|" "$SCRIPT_DIR/installer/rustwisp.desktop" \
        > "$HOME/.local/share/applications/rustwisp.desktop"
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$HOME/.local/share/applications" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" || true
    echo "Installed RustWisp to ~/.local/bin/rustwisp + desktop launcher & Logo 03 icons."
fi
