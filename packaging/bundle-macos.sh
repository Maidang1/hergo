#!/usr/bin/env bash
# Assemble a macOS herdr-ui.app bundle embedding a sidecar `hc` (herdr-core) binary
# into Contents/Helpers/hc, matching `herdr_core_client::resolve_hc_binary`.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${OUT_DIR:-$ROOT_DIR/dist}"
APP_NAME="${APP_NAME:-herdr-ui.app}"
BUNDLE_ID="${BUNDLE_ID:-dev.hergo.ui}"
VERSION="${VERSION:-0.1.0}"
PROFILE="release"
SKIP_BUILD=0
BUILD_DMG=0
HC_BIN_ARG="${HC_BIN:-}"

usage() {
  cat <<'EOF'
Usage: packaging/bundle-macos.sh [options]

Options:
  --debug            Bundle target/debug/herdr-ui instead of release
  --skip-build       Do not run cargo build before bundling
  --dmg              Create compressed DMG, .app.tar.gz, and SHA256SUMS
  --version <ver>    Bundle version string (default: 0.1.0)
  --hc-bin <path>    Path to prebuilt `hc` / `herdr-core` binary
  --out-dir <dir>    Output directory (default: ./dist)
  -h, --help         Show this help text
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug)
      PROFILE="debug"
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --dmg)
      BUILD_DMG=1
      shift
      ;;
    --version)
      VERSION="${2:?missing value for --version}"
      shift 2
      ;;
    --hc-bin)
      HC_BIN_ARG="${2:?missing value for --hc-bin}"
      shift 2
      ;;
    --out-dir)
      OUT_DIR="${2:?missing value for --out-dir}"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

resolve_hc() {
  if [[ -n "$HC_BIN_ARG" ]]; then
    if [[ -x "$HC_BIN_ARG" ]]; then
      echo "$HC_BIN_ARG"
      return 0
    fi
    echo "Specified --hc-bin is not executable: $HC_BIN_ARG" >&2
    return 1
  fi
  for candidate in \
    "${HERDR_CORE_BIN:-}" \
    "$HOME/.local/bin/hc" \
    "$HOME/.local/bin/herdr-core" \
    "$(command -v hc 2>/dev/null || true)" \
    "$(command -v herdr-core 2>/dev/null || true)"; do
    if [[ -n "$candidate" && -x "$candidate" ]]; then
      echo "$candidate"
      return 0
    fi
  done
  echo "Could not locate sidecar \`hc\` binary. Pass --hc-bin <path> or set HC_BIN." >&2
  return 1
}

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  if [[ "$PROFILE" == "release" ]]; then
    cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml" --bin herdr-ui
  else
    cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --bin herdr-ui
  fi
fi

BIN_PATH="$ROOT_DIR/target/$PROFILE/herdr-ui"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Binary not found at $BIN_PATH" >&2
  exit 1
fi

HC_PATH="$(resolve_hc)"

APP_DIR="$OUT_DIR/$APP_NAME"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
HELPERS_DIR="$CONTENTS_DIR/Helpers"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$HELPERS_DIR" "$RESOURCES_DIR"

cp "$BIN_PATH" "$MACOS_DIR/herdr-ui"
chmod +x "$MACOS_DIR/herdr-ui"

cp "$HC_PATH" "$HELPERS_DIR/hc"
chmod +x "$HELPERS_DIR/hc"

ICON_PNG="$ROOT_DIR/assets/app/icon.png"
ICON_PLIST_ENTRY=""
if [[ -f "$ICON_PNG" ]]; then
  cp "$ICON_PNG" "$RESOURCES_DIR/icon.png"
  if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
    ICONSET_DIR="$(mktemp -d)/herdr-ui.iconset"
    mkdir -p "$ICONSET_DIR"
    for size in 16 32 128 256 512; do
      sips -z "$size" "$size" "$ICON_PNG" --out "$ICONSET_DIR/icon_${size}x${size}.png" >/dev/null
      double=$((size * 2))
      sips -z "$double" "$double" "$ICON_PNG" --out "$ICONSET_DIR/icon_${size}x${size}@2x.png" >/dev/null
    done
    if iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/herdr-ui.icns" >/dev/null 2>&1; then
      ICON_PLIST_ENTRY="<key>CFBundleIconFile</key><string>herdr-ui</string>"
    fi
    rm -rf "$(dirname "$ICONSET_DIR")"
  fi
fi

cat >"$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Herdr UI</string>
  <key>CFBundleExecutable</key>
  <string>herdr-ui</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Herdr UI</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$VERSION</string>
  <key>CFBundleVersion</key>
  <string>$VERSION</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  $ICON_PLIST_ENTRY
</dict>
</plist>
EOF

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DIR"
fi

echo "Assembled $APP_DIR (sidecar hc from $HC_PATH)"

if [[ "$BUILD_DMG" -eq 1 ]]; then
  ARCH="$(uname -m)"
  DMG_NAME="Herdr-UI-${VERSION}-macos-${ARCH}.dmg"
  TAR_NAME="Herdr-UI-${VERSION}-macos-${ARCH}.app.tar.gz"
  SUMS_NAME="Herdr-UI-${VERSION}-macos-${ARCH}-SHA256SUMS"
  DMG_PATH="$OUT_DIR/$DMG_NAME"
  TAR_PATH="$OUT_DIR/$TAR_NAME"

  rm -f "$DMG_PATH" "$TAR_PATH" "$OUT_DIR/$SUMS_NAME"

  DMG_STAGE="$(mktemp -d)"
  trap 'rm -rf "$DMG_STAGE"' EXIT
  cp -R "$APP_DIR" "$DMG_STAGE/$APP_NAME"
  ln -s /Applications "$DMG_STAGE/Applications"

  hdiutil create -volname "Herdr UI" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"
  tar -czf "$TAR_PATH" -C "$OUT_DIR" "$APP_NAME"

  (
    cd "$OUT_DIR"
    shasum -a 256 "$DMG_NAME" "$TAR_NAME" >"$SUMS_NAME"
  )

  echo "Packaged $DMG_PATH, $TAR_PATH, and $OUT_DIR/$SUMS_NAME"
fi
