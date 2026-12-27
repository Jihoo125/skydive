use crate::error::{AppError, AppResult};
use crate::local_llm::installer::LocalLlmPaths;
use crate::logging::{redact_secrets, DiagnosticLogger};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

const MAX_CAPTURED_LOG_LINES: usize = 250;

/// Localhost bind address — strictly loopback only (never 0.0.0.0 or LAN).
pub const LOCALHOST_BIND_ADDR: &str = "127.0.0.1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LocalServerState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed { message: String },
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalServerRuntimeFile {
    pub pid: u32,
    pub port: u16,
    pub model_id: String,
    pub executable_name: String,
    pub endpoint_id: Option<String>,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct LlamaServerLaunchConfig {
    pub executable_path: PathBuf,
    pub working_dir: PathBuf,
    pub gguf_path: PathBuf,
    pub mmproj_path: PathBuf,
    pub model_id: String,
    pub port: u16,
    pub context_size: u32,
    pub gpu_layers: i32,
    /// Optional explicit argument override for deterministic process lifecycle unit tests.
    pub custom_args_override: Option<Vec<String>>,
}

/// Builds the safe argv list for `llama-server` without any shell interpolation.
/// Enforces exclusive binding to `127.0.0.1` and explicit `--mmproj` vision projector loading.
pub fn build_llama_server_args(cfg: &LlamaServerLaunchConfig) -> Vec<String> {
    if let Some(ref custom) = cfg.custom_args_override {
        return custom.clone();
    }
    vec![
        "--host".into(),
        LOCALHOST_BIND_ADDR.into(),
        "--port".into(),
        cfg.port.to_string(),
        "-m".into(),
        cfg.gguf_path.to_string_lossy().to_string(),
        "--mmproj".into(),
        cfg.mmproj_path.to_string_lossy().to_string(),
        "--ctx-size".into(),
        cfg.context_size.clamp(2048, 65536).to_string(),
        "-ngl".into(),
        cfg.gpu_layers.max(0).to_string(),
        "--alias".into(),
        cfg.model_id.clone(),
    ]
}

/// Allocates an available TCP port bound strictly on `127.0.0.1`.
pub fn allocate_localhost_port(preferred: Option<u16>) -> AppResult<u16> {
    if let Some(p) = preferred.filter(|&p| p >= 1024) {
        if let Ok(listener) = TcpListener::bind((LOCALHOST_BIND_ADDR, p)) {
            let port = listener.local_addr()?.port();
            drop(listener);
            return Ok(port);
        }
    }
    let listener = TcpListener::bind((LOCALHOST_BIND_ADDR, 0))
        .map_err(|e| AppError::Internal(format!("Could not bind localhost port: {}", e)))?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

/// Reads persisted runtime metadata (`runtime.json`), returning `None` if absent or malformed.
pub fn read_runtime_file(paths: &LocalLlmPaths) -> Option<LocalServerRuntimeFile> {
    let raw = std::fs::read_to_string(&paths.runtime_file).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn write_runtime_file(
    paths: &LocalLlmPaths,
    runtime: &LocalServerRuntimeFile,
) -> AppResult<()> {
    paths.ensure_dirs()?;
    std::fs::write(&paths.runtime_file, serde_json::to_string_pretty(runtime)?)?;
    Ok(())
}

pub fn remove_runtime_file(paths: &LocalLlmPaths) {
    let _ = std::fs::remove_file(&paths.runtime_file);
}

/// Checks whether `pid` is still alive AND its executable name matches `expected_exe_name`
/// so we never signal or kill an unrelated OS process if a PID was recycled after a crash.
pub fn is_managed_process_alive(pid: u32, expected_exe_name: &str) -> bool {
    if pid == 0 {
        return false;
    }
    let expected_stem = Path::new(expected_exe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(expected_exe_name)
        .to_ascii_lowercase();

    #[cfg(windows)]
    {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        const STILL_ACTIVE: u32 = 259;

        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut exit_code: u32 = 0;
            let active =
                GetExitCodeProcess(handle, &mut exit_code).is_ok() && exit_code == STILL_ACTIVE;
            if !active {
                let _ = CloseHandle(handle);
                return false;
            }
            let mut buf = vec![0u16; 1024];
            let mut size = buf.len() as u32;
            let name_ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !name_ok {
                return false;
            }
            let full = String::from_utf16_lossy(&buf[..size as usize]).to_ascii_lowercase();
            let actual_stem = Path::new(&full)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            actual_stem == expected_stem || full.contains(&expected_stem)
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let proc_dir = PathBuf::from(format!("/proc/{}", pid));
        if !proc_dir.is_dir() {
            return false;
        }
        // Ignore zombie (Z) or dead (X/x) processes still waiting to be reaped
        if let Ok(status) = std::fs::read_to_string(proc_dir.join("status")) {
            if let Some(state_line) = status.lines().find(|l| l.starts_with("State:")) {
                let state_code = state_line
                    .trim_start_matches("State:")
                    .trim()
                    .chars()
                    .next()
                    .unwrap_or('?');
                if matches!(state_code, 'Z' | 'X' | 'x') {
                    return false;
                }
            }
        }
        let comm = std::fs::read_to_string(proc_dir.join("comm"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let cmdline = std::fs::read(proc_dir.join("cmdline"))
            .map(|b| String::from_utf8_lossy(&b).to_ascii_lowercase())
            .unwrap_or_default();
        comm == expected_stem
            || comm.contains(&expected_stem)
            || cmdline.contains(&expected_stem)
    }

    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/bin/ps")
            .args(["-p", &pid.to_string(), "-o", "stat=,comm=,args="])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let raw = String::from_utf8_lossy(&o.stdout);
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return false;
                }
                let mut parts = trimmed.splitn(2, char::is_whitespace);
                let stat = parts.next().unwrap_or("");
                let rest = parts.next().unwrap_or("").to_ascii_lowercase();
                // Exclude zombie (Z) processes awaiting parent waitpid
                if stat.starts_with('Z') || stat.contains('Z') {
                    return false;
                }
                rest.contains(&expected_stem)
            }
            _ => false,
        }
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
    {
        let _ = expected_stem;
        false
    }
}

/// Safely terminates an external managed `llama-server` PID (e.g., started by another CLI/GUI session),
/// strictly verifying the executable name first so unrelated processes are never terminated.
pub fn terminate_verified_pid(pid: u32, expected_exe_name: &str) -> AppResult<bool> {
    if !is_managed_process_alive(pid, expected_exe_name) {
        return Ok(false);
    }

    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
            PROCESS_TERMINATE,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid)
                .map_err(|e| AppError::Internal(format!("Could not open PID {}: {}", pid, e)))?;
            let term = TerminateProcess(handle, 0);
            if term.is_ok() {
                let _ = WaitForSingleObject(handle, 3000);
            }
            let _ = CloseHandle(handle);
            term.map_err(|e| {
                AppError::Internal(format!("Failed terminating managed PID {}: {}", pid, e))
            })?;
        }
        Ok(true)
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
    {
        let pid_str = pid.to_string();
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid_str])
            .status();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if !is_managed_process_alive(pid, expected_exe_name) {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if is_managed_process_alive(pid, expected_exe_name) {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &pid_str])
                .status();
        }
        Ok(true)
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
    {
        Ok(false)
    }
}

/// Probes `http://127.0.0.1:<port>/health` (with `/v1/models` fallback) to confirm readiness.
pub async fn probe_local_server_health(port: u16) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(800))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return false;
    };

    let health_url = format!("http://{}:{}/health", LOCALHOST_BIND_ADDR, port);
    if let Ok(resp) = client.get(&health_url).send().await {
        if resp.status().is_success() {
            return true;
        }
    }
    let models_url = format!("http://{}:{}/v1/models", LOCALHOST_BIND_ADDR, port);
    if let Ok(resp) = client.get(&models_url).send().await {
        if resp.status().is_success() {
            return true;
        }
    }
    false
}

struct ManagedProcessInner {
    child: Option<Child>,
    pid: Option<u32>,
    port: Option<u16>,
    model_id: Option<String>,
    executable_name: String,
    status: LocalServerState,
    logs: VecDeque<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessStatusView {
    pub status: LocalServerState,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub endpoint_url: Option<String>,
    pub model_id: Option<String>,
    pub logs: Vec<String>,
}

/// Manages a single localhost-bound `llama-server` child process with stdout/stderr capture,
/// duplicate-instance prevention, unexpected-crash detection, and cleanup on Drop/exit.
#[derive(Clone)]
pub struct LlamaProcessController {
    paths: LocalLlmPaths,
    logger: DiagnosticLogger,
    inner: Arc<Mutex<ManagedProcessInner>>,
}

impl LlamaProcessController {
    pub fn new(paths: LocalLlmPaths, logger: DiagnosticLogger) -> Self {
        Self {
            paths,
            logger,
            inner: Arc::new(Mutex::new(ManagedProcessInner {
                child: None,
                pid: None,
                port: None,
                model_id: None,
                executable_name: String::new(),
                status: LocalServerState::Stopped,
                logs: VecDeque::with_capacity(MAX_CAPTURED_LOG_LINES),
            })),
        }
    }

    fn push_log_line(inner: &mut ManagedProcessInner, line: String) {
        let clean = redact_secrets(line.trim());
        if clean.is_empty() {
            return;
        }
        if inner.logs.len() >= MAX_CAPTURED_LOG_LINES {
            inner.logs.pop_front();
        }
        inner.logs.push_back(clean);
    }

    /// Reconciles live child state and stale `runtime.json` metadata before reporting status.
    pub fn status_snapshot(&self) -> ProcessStatusView {
        let mut guard = self.inner.lock().expect("process mutex poisoned");

        // Check in-process child for unexpected termination
        if let Some(child) = guard.child.as_mut() {
            match child.try_wait() {
                Ok(Some(exit_status)) => {
                    let tail = guard
                        .logs
                        .iter()
                        .rev()
                        .take(4)
                        .cloned()
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join(" | ");
                    let msg = format!(
                        "llama-server exited unexpectedly (code {:?}){}",
                        exit_status.code(),
                        if tail.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", tail)
                        }
                    );
                    guard.child = None;
                    guard.pid = None;
                    guard.port = None;
                    if !matches!(guard.status, LocalServerState::Stopping | LocalServerState::Stopped) {
                        guard.status = LocalServerState::Crashed { message: msg.clone() };
                        self.logger.error("local_llm", msg);
                    }
                    remove_runtime_file(&self.paths);
                }
                Ok(None) => {}
                Err(_) => {}
            }
        } else if let Some(rt) = read_runtime_file(&self.paths) {
            // Check detached/cross-process instance recorded in runtime.json
            if is_managed_process_alive(rt.pid, &rt.executable_name) {
                return ProcessStatusView {
                    status: LocalServerState::Running,
                    pid: Some(rt.pid),
                    port: Some(rt.port),
                    endpoint_url: Some(format!("http://{}:{}/v1", LOCALHOST_BIND_ADDR, rt.port)),
                    model_id: Some(rt.model_id),
                    logs: guard.logs.iter().cloned().collect(),
                };
            } else {
                // Stale runtime file from a crash — clean safely without touching any live PID
                remove_runtime_file(&self.paths);
            }
        }

        let endpoint_url = match (&guard.status, guard.port) {
            (LocalServerState::Running, Some(p)) => {
                Some(format!("http://{}:{}/v1", LOCALHOST_BIND_ADDR, p))
            }
            _ => None,
        };

        ProcessStatusView {
            status: guard.status.clone(),
            pid: guard.pid,
            port: guard.port,
            endpoint_url,
            model_id: guard.model_id.clone(),
            logs: guard.logs.iter().cloned().collect(),
        }
    }

    /// Launches a managed `llama-server` process after verifying no duplicate instance is running.
    pub async fn spawn_and_wait_ready(
        &self,
        cfg: LlamaServerLaunchConfig,
        wait_for_http_health: bool,
        health_timeout: Duration,
        cancel: &CancellationToken,
    ) -> AppResult<LocalServerRuntimeFile> {
        // 1. Prevent duplicate instances (in-memory or cross-process via runtime.json)
        let current = self.status_snapshot();
        if matches!(
            current.status,
            LocalServerState::Running | LocalServerState::Starting
        ) {
            return Err(AppError::InvalidInput(format!(
                "A managed local LLM server is already running (PID {:?}, port {:?}). Stop it before starting another instance.",
                current.pid, current.port
            )));
        }

        if !cfg.executable_path.is_file() {
            return Err(AppError::InvalidInput(format!(
                "llama-server binary not found at '{}'",
                cfg.executable_path.display()
            )));
        }

        let exe_name = cfg
            .executable_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("llama-server")
            .to_string();

        let args = build_llama_server_args(&cfg);

        {
            let mut g = self.inner.lock().expect("process mutex poisoned");
            g.status = LocalServerState::Starting;
            g.model_id = Some(cfg.model_id.clone());
            g.port = Some(cfg.port);
            g.executable_name = exe_name.clone();
            Self::push_log_line(
                &mut g,
                format!(
                    "Launching {} on {}:{} (model={}, ctx={}, ngl={})",
                    exe_name,
                    LOCALHOST_BIND_ADDR,
                    cfg.port,
                    cfg.model_id,
                    cfg.context_size,
                    cfg.gpu_layers
                ),
            );
        }

        let mut cmd = Command::new(&cfg.executable_path);
        cmd.args(&args)
            .current_dir(&cfg.working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            let mut g = self.inner.lock().expect("process mutex poisoned");
            g.status = LocalServerState::Error {
                message: format!("Failed to spawn {}: {}", exe_name, e),
            };
            AppError::Internal(format!("Failed to start '{}': {}", exe_name, e))
        })?;

        let pid = child.id().ok_or_else(|| {
            AppError::Internal("Spawned llama-server process did not expose a PID".into())
        })?;

        // Capture stdout & stderr asynchronously into ring buffer
        if let Some(stdout) = child.stdout.take() {
            let inner_ref = self.inner.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if let Ok(mut g) = inner_ref.lock() {
                        Self::push_log_line(&mut g, format!("[stdout] {}", line));
                    }
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let inner_ref = self.inner.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if let Ok(mut g) = inner_ref.lock() {
                        Self::push_log_line(&mut g, format!("[stderr] {}", line));
                    }
                }
            });
        }

        let runtime = LocalServerRuntimeFile {
            pid,
            port: cfg.port,
            model_id: cfg.model_id.clone(),
            executable_name: exe_name.clone(),
            endpoint_id: None,
            started_at: Utc::now(),
        };

        {
            let mut g = self.inner.lock().expect("process mutex poisoned");
            g.child = Some(child);
            g.pid = Some(pid);
            g.port = Some(cfg.port);
        }
        write_runtime_file(&self.paths, &runtime)?;

        if wait_for_http_health {
            let deadline = Instant::now() + health_timeout;
            loop {
                if cancel.is_cancelled() {
                    let _ = self.stop().await;
                    return Err(AppError::Cancelled);
                }

                // Abort fast if the child process exited during startup
                let early_exit = {
                    let mut g = self.inner.lock().expect("process mutex poisoned");
                    if let Some(ch) = g.child.as_mut() {
                        match ch.try_wait() {
                            Ok(Some(st)) => {
                                let tail = g
                                    .logs
                                    .iter()
                                    .rev()
                                    .take(6)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .into_iter()
                                    .rev()
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                Some((st.code(), tail))
                            }
                            _ => None,
                        }
                    } else {
                        Some((None, "Process handle lost".into()))
                    }
                };

                if let Some((code, tail)) = early_exit {
                    let msg = format!(
                        "llama-server terminated during startup (exit code {:?}). Try switching backend (e.g., Vulkan or CPU) or reducing context size.\n{}",
                        code, tail
                    );
                    {
                        let mut g = self.inner.lock().expect("process mutex poisoned");
                        g.child = None;
                        g.pid = None;
                        g.port = None;
                        g.status = LocalServerState::Crashed {
                            message: msg.clone(),
                        };
                    }
                    remove_runtime_file(&self.paths);
                    return Err(AppError::Internal(msg));
                }

                if probe_local_server_health(cfg.port).await {
                    break;
                }

                if Instant::now() >= deadline {
                    let _ = self.stop().await;
                    let msg = format!(
                        "Timed out after {}s waiting for llama-server health endpoint on http://{}:{}/health.",
                        health_timeout.as_secs(),
                        LOCALHOST_BIND_ADDR,
                        cfg.port
                    );
                    {
                        let mut g = self.inner.lock().expect("process mutex poisoned");
                        g.status = LocalServerState::Error {
                            message: msg.clone(),
                        };
                    }
                    return Err(AppError::Timeout(health_timeout.as_secs()));
                }

                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }

        {
            let mut g = self.inner.lock().expect("process mutex poisoned");
            g.status = LocalServerState::Running;
            Self::push_log_line(
                &mut g,
                format!(
                    "Local llama-server ready at http://{}:{}/v1 (PID {})",
                    LOCALHOST_BIND_ADDR, cfg.port, pid
                ),
            );
        }

        // Background exit watcher so crashes after startup are detected promptly
        let inner_watch = self.inner.clone();
        let paths_watch = self.paths.clone();
        let logger_watch = self.logger.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let mut g = match inner_watch.lock() {
                    Ok(g) => g,
                    Err(_) => break,
                };
                if g.pid != Some(pid) {
                    break;
                }
                if let Some(ch) = g.child.as_mut() {
                    if let Ok(Some(st)) = ch.try_wait() {
                        if !matches!(
                            g.status,
                            LocalServerState::Stopping | LocalServerState::Stopped
                        ) {
                            let msg = format!(
                                "llama-server (PID {}) terminated unexpectedly (exit code {:?})",
                                pid,
                                st.code()
                            );
                            g.status = LocalServerState::Crashed {
                                message: msg.clone(),
                            };
                            Self::push_log_line(&mut g, msg.clone());
                            logger_watch.error("local_llm", msg);
                        }
                        g.child = None;
                        g.pid = None;
                        g.port = None;
                        remove_runtime_file(&paths_watch);
                        break;
                    }
                } else {
                    break;
                }
            }
        });

        Ok(runtime)
    }

    /// Gracefully stops the managed server (either in-memory child or verified cross-process PID),
    /// escalating to forced termination only if graceful exit does not finish in time.
    pub async fn stop(&self) -> AppResult<bool> {
        let (maybe_child, maybe_pid, exe_name) = {
            let mut g = self.inner.lock().expect("process mutex poisoned");
            g.status = LocalServerState::Stopping;
            (g.child.take(), g.pid.take(), g.executable_name.clone())
        };

        let mut stopped_any = false;

        if let Some(mut child) = maybe_child {
            #[cfg(any(target_os = "linux", target_os = "android"))]
            if let Some(pid) = maybe_pid {
                let _ = std::process::Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .status();
            }

            let waited = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
            if waited.is_err() {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            stopped_any = true;
        } else if let Some(rt) = read_runtime_file(&self.paths) {
            if terminate_verified_pid(rt.pid, &rt.executable_name)? {
                stopped_any = true;
            }
        } else if let Some(pid) = maybe_pid {
            if !exe_name.is_empty() && terminate_verified_pid(pid, &exe_name)? {
                stopped_any = true;
            }
        }

        remove_runtime_file(&self.paths);
        {
            let mut g = self.inner.lock().expect("process mutex poisoned");
            g.child = None;
            g.pid = None;
            g.port = None;
            g.status = LocalServerState::Stopped;
            if stopped_any {
                Self::push_log_line(&mut g, "Stopped managed llama-server.".into());
            }
        }
        Ok(stopped_any)
    }

    /// Synchronous shutdown helper safe to call from Tauri `RunEvent::Exit` and `Drop`.
    pub fn stop_sync(&self) {
        let (maybe_child, maybe_pid, exe_name) = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            g.status = LocalServerState::Stopping;
            (g.child.take(), g.pid.take(), g.executable_name.clone())
        };

        if let Some(mut child) = maybe_child {
            let _ = child.start_kill();
            // Briefly reap the killed child synchronously so Unix does not leave a zombie process
            let reap_deadline = Instant::now() + Duration::from_millis(350);
            while Instant::now() < reap_deadline {
                match child.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                }
            }
            // Brief best-effort wait via verified PID termination if needed
            if let Some(pid) = maybe_pid {
                if !exe_name.is_empty() {
                    let _ = terminate_verified_pid(pid, &exe_name);
                }
            }
        } else if let Some(pid) = maybe_pid {
            if !exe_name.is_empty() {
                let _ = terminate_verified_pid(pid, &exe_name);
            }
        }
        remove_runtime_file(&self.paths);
        if let Ok(mut g) = self.inner.lock() {
            g.status = LocalServerState::Stopped;
            g.port = None;
        }
    }
}

/// Spawns a detached localhost-only `llama-server` process for CLI `skydive local start` so the
/// server remains available after the CLI command exits, tracking its PID in `runtime.json`.
pub async fn spawn_detached_cli_server(
    paths: &LocalLlmPaths,
    cfg: LlamaServerLaunchConfig,
    health_timeout: Duration,
    cancel: &CancellationToken,
) -> AppResult<LocalServerRuntimeFile> {
    // Check existing runtime file to prevent duplicate instances
    if let Some(existing) = read_runtime_file(paths) {
        if is_managed_process_alive(existing.pid, &existing.executable_name) {
            return Err(AppError::InvalidInput(format!(
                "A managed local llama-server is already running (PID {}, port {}). Run 'skydive local stop' first.",
                existing.pid, existing.port
            )));
        }
        remove_runtime_file(paths);
    }

    if !cfg.executable_path.is_file() {
        return Err(AppError::InvalidInput(format!(
            "llama-server binary not found at '{}'",
            cfg.executable_path.display()
        )));
    }

    let exe_name = cfg
        .executable_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("llama-server")
        .to_string();
    let args = build_llama_server_args(&cfg);

    let log_path = paths.root.join("llama-server.log");
    paths.ensure_dirs()?;
    let log_out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let log_err = log_out.try_clone()?;

    let mut cmd = std::process::Command::new(&cfg.executable_path);
    cmd.args(&args)
        .current_dir(&cfg.working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err));

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::Internal(format!("Failed to start '{}': {}", exe_name, e)))?;
    let pid = child.id();

    let runtime = LocalServerRuntimeFile {
        pid,
        port: cfg.port,
        model_id: cfg.model_id.clone(),
        executable_name: exe_name.clone(),
        endpoint_id: None,
        started_at: Utc::now(),
    };
    write_runtime_file(paths, &runtime)?;

    let deadline = Instant::now() + health_timeout;
    loop {
        if cancel.is_cancelled() {
            let _ = terminate_verified_pid(pid, &exe_name);
            remove_runtime_file(paths);
            return Err(AppError::Cancelled);
        }
        if let Ok(Some(st)) = child.try_wait() {
            remove_runtime_file(paths);
            return Err(AppError::Internal(format!(
                "llama-server exited during startup (exit code {:?}). Check {}.",
                st.code(),
                log_path.display()
            )));
        }
        if probe_local_server_health(cfg.port).await {
            break;
        }
        if Instant::now() >= deadline {
            let _ = terminate_verified_pid(pid, &exe_name);
            remove_runtime_file(paths);
            return Err(AppError::Timeout(health_timeout.as_secs()));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    Ok(runtime)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sleeper_launch_config(tmp: &Path, seconds: u32, port: u16) -> LlamaServerLaunchConfig {
        #[cfg(windows)]
        let (exe, args) = {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
            let ping = PathBuf::from(root).join("System32").join("PING.EXE");
            (
                ping,
                vec![
                    "127.0.0.1".to_string(),
                    "-n".to_string(),
                    (seconds + 1).to_string(),
                ],
            )
        };
        #[cfg(not(windows))]
        let (exe, args) = (PathBuf::from("/bin/sleep"), vec![seconds.to_string()]);

        LlamaServerLaunchConfig {
            executable_path: exe,
            working_dir: tmp.to_path_buf(),
            gguf_path: tmp.join("model.gguf"),
            mmproj_path: tmp.join("mmproj.gguf"),
            model_id: "qwen3.5-4b-q4".into(),
            port,
            context_size: 8192,
            gpu_layers: 99,
            custom_args_override: Some(args),
        }
    }

    #[test]
    fn builds_strict_localhost_args_with_mmproj_and_allocates_loopback_port() {
        let cfg = LlamaServerLaunchConfig {
            executable_path: PathBuf::from("llama-server"),
            working_dir: PathBuf::from("."),
            gguf_path: PathBuf::from("/data/model.gguf"),
            mmproj_path: PathBuf::from("/data/mmproj.gguf"),
            model_id: "qwen3.5-4b-q4".into(),
            port: 18080,
            context_size: 8192,
            gpu_layers: 32,
            custom_args_override: None,
        };
        let args = build_llama_server_args(&cfg);
        assert!(args.windows(2).any(|w| w == ["--host", "127.0.0.1"]));
        assert!(!args.iter().any(|a| a == "0.0.0.0"));
        assert!(args.windows(2).any(|w| w == ["--mmproj", "/data/mmproj.gguf"]));
        assert!(args.windows(2).any(|w| w == ["-ngl", "32"]));

        let free_port = allocate_localhost_port(None).unwrap();
        assert!(free_port >= 1024);
    }

    #[tokio::test]
    async fn manages_process_startup_duplicate_prevention_shutdown_and_unexpected_exit() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalLlmPaths::from_app_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let logger = DiagnosticLogger::new(None);
        let ctrl = LlamaProcessController::new(paths.clone(), logger);
        let cancel = CancellationToken::new();

        let port = allocate_localhost_port(None).unwrap();
        let cfg = sleeper_launch_config(tmp.path(), 15, port);

        // 1. Start process cleanly
        let rt = ctrl
            .spawn_and_wait_ready(cfg.clone(), false, Duration::from_secs(2), &cancel)
            .await
            .unwrap();
        assert!(rt.pid > 0);
        assert!(paths.runtime_file.is_file());
        assert_eq!(ctrl.status_snapshot().status, LocalServerState::Running);

        // 2. Duplicate startup must be prevented
        let dup = ctrl
            .spawn_and_wait_ready(cfg, false, Duration::from_secs(2), &cancel)
            .await;
        assert!(dup.is_err());

        // 3. Graceful stop cleans up process and runtime file
        assert!(ctrl.stop().await.unwrap());
        assert_eq!(ctrl.status_snapshot().status, LocalServerState::Stopped);
        assert!(!paths.runtime_file.exists());

        // 4. Unexpected termination detection
        let short_cfg = sleeper_launch_config(tmp.path(), 1, port);
        ctrl.spawn_and_wait_ready(short_cfg, false, Duration::from_secs(2), &cancel)
            .await
            .unwrap();

        let mut detected_crash = false;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if matches!(ctrl.status_snapshot().status, LocalServerState::Crashed { .. }) {
                detected_crash = true;
                break;
            }
        }
        assert!(
            detected_crash,
            "expected unexpected child exit to transition status to Crashed"
        );
        assert!(!paths.runtime_file.exists());
    }

    #[tokio::test]
    async fn stop_sync_cleans_up_running_process_on_app_exit() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalLlmPaths::from_app_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let ctrl = LlamaProcessController::new(paths.clone(), DiagnosticLogger::new(None));
        let port = allocate_localhost_port(None).unwrap();
        let cfg = sleeper_launch_config(tmp.path(), 15, port);

        let rt = ctrl
            .spawn_and_wait_ready(cfg, false, Duration::from_secs(2), &CancellationToken::new())
            .await
            .unwrap();
        assert!(is_managed_process_alive(rt.pid, &rt.executable_name));

        ctrl.stop_sync();
        let mut exited = false;
        for _ in 0..20 {
            if !is_managed_process_alive(rt.pid, &rt.executable_name) {
                exited = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(exited, "expected managed process PID {} to exit cleanly after stop_sync", rt.pid);
        assert!(!paths.runtime_file.exists());
    }
}
