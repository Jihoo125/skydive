use crate::agent::{AgentEventSink, AgentStateSnapshot, StreamDeltaPayload, TaskOrchestrator};
use crate::ai::EndpointManager;
use crate::error::{AppError, AppResult};
use crate::logging::DiagnosticLogger;
use crate::models::{MemoryItemRecord, TaskEventRecord};
use crate::overlay::OverlayUpdatePayload;
use crate::perception::capture::list_monitors;
use crate::perception::{observe_desktop, DesktopObservation};
use crate::safety::ApprovalDecision;
use crate::storage::credentials::default_credential_store;
use crate::storage::Database;
use crate::vault::CredentialVault;
use chrono::Utc;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Help,
    Version,
    Doctor,
    EndpointsList,
    EndpointsTest {
        endpoint_id: Option<String>,
    },
    WorkflowsList,
    MemoryList,
    MemoryAdd {
        category: String,
        content: String,
    },
    Observe {
        include_ocr: bool,
        as_json: bool,
    },
    Run {
        instruction: String,
        endpoint_id: Option<String>,
        dry_run: bool,
        max_steps: Option<u32>,
    },
    PathInstall {
        dir: Option<String>,
    },
    PathUninstall {
        dir: Option<String>,
    },
    PathStatus {
        dir: Option<String>,
    },
}

pub fn cli_usage() -> &'static str {
    r#"Open Skydive CLI (skydive) — Open-Source AI Desktop Agent for Windows & Linux

USAGE:
  skydive <COMMAND> [OPTIONS]

COMMANDS:
  run "<instruction>"          Run a desktop task interactively in your terminal
      --endpoint <id>          Use a specific configured AI endpoint ID
      --dry-run                Simulate planning & safety gates without OS input
      --max-steps <n>          Override max steps for this run
  observe [--ocr] [--json]     Inspect active window, monitors, UI elements, and optional OCR
  endpoints list               List configured AI endpoints (secrets are never printed)
  endpoints test [id]          Test connectivity to default or specified endpoint
  workflows list               List saved SQLite workflows
  memory list                  List saved local SQLite agent memory facts
  memory add "<fact>"          Save a new local agent memory fact
      --category <name>        Optional category (default: Preferences)
  doctor                       Print OS, monitors, database path, and desktop backend diagnostics
  path install [--dir <path>]  Add Open Skydive CLI directory to your user PATH
  path uninstall [--dir <p>]   Remove Open Skydive CLI directory from your user PATH
  path status [--dir <path>]   Check whether Open Skydive CLI directory is on PATH

FLAGS:
  -h, --help                   Show this help message
  -V, --version                Show version information

EXAMPLES:
  skydive doctor
  skydive endpoints list
  skydive observe --ocr
  skydive run "Summarize the active window"
  skydive run "Open Chrome and search for Rust docs" --dry-run
  skydive path install"#
}

/// Parses command-line arguments (excluding argv[0]) into a structured `CliCommand`.
pub fn parse_cli_args(args: &[String]) -> Result<CliCommand, String> {
    if args.is_empty() {
        return Ok(CliCommand::Help);
    }

    let first = args[0].as_str();
    match first {
        "-h" | "--help" | "help" => Ok(CliCommand::Help),
        "-V" | "--version" | "version" => Ok(CliCommand::Version),
        "doctor" => Ok(CliCommand::Doctor),
        "endpoints" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => Ok(CliCommand::EndpointsList),
                "test" => Ok(CliCommand::EndpointsTest {
                    endpoint_id: args.get(2).cloned(),
                }),
                other => Err(format!(
                    "Unknown 'endpoints' subcommand '{}'. Use 'list' or 'test [id]'.",
                    other
                )),
            }
        }
        "workflows" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => Ok(CliCommand::WorkflowsList),
                other => Err(format!(
                    "Unknown 'workflows' subcommand '{}'. Use 'list'.",
                    other
                )),
            }
        }
        "memory" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => Ok(CliCommand::MemoryList),
                "add" => {
                    let mut category = "Preferences".to_string();
                    let mut parts = Vec::new();
                    let mut i = 2;
                    while i < args.len() {
                        if args[i] == "--category" {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "--category requires a value".to_string())?;
                            category = val.clone();
                            i += 2;
                        } else {
                            parts.push(args[i].clone());
                            i += 1;
                        }
                    }
                    let content = parts.join(" ").trim().to_string();
                    if content.is_empty() {
                        return Err("Usage: skydive memory add \"<fact>\"".into());
                    }
                    Ok(CliCommand::MemoryAdd { category, content })
                }
                other => Err(format!(
                    "Unknown 'memory' subcommand '{}'. Use 'list' or 'add \"<fact>\"'.",
                    other
                )),
            }
        }
        "observe" => {
            let mut include_ocr = false;
            let mut as_json = false;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--ocr" => include_ocr = true,
                    "--json" => as_json = true,
                    other => return Err(format!("Unknown observe option '{}'", other)),
                }
            }
            Ok(CliCommand::Observe {
                include_ocr,
                as_json,
            })
        }
        "run" => {
            let mut endpoint_id = None;
            let mut dry_run = false;
            let mut max_steps = None;
            let mut prompt_parts = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--endpoint" | "-e" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--endpoint requires an endpoint ID".to_string())?;
                        endpoint_id = Some(val.clone());
                        i += 2;
                    }
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--max-steps" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-steps requires a number".to_string())?;
                        let n: u32 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-steps value '{}'", val))?;
                        max_steps = Some(n.clamp(1, 100));
                        i += 2;
                    }
                    other => {
                        prompt_parts.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let instruction = prompt_parts.join(" ").trim().to_string();
            if instruction.is_empty() {
                return Err("Usage: skydive run \"<instruction>\" [--dry-run] [--endpoint <id>]".into());
            }
            Ok(CliCommand::Run {
                instruction,
                endpoint_id,
                dry_run,
                max_steps,
            })
        }
        "path" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("status");
            let mut dir = None;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--dir" {
                    dir = Some(
                        args.get(i + 1)
                            .ok_or_else(|| "--dir requires a folder path".to_string())?
                            .clone(),
                    );
                    i += 2;
                } else {
                    dir = Some(args[i].clone());
                    i += 1;
                }
            }
            match sub {
                "install" | "add" => Ok(CliCommand::PathInstall { dir }),
                "uninstall" | "remove" => Ok(CliCommand::PathUninstall { dir }),
                "status" | "check" => Ok(CliCommand::PathStatus { dir }),
                other => Err(format!(
                    "Unknown 'path' subcommand '{}'. Use 'install', 'uninstall', or 'status'.",
                    other
                )),
            }
        }
        other => Err(format!(
            "Unknown command '{}'. Run 'skydive --help' for usage.",
            other
        )),
    }
}

/// Resolves Open Skydive's shared app data directory (matching Tauri 2's `app_data_dir()`).
pub fn default_app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("org.openskydive.desktop");
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("org.openskydive.desktop");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("org.openskydive.desktop");
        }
    }
    std::env::temp_dir().join("OpenSkydive")
}

/// Pure helper that adds a directory to a delimited PATH string cleanly without duplicates.
pub fn add_dir_to_path_string(current_path: &str, dir: &str, sep: char, case_insensitive: bool) -> (String, bool) {
    let norm = |s: &str| -> String {
        let trimmed = s.trim().trim_end_matches(['\\', '/']);
        if case_insensitive {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        }
    };

    let target_clean = dir.trim().trim_end_matches(['\\', '/']);
    if target_clean.is_empty() {
        return (current_path.to_string(), false);
    }
    let target_norm = norm(target_clean);

    let mut entries: Vec<String> = current_path
        .split(sep)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if entries.iter().any(|e| norm(e) == target_norm) {
        return (entries.join(&sep.to_string()), false);
    }

    entries.push(target_clean.to_string());
    (entries.join(&sep.to_string()), true)
}

/// Pure helper that removes a directory from a delimited PATH string cleanly.
pub fn remove_dir_from_path_string(
    current_path: &str,
    dir: &str,
    sep: char,
    case_insensitive: bool,
) -> (String, bool) {
    let norm = |s: &str| -> String {
        let trimmed = s.trim().trim_end_matches(['\\', '/']);
        if case_insensitive {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        }
    };

    let target_norm = norm(dir);
    let entries: Vec<String> = current_path
        .split(sep)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let before = entries.len();
    let filtered: Vec<String> = entries
        .into_iter()
        .filter(|e| norm(e) != target_norm)
        .collect();
    let changed = filtered.len() < before;
    (filtered.join(&sep.to_string()), changed)
}

fn resolve_target_cli_dir(explicit: Option<&str>) -> AppResult<PathBuf> {
    if let Some(d) = explicit {
        let p = PathBuf::from(d.trim());
        if !d.trim().is_empty() {
            return Ok(p);
        }
    }
    let exe = std::env::current_exe()
        .map_err(|e| AppError::Internal(format!("Could not locate current executable: {}", e)))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| AppError::Internal("Executable has no parent directory".into()))
}

#[cfg(windows)]
fn update_user_path_windows(dir: &Path, install: bool) -> AppResult<bool> {
    use windows::core::{PCWSTR, w};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    let dir_str = dir.to_string_lossy().to_string();

    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| AppError::Internal(format!("Failed opening HKCU\\Environment: {}", e)))?;

        let current_path = (|| -> String {
            let mut val_type = REG_VALUE_TYPE(0);
            let mut byte_len: u32 = 0;
            let status = RegQueryValueExW(
                hkey,
                w!("Path"),
                None,
                Some(&mut val_type),
                None,
                Some(&mut byte_len),
            );
            if status.is_err() || byte_len == 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (byte_len as usize / 2) + 1];
            let mut read_len = byte_len;
            if RegQueryValueExW(
                hkey,
                w!("Path"),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut read_len),
            )
            .is_ok()
            {
                let nul_pos = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                String::from_utf16_lossy(&buf[..nul_pos])
            } else {
                String::new()
            }
        })();

        let (updated, changed) = if install {
            add_dir_to_path_string(&current_path, &dir_str, ';', true)
        } else {
            remove_dir_from_path_string(&current_path, &dir_str, ';', true)
        };

        if changed {
            let wide: Vec<u16> = updated.encode_utf16().chain(std::iter::once(0)).collect();
            let byte_slice =
                std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, w!("Path"), 0, REG_EXPAND_SZ, Some(byte_slice))
                .ok()
                .map_err(|e| AppError::Internal(format!("Failed updating User PATH: {}", e)))?;
        }

        let _ = RegCloseKey(hkey);

        if changed {
            let env_w: Vec<u16> = "Environment\0".encode_utf16().collect();
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(PCWSTR(env_w.as_ptr()).0 as isize),
                SMTO_ABORTIFHUNG,
                3000,
                None,
            );
        }

        Ok(changed)
    }
}

#[cfg(not(windows))]
fn update_user_path_unix(dir: &Path, install: bool) -> AppResult<bool> {
    let home = std::env::var("HOME")
        .map_err(|_| AppError::Internal("HOME environment variable is not set".into()))?;
    let dir_str = dir.to_string_lossy().to_string();
    let marker_start = "# >>> Open Skydive CLI >>>";
    let marker_end = "# <<< Open Skydive CLI <<<";
    let block = format!(
        "{}\nexport PATH=\"{}:$PATH\"\n{}\n",
        marker_start, dir_str, marker_end
    );

    let candidates = [".bashrc", ".zshrc", ".profile"];
    let mut any_changed = false;
    for rc_name in candidates {
        let rc_path = PathBuf::from(&home).join(rc_name);
        if !rc_path.exists() && rc_name != ".profile" {
            continue;
        }
        let existing = std::fs::read_to_string(&rc_path).unwrap_or_default();
        let cleaned = if let (Some(s), Some(e)) = (existing.find(marker_start), existing.find(marker_end)) {
            let after_end = &existing[e + marker_end.len()..];
            let after_nl = after_end.strip_prefix('\n').unwrap_or(after_end);
            format!("{}{}", existing[..s].trim_end_matches('\n'), if after_nl.is_empty() { String::new() } else { format!("\n{}", after_nl) })
        } else {
            existing.clone()
        };

        let next = if install {
            if cleaned.trim().is_empty() {
                block.clone()
            } else {
                format!("{}\n\n{}", cleaned.trim_end(), block)
            }
        } else {
            cleaned
        };

        if next != existing {
            std::fs::write(&rc_path, next)?;
            any_changed = true;
        }
    }
    Ok(any_changed)
}

fn check_dir_on_current_path(dir: &Path) -> bool {
    let current = std::env::var("PATH").unwrap_or_default();
    let sep = if cfg!(windows) { ';' } else { ':' };
    let (_, would_add) = add_dir_to_path_string(&current, &dir.to_string_lossy(), sep, cfg!(windows));
    !would_add
}

struct TerminalEventSink;

impl AgentEventSink for TerminalEventSink {
    fn emit_state(&self, _state: &AgentStateSnapshot) {}
    fn emit_stream(&self, _delta: &StreamDeltaPayload) {}
    fn emit_event(&self, event: &TaskEventRecord) {
        let tag = event.kind.to_ascii_uppercase();
        println!("[{}] {} — {}", tag, event.title, event.detail);
    }
    fn emit_observation(&self, _obs: &DesktopObservation) {}
    fn emit_overlay(
        &self,
        _settings: &crate::models::AppSettings,
        _obs: Option<&DesktopObservation>,
        _payload: OverlayUpdatePayload,
    ) {
    }
    fn hide_overlay(&self) {}
}

/// Executes a parsed `CliCommand` and returns an OS exit code (`0` = success).
pub async fn run_cli(cmd: CliCommand) -> i32 {
    match run_cli_inner(cmd).await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("Error: {}", err);
            1
        }
    }
}

async fn run_cli_inner(cmd: CliCommand) -> AppResult<i32> {
    match cmd {
        CliCommand::Help => {
            println!("{}", cli_usage());
            return Ok(0);
        }
        CliCommand::Version => {
            println!("open-skydive-cli {}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        CliCommand::PathInstall { dir } => {
            let target = resolve_target_cli_dir(dir.as_deref())?;
            #[cfg(windows)]
            let changed = update_user_path_windows(&target, true)?;
            #[cfg(not(windows))]
            let changed = update_user_path_unix(&target, true)?;
            if changed {
                println!("Added '{}' to your user PATH. Open a new terminal to use 'skydive'.", target.display());
            } else {
                println!("'{}' is already configured on your user PATH.", target.display());
            }
            return Ok(0);
        }
        CliCommand::PathUninstall { dir } => {
            let target = resolve_target_cli_dir(dir.as_deref())?;
            #[cfg(windows)]
            let changed = update_user_path_windows(&target, false)?;
            #[cfg(not(windows))]
            let changed = update_user_path_unix(&target, false)?;
            if changed {
                println!("Removed '{}' from your user PATH.", target.display());
            } else {
                println!("'{}' was not present on your user PATH.", target.display());
            }
            return Ok(0);
        }
        CliCommand::PathStatus { dir } => {
            let target = resolve_target_cli_dir(dir.as_deref())?;
            let on_path = check_dir_on_current_path(&target);
            println!("CLI Directory : {}", target.display());
            println!("In Active PATH: {}", if on_path { "yes" } else { "no" });
            return Ok(0);
        }
        _ => {}
    }

    let data_dir = default_app_data_dir();
    let db_path = data_dir.join("openskydive.db");
    let log_dir = data_dir.join("logs");
    let logger = DiagnosticLogger::new(Some(&log_dir));
    let db = Database::open(&db_path)?;
    let creds = default_credential_store();
    let endpoints = EndpointManager::new(db.clone(), creds.clone(), logger.clone());
    let vault = CredentialVault::new(db.clone(), creds, logger.clone());

    match cmd {
        CliCommand::Doctor => {
            let monitors = list_monitors().unwrap_or_default();
            let eps = endpoints.list_endpoints().unwrap_or_default();
            let ocr_langs = crate::perception::ocr::available_ocr_languages();
            let cli_dir = resolve_target_cli_dir(None).ok();
            println!("Open Skydive Diagnostics");
            println!("  Version     : {}", env!("CARGO_PKG_VERSION"));
            println!("  Platform    : {} / {}", std::env::consts::OS, std::env::consts::ARCH);
            println!("  Database    : {}", db_path.display());
            println!("  Monitors    : {}", monitors.len());
            for m in &monitors {
                println!("    - {} ({}x{} at {},{} scale {:.0}%)", m.name, m.width, m.height, m.x, m.y, m.scale_factor * 100.0);
            }
            println!("  OCR Packs   : {}", if ocr_langs.is_empty() { "none detected".into() } else { ocr_langs.join(", ") });
            println!("  Endpoints   : {}", eps.len());
            if let Some(d) = cli_dir {
                println!(
                    "  CLI on PATH : {} ({})",
                    if check_dir_on_current_path(&d) { "yes" } else { "no" },
                    d.display()
                );
            }
            #[cfg(target_os = "linux")]
            {
                let display = std::env::var("DISPLAY").ok();
                let wayland = std::env::var("WAYLAND_DISPLAY").ok();
                println!("  Display Env : DISPLAY={:?}, WAYLAND_DISPLAY={:?}", display, wayland);
            }
            Ok(0)
        }
        CliCommand::EndpointsList => {
            let eps = endpoints.list_endpoints()?;
            if eps.is_empty() {
                println!("No AI endpoints configured yet. Launch Open Skydive GUI (Settings -> AI Endpoints) to add one.");
                return Ok(0);
            }
            for ep in eps {
                println!(
                    "{} {} | model={} | protocol={:?} | key={} | id={}",
                    if ep.is_default { "*" } else { " " },
                    ep.display_name,
                    ep.model_id,
                    ep.protocol,
                    if ep.has_api_key { "stored" } else { "none" },
                    ep.id
                );
            }
            Ok(0)
        }
        CliCommand::EndpointsTest { endpoint_id } => {
            let ep = match endpoint_id.as_deref() {
                Some(id) => endpoints.get_endpoint(id)?,
                None => endpoints.get_default_endpoint()?.ok_or_else(|| {
                    AppError::Config("No AI endpoint configured yet.".into())
                })?,
            };
            println!("Testing endpoint '{}' ({})...", ep.display_name, ep.model_id);
            let res = endpoints
                .test_connection(&ep.id, &CancellationToken::new())
                .await?;
            if res.ok {
                println!(
                    "PASS ({}ms): {}",
                    res.latency_ms,
                    res.response_preview.unwrap_or_else(|| "OK".into())
                );
                Ok(0)
            } else {
                eprintln!(
                    "FAIL ({}ms): {}",
                    res.latency_ms,
                    res.error_message.unwrap_or_else(|| "Unknown error".into())
                );
                Ok(1)
            }
        }
        CliCommand::WorkflowsList => {
            let wfs = db.list_workflows()?;
            if wfs.is_empty() {
                println!("No saved workflows.");
                return Ok(0);
            }
            for wf in wfs {
                println!(
                    "{} [{}] {} ({} runs) — {}",
                    if wf.pinned { "*" } else { " " },
                    wf.category,
                    wf.name,
                    wf.run_count,
                    wf.instruction
                );
            }
            Ok(0)
        }
        CliCommand::MemoryList => {
            let mems = db.list_memories()?;
            if mems.is_empty() {
                println!("No local agent memory facts saved.");
                return Ok(0);
            }
            for m in mems {
                println!(
                    "[{}] ({}{}) {}",
                    if m.enabled { "ON" } else { "OFF" },
                    m.category,
                    if m.pinned { ", pinned" } else { "" },
                    m.content
                );
            }
            Ok(0)
        }
        CliCommand::MemoryAdd { category, content } => {
            let now = Utc::now();
            let item = MemoryItemRecord {
                id: uuid::Uuid::new_v4().to_string(),
                category: category.clone(),
                content: content.clone(),
                enabled: true,
                pinned: false,
                created_at: now,
                updated_at: now,
            };
            db.upsert_memory(&item)?;
            println!("Saved local memory [{}]: {}", category, content);
            Ok(0)
        }
        CliCommand::Observe {
            include_ocr,
            as_json,
        } => {
            let settings = db.load_settings()?;
            let obs = observe_desktop(
                settings.capture,
                settings.observation,
                None,
                None,
                include_ocr,
            )
            .await?;
            if as_json {
                let mut light = obs;
                if let Some(shot) = light.screenshot.as_mut() {
                    shot.base64_data = format!("<{} bytes base64 omitted>", shot.byte_size);
                }
                println!("{}", serde_json::to_string_pretty(&light)?);
            } else {
                println!("Monitors        : {}", obs.monitors.len());
                if let Some(w) = &obs.active_window {
                    println!("Active Window   : \"{}\" ({})", w.title, w.process_name);
                } else {
                    println!("Active Window   : <none>");
                }
                println!("Open Windows    : {}", obs.visible_windows.len());
                println!("UI Elements     : {}", obs.ui_elements.len());
                println!("SoM Tags        : {}", obs.som_annotated_count);
                println!("Sensitive Blurs : {}", obs.sensitive_regions.len());
                if let Some(ocr) = &obs.ocr {
                    println!("OCR Available   : {} ({} lines)", ocr.available, ocr.lines.len());
                    if !ocr.full_text.is_empty() {
                        println!("--- OCR Preview ---\n{}", ocr.full_text.chars().take(600).collect::<String>());
                    }
                }
            }
            Ok(0)
        }
        CliCommand::Run {
            instruction,
            endpoint_id,
            dry_run,
            max_steps,
        } => {
            let original_settings = db.load_settings()?;
            let mut effective_settings = original_settings.clone();
            if dry_run {
                effective_settings.agent.dry_run_mode = true;
            }
            if let Some(ms) = max_steps {
                effective_settings.agent.max_steps_per_task = ms;
            }
            if dry_run || max_steps.is_some() {
                db.save_settings(&effective_settings)?;
            }

            let orchestrator = TaskOrchestrator::new(db.clone(), endpoints.clone(), logger);
            orchestrator.attach_vault(vault);
            orchestrator.attach_sink(Arc::new(TerminalEventSink));

            let orch_ctrlc = orchestrator.clone();
            tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    eprintln!("\n[Ctrl+C] Stopping Open Skydive immediately...");
                    orch_ctrlc.cancel_current_task();
                }
            });

            println!(
                "Open Skydive CLI v{} — Starting task{}...",
                env!("CARGO_PKG_VERSION"),
                if dry_run { " [DRY RUN]" } else { "" }
            );
            let _sid = orchestrator.start_task(instruction, endpoint_id)?;

            // Interactive poll loop handling Terminal Approvals & Clarification Prompts cleanly
            let mut handled_approval_id = String::new();
            let mut handled_question_id = String::new();

            let exit_code = loop {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                let st = orchestrator.current_state();

                if let Some(appr) = st.pending_approval {
                    if appr.id != handled_approval_id {
                        handled_approval_id = appr.id.clone();
                        println!("\n=== CONFIRMATION REQUIRED (Risk: {:?}) ===", appr.risk_level);
                        println!("Action: {}", appr.action_label);
                        for r in &appr.reasons {
                            println!("  - {}", r);
                        }
                        let prompt = if appr.can_trust_window_for_session {
                            "Approve? [a]pprove / [t]rust window for session / [d]eny: "
                        } else {
                            "Approve? [a]pprove / [d]eny: "
                        };
                        let answer = read_line_prompt(prompt);
                        let dec = match answer.trim().to_ascii_lowercase().as_str() {
                            "a" | "y" | "yes" | "approve" => ApprovalDecision::Approve,
                            "t" | "trust" if appr.can_trust_window_for_session => {
                                ApprovalDecision::ApproveForSession
                            }
                            _ => ApprovalDecision::Deny {
                                reason: Some("Denied in CLI".into()),
                            },
                        };
                        let _ = orchestrator.submit_approval(&appr.id, dec);
                    }
                }

                if let Some(q) = st.pending_question {
                    if q.id != handled_question_id {
                        handled_question_id = q.id.clone();
                        println!("\n=== AGENT QUESTION ===");
                        println!("{}", q.question);
                        if !q.options.is_empty() {
                            println!("Options: {}", q.options.join(" | "));
                        }
                        let reply = read_line_prompt("Your reply: ");
                        let _ = orchestrator.submit_user_reply(reply, q.is_sensitive);
                    }
                }

                match st.status {
                    crate::agent::AgentStatus::Completed => {
                        if let Some(msg) = st.final_message {
                            println!("\nResult:\n{}", msg);
                        }
                        break 0;
                    }
                    crate::agent::AgentStatus::Cancelled => {
                        println!("\nTask cancelled.");
                        break 130;
                    }
                    crate::agent::AgentStatus::Error => {
                        eprintln!(
                            "\nTask failed: {}",
                            st.error_message.unwrap_or_else(|| "Unknown error".into())
                        );
                        break 1;
                    }
                    _ => {}
                }
            };

            // Restore original user settings if overridden for this single CLI invocation
            if dry_run || max_steps.is_some() {
                let _ = db.save_settings(&original_settings);
            }
            Ok(exit_code)
        }
        _ => Ok(0),
    }
}

fn read_line_prompt(prompt: &str) -> String {
    print!("{}", prompt);
    let _ = io::stdout().flush();
    let mut line = String::new();
    let stdin = io::stdin();
    let _ = stdin.lock().read_line(&mut line);
    line.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_subcommands_and_flags() {
        assert_eq!(parse_cli_args(&[]), Ok(CliCommand::Help));
        assert_eq!(parse_cli_args(&["--version".into()]), Ok(CliCommand::Version));
        assert_eq!(parse_cli_args(&["doctor".into()]), Ok(CliCommand::Doctor));
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "list".into()]),
            Ok(CliCommand::EndpointsList)
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "test".into(), "ep-1".into()]),
            Ok(CliCommand::EndpointsTest {
                endpoint_id: Some("ep-1".into())
            })
        );
        assert_eq!(
            parse_cli_args(&["observe".into(), "--ocr".into(), "--json".into()]),
            Ok(CliCommand::Observe {
                include_ocr: true,
                as_json: true
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "run".into(),
                "--dry-run".into(),
                "--max-steps".into(),
                "10".into(),
                "--endpoint".into(),
                "ep-2".into(),
                "Open".into(),
                "Chrome".into()
            ]),
            Ok(CliCommand::Run {
                instruction: "Open Chrome".into(),
                endpoint_id: Some("ep-2".into()),
                dry_run: true,
                max_steps: Some(10),
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "path".into(),
                "install".into(),
                "--dir".into(),
                "C:\\Apps\\Open Skydive".into()
            ]),
            Ok(CliCommand::PathInstall {
                dir: Some("C:\\Apps\\Open Skydive".into())
            })
        );
        assert!(parse_cli_args(&["run".into()]).is_err());
    }

    #[test]
    fn adds_deduplicates_and_removes_path_entries_safely() {
        let base = r"C:\Windows\System32;C:\Program Files\Git\cmd";
        let (added, changed) =
            add_dir_to_path_string(base, r"C:\Users\Me\AppData\Local\Open Skydive\", ';', true);
        assert!(changed);
        assert!(added.ends_with(r"C:\Users\Me\AppData\Local\Open Skydive"));

        // Adding same entry again (different case / trailing slash) must be a no-op
        let (again, changed2) =
            add_dir_to_path_string(&added, r"c:\users\me\appdata\local\open skydive", ';', true);
        assert!(!changed2);
        assert_eq!(again, added);

        // Removing entry restores original PATH exactly
        let (removed, changed3) =
            remove_dir_from_path_string(&added, r"C:\Users\Me\AppData\Local\Open Skydive", ';', true);
        assert!(changed3);
        assert_eq!(removed, base);
    }
}
