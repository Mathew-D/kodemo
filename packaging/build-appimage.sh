#!/usr/bin/env bash
# Build a portable Kodemo AppImage.
#
# Set APPIMAGETOOL to an appimagetool binary if it is not on PATH, for example:
#   APPIMAGETOOL=/tmp/appimagetool packaging/build-appimage.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"
case "$ARCH" in
    x86_64) APPIMAGE_ARCH=x86_64 ;;
    aarch64) APPIMAGE_ARCH=aarch64 ;;
    *) echo "Unsupported AppImage architecture: $ARCH" >&2; exit 1 ;;
esac
TOOL="${APPIMAGETOOL:-appimagetool}"
if ! command -v "$TOOL" >/dev/null 2>&1 && [ ! -x "$TOOL" ]; then
    echo "appimagetool was not found. Set APPIMAGETOOL=/path/to/appimagetool." >&2
    exit 1
fi

cargo build --release --offline --bins
APPDIR="$ROOT/target/Kodemo.AppDir"
rm -rf "$APPDIR"
install -d "$APPDIR/usr/bin" "$APPDIR/usr/lib/kodemo" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor/256x256/apps"
install -m 0755 target/release/Kodemo "$APPDIR/usr/bin/Kodemo"
ln -sf Kodemo "$APPDIR/usr/bin/kodemo"
install -m 0755 target/release/Kodemo-WebView "$APPDIR/usr/lib/kodemo/Kodemo-WebView"
LLAMA_DIR="$HOME/.local/share/kodemo/llama"
if [ ! -x "$LLAMA_DIR/llama-server" ] && [ -x "$ROOT/target/deb-root/usr/lib/kodemo/llama/llama-server" ]; then
    LLAMA_DIR="$ROOT/target/deb-root/usr/lib/kodemo/llama"
fi
if [ -x "$LLAMA_DIR/llama-server" ]; then
    install -d "$APPDIR/usr/lib/kodemo/llama"
    cp -a "$LLAMA_DIR/." "$APPDIR/usr/lib/kodemo/llama/"
fi
install -m 0644 packaging/icons/kodemo-256.png "$APPDIR/kodemo.png"
install -m 0644 packaging/icons/kodemo-256.png "$APPDIR/.DirIcon"
install -m 0644 packaging/icons/kodemo-256.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/kodemo.png"
install -m 0644 packaging/debian/kodemo.desktop "$APPDIR/kodemo.desktop"
install -m 0644 packaging/debian/kodemo.desktop "$APPDIR/usr/share/applications/kodemo.desktop"
install -m 0644 LICENSE "$APPDIR/LICENSE"

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"
export KODEMO_WEBVIEW_HELPER="$HERE/usr/lib/kodemo/Kodemo-WebView"
if [ -x "$HERE/usr/lib/kodemo/llama/llama-server" ]; then
    export KODEMO_LLAMA_SERVER="$HERE/usr/lib/kodemo/llama/llama-server"
fi
exec "$HERE/usr/bin/Kodemo" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

OUTPUT="$ROOT/target/Kodemo-$VERSION-$APPIMAGE_ARCH.AppImage"
ARCH="$APPIMAGE_ARCH" "$TOOL" --no-appstream "$APPDIR" "$OUTPUT"
echo "Wrote $OUTPUT"
