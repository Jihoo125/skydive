# Building & Packaging Open Skydive (100% Pure Rust)

This guide provides a reproducible process for building, testing, and packaging Open Skydive on **Windows 10/11 x64** and **Linux x64** with **zero Node.js, zero npm, and zero WebView dependencies**.

## Windows 10/11 x64 Prerequisites

1. **Windows 10 (1903+) or Windows 11 x64**
2. **Visual Studio 2019 / 2022 Build Tools** with:
   - *Desktop development with C++* (`Microsoft.VisualStudio.Component.VC.Tools.x86.x64`)
   - *Windows 10 or Windows 11 SDK* (including UCRT libraries)
3. **Rust Toolchain** (`stable-x86_64-pc-windows-msvc`, Rust 1.78+): [https://rustup.rs](https://rustup.rs)
4. **NSIS (`makensis`)** *(optional, only needed to build the `.exe` Windows installer)*
5. **Python 3** *(optional, only needed if regenerating app icons via `scripts/generate_icons.py`)*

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

# 4. Build optimized release GUI & CLI binaries
.\scripts\with-msvc.ps1 cargo build --release --bins

# 5. (Optional) Package Windows NSIS installer (bundles GUI + CLI + optional PATH setup)
makensis /DVERSION=0.7.10 /DOUTFILE=Open-Skydive_0.7.10_x64-setup.exe packaging\windows\installer.nsi
```

### Windows Release Artifacts

- Pure-Rust GUI executable: `target/release/open-skydive.exe`
- Pure-Rust CLI executable: `target/release/skydive.exe`
- NSIS Installer (GUI + CLI + safe `skydive path install` PATH registration): `Open-Skydive_<version>_x64-setup.exe`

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

# 4. Package native Debian/Ubuntu .deb installer (places open-skydive & skydive in /usr/bin)
bash packaging/linux/build-deb.sh 0.7.10 release-linux
```

---

## Regenerating App Icons

```powershell
python scripts/generate_icons.py
```

This regenerates `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`, and multi-resolution `icon.ico` inside `icons/`.
