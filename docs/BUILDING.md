# Building & Packaging Open Skydive (100% Pure Rust)

This guide provides a reproducible process for building, testing, and packaging Open Skydive on **Windows 10/11 x64**, **Linux x64**, **macOS 14–27 (Apple Silicon & Intel)**, and **Android (ARM64 & x86_64)** with **zero Node.js, zero npm, zero Gradle, and zero WebView dependencies**.

## Windows 10/11 x64 Prerequisites

1. **Windows 10 (1903+) or Windows 11 x64**
2. **Visual Studio 2019 / 2022 Build Tools** with:
   - *Desktop development with C++* (`Microsoft.VisualStudio.Component.VC.Tools.x86.x64`)
   - *Windows 10 or Windows 11 SDK* (including UCRT libraries)
3. **Rust Toolchain** (`stable-x86_64-pc-windows-msvc`, Rust 1.78+): [https://rustup.rs](https://rustup.rs)
4. **Python 3** *(optional, only needed if regenerating app icons via `scripts/generate_icons.py`)*
*(No NSIS, no WiX, no Node.js, and no WebView2 SDK required — Open Skydive packages its own pure-Rust self-extracting installer!)*

### Helper Script for MSVC + Windows SDK Environment

If you have multiple Visual Studio instances installed, use `scripts/with-msvc.ps1`, which locates `vcvars64.bat`, configures Windows SDK UCRT paths, and adds `%USERPROFILE%\.cargo\bin` to `PATH`.

### Windows Step-by-Step Build & Package

```powershell
# 1. Run all Rust unit + mocked HTTP/SSE integration tests (no API keys required)
.\scripts\with-msvc.ps1 cargo test --workspace

# 2. Launch the pure-Rust egui GUI directly
.\scripts\with-msvc.ps1 cargo run --bin open-skydive

# 3. Run the skydive CLI directly
.\scripts\with-msvc.ps1 cargo run --bin skydive -- doctor

# 4. Build optimized release GUI, CLI & Custom Installer stub binaries
.\scripts\with-msvc.ps1 cargo build --release --bins

# 5. Pack single-file SHA-256-verified Pure-Rust Custom Installer (.exe)
mkdir stage-win
copy target\release\open-skydive.exe, target\release\skydive.exe, icons\icon.ico, LICENSE stage-win\
.\target\release\open-skydive-setup.exe --pack --payload-dir stage-win --set-version 0.7.16 --out Open-Skydive_0.7.16_x64-setup.exe
.\Open-Skydive_0.7.16_x64-setup.exe --verify
```

### Windows Release Artifacts

- Pure-Rust Self-Extracting Custom Installer (Fluent GUI + Built-in Uninstaller/Repair + Win32 COM shortcuts + Registry + PATH): `Open-Skydive_<version>_x64-setup.exe`
- Pure-Rust Portable GUI executable: `target/release/open-skydive.exe`
- Pure-Rust Standalone CLI executable: `target/release/skydive.exe`

---

## Linux x64 (Ubuntu / Debian) Build & Package

Open Skydive requires **no WebKitGTK, no GTK3, and no Node.js** — only minimal OpenGL/X11/Wayland headers for `eframe`/`egui` plus standard runtime desktop utilities.

```bash
# 1. Install minimal pure-Rust build dependencies + desktop automation runtime tools
sudo apt-get update
sudo apt-get install -y \
  build-essential pkg-config libssl-dev libxdo-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libgl1-mesa-dev dpkg-dev \
  scrot xdotool wmctrl xclip tesseract-ocr libsecret-tools

# 2. Run full Rust unit + mocked integration test suite
cargo test --workspace

# 3. Build optimized release GUI & CLI binaries
cargo build --release --bins

# 4. Pack Pure-Rust Linux self-extracting installer + native Debian/Ubuntu .deb
mkdir -p stage-linux
cp target/release/open-skydive target/release/skydive LICENSE stage-linux/
cp icons/128x128.png stage-linux/open-skydive.png
./target/release/open-skydive-setup --pack --payload-dir stage-linux --set-version 0.8.0 --out open-skydive-0.8.0-linux-x64-setup
bash packaging/linux/build-deb.sh 0.8.0 release-linux
```

---

## Building on macOS 14 Sonoma / 15 Sequoia / 26 Tahoe / 27 (Apple Silicon & Intel)

Prerequisites: macOS 14+, Xcode Command Line Tools (`xcode-select --install`), and Rust stable (`aarch64-apple-darwin` or `x86_64-apple-darwin`). Zero Node.js or Homebrew build dependencies required!

`packaging/macos/build-app.sh` automatically packages and ad-hoc signs both `Open Skydive.app` and `Open Skydive Installer.app` (using a standalone SHA-256-verified `.skydinst` resource container so Apple Silicon Mach-O signatures remain AMFI-compliant on macOS 14–27).

```bash
export MACOSX_DEPLOYMENT_TARGET=14.0

# Apple Silicon (M1–M4+, macOS 14/15/26/27):
cargo test --workspace --target aarch64-apple-darwin
cargo build --release --bins --target aarch64-apple-darwin
bash packaging/macos/build-app.sh 0.8.3 release-macos target/aarch64-apple-darwin/release macos-arm64

# Intel Mac (x86_64, macOS 14/15/26):
cargo test --workspace --target x86_64-apple-darwin
cargo build --release --bins --target x86_64-apple-darwin
bash packaging/macos/build-app.sh 0.8.10 release-macos target/x86_64-apple-darwin/release macos-x64
```

---

## Building for Android (ARM64 & x86_64 — Signed APK & Termux)

Prerequisites: Rust stable (`aarch64-linux-android` & `x86_64-linux-android` targets), Android NDK (`$ANDROID_NDK_HOME`), Android SDK (`$ANDROID_SDK_ROOT` `build-tools` + `platforms`), and JDK 11–21 (`javac`, `keytool`). No Gradle or Node.js required!

```bash
TOOLCHAIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android28-clang"
export CC_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android28-clang"
export AR_aarch64_linux_android="$TOOLCHAIN/llvm-ar"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$TOOLCHAIN/x86_64-linux-android28-clang"
export CC_x86_64_linux_android="$TOOLCHAIN/x86_64-linux-android28-clang"
export AR_x86_64_linux_android="$TOOLCHAIN/llvm-ar"

cargo build --release --bin skydive --target aarch64-linux-android
cargo build --release --bin skydive --target x86_64-linux-android

bash packaging/android/build-apk.sh 0.8.10 release-android \
  target/aarch64-linux-android/release/skydive \
  target/x86_64-linux-android/release/skydive
bash packaging/android/build-termux.sh 0.8.10 release-android \
  target/aarch64-linux-android/release/skydive
```

See [docs/ANDROID.md](ANDROID.md) for APK installation, Accessibility Service setup, Termux CLI usage, and `skydive android` ADB control.

---

## Regenerating App Icons

```powershell
python scripts/generate_icons.py
```

This regenerates `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`, and multi-resolution `icon.ico` inside `icons/`.
