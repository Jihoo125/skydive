#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(windows)]
    {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
            // Attach to parent console when invoked with CLI flags (--pack, --verify, --silent, --help)
            // while avoiding any console window flash on double-click GUI launch.
            if !args.is_empty() {
                let _ = windows::Win32::System::Console::AttachConsole(
                    windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
                );
            }
        }
    }

    match open_skydive_lib::installer::run_setup_cli(&args) {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("Open Skydive Installer error: {}", err);
            std::process::exit(1);
        }
    }
}
