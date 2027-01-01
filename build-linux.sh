#!/usr/bin/env bash
set -euo pipefail

echo "=== Grid Linux / Bazzite Builder ==="
echo "Checking dependencies (gtk3, webkit2gtk-4.1, rustc/cargo)..."

if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust/Cargo not found. On Bazzite, run inside a Fedora toolbox/distrobox:"
    echo "  toolbox enter   # or distrobox enter"
    echo "  sudo dnf install -y rust cargo gtk3-devel webkit2gtk4.1-devel libsoup3-devel pkg-config"
    exit 1
fi

if ! pkg-config --exists webkit2gtk-4.1 gtk+-3.0; then
    echo "Missing GTK3 / WebKit2GTK 4.1 dev libraries."
    echo "On Fedora / Bazzite toolbox run:"
    echo "  sudo dnf install -y gtk3-devel webkit2gtk4.1-devel libsoup3-devel pkg-config"
    exit 1
fi

echo "Building Grid browser (release)..."
cargo build --release --bin grid

echo "Building Grid all-in-one setup (release)..."
cargo build --release --bin grid-setup

mkdir -p dist
cp target/release/grid-setup dist/GridSetup-linux-x86_64
chmod +x dist/GridSetup-linux-x86_64

PKG_DIR="dist/grid-linux-pkg"
rm -rf "$PKG_DIR"
mkdir -p "$PKG_DIR"
cp target/release/grid "$PKG_DIR/grid"
cp target/release/grid-setup "$PKG_DIR/GridSetup"
cp assets/icon.png "$PKG_DIR/icon.png"
chmod +x "$PKG_DIR/grid" "$PKG_DIR/GridSetup"
tar -czf dist/Grid-linux-x86_64.tar.gz -C "$PKG_DIR" .
rm -rf "$PKG_DIR"

LEGACY_DIR="dist/pacbrowse-linux-pkg"
rm -rf "$LEGACY_DIR"
mkdir -p "$LEGACY_DIR"
cp target/release/grid "$LEGACY_DIR/pacbrowse"
cp assets/icon.png "$LEGACY_DIR/icon.png"
chmod +x "$LEGACY_DIR/pacbrowse"
tar -czf dist/PacBrowse-linux-x86_64.tar.gz -C "$LEGACY_DIR" .
rm -rf "$LEGACY_DIR"

echo ""
echo "Done! Linux artifacts created:"
echo "  dist/GridSetup-linux-x86_64       (all-in-one GUI installer)"
echo "  dist/Grid-linux-x86_64.tar.gz     (portable archive)"
echo "  dist/PacBrowse-linux-x86_64.tar.gz (v0.5.1 legacy auto-update archive)"
