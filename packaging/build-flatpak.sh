#!/usr/bin/env bash
# Build Kodemo's Flatpak from the release binaries.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(flatpak --default-arch)"
BUILD="$ROOT/target/flatpak-build"
REPO="$ROOT/target/flatpak-repo"
OUTPUT="$ROOT/target/Kodemo-$VERSION-$ARCH.flatpak"

cargo build --release --offline --bins
# The manifest bundles the runtime already staged by build-deb.sh.
if [ ! -x "$ROOT/target/deb-root/usr/lib/kodemo/llama/llama-server" ]; then
    ./packaging/build-deb.sh >/dev/null
fi

flatpak run org.flatpak.Builder \
    --user \
    --force-clean \
    --arch="$ARCH" \
    --repo="$REPO" \
    "$BUILD" \
    packaging/flatpak/io.github.miguel04685.Kodemo.yml

flatpak build-bundle "$REPO" "$OUTPUT" io.github.miguel04685.Kodemo
echo "Wrote $OUTPUT"
