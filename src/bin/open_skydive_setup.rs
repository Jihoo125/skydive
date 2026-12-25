#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match open_skydive_lib::installer::run_setup_cli(&args) {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("Open Skydive Installer error: {}", err);
            std::process::exit(1);
        }
    }
}
