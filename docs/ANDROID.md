# Open Skydive for Android (ARM64 & x86_64)

Open Skydive ships native Pure-Rust builds for **Android 8.0–16 (API 26–35+)** on both **ARM64 (`aarch64-linux-android` / `arm64-v8a`)** and **x86_64 (`x86_64-linux-android` / Android Emulators & x86 tablets)** — with zero Node.js, zero WebView bloat, and hardware-backed Android Keystore encryption.

---

## Release Artifacts

Every official GitHub Release publishes four Android artifacts (all verified in `SHA256SUMS.txt`):

| Artifact | Purpose |
|---|---|
| `Open-Skydive_<version>_android.apk` | Universal signed APK bundling native `MainActivity`, `SkydiveAccessibilityService`, hardware Keystore AES-256-GCM bridge, and pure-Rust `arm64-v8a` + `x86_64` engines |
| `open-skydive-<version>-android-arm64-termux.tar.gz` | Ready-to-install Termux CLI archive (`skydive` + `install-termux.sh` + `LICENSE`) |
| `skydive-<version>-android-arm64` | Standalone statically-linked-friendly ELF binary for ARM64 Android shells / Termux / ADB |
| `skydive-<version>-android-x64` | Standalone ELF binary for x86_64 Android emulators & Chromebooks |

---

## Option 1: Install the Signed Android APK

1. Download `Open-Skydive_<version>_android.apk` from [GitHub Releases](https://github.com/Jihoo125/skydive/releases).
2. Install on your device:
   - **Directly on phone/tablet:** Tap the downloaded `.apk` in Files and allow installing from your browser/files app.
   - **From Windows / Linux / macOS via Open Skydive CLI:**
     ```bash
     skydive android install-apk Open-Skydive_0.8.10_android.apk
     ```
     *(or standard `adb install -r Open-Skydive_0.8.10_android.apk`)*
3. Open **Open Skydive** on Android:
   - Tap **+ Endpoint** to add any OpenAI, Anthropic, Gemini, OpenAI-compatible, or local `llama.cpp` endpoint. Your API key is wrapped using **Android Keystore (`AES/GCM/NoPadding`)** and stored via Open Skydive's fail-closed `AES-256-GCM` credential vault — never in plaintext.
   - Tap **Access.** to enable **Open Skydive Touch & UI Agent** in Android Accessibility Settings (password fields are automatically redacted).
   - Enter any natural-language instruction, toggle **Dry Run** if you want to preview the plan safely first, and tap **Run Task** (or tap the red **STOP** button anytime to cancel immediately).

---

## Option 2: Install in Termux (`skydive` CLI)

```bash
tar -xzf open-skydive-0.8.10-android-arm64-termux.tar.gz
cd open-skydive-0.8.10-android-arm64
./install-termux.sh

# Optional helpers for local OCR and clipboard support inside Termux:
pkg install tesseract termux-api

skydive doctor
```

> **Credential Storage Note:** In standalone Termux shells without the APK host, provide a 32-byte key via `OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY` (64 hex chars or 32-byte base64) to unlock encrypted credential storage, or pass API keys at runtime via `--api-key-env` / local endpoints without API keys. Open Skydive strictly fails closed and never silently saves API keys in plaintext.

---

## Option 3: Control an Android Device from Desktop (`skydive android`)

Connect any Android device via USB or Wireless Debugging (`adb`), then use the built-in ADB bridge from Windows, Linux, or macOS:

```bash
# List connected Android devices
skydive android devices

# Capture a PNG screenshot directly from the device
skydive android screenshot --out phone.png

# Inspect the password-redacted Accessibility / UIAutomator element tree
skydive android ui --json

# Dispatch touch gestures or Android hardware keys
skydive android tap 540 1200
skydive android swipe 540 1600 540 500 280
skydive android key Home
```

Use `--serial <device-id>` on any subcommand when multiple devices or emulators are attached.

---

## Building Android Binaries & Signed APKs From Source

Prerequisites on Linux (or GitHub Actions `ubuntu-22.04`):
- **Rust stable** with `aarch64-linux-android` and `x86_64-linux-android` targets (`rustup target add aarch64-linux-android x86_64-linux-android`)
- **Android NDK** (`$ANDROID_NDK_HOME`)
- **Android SDK** (`$ANDROID_SDK_ROOT` with `build-tools` + `platforms/android-*`) and **JDK 11–21** (`javac`, `keytool`) — **no Gradle required!**

```bash
TOOLCHAIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$TOOLCHAIN:$PATH"

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android28-clang"
export CC_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android28-clang"
export AR_aarch64_linux_android="$TOOLCHAIN/llvm-ar"
export RANLIB_aarch64_linux_android="$TOOLCHAIN/llvm-ranlib"

export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$TOOLCHAIN/x86_64-linux-android28-clang"
export CC_x86_64_linux_android="$TOOLCHAIN/x86_64-linux-android28-clang"
export AR_x86_64_linux_android="$TOOLCHAIN/llvm-ar"
export RANLIB_x86_64_linux_android="$TOOLCHAIN/llvm-ranlib"

# 1. Cross-compile pure-Rust engine binaries
cargo build --release --bin skydive --target aarch64-linux-android
cargo build --release --bin skydive --target x86_64-linux-android

# 2. Build & sign Universal APK + Termux bundle
bash packaging/android/build-apk.sh 0.8.10 release-android \
  target/aarch64-linux-android/release/skydive \
  target/x86_64-linux-android/release/skydive

bash packaging/android/build-termux.sh 0.8.10 release-android \
  target/aarch64-linux-android/release/skydive
```

To sign with your own release keystore instead of an ephemeral CI certificate, export `ANDROID_KEYSTORE_PATH`, `ANDROID_KEY_ALIAS`, `ANDROID_KEYSTORE_PASS`, and `ANDROID_KEY_PASS` before running `packaging/android/build-apk.sh`.
