use crate::ai::parser::{parse_agent_plan, AgentPlanResponse, GoalStatus, ProposedAction};
use crate::ai::prompts::{build_agent_system_prompt, build_observation_user_prompt};
use crate::ai::{AiImage, AiMessage, AiRequest, DeltaCallback, EndpointManager};
use crate::error::{AppError, AppResult};
use crate::interaction::{
    resolve_proposed_action, ActionExecutionReport, InteractionBackend, ResolvedAction,
    Win32InteractionBackend,
};
use crate::logging::DiagnosticLogger;
use crate::models::{
    estimate_token_cost_usd, AppSettings, CaptureSettings, ObservationPermissions, QueuedTaskItem,
    SessionMetrics, TaskCheckpointRecord, TaskEventRecord, TaskSessionRecord, VaultEntryMetadata,
};
use crate::overlay::{build_overlay_elements, OverlayUpdatePayload};
use crate::perception::fs_tools::{
    create_file_backup_snapshot, default_backups_dir, safe_append_text_file,
    safe_archive_delete_file, safe_copy_file, safe_create_directory, safe_file_checksum,
    safe_file_diff, safe_file_info, safe_find_files, safe_list_directory,
    safe_move_or_rename_path, safe_read_text_file, safe_search_in_files, safe_write_text_file,
};
use crate::perception::privacy_blur::is_sensitive_question;
use crate::perception::video_stream::{
    spawn_background_video_sampler, VideoStreamBuffer, VideoStreamMode,
};
use crate::perception::{format_observation_for_model, observe_desktop, DesktopObservation};
use crate::safety::{
    assess_action_full, detect_prompt_injection, ApprovalDecision, ApprovalGate,
    ApprovalRequestPayload, PauseController, RiskLevel,
};
use crate::storage::Database;
use crate::vault::CredentialVault;
use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Idle,
    Observing,
    Thinking,
    Executing,
    Paused,
    AwaitingApproval,
    AwaitingUserInput,
    Completed,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStateSnapshot {
    pub session_id: Option<String>,
    pub status: AgentStatus,
    pub instruction: Option<String>,
    pub endpoint_id: Option<String>,
    pub model_id: Option<String>,
    pub step_number: u32,
    pub max_steps: u32,
    pub reasoning_summary: String,
    pub plan_steps: Vec<String>,
    pub current_action: Option<String>,
    pub final_message: Option<String>,
    pub pending_approval: Option<ApprovalRequestPayload>,
    pub pending_question: Option<UserQuestionPayload>,
    pub error_message: Option<String>,
    pub paused: bool,
    #[serde(default)]
    pub metrics: SessionMetrics,
    #[serde(default)]
    pub queued_tasks: Vec<QueuedTaskItem>,
}

impl Default for AgentStateSnapshot {
    fn default() -> Self {
        Self {
            session_id: None,
            status: AgentStatus::Idle,
            instruction: None,
            endpoint_id: None,
            model_id: None,
            step_number: 0,
            max_steps: 25,
            reasoning_summary: String::new(),
            plan_steps: Vec::new(),
            current_action: None,
            final_message: None,
            pending_approval: None,
            pending_question: None,
            error_message: None,
            paused: false,
            metrics: SessionMetrics::default(),
            queued_tasks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserQuestionPayload {
    pub id: String,
    pub session_id: String,
    pub question: String,
    pub options: Vec<String>,
    #[serde(default)]
    pub is_sensitive: bool,
    #[serde(default)]
    pub suggested_vault_entries: Vec<VaultEntryMetadata>,
}

#[derive(Debug, Clone)]
pub struct UserReplyInput {
    pub text: String,
    pub is_sensitive: bool,
}

fn scrub_session_secrets(input: &str, secrets: &[String]) -> String {
    let mut out = input.to_string();
    for s in secrets {
        if s.len() >= 3 {
            out = out.replace(s, "[REDACTED]");
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamDeltaPayload {
    pub session_id: String,
    pub step_number: u32,
    pub delta: String,
    pub reset: bool,
}

/// Abstract perception source so integration tests can inject deterministic snapshots.
#[async_trait]
pub trait PerceptionProvider: Send + Sync {
    async fn observe(
        &self,
        capture_settings: CaptureSettings,
        obs_perms: ObservationPermissions,
        max_dim_override: Option<u32>,
        previous_hash: Option<String>,
        include_ocr: bool,
    ) -> AppResult<DesktopObservation>;

    /// Returns true for live OS perception providers where background video-stream frame sampling is safe.
    fn supports_background_video_sampling(&self) -> bool {
        false
    }
}

pub struct WindowsPerceptionProvider;

#[async_trait]
impl PerceptionProvider for WindowsPerceptionProvider {
    fn supports_background_video_sampling(&self) -> bool {
        true
    }

    async fn observe(
        &self,
        capture_settings: CaptureSettings,
        obs_perms: ObservationPermissions,
        max_dim_override: Option<u32>,
        previous_hash: Option<String>,
        include_ocr: bool,
    ) -> AppResult<DesktopObservation> {
        observe_desktop(
            capture_settings,
            obs_perms,
            max_dim_override,
            previous_hash,
            include_ocr,
        )
        .await
    }
}

/// Event emission sink decoupling agent orchestration from the GUI/CLI transport.
pub trait AgentEventSink: Send + Sync {
    fn emit_state(&self, state: &AgentStateSnapshot);
    fn emit_stream(&self, delta: &StreamDeltaPayload);
    fn emit_event(&self, event: &TaskEventRecord);
    fn emit_observation(&self, obs: &DesktopObservation);
    fn emit_overlay(
        &self,
        settings: &AppSettings,
        obs: Option<&DesktopObservation>,
        payload: OverlayUpdatePayload,
    );
    fn hide_overlay(&self);
    fn set_main_window_hidden_for_capture(&self, _hidden: bool) {}
}

/// No-op/recording sink for automated tests.
#[derive(Default)]
pub struct RecordingEventSink {
    pub states: Mutex<Vec<AgentStateSnapshot>>,
    pub events: Mutex<Vec<TaskEventRecord>>,
    pub streams: Mutex<Vec<String>>,
}

impl AgentEventSink for RecordingEventSink {
    fn emit_state(&self, state: &AgentStateSnapshot) {
        self.states.lock().unwrap().push(state.clone());
    }
    fn emit_stream(&self, delta: &StreamDeltaPayload) {
        self.streams.lock().unwrap().push(delta.delta.clone());
    }
    fn emit_event(&self, event: &TaskEventRecord) {
        self.events.lock().unwrap().push(event.clone());
    }
    fn emit_observation(&self, _obs: &DesktopObservation) {}
    fn emit_overlay(
        &self,
        _settings: &AppSettings,
        _obs: Option<&DesktopObservation>,
        _payload: OverlayUpdatePayload,
    ) {
    }
    fn hide_overlay(&self) {}
}

struct ActiveRunControl {
    cancel: CancellationToken,
    pause: PauseController,
    pending_question_tx: Option<oneshot::Sender<UserReplyInput>>,
    guidance_queue: Arc<Mutex<Vec<String>>>,
    step_once_armed: Arc<AtomicBool>,
}

/// Coordinates the full observe -> plan -> validate -> approve -> execute -> observe loop.
#[derive(Clone)]
pub struct TaskOrchestrator {
    db: Database,
    endpoints: EndpointManager,
    vault: Arc<Mutex<Option<CredentialVault>>>,
    perception: Arc<dyn PerceptionProvider>,
    interaction: Arc<dyn InteractionBackend>,
    approval_gate: ApprovalGate,
    state: Arc<Mutex<AgentStateSnapshot>>,
    active_run: Arc<Mutex<Option<ActiveRunControl>>>,
    task_queue: Arc<Mutex<VecDeque<QueuedTaskItem>>>,
    sink: Arc<Mutex<Option<Arc<dyn AgentEventSink>>>>,
    backup_dir: Arc<Mutex<Option<std::path::PathBuf>>>,
    logger: DiagnosticLogger,
    ripple_counter: Arc<AtomicU64>,
}

impl TaskOrchestrator {
    pub fn new(
        db: Database,
        endpoints: EndpointManager,
        logger: DiagnosticLogger,
    ) -> Self {
        Self::with_backends(
            db,
            endpoints,
            Arc::new(WindowsPerceptionProvider),
            Arc::new(Win32InteractionBackend),
            logger,
        )
    }

    pub fn with_backends(
        db: Database,
        endpoints: EndpointManager,
        perception: Arc<dyn PerceptionProvider>,
        interaction: Arc<dyn InteractionBackend>,
        logger: DiagnosticLogger,
    ) -> Self {
        Self {
            db,
            endpoints,
            vault: Arc::new(Mutex::new(None)),
            perception,
            interaction,
            approval_gate: ApprovalGate::new(),
            state: Arc::new(Mutex::new(AgentStateSnapshot::default())),
            active_run: Arc::new(Mutex::new(None)),
            task_queue: Arc::new(Mutex::new(VecDeque::new())),
            sink: Arc::new(Mutex::new(None)),
            backup_dir: Arc::new(Mutex::new(None)),
            logger,
            ripple_counter: Arc::new(AtomicU64::new(1)),
        }
    }

    /// Overrides the directory used for automatic pre-mutation workspace file backup snapshots.
    pub fn set_backup_dir(&self, dir: std::path::PathBuf) {
        *self.backup_dir.lock().unwrap() = Some(dir);
    }

    fn resolved_backup_dir(&self) -> std::path::PathBuf {
        self.backup_dir
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(default_backups_dir)
    }

    fn queued_tasks_snapshot(&self) -> Vec<QueuedTaskItem> {
        self.task_queue.lock().unwrap().iter().cloned().collect()
    }

    /// Enqueues a task to run sequentially after the active task finishes (or starts immediately if idle).
    pub fn enqueue_task(
        &self,
        instruction: String,
        endpoint_id: Option<String>,
        continue_context: bool,
    ) -> AppResult<String> {
        let trimmed = instruction.trim().to_string();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput(
                "Queued instruction cannot be empty.".into(),
            ));
        }

        let is_active = self.active_run.lock().unwrap().is_some();
        if !is_active {
            return self.start_task_with_options(trimmed, endpoint_id, continue_context);
        }

        let item = QueuedTaskItem {
            id: uuid::Uuid::new_v4().to_string(),
            instruction: trimmed.clone(),
            endpoint_id,
            continue_context,
            enqueued_at: Utc::now(),
        };
        let item_id = item.id.clone();
        let snapshot = {
            let mut q = self.task_queue.lock().unwrap();
            q.push_back(item);
            q.iter().cloned().collect::<Vec<_>>()
        };
        self.update_state(|s| {
            s.queued_tasks = snapshot;
        });
        self.logger.info(
            "queue",
            format!("Queued follow-up task: '{}'", trimmed.chars().take(80).collect::<String>()),
        );
        Ok(item_id)
    }

    pub fn remove_queued_task(&self, queue_id: &str) -> AppResult<bool> {
        let (removed, snapshot) = {
            let mut q = self.task_queue.lock().unwrap();
            let before = q.len();
            q.retain(|item| item.id != queue_id);
            (q.len() < before, q.iter().cloned().collect::<Vec<_>>())
        };
        self.update_state(|s| {
            s.queued_tasks = snapshot;
        });
        Ok(removed)
    }

    pub fn clear_task_queue(&self) {
        {
            let mut q = self.task_queue.lock().unwrap();
            q.clear();
        }
        self.update_state(|s| {
            s.queued_tasks.clear();
        });
        self.logger.info("queue", "Cleared sequential task queue");
    }

    pub fn attach_vault(&self, vault: CredentialVault) {
        *self.vault.lock().unwrap() = Some(vault);
    }

    pub fn attach_sink(&self, sink: Arc<dyn AgentEventSink>) {
        *self.sink.lock().unwrap() = Some(sink);
    }

    pub fn current_state(&self) -> AgentStateSnapshot {
        self.state.lock().unwrap().clone()
    }

    fn update_state(&self, f: impl FnOnce(&mut AgentStateSnapshot)) {
        let snapshot = {
            let mut guard = self.state.lock().unwrap();
            f(&mut guard);
            guard.clone()
        };
        if let Some(sink) = self.sink.lock().unwrap().clone() {
            sink.emit_state(&snapshot);
        }
    }

    fn record_event(
        &self,
        session_id: &str,
        kind: &str,
        title: impl Into<String>,
        detail: impl Into<String>,
        risk_level: Option<RiskLevel>,
        save_history: bool,
    ) {
        let ev = TaskEventRecord {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            kind: kind.to_string(),
            title: title.into(),
            detail: detail.into(),
            risk_level: risk_level.map(|r| format!("{:?}", r).to_ascii_lowercase()),
            timestamp: Utc::now(),
        };
        if save_history {
            let _ = self.db.append_task_event(&ev);
        }
        if let Some(sink) = self.sink.lock().unwrap().clone() {
            sink.emit_event(&ev);
        }
    }

    /// Immediately cancels any running task, active network call, approval prompt, or wait.
    pub fn cancel_current_task(&self) {
        let had_active = {
            let mut active = self.active_run.lock().unwrap();
            if let Some(ctrl) = active.as_mut() {
                ctrl.cancel.cancel();
                ctrl.pause.resume();
                if let Some(tx) = ctrl.pending_question_tx.take() {
                    let _ = tx.send(UserReplyInput {
                        text: String::new(),
                        is_sensitive: false,
                    });
                }
                true
            } else {
                false
            }
        };
        self.approval_gate.cancel_all();
        if let Some(sink) = self.sink.lock().unwrap().clone() {
            sink.hide_overlay();
        }
        if had_active {
            self.update_state(|s| {
                if matches!(
                    s.status,
                    AgentStatus::Observing
                        | AgentStatus::Thinking
                        | AgentStatus::Executing
                        | AgentStatus::Paused
                        | AgentStatus::AwaitingApproval
                        | AgentStatus::AwaitingUserInput
                ) {
                    s.status = AgentStatus::Cancelled;
                    s.paused = false;
                    s.pending_approval = None;
                    s.pending_question = None;
                    s.current_action = None;
                }
            });
            self.logger.warn("agent", "Task cancelled by user");
        }
    }

    pub fn pause(&self) -> AppResult<()> {
        let active = self.active_run.lock().unwrap();
        let Some(ctrl) = active.as_ref() else {
            return Err(AppError::InvalidInput("No active task to pause".into()));
        };
        ctrl.pause.pause();
        self.update_state(|s| {
            s.paused = true;
            if matches!(
                s.status,
                AgentStatus::Observing | AgentStatus::Thinking | AgentStatus::Executing
            ) {
                s.status = AgentStatus::Paused;
            }
        });
        self.logger.info("agent", "Task paused by user");
        Ok(())
    }

    pub fn resume(&self) -> AppResult<()> {
        let active = self.active_run.lock().unwrap();
        let Some(ctrl) = active.as_ref() else {
            return Err(AppError::InvalidInput("No active task to resume".into()));
        };
        ctrl.step_once_armed.store(false, Ordering::SeqCst);
        ctrl.pause.resume();
        self.update_state(|s| {
            s.paused = false;
            if s.status == AgentStatus::Paused {
                s.status = AgentStatus::Observing;
            }
        });
        self.logger.info("agent", "Task resumed by user");
        Ok(())
    }

    /// Advances a paused task by exactly one observe/plan/execute step, then automatically pauses again.
    pub fn step_once(&self) -> AppResult<()> {
        let active = self.active_run.lock().unwrap();
        let Some(ctrl) = active.as_ref() else {
            return Err(AppError::InvalidInput("No active task to step".into()));
        };
        ctrl.step_once_armed.store(true, Ordering::SeqCst);
        ctrl.pause.resume();
        self.update_state(|s| {
            s.paused = false;
            if s.status == AgentStatus::Paused {
                s.status = AgentStatus::Observing;
                s.current_action = Some("Advancing single step...".into());
            }
        });
        self.logger.info("agent", "Advancing task by one step (Step Once)");
        Ok(())
    }

    pub fn submit_approval(&self, approval_id: &str, decision: ApprovalDecision) -> AppResult<()> {
        self.approval_gate.resolve(approval_id, decision)?;
        self.update_state(|s| {
            s.pending_approval = None;
        });
        Ok(())
    }

    pub fn submit_user_reply(&self, reply: String, is_sensitive: bool) -> AppResult<()> {
        let mut active = self.active_run.lock().unwrap();
        let Some(ctrl) = active.as_mut() else {
            return Err(AppError::InvalidInput("No active task waiting for reply".into()));
        };
        let Some(tx) = ctrl.pending_question_tx.take() else {
            return Err(AppError::InvalidInput("Agent is not currently waiting for a reply".into()));
        };
        let _ = tx.send(UserReplyInput {
            text: reply,
            is_sensitive,
        });
        self.update_state(|s| {
            s.pending_question = None;
            s.status = AgentStatus::Observing;
        });
        Ok(())
    }

    /// Injects live mid-run steering guidance into the active agent loop without restarting the task.
    pub fn inject_user_guidance(&self, message: String) -> AppResult<()> {
        let trimmed = message.trim().to_string();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput("Guidance message cannot be empty".into()));
        }
        let session_id = {
            let active = self.active_run.lock().unwrap();
            let Some(ctrl) = active.as_ref() else {
                return Err(AppError::InvalidInput(
                    "No active task is running to receive guidance".into(),
                ));
            };
            ctrl.guidance_queue.lock().unwrap().push(trimmed.clone());
            self.current_state().session_id
        };
        if let Some(sid) = session_id {
            let save_hist = self
                .db
                .load_settings()
                .map(|s| s.privacy.save_task_history)
                .unwrap_or(true);
            self.record_event(
                &sid,
                "user_guidance",
                "Live user guidance",
                &trimmed,
                Some(RiskLevel::ReadOnly),
                save_hist,
            );
        }
        self.logger.info("agent", "Received live mid-run user guidance");
        Ok(())
    }

    /// Starts a desktop task in a background Tokio task and returns the new session ID.
    /// When `continue_context` is true, carries over the previous session's instruction and summary.
    pub fn start_task(
        &self,
        instruction: String,
        endpoint_id: Option<String>,
    ) -> AppResult<String> {
        self.start_task_with_options(instruction, endpoint_id, false)
    }

    pub fn start_task_with_options(
        &self,
        instruction: String,
        endpoint_id: Option<String>,
        continue_context: bool,
    ) -> AppResult<String> {
        let trimmed = instruction.trim().to_string();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput(
                "Please enter an instruction for Open Skydive.".into(),
            ));
        }

        let prior_context = if continue_context {
            let prev = self.current_state();
            match (prev.instruction, prev.final_message) {
                (Some(prev_instr), Some(prev_summary)) => Some(format!(
                    "Previous task: \"{}\"\nPrevious result: \"{}\"",
                    prev_instr, prev_summary
                )),
                (Some(prev_instr), None) if !prev.reasoning_summary.is_empty() => Some(format!(
                    "Previous task: \"{}\"\nLast progress: \"{}\"",
                    prev_instr, prev.reasoning_summary
                )),
                _ => None,
            }
        } else {
            None
        };

        // Cancel any previously active run cleanly before starting a new one
        self.cancel_current_task();

        // Validate endpoint availability upfront so the user gets immediate feedback
        let endpoint = match endpoint_id.as_deref() {
            Some(id) => self.endpoints.get_endpoint(id)?,
            None => self.endpoints.get_default_endpoint()?.ok_or_else(|| {
                AppError::Config(
                    "No AI endpoint configured. Open Settings > AI Endpoints to add your provider."
                        .into(),
                )
            })?,
        };

        let effective_instruction = match prior_context {
            Some(ctx) => format!("FOLLOW-UP CONTEXT:\n{}\n\nNEW INSTRUCTION:\n{}", ctx, trimmed),
            None => trimmed,
        };

        let session_id = uuid::Uuid::new_v4().to_string();
        let cancel = CancellationToken::new();
        let pause = PauseController::new();
        let guidance_queue = Arc::new(Mutex::new(Vec::new()));
        let step_once_armed = Arc::new(AtomicBool::new(false));

        {
            let mut active = self.active_run.lock().unwrap();
            *active = Some(ActiveRunControl {
                cancel: cancel.clone(),
                pause: pause.clone(),
                pending_question_tx: None,
                guidance_queue,
                step_once_armed,
            });
        }

        let orchestrator = self.clone();
        let sid = session_id.clone();
        let ep_id = endpoint.id.clone();

        let task_future = async move {
            if let Err(err) = orchestrator
                .execute_task_loop(sid, effective_instruction, ep_id, cancel, pause)
                .await
            {
                let msg = err.to_string();
                orchestrator.logger.error("agent", format!("Task failed to start: {}", msg));
                orchestrator.update_state(|s| {
                    s.status = AgentStatus::Error;
                    s.error_message = Some(msg);
                    s.current_action = None;
                    s.paused = false;
                });
            }
        };

        // Works safely whether invoked inside an active Tokio runtime or from an OS UI thread
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(task_future);
        } else {
            std::thread::Builder::new()
                .name("skydive-task-runner".into())
                .spawn(move || {
                    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    {
                        rt.block_on(task_future);
                    }
                })
                .map_err(|e| AppError::Internal(format!("Failed spawning task thread: {}", e)))?;
        }

        Ok(session_id)
    }

    /// Runs the complete observe -> plan -> validate -> approve -> execute -> observe loop.
    /// Public so automated integration tests can await completion deterministically.
    pub async fn execute_task_loop(
        &self,
        session_id: String,
        instruction: String,
        endpoint_id: String,
        cancel: CancellationToken,
        pause: PauseController,
    ) -> AppResult<AgentStateSnapshot> {
        let initial_settings = self.db.load_settings().unwrap_or_default();
        let save_history = initial_settings.privacy.save_task_history;
        let max_steps = initial_settings.agent.max_steps_per_task.clamp(1, 100);
        let endpoint_meta = self.endpoints.get_endpoint(&endpoint_id)?;

        let mut session_record = TaskSessionRecord {
            id: session_id.clone(),
            instruction: instruction.clone(),
            endpoint_id: Some(endpoint_meta.id.clone()),
            model_id: Some(endpoint_meta.model_id.clone()),
            status: "running".into(),
            summary: None,
            step_count: 0,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        if save_history {
            let _ = self.db.upsert_session(&session_record);
        }

        let preserved_queue = self.queued_tasks_snapshot();
        self.update_state(|s| {
            *s = AgentStateSnapshot {
                session_id: Some(session_id.clone()),
                status: AgentStatus::Observing,
                instruction: Some(instruction.clone()),
                endpoint_id: Some(endpoint_meta.id.clone()),
                model_id: Some(endpoint_meta.model_id.clone()),
                step_number: 0,
                max_steps,
                reasoning_summary: "Starting task and inspecting current desktop state...".into(),
                plan_steps: Vec::new(),
                current_action: None,
                final_message: None,
                pending_approval: None,
                pending_question: None,
                error_message: None,
                paused: false,
                metrics: SessionMetrics::default(),
                queued_tasks: preserved_queue,
            };
        });

        let task_started = Instant::now();

        self.record_event(
            &session_id,
            "instruction",
            "User instruction received",
            &instruction,
            Some(RiskLevel::ReadOnly),
            save_history,
        );

        let mut action_history: Vec<String> = Vec::new();
        let mut session_secrets: Vec<String> = Vec::new();
        let mut trusted_windows_for_session: HashSet<String> = HashSet::new();
        let mut previous_hash: Option<String> = None;
        let mut unchanged_streak = 0u32;
        let mut active_endpoint_id = endpoint_id.clone();

        // Video Streaming Model temporal frame ring buffer (motion-filtered keyframes)
        let init_settings = self.db.load_settings().unwrap_or_default();
        let init_capture = init_settings.capture.clone();
        let video_mode = VideoStreamMode::parse_loose(&init_capture.video_stream_mode);
        let video_buffer = VideoStreamBuffer::new(
            init_capture.video_stream_max_frames.clamp(2, 8).max(4),
            init_capture.video_stream_motion_threshold,
            video_mode,
            init_capture.video_stream_fps,
        );
        let sampler_cancel = cancel.child_token();
        let _video_sampler_handle = if init_capture.video_stream_enabled
            && init_settings.observation.allow_screen_capture
            && self.perception.supports_background_video_sampling()
        {
            Some(spawn_background_video_sampler(
                video_buffer.clone(),
                init_capture.clone(),
                init_settings.observation.clone(),
                sampler_cancel.clone(),
            ))
        } else {
            None
        };

        let loop_result: AppResult<String> = async {
            for step in 1..=max_steps {
                pause.wait_if_paused(&cancel).await?;
                if cancel.is_cancelled() {
                    return Err(AppError::Cancelled);
                }

                // Reload settings and active endpoint on each step so users can adjust permissions
                // or switch settings live without restarting!
                let settings = self.db.load_settings().unwrap_or_default();
                if settings.agent.corner_failsafe_enabled && self.interaction.is_failsafe_triggered() {
                    self.record_event(
                        &session_id,
                        "warning",
                        "Corner failsafe triggered",
                        "Mouse cursor reached top-left emergency failsafe corner. Stopping task immediately.",
                        Some(RiskLevel::High),
                        save_history,
                    );
                    self.logger.warn("safety", "Corner failsafe halted active task");
                    return Err(AppError::Cancelled);
                }
                let mut endpoint = self.endpoints.get_endpoint(&active_endpoint_id)?;
                let using_vision = endpoint.capabilities.supports_vision
                    && settings.observation.allow_screen_capture;

                self.update_state(|s| {
                    s.status = AgentStatus::Observing;
                    s.step_number = step;
                    s.current_action = Some("Observing desktop state".into());
                });

                // 1. Observe Desktop (optionally auto-hiding main window briefly so single-screen capture sees underneath)
                let auto_hide = settings.agent.auto_hide_window_during_capture;
                if auto_hide {
                    if let Some(sink) = self.sink.lock().unwrap().clone() {
                        sink.set_main_window_hidden_for_capture(true);
                    }
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            if let Some(sink) = self.sink.lock().unwrap().clone() {
                                sink.set_main_window_hidden_for_capture(false);
                            }
                            return Err(AppError::Cancelled);
                        }
                        _ = tokio::time::sleep(Duration::from_millis(140)) => {}
                    }
                }

                let obs_res = self
                    .perception
                    .observe(
                        settings.capture.clone(),
                        settings.observation.clone(),
                        endpoint.capabilities.image_max_dimension,
                        previous_hash.clone(),
                        settings.observation.allow_ocr,
                    )
                    .await;

                if auto_hide {
                    if let Some(sink) = self.sink.lock().unwrap().clone() {
                        sink.set_main_window_hidden_for_capture(false);
                    }
                }
                let obs = obs_res?;

                if let Some(sink) = self.sink.lock().unwrap().clone() {
                    sink.emit_observation(&obs);
                }

                if !obs.sensitive_regions.is_empty() {
                    let count = obs.sensitive_regions.len() as u32;
                    self.update_state(|s| {
                        s.metrics.sensitive_regions_blurred += count;
                        s.metrics.elapsed_ms = task_started.elapsed().as_millis() as u64;
                    });
                }

                // Privacy guard: sensitive/blocked window detected
                if let Some(blocked) = &obs.blocked_window_detected {
                    self.record_event(
                        &session_id,
                        "warning",
                        "Sensitive window shielded",
                        blocked,
                        Some(RiskLevel::High),
                        save_history,
                    );
                    let approval_id = uuid::Uuid::new_v4().to_string();
                    let rx = self.approval_gate.create_request(&approval_id);
                    let payload = ApprovalRequestPayload {
                        id: approval_id.clone(),
                        session_id: session_id.clone(),
                        action_label: "Allow temporary observation of sensitive window".into(),
                        action_detail: blocked.clone(),
                        risk_level: RiskLevel::High,
                        reasons: vec![
                            "This window matches your Privacy/Observation blocklist.".into(),
                            "Screen capture and UI inspection were withheld until you confirm."
                                .into(),
                        ],
                        target_x: None,
                        target_y: None,
                        window_title: obs.active_window.as_ref().map(|w| w.title.clone()),
                        can_trust_window_for_session: false,
                    };
                    self.update_state(|s| {
                        s.status = AgentStatus::AwaitingApproval;
                        s.pending_approval = Some(payload);
                    });

                    let decision = self
                        .approval_gate
                        .wait_for_decision(&approval_id, rx, &cancel)
                        .await?;
                    match decision {
                        ApprovalDecision::Deny { reason } => {
                            let msg = reason.unwrap_or_else(|| {
                                "User declined observation of sensitive window.".into()
                            });
                            return Err(AppError::DeniedByUser(msg));
                        }
                        ApprovalDecision::Approve
                        | ApprovalDecision::ApproveAndPause
                        | ApprovalDecision::ApproveForSession => {
                            if matches!(decision, ApprovalDecision::ApproveAndPause) {
                                pause.pause();
                            }
                            action_history.push(format!(
                                "Step {}: User approved continuing while '{}' is active.",
                                step, blocked
                            ));
                        }
                    }
                }

                if let Some(shot) = &obs.screenshot {
                    if !obs.changed_since_previous && step > 1 {
                        unchanged_streak += 1;
                    } else {
                        unchanged_streak = 0;
                    }
                    previous_hash = Some(shot.perceptual_hash.clone());
                }

                // Update overlay with detected UI elements
                if let Some(sink) = self.sink.lock().unwrap().clone() {
                    let origin = obs
                        .screenshot
                        .as_ref()
                        .map(|s| (s.origin_x, s.origin_y))
                        .unwrap_or((0, 0));
                    let queued_count = self.task_queue.lock().unwrap().len();
                    sink.emit_overlay(
                        &settings,
                        Some(&obs),
                        OverlayUpdatePayload {
                            active: true,
                            status_text: format!(
                                "Step {}/{} • Analyzing desktop ({})",
                                step, max_steps, endpoint.model_id
                            ),
                            origin_x: origin.0,
                            origin_y: origin.1,
                            target_x: None,
                            target_y: None,
                            target_label: None,
                            show_elements: settings.appearance.highlight_ui_elements,
                            show_cursor_annotations: settings.appearance.show_cursor_annotations,
                            blur_sensitive_regions: settings.observation.blur_sensitive_in_overlay,
                            sensitive_regions: obs.sensitive_regions.clone(),
                            elements: build_overlay_elements(&obs.ui_elements, None),
                            ripple_nonce: self.ripple_counter.load(Ordering::Relaxed),
                            step_number: step,
                            max_steps,
                            dry_run: settings.agent.dry_run_mode,
                            queued_count,
                        },
                    );
                }

                // 2. Format observation and scan for prompt injection
                let (mut obs_text, coord_note) = format_observation_for_model(&obs, using_vision);

                // Video Streaming Model packaging: attach chronological motion-filtered keyframes
                let use_video_stream = using_vision
                    && settings.capture.video_stream_enabled
                    && endpoint.capabilities.supports_video_stream;
                let video_attachments = if use_video_stream {
                    if let Some(shot) = &obs.screenshot {
                        let ep_cap = endpoint
                            .capabilities
                            .max_video_frames_per_turn
                            .unwrap_or(8) as usize;
                        let max_f = settings
                            .capture
                            .video_stream_max_frames
                            .clamp(1, ep_cap.clamp(1, 8));
                        let mode = VideoStreamMode::parse_loose(&settings.capture.video_stream_mode);
                        let (imgs, legend) =
                            video_buffer.build_model_attachments(shot, max_f, mode);
                        video_buffer.push_if_changed(shot);
                        obs_text.push_str(&format!("\n{}\n", legend));
                        Some(imgs)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if unchanged_streak >= 3 {
                    let stuck_msg = format!(
                        "Desktop screen remained visually unchanged for {} consecutive steps; nudging model to adapt strategy.",
                        unchanged_streak
                    );
                    self.record_event(
                        &session_id,
                        "warning",
                        "Stuck-loop recovery hint",
                        &stuck_msg,
                        Some(RiskLevel::Low),
                        save_history,
                    );
                    obs_text.push_str(&format!(
                        "\nWARNING: Screen visual state has NOT changed for {} consecutive steps! Your previous approach did not take effect. Try focusing the target window explicitly, using a keyboard shortcut, clicking a verified UI Automation element_id, or asking the user for clarification.\n",
                        unchanged_streak
                    ));
                } else if unchanged_streak >= 1 {
                    obs_text.push_str(&format!(
                        "\nNOTE: Screen visual state appears unchanged for {} consecutive step(s). Consider verifying focus or trying an alternative approach.\n",
                        unchanged_streak
                    ));
                }

                let injection_warn = detect_prompt_injection(&obs_text);
                if let Some(warn) = &injection_warn {
                    self.logger.warn("safety", warn);
                    self.record_event(
                        &session_id,
                        "warning",
                        "Prompt injection guard triggered",
                        warn,
                        Some(RiskLevel::High),
                        save_history,
                    );
                }

                // Drain any live mid-run guidance messages queued by the user
                let queued_guidance: Vec<String> = {
                    let active = self.active_run.lock().unwrap();
                    active
                        .as_ref()
                        .map(|c| {
                            let mut q = c.guidance_queue.lock().unwrap();
                            std::mem::take(&mut *q)
                        })
                        .unwrap_or_default()
                };
                for g in queued_guidance {
                    action_history.push(format!("LIVE USER GUIDANCE (HIGH PRIORITY): {}", g));
                }

                let history_text = action_history.join("\n");
                let custom_instr = if settings.agent.custom_instructions.trim().is_empty() {
                    None
                } else {
                    Some(settings.agent.custom_instructions.as_str())
                };
                let memory_notes: Vec<String> = self
                    .db
                    .list_memories()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|m| m.enabled && !m.content.trim().is_empty())
                    .map(|m| format!("[{}] {}", m.category, m.content.trim()))
                    .collect();
                let user_prompt = build_observation_user_prompt(
                    &instruction,
                    step,
                    &history_text,
                    &obs_text,
                    &coord_note,
                    injection_warn.as_deref(),
                    custom_instr,
                    &memory_notes,
                );

                // 3. Call AI Model with streaming deltas
                self.update_state(|s| {
                    s.status = AgentStatus::Thinking;
                    s.current_action = Some(format!("Consulting {}", endpoint.display_name));
                });

                if let Some(sink) = self.sink.lock().unwrap().clone() {
                    sink.emit_stream(&StreamDeltaPayload {
                        session_id: session_id.clone(),
                        step_number: step,
                        delta: String::new(),
                        reset: true,
                    });
                }

                let user_msg = if let Some(stream_imgs) = video_attachments {
                    AiMessage::user_with_images(user_prompt, stream_imgs)
                } else if using_vision {
                    if let Some(shot) = &obs.screenshot {
                        AiMessage::user_with_image(
                            user_prompt,
                            AiImage {
                                mime_type: shot.mime_type.clone(),
                                base64_data: shot.base64_data.clone(),
                                detail: Some("auto".into()),
                            },
                        )
                    } else {
                        AiMessage::user(user_prompt)
                    }
                } else {
                    AiMessage::user(user_prompt)
                };

                let ai_req = AiRequest {
                    messages: vec![AiMessage::system(build_agent_system_prompt()), user_msg],
                    require_json: endpoint.capabilities.supports_structured_json,
                    stream: settings.agent.stream_responses && endpoint.capabilities.supports_streaming,
                    max_output_tokens: endpoint.capabilities.max_output_tokens,
                };

                let sink_for_delta = self.sink.lock().unwrap().clone();
                let sid_for_delta = session_id.clone();
                let delta_cb: Option<DeltaCallback> = sink_for_delta.map(|sink| {
                    Arc::new(move |chunk: String| {
                        sink.emit_stream(&StreamDeltaPayload {
                            session_id: sid_for_delta.clone(),
                            step_number: step,
                            delta: chunk,
                            reset: false,
                        });
                    }) as DeltaCallback
                });

                let model_call_started = Instant::now();
                let ai_resp = match self
                    .endpoints
                    .complete(Some(&endpoint.id), &ai_req, delta_cb.clone(), &cancel)
                    .await
                {
                    Ok(resp) => resp,
                    Err(primary_err) if !matches!(primary_err, AppError::Cancelled) => {
                        let fallback_id = settings
                            .agent
                            .fallback_endpoint_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|fid| !fid.is_empty() && *fid != endpoint.id);
                        if let Some(fb_id) = fallback_id {
                            if let Ok(fb_ep) = self.endpoints.get_endpoint(fb_id) {
                                let warn_msg = format!(
                                    "Primary endpoint '{}' failed ({}). Failing over to '{}'.",
                                    endpoint.display_name, primary_err, fb_ep.display_name
                                );
                                self.logger.warn("agent", &warn_msg);
                                self.record_event(
                                    &session_id,
                                    "warning",
                                    format!("Failover to {}", fb_ep.display_name),
                                    &warn_msg,
                                    Some(RiskLevel::Medium),
                                    save_history,
                                );
                                active_endpoint_id = fb_ep.id.clone();
                                endpoint = fb_ep;
                                session_record.endpoint_id = Some(endpoint.id.clone());
                                session_record.model_id = Some(endpoint.model_id.clone());
                                self.update_state(|s| {
                                    s.endpoint_id = Some(endpoint.id.clone());
                                    s.model_id = Some(endpoint.model_id.clone());
                                    s.current_action =
                                        Some(format!("Failing over to {}", endpoint.display_name));
                                });
                                let fb_req = AiRequest {
                                    messages: ai_req.messages.clone(),
                                    require_json: endpoint.capabilities.supports_structured_json,
                                    stream: settings.agent.stream_responses
                                        && endpoint.capabilities.supports_streaming,
                                    max_output_tokens: endpoint.capabilities.max_output_tokens,
                                };
                                self.endpoints
                                    .complete(Some(&endpoint.id), &fb_req, delta_cb, &cancel)
                                    .await?
                            } else {
                                return Err(primary_err);
                            }
                        } else {
                            return Err(primary_err);
                        }
                    }
                    Err(e) => return Err(e),
                };

                let call_latency_ms = model_call_started.elapsed().as_millis() as u64;
                if let Some(u) = &ai_resp.usage {
                    let pt = u.prompt_tokens.unwrap_or(0);
                    let ct = u.completion_tokens.unwrap_or(0);
                    let tt = u.total_tokens.unwrap_or(pt + ct);
                    let call_cost = estimate_token_cost_usd(
                        pt,
                        ct,
                        endpoint.input_cost_per_1m_usd,
                        endpoint.output_cost_per_1m_usd,
                    );
                    self.update_state(|s| {
                        s.metrics.prompt_tokens += pt;
                        s.metrics.completion_tokens += ct;
                        s.metrics.total_tokens += tt;
                        s.metrics.estimated_cost_usd += call_cost;
                        s.metrics.model_calls += 1;
                        s.metrics.last_model_latency_ms = call_latency_ms;
                        s.metrics.total_model_latency_ms += call_latency_ms;
                        s.metrics.elapsed_ms = task_started.elapsed().as_millis() as u64;
                    });
                } else {
                    self.update_state(|s| {
                        s.metrics.model_calls += 1;
                        s.metrics.last_model_latency_ms = call_latency_ms;
                        s.metrics.total_model_latency_ms += call_latency_ms;
                        s.metrics.elapsed_ms = task_started.elapsed().as_millis() as u64;
                    });
                }

                // Enforce optional per-task token budget guard before executing further actions
                if let Some(budget) = settings.agent.max_tokens_per_task.filter(|&b| b > 0) {
                    let used = self.current_state().metrics.total_tokens;
                    if used >= budget {
                        let msg = format!(
                            "Stopped cleanly: task reached configured token budget ({} / {} tokens).",
                            used, budget
                        );
                        self.record_event(
                            &session_id,
                            "warning",
                            "Token budget reached",
                            &msg,
                            None,
                            settings.privacy.save_task_history,
                        );
                        return Ok(msg);
                    }
                }

                // Enforce optional per-task USD spend budget guard
                if let Some(cost_cap) = settings
                    .agent
                    .max_cost_usd_per_task
                    .filter(|c| c.is_finite() && *c > 0.0)
                {
                    let spent = self.current_state().metrics.estimated_cost_usd;
                    if spent >= cost_cap {
                        let msg = format!(
                            "Stopped cleanly: task reached configured cost budget (${:.4} / ${:.4} USD).",
                            spent, cost_cap
                        );
                        self.record_event(
                            &session_id,
                            "warning",
                            "Cost budget reached",
                            &msg,
                            None,
                            settings.privacy.save_task_history,
                        );
                        return Ok(msg);
                    }
                }

                let plan: AgentPlanResponse = match parse_agent_plan(&ai_resp.text) {
                    Ok(p) => p,
                    Err(parse_err) => {
                        self.logger.warn(
                            "agent",
                            format!("Plan parse retry on step {}: {}", step, parse_err),
                        );
                        // Attempt one structured JSON repair pass
                        let repair_req = AiRequest {
                            messages: vec![
                                AiMessage::system(build_agent_system_prompt()),
                                AiMessage::user(format!(
                                    "Your previous response could not be parsed as the required JSON schema ({}). Convert your response into ONLY valid JSON matching the schema.\nPrevious response:\n{}",
                                    parse_err,
                                    ai_resp.text.chars().take(1200).collect::<String>()
                                )),
                            ],
                            require_json: endpoint.capabilities.supports_structured_json,
                            stream: false,
                            max_output_tokens: Some(1024),
                        };
                        let repaired = self
                            .endpoints
                            .complete(Some(&endpoint.id), &repair_req, None, &cancel)
                            .await?;
                        parse_agent_plan(&repaired.text)?
                    }
                };

                session_record.step_count = step;
                session_record.updated_at = Utc::now();
                if save_history {
                    let _ = self.db.upsert_session(&session_record);
                }

                let safe_reasoning = scrub_session_secrets(&plan.reasoning_summary, &session_secrets);
                let safe_plan_steps: Vec<String> = plan
                    .plan_steps
                    .iter()
                    .map(|st| scrub_session_secrets(st, &session_secrets))
                    .collect();

                self.update_state(|s| {
                    s.reasoning_summary = safe_reasoning.clone();
                    if !safe_plan_steps.is_empty() {
                        s.plan_steps = safe_plan_steps;
                    }
                });

                self.record_event(
                    &session_id,
                    "reasoning",
                    format!("Step {} plan", step),
                    &safe_reasoning,
                    Some(RiskLevel::ReadOnly),
                    save_history,
                );

                // Check completion or blocked status
                if plan.goal_status == GoalStatus::Completed && plan.actions.is_empty() {
                    if save_history {
                        let m = self.current_state().metrics;
                        let _ = self.db.append_task_checkpoint(&TaskCheckpointRecord {
                            id: uuid::Uuid::new_v4().to_string(),
                            session_id: session_id.clone(),
                            step_number: step,
                            active_window: obs.active_window.as_ref().map(|w| w.title.clone()),
                            reasoning_summary: safe_reasoning.clone(),
                            actions_count: 0,
                            total_tokens: m.total_tokens,
                            estimated_cost_usd: m.estimated_cost_usd,
                            created_at: Utc::now(),
                        });
                    }
                    let msg = plan
                        .user_message
                        .unwrap_or_else(|| plan.reasoning_summary.clone());
                    return Ok(msg);
                }

                if plan.goal_status == GoalStatus::Blocked {
                    let msg = plan
                        .user_message
                        .unwrap_or_else(|| plan.reasoning_summary.clone());
                    return Err(AppError::AiProvider {
                        status: None,
                        message: format!("Agent cannot proceed: {}", msg),
                    });
                }

                // Handle user clarification request
                if plan.goal_status == GoalStatus::NeedsUser
                    || plan
                        .actions
                        .iter()
                        .any(|a| matches!(a, ProposedAction::AskUser { .. }))
                {
                    let (question, options) = plan
                        .actions
                        .iter()
                        .find_map(|a| match a {
                            ProposedAction::AskUser {
                                question, options, ..
                            } => Some((question.clone(), options.clone())),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            (
                                plan.user_message
                                    .clone()
                                    .unwrap_or_else(|| plan.reasoning_summary.clone()),
                                Vec::new(),
                            )
                        });

                    let q_id = uuid::Uuid::new_v4().to_string();
                    let question_is_sensitive =
                        settings.observation.mask_sensitive_replies && is_sensitive_question(&question);
                    let suggested_vault_entries = if question_is_sensitive {
                        self.vault
                            .lock()
                            .unwrap()
                            .as_ref()
                            .map(|v| v.find_matching_entries(&question))
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    let (tx, rx) = oneshot::channel::<UserReplyInput>();
                    {
                        let mut active = self.active_run.lock().unwrap();
                        if let Some(ctrl) = active.as_mut() {
                            ctrl.pending_question_tx = Some(tx);
                        }
                    }

                    self.record_event(
                        &session_id,
                        "question",
                        "Clarification requested",
                        &question,
                        Some(RiskLevel::ReadOnly),
                        save_history,
                    );

                    self.update_state(|s| {
                        s.status = AgentStatus::AwaitingUserInput;
                        s.pending_question = Some(UserQuestionPayload {
                            id: q_id,
                            session_id: session_id.clone(),
                            question: question.clone(),
                            options,
                            is_sensitive: question_is_sensitive,
                            suggested_vault_entries,
                        });
                    });

                    let user_reply = tokio::select! {
                        _ = cancel.cancelled() => return Err(AppError::Cancelled),
                        ans = rx => ans.map_err(|_| AppError::Cancelled)?,
                    };

                    if cancel.is_cancelled() {
                        return Err(AppError::Cancelled);
                    }

                    let reply_sensitive = question_is_sensitive || user_reply.is_sensitive;
                    if reply_sensitive && !user_reply.text.trim().is_empty() {
                        session_secrets.push(user_reply.text.clone());
                    }

                    let display_reply = if reply_sensitive {
                        "[REDACTED SENSITIVE REPLY]".to_string()
                    } else {
                        user_reply.text.clone()
                    };

                    self.record_event(
                        &session_id,
                        "user_reply",
                        "User replied",
                        &display_reply,
                        Some(RiskLevel::ReadOnly),
                        save_history,
                    );
                    action_history.push(format!(
                        "Step {}: Asked user \"{}\" -> User replied: \"{}\"",
                        step, question, user_reply.text
                    ));
                    continue;
                }

                if plan.actions.is_empty() {
                    let msg = plan
                        .user_message
                        .unwrap_or_else(|| plan.reasoning_summary.clone());
                    return Ok(msg);
                }

                // 4. Validate, Approve, and Execute proposed actions (up to 4 per step)
                for proposed in plan.actions.iter().take(4) {
                    pause.wait_if_paused(&cancel).await?;
                    if cancel.is_cancelled() {
                        return Err(AppError::Cancelled);
                    }

                    let resolved = match resolve_proposed_action(proposed, &obs, using_vision) {
                        Ok(a) => a,
                        Err(e) => {
                            let err_str = e.to_string();
                            self.record_event(
                                &session_id,
                                "warning",
                                "Invalid proposed action skipped",
                                &err_str,
                                Some(RiskLevel::Medium),
                                save_history,
                            );
                            action_history.push(format!(
                                "Step {}: Proposed action rejected ({}).",
                                step, err_str
                            ));
                            continue;
                        }
                    };

                    let assessment = assess_action_full(
                        &resolved,
                        obs.active_window.as_ref(),
                        &settings.execution,
                        &settings.observation,
                    );

                    if !assessment.permitted {
                        let reason = assessment.reasons.join(" ");
                        self.record_event(
                            &session_id,
                            "error",
                            format!("Blocked: {}", resolved.label()),
                            &reason,
                            Some(RiskLevel::Blocked),
                            save_history,
                        );
                        action_history.push(format!(
                            "Step {}: Action '{}' blocked by permissions: {}",
                            step,
                            resolved.label(),
                            reason
                        ));
                        continue;
                    }

                    let safe_action_label = scrub_session_secrets(resolved.label(), &session_secrets);

                    // Show target preview on overlay BEFORE asking approval or executing
                    if let Some(sink) = self.sink.lock().unwrap().clone() {
                        let origin = obs
                            .screenshot
                            .as_ref()
                            .map(|s| (s.origin_x, s.origin_y))
                            .unwrap_or((0, 0));
                        let target_pt = resolved.target_point();
                        let target_el_id = match &resolved {
                            ResolvedAction::Click { target_element, .. }
                            | ResolvedAction::TypeText { target_element, .. } => {
                                target_element.as_ref().map(|e| e.id.as_str())
                            }
                            _ => None,
                        };
                        let nonce = self.ripple_counter.fetch_add(1, Ordering::Relaxed) + 1;
                        let queued_count = self.task_queue.lock().unwrap().len();
                        sink.emit_overlay(
                            &settings,
                            Some(&obs),
                            OverlayUpdatePayload {
                                active: true,
                                status_text: if assessment.requires_approval {
                                    format!("Awaiting approval: {}", safe_action_label)
                                } else {
                                    format!("Executing: {}", safe_action_label)
                                },
                                origin_x: origin.0,
                                origin_y: origin.1,
                                target_x: target_pt.map(|p| p.0),
                                target_y: target_pt.map(|p| p.1),
                                target_label: Some(safe_action_label.clone()),
                                show_elements: settings.appearance.highlight_ui_elements,
                                show_cursor_annotations: settings.appearance.show_cursor_annotations,
                                blur_sensitive_regions: settings.observation.blur_sensitive_in_overlay,
                                sensitive_regions: obs.sensitive_regions.clone(),
                                elements: build_overlay_elements(&obs.ui_elements, target_el_id),
                                ripple_nonce: nonce,
                                step_number: step,
                                max_steps,
                                dry_run: settings.agent.dry_run_mode,
                                queued_count,
                            },
                        );
                    }

                    let active_window_trust_key = obs.active_window.as_ref().map(|w| {
                        format!(
                            "{}|{}",
                            w.process_name.to_ascii_lowercase(),
                            w.title.to_ascii_lowercase()
                        )
                    });
                    let can_trust_window_for_session = assessment.requires_approval
                        && assessment.risk_level != RiskLevel::High
                        && !settings.execution.require_confirmation_for_all_actions
                        && active_window_trust_key.is_some();
                    let auto_trusted = can_trust_window_for_session
                        && active_window_trust_key
                            .as_ref()
                            .map(|k| trusted_windows_for_session.contains(k))
                            .unwrap_or(false);

                    if auto_trusted {
                        self.record_event(
                            &session_id,
                            "info",
                            format!("Auto-approved (trusted window): {}", safe_action_label),
                            "Allowed under session-scoped window trust (non-destructive action).",
                            Some(assessment.risk_level),
                            save_history,
                        );
                    } else if assessment.requires_approval {
                        let approval_id = uuid::Uuid::new_v4().to_string();
                        let rx = self.approval_gate.create_request(&approval_id);
                        let target_pt = resolved.target_point();
                        let raw_detail_json =
                            serde_json::to_string(&resolved).unwrap_or_else(|_| safe_action_label.clone());
                        let detail_json = scrub_session_secrets(&raw_detail_json, &session_secrets);
                        let payload = ApprovalRequestPayload {
                            id: approval_id.clone(),
                            session_id: session_id.clone(),
                            action_label: safe_action_label.clone(),
                            action_detail: detail_json,
                            risk_level: assessment.risk_level,
                            reasons: assessment.reasons.clone(),
                            target_x: target_pt.map(|p| p.0),
                            target_y: target_pt.map(|p| p.1),
                            window_title: obs.active_window.as_ref().map(|w| w.title.clone()),
                            can_trust_window_for_session,
                        };

                        self.record_event(
                            &session_id,
                            "approval_requested",
                            format!("Confirmation required: {}", safe_action_label),
                            assessment.reasons.join(" "),
                            Some(assessment.risk_level),
                            save_history,
                        );

                        self.update_state(|s| {
                            s.status = AgentStatus::AwaitingApproval;
                            s.current_action = Some(format!("Waiting for approval: {}", safe_action_label));
                            s.pending_approval = Some(payload);
                            s.metrics.approvals_requested += 1;
                            s.metrics.elapsed_ms = task_started.elapsed().as_millis() as u64;
                        });

                        let decision = self
                            .approval_gate
                            .wait_for_decision(&approval_id, rx, &cancel)
                            .await?;

                        match decision {
                            ApprovalDecision::Deny { reason } => {
                                let msg = reason.unwrap_or_else(|| "Denied by user".into());
                                self.record_event(
                                    &session_id,
                                    "approval_denied",
                                    format!("Denied: {}", resolved.label()),
                                    &msg,
                                    Some(RiskLevel::High),
                                    save_history,
                                );
                                action_history.push(format!(
                                    "Step {}: User DENIED action '{}' ({}). Do not retry without changing approach.",
                                    step,
                                    resolved.label(),
                                    msg
                                ));
                                continue;
                            }
                            ApprovalDecision::Approve => {
                                self.record_event(
                                    &session_id,
                                    "approval_granted",
                                    format!("Approved: {}", resolved.label()),
                                    "Approved by user",
                                    Some(assessment.risk_level),
                                    save_history,
                                );
                            }
                            ApprovalDecision::ApproveForSession => {
                                if can_trust_window_for_session {
                                    if let Some(k) = active_window_trust_key.clone() {
                                        trusted_windows_for_session.insert(k);
                                    }
                                    self.record_event(
                                        &session_id,
                                        "approval_granted",
                                        format!("Approved & trusted window: {}", resolved.label()),
                                        "Trusted non-destructive actions in this window for the current session only (High-risk actions still require confirmation).",
                                        Some(assessment.risk_level),
                                        save_history,
                                    );
                                } else {
                                    self.record_event(
                                        &session_id,
                                        "approval_granted",
                                        format!("Approved: {}", resolved.label()),
                                        "Approved single action (High-risk actions cannot be auto-trusted).",
                                        Some(assessment.risk_level),
                                        save_history,
                                    );
                                }
                            }
                            ApprovalDecision::ApproveAndPause => {
                                self.record_event(
                                    &session_id,
                                    "approval_granted",
                                    format!("Approved (then pause): {}", resolved.label()),
                                    "Approved by user with pause after action",
                                    Some(assessment.risk_level),
                                    save_history,
                                );
                                pause.pause();
                            }
                        }
                    }

                    // 5. Execute permitted & approved action (or simulate safely in Dry-Run Mode)
                    if settings.agent.corner_failsafe_enabled
                        && self.interaction.is_failsafe_triggered()
                    {
                        self.record_event(
                            &session_id,
                            "warning",
                            "Corner failsafe triggered",
                            "Mouse cursor reached top-left emergency failsafe corner before action execution.",
                            Some(RiskLevel::High),
                            save_history,
                        );
                        self.logger.warn("safety", "Corner failsafe halted action execution");
                        return Err(AppError::Cancelled);
                    }
                    let dry_run = settings.agent.dry_run_mode;
                    self.update_state(|s| {
                        s.status = AgentStatus::Executing;
                        s.current_action = Some(if dry_run {
                            format!("[DRY RUN] {}", safe_action_label)
                        } else {
                            safe_action_label.clone()
                        });
                    });

                    let report = if dry_run {
                        ActionExecutionReport {
                            method: "dry_run_simulation".into(),
                            detail: format!("[DRY RUN] Simulated without OS input: {}", safe_action_label),
                            target_point: resolved.target_point(),
                        }
                    } else {
                        match &resolved {
                            ResolvedAction::ListDirectory { path, .. } => {
                                let target = path.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_list_directory(&target, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(listing)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: listing,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("Directory inspection failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::ReadTextFile {
                                path, max_bytes, ..
                            } => {
                                let target = path.clone();
                                let cap = *max_bytes;
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_read_text_file(&target, cap, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(content)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: content,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("File read failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::SearchInFiles {
                                path,
                                query,
                                max_results,
                                ..
                            } => {
                                let target = path.clone();
                                let q = query.clone();
                                let cap = *max_results;
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_search_in_files(&target, &q, cap, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(hits)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: hits,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("File search failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::WriteTextFile {
                                path,
                                content,
                                overwrite,
                                ..
                            } => {
                                let target = path.clone();
                                let body = content.clone();
                                let ov = *overwrite;
                                let roots = settings.observation.allowed_fs_roots.clone();
                                let bdir = self.resolved_backup_dir();
                                let sid_bak = session_id.clone();
                                let db_bak = self.db.clone();
                                match tokio::task::spawn_blocking(move || {
                                    let p = std::path::Path::new(&target);
                                    if ov && p.is_file() {
                                        if let Ok(rec) = create_file_backup_snapshot(
                                            p,
                                            &bdir,
                                            "write_text_file",
                                            Some(&sid_bak),
                                        ) {
                                            let _ = db_bak.record_file_backup(&rec);
                                        }
                                    }
                                    safe_write_text_file(&target, &body, ov, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => ActionExecutionReport {
                                        method: "fs_write".into(),
                                        detail: msg,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_write_denied".into(),
                                        detail: format!("File write failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::AppendTextFile { path, content, .. } => {
                                let target = path.clone();
                                let body = content.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                let bdir = self.resolved_backup_dir();
                                let sid_bak = session_id.clone();
                                let db_bak = self.db.clone();
                                match tokio::task::spawn_blocking(move || {
                                    let p = std::path::Path::new(&target);
                                    if p.is_file() {
                                        if let Ok(rec) = create_file_backup_snapshot(
                                            p,
                                            &bdir,
                                            "append_text_file",
                                            Some(&sid_bak),
                                        ) {
                                            let _ = db_bak.record_file_backup(&rec);
                                        }
                                    }
                                    safe_append_text_file(&target, &body, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => ActionExecutionReport {
                                        method: "fs_write".into(),
                                        detail: msg,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_write_denied".into(),
                                        detail: format!("File append failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::CreateDirectory { path, .. } => {
                                let target = path.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_create_directory(&target, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => ActionExecutionReport {
                                        method: "fs_write".into(),
                                        detail: msg,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_write_denied".into(),
                                        detail: format!("Directory creation failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::FindFiles {
                                path,
                                pattern,
                                extension,
                                max_results,
                                ..
                            } => {
                                let target = path.clone();
                                let pat = pattern.clone();
                                let ext = extension.clone();
                                let cap = *max_results;
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_find_files(
                                        &target,
                                        pat.as_deref(),
                                        ext.as_deref(),
                                        cap,
                                        &roots,
                                    )
                                })
                                .await
                                {
                                    Ok(Ok(listing)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: listing,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("File discovery failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::MoveOrRenamePath {
                                from_path,
                                to_path,
                                overwrite,
                                ..
                            } => {
                                let f = from_path.clone();
                                let t = to_path.clone();
                                let ov = *overwrite;
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_move_or_rename_path(&f, &t, ov, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => ActionExecutionReport {
                                        method: "fs_write".into(),
                                        detail: msg,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_write_denied".into(),
                                        detail: format!("Move/rename failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::FileInfo { path, .. } => {
                                let target = path.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_file_info(&target, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(info)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: info,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("File metadata check failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::FileChecksum { path, .. } => {
                                let target = path.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_file_checksum(&target, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(digest)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: digest,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("File checksum failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::FileDiff { path_a, path_b, .. } => {
                                let a = path_a.clone();
                                let b = path_b.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                match tokio::task::spawn_blocking(move || {
                                    safe_file_diff(&a, &b, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(diff)) => ActionExecutionReport {
                                        method: "fs_read_only".into(),
                                        detail: diff,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_read_only_denied".into(),
                                        detail: format!("File diff failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::CopyFile {
                                from_path,
                                to_path,
                                overwrite,
                                ..
                            } => {
                                let f = from_path.clone();
                                let t = to_path.clone();
                                let ov = *overwrite;
                                let roots = settings.observation.allowed_fs_roots.clone();
                                let bdir = self.resolved_backup_dir();
                                let sid_bak = session_id.clone();
                                let db_bak = self.db.clone();
                                match tokio::task::spawn_blocking(move || {
                                    let p = std::path::Path::new(&t);
                                    if ov && p.is_file() {
                                        if let Ok(rec) = create_file_backup_snapshot(
                                            p,
                                            &bdir,
                                            "copy_file",
                                            Some(&sid_bak),
                                        ) {
                                            let _ = db_bak.record_file_backup(&rec);
                                        }
                                    }
                                    safe_copy_file(&f, &t, ov, &roots)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => ActionExecutionReport {
                                        method: "fs_write".into(),
                                        detail: msg,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_write_denied".into(),
                                        detail: format!("File copy failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::ArchiveDeleteFile { path, .. } => {
                                let target = path.clone();
                                let roots = settings.observation.allowed_fs_roots.clone();
                                let bdir = self.resolved_backup_dir();
                                let sid_bak = session_id.clone();
                                let db_bak = self.db.clone();
                                match tokio::task::spawn_blocking(move || {
                                    let res = safe_archive_delete_file(
                                        &target,
                                        &roots,
                                        &bdir,
                                        Some(&sid_bak),
                                    )?;
                                    let _ = db_bak.record_file_backup(&res.1);
                                    Ok::<String, AppError>(res.0)
                                })
                                .await
                                {
                                    Ok(Ok(msg)) => ActionExecutionReport {
                                        method: "fs_write".into(),
                                        detail: msg,
                                        target_point: None,
                                    },
                                    Ok(Err(e)) => ActionExecutionReport {
                                        method: "fs_write_denied".into(),
                                        detail: format!("Archive-delete failed: {}", e),
                                        target_point: None,
                                    },
                                    Err(e) => return Err(AppError::Perception(e.to_string())),
                                }
                            }
                            ResolvedAction::WaitForChange {
                                timeout_ms,
                                poll_interval_ms,
                                ..
                            } => {
                                let wait_start = Instant::now();
                                let base_hash = previous_hash.clone();
                                let mut detected_change = false;
                                let mut polls = 0u32;
                                while wait_start.elapsed().as_millis() < (*timeout_ms as u128) {
                                    tokio::select! {
                                        _ = cancel.cancelled() => return Err(AppError::Cancelled),
                                        _ = tokio::time::sleep(Duration::from_millis(*poll_interval_ms)) => {}
                                    }
                                    if settings.agent.corner_failsafe_enabled
                                        && self.interaction.is_failsafe_triggered()
                                    {
                                        return Err(AppError::Cancelled);
                                    }
                                    polls += 1;
                                    if let Ok(poll_obs) = self
                                        .perception
                                        .observe(
                                            settings.capture.clone(),
                                            settings.observation.clone(),
                                            endpoint.capabilities.image_max_dimension,
                                            base_hash.clone(),
                                            false,
                                        )
                                        .await
                                    {
                                        if poll_obs.changed_since_previous {
                                            detected_change = true;
                                            if let Some(shot) = &poll_obs.screenshot {
                                                previous_hash = Some(shot.perceptual_hash.clone());
                                            }
                                            break;
                                        }
                                    }
                                }
                                let elapsed = wait_start.elapsed().as_millis() as u64;
                                ActionExecutionReport {
                                    method: "wait_for_change".into(),
                                    detail: if detected_change {
                                        format!(
                                            "Screen updated after {}ms ({} poll(s))",
                                            elapsed, polls
                                        )
                                    } else {
                                        format!(
                                            "No visual change detected after {}ms timeout ({} poll(s))",
                                            elapsed, polls
                                        )
                                    },
                                    target_point: None,
                                }
                            }
                            _ => {
                                self.interaction
                                    .execute(
                                        &resolved,
                                        settings.agent.smooth_cursor_movement,
                                        settings.agent.prefer_uia_over_coordinates,
                                        &cancel,
                                    )
                                    .await?
                            }
                        }
                    };

                    let is_uia = report.method.starts_with("uia_");
                    self.update_state(|s| {
                        s.metrics.actions_executed += 1;
                        if is_uia {
                            s.metrics.uia_actions += 1;
                        } else {
                            s.metrics.coordinate_actions += 1;
                        }
                        s.metrics.elapsed_ms = task_started.elapsed().as_millis() as u64;
                    });

                    let safe_detail = scrub_session_secrets(&report.detail, &session_secrets);
                    self.record_event(
                        &session_id,
                        "action",
                        safe_action_label.clone(),
                        format!("{} ({})", safe_detail, report.method),
                        Some(assessment.risk_level),
                        save_history,
                    );

                    action_history.push(format!(
                        "Step {}: Executed '{}' -> {}",
                        step,
                        safe_action_label,
                        safe_detail
                    ));
                }

                if save_history {
                    let m = self.current_state().metrics;
                    let _ = self.db.append_task_checkpoint(&TaskCheckpointRecord {
                        id: uuid::Uuid::new_v4().to_string(),
                        session_id: session_id.clone(),
                        step_number: step,
                        active_window: obs.active_window.as_ref().map(|w| w.title.clone()),
                        reasoning_summary: safe_reasoning.clone(),
                        actions_count: plan.actions.len() as u32,
                        total_tokens: m.total_tokens,
                        estimated_cost_usd: m.estimated_cost_usd,
                        created_at: Utc::now(),
                    });
                }

                if plan.goal_status == GoalStatus::Completed {
                    let msg = plan
                        .user_message
                        .unwrap_or_else(|| plan.reasoning_summary.clone());
                    return Ok(msg);
                }

                // 6. Settle delay before next observation
                let settle_ms = settings.agent.action_settle_delay_ms.min(5000);
                if settle_ms > 0 {
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(AppError::Cancelled),
                        _ = tokio::time::sleep(Duration::from_millis(settle_ms)) => {}
                    }
                }

                // 7. Step-by-Step auto-pause check (either global Step-by-Step mode or one-shot Step Once)
                let step_once_hit = {
                    let active = self.active_run.lock().unwrap();
                    active
                        .as_ref()
                        .map(|c| c.step_once_armed.swap(false, Ordering::SeqCst))
                        .unwrap_or(false)
                };
                if step < max_steps && (settings.agent.step_by_step_mode || step_once_hit) {
                    pause.pause();
                    self.record_event(
                        &session_id,
                        "info",
                        format!("Paused after Step {}", step),
                        "Step-by-step pause active — click Step Once to advance 1 step or Resume to continue.",
                        Some(RiskLevel::ReadOnly),
                        save_history,
                    );
                    self.update_state(|s| {
                        s.paused = true;
                        s.status = AgentStatus::Paused;
                        s.current_action =
                            Some("Paused after step — click Step Once or Resume".into());
                    });
                }
            }

            Ok(format!(
                "Reached maximum step limit ({}) for this task. Review the activity log or send a follow-up instruction to continue.",
                max_steps
            ))
        }
        .await;

        // Clean up overlay and active run slot
        if let Some(sink) = self.sink.lock().unwrap().clone() {
            sink.hide_overlay();
        }
        {
            let mut active = self.active_run.lock().unwrap();
            *active = None;
        }

        let finished_cleanly = loop_result.is_ok();
        match loop_result {
            Ok(summary) => {
                session_record.status = "completed".into();
                session_record.summary = Some(summary.clone());
                session_record.updated_at = Utc::now();
                if save_history {
                    let _ = self.db.upsert_session(&session_record);
                }
                self.record_event(
                    &session_id,
                    "completed",
                    "Task completed",
                    &summary,
                    Some(RiskLevel::ReadOnly),
                    save_history,
                );
                let remaining_q = self.queued_tasks_snapshot();
                self.update_state(|s| {
                    s.status = AgentStatus::Completed;
                    s.current_action = None;
                    s.final_message = Some(summary);
                    s.pending_approval = None;
                    s.pending_question = None;
                    s.paused = false;
                    s.metrics.elapsed_ms = task_started.elapsed().as_millis() as u64;
                    s.queued_tasks = remaining_q;
                });
            }
            Err(AppError::Cancelled) => {
                session_record.status = "cancelled".into();
                session_record.summary = Some("Cancelled by user".into());
                session_record.updated_at = Utc::now();
                if save_history {
                    let _ = self.db.upsert_session(&session_record);
                }
                self.record_event(
                    &session_id,
                    "cancelled",
                    "Task cancelled",
                    "Execution stopped immediately by user.",
                    Some(RiskLevel::ReadOnly),
                    save_history,
                );
                self.update_state(|s| {
                    s.status = AgentStatus::Cancelled;
                    s.current_action = None;
                    s.pending_approval = None;
                    s.pending_question = None;
                    s.paused = false;
                });
            }
            Err(err) => {
                let err_msg = err.to_string();
                session_record.status = "error".into();
                session_record.summary = Some(err_msg.clone());
                session_record.updated_at = Utc::now();
                if save_history {
                    let _ = self.db.upsert_session(&session_record);
                }
                self.record_event(
                    &session_id,
                    "error",
                    "Task stopped with error",
                    &err_msg,
                    Some(RiskLevel::High),
                    save_history,
                );
                self.update_state(|s| {
                    s.status = AgentStatus::Error;
                    s.current_action = None;
                    s.error_message = Some(err_msg);
                    s.pending_approval = None;
                    s.pending_question = None;
                    s.paused = false;
                });
            }
        }

        // Enforce configured history retention cap automatically
        if save_history {
            let max_keep = self
                .db
                .load_settings()
                .map(|s| s.privacy.max_history_sessions)
                .unwrap_or(100);
            let _ = self.db.prune_sessions(max_keep);
        }

        let final_snapshot = self.current_state();

        // Auto-advance sequential Task Queue ONLY when the current task completed cleanly
        if finished_cleanly {
            let next_queued = {
                let mut q = self.task_queue.lock().unwrap();
                q.pop_front()
            };
            if let Some(next_item) = next_queued {
                let remaining = self.queued_tasks_snapshot();
                self.update_state(|s| {
                    s.queued_tasks = remaining;
                });
                self.logger.info(
                    "queue",
                    format!(
                        "Auto-starting next queued task: '{}'",
                        next_item.instruction.chars().take(80).collect::<String>()
                    ),
                );
                let _ = self.start_task_with_options(
                    next_item.instruction,
                    next_item.endpoint_id,
                    next_item.continue_context,
                );
            }
        }

        Ok(final_snapshot)
    }
}
