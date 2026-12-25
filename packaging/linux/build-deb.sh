#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: build-deb.sh <version> [output-dir]}"
OUT_DIR="${2:-release-linux}"
PKG_ROOT="$(mktemp -d)"
trap 'rm -rf "$PKG_ROOT"' EXIT

mkdir -p \
  "$OUT_DIR" \
  "$PKG_ROOT/DEBIAN" \
  "$PKG_ROOT/usr/bin" \
  "$PKG_ROOT/usr/share/applications" \
  "$PKG_ROOT/usr/share/icons/hicolor/128x128/apps"

install -m 755 target/release/open-skydive "$PKG_ROOT/usr/bin/open-skydive"
install -m 755 target/release/skydive "$PKG_ROOT/usr/bin/skydive"
install -m 644 icons/128x128.png "$PKG_ROOT/usr/share/icons/hicolor/128x128/apps/open-skydive.png"

cat > "$PKG_ROOT/usr/share/applications/open-skydive.desktop" <<'EOF'
[Desktop Entry]
Name=Open Skydive
Comment=Independent open-source pure-Rust AI desktop agent
Exec=/usr/bin/open-skydive
Icon=open-skydive
Terminal=false
Type=Application
Categories=Utility;Development;
StartupNotify=true
EOF
chmod 644 "$PKG_ROOT/usr/share/applications/open-skydive.desktop"

INSTALLED_KB="$(du -sk "$PKG_ROOT/usr" | awk '{print $1}')"

cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: open-skydive
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Maintainer: Jihoo Lee <jihoo.lee@jihoo125.it.kr>
Homepage: https://github.com/Jihoo125/skydive
Depends: libc6, libgl1, libxkbcommon0
Recommends: scrot | grim, xdotool | ydotool, wmctrl, tesseract-ocr, libsecret-tools, xclip | wl-clipboard
Description: Independent open-source pure-Rust AI desktop agent (GUI + CLI)
 Open Skydive lets you observe, understand, and control your desktop using
 natural-language instructions powered by any compatible AI endpoint or
 optional on-demand local llama.cpp vision models.
EOF
chmod 644 "$PKG_ROOT/DEBIAN/control"

DEB_PATH="${OUT_DIR}/open-skydive_${VERSION}_amd64.deb"
dpkg-deb --build --root-owner-group "$PKG_ROOT" "$DEB_PATH"
ls -lh "$DEB_PATH"
