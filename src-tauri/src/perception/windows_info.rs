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

#[cfg(not(windows))]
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
    #[cfg(not(windows))]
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

#[cfg(not(windows))]
pub fn focus_window(
    _hwnd: Option<isize>,
    _title_contains: Option<&str>,
    _process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    Err(AppError::Interaction(
        "Window focus is only supported on Windows".into(),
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

#[cfg(not(windows))]
pub fn perform_window_action(
    _operation: WindowOperation,
    _hwnd: Option<isize>,
    _title_contains: Option<&str>,
    _process_name: Option<&str>,
) -> AppResult<WindowInfo> {
    Err(AppError::Interaction(
        "Window management actions are only supported on Windows".into(),
    ))
}
