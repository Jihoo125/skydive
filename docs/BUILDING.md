# Building & Packaging Open Skydive on Windows

This guide provides a reproducible process for building, testing, and packaging Open Skydive on Windows 10/11 x64.

## Prerequisites

1. **Windows 10 (1903+) or Windows 11 x64**
2. **Visual Studio 2019 / 2022 Build Tools** with:
   - *Desktop development with C++* (`Microsoft.VisualStudio.Component.VC.Tools.x86.x64`)
   - *Windows 10 or Windows 11 SDK* (including UCRT libraries)
3. **Rust Toolchain** (`stable-x86_64-pc-windows-msvc`, Rust 1.78+):
   - Install via [https://rustup.rs](https://rustup.rs)
4. **Node.js 20+** and npm
5. **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 11; automatically bootstrapped by the installer on Windows 10)
6. **Python 3** (optional, only needed if regenerating app icons via `scripts/generate_icons.py`)

## Helper Script for MSVC + Windows SDK Environment

If you have multiple Visual Studio instances installed (for example, Build Tools 2019 paired with Windows 11 SDK 10.0.26100.0), use the included `scripts/with-msvc.ps1` wrapper. It automatically locates `vcvars64.bat`, appends Windows SDK UCRT paths if needed, and adds `%USERPROFILE%\.cargo\bin` to `PATH`.

## Step-by-Step Build

```powershell
# 1. Install frontend dependencies
npm install

# 2. Typecheck & run frontend automated tests
npm run typecheck
npm run test

# 3. Run Rust unit + integration tests (uses local mocked HTTP/SSE endpoints)
.\scripts\with-msvc.ps1 cargo test --manifest-path src-tauri\Cargo.toml

# 4. Launch in development mode with live reload
.\scripts\with-msvc.ps1 npm run tauri dev

# 5. Build production frontend + Rust binary + Windows x64 installers (NSIS .exe & MSI)
.\scripts\with-msvc.ps1 npm run tauri build
```

## Build Artifacts

After running `npm run tauri build`, production artifacts are generated in:

- Standalone GUI executable: `src-tauri/target/release/open-skydive.exe`
- Standalone CLI executable: `src-tauri/target/release/skydive.exe` (also bundled inside NSIS & MSI)
- NSIS Windows Installer (with optional Add-to-PATH prompt): `src-tauri/target/release/bundle/nsis/Open Skydive_<version>_x64-setup.exe`
- Windows MSI Installer (adds to System PATH by default; `ADDTOPATH=0` to skip): `src-tauri/target/release/bundle/msi/Open Skydive_<version>_x64_en-US.msi`

## Building on Linux x64 (Ubuntu / Debian)

```bash
# 1. Install Tauri 2 build dependencies + desktop runtime tools
sudo apt-get update
sudo apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
  librsvg2-dev patchelf libgtk-3-dev libssl-dev libxdo-dev rpm \
  scrot xdotool wmctrl xclip tesseract-ocr libsecret-tools

# 2. Install frontend dependencies & run tests
npm ci
npm run typecheck
npm run test
cargo test --manifest-path src-tauri/Cargo.toml

# 3. Build GUI + CLI sidecar + .deb / .rpm / .AppImage
APPIMAGE_EXTRACT_AND_RUN=1 npm run tauri build
```

Linux artifacts are output to `src-tauri/target/release/bundle/{deb,rpm,appimage}/`, and installing the `.deb` or `.rpm` places both `open-skydive` and `skydive` directly in `/usr/bin`.

## Regenerating App Icons

```powershell
python scripts/generate_icons.py
```

This regenerates `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`, and multi-resolution `icon.ico` inside `src-tauri/icons/`.
