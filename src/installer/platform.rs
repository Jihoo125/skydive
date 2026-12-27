#[cfg(windows)]
use crate::error::AppError;
use crate::error::AppResult;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningAppProcess {
    pub pid: u32,
    pub name: String,
}

/// Renders a macOS `Info.plist` for the `Open Skydive.app` Spotlight/Launchpad bundle.
pub fn render_macos_info_plist(version: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Open Skydive</string>
  <key>CFBundleExecutable</key>
  <string>open-skydive</string>
  <key>CFBundleIdentifier</key>
  <string>org.openskydive.desktop</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Open Skydive</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>{}</string>
  <key>CFBundleVersion</key>
  <string>{}</string>
  <key>LSMinimumSystemVersion</key>
  <string>14.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSScreenCaptureUsageDescription</key>
  <string>Open Skydive captures your screen only while you instruct the desktop agent to observe your workspace.</string>
  <key>NSAppleEventsUsageDescription</key>
  <string>Open Skydive uses System Events to focus windows and send approved keyboard or mouse actions.</string>
</dict>
</plist>
"#,
        version, version
    )
}

/// Renders an XDG `.desktop` launcher entry for Linux desktops.
pub fn render_linux_desktop_entry(exec_path: &Path, icon_name: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Name=Open Skydive\n\
         Comment=Independent open-source pure-Rust AI desktop agent\n\
         Exec=\"{}\"\n\
         Icon={}\n\
         Terminal=false\n\
         Type=Application\n\
         Categories=Utility;Development;\n\
         StartupNotify=true\n",
        exec_path.display(),
        icon_name
    )
}

/// Detects any previously saved Open Skydive installation directory (Windows HKCU Registry / XDG default).
pub fn detect_previous_install_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        read_windows_install_dir_reg()
    }
    #[cfg(not(windows))]
    {
        let def = crate::installer::ops::default_install_dir();
        if def.join(crate::installer::ops::RECEIPT_FILENAME).is_file() {
            Some(def)
        } else {
            None
        }
    }
}

/// Detects live `open-skydive` / `skydive` processes (excluding the current installer PID)
/// that could hold file locks during an upgrade or uninstall.
pub fn detect_running_app_processes() -> Vec<RunningAppProcess> {
    let self_pid = std::process::id();
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };

        let mut out = Vec::new();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid != self_pid {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    let lower = name.to_ascii_lowercase();
                    if lower == "open-skydive.exe" || lower == "skydive.exe" {
                        out.push(RunningAppProcess { pid, name });
                    }
                }
                if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(snap);
        }
        out
    }
    #[cfg(target_os = "linux")]
    {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir("/proc") {
            for ent in rd.flatten() {
                let Ok(pid) = ent.file_name().to_string_lossy().parse::<u32>() else {
                    continue;
                };
                if pid == self_pid {
                    continue;
                }
                if let Ok(comm) = std::fs::read_to_string(ent.path().join("comm")) {
                    let name = comm.trim().to_string();
                    if name == "open-skydive" || name == "skydive" {
                        out.push(RunningAppProcess { pid, name });
                    }
                }
            }
        }
        out
    }
    #[cfg(target_os = "macos")]
    {
        let mut out = Vec::new();
        for name in ["open-skydive", "skydive"] {
            if let Ok(o) = std::process::Command::new("/usr/bin/pgrep")
                .args(["-x", name])
                .output()
            {
                if o.status.success() {
                    for line in String::from_utf8_lossy(&o.stdout).lines() {
                        if let Ok(pid) = line.trim().parse::<u32>() {
                            if pid != self_pid {
                                out.push(RunningAppProcess {
                                    pid,
                                    name: name.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
        out
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = self_pid;
        Vec::new()
    }
}

/// Terminates detected `open-skydive` / `skydive` processes cleanly so locked binaries can be upgraded.
pub fn terminate_running_app_processes(procs: &[RunningAppProcess]) -> usize {
    let mut terminated = 0usize;
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

        for p in procs {
            if let Ok(handle) = unsafe { OpenProcess(PROCESS_TERMINATE, false, p.pid) } {
                if unsafe { TerminateProcess(handle, 0) }.is_ok() {
                    terminated += 1;
                }
                unsafe {
                    let _ = CloseHandle(handle);
                }
            }
        }
        if terminated > 0 {
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        for p in procs {
            if std::process::Command::new("kill")
                .args(["-TERM", &p.pid.to_string()])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                terminated += 1;
            }
        }
        if terminated > 0 {
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = procs;
    }
    terminated
}

/// Creates a native Windows `.lnk` Shell Link using Win32 COM (`IShellLinkW` + `IPersistFile`).
#[cfg(windows)]
pub fn create_windows_shortcut(
    lnk_path: &Path,
    target_path: &Path,
    arguments: &str,
    working_dir: &Path,
    description: &str,
    icon_path: Option<&Path>,
) -> AppResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    fn to_wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let need_uninit = hr.is_ok();

    let res: AppResult<()> = (|| {
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| AppError::Internal(format!("COM CoCreateInstance(ShellLink) failed: {}", e)))?;

        let target_w = to_wide(target_path.as_os_str());
        let dir_w = to_wide(working_dir.as_os_str());
        let desc_w: Vec<u16> = description.encode_utf16().chain(std::iter::once(0)).collect();
        let args_w: Vec<u16> = arguments.encode_utf16().chain(std::iter::once(0)).collect();
        let lnk_w = to_wide(lnk_path.as_os_str());

        unsafe {
            link.SetPath(PCWSTR(target_w.as_ptr()))
                .map_err(|e| AppError::Internal(format!("IShellLinkW::SetPath failed: {}", e)))?;
            link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
                .map_err(|e| AppError::Internal(format!("IShellLinkW::SetWorkingDirectory failed: {}", e)))?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|e| AppError::Internal(format!("IShellLinkW::SetDescription failed: {}", e)))?;
            if !arguments.is_empty() {
                link.SetArguments(PCWSTR(args_w.as_ptr())).map_err(|e| {
                    AppError::Internal(format!("IShellLinkW::SetArguments failed: {}", e))
                })?;
            }
            if let Some(ico) = icon_path {
                if ico.is_file() {
                    let ico_w = to_wide(ico.as_os_str());
                    let _ = link.SetIconLocation(PCWSTR(ico_w.as_ptr()), 0);
                }
            }
            let persist: IPersistFile = link
                .cast()
                .map_err(|e| AppError::Internal(format!("Cast to IPersistFile failed: {}", e)))?;
            persist
                .Save(PCWSTR(lnk_w.as_ptr()), true)
                .map_err(|e| AppError::Internal(format!("IPersistFile::Save failed: {}", e)))?;
        }
        Ok(())
    })();

    if need_uninit {
        unsafe { CoUninitialize() };
    }
    res
}

/// Creates Start Menu / Application Launcher & optional Desktop shortcuts on Windows or Linux.
pub fn create_os_shortcuts(
    install_dir: &Path,
    create_start_menu: bool,
    create_desktop: bool,
) -> AppResult<Vec<String>> {
    let mut created = Vec::new();

    #[cfg(windows)]
    {
        let gui_exe = install_dir.join("open-skydive.exe");
        let uninst_exe = install_dir.join("Uninstall.exe");
        let icon_file = install_dir.join("icon.ico");
        let icon_opt = if icon_file.is_file() {
            Some(icon_file.as_path())
        } else {
            Some(gui_exe.as_path())
        };

        if create_start_menu {
            if let Ok(appdata) = std::env::var("APPDATA") {
                let sm_dir = PathBuf::from(appdata)
                    .join("Microsoft\\Windows\\Start Menu\\Programs\\Open Skydive");
                let app_lnk = sm_dir.join("Open Skydive.lnk");
                create_windows_shortcut(
                    &app_lnk,
                    &gui_exe,
                    "",
                    install_dir,
                    "Open Skydive — Pure-Rust AI Desktop Agent",
                    icon_opt,
                )?;
                created.push(app_lnk.display().to_string());

                if uninst_exe.is_file() {
                    let un_lnk = sm_dir.join("Uninstall Open Skydive.lnk");
                    let _ = create_windows_shortcut(
                        &un_lnk,
                        &uninst_exe,
                        "--uninstall",
                        install_dir,
                        "Uninstall or Repair Open Skydive",
                        icon_opt,
                    );
                    created.push(un_lnk.display().to_string());
                }
            }
        }

        if create_desktop {
            if let Ok(profile) = std::env::var("USERPROFILE") {
                let desk_lnk = PathBuf::from(profile).join("Desktop\\Open Skydive.lnk");
                create_windows_shortcut(
                    &desk_lnk,
                    &gui_exe,
                    "",
                    install_dir,
                    "Open Skydive — Pure-Rust AI Desktop Agent",
                    icon_opt,
                )?;
                created.push(desk_lnk.display().to_string());
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let gui_bin = install_dir.join("open-skydive");
        if let Ok(home) = std::env::var("HOME") {
            let home_p = PathBuf::from(&home);
            let icon_src = install_dir.join("open-skydive.png");
            if icon_src.is_file() {
                let icon_dst = home_p.join(".local/share/icons/hicolor/128x128/apps/open-skydive.png");
                if let Some(parent) = icon_dst.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::copy(&icon_src, &icon_dst);
            }

            let desktop_content = render_linux_desktop_entry(&gui_bin, "open-skydive");
            if create_start_menu {
                let app_desktop = home_p.join(".local/share/applications/open-skydive.desktop");
                if let Some(parent) = app_desktop.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&app_desktop, &desktop_content)?;
                created.push(app_desktop.display().to_string());
            }
            if create_desktop {
                let desk_dir = home_p.join("Desktop");
                if desk_dir.is_dir() {
                    let desk_file = desk_dir.join("open-skydive.desktop");
                    std::fs::write(&desk_file, &desktop_content)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(&desk_file, std::fs::Permissions::from_mode(0o755));
                    }
                    created.push(desk_file.display().to_string());
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if create_start_menu {
            if let Ok(home) = std::env::var("HOME") {
                let app_bundle = PathBuf::from(&home).join("Applications/Open Skydive.app");
                let macos_dir = app_bundle.join("Contents/MacOS");
                let res_dir = app_bundle.join("Contents/Resources");
                std::fs::create_dir_all(&macos_dir)?;
                std::fs::create_dir_all(&res_dir)?;
                let plist = render_macos_info_plist(env!("CARGO_PKG_VERSION"));
                std::fs::write(app_bundle.join("Contents/Info.plist"), plist)?;
                let launcher = macos_dir.join("open-skydive");
                let target_bin = install_dir.join("open-skydive");
                let script = format!("#!/bin/sh\nexec \"{}\" \"$@\"\n", target_bin.display());
                std::fs::write(&launcher, script)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755));
                }
                let icon_src = install_dir.join("open-skydive.png");
                if icon_src.is_file() {
                    let _ = std::fs::copy(&icon_src, res_dir.join("open-skydive.png"));
                }
                created.push(app_bundle.display().to_string());
            }
        }
        let _ = create_desktop;
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (install_dir, create_start_menu, create_desktop);
    }

    Ok(created)
}

/// Removes Start Menu / Application Menu and Desktop shortcuts created by Open Skydive.
pub fn remove_os_shortcuts() {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let sm_dir = PathBuf::from(appdata)
                .join("Microsoft\\Windows\\Start Menu\\Programs\\Open Skydive");
            let _ = std::fs::remove_dir_all(&sm_dir);
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let desk_lnk = PathBuf::from(profile).join("Desktop\\Open Skydive.lnk");
            let _ = std::fs::remove_file(&desk_lnk);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let home_p = PathBuf::from(home);
            let _ = std::fs::remove_file(home_p.join(".local/share/applications/open-skydive.desktop"));
            let _ = std::fs::remove_file(home_p.join("Desktop/open-skydive.desktop"));
            let _ = std::fs::remove_file(
                home_p.join(".local/share/icons/hicolor/128x128/apps/open-skydive.png"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let app_bundle = PathBuf::from(home).join("Applications/Open Skydive.app");
            let _ = std::fs::remove_dir_all(&app_bundle);
        }
    }
}

#[cfg(windows)]
const UNINSTALL_REG_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\OpenSkydive";
#[cfg(windows)]
const APP_REG_SUBKEY: &str = "Software\\Open Skydive";

#[cfg(windows)]
fn set_reg_sz(hkey: windows::Win32::System::Registry::HKEY, name: &str, value: &str) -> AppResult<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetValueExW, REG_SZ};

    let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2) };
    let status = unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(bytes)) };
    if status.is_err() {
        return Err(AppError::Internal(format!(
            "Failed writing registry value '{}': {:?}",
            name, status
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn set_reg_dword(hkey: windows::Win32::System::Registry::HKEY, name: &str, value: u32) -> AppResult<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetValueExW, REG_DWORD};

    let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = value.to_le_bytes();
    let status = unsafe { RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(&bytes)) };
    if status.is_err() {
        return Err(AppError::Internal(format!(
            "Failed writing registry DWORD '{}': {:?}",
            name, status
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn read_windows_install_dir_reg() -> Option<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE,
    };

    let sub_w: Vec<u16> = APP_REG_SUBKEY.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut hkey) }.is_err() {
        return None;
    }
    let name_w: Vec<u16> = "InstallDir".encode_utf16().chain(std::iter::once(0)).collect();
    let mut reg_type = REG_VALUE_TYPE::default();
    let mut byte_len = 0u32;
    let ok = unsafe {
        RegQueryValueExW(hkey, PCWSTR(name_w.as_ptr()), None, Some(&mut reg_type), None, Some(&mut byte_len))
    }
    .is_ok();
    let mut result = None;
    if ok && byte_len >= 2 {
        let mut buf = vec![0u8; byte_len as usize];
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut reg_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        }
        .is_ok()
        {
            let u16s: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&c| c != 0)
                .collect();
            let s = String::from_utf16_lossy(&u16s).trim().to_string();
            if !s.is_empty() {
                result = Some(PathBuf::from(s));
            }
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

/// Registers Open Skydive in Windows Add/Remove Programs (`HKCU\...\Uninstall\OpenSkydive`).
pub fn register_os_uninstaller(
    install_dir: &Path,
    version: &str,
    total_bytes: u64,
) -> AppResult<()> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE,
        };

        let dir_str = install_dir.to_string_lossy().to_string();
        let uninst_exe = install_dir.join("Uninstall.exe");
        let icon_path = {
            let ico = install_dir.join("icon.ico");
            if ico.is_file() {
                ico.to_string_lossy().to_string()
            } else {
                install_dir.join("open-skydive.exe").to_string_lossy().to_string()
            }
        };

        // 1. Save HKCU\Software\Open Skydive\InstallDir
        let app_sub_w: Vec<u16> = APP_REG_SUBKEY.encode_utf16().chain(std::iter::once(0)).collect();
        let mut app_key = HKEY::default();
        if unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(app_sub_w.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut app_key,
                None,
            )
        }
        .is_ok()
        {
            let _ = set_reg_sz(app_key, "InstallDir", &dir_str);
            let _ = set_reg_sz(app_key, "Version", version);
            unsafe {
                let _ = RegCloseKey(app_key);
            }
        }

        // 2. Write Add/Remove Programs Uninstall entry
        let sub_w: Vec<u16> = UNINSTALL_REG_SUBKEY
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub_w.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
        };
        if status.is_err() {
            return Err(AppError::Internal(format!(
                "Failed creating Windows Uninstall registry key: {:?}",
                status
            )));
        }

        let res: AppResult<()> = (|| {
            set_reg_sz(hkey, "DisplayName", "Open Skydive")?;
            set_reg_sz(hkey, "DisplayVersion", version)?;
            set_reg_sz(hkey, "Publisher", "Open Skydive Contributors")?;
            set_reg_sz(hkey, "InstallLocation", &dir_str)?;
            set_reg_sz(hkey, "DisplayIcon", &icon_path)?;
            set_reg_sz(
                hkey,
                "UninstallString",
                &format!("\"{}\" --uninstall", uninst_exe.display()),
            )?;
            set_reg_sz(
                hkey,
                "QuietUninstallString",
                &format!("\"{}\" --uninstall --silent", uninst_exe.display()),
            )?;
            set_reg_sz(hkey, "URLInfoAbout", "https://github.com/Jihoo125/skydive")?;
            set_reg_dword(hkey, "EstimatedSize", ((total_bytes / 1024).max(1)) as u32)?;
            set_reg_dword(hkey, "NoModify", 0)?;
            set_reg_dword(hkey, "NoRepair", 0)?;
            Ok(())
        })();

        unsafe {
            let _ = RegCloseKey(hkey);
        }
        res?;
    }
    #[cfg(not(windows))]
    {
        let _ = (install_dir, version, total_bytes);
    }
    Ok(())
}

/// Removes Windows Add/Remove Programs registry keys cleanly on uninstall.
pub fn unregister_os_uninstaller() {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};

        for sub in [UNINSTALL_REG_SUBKEY, APP_REG_SUBKEY] {
            let sub_w: Vec<u16> = sub.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()));
            }
        }
    }
}

/// On Windows, schedules clean post-exit removal of the currently executing `Uninstall.exe`
/// (and empty parent install folder) via Win32 `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` fallback
/// plus a brief detached cleanup helper if possible.
pub fn schedule_windows_self_delete(self_exe: &Path, install_dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};

        let exe_w: Vec<u16> = self_exe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dir_w: Vec<u16> = install_dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let _ = MoveFileExW(PCWSTR(exe_w.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
            let _ = MoveFileExW(PCWSTR(dir_w.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (self_exe, install_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_linux_xdg_desktop_entry() {
        let entry = render_linux_desktop_entry(
            Path::new("/home/user/.local/share/open-skydive/open-skydive"),
            "open-skydive",
        );
        assert!(entry.contains("[Desktop Entry]"));
        assert!(entry.contains("Name=Open Skydive"));
        assert!(entry.contains("Exec=\"/home/user/.local/share/open-skydive/open-skydive\""));
        assert!(entry.contains("Icon=open-skydive"));
    }

    #[test]
    fn renders_valid_macos_info_plist() {
        let plist = render_macos_info_plist("0.8.0");
        assert!(plist.contains("<string>org.openskydive.desktop</string>"));
        assert!(plist.contains("<string>0.8.0</string>"));
        assert!(plist.contains("NSScreenCaptureUsageDescription"));
        assert!(plist.contains("NSAppleEventsUsageDescription"));
    }

    #[test]
    fn android_packaging_manifest_and_scripts_are_valid_and_lf_normalized() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packaging/android");
        let manifest = std::fs::read_to_string(root.join("AndroidManifest.xml")).unwrap();
        assert!(manifest.contains("package=\"org.openskydive.android\""));
        assert!(manifest.contains("android:extractNativeLibs=\"true\""));
        assert!(manifest.contains("android:allowBackup=\"false\""));
        assert!(manifest.contains("SkydiveAccessibilityService"));

        let acc = std::fs::read_to_string(root.join("res/xml/accessibility_service_config.xml"))
            .unwrap();
        assert!(acc.contains("android:canPerformGestures=\"true\""));
        assert!(acc.contains("android:canRetrieveWindowContent=\"true\""));

        let main_java =
            std::fs::read_to_string(root.join("java/org/openskydive/android/MainActivity.java"))
                .unwrap();
        assert!(main_java.contains("OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY"));
        assert!(main_java.contains("OPEN_SKYDIVE_DATA_DIR"));
        assert!(main_java.contains("libskydive_engine.so"));

        let acc_java = std::fs::read_to_string(
            root.join("java/org/openskydive/android/SkydiveAccessibilityService.java"),
        )
        .unwrap();
        assert!(acc_java.contains("isPassword()"));

        for script in ["build-apk.sh", "build-termux.sh"] {
            let bytes = std::fs::read(root.join(script)).unwrap();
            assert!(
                !bytes.contains(&b'\r'),
                "packaging/android/{} must use Unix LF line endings (no CR bytes)",
                script
            );
            assert!(bytes.starts_with(b"#!/usr/bin/env bash\n"));
        }
    }

    #[test]
    fn running_process_detector_never_includes_current_process() {
        let self_pid = std::process::id();
        let found = detect_running_app_processes();
        assert!(found.iter().all(|p| p.pid != self_pid));
    }

    #[cfg(windows)]
    #[test]
    fn creates_valid_native_win32_com_lnk_shortcut_file() {
        let tmp = tempfile::tempdir().unwrap();
        let fake_exe = tmp.path().join("open-skydive.exe");
        std::fs::write(&fake_exe, b"MZ").unwrap();
        let lnk = tmp.path().join("Open Skydive.lnk");

        create_windows_shortcut(
            &lnk,
            &fake_exe,
            "",
            tmp.path(),
            "Open Skydive Test Shortcut",
            None,
        )
        .unwrap();

        let bytes = std::fs::read(&lnk).unwrap();
        // Standard Windows Shell Link (.lnk) binary header magic: 0x0000004C
        assert!(bytes.len() > 76);
        assert_eq!(&bytes[0..4], &[0x4C, 0x00, 0x00, 0x00]);
    }
}
