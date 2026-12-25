use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutTrigger {
    ToggleCommandPalette,
    ToggleMiniMode,
    TogglePrivacyBlur,
    ToggleSettings,
    ToggleWorkflows,
    EmergencyStopOrClose,
}

/// Parsed cross-platform keyboard shortcut specification (e.g. `Ctrl+Shift+X`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedShortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key_code: u32,
}

/// Parses a human shortcut string like `"Ctrl+Shift+X"` into modifier flags and Win32 virtual-key code.
pub fn parse_shortcut_spec(raw: &str) -> Option<ParsedShortcut> {
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut key_code: Option<u32> = None;

    for token in raw.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmdorctrl" => ctrl = true,
            "shift" => shift = true,
            "alt" | "option" => alt = true,
            "space" => key_code = Some(0x20),
            "esc" | "escape" => key_code = Some(0x1B),
            "enter" | "return" => key_code = Some(0x0D),
            other if other.len() == 1 => {
                let ch = other.chars().next()?.to_ascii_uppercase();
                if ch.is_ascii_alphanumeric() {
                    key_code = Some(ch as u32);
                }
            }
            other if other.starts_with('f') && other.len() <= 3 => {
                if let Ok(n) = other[1..].parse::<u32>() {
                    if (1..=12).contains(&n) {
                        key_code = Some(0x70 + (n - 1));
                    }
                }
            }
            _ => {}
        }
    }

    Some(ParsedShortcut {
        ctrl,
        shift,
        alt,
        key_code: key_code?,
    })
}

/// Polls in-app `egui` keyboard shortcuts each frame (`Ctrl+P`, `Ctrl+M`, `Ctrl+B`, `Ctrl+,`, `Ctrl+W`, `Esc`).
pub fn poll_in_app_shortcuts(ctx: &egui::Context) -> Vec<ShortcutTrigger> {
    let mut out = Vec::new();
    ctx.input(|i| {
        let cmd = i.modifiers.command || i.modifiers.ctrl;
        if cmd && i.key_pressed(egui::Key::P) {
            out.push(ShortcutTrigger::ToggleCommandPalette);
        }
        if cmd && i.modifiers.shift && i.key_pressed(egui::Key::M) {
            out.push(ShortcutTrigger::ToggleMiniMode);
        }
        if cmd && i.modifiers.shift && i.key_pressed(egui::Key::B) {
            out.push(ShortcutTrigger::TogglePrivacyBlur);
        }
        if cmd && i.key_pressed(egui::Key::Comma) {
            out.push(ShortcutTrigger::ToggleSettings);
        }
        if cmd && i.modifiers.shift && i.key_pressed(egui::Key::W) {
            out.push(ShortcutTrigger::ToggleWorkflows);
        }
        if i.key_pressed(egui::Key::Escape)
            || (cmd && i.modifiers.shift && i.key_pressed(egui::Key::X))
        {
            out.push(ShortcutTrigger::EmergencyStopOrClose);
        }
    });
    out
}

/// Pure-Rust OS-level Emergency Stop hotkey listener (Win32 `RegisterHotKey` on Windows; graceful no-op on Linux).
pub struct GlobalStopHotkeyGuard {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl GlobalStopHotkeyGuard {
    pub fn start(shortcut: &str, on_trigger: Arc<dyn Fn() + Send + Sync + 'static>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let parsed = parse_shortcut_spec(shortcut).unwrap_or(ParsedShortcut {
            ctrl: true,
            shift: true,
            alt: false,
            key_code: b'X' as u32,
        });

        #[cfg(windows)]
        let handle = {
            let stop_clone = stop_flag.clone();
            std::thread::Builder::new()
                .name("skydive-global-hotkey".into())
                .spawn(move || run_win32_hotkey_loop(parsed, stop_clone, on_trigger))
                .ok()
        };

        #[cfg(not(windows))]
        let handle = {
            let _ = (parsed, on_trigger);
            None
        };

        Self { stop_flag, handle }
    }
}

impl Drop for GlobalStopHotkeyGuard {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(windows)]
fn run_win32_hotkey_loop(
    spec: ParsedShortcut,
    stop_flag: Arc<AtomicBool>,
    on_trigger: Arc<dyn Fn() + Send + Sync + 'static>,
) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

    const HOTKEY_ID: i32 = 0x534B; // "SK"
    let mut mods = MOD_NOREPEAT;
    if spec.ctrl {
        mods |= MOD_CONTROL;
    }
    if spec.shift {
        mods |= MOD_SHIFT;
    }
    if spec.alt {
        mods |= MOD_ALT;
    }

    let registered =
        unsafe { RegisterHotKey(HWND::default(), HOTKEY_ID, HOT_KEY_MODIFIERS(mods.0), spec.key_code) }
            .is_ok();
    if !registered {
        tracing::warn!(
            target: "open_skydive",
            "Global Win32 RegisterHotKey unavailable (already claimed by another app); in-app Esc/Ctrl+Shift+X and corner failsafe remain active."
        );
        return;
    }

    let mut msg = MSG::default();
    while !stop_flag.load(Ordering::SeqCst) {
        unsafe {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                    on_trigger();
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    unsafe {
        let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_function_key_shortcuts() {
        let stop = parse_shortcut_spec("Ctrl+Shift+X").unwrap();
        assert!(stop.ctrl && stop.shift && !stop.alt);
        assert_eq!(stop.key_code, b'X' as u32);

        let ptt = parse_shortcut_spec("Ctrl+Shift+Space").unwrap();
        assert!(ptt.ctrl && ptt.shift);
        assert_eq!(ptt.key_code, 0x20);

        let f8 = parse_shortcut_spec("Alt+F8").unwrap();
        assert!(f8.alt && !f8.ctrl);
        assert_eq!(f8.key_code, 0x77);

        assert!(parse_shortcut_spec("Ctrl+Shift").is_none());
    }
}
