#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(err) = open_skydive_lib::gui::run_native_gui() {
        eprintln!("Open Skydive GUI failed to start: {}", err);
        std::process::exit(1);
    }
}
