pub mod agent;
pub mod ai;
pub mod cli;
pub mod error;
#[cfg(not(target_os = "android"))]
pub mod gui;
pub mod installer;
pub mod interaction;
pub mod local_llm;
pub mod logging;
pub mod models;
pub mod notify;
pub mod overlay;
pub mod perception;
pub mod safety;
pub mod storage;
pub mod update;
pub mod vault;
pub mod voice;

/// Launches the 100% pure-Rust `eframe`/`egui` native desktop GUI (zero WebView/Tauri/Node).
#[cfg(not(target_os = "android"))]
pub fn run() {
    if let Err(err) = gui::run_native_gui() {
        eprintln!("Open Skydive GUI exited with error: {}", err);
        std::process::exit(1);
    }
}

/// On Android, the native APK Activity hosts the UI and invokes the pure-Rust `skydive` engine.
#[cfg(target_os = "android")]
pub fn run() {
    eprintln!("Open Skydive on Android uses the native Android app shell or `skydive` CLI binary.");
}
