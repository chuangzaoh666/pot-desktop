#!/usr/bin/env bash
# Build a portable AppImage from the release binary.
#
#   scripts/build-appimage.sh
#
# Output: dist/pot-rust_<version>_<arch>.AppImage and its .sha256 file.
# Environment:
#   ARCH                 target architecture (default: x86_64)
#   APPIMAGETOOL         path to appimagetool (default: dist/appimagetool-<arch>.AppImage)
#   APPIMAGETOOL_URL     download URL used when APPIMAGETOOL is missing
#   SKIP_BUILD=1         reuse an existing target/release/pot_translate
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
ARCH=${ARCH:-x86_64}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
[ -n "$VERSION" ] || { echo "cannot read version from Cargo.toml" >&2; exit 1; }

DIST="$ROOT/dist"
APPDIR="$DIST/AppDir"
OUT="$DIST/pot-rust_${VERSION}_${ARCH}.AppImage"
TOOL=${APPIMAGETOOL:-$DIST/appimagetool-${ARCH}.AppImage}
TOOL_URL=${APPIMAGETOOL_URL:-https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${ARCH}.AppImage}

mkdir -p "$DIST"
rm -rf "$APPDIR"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
    (cd "$ROOT" && cargo build --release --locked)
fi

BIN="$ROOT/target/release/pot_translate"
[ -x "$BIN" ] || { echo "missing $BIN (run cargo build --release)" >&2; exit 1; }

install -Dm755 "$BIN" "$APPDIR/usr/bin/pot_translate"
strip --strip-unneeded "$APPDIR/usr/bin/pot_translate" 2>/dev/null || true

install -Dm644 "$ROOT/assets/pot-rs.desktop" "$APPDIR/usr/share/applications/pot-rs.desktop"
install -Dm644 "$ROOT/assets/pot-rs.png" "$APPDIR/usr/share/icons/hicolor/512x512/apps/pot-rs.png"
# appimagetool looks for the desktop file and icon in the AppDir root as well.
install -Dm644 "$ROOT/assets/pot-rs.desktop" "$APPDIR/pot-rs.desktop"
install -Dm644 "$ROOT/assets/pot-rs.png" "$APPDIR/pot-rs.png"
install -Dm644 "$ROOT/LICENSE" "$APPDIR/usr/share/licenses/pot-rs/LICENSE"
install -Dm755 "$ROOT/assets/AppRun" "$APPDIR/AppRun"

if [ ! -x "$TOOL" ]; then
    echo "downloading appimagetool from $TOOL_URL"
    curl -fsSL "$TOOL_URL" -o "$TOOL"
    chmod +x "$TOOL"
fi

rm -f "$OUT" "$OUT.sha256"
# The runner has no FUSE; extract the tool instead of mounting it.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$ARCH" "$TOOL" --no-appstream "$APPDIR" "$OUT"

(cd "$DIST" && sha256sum "$(basename "$OUT")" > "$(basename "$OUT").sha256")
echo "built $OUT"
