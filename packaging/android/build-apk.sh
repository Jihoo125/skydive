#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: build-apk.sh <version> <out-dir> <arm64-bin> [x64-bin]}"
OUT_DIR="${2:?Usage: build-apk.sh <version> <out-dir> <arm64-bin> [x64-bin]}"
ARM64_BIN="${3:?Usage: build-apk.sh <version> <out-dir> <arm64-bin> [x64-bin]}"
X64_BIN="${4:-}"

if [ ! -f "$ARM64_BIN" ]; then
  echo "ERROR: ARM64 engine binary not found: $ARM64_BIN" >&2
  exit 1
fi

SDK_ROOT="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-/usr/local/lib/android/sdk}}"
if [ ! -d "$SDK_ROOT" ]; then
  echo "ERROR: Android SDK not found (set ANDROID_SDK_ROOT or ANDROID_HOME)" >&2
  exit 1
fi

BUILD_TOOLS_DIR="$(find "$SDK_ROOT/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)"
PLATFORM_DIR="$(find "$SDK_ROOT/platforms" -mindepth 1 -maxdepth 1 -type d -name 'android-*' | sort -V | tail -n 1)"
ANDROID_JAR="${PLATFORM_DIR}/android.jar"

if [ -z "$BUILD_TOOLS_DIR" ] || [ ! -f "$ANDROID_JAR" ]; then
  echo "ERROR: Android build-tools or android.jar missing under $SDK_ROOT" >&2
  exit 1
fi

AAPT2="${BUILD_TOOLS_DIR}/aapt2"
D8="${BUILD_TOOLS_DIR}/d8"
ZIPALIGN="${BUILD_TOOLS_DIR}/zipalign"
APKSIGNER="${BUILD_TOOLS_DIR}/apksigner"

# Compute monotonic integer versionCode from SemVer (MAJOR*10000 + MINOR*100 + PATCH)
CLEAN_VER="${VERSION#v}"
IFS='.' read -r V_MAJ V_MIN V_PAT _ <<< "${CLEAN_VER%%-*}"
VERSION_CODE=$(( ${V_MAJ:-0} * 10000 + ${V_MIN:-0} * 100 + ${V_PAT:-0} ))
if [ "$VERSION_CODE" -lt 1 ]; then
  VERSION_CODE=1
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

mkdir -p \
  "$OUT_DIR" \
  "$WORK_DIR/res/mipmap-xxhdpi" \
  "$WORK_DIR/res/mipmap-xxxhdpi" \
  "$WORK_DIR/gen" \
  "$WORK_DIR/classes" \
  "$WORK_DIR/dex" \
  "$WORK_DIR/stage/lib/arm64-v8a"

cp -R packaging/android/res/* "$WORK_DIR/res/"
cp icons/128x128.png "$WORK_DIR/res/mipmap-xxhdpi/ic_launcher.png"
if [ -f "icons/128x128@2x.png" ]; then
  cp "icons/128x128@2x.png" "$WORK_DIR/res/mipmap-xxxhdpi/ic_launcher.png"
fi

sed -e "s/@VERSION_NAME@/${CLEAN_VER}/g" \
    -e "s/@VERSION_CODE@/${VERSION_CODE}/g" \
    packaging/android/AndroidManifest.xml > "$WORK_DIR/AndroidManifest.xml"

echo "[1/6] Compiling Android resources with aapt2..."
"$AAPT2" compile --dir "$WORK_DIR/res" -o "$WORK_DIR/resources.zip"
"$AAPT2" link \
  -o "$WORK_DIR/unsigned.apk" \
  -I "$ANDROID_JAR" \
  --manifest "$WORK_DIR/AndroidManifest.xml" \
  --java "$WORK_DIR/gen" \
  --auto-add-overlay \
  "$WORK_DIR/resources.zip"

echo "[2/6] Compiling native Android Java host & Accessibility Service..."
JAVA_FILES=()
while IFS= read -r jf; do
  JAVA_FILES+=("$jf")
done < <(find packaging/android/java "$WORK_DIR/gen" -name '*.java')

javac -source 1.8 -target 1.8 -Xlint:-options \
  -classpath "$ANDROID_JAR" \
  -d "$WORK_DIR/classes" \
  "${JAVA_FILES[@]}"

echo "[3/6] Converting JVM bytecode to classes.dex with d8..."
CLASS_FILES=()
while IFS= read -r cf; do
  CLASS_FILES+=("$cf")
done < <(find "$WORK_DIR/classes" -name '*.class')

"$D8" --min-api 26 --lib "$ANDROID_JAR" --output "$WORK_DIR/dex" "${CLASS_FILES[@]}"

echo "[4/6] Embedding pure-Rust native binaries into APK (lib/<abi>/libskydive_engine.so)..."
cp "$WORK_DIR/dex/classes.dex" "$WORK_DIR/stage/classes.dex"
install -m 755 "$ARM64_BIN" "$WORK_DIR/stage/lib/arm64-v8a/libskydive_engine.so"
if [ -n "$X64_BIN" ] && [ -f "$X64_BIN" ]; then
  mkdir -p "$WORK_DIR/stage/lib/x86_64"
  install -m 755 "$X64_BIN" "$WORK_DIR/stage/lib/x86_64/libskydive_engine.so"
fi

(
  cd "$WORK_DIR/stage"
  zip -q -u "$WORK_DIR/unsigned.apk" classes.dex
  zip -q -u -0 -r "$WORK_DIR/unsigned.apk" lib
)

echo "[5/6] Aligning APK with zipalign..."
"$ZIPALIGN" -f -p 4 "$WORK_DIR/unsigned.apk" "$WORK_DIR/aligned.apk"

echo "[6/6] Signing & verifying APK with apksigner..."
APK_OUT="${OUT_DIR}/Open-Skydive_${CLEAN_VER}_android.apk"
if [ -n "${ANDROID_KEYSTORE_PATH:-}" ] && [ -f "${ANDROID_KEYSTORE_PATH}" ]; then
  "$APKSIGNER" sign \
    --ks "$ANDROID_KEYSTORE_PATH" \
    --ks-key-alias "${ANDROID_KEY_ALIAS:-openskydive}" \
    --ks-pass "env:ANDROID_KEYSTORE_PASS" \
    --key-pass "env:ANDROID_KEY_PASS" \
    --out "$APK_OUT" \
    "$WORK_DIR/aligned.apk"
else
  EPHEMERAL_KS="$WORK_DIR/openskydive-ephemeral.p12"
  EPHEMERAL_PASS="openskydive-ci-signing"
  keytool -genkeypair \
    -v \
    -storetype PKCS12 \
    -keystore "$EPHEMERAL_KS" \
    -storepass "$EPHEMERAL_PASS" \
    -alias openskydive \
    -keyalg RSA \
    -keysize 2048 \
    -validity 3650 \
    -dname "CN=Open Skydive, O=Open Skydive Contributors, C=US" >/dev/null 2>&1
  "$APKSIGNER" sign \
    --ks "$EPHEMERAL_KS" \
    --ks-type PKCS12 \
    --ks-key-alias openskydive \
    --ks-pass "pass:${EPHEMERAL_PASS}" \
    --out "$APK_OUT" \
    "$WORK_DIR/aligned.apk"
fi

"$APKSIGNER" verify --verbose "$APK_OUT"
ls -lh "$APK_OUT"
