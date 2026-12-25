#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: build-app.sh <version> [output-dir] [bin-dir] [arch-label]}"
OUT_DIR="${2:-release-macos}"
BIN_DIR="${3:-target/release}"
ARCH_LABEL="${4:-macos-x64}"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

APP_DIR="${WORK_DIR}/Open Skydive.app"
mkdir -p \
  "${OUT_DIR}" \
  "${APP_DIR}/Contents/MacOS" \
  "${APP_DIR}/Contents/Resources"

install -m 755 "${BIN_DIR}/open-skydive" "${APP_DIR}/Contents/MacOS/open-skydive"
install -m 755 "${BIN_DIR}/skydive" "${APP_DIR}/Contents/MacOS/skydive"
install -m 644 "icons/128x128.png" "${APP_DIR}/Contents/Resources/open-skydive.png"
install -m 644 "LICENSE" "${APP_DIR}/Contents/Resources/LICENSE"

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Open Skydive</string>
  <key>CFBundleExecutable</key>
  <string>open-skydive</string>
  <key>CFBundleIdentifier</key>
  <string>org.openskydive.desktop</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Open Skydive</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key>
  <string>14.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSScreenCaptureUsageDescription</key>
  <string>Open Skydive captures your screen only while you instruct the desktop agent to observe your workspace.</string>
  <key>NSAppleEventsUsageDescription</key>
  <string>Open Skydive uses System Events to focus windows and send approved keyboard or mouse actions.</string>
</dict>
</plist>
EOF

OUT_TAR="${OUT_DIR}/Open-Skydive_${VERSION}_${ARCH_LABEL}.tar.gz"
tar -C "${WORK_DIR}" -czf "${OUT_TAR}" "Open Skydive.app"
ls -lh "${OUT_TAR}"
