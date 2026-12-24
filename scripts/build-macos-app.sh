#!/usr/bin/env bash
set -euo pipefail

# Builds dist/LangFlip.app, a universal (Apple Silicon + Intel) menu bar app, and
# dist/LangFlip-macos.dmg. Run on macOS with rustup and the Xcode Command Line Tools.
#
# The app gets an ad-hoc signature by default. macOS ties the Accessibility permission
# to that exact build, so every rebuild needs the permission again. Set
# CODESIGN_IDENTITY to a certificate name to keep the permission across rebuilds.

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: this script must run on macOS" >&2
  exit 1
fi

export MACOSX_DEPLOYMENT_TARGET=11.0
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
APP="dist/LangFlip.app"
DMG="dist/LangFlip-macos.dmg"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"

BINARIES=()
for target in "${TARGETS[@]}"; do
  rustup target add "${target}"
  cargo build --release --locked --target "${target}" -p langflip-app
  BINARIES+=("target/${target}/release/langflip")
done

rm -rf "${APP}" "${DMG}"
mkdir -p "${APP}/Contents/MacOS" "${APP}/Contents/Resources"
cp crates/langflip-app/LangFlip.icns "${APP}/Contents/Resources/"
lipo -create -output "${APP}/Contents/MacOS/langflip" "${BINARIES[@]}"

cat > "${APP}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>langflip</string>
    <key>CFBundleIconFile</key>
    <string>LangFlip</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.bodman.langflip</string>
    <key>CFBundleName</key>
    <string>LangFlip</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>${MACOSX_DEPLOYMENT_TARGET}</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST
plutil -lint "${APP}/Contents/Info.plist"

codesign --force --sign "${CODESIGN_IDENTITY:--}" "${APP}"
codesign --verify --strict "${APP}"

STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT
ditto "${APP}" "${STAGE}/LangFlip.app"
ln -s /Applications "${STAGE}/Applications"
# hdiutil sometimes fails with "Resource busy" while macOS scans the new files.
for attempt in 1 2 3; do
  hdiutil create -quiet -ov -volname LangFlip -srcfolder "${STAGE}" -fs HFS+ -format UDZO "${DMG}" && break
  [[ "${attempt}" -lt 3 ]] || exit 1
  sleep 3
done
hdiutil verify -quiet "${DMG}"
echo "Built ${APP} and ${DMG} (version ${VERSION})"
