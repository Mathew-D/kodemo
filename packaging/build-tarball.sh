#!/usr/bin/env bash
# Build a portable Kodemo .tar.gz for Linux.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"
NAME="kodemo-$VERSION-linux-$ARCH"
STAGE="$ROOT/target/tar-root/$NAME"

cargo build --release --offline --bins
rm -rf "$ROOT/target/tar-root"
install -d "$STAGE/assets"
install -m 0755 target/release/Kodemo "$STAGE/Kodemo"
ln -sf Kodemo "$STAGE/kodemo"
install -m 0755 target/release/Kodemo-WebView "$STAGE/Kodemo-WebView"
install -m 0644 README.md LICENSE "$STAGE/"
install -m 0644 packaging/debian/kodemo.desktop "$STAGE/kodemo.desktop"
install -m 0644 packaging/icons/kodemo-256.png "$STAGE/kodemo.png"
install -m 0644 assets/kodemi-jump.png "$STAGE/assets/kodemi-jump.png"
LLAMA_DIR="$HOME/.local/share/kodemo/llama"
if [ ! -x "$LLAMA_DIR/llama-server" ] && [ -x "$ROOT/target/deb-root/usr/lib/kodemo/llama/llama-server" ]; then
    LLAMA_DIR="$ROOT/target/deb-root/usr/lib/kodemo/llama"
fi
if [ -d "$LLAMA_DIR" ]; then
    install -d "$STAGE/llama"
    cp -a "$LLAMA_DIR/." "$STAGE/llama/"
fi

ARCHIVE="$ROOT/target/$NAME.tar.gz"
tar -C "$ROOT/target/tar-root" -czf "$ARCHIVE" "$NAME"
echo "Wrote $ARCHIVE"
