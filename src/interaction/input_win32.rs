use crate::error::{AppError, AppResult};
use crate::interaction::MouseButton;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Parses a human-readable key name into a Windows Virtual-Key (VK_*) code.
pub fn parse_virtual_key(key: &str) -> Option<u16> {
    let norm = key.trim().to_ascii_lowercase();
    match norm.as_str() {
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        "backspace" | "back" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        "insert" | "ins" => Some(0x2D),
        "space" | "spacebar" | " " => Some(0x20),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" | "pgup" | "page_up" => Some(0x21),
        "pagedown" | "pgdn" | "page_down" => Some(0x22),
        "up" | "arrowup" => Some(0x26),
        "down" | "arrowdown" => Some(0x28),
        "left" | "arrowleft" => Some(0x25),
        "right" | "arrowright" => Some(0x27),
        "ctrl" | "control" | "lctrl" => Some(0x11),
        "rctrl" => Some(0xA3),
        "shift" | "lshift" => Some(0x10),
        "rshift" => Some(0xA1),
        "alt" | "menu" | "lalt" | "option" => Some(0x12),
        "ralt" => Some(0xA5),
        "win" | "lwin" | "super" | "meta" | "windows" | "cmd" | "command" => Some(0x5B),
        "rwin" => Some(0x5C),
        "capslock" => Some(0x14),
        "printscreen" | "prtsc" => Some(0x2C),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        "-" | "minus" => Some(0xBD),
        "=" | "equal" | "plus" => Some(0xBB),
        "[" => Some(0xDB),
        "]" => Some(0xDD),
        ";" => Some(0xBA),
        "'" => Some(0xDE),
        "," => Some(0xBC),
        "." => Some(0xBE),
        "/" => Some(0xBF),
        "\\" => Some(0xDC),
        "`" => Some(0xC0),
        s if s.len() == 1 => {
            let ch = s.chars().next()?;
            if ch.is_ascii_alphabetic() {
                Some(ch.to_ascii_uppercase() as u16)
            } else if ch.is_ascii_digit() {
                Some(ch as u16)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Converts virtual desktop physical coordinates `(x, y)` to Win32 `SendInput` normalized `[0..=65535]`.
pub fn to_absolute_virtual_coords(
    x: i32,
    y: i32,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
) -> (i32, i32) {
    let w = vw.max(1);
    let h = vh.max(1);
    let nx = (((x - vx) as f64) * 65535.0 / ((w - 1).max(1) as f64))
        .round()
        .clamp(0.0, 65535.0) as i32;
    let ny = (((y - vy) as f64) * 65535.0 / ((h - 1).max(1) as f64))
        .round()
        .clamp(0.0, 65535.0) as i32;
    (nx, ny)
}

#[cfg(windows)]
fn virtual_screen_metrics() -> (i32, i32, i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    }
}

#[cfg(windows)]
pub fn get_cursor_position() -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (pt.x, pt.y)
}

/// Maps human-readable key names to X11 keysyms for Linux `xdotool` input.
pub fn to_x11_keysym(key: &str) -> String {
    match key.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => "Return".into(),
        "tab" => "Tab".into(),
        "esc" | "escape" => "Escape".into(),
        "backspace" | "back" => "BackSpace".into(),
        "delete" | "del" => "Delete".into(),
        "insert" | "ins" => "Insert".into(),
        "space" | "spacebar" | " " => "space".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" | "pgup" | "page_up" => "Prior".into(),
        "pagedown" | "pgdn" | "page_down" => "Next".into(),
        "up" | "arrowup" => "Up".into(),
        "down" | "arrowdown" => "Down".into(),
        "left" | "arrowleft" => "Left".into(),
        "right" | "arrowright" => "Right".into(),
        "ctrl" | "control" | "lctrl" => "ctrl".into(),
        "rctrl" => "Control_R".into(),
        "shift" | "lshift" => "shift".into(),
        "rshift" => "Shift_R".into(),
        "alt" | "menu" | "lalt" => "alt".into(),
        "ralt" => "Alt_R".into(),
        "win" | "lwin" | "super" | "meta" | "windows" => "Super_L".into(),
        "rwin" => "Super_R".into(),
        "capslock" => "Caps_Lock".into(),
        "printscreen" | "prtsc" => "Print".into(),
        "-" | "minus" => "minus".into(),
        "=" | "equal" | "plus" => "equal".into(),
        "[" => "bracketleft".into(),
        "]" => "bracketright".into(),
        ";" => "semicolon".into(),
        "'" => "apostrophe".into(),
        "," => "comma".into(),
        "." => "period".into(),
        "/" => "slash".into(),
        "\\" => "backslash".into(),
        "`" => "grave".into(),
        other if other.starts_with('f') && other.len() <= 3 => other.to_ascii_uppercase(),
        other => other.to_string(),
    }
}

#[cfg(target_os = "linux")]
pub fn get_cursor_position() -> (i32, i32) {
    if let Ok(out) = std::process::Command::new("xdotool")
        .args(["getmouselocation", "--shell"])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let mut x = 0i32;
            let mut y = 0i32;
            for line in txt.lines() {
                if let Some(v) = line.strip_prefix("X=") {
                    x = v.trim().parse().unwrap_or(0);
                } else if let Some(v) = line.strip_prefix("Y=") {
                    y = v.trim().parse().unwrap_or(0);
                }
            }
            return (x, y);
        }
    }
    (0, 0)
}

/// Maps human-readable key names to macOS Carbon/CoreGraphics hardware virtual key codes.
pub fn to_macos_keycode(key: &str) -> Option<u16> {
    let k = key.trim().to_ascii_lowercase();
    match k.as_str() {
        "enter" | "return" => Some(36),
        "tab" => Some(48),
        "space" => Some(49),
        "backspace" | "back" => Some(51),
        "esc" | "escape" => Some(53),
        "delete" | "del" => Some(117),
        "home" => Some(115),
        "end" => Some(119),
        "pageup" | "pgup" => Some(116),
        "pagedown" | "pgdn" => Some(121),
        "left" => Some(123),
        "right" => Some(124),
        "down" => Some(125),
        "up" => Some(126),
        "f1" => Some(122),
        "f2" => Some(120),
        "f3" => Some(99),
        "f4" => Some(118),
        "f5" => Some(96),
        "f6" => Some(97),
        "f7" => Some(98),
        "f8" => Some(100),
        "f9" => Some(101),
        "f10" => Some(109),
        "f11" => Some(103),
        "f12" => Some(111),
        "a" => Some(0),
        "s" => Some(1),
        "d" => Some(2),
        "f" => Some(3),
        "h" => Some(4),
        "g" => Some(5),
        "z" => Some(6),
        "x" => Some(7),
        "c" => Some(8),
        "v" => Some(9),
        "b" => Some(11),
        "q" => Some(12),
        "w" => Some(13),
        "e" => Some(14),
        "r" => Some(15),
        "y" => Some(16),
        "t" => Some(17),
        "1" => Some(18),
        "2" => Some(19),
        "3" => Some(20),
        "4" => Some(21),
        "6" => Some(22),
        "5" => Some(23),
        "9" => Some(25),
        "7" => Some(26),
        "8" => Some(28),
        "0" => Some(29),
        "o" => Some(31),
        "u" => Some(32),
        "i" => Some(34),
        "p" => Some(35),
        "l" => Some(37),
        "j" => Some(38),
        "k" => Some(40),
        "n" => Some(45),
        "m" => Some(46),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn run_macos_jxa(script: &str) -> bool {
    std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn escape_macos_as_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
pub fn get_cursor_position() -> (i32, i32) {
    if let Ok(out) = std::process::Command::new("cliclick").arg("p:.").output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            if let Some((xs, ys)) = txt.trim().split_once(',') {
                if let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>()) {
                    return (x, y);
                }
            }
        }
    }
    let jxa = "ObjC.import('CoreGraphics'); var e=$.CGEventCreate($()); var p=$.CGEventGetLocation(e); Math.round(p.x)+','+Math.round(p.y);";
    if let Ok(out) = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", jxa])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            if let Some((xs, ys)) = txt.trim().split_once(',') {
                if let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>()) {
                    return (x, y);
                }
            }
        }
    }
    (0, 0)
}

/// Maps human-readable key names to Android `KeyEvent.KEYCODE_*` numeric codes.
pub fn to_android_keycode(key: &str) -> Option<u32> {
    let k = key.trim().to_ascii_lowercase();
    match k.as_str() {
        "home" => Some(3),
        "android_back" | "esc" | "escape" => Some(4),
        "back" => Some(4),
        "call" => Some(5),
        "endcall" => Some(6),
        "up" | "arrowup" => Some(19),
        "down" | "arrowdown" => Some(20),
        "left" | "arrowleft" => Some(21),
        "right" | "arrowright" => Some(22),
        "volumeup" | "volume_up" => Some(24),
        "volumedown" | "volume_down" => Some(25),
        "power" => Some(26),
        "camera" => Some(27),
        "," => Some(55),
        "." => Some(56),
        "alt" | "lalt" | "option" => Some(57),
        "ralt" => Some(58),
        "shift" | "lshift" => Some(59),
        "rshift" => Some(60),
        "tab" => Some(61),
        "space" | "spacebar" | " " => Some(62),
        "enter" | "return" => Some(66),
        "backspace" => Some(67),
        "`" => Some(68),
        "-" | "minus" => Some(69),
        "=" | "equal" | "plus" => Some(70),
        "[" => Some(71),
        "]" => Some(72),
        "\\" => Some(73),
        ";" => Some(74),
        "'" => Some(75),
        "/" => Some(76),
        "menu" => Some(82),
        "search" => Some(84),
        "pageup" | "pgup" | "page_up" => Some(92),
        "pagedown" | "pgdn" | "page_down" => Some(93),
        "delete" | "del" => Some(112),
        "ctrl" | "control" | "lctrl" => Some(113),
        "rctrl" => Some(114),
        "capslock" => Some(115),
        "win" | "lwin" | "super" | "meta" | "windows" | "cmd" | "command" => Some(117),
        "rwin" => Some(118),
        "printscreen" | "prtsc" => Some(120),
        "end" => Some(123),
        "insert" | "ins" => Some(124),
        "f1" => Some(131),
        "f2" => Some(132),
        "f3" => Some(133),
        "f4" => Some(134),
        "f5" => Some(135),
        "f6" => Some(136),
        "f7" => Some(137),
        "f8" => Some(138),
        "f9" => Some(139),
        "f10" => Some(140),
        "f11" => Some(141),
        "f12" => Some(142),
        "recents" | "app_switch" | "overview" => Some(187),
        s if s.len() == 1 => {
            let ch = s.chars().next()?;
            if ch.is_ascii_digit() {
                Some(7 + (ch as u32 - b'0' as u32))
            } else if ch.is_ascii_lowercase() {
                Some(29 + (ch as u32 - b'a' as u32))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Encodes plain text for `/system/bin/input text <arg>` (spaces -> `%s`, strips control chars).
pub fn escape_android_input_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        if ch == ' ' {
            out.push_str("%s");
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

/// Computes touch swipe coordinates `(from_x, from_y, to_x, to_y, duration_ms)` for Android scrolling.
pub fn android_scroll_swipe_coords(
    x: Option<i32>,
    y: Option<i32>,
    delta_x: i32,
    delta_y: i32,
) -> (i32, i32, i32, i32, u32) {
    let cx = x.unwrap_or(540).max(40);
    let cy = y.unwrap_or(1200).max(80);
    let dy_px = if delta_y == 0 {
        0
    } else {
        let mag = (delta_y.abs() * 2).clamp(160, 720);
        // Positive delta_y scrolls UP (content moves down -> finger swipes downward)
        if delta_y > 0 { mag } else { -mag }
    };
    let dx_px = if delta_x == 0 {
        0
    } else {
        let mag = (delta_x.abs() * 2).clamp(120, 560);
        if delta_x > 0 { -mag } else { mag }
    };
    let to_x = (cx + dx_px).max(20);
    let to_y = (cy + dy_px).max(40);
    (cx, cy, to_x, to_y, 280)
}

#[cfg(target_os = "android")]
pub fn get_cursor_position() -> (i32, i32) {
    (0, 0)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn get_cursor_position() -> (i32, i32) {
    (0, 0)
}

#[cfg(windows)]
fn send_mouse_input(dx: i32, dy: i32, mouse_data: u32, flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEINPUT,
    };
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(AppError::Interaction(
            "Win32 SendInput failed to inject mouse event (target may be elevated/UIPI protected)"
                .into(),
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub fn move_mouse_instant(x: i32, y: i32) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK,
    };
    let (vx, vy, vw, vh) = virtual_screen_metrics();
    let (ax, ay) = to_absolute_virtual_coords(x, y, vx, vy, vw, vh);
    send_mouse_input(
        ax,
        ay,
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )
}

#[cfg(target_os = "linux")]
pub fn move_mouse_instant(x: i32, y: i32) -> AppResult<()> {
    let ok = std::process::Command::new("xdotool")
        .args(["mousemove", "--sync", &x.to_string(), &y.to_string()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        || std::process::Command::new("ydotool")
            .args(["mousemove", "--absolute", "-x", &x.to_string(), "-y", &y.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if !ok {
        return Err(AppError::Interaction(
            "Linux mouse movement requires 'xdotool' (X11) or 'ydotool' (Wayland).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn move_mouse_instant(x: i32, y: i32) -> AppResult<()> {
    let coord = format!("m:{},{}", x, y);
    if std::process::Command::new("cliclick")
        .arg(&coord)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return Ok(());
    }
    let jxa = format!(
        "ObjC.import('CoreGraphics'); var e=$.CGEventCreateMouseEvent($(), $.kCGEventMouseMoved, $.CGPointMake({}, {}), $.kCGMouseButtonLeft); $.CGEventPost($.kCGHIDEventTap, e);",
        x, y
    );
    if run_macos_jxa(&jxa) {
        return Ok(());
    }
    Err(AppError::Interaction(
        "macOS mouse movement failed. Grant Accessibility permission in System Settings -> Privacy & Security -> Accessibility (or install cliclick).".into(),
    ))
}

#[cfg(target_os = "android")]
pub fn move_mouse_instant(_x: i32, _y: i32) -> AppResult<()> {
    // Android touchscreens do not maintain a hover cursor between taps.
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn move_mouse_instant(_x: i32, _y: i32) -> AppResult<()> {
    Ok(())
}

pub async fn move_mouse(
    x: i32,
    y: i32,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    if !smooth {
        return move_mouse_instant(x, y);
    }
    let (sx, sy) = get_cursor_position();
    let dist = (((x - sx) as f64).powi(2) + ((y - sy) as f64).powi(2)).sqrt();
    if dist < 8.0 {
        return move_mouse_instant(x, y);
    }
    let steps = ((dist / 45.0).round() as usize).clamp(6, 18);
    for i in 1..=steps {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let t = i as f64 / steps as f64;
        // Cubic ease-in-out
        let eased = if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
        };
        let cx = sx + ((x - sx) as f64 * eased).round() as i32;
        let cy = sy + ((y - sy) as f64 * eased).round() as i32;
        move_mouse_instant(cx, cy)?;
        tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            _ = tokio::time::sleep(Duration::from_millis(8)) => {}
        }
    }
    Ok(())
}

#[cfg(windows)]
pub async fn click_mouse(
    x: i32,
    y: i32,
    button: MouseButton,
    click_count: u8,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    };

    move_mouse(x, y, smooth, cancel).await?;
    let (down, up) = match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };

    let count = click_count.clamp(1, 3);
    for i in 0..count {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        send_mouse_input(0, 0, 0, down)?;
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = send_mouse_input(0, 0, 0, up);
                return Err(AppError::Cancelled);
            }
            _ = tokio::time::sleep(Duration::from_millis(24)) => {}
        }
        send_mouse_input(0, 0, 0, up)?;
        if i + 1 < count {
            tokio::select! {
                _ = cancel.cancelled() => return Err(AppError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(60)) => {}
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn click_mouse(
    x: i32,
    y: i32,
    button: MouseButton,
    click_count: u8,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    move_mouse(x, y, smooth, cancel).await?;
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let btn = match button {
        MouseButton::Left => "1",
        MouseButton::Middle => "2",
        MouseButton::Right => "3",
    };
    let ydo_code = match button {
        MouseButton::Left => "0xC0",
        MouseButton::Right => "0xC1",
        MouseButton::Middle => "0xC2",
    };
    let count = click_count.clamp(1, 3);
    let count_str = count.to_string();
    let ok = tokio::task::spawn_blocking(move || {
        if std::process::Command::new("xdotool")
            .args(["click", "--repeat", &count_str, "--delay", "60", btn])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return true;
        }
        // Wayland fallback via ydotool
        let mut ydo_ok = false;
        for _ in 0..count {
            ydo_ok = std::process::Command::new("ydotool")
                .args(["click", ydo_code])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ydo_ok {
                break;
            }
        }
        ydo_ok
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Linux mouse click requires 'xdotool' (X11) or 'ydotool' (Wayland).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub async fn click_mouse(
    x: i32,
    y: i32,
    button: MouseButton,
    click_count: u8,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    move_mouse(x, y, smooth, cancel).await?;
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let count = click_count.clamp(1, 3);
    let ok = tokio::task::spawn_blocking(move || {
        let cli_cmd = match (button, count) {
            (MouseButton::Left, 3) => Some(format!("tc:{},{}", x, y)),
            (MouseButton::Left, 2) => Some(format!("dc:{},{}", x, y)),
            (MouseButton::Left, _) => Some(format!("c:{},{}", x, y)),
            (MouseButton::Right, _) => Some(format!("rc:{},{}", x, y)),
            (MouseButton::Middle, _) => None,
        };
        if let Some(cmd) = cli_cmd {
            if std::process::Command::new("cliclick")
                .arg(&cmd)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return true;
            }
        }

        let (down_ev, up_ev, btn_ev) = match button {
            MouseButton::Left => ("kCGEventLeftMouseDown", "kCGEventLeftMouseUp", "kCGMouseButtonLeft"),
            MouseButton::Right => ("kCGEventRightMouseDown", "kCGEventRightMouseUp", "kCGMouseButtonRight"),
            MouseButton::Middle => ("kCGEventOtherMouseDown", "kCGEventOtherMouseUp", "kCGMouseButtonCenter"),
        };
        let jxa = format!(
            "ObjC.import('CoreGraphics'); var p=$.CGPointMake({x},{y}); for (var i=1;i<={count};i++) {{ var d=$.CGEventCreateMouseEvent($(), $.{down_ev}, p, $.{btn_ev}); $.CGEventSetIntegerValueField(d, $.kCGMouseEventClickState, i); $.CGEventPost($.kCGHIDEventTap, d); var u=$.CGEventCreateMouseEvent($(), $.{up_ev}, p, $.{btn_ev}); $.CGEventSetIntegerValueField(u, $.kCGMouseEventClickState, i); $.CGEventPost($.kCGHIDEventTap, u); }}"
        );
        run_macos_jxa(&jxa)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;

    if !ok {
        return Err(AppError::Interaction(
            "macOS mouse click failed. Grant Accessibility permission in System Settings -> Privacy & Security -> Accessibility.".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn click_mouse(
    x: i32,
    y: i32,
    button: MouseButton,
    click_count: u8,
    _smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    let count = click_count.clamp(1, 3);
    for i in 0..count {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let ok = tokio::task::spawn_blocking(move || {
            let xs = x.max(0).to_string();
            let ys = y.max(0).to_string();
            if button == MouseButton::Right {
                // Long-press on Android touchscreen (~650ms stationary swipe)
                std::process::Command::new("/system/bin/input")
                    .args(["swipe", &xs, &ys, &xs, &ys, "650"])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            } else {
                std::process::Command::new("/system/bin/input")
                    .args(["tap", &xs, &ys])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            }
        })
        .await
        .map_err(|e| AppError::Interaction(e.to_string()))?;

        if !ok {
            return Err(AppError::Interaction(
                "Android touch input via /system/bin/input failed. Run with ADB shell, Shizuku/root, or enable the Open Skydive Accessibility Service.".into(),
            ));
        }
        if i + 1 < count {
            tokio::select! {
                _ = cancel.cancelled() => return Err(AppError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(60)) => {}
            }
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub async fn click_mouse(
    _x: i32,
    _y: i32,
    _button: MouseButton,
    _click_count: u8,
    _smooth: bool,
    _cancel: &CancellationToken,
) -> AppResult<()> {
    Ok(())
}

#[cfg(windows)]
pub async fn drag_mouse(
    from_x: i32,
    from_y: i32,
    to_x: i32,
    to_y: i32,
    button: MouseButton,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    };

    move_mouse(from_x, from_y, smooth, cancel).await?;
    let (down, up) = match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    send_mouse_input(0, 0, 0, down)?;
    let move_res = move_mouse(to_x, to_y, true, cancel).await;
    let _ = send_mouse_input(0, 0, 0, up);
    move_res
}

#[cfg(target_os = "linux")]
pub async fn drag_mouse(
    from_x: i32,
    from_y: i32,
    to_x: i32,
    to_y: i32,
    button: MouseButton,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    move_mouse(from_x, from_y, smooth, cancel).await?;
    let btn = match button {
        MouseButton::Left => "1",
        MouseButton::Middle => "2",
        MouseButton::Right => "3",
    };
    let _ = std::process::Command::new("xdotool")
        .args(["mousedown", btn])
        .status();
    let move_res = move_mouse(to_x, to_y, true, cancel).await;
    let _ = std::process::Command::new("xdotool")
        .args(["mouseup", btn])
        .status();
    move_res
}

#[cfg(target_os = "macos")]
pub async fn drag_mouse(
    from_x: i32,
    from_y: i32,
    to_x: i32,
    to_y: i32,
    button: MouseButton,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    move_mouse(from_x, from_y, smooth, cancel).await?;
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let ok = tokio::task::spawn_blocking(move || {
        if button == MouseButton::Left
            && std::process::Command::new("cliclick")
                .args([&format!("dd:{},{}", from_x, from_y), &format!("du:{},{}", to_x, to_y)])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        {
            return true;
        }
        let jxa = format!(
            "ObjC.import('CoreGraphics'); var p1=$.CGPointMake({from_x},{from_y}); var p2=$.CGPointMake({to_x},{to_y}); $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), $.kCGEventLeftMouseDown, p1, $.kCGMouseButtonLeft)); $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), $.kCGEventLeftMouseDragged, p2, $.kCGMouseButtonLeft)); $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), $.kCGEventLeftMouseUp, p2, $.kCGMouseButtonLeft));"
        );
        run_macos_jxa(&jxa)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "macOS drag action failed (grant Accessibility permission).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn drag_mouse(
    from_x: i32,
    from_y: i32,
    to_x: i32,
    to_y: i32,
    _button: MouseButton,
    _smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let ok = tokio::task::spawn_blocking(move || {
        std::process::Command::new("/system/bin/input")
            .args([
                "swipe",
                &from_x.max(0).to_string(),
                &from_y.max(0).to_string(),
                &to_x.max(0).to_string(),
                &to_y.max(0).to_string(),
                "300",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Android swipe/drag via /system/bin/input failed.".into(),
        ));
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub async fn drag_mouse(
    _from_x: i32,
    _from_y: i32,
    _to_x: i32,
    _to_y: i32,
    _button: MouseButton,
    _smooth: bool,
    _cancel: &CancellationToken,
) -> AppResult<()> {
    Ok(())
}

#[cfg(windows)]
pub async fn scroll_mouse(
    x: Option<i32>,
    y: Option<i32>,
    delta_x: i32,
    delta_y: i32,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL};

    if let (Some(px), Some(py)) = (x, y) {
        move_mouse(px, py, smooth, cancel).await?;
    }
    if delta_y != 0 {
        send_mouse_input(0, 0, delta_y as u32, MOUSEEVENTF_WHEEL)?;
    }
    if delta_x != 0 {
        send_mouse_input(0, 0, delta_x as u32, MOUSEEVENTF_HWHEEL)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn scroll_mouse(
    x: Option<i32>,
    y: Option<i32>,
    delta_x: i32,
    delta_y: i32,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if let (Some(px), Some(py)) = (x, y) {
        move_mouse(px, py, smooth, cancel).await?;
    }
    if delta_y != 0 {
        let btn = if delta_y > 0 { "4" } else { "5" };
        let steps = ((delta_y.abs() / 120).max(1)).min(10).to_string();
        let _ = std::process::Command::new("xdotool")
            .args(["click", "--repeat", &steps, btn])
            .status();
    }
    if delta_x != 0 {
        let btn = if delta_x < 0 { "6" } else { "7" };
        let steps = ((delta_x.abs() / 120).max(1)).min(10).to_string();
        let _ = std::process::Command::new("xdotool")
            .args(["click", "--repeat", &steps, btn])
            .status();
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub async fn scroll_mouse(
    x: Option<i32>,
    y: Option<i32>,
    delta_x: i32,
    delta_y: i32,
    smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if let (Some(px), Some(py)) = (x, y) {
        move_mouse(px, py, smooth, cancel).await?;
    }
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let dy = (delta_y / 40).clamp(-20, 20);
    let dx = (delta_x / 40).clamp(-20, 20);
    let _ = tokio::task::spawn_blocking(move || {
        let jxa = format!(
            "ObjC.import('CoreGraphics'); var e=$.CGEventCreateScrollWheelEvent($(), $.kCGScrollEventUnitLine, 2, {}, {}); $.CGEventPost($.kCGHIDEventTap, e);",
            dy, dx
        );
        run_macos_jxa(&jxa)
    })
    .await;
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn scroll_mouse(
    x: Option<i32>,
    y: Option<i32>,
    delta_x: i32,
    delta_y: i32,
    _smooth: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    if delta_x == 0 && delta_y == 0 {
        return Ok(());
    }
    let (fx, fy, tx, ty, dur) = android_scroll_swipe_coords(x, y, delta_x, delta_y);
    let ok = tokio::task::spawn_blocking(move || {
        std::process::Command::new("/system/bin/input")
            .args([
                "swipe",
                &fx.to_string(),
                &fy.to_string(),
                &tx.to_string(),
                &ty.to_string(),
                &dur.to_string(),
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Android scroll swipe via /system/bin/input failed.".into(),
        ));
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub async fn scroll_mouse(
    _x: Option<i32>,
    _y: Option<i32>,
    _delta_x: i32,
    _delta_y: i32,
    _smooth: bool,
    _cancel: &CancellationToken,
) -> AppResult<()> {
    Ok(())
}

#[cfg(windows)]
fn send_vk(vk: u16, key_up: bool) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYBD_EVENT_FLAGS,
        VIRTUAL_KEY,
    };
    let flags = if key_up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(AppError::Interaction(
            "Win32 SendInput failed to inject key event".into(),
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn send_unicode_unit(unit: u16) -> AppResult<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
        VIRTUAL_KEY,
    };
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != 2 {
        return Err(AppError::Interaction(
            "Win32 SendInput failed to type Unicode character".into(),
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub async fn type_text(
    text: &str,
    press_enter: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    for ch in text.chars() {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        match ch {
            '\n' => {
                send_vk(0x0D, false)?;
                send_vk(0x0D, true)?;
            }
            '\r' => continue,
            '\t' => {
                send_vk(0x09, false)?;
                send_vk(0x09, true)?;
            }
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf).iter() {
                    send_unicode_unit(*unit)?;
                }
            }
        }
        tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            _ = tokio::time::sleep(Duration::from_millis(6)) => {}
        }
    }

    if press_enter {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        send_vk(0x0D, false)?;
        send_vk(0x0D, true)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn type_text(
    text: &str,
    press_enter: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let payload = text.to_string();
    let ok = tokio::task::spawn_blocking(move || {
        let typed = std::process::Command::new("xdotool")
            .args(["type", "--clearmodifiers", "--delay", "8", "--", &payload])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            || std::process::Command::new("wtype")
                .args(["--", &payload])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        if typed && press_enter {
            let enter_ok = std::process::Command::new("xdotool")
                .args(["key", "--clearmodifiers", "Return"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !enter_ok {
                let _ = std::process::Command::new("wtype")
                    .args(["-k", "Return"])
                    .status();
            }
        }
        typed
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Linux text typing requires 'xdotool' (X11) or 'wtype' (Wayland).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub async fn type_text(
    text: &str,
    press_enter: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let payload = text.to_string();
    let ok = tokio::task::spawn_blocking(move || {
        let escaped = escape_macos_as_str(&payload);
        let script = if press_enter {
            format!(
                "tell application \"System Events\" to begin\nkeystroke \"{}\"\nkey code 36\nend",
                escaped
            )
        } else {
            format!("tell application \"System Events\" to keystroke \"{}\"", escaped)
        };
        std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "macOS typing via System Events failed. Grant Accessibility permission in System Settings -> Privacy & Security -> Accessibility.".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn type_text(
    text: &str,
    press_enter: bool,
    cancel: &CancellationToken,
) -> AppResult<()> {
    let lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    for (idx, line) in lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let escaped = escape_android_input_text(line);
        if !escaped.is_empty() {
            let ok = tokio::task::spawn_blocking(move || {
                std::process::Command::new("/system/bin/input")
                    .args(["text", &escaped])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            })
            .await
            .map_err(|e| AppError::Interaction(e.to_string()))?;
            if !ok {
                return Err(AppError::Interaction(
                    "Android text input via /system/bin/input text failed.".into(),
                ));
            }
        }
        if idx + 1 < lines.len() {
            let _ = tokio::task::spawn_blocking(|| {
                std::process::Command::new("/system/bin/input")
                    .args(["keyevent", "66"])
                    .status()
            })
            .await;
        }
    }
    if press_enter {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        let _ = tokio::task::spawn_blocking(|| {
            std::process::Command::new("/system/bin/input")
                .args(["keyevent", "66"])
                .status()
        })
        .await;
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub async fn type_text(
    _text: &str,
    _press_enter: bool,
    _cancel: &CancellationToken,
) -> AppResult<()> {
    Ok(())
}

#[cfg(windows)]
pub async fn press_key(key: &str, cancel: &CancellationToken) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let vk = parse_virtual_key(key)
        .ok_or_else(|| AppError::InvalidInput(format!("Unsupported key name: '{}'", key)))?;
    send_vk(vk, false)?;
    tokio::select! {
        _ = cancel.cancelled() => {
            let _ = send_vk(vk, true);
            return Err(AppError::Cancelled);
        }
        _ = tokio::time::sleep(Duration::from_millis(20)) => {}
    }
    send_vk(vk, true)?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn press_key(key: &str, cancel: &CancellationToken) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let _ = parse_virtual_key(key)
        .ok_or_else(|| AppError::InvalidInput(format!("Unsupported key name: '{}'", key)))?;
    let sym = to_x11_keysym(key);
    let ok = tokio::task::spawn_blocking(move || {
        std::process::Command::new("xdotool")
            .args(["key", "--clearmodifiers", &sym])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            || std::process::Command::new("wtype")
                .args(["-k", &sym])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Linux key press requires 'xdotool' (X11) or 'wtype' (Wayland).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub async fn press_key(key: &str, cancel: &CancellationToken) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let _ = parse_virtual_key(key)
        .ok_or_else(|| AppError::InvalidInput(format!("Unsupported key name: '{}'", key)))?;
    let key_owned = key.to_string();
    let ok = tokio::task::spawn_blocking(move || {
        let script = if let Some(kc) = to_macos_keycode(&key_owned) {
            format!("tell application \"System Events\" to key code {}", kc)
        } else {
            format!(
                "tell application \"System Events\" to keystroke \"{}\"",
                escape_macos_as_str(&key_owned.to_ascii_lowercase())
            )
        };
        std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "macOS key press failed (grant Accessibility permission).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn press_key(key: &str, cancel: &CancellationToken) -> AppResult<()> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let kc = to_android_keycode(key)
        .ok_or_else(|| AppError::InvalidInput(format!("Unsupported Android key name: '{}'", key)))?;
    let kc_str = kc.to_string();
    let ok = tokio::task::spawn_blocking(move || {
        std::process::Command::new("/system/bin/input")
            .args(["keyevent", &kc_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Android keyevent injection via /system/bin/input failed.".into(),
        ));
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub async fn press_key(key: &str, _cancel: &CancellationToken) -> AppResult<()> {
    let _ = parse_virtual_key(key)
        .ok_or_else(|| AppError::InvalidInput(format!("Unsupported key name: '{}'", key)))?;
    Ok(())
}

#[cfg(windows)]
pub async fn send_hotkey(keys: &[String], cancel: &CancellationToken) -> AppResult<()> {
    if keys.is_empty() {
        return Err(AppError::InvalidInput("Hotkey requires at least one key".into()));
    }
    let mut vks = Vec::with_capacity(keys.len());
    for k in keys {
        let vk = parse_virtual_key(k)
            .ok_or_else(|| AppError::InvalidInput(format!("Unsupported hotkey token: '{}'", k)))?;
        vks.push(vk);
    }

    let mut pressed = Vec::new();
    let res: AppResult<()> = async {
        for &vk in &vks {
            if cancel.is_cancelled() {
                return Err(AppError::Cancelled);
            }
            send_vk(vk, false)?;
            pressed.push(vk);
            tokio::time::sleep(Duration::from_millis(12)).await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        Ok(())
    }
    .await;

    // Always release in reverse order so modifier keys never stick
    for &vk in pressed.iter().rev() {
        let _ = send_vk(vk, true);
    }

    res
}

#[cfg(target_os = "linux")]
pub async fn send_hotkey(keys: &[String], cancel: &CancellationToken) -> AppResult<()> {
    if keys.is_empty() {
        return Err(AppError::InvalidInput("Hotkey requires at least one key".into()));
    }
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let mut syms = Vec::with_capacity(keys.len());
    for k in keys {
        parse_virtual_key(k)
            .ok_or_else(|| AppError::InvalidInput(format!("Unsupported hotkey token: '{}'", k)))?;
        syms.push(to_x11_keysym(k));
    }
    let combo = syms.join("+");
    let ok = tokio::task::spawn_blocking(move || {
        std::process::Command::new("xdotool")
            .args(["key", "--clearmodifiers", &combo])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Linux hotkey execution requires 'xdotool' (X11).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub async fn send_hotkey(keys: &[String], cancel: &CancellationToken) -> AppResult<()> {
    if keys.is_empty() {
        return Err(AppError::InvalidInput("Hotkey requires at least one key".into()));
    }
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }

    let mut mods = Vec::new();
    let mut main_key: Option<String> = None;
    for k in keys {
        parse_virtual_key(k)
            .ok_or_else(|| AppError::InvalidInput(format!("Unsupported hotkey token: '{}'", k)))?;
        match k.trim().to_ascii_lowercase().as_str() {
            "cmd" | "command" | "win" | "meta" | "super" => mods.push("command down"),
            "ctrl" | "control" => mods.push("control down"),
            "alt" | "option" => mods.push("option down"),
            "shift" => mods.push("shift down"),
            _ => main_key = Some(k.clone()),
        }
    }
    let target_key = main_key.unwrap_or_else(|| keys.last().cloned().unwrap_or_default());
    let mod_clause = if mods.is_empty() {
        String::new()
    } else {
        format!(" using {{{}}}", mods.join(", "))
    };
    let ok = tokio::task::spawn_blocking(move || {
        let script = if let Some(kc) = to_macos_keycode(&target_key) {
            format!(
                "tell application \"System Events\" to key code {}{}",
                kc, mod_clause
            )
        } else {
            format!(
                "tell application \"System Events\" to keystroke \"{}\"{}",
                escape_macos_as_str(&target_key.to_ascii_lowercase()),
                mod_clause
            )
        };
        std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "macOS hotkey execution failed (grant Accessibility permission).".into(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub async fn send_hotkey(keys: &[String], cancel: &CancellationToken) -> AppResult<()> {
    if keys.is_empty() {
        return Err(AppError::InvalidInput("Hotkey requires at least one key".into()));
    }
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }
    let mut codes = Vec::with_capacity(keys.len());
    for k in keys {
        let kc = to_android_keycode(k).ok_or_else(|| {
            AppError::InvalidInput(format!("Unsupported Android hotkey token: '{}'", k))
        })?;
        codes.push(kc.to_string());
    }
    let ok = tokio::task::spawn_blocking(move || {
        // Android 12+ supports `input keycombination <code> <code> ...`
        if codes.len() > 1 {
            let mut args = Vec::with_capacity(codes.len() + 1);
            args.push("keycombination".to_string());
            args.extend(codes.iter().cloned());
            if std::process::Command::new("/system/bin/input")
                .args(&args)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return true;
            }
        }
        // Fallback: dispatch final keycode directly
        if let Some(last) = codes.last() {
            return std::process::Command::new("/system/bin/input")
                .args(["keyevent", last])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        }
        false
    })
    .await
    .map_err(|e| AppError::Interaction(e.to_string()))?;
    if !ok {
        return Err(AppError::Interaction(
            "Android hotkey injection via /system/bin/input failed.".into(),
        ));
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub async fn send_hotkey(keys: &[String], _cancel: &CancellationToken) -> AppResult<()> {
    if keys.is_empty() {
        return Err(AppError::InvalidInput("Hotkey requires at least one key".into()));
    }
    for k in keys {
        parse_virtual_key(k)
            .ok_or_else(|| AppError::InvalidInput(format!("Unsupported hotkey token: '{}'", k)))?;
    }
    Ok(())
}

/// Copies UTF-16 text into the Windows system clipboard cleanly using Win32 Clipboard APIs.
#[cfg(windows)]
pub fn write_clipboard_text(text: &str) -> AppResult<()> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(HWND::default())
            .map_err(|e| AppError::Interaction(format!("OpenClipboard failed: {}", e.message())))?;

        let res = (|| -> AppResult<()> {
            EmptyClipboard().map_err(|e| {
                AppError::Interaction(format!("EmptyClipboard failed: {}", e.message()))
            })?;
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, byte_len).map_err(|e| {
                AppError::Interaction(format!("GlobalAlloc for clipboard failed: {}", e.message()))
            })?;
            let ptr = GlobalLock(hglobal) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(hglobal);
                return Err(AppError::Interaction("GlobalLock for clipboard failed".into()));
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hglobal);

            if SetClipboardData(CF_UNICODETEXT, HANDLE(hglobal.0)).is_err() {
                let _ = GlobalFree(hglobal);
                return Err(AppError::Interaction("SetClipboardData failed".into()));
            }
            Ok(())
        })();

        let _ = CloseClipboard();
        res
    }
}

#[cfg(target_os = "linux")]
pub fn write_clipboard_text(text: &str) -> AppResult<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    for (bin, args) in candidates {
        if let Ok(mut child) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait() {
                if status.success() {
                    return Ok(());
                }
            }
        }
    }
    Err(AppError::Interaction(
        "Linux clipboard write requires 'wl-copy' (Wayland) or 'xclip'/'xsel' (X11).".into(),
    ))
}

#[cfg(target_os = "macos")]
pub fn write_clipboard_text(text: &str) -> AppResult<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("/usr/bin/pbcopy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AppError::Interaction(format!("Failed spawning pbcopy: {}", e)))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| AppError::Interaction(format!("Failed piping text to pbcopy: {}", e)))?;
    }
    let status = child
        .wait()
        .map_err(|e| AppError::Interaction(format!("Failed waiting for pbcopy: {}", e)))?;
    if !status.success() {
        return Err(AppError::Interaction("pbcopy exited with error".into()));
    }
    Ok(())
}

#[cfg(target_os = "android")]
pub fn write_clipboard_text(text: &str) -> AppResult<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    if let Ok(mut child) = Command::new("termux-clipboard-set")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        if let Ok(status) = child.wait() {
            if status.success() {
                return Ok(());
            }
        }
    }
    Err(AppError::Interaction(
        "Android clipboard write requires Termux:API ('termux-clipboard-set') or the Open Skydive APK clipboard bridge.".into(),
    ))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn write_clipboard_text(_text: &str) -> AppResult<()> {
    Ok(())
}

/// Reads UTF-16 text currently stored on the Windows system clipboard (empty string if non-text).
#[cfg(windows)]
pub fn read_clipboard_text() -> AppResult<String> {
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    const CF_UNICODETEXT: u32 = 13;

    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            return Ok(String::new());
        }
        OpenClipboard(HWND::default())
            .map_err(|e| AppError::Interaction(format!("OpenClipboard failed: {}", e.message())))?;

        let res = (|| -> AppResult<String> {
            let handle = GetClipboardData(CF_UNICODETEXT).map_err(|e| {
                AppError::Interaction(format!("GetClipboardData failed: {}", e.message()))
            })?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return Ok(String::new());
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 65_536 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Ok(text)
        })();

        let _ = CloseClipboard();
        res
    }
}

#[cfg(target_os = "linux")]
pub fn read_clipboard_text() -> AppResult<String> {
    use std::process::Command;

    let candidates: &[(&str, &[&str])] = &[
        ("wl-paste", &["-n"]),
        ("xclip", &["-selection", "clipboard", "-o"]),
        ("xsel", &["--clipboard", "--output"]),
    ];
    for (bin, args) in candidates {
        if let Ok(out) = Command::new(bin).args(*args).output() {
            if out.status.success() {
                return Ok(String::from_utf8_lossy(&out.stdout).to_string());
            }
        }
    }
    Ok(String::new())
}

#[cfg(target_os = "macos")]
pub fn read_clipboard_text() -> AppResult<String> {
    let out = std::process::Command::new("/usr/bin/pbpaste")
        .output()
        .map_err(|e| AppError::Interaction(format!("Failed running pbpaste: {}", e)))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Ok(String::new())
    }
}

#[cfg(target_os = "android")]
pub fn read_clipboard_text() -> AppResult<String> {
    if let Ok(out) = std::process::Command::new("termux-clipboard-get").output() {
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).to_string());
        }
    }
    Ok(String::new())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn read_clipboard_text() -> AppResult<String> {
    Ok(String::new())
}

/// Validates that a URL uses strictly `http://` or `https://` with a real host and no control chars.
pub fn validate_safe_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err(AppError::InvalidInput("URL cannot be empty or contain control characters".into()));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|e| AppError::InvalidInput(format!("Invalid URL '{}': {}", trimmed, e)))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AppError::InvalidInput(format!(
                "Blocked unsafe URL scheme '{}://'. Only http:// and https:// are permitted.",
                other
            )));
        }
    }
    if parsed.host_str().is_none() {
        return Err(AppError::InvalidInput(format!(
            "URL '{}' must include a valid hostname",
            trimmed
        )));
    }
    Ok(parsed.to_string())
}

/// Opens a validated HTTP(S) URL in the user's default Windows browser via ShellExecuteW.
#[cfg(windows)]
pub fn open_url_in_browser(raw_url: &str) -> AppResult<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let safe_url = validate_safe_url(raw_url)?;
    let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target: Vec<u16> = safe_url.encode_utf16().chain(std::iter::once(0)).collect();

    let hinst = unsafe {
        ShellExecuteW(
            HWND(std::ptr::null_mut()),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) <= 32 {
        return Err(AppError::Interaction(format!(
            "ShellExecuteW failed to open URL '{}' (code={})",
            safe_url, hinst.0 as isize
        )));
    }
    Ok(safe_url)
}

#[cfg(target_os = "linux")]
pub fn open_url_in_browser(raw_url: &str) -> AppResult<String> {
    let safe_url = validate_safe_url(raw_url)?;
    std::process::Command::new("xdg-open")
        .arg(&safe_url)
        .spawn()
        .map_err(|e| AppError::Interaction(format!("xdg-open failed for '{}': {}", safe_url, e)))?;
    Ok(safe_url)
}

#[cfg(target_os = "macos")]
pub fn open_url_in_browser(raw_url: &str) -> AppResult<String> {
    let safe_url = validate_safe_url(raw_url)?;
    std::process::Command::new("/usr/bin/open")
        .arg(&safe_url)
        .spawn()
        .map_err(|e| AppError::Interaction(format!("macOS open failed for '{}': {}", safe_url, e)))?;
    Ok(safe_url)
}

#[cfg(target_os = "android")]
pub fn open_url_in_browser(raw_url: &str) -> AppResult<String> {
    let safe_url = validate_safe_url(raw_url)?;
    let launched = std::process::Command::new("/system/bin/am")
        .args([
            "start",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            &safe_url,
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        || std::process::Command::new("termux-open-url")
            .arg(&safe_url)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if !launched {
        return Err(AppError::Interaction(format!(
            "Failed to open URL '{}' via Android Activity Manager (/system/bin/am)",
            safe_url
        )));
    }
    Ok(safe_url)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn open_url_in_browser(raw_url: &str) -> AppResult<String> {
    validate_safe_url(raw_url)
}

/// Returns true if the physical mouse cursor is slammed into the top-left corner of the virtual desktop.
#[cfg(windows)]
pub fn is_corner_failsafe_active() -> bool {
    let (vx, vy, _, _) = virtual_screen_metrics();
    let (cx, cy) = get_cursor_position();
    cx <= vx + 2 && cy <= vy + 2
}

#[cfg(target_os = "linux")]
pub fn is_corner_failsafe_active() -> bool {
    if std::env::var("DISPLAY").is_err() {
        return false;
    }
    if let Ok(out) = std::process::Command::new("xdotool")
        .args(["getmouselocation", "--shell"])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let mut x = 999i32;
            let mut y = 999i32;
            for line in txt.lines() {
                if let Some(v) = line.strip_prefix("X=") {
                    x = v.trim().parse().unwrap_or(999);
                } else if let Some(v) = line.strip_prefix("Y=") {
                    y = v.trim().parse().unwrap_or(999);
                }
            }
            return x <= 2 && y <= 2;
        }
    }
    false
}

#[cfg(target_os = "macos")]
pub fn is_corner_failsafe_active() -> bool {
    let (cx, cy) = get_cursor_position();
    cx <= 2 && cy <= 2
}

#[cfg(target_os = "android")]
pub fn is_corner_failsafe_active() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn is_corner_failsafe_active() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_virtual_keys() {
        assert_eq!(parse_virtual_key("Ctrl"), Some(0x11));
        assert_eq!(parse_virtual_key("Cmd"), Some(0x5B));
        assert_eq!(parse_virtual_key("Option"), Some(0x12));
        assert_eq!(parse_virtual_key("Shift"), Some(0x10));
        assert_eq!(parse_virtual_key("Enter"), Some(0x0D));
        assert_eq!(parse_virtual_key("F12"), Some(0x7B));
        assert_eq!(parse_virtual_key("a"), Some(b'A' as u16));
        assert_eq!(parse_virtual_key("9"), Some(b'9' as u16));
        assert_eq!(parse_virtual_key("unknown_xyz"), None);
    }

    #[test]
    fn converts_multi_monitor_negative_virtual_coords() {
        // Left monitor at -1920..0, primary at 0..1920 -> total width 3840
        let (ax, ay) = to_absolute_virtual_coords(-1920, 0, -1920, 0, 3840, 1080);
        assert_eq!((ax, ay), (0, 0));
        let (bx, by) = to_absolute_virtual_coords(1919, 1079, -1920, 0, 3840, 1080);
        assert_eq!((bx, by), (65535, 65535));
    }

    #[test]
    fn validates_safe_http_https_urls_and_blocks_dangerous_schemes() {
        assert!(validate_safe_url("https://docs.python.org/3/").is_ok());
        assert!(validate_safe_url("http://localhost:8080/health").is_ok());
        assert!(validate_safe_url("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(validate_safe_url("javascript:alert(1)").is_err());
        assert!(validate_safe_url("ms-msdt:/id PCWDiagnostic").is_err());
        assert!(validate_safe_url("https://example.com\r\nEvil").is_err());
        assert!(validate_safe_url("").is_err());
    }

    #[test]
    fn maps_human_keys_to_x11_keysyms() {
        assert_eq!(to_x11_keysym("Enter"), "Return");
        assert_eq!(to_x11_keysym("Ctrl"), "ctrl");
        assert_eq!(to_x11_keysym("Backspace"), "BackSpace");
        assert_eq!(to_x11_keysym("f12"), "F12");
        assert_eq!(to_x11_keysym("Win"), "Super_L");
    }

    #[test]
    fn maps_human_keys_to_macos_virtual_keycodes() {
        assert_eq!(to_macos_keycode("Enter"), Some(36));
        assert_eq!(to_macos_keycode("Esc"), Some(53));
        assert_eq!(to_macos_keycode("Tab"), Some(48));
        assert_eq!(to_macos_keycode("Backspace"), Some(51));
        assert_eq!(to_macos_keycode("v"), Some(9));
        assert_eq!(to_macos_keycode("l"), Some(37));
        assert_eq!(to_macos_keycode("F12"), Some(111));
        assert_eq!(to_macos_keycode("unknown_key"), None);
    }

    #[test]
    fn maps_human_keys_to_android_keycodes_and_escapes_text() {
        assert_eq!(to_android_keycode("Home"), Some(3));
        assert_eq!(to_android_keycode("Back"), Some(4));
        assert_eq!(to_android_keycode("Esc"), Some(4));
        assert_eq!(to_android_keycode("Enter"), Some(66));
        assert_eq!(to_android_keycode("Backspace"), Some(67));
        assert_eq!(to_android_keycode("Delete"), Some(112));
        assert_eq!(to_android_keycode("Recents"), Some(187));
        assert_eq!(to_android_keycode("VolumeUp"), Some(24));
        assert_eq!(to_android_keycode("a"), Some(29));
        assert_eq!(to_android_keycode("0"), Some(7));
        assert_eq!(to_android_keycode("unknown_xyz"), None);

        assert_eq!(escape_android_input_text("hello world\r\n"), "hello%sworld");

        let (fx, fy, tx, ty, dur) = android_scroll_swipe_coords(Some(500), Some(1200), 0, -240);
        assert_eq!((fx, fy, tx, dur), (500, 1200, 500, 280));
        assert!(ty < fy, "negative delta_y should swipe finger upward to scroll down");
        let (_, fy2, _, ty2, _) = android_scroll_swipe_coords(Some(500), Some(1200), 0, 240);
        assert!(ty2 > fy2, "positive delta_y should swipe finger downward to scroll up");
    }
}
