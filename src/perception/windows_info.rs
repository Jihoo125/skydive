use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowOperation {
    Maximize,
    Minimize,
    Restore,
    SnapLeft,
    SnapRight,
    Close,
}

impl WindowOperation {
    pub fn parse_strict(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "maximize" | "max" => Some(Self::Maximize),
            "minimize" | "min" => Some(Self::Minimize),
            "restore" | "unmaximize" => Some(Self::Restore),
            "snap_left" | "left" => Some(Self::SnapLeft),
            "snap_right" | "right" => Some(Self::SnapRight),
            "close" => Some(Self::Close),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub class_name: String,
    pub process_id: u32,
    pub process_name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_foreground: bool,
    pub is_minimized: bool,
}

#[cfg(windows)]
fn resolve_process_name(pid: u32) -> String {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return String::new();
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let name = if QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
        {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&full)
                .to_string()
        } else {
            String::new()
        };
        let _ = CloseHandle(handle);
        name
    }
}

#[cfg(windows)]
fn inspect_hwnd(hwnd: windows::Win32::Foundation::HWND, fg_hwnd: isize) -> Option<WindowInfo> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        // Skip DWM-cloaked UWP background windows
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }

        let title_len = GetWindowTextLengthW(hwnd);
        if title_len <= 0 {
            return None;
        }
        let mut title_buf = vec![0u16; (title_len + 1) as usize];
        let read_len = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..read_len as usize])
            .trim()
            .to_string();
        if title.is_empty() {
            return None;
        }

        let mut class_buf = [0u16; 256];
        let class_len = GetClassNameW(hwnd, &mut class_buf);
        let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);

        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return None;
        }

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process_name = resolve_process_name(pid);

        let hwnd_val = hwnd.0 as isize;
        Some(WindowInfo {
            hwnd: hwnd_val,
            title,
            class_name,
            process_id: pid,
            process_name,
            x: rect.left,
            y: rect.top,
            width,
            height,
            is_foreground: hwnd_val == fg_hwnd,
            is_minimized: IsIconic(hwnd).as_bool(),
        })
    }
}

#[cfg(windows)]
pub fn list_visible_windows() -> AppResult<Vec<WindowInfo>> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow};

    struct EnumCtx {
        fg_hwnd: isize,
        windows: Vec<WindowInfo>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        if let Some(info) = inspect_hwnd(hwnd, ctx.fg_hwnd) {
            // Exclude our own transparent overlay window from visible desktop windows
            if info.title != "Open Skydive Overlay" {
                ctx.windows.push(info);
            }
        }
        BOOL(1)
    }

    let fg = unsafe { GetForegroundWindow().0 as isize };
    let mut ctx = EnumCtx {
        fg_hwnd: fg,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    Ok(ctx.windows)
}

/// Parses `wmctrl -lpG` lines into `WindowInfo` records.
pub fn parse_wmctrl_windows(output: &str, active_wid: Option<isize>) -> Vec<WindowInfo> {
    let mut list = Vec::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(wid_str) = parts.next() else { continue };
        let Some(_desk) = parts.next() else { continue };
        let Some(pid_str) = parts.next() else { continue };
        let Some(x_str) = parts.next() else { continue };
        let Some(y_str) = parts.next() else { continue };
        let Some(w_str) = parts.next() else { continue };
        let Some(h_str) = parts.next() else { continue };
        let Some(_host) = parts.next() else { continue };
        let title = parts.collect::<Vec<_>>().join(" ");
        if title.trim().is_empty() || title == "Open Skydive Overlay" {
            continue;
        }

        let wid = isize::from_str_radix(wid_str.trim_start_matches("0x"), 16).unwrap_or(0);
        if wid == 0 {
            continue;
        }
        let pid: u32 = pid_str.parse().unwrap_or(0);
        let x: i32 = x_str.parse().unwrap_or(0);
        let y: i32 = y_str.parse().unwrap_or(0);
        let width: i32 = w_str.parse().unwrap_or(0);
        let height: i32 = h_str.parse().unwrap_or(0);

        let process_name = if pid > 0 {
            std::fs::read_to_string(format!("/proc/{}/comm", pid))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };

        list.push(WindowInfo {
            hwnd: wid,
            title,
            class_name: String::new(),
            process_id: pid,
            process_name,
            x,
            y,
            width,
            height,
            is_foreground: active_wid.map(|a| a == wid).unwrap_or(false),
            is_minimized: false,
        });
    }
    list
}

#[cfg(target_os = "linux")]
fn linux_active_window_id() -> Option<isize> {
    let out = std::process::Command::new("xdotool")
        .arg("getactivewindow")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse::<isize>().ok()
}

#[cfg(target_os = "linux")]
pub fn list_visible_windows() -> AppResult<Vec<WindowInfo>> {
    let active_wid = linux_active_window_id();
    if let Ok(out) = std::process::Command::new("wmctrl").arg("-lpG").output() {
        if out.status.success() {
            return Ok(parse_wmctrl_windows(&String::from_utf8_lossy(&out.stdout), active_wid));
        }
    }
    Ok(Vec::new())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn list_visible_windows() -> AppResult<Vec<WindowInfo>> {
    Ok(Vec::new())
}

pub fn get_foreground_window() -> Option<WindowInfo> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return None;
        }
        inspect_hwnd(hwnd, hwnd.0 as isize)
    }
    #[cfg(target_os = "linux")]
    {
        let active_wid = linux_active_window_id()?;
        if let Ok(windows) = list_visible_windows() {
            if let Some(found) = windows.into_iter().find(|w| w.hwnd == active_wid) {
                return Some(found);
            }
        }
        let wid_s = active_wid.to_string();
        let title = std::process::Command::new("xdotool")
            .args(["getwindowname", &wid_s])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if title.is_empty() {
            return None;
        }
        let pid = std::process::Command::new("xdotool")
            .args(["getwindowpid", &wid_s])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok())
            .unwrap_or(0);
        let process_name = if pid > 0 {
            std::fs::read_to_string(format!("/proc/{}/comm", pid))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        Some(WindowInfo {
            hwnd: active_wid,
            title,
            class_name: String::new(),
            process_id: pid,
            process_name,
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            is_foreground: true,
            is_minimized: false,
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

#[cfg(windows)]
pub fn focus_window(
    hwnd: Option<isize>,
    title_contains: Option<&str>,
    process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let windows = list_visible_windows()?;
    let target = if let Some(h) = hwnd {
        windows.into_iter().find(|w| w.hwnd == h)
    } else {
        let title_q = title_contains.map(|s| s.to_ascii_lowercase());
        let proc_q = process_name.map(|s| s.to_ascii_lowercase());
        windows.into_iter().find(|w| {
            let title_ok = title_q
                .as_ref()
                .map(|q| w.title.to_ascii_lowercase().contains(q))
                .unwrap_or(true);
            let proc_ok = proc_q
                .as_ref()
                .map(|q| w.process_name.to_ascii_lowercase().contains(q))
                .unwrap_or(true);
            (title_q.is_some() || proc_q.is_some()) && title_ok && proc_ok
        })
    }
    .ok_or_else(|| {
        AppError::Interaction(format!(
            "Could not find a visible window matching hwnd={:?}, title={:?}, process={:?}",
            hwnd, title_contains, process_name
        ))
    })?;

    let target_hwnd = HWND(target.hwnd as *mut _);
    unsafe {
        if IsIconic(target_hwnd).as_bool() {
            let _ = ShowWindow(target_hwnd, SW_RESTORE);
        }
        let fg_hwnd = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg_hwnd, None);
        let cur_thread = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != cur_thread
            && AttachThreadInput(cur_thread, fg_thread, true).as_bool();

        let _ = BringWindowToTop(target_hwnd);
        let _ = SetForegroundWindow(target_hwnd);

        if attached {
            let _ = AttachThreadInput(cur_thread, fg_thread, false);
        }
    }

    Ok(target)
}

#[cfg(target_os = "linux")]
pub fn focus_window(
    hwnd: Option<isize>,
    title_contains: Option<&str>,
    process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    let windows = list_visible_windows()?;
    let target = if let Some(h) = hwnd {
        windows.into_iter().find(|w| w.hwnd == h)
    } else {
        let title_q = title_contains.map(|s| s.to_ascii_lowercase());
        let proc_q = process_name.map(|s| s.to_ascii_lowercase());
        windows.into_iter().find(|w| {
            let title_ok = title_q
                .as_ref()
                .map(|q| w.title.to_ascii_lowercase().contains(q))
                .unwrap_or(true);
            let proc_ok = proc_q
                .as_ref()
                .map(|q| w.process_name.to_ascii_lowercase().contains(q))
                .unwrap_or(true);
            (title_q.is_some() || proc_q.is_some()) && title_ok && proc_ok
        })
    }
    .ok_or_else(|| {
        AppError::Interaction(format!(
            "Could not find Linux window matching hwnd={:?}, title={:?}, process={:?} (install wmctrl/xdotool)",
            hwnd, title_contains, process_name
        ))
    })?;

    let hex_id = format!("0x{:x}", target.hwnd);
    let ok = std::process::Command::new("wmctrl")
        .args(["-i", "-a", &hex_id])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        || std::process::Command::new("xdotool")
            .args(["windowactivate", "--sync", &target.hwnd.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

    if !ok {
        return Err(AppError::Interaction(
            "Failed focusing Linux window (install wmctrl or xdotool on X11)".into(),
        ));
    }
    Ok(target)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn focus_window(
    _hwnd: Option<isize>,
    _title_contains: Option<&str>,
    _process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    Err(AppError::Interaction(
        "Window focus is not supported on this platform".into(),
    ))
}

#[cfg(windows)]
pub fn perform_window_action(
    operation: WindowOperation,
    hwnd: Option<isize>,
    title_contains: Option<&str>,
    process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        PostMessageW, SetWindowPos, ShowWindow, SWP_NOZORDER, SWP_SHOWWINDOW, SW_MAXIMIZE,
        SW_MINIMIZE, SW_RESTORE, WM_CLOSE,
    };

    let target = if hwnd.is_none() && title_contains.is_none() && process_name.is_none() {
        get_foreground_window().ok_or_else(|| {
            AppError::Interaction("No active foreground window available for window action".into())
        })?
    } else {
        let windows = list_visible_windows()?;
        if let Some(h) = hwnd {
            windows.into_iter().find(|w| w.hwnd == h)
        } else {
            let title_q = title_contains.map(|s| s.to_ascii_lowercase());
            let proc_q = process_name.map(|s| s.to_ascii_lowercase());
            windows.into_iter().find(|w| {
                let title_ok = title_q
                    .as_ref()
                    .map(|q| w.title.to_ascii_lowercase().contains(q))
                    .unwrap_or(true);
                let proc_ok = proc_q
                    .as_ref()
                    .map(|q| w.process_name.to_ascii_lowercase().contains(q))
                    .unwrap_or(true);
                (title_q.is_some() || proc_q.is_some()) && title_ok && proc_ok
            })
        }
        .ok_or_else(|| {
            AppError::Interaction(format!(
                "Could not find window for {:?} (hwnd={:?}, title={:?}, process={:?})",
                operation, hwnd, title_contains, process_name
            ))
        })?
    };

    let target_hwnd = HWND(target.hwnd as *mut _);
    unsafe {
        match operation {
            WindowOperation::Maximize => {
                let _ = ShowWindow(target_hwnd, SW_MAXIMIZE);
            }
            WindowOperation::Minimize => {
                let _ = ShowWindow(target_hwnd, SW_MINIMIZE);
            }
            WindowOperation::Restore => {
                let _ = ShowWindow(target_hwnd, SW_RESTORE);
            }
            WindowOperation::SnapLeft | WindowOperation::SnapRight => {
                let _ = ShowWindow(target_hwnd, SW_RESTORE);
                let hmon = MonitorFromWindow(target_hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    return Err(AppError::Interaction(
                        "Failed to query monitor work area for window snap".into(),
                    ));
                }
                let rc = mi.rcWork;
                let work_w = (rc.right - rc.left).max(200);
                let work_h = (rc.bottom - rc.top).max(200);
                let half_w = work_w / 2;
                let (nx, nw) = if operation == WindowOperation::SnapLeft {
                    (rc.left, half_w)
                } else {
                    (rc.left + half_w, work_w - half_w)
                };
                SetWindowPos(
                    target_hwnd,
                    HWND(std::ptr::null_mut()),
                    nx,
                    rc.top,
                    nw,
                    work_h,
                    SWP_NOZORDER | SWP_SHOWWINDOW,
                )
                .map_err(|e| {
                    AppError::Interaction(format!("SetWindowPos snap failed: {}", e.message()))
                })?;
            }
            WindowOperation::Close => {
                PostMessageW(target_hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|e| {
                    AppError::Interaction(format!("PostMessageW(WM_CLOSE) failed: {}", e.message()))
                })?;
            }
        }
    }

    Ok(target)
}

#[cfg(target_os = "linux")]
pub fn perform_window_action(
    operation: WindowOperation,
    hwnd: Option<isize>,
    title_contains: Option<&str>,
    process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    use std::process::Command;

    let target = if hwnd.is_none() && title_contains.is_none() && process_name.is_none() {
        get_foreground_window().ok_or_else(|| {
            AppError::Interaction("No active foreground Linux window detected".into())
        })?
    } else {
        focus_window(hwnd, title_contains, process_name)?
    };

    let hex_id = format!("0x{:x}", target.hwnd);
    let dec_id = target.hwnd.to_string();

    match operation {
        WindowOperation::Maximize => {
            let _ = Command::new("wmctrl")
                .args(["-i", "-r", &hex_id, "-b", "add,maximized_vert,maximized_horz"])
                .status();
        }
        WindowOperation::Restore => {
            let _ = Command::new("wmctrl")
                .args(["-i", "-r", &hex_id, "-b", "remove,maximized_vert,maximized_horz"])
                .status();
        }
        WindowOperation::Minimize => {
            let _ = Command::new("xdotool")
                .args(["windowminimize", &dec_id])
                .status();
        }
        WindowOperation::SnapLeft | WindowOperation::SnapRight => {
            let _ = Command::new("wmctrl")
                .args(["-i", "-r", &hex_id, "-b", "remove,maximized_vert,maximized_horz"])
                .status();
            let mons = crate::perception::capture::list_monitors().unwrap_or_default();
            let mon = mons
                .iter()
                .find(|m| m.is_primary)
                .or_else(|| mons.first());
            let (mx, my, mw, mh) = mon
                .map(|m| (m.work_x, m.work_y, m.work_width as i32, m.work_height as i32))
                .unwrap_or((0, 0, 1920, 1040));
            let half = (mw / 2).max(200);
            let (nx, nw) = if operation == WindowOperation::SnapLeft {
                (mx, half)
            } else {
                (mx + half, mw - half)
            };
            let geom = format!("0,{},{},{},{}", nx, my, nw, mh.max(200));
            let _ = Command::new("wmctrl")
                .args(["-i", "-r", &hex_id, "-e", &geom])
                .status();
        }
        WindowOperation::Close => {
            let _ = Command::new("wmctrl")
                .args(["-i", "-c", &hex_id])
                .status();
        }
    }
    Ok(target)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn perform_window_action(
    _operation: WindowOperation,
    _hwnd: Option<isize>,
    _title_contains: Option<&str>,
    _process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    Err(AppError::Interaction(
        "Window management actions are not supported on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_wmctrl_window_list() {
        let sample = "\
0x03400007  0 12345  100  80  1280 720  ubuntu-host Visual Studio Code
0x04200010  0 22334  0    0   1920 1040 ubuntu-host Firefox - Open Skydive
";
        let wins = parse_wmctrl_windows(sample, Some(0x04200010));
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].title, "Visual Studio Code");
        assert!(!wins[0].is_foreground);
        assert_eq!(wins[1].title, "Firefox - Open Skydive");
        assert!(wins[1].is_foreground);
        assert_eq!((wins[1].width, wins[1].height), (1920, 1040));
    }
}
