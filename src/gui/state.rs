use crate::agent::{AgentEventSink, AgentStateSnapshot, StreamDeltaPayload, TaskOrchestrator};
use crate::ai::EndpointManager;
use crate::cli::default_app_data_dir;
use crate::error::AppResult;
use crate::local_llm::installer::LocalLlmProgressEvent;
use crate::local_llm::{LocalHealthReport, LocalLlmManager};
use crate::logging::DiagnosticLogger;
use crate::models::{AppSettings, TaskEventRecord};
use crate::overlay::OverlayUpdatePayload;
use crate::perception::DesktopObservation;
use crate::storage::credentials::default_credential_store;
use crate::storage::Database;
use crate::update::{UpdateCheckResult, UpdateDownloadProgress, UpdateDownloadResult};
use crate::vault::CredentialVault;
use crate::voice::VoiceService;
use eframe::egui;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const MAX_LIVE_EVENTS: usize = 300;
const MAX_OBSERVATION_HISTORY: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Endpoints,
    LocalModel,
    Memory,
    Vault,
    Permissions,
    General,
    Capture,
    PrivacyBackups,
    Diagnostics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub message: String,
    pub kind: ToastKind,
    pub created_at: Instant,
}

impl ToastNotice {
    pub fn new(message: impl Into<String>, kind: ToastKind) -> Self {
        Self {
            message: message.into(),
            kind,
            created_at: Instant::now(),
        }
    }

    pub fn is_expired(&self) -> bool {
        self.created_at.elapsed() > Duration::from_secs(5)
    }
}

/// Thread-safe live state bridge fed directly from `TaskOrchestrator`, `LocalLlmManager`,
/// and async background tasks without any IPC serialization overhead.
#[derive(Default)]
pub struct LiveGuiState {
    pub agent_state: AgentStateSnapshot,
    pub events: VecDeque<TaskEventRecord>,
    pub stream_buffer: String,
    pub latest_observation: Option<DesktopObservation>,
    pub observation_history: VecDeque<DesktopObservation>,
    pub overlay: Option<OverlayUpdatePayload>,
    pub local_llm_progress: Option<LocalLlmProgressEvent>,
    pub local_health: Option<LocalHealthReport>,
    pub update_check: Option<UpdateCheckResult>,
    pub update_progress: Option<UpdateDownloadProgress>,
    pub update_downloaded: Option<UpdateDownloadResult>,
    pub update_cancel: Option<CancellationToken>,
    pub pending_toast: Option<ToastNotice>,
    pub needs_refresh_endpoints: bool,
    pub needs_refresh_sessions: bool,
    pub needs_refresh_local_llm: bool,
    pub observation_revision: u64,
}

/// Pure-Rust `AgentEventSink` feeding `LiveGuiState` and waking the `egui` event loop immediately.
#[derive(Clone)]
pub struct NativeEventSink {
    live: Arc<Mutex<LiveGuiState>>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl NativeEventSink {
    pub fn new(live: Arc<Mutex<LiveGuiState>>) -> Self {
        Self {
            live,
            ctx: Arc::new(Mutex::new(None)),
        }
    }

    pub fn attach_egui_ctx(&self, egui_ctx: egui::Context) {
        if let Ok(mut g) = self.ctx.lock() {
            *g = Some(egui_ctx);
        }
    }

    pub fn wake_ui(&self) {
        if let Ok(g) = self.ctx.lock() {
            if let Some(c) = g.as_ref() {
                c.request_repaint();
            }
        }
    }
}

impl AgentEventSink for NativeEventSink {
    fn emit_state(&self, state: &AgentStateSnapshot) {
        if let Ok(mut g) = self.live.lock() {
            let ended = matches!(
                state.status,
                crate::agent::AgentStatus::Completed
                    | crate::agent::AgentStatus::Cancelled
                    | crate::agent::AgentStatus::Error
            );
            g.agent_state = state.clone();
            if ended {
                g.needs_refresh_sessions = true;
            }
        }
        self.wake_ui();
    }

    fn emit_stream(&self, delta: &StreamDeltaPayload) {
        if let Ok(mut g) = self.live.lock() {
            if delta.reset {
                g.stream_buffer.clear();
            }
            g.stream_buffer.push_str(&delta.delta);
        }
        self.wake_ui();
    }

    fn emit_event(&self, event: &TaskEventRecord) {
        if let Ok(mut g) = self.live.lock() {
            if g.events.len() >= MAX_LIVE_EVENTS {
                g.events.pop_front();
            }
            g.events.push_back(event.clone());
        }
        self.wake_ui();
    }

    fn emit_observation(&self, obs: &DesktopObservation) {
        if let Ok(mut g) = self.live.lock() {
            g.latest_observation = Some(obs.clone());
            g.observation_revision = g.observation_revision.wrapping_add(1);
            if obs.screenshot.is_some() {
                if g.observation_history.len() >= MAX_OBSERVATION_HISTORY {
                    g.observation_history.pop_front();
                }
                g.observation_history.push_back(obs.clone());
            }
        }
        self.wake_ui();
    }

    fn emit_overlay(
        &self,
        _settings: &AppSettings,
        _obs: Option<&DesktopObservation>,
        payload: OverlayUpdatePayload,
    ) {
        if let Ok(mut g) = self.live.lock() {
            g.overlay = Some(payload);
        }
        self.wake_ui();
    }

    fn hide_overlay(&self) {
        if let Ok(mut g) = self.live.lock() {
            if let Some(ov) = g.overlay.as_mut() {
                ov.active = false;
            }
        }
        self.wake_ui();
    }
}

/// Pure-Rust application service core shared directly by the native `eframe` GUI (zero Tauri runtime).
pub struct AppCore {
    pub data_dir: PathBuf,
    pub db: Database,
    pub endpoints: EndpointManager,
    pub orchestrator: TaskOrchestrator,
    pub vault: CredentialVault,
    pub voice: VoiceService,
    pub local_llm: LocalLlmManager,
    pub logger: DiagnosticLogger,
    pub runtime: tokio::runtime::Runtime,
    pub live: Arc<Mutex<LiveGuiState>>,
    pub sink: NativeEventSink,
}

impl AppCore {
    pub fn initialize(custom_data_dir: Option<PathBuf>) -> AppResult<Self> {
        let data_dir = custom_data_dir.unwrap_or_else(default_app_data_dir);
        let db_path = data_dir.join("openskydive.db");
        let log_dir = data_dir.join("logs");

        let logger = DiagnosticLogger::new(Some(&log_dir));
        let db = Database::open(&db_path)?;
        let credentials = default_credential_store();
        let endpoints = EndpointManager::new(db.clone(), credentials.clone(), logger.clone());
        let vault = CredentialVault::new(db.clone(), credentials.clone(), logger.clone());
        let orchestrator = TaskOrchestrator::new(db.clone(), endpoints.clone(), logger.clone());
        orchestrator.attach_vault(vault.clone());
        let voice = VoiceService::new(credentials, logger.clone());
        let local_llm = LocalLlmManager::new(
            &data_dir,
            db.clone(),
            endpoints.clone(),
            logger.clone(),
        );

        let live = Arc::new(Mutex::new(LiveGuiState::default()));
        let sink = NativeEventSink::new(live.clone());
        orchestrator.attach_sink(Arc::new(sink.clone()));

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("skydive-async")
            .build()
            .map_err(|e| crate::error::AppError::Internal(format!("Tokio runtime init failed: {}", e)))?;

        logger.info(
            "app",
            format!(
                "Open Skydive Pure-Rust GUI v{} initialized (db={})",
                env!("CARGO_PKG_VERSION"),
                db_path.display()
            ),
        );

        Ok(Self {
            data_dir,
            db,
            endpoints,
            orchestrator,
            vault,
            voice,
            local_llm,
            logger,
            runtime,
            live,
            sink,
        })
    }

    pub fn notify(&self, message: impl Into<String>, kind: ToastKind) {
        if let Ok(mut g) = self.live.lock() {
            g.pending_toast = Some(ToastNotice::new(message, kind));
        }
        self.sink.wake_ui();
    }
}

impl Drop for AppCore {
    fn drop(&mut self) {
        self.orchestrator.cancel_current_task();
        self.voice.interrupt();
        self.local_llm.stop_server_sync();
    }
}
