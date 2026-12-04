#!/usr/bin/env bash
# Build the AppImage and install it as the user's local copy.
#
#   scripts/install-appimage.sh
#
# The file name stays the same on every build, so Gear Lever keeps managing the
# same AppImage and the desktop entry / autostart entry never change. The first
# time, register it once with:
#
#   gearlever --integrate ~/AppImages/pot-rust.appimage -y
#
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
DEST=${POT_APPIMAGE:-$HOME/AppImages/pot-rust.appimage}

"$ROOT/scripts/build-appimage.sh"

SRC="$ROOT/dist/pot-rust_${VERSION}_x86_64.AppImage"
[ -f "$SRC" ] || { echo "missing $SRC" >&2; exit 1; }

install -Dm755 "$SRC" "$DEST"
cp -f "$SRC.sha256" "$DEST.sha256"
echo "installed $DEST (version $VERSION)"
