#[cfg(not(target_os = "android"))]
pub mod gui;
pub mod ops;
pub mod payload;
pub mod platform;

use crate::error::AppResult;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Persisted metadata written into `<install_dir>/install-receipt.json` so upgrades,
/// integrity repairs, and uninstalls operate strictly on Open Skydive-managed files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallReceipt {
    pub schema_version: u32,
    pub app_name: String,
    pub version: String,
    pub target_os: String,
    pub target_arch: String,
    pub install_dir: String,
    pub installed_at: DateTime<Utc>,
    pub added_to_path: bool,
    pub start_menu_shortcut: bool,
    pub desktop_shortcut: bool,
    pub files: Vec<InstalledFileRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledFileRecord {
    pub rel_path: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub executable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallStage {
    Validating,
    VerifyingPayload,
    Extracting,
    FinalizingFiles,
    ConfiguringOs,
    WritingReceipt,
    Completed,
    RollingBack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallProgressEvent {
    pub stage: InstallStage,
    pub fraction: f32,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub install_dir: PathBuf,
    /// Optional unpacked source directory (dev fallback when no embedded payload is attached).
    pub source_dir: Option<PathBuf>,
    /// Override path to the self-extracting installer binary (defaults to `current_exe`).
    pub self_exe_override: Option<PathBuf>,
    pub add_to_path: bool,
    pub create_start_menu_shortcut: bool,
    pub create_desktop_shortcut: bool,
    pub register_os_uninstaller: bool,
    pub force_close_running: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            install_dir: ops::default_install_dir(),
            source_dir: None,
            self_exe_override: None,
            add_to_path: true,
            create_start_menu_shortcut: true,
            create_desktop_shortcut: false,
            register_os_uninstaller: true,
            force_close_running: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallResult {
    pub install_dir: String,
    pub version: String,
    pub previous_version: Option<String>,
    pub files_installed: usize,
    pub total_bytes: u64,
    pub added_to_path: bool,
    pub shortcuts_created: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct UninstallOptions {
    pub install_dir: PathBuf,
    pub remove_user_data: bool,
    pub unregister_os: bool,
    pub force_close_running: bool,
}

impl Default for UninstallOptions {
    fn default() -> Self {
        Self {
            install_dir: ops::default_install_dir(),
            remove_user_data: false,
            unregister_os: true,
            force_close_running: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallIntegrityReport {
    pub version: String,
    pub install_dir: String,
    pub total_files: usize,
    pub verified_ok: usize,
    pub missing_files: Vec<String>,
    pub corrupted_files: Vec<String>,
    pub intact: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallResult {
    pub install_dir: String,
    pub files_removed: usize,
    pub path_removed: bool,
    pub user_data_removed: bool,
    pub deferred_self_delete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupCliAction {
    LaunchGui {
        uninstall_mode: bool,
        install_dir: Option<PathBuf>,
        source_dir: Option<PathBuf>,
    },
    Pack {
        stub_exe: Option<PathBuf>,
        payload_dir: PathBuf,
        out_exe: PathBuf,
        version: Option<String>,
    },
    PackPayload {
        payload_dir: PathBuf,
        out_file: PathBuf,
        version: Option<String>,
    },
    Verify {
        target_exe: Option<PathBuf>,
        as_json: bool,
    },
    CheckInstall {
        install_dir: PathBuf,
        as_json: bool,
    },
    SilentInstall {
        install_dir: PathBuf,
        source_dir: Option<PathBuf>,
        add_to_path: bool,
        start_menu_shortcut: bool,
        desktop_shortcut: bool,
        no_os_register: bool,
        force_close: bool,
        log_file: Option<PathBuf>,
        as_json: bool,
    },
    SilentUninstall {
        install_dir: PathBuf,
        remove_user_data: bool,
        no_os_unregister: bool,
        force_close: bool,
        log_file: Option<PathBuf>,
        as_json: bool,
    },
    Help,
    Version,
}

pub fn setup_usage() -> &'static str {
    r#"Open Skydive Pure-Rust Custom Installer (open-skydive-setup)

USAGE:
  open-skydive-setup [OPTIONS]

MODES:
  (no args)                      Launch interactive Pure-Rust Fluent Installer
  --install --silent [OPTIONS]   Unattended installation
  --uninstall [--silent]         Uninstall Open Skydive (preserves user data by default)
  --verify [--file <exe>]        Verify embedded self-extracting payload SHA-256 & manifest
  --check-install [--dir <path>] Verify SHA-256 integrity of an existing installation
  --pack --payload-dir <dir> --out <exe> [--stub <exe>] [--set-version <ver>]
                                 Build a single-file self-extracting Pure-Rust installer
  --pack-payload --payload-dir <dir> --out <file> [--set-version <ver>]
                                 Build a standalone .skydinst payload container (for signed macOS .app bundles)

OPTIONS:
  --dir <path>                   Custom installation directory
  --source-dir <dir>             Install from an unpacked directory (development fallback)
  --add-to-path / --no-path      Control adding skydive CLI to User PATH (default: add)
  --desktop-shortcut             Create Desktop shortcut (silent install)
  --no-start-menu                Skip Start Menu / Application menu shortcut
  --no-os-register               Skip Windows Registry / XDG registration (isolated tests)
  --remove-user-data             Also delete %APPDATA%/org.openskydive.desktop on uninstall
  --force-close                  Close running open-skydive / skydive instances before install
  --log <file>                   Write timestamped install/uninstall transcript to a log file
  --json                         Emit structured JSON result
  -h, --help                     Show this help message
  -V, --version                  Show installer version
"#
}

/// Parses CLI flags for `open-skydive-setup` (auto-detecting `Uninstall.exe` invocation name).
pub fn parse_setup_args(args: &[String], invoked_as_uninstaller: bool) -> Result<SetupCliAction, String> {
    let mut pack = false;
    let mut pack_payload = false;
    let mut verify = false;
    let mut check_install = false;
    let mut install = false;
    let mut uninstall = invoked_as_uninstaller;
    let mut silent = false;
    let mut as_json = false;
    let mut add_to_path = true;
    let mut start_menu_shortcut = true;
    let mut desktop_shortcut = false;
    let mut no_os_register = false;
    let mut remove_user_data = false;
    let mut force_close = false;

    let mut dir: Option<PathBuf> = None;
    let mut source_dir: Option<PathBuf> = None;
    let mut stub_exe: Option<PathBuf> = None;
    let mut payload_dir: Option<PathBuf> = None;
    let mut out_exe: Option<PathBuf> = None;
    let mut target_exe: Option<PathBuf> = None;
    let mut log_file: Option<PathBuf> = None;
    let mut version: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(SetupCliAction::Help),
            "-V" | "--version" => return Ok(SetupCliAction::Version),
            "--pack" => {
                pack = true;
                i += 1;
            }
            "--pack-payload" => {
                pack_payload = true;
                i += 1;
            }
            "--verify" => {
                verify = true;
                i += 1;
            }
            "--check-install" => {
                check_install = true;
                i += 1;
            }
            "--install" => {
                install = true;
                uninstall = false;
                i += 1;
            }
            "--uninstall" => {
                uninstall = true;
                install = false;
                i += 1;
            }
            "--silent" | "-S" | "/S" => {
                silent = true;
                i += 1;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--add-to-path" => {
                add_to_path = true;
                i += 1;
            }
            "--no-path" => {
                add_to_path = false;
                i += 1;
            }
            "--desktop-shortcut" => {
                desktop_shortcut = true;
                i += 1;
            }
            "--no-start-menu" => {
                start_menu_shortcut = false;
                i += 1;
            }
            "--no-os-register" => {
                no_os_register = true;
                i += 1;
            }
            "--remove-user-data" => {
                remove_user_data = true;
                i += 1;
            }
            "--force-close" => {
                force_close = true;
                i += 1;
            }
            "--dir" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--dir requires a directory path".to_string())?;
                dir = Some(PathBuf::from(v));
                i += 2;
            }
            "--source-dir" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--source-dir requires a directory path".to_string())?;
                source_dir = Some(PathBuf::from(v));
                i += 2;
            }
            "--stub" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--stub requires a binary path".to_string())?;
                stub_exe = Some(PathBuf::from(v));
                i += 2;
            }
            "--payload-dir" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--payload-dir requires a directory path".to_string())?;
                payload_dir = Some(PathBuf::from(v));
                i += 2;
            }
            "--out" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--out requires an output file path".to_string())?;
                out_exe = Some(PathBuf::from(v));
                i += 2;
            }
            "--file" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--file requires an installer binary path".to_string())?;
                target_exe = Some(PathBuf::from(v));
                i += 2;
            }
            "--log" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--log requires a log file path".to_string())?;
                log_file = Some(PathBuf::from(v));
                i += 2;
            }
            "--set-version" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--set-version requires a version string".to_string())?;
                version = Some(v.clone());
                i += 2;
            }
            other => {
                return Err(format!(
                    "Unknown installer flag '{}'. Run with --help for usage.",
                    other
                ));
            }
        }
    }

    if pack {
        let pdir = payload_dir.ok_or_else(|| "--pack requires --payload-dir <dir>".to_string())?;
        let out = out_exe.ok_or_else(|| "--pack requires --out <file>".to_string())?;
        return Ok(SetupCliAction::Pack {
            stub_exe,
            payload_dir: pdir,
            out_exe: out,
            version,
        });
    }

    if pack_payload {
        let pdir =
            payload_dir.ok_or_else(|| "--pack-payload requires --payload-dir <dir>".to_string())?;
        let out = out_exe.ok_or_else(|| "--pack-payload requires --out <file>".to_string())?;
        return Ok(SetupCliAction::PackPayload {
            payload_dir: pdir,
            out_file: out,
            version,
        });
    }

    if verify {
        return Ok(SetupCliAction::Verify { target_exe, as_json });
    }

    if check_install {
        let target_dir = dir
            .or_else(platform::detect_previous_install_dir)
            .unwrap_or_else(ops::default_install_dir);
        return Ok(SetupCliAction::CheckInstall {
            install_dir: target_dir,
            as_json,
        });
    }

    if silent || install {
        let target_dir = dir.unwrap_or_else(ops::default_install_dir);
        if uninstall && !install {
            return Ok(SetupCliAction::SilentUninstall {
                install_dir: target_dir,
                remove_user_data,
                no_os_unregister: no_os_register,
                force_close,
                log_file,
                as_json,
            });
        }
        return Ok(SetupCliAction::SilentInstall {
            install_dir: target_dir,
            source_dir,
            add_to_path,
            start_menu_shortcut,
            desktop_shortcut,
            no_os_register,
            force_close,
            log_file,
            as_json,
        });
    }

    Ok(SetupCliAction::LaunchGui {
        uninstall_mode: uninstall,
        install_dir: dir,
        source_dir,
    })
}

/// Runs the `open-skydive-setup` CLI entrypoint and returns an OS exit code.
pub fn run_setup_cli(args: &[String]) -> AppResult<i32> {
    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();
    let invoked_as_uninstaller = exe_name.contains("uninstall");

    let action = match parse_setup_args(args, invoked_as_uninstaller) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("Error: {}", msg);
            return Ok(2);
        }
    };

    match action {
        SetupCliAction::Help => {
            print!("{}", setup_usage());
            Ok(0)
        }
        SetupCliAction::Version => {
            println!("open-skydive-setup {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        SetupCliAction::Pack {
            stub_exe,
            payload_dir,
            out_exe,
            version,
        } => {
            let stub = match stub_exe {
                Some(p) => p,
                None => std::env::current_exe()?,
            };
            let ver = version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
            let info = payload::pack_self_extracting_installer(&stub, &payload_dir, &ver, &out_exe)?;
            println!(
                "Packed Pure-Rust installer: {} (version={}, files={}, payload={} bytes, sha256={})",
                out_exe.display(),
                info.manifest.version,
                info.manifest.files.len(),
                info.payload_len,
                &info.archive_sha256[..16]
            );
            Ok(0)
        }
        SetupCliAction::PackPayload {
            payload_dir,
            out_file,
            version,
        } => {
            let ver = version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
            let info = payload::pack_standalone_payload_container(&payload_dir, &ver, &out_file)?;
            println!(
                "Packed standalone Pure-Rust installer payload: {} (version={}, files={}, payload={} bytes, sha256={})",
                out_file.display(),
                info.manifest.version,
                info.manifest.files.len(),
                info.payload_len,
                &info.archive_sha256[..16]
            );
            Ok(0)
        }
        SetupCliAction::Verify {
            target_exe,
            as_json,
        } => {
            let base_path = match target_exe {
                Some(p) => p,
                None => std::env::current_exe()?,
            };
            let resolved = payload::resolve_installer_payload_path(&base_path)?
                .unwrap_or(base_path);
            match payload::inspect_embedded_payload(&resolved)? {
                Some(info) => {
                    if as_json {
                        println!("{}", serde_json::to_string_pretty(&info)?);
                    } else {
                        println!(
                            "OK: Valid Open Skydive v{} installer payload ({} files, {} bytes, sha256={})",
                            info.manifest.version,
                            info.manifest.files.len(),
                            info.payload_len,
                            info.archive_sha256
                        );
                    }
                    Ok(0)
                }
                None => {
                    eprintln!(
                        "No embedded or bundle payload found for '{}' (unpacked stub binary).",
                        resolved.display()
                    );
                    Ok(1)
                }
            }
        }
        SetupCliAction::CheckInstall {
            install_dir,
            as_json,
        } => {
            let report = ops::verify_installed_files(&install_dir)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if report.intact {
                println!(
                    "OK: Open Skydive v{} at '{}' is intact ({}/{} files SHA-256 verified).",
                    report.version, report.install_dir, report.verified_ok, report.total_files
                );
            } else {
                eprintln!(
                    "INTEGRITY ISSUES in Open Skydive v{} at '{}': {} ok, {} missing, {} corrupted.",
                    report.version,
                    report.install_dir,
                    report.verified_ok,
                    report.missing_files.len(),
                    report.corrupted_files.len()
                );
                for f in &report.missing_files {
                    eprintln!("  MISSING   : {}", f);
                }
                for f in &report.corrupted_files {
                    eprintln!("  CORRUPTED : {}", f);
                }
            }
            Ok(if report.intact { 0 } else { 1 })
        }
        SetupCliAction::SilentInstall {
            install_dir,
            source_dir,
            add_to_path,
            start_menu_shortcut,
            desktop_shortcut,
            no_os_register,
            force_close,
            log_file,
            as_json,
        } => {
            let opts = InstallOptions {
                install_dir,
                source_dir,
                self_exe_override: None,
                add_to_path,
                create_start_menu_shortcut: start_menu_shortcut,
                create_desktop_shortcut: desktop_shortcut,
                register_os_uninstaller: !no_os_register,
                force_close_running: force_close,
            };
            let mut transcript = Vec::new();
            let exec_res = ops::execute_install(&opts, |ev| {
                let line = format_transcript_line(&ev);
                if !as_json {
                    println!("{}", line);
                }
                transcript.push(line);
            });
            match exec_res {
                Ok(result) => {
                    transcript.push(format!(
                        "[{}] SUCCESS Installed v{} to {} ({} files, {} bytes)",
                        Utc::now().to_rfc3339(),
                        result.version,
                        result.install_dir,
                        result.files_installed,
                        result.total_bytes
                    ));
                    write_optional_transcript(log_file.as_deref(), &transcript);
                    if as_json {
                        println!("{}", serde_json::to_string_pretty(&result)?);
                    } else {
                        println!(
                            "Installed Open Skydive v{} to {} ({} files, {} bytes).",
                            result.version,
                            result.install_dir,
                            result.files_installed,
                            result.total_bytes
                        );
                    }
                    Ok(0)
                }
                Err(err) => {
                    transcript.push(format!("[{}] ERROR {}", Utc::now().to_rfc3339(), err));
                    write_optional_transcript(log_file.as_deref(), &transcript);
                    Err(err)
                }
            }
        }
        SetupCliAction::SilentUninstall {
            install_dir,
            remove_user_data,
            no_os_unregister,
            force_close,
            log_file,
            as_json,
        } => {
            let opts = UninstallOptions {
                install_dir,
                remove_user_data,
                unregister_os: !no_os_unregister,
                force_close_running: force_close,
            };
            let mut transcript = Vec::new();
            let exec_res = ops::execute_uninstall(&opts, |ev| {
                let line = format_transcript_line(&ev);
                if !as_json {
                    println!("{}", line);
                }
                transcript.push(line);
            });
            match exec_res {
                Ok(result) => {
                    transcript.push(format!(
                        "[{}] SUCCESS Uninstalled from {} ({} files removed)",
                        Utc::now().to_rfc3339(),
                        result.install_dir,
                        result.files_removed
                    ));
                    write_optional_transcript(log_file.as_deref(), &transcript);
                    if as_json {
                        println!("{}", serde_json::to_string_pretty(&result)?);
                    } else {
                        println!(
                            "Uninstalled Open Skydive from {} ({} files removed).",
                            result.install_dir, result.files_removed
                        );
                    }
                    Ok(0)
                }
                Err(err) => {
                    transcript.push(format!("[{}] ERROR {}", Utc::now().to_rfc3339(), err));
                    write_optional_transcript(log_file.as_deref(), &transcript);
                    Err(err)
                }
            }
        }
        SetupCliAction::LaunchGui {
            uninstall_mode,
            install_dir,
            source_dir,
        } => {
            #[cfg(not(target_os = "android"))]
            {
                gui::run_installer_gui(uninstall_mode, install_dir, source_dir)?;
                Ok(0)
            }
            #[cfg(target_os = "android")]
            {
                let _ = (uninstall_mode, install_dir, source_dir);
                eprintln!("Interactive desktop installer GUI is not supported on Android; use --silent or install the Android APK.");
                Ok(1)
            }
        }
    }
}

/// Formats a timestamped, enterprise-friendly progress line for console or `--log` output.
pub fn format_transcript_line(ev: &InstallProgressEvent) -> String {
    format!(
        "[{}] [{:>3}%] [{:?}] {}",
        Utc::now().format("%H:%M:%S"),
        (ev.fraction * 100.0).round() as u32,
        ev.stage,
        ev.message
    )
}

fn write_optional_transcript(path: Option<&std::path::Path>, lines: &[String]) {
    if let Some(p) = path {
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let _ = std::fs::write(p, format!("{}\n", lines.join("\n")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_and_check_install_enterprise_flags() {
        let inst = parse_setup_args(
            &[
                "--install".into(),
                "--silent".into(),
                "--log".into(),
                "C:\\Temp\\install.log".into(),
                "--json".into(),
            ],
            false,
        )
        .unwrap();
        assert!(matches!(
            inst,
            SetupCliAction::SilentInstall {
                log_file: Some(ref p),
                as_json: true,
                ..
            } if p == &PathBuf::from("C:\\Temp\\install.log")
        ));

        let chk = parse_setup_args(
            &["--check-install".into(), "--dir".into(), "C:\\Apps\\Skydive".into(), "--json".into()],
            false,
        )
        .unwrap();
        assert!(matches!(
            chk,
            SetupCliAction::CheckInstall { as_json: true, .. }
        ));

        let line = format_transcript_line(&InstallProgressEvent {
            stage: InstallStage::Extracting,
            fraction: 0.5,
            message: "Extracting skydive.exe".into(),
        });
        assert!(line.contains("50%") && line.contains("Extracting skydive.exe"));
    }

    #[test]
    fn parses_pack_verify_silent_install_and_uninstall_flags() {
        let pack = parse_setup_args(
            &[
                "--pack".into(),
                "--payload-dir".into(),
                "stage".into(),
                "--out".into(),
                "setup.exe".into(),
                "--set-version".into(),
                "0.7.11".into(),
            ],
            false,
        )
        .unwrap();
        assert!(matches!(
            pack,
            SetupCliAction::Pack {
                version: Some(ref v),
                ..
            } if v == "0.7.11"
        ));

        let inst = parse_setup_args(
            &[
                "--install".into(),
                "--silent".into(),
                "--dir".into(),
                "C:\\Apps\\Skydive".into(),
                "--no-path".into(),
                "--desktop-shortcut".into(),
            ],
            false,
        )
        .unwrap();
        assert!(matches!(
            inst,
            SetupCliAction::SilentInstall {
                add_to_path: false,
                desktop_shortcut: true,
                ..
            }
        ));

        let uninst = parse_setup_args(&["--silent".into()], true).unwrap();
        assert!(matches!(
            uninst,
            SetupCliAction::SilentUninstall {
                remove_user_data: false,
                ..
            }
        ));

        assert!(parse_setup_args(&["--pack".into()], false).is_err());
        assert!(parse_setup_args(&["--bogus".into()], false).is_err());
    }
}
