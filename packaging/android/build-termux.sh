#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: build-termux.sh <version> <out-dir> <arm64-bin>}"
OUT_DIR="${2:?Usage: build-termux.sh <version> <out-dir> <arm64-bin>}"
ARM64_BIN="${3:?Usage: build-termux.sh <version> <out-dir> <arm64-bin>}"

if [ ! -f "$ARM64_BIN" ]; then
  echo "ERROR: ARM64 binary not found: $ARM64_BIN" >&2
  exit 1
fi

CLEAN_VER="${VERSION#v}"
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

PKG_DIR="$STAGE_DIR/open-skydive-${CLEAN_VER}-android-arm64"
mkdir -p "$OUT_DIR" "$PKG_DIR"

install -m 755 "$ARM64_BIN" "$PKG_DIR/skydive"
cp LICENSE "$PKG_DIR/LICENSE"

cat > "$PKG_DIR/install-termux.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
TARGET_DIR="${PREFIX:-/data/data/com.termux/files/usr}/bin"
mkdir -p "$TARGET_DIR"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
install -m 755 "$SCRIPT_DIR/skydive" "$TARGET_DIR/skydive"
echo "Installed Open Skydive CLI to $TARGET_DIR/skydive"
"$TARGET_DIR/skydive" --version
EOF
chmod 755 "$PKG_DIR/install-termux.sh"

TAR_OUT="${OUT_DIR}/open-skydive-${CLEAN_VER}-android-arm64-termux.tar.gz"
tar -C "$STAGE_DIR" -czf "$TAR_OUT" "open-skydive-${CLEAN_VER}-android-arm64"
ls -lh "$TAR_OUT"
