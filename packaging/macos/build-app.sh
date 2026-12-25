#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: build-app.sh <version> [output-dir] [bin-dir] [arch-label]}"
OUT_DIR="${2:-release-macos}"
BIN_DIR="${3:-target/release}"
ARCH_LABEL="${4:-macos-arm64}"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

# ---------------------------------------------------------------------------
# 1. Build standalone signed Open Skydive.app bundle
# ---------------------------------------------------------------------------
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

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "${APP_DIR}"
fi

OUT_APP_TAR="${OUT_DIR}/Open-Skydive_${VERSION}_${ARCH_LABEL}.tar.gz"
tar -C "${WORK_DIR}" -czf "${OUT_APP_TAR}" "Open Skydive.app"
ls -lh "${OUT_APP_TAR}"

# ---------------------------------------------------------------------------
# 2. Build AMFI-safe ad-hoc signed Open Skydive Installer.app bundle
#    (pristine Mach-O open-skydive-setup + SHA-256-verified installer-payload.skydinst)
# ---------------------------------------------------------------------------
if [ -x "${BIN_DIR}/open-skydive-setup" ]; then
  STAGE_DIR="${WORK_DIR}/stage-payload"
  INSTALLER_APP="${WORK_DIR}/Open Skydive Installer.app"
  mkdir -p \
    "${STAGE_DIR}" \
    "${INSTALLER_APP}/Contents/MacOS" \
    "${INSTALLER_APP}/Contents/Resources"

  install -m 755 "${BIN_DIR}/open-skydive" "${STAGE_DIR}/open-skydive"
  install -m 755 "${BIN_DIR}/skydive" "${STAGE_DIR}/skydive"
  install -m 644 "icons/128x128.png" "${STAGE_DIR}/open-skydive.png"
  install -m 644 "LICENSE" "${STAGE_DIR}/LICENSE"

  install -m 755 "${BIN_DIR}/open-skydive-setup" "${INSTALLER_APP}/Contents/MacOS/open-skydive-setup"
  "${BIN_DIR}/open-skydive-setup" --pack-payload \
    --payload-dir "${STAGE_DIR}" \
    --set-version "${VERSION}" \
    --out "${INSTALLER_APP}/Contents/Resources/installer-payload.skydinst"
  install -m 644 "icons/128x128.png" "${INSTALLER_APP}/Contents/Resources/open-skydive.png"

  cat > "${INSTALLER_APP}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Open Skydive Installer</string>
  <key>CFBundleExecutable</key>
  <string>open-skydive-setup</string>
  <key>CFBundleIdentifier</key>
  <string>org.openskydive.installer</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Open Skydive Installer</string>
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
</dict>
</plist>
EOF

  if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "${INSTALLER_APP}"
    codesign --verify --deep --strict "${INSTALLER_APP}"
  fi

  # Live E2E installer verification directly against the signed macOS .app bundle
  SETUP_BIN="${INSTALLER_APP}/Contents/MacOS/open-skydive-setup"
  "${SETUP_BIN}" --verify
  SMOKE_DIR="${WORK_DIR}/smoke-install"
  "${SETUP_BIN}" --install --silent --no-os-register --no-path --dir "${SMOKE_DIR}"
  "${SETUP_BIN}" --check-install --dir "${SMOKE_DIR}"
  "${SETUP_BIN}" --uninstall --silent --no-os-register --dir "${SMOKE_DIR}"

  OUT_INST_TAR="${OUT_DIR}/Open-Skydive_${VERSION}_${ARCH_LABEL}-installer.tar.gz"
  tar -C "${WORK_DIR}" -czf "${OUT_INST_TAR}" "Open Skydive Installer.app"
  ls -lh "${OUT_INST_TAR}"
fi
