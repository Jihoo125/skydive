use crate::agent::{AgentStateSnapshot, TaskOrchestrator};
use crate::ai::{discover_local_models as scan_local_servers, EndpointManager};
use crate::cli::{
    get_cli_path_status as resolve_cli_path_status, install_cli_to_path, probe_platform_tools,
    uninstall_cli_from_path, CliPathStatus, PlatformToolStatus,
};
use crate::error::{AppError, AppResult};
use crate::local_llm::{
    LocalLlmInstallRequest, LocalLlmManager, LocalLlmStatusSnapshot, LocalLlmUninstallRequest,
    LocalLlmUninstallResult,
};
use crate::logging::DiagnosticLogger;
use crate::models::{
    AppSettings, DiagnosticLogEntry, DiscoveredLocalModel, EndpointConfig, EndpointExportBundle,
    EndpointTestResult, EndpointUpsertRequest, LocalLlmSettings, MemoryItemRecord, TaskEventRecord,
    TaskSessionRecord, VaultEntryMetadata, VaultUpsertRequest, WorkflowRecord,
};
use crate::perception::capture::{list_monitors, MonitorInfo};
use crate::perception::ocr::available_ocr_languages;
use crate::perception::windows_info::{list_visible_windows, WindowInfo};
use crate::perception::{observe_desktop, DesktopObservation};
use crate::safety::ApprovalDecision;
use crate::storage::Database;
use crate::vault::CredentialVault;
use crate::voice::{SpeechSynthesisResult, TranscriptionResult, VoiceService};
use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio_util::sync::CancellationToken;

/// Shared application state injected into every Tauri command handler.
pub struct AppState {
    pub db: Database,
    pub endpoints: EndpointManager,
    pub orchestrator: TaskOrchestrator,
    pub vault: CredentialVault,
    pub voice: VoiceService,
    pub local_llm: LocalLlmManager,
    pub logger: DiagnosticLogger,
}

#[derive(Debug, Serialize)]
pub struct SystemDiagnostics {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub monitor_count: usize,
    pub ocr_languages: Vec<String>,
    pub log_file_path: Option<String>,
    pub endpoint_count: usize,
    pub cli_path: Option<CliPathStatus>,
    pub platform_tools: Vec<PlatformToolStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes: String,
}

/// Parses a `vX.Y.Z` or `X.Y.Z` version string into `(major, minor, patch)` for semver comparison.
pub fn parse_semver_tuple(v: &str) -> (u64, u64, u64) {
    let cleaned = v.trim().trim_start_matches('v').trim_start_matches('V');
    let main_part = cleaned.split('-').next().unwrap_or(cleaned);
    let mut nums = main_part.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    (
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
    )
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    parse_semver_tuple(latest) > parse_semver_tuple(current)
}

// ---- Settings ----

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> AppResult<AppSettings> {
    let mut settings = state.db.load_settings()?;
    settings.voice.has_voice_api_key = state.voice.has_voice_api_key();
    Ok(settings)
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    mut settings: AppSettings,
) -> AppResult<AppSettings> {
    let prev = state.db.load_settings().unwrap_or_default();
    state.db.save_settings(&settings)?;
    settings.voice.has_voice_api_key = state.voice.has_voice_api_key();

    // Re-register global shortcuts whenever any configured shortcut changes
    if prev.shortcuts != settings.shortcuts {
        let _ = register_global_shortcuts(&app, &settings);
    }

    // Apply history retention limit immediately if reduced
    if settings.privacy.max_history_sessions < prev.privacy.max_history_sessions {
        let _ = state.db.prune_sessions(settings.privacy.max_history_sessions);
    }

    state.logger.info("settings", "Application settings updated");
    Ok(settings)
}

#[tauri::command]
pub fn export_settings_json(state: State<'_, AppState>) -> AppResult<String> {
    let mut settings = state.db.load_settings()?;
    settings.voice.has_voice_api_key = false;
    let payload = serde_json::json!({
        "schema_version": 1,
        "app_version": env!("CARGO_PKG_VERSION"),
        "exported_at": Utc::now().to_rfc3339(),
        "note": "API keys and Credential Vault secrets are never stored in settings and are excluded from backups.",
        "settings": settings
    });
    Ok(serde_json::to_string_pretty(&payload)?)
}

#[tauri::command]
pub fn import_settings_json(
    app: AppHandle,
    state: State<'_, AppState>,
    bundle_json: String,
) -> AppResult<AppSettings> {
    let val: serde_json::Value = serde_json::from_str(&bundle_json)
        .map_err(|e| AppError::InvalidInput(format!("Invalid settings backup JSON: {}", e)))?;
    let settings_val = val.get("settings").cloned().unwrap_or(val);
    let mut settings: AppSettings = serde_json::from_value(settings_val)
        .map_err(|e| AppError::InvalidInput(format!("Invalid settings structure: {}", e)))?;
    state.db.save_settings(&settings)?;
    let _ = register_global_shortcuts(&app, &settings);
    let _ = state.db.prune_sessions(settings.privacy.max_history_sessions);
    settings.voice.has_voice_api_key = state.voice.has_voice_api_key();
    state
        .logger
        .info("settings", "Imported settings from JSON backup");
    Ok(settings)
}

#[tauri::command]
pub fn set_voice_api_key(state: State<'_, AppState>, api_key: String) -> AppResult<bool> {
    state.voice.set_voice_api_key(&api_key)?;
    state.logger.info("voice", "Updated voice API credential");
    Ok(state.voice.has_voice_api_key())
}

// ---- Endpoints ----

#[tauri::command]
pub fn list_endpoints(state: State<'_, AppState>) -> AppResult<Vec<EndpointConfig>> {
    state.endpoints.list_endpoints()
}

#[tauri::command]
pub fn upsert_endpoint(
    state: State<'_, AppState>,
    request: EndpointUpsertRequest,
) -> AppResult<EndpointConfig> {
    state.endpoints.upsert_endpoint(request)
}

#[tauri::command]
pub fn duplicate_endpoint(
    state: State<'_, AppState>,
    endpoint_id: String,
) -> AppResult<EndpointConfig> {
    state.endpoints.duplicate_endpoint(&endpoint_id)
}

#[tauri::command]
pub fn delete_endpoint(state: State<'_, AppState>, endpoint_id: String) -> AppResult<()> {
    state.endpoints.delete_endpoint(&endpoint_id)
}

#[tauri::command]
pub fn set_default_endpoint(
    state: State<'_, AppState>,
    endpoint_id: String,
) -> AppResult<EndpointConfig> {
    state.endpoints.set_default_endpoint(&endpoint_id)
}

#[tauri::command]
pub fn export_endpoints(state: State<'_, AppState>) -> AppResult<EndpointExportBundle> {
    state.endpoints.export_endpoints()
}

#[tauri::command]
pub fn import_endpoints(
    state: State<'_, AppState>,
    bundle_json: String,
) -> AppResult<Vec<EndpointConfig>> {
    state.endpoints.import_endpoints(&bundle_json)
}

#[tauri::command]
pub async fn test_endpoint_connection(
    state: State<'_, AppState>,
    endpoint_id: String,
) -> AppResult<EndpointTestResult> {
    let cancel = CancellationToken::new();
    state
        .endpoints
        .test_connection(&endpoint_id, &cancel)
        .await
}

#[tauri::command]
pub async fn test_endpoint_vision(
    state: State<'_, AppState>,
    endpoint_id: String,
) -> AppResult<EndpointTestResult> {
    let cancel = CancellationToken::new();
    state.endpoints.test_vision(&endpoint_id, &cancel).await
}

#[tauri::command]
pub async fn fetch_endpoint_models(
    state: State<'_, AppState>,
    endpoint_id: String,
) -> AppResult<Vec<String>> {
    let cancel = CancellationToken::new();
    state
        .endpoints
        .fetch_remote_models(&endpoint_id, &cancel)
        .await
}

#[tauri::command]
pub async fn discover_local_models() -> Vec<DiscoveredLocalModel> {
    scan_local_servers().await
}

// ---- Saved Workflows ----

#[tauri::command]
pub fn list_workflows(state: State<'_, AppState>) -> AppResult<Vec<WorkflowRecord>> {
    state.db.list_workflows()
}

#[tauri::command]
pub fn upsert_workflow(
    state: State<'_, AppState>,
    mut workflow: WorkflowRecord,
) -> AppResult<WorkflowRecord> {
    if workflow.name.trim().is_empty() || workflow.instruction.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Workflow name and instruction are required".into(),
        ));
    }
    let now = Utc::now();
    if workflow.id.trim().is_empty() {
        workflow.id = uuid::Uuid::new_v4().to_string();
        workflow.created_at = now;
    }
    workflow.updated_at = now;
    state.db.upsert_workflow(&workflow)?;
    state.logger.info(
        "workflows",
        format!("Saved workflow '{}'", workflow.name),
    );
    Ok(workflow)
}

#[tauri::command]
pub fn delete_workflow(state: State<'_, AppState>, workflow_id: String) -> AppResult<()> {
    state.db.delete_workflow(&workflow_id)?;
    state.logger.info("workflows", format!("Deleted workflow {}", workflow_id));
    Ok(())
}

#[tauri::command]
pub fn export_workflows_json(state: State<'_, AppState>) -> AppResult<String> {
    let workflows = state.db.list_workflows()?;
    let payload = serde_json::json!({
        "schema_version": 1,
        "exported_at": Utc::now().to_rfc3339(),
        "workflows": workflows
    });
    Ok(serde_json::to_string_pretty(&payload)?)
}

#[tauri::command]
pub fn import_workflows_json(
    state: State<'_, AppState>,
    bundle_json: String,
) -> AppResult<Vec<WorkflowRecord>> {
    let val: serde_json::Value = serde_json::from_str(&bundle_json)
        .map_err(|e| AppError::InvalidInput(format!("Invalid workflows JSON: {}", e)))?;
    let arr = val
        .get("workflows")
        .or(Some(&val))
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::InvalidInput("JSON must contain a 'workflows' array".into()))?;

    let existing_ids: std::collections::HashSet<String> = state
        .db
        .list_workflows()?
        .into_iter()
        .map(|w| w.id)
        .collect();

    let mut imported = Vec::new();
    let now = Utc::now();
    for item in arr {
        let mut wf: WorkflowRecord = serde_json::from_value(item.clone())
            .map_err(|e| AppError::InvalidInput(format!("Invalid workflow item: {}", e)))?;
        if wf.name.trim().is_empty() || wf.instruction.trim().is_empty() {
            continue;
        }
        if wf.id.trim().is_empty() || existing_ids.contains(&wf.id) {
            wf.id = uuid::Uuid::new_v4().to_string();
        }
        wf.updated_at = now;
        state.db.upsert_workflow(&wf)?;
        imported.push(wf);
    }
    state.logger.info(
        "workflows",
        format!("Imported {} workflow(s)", imported.len()),
    );
    Ok(imported)
}

#[tauri::command]
pub async fn run_workflow(
    state: State<'_, AppState>,
    workflow_id: String,
    endpoint_override: Option<String>,
) -> AppResult<String> {
    let wf = state
        .db
        .list_workflows()?
        .into_iter()
        .find(|w| w.id == workflow_id)
        .ok_or_else(|| AppError::InvalidInput(format!("Workflow '{}' not found", workflow_id)))?;
    let _ = state.db.increment_workflow_run(&wf.id);
    let ep = endpoint_override.or(wf.endpoint_id);
    state.orchestrator.start_task(wf.instruction, ep)
}

// ---- Encrypted Credential Vault ----

#[tauri::command]
pub fn list_vault_entries(state: State<'_, AppState>) -> AppResult<Vec<VaultEntryMetadata>> {
    state.vault.list_entries()
}

#[tauri::command]
pub fn upsert_vault_entry(
    state: State<'_, AppState>,
    request: VaultUpsertRequest,
) -> AppResult<VaultEntryMetadata> {
    state.vault.upsert_entry(request)
}

#[tauri::command]
pub fn delete_vault_entry(state: State<'_, AppState>, entry_id: String) -> AppResult<()> {
    state.vault.delete_entry(&entry_id)
}

#[tauri::command]
pub fn reply_with_vault_secret(state: State<'_, AppState>, entry_id: String) -> AppResult<()> {
    let secret = state.vault.resolve_secret(&entry_id)?;
    state.orchestrator.submit_user_reply(secret, true)
}

// ---- Window Mode (Full Workspace vs Floating Mini Command HUD) ----

#[tauri::command]
pub fn set_mini_mode(app: AppHandle, enabled: bool, expanded_height: Option<f64>) -> AppResult<()> {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_clone.get_webview_window("main") {
            if enabled {
                let h = expanded_height.unwrap_or(178.0).clamp(150.0, 340.0);
                let _ = win.set_min_size(Some(LogicalSize::new(560.0, 130.0)));
                let _ = win.set_size(LogicalSize::new(720.0, h));
                let _ = win.set_always_on_top(true);
            } else {
                let _ = win.set_always_on_top(false);
                let _ = win.set_min_size(Some(LogicalSize::new(900.0, 620.0)));
                let _ = win.set_size(LogicalSize::new(1220.0, 780.0));
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn check_for_updates(state: State<'_, AppState>) -> AppResult<UpdateCheckResult> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let client = reqwest::Client::builder()
        .user_agent(format!("OpenSkydive/{}", current))
        .redirect(crate::ai::client::same_origin_redirect_policy())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let resp = client
        .get("https://api.github.com/repos/Jihoo125/skydive/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| AppError::AiProvider {
            status: None,
            message: format!("Update check failed: {}", e),
        })?;

    if !resp.status().is_success() {
        return Err(AppError::AiProvider {
            status: Some(resp.status().as_u16()),
            message: format!("GitHub Releases returned HTTP {}", resp.status().as_u16()),
        });
    }

    let val: serde_json::Value = resp.json().await.map_err(|e| AppError::AiProvider {
        status: None,
        message: format!("Invalid GitHub release payload: {}", e),
    })?;

    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&current);
    let latest_clean = tag.trim_start_matches('v').trim_start_matches('V').to_string();
    let release_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/Jihoo125/skydive/releases")
        .to_string();
    let release_notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(400)
        .collect::<String>();

    let update_available = is_newer_version(&current, &latest_clean);
    state.logger.info(
        "updates",
        format!(
            "Checked for updates: current=v{}, latest=v{}, available={}",
            current, latest_clean, update_available
        ),
    );

    Ok(UpdateCheckResult {
        current_version: current,
        latest_version: latest_clean,
        update_available,
        release_url,
        release_notes,
    })
}

// ---- Markdown Session Report Export ----

#[tauri::command]
pub fn export_session_markdown(state: State<'_, AppState>, session_id: String) -> AppResult<String> {
    let session = state
        .db
        .list_sessions(200)?
        .into_iter()
        .find(|s| s.id == session_id)
        .ok_or_else(|| AppError::InvalidInput(format!("Session '{}' not found", session_id)))?;
    let events = state.db.list_session_events(&session_id)?;

    let mut md = format!(
        "# Open Skydive Task Report\n\n- **Instruction:** {}\n- **Status:** `{}`\n- **Model:** `{}`\n- **Steps:** {}\n- **Created:** {}\n\n",
        session.instruction,
        session.status,
        session.model_id.as_deref().unwrap_or("unknown"),
        session.step_count,
        session.created_at.to_rfc3339()
    );
    if let Some(summary) = &session.summary {
        md.push_str(&format!("## Summary\n\n{}\n\n", summary));
    }
    md.push_str("## Activity Timeline\n\n");
    for ev in events {
        md.push_str(&format!(
            "- `{}` **[{}]** {} — {}\n",
            ev.timestamp.format("%H:%M:%S"),
            ev.kind,
            ev.title,
            ev.detail.replace('\n', " ")
        ));
    }
    Ok(md)
}

#[tauri::command]
pub fn export_session_json(state: State<'_, AppState>, session_id: String) -> AppResult<String> {
    let session = state
        .db
        .list_sessions(200)?
        .into_iter()
        .find(|s| s.id == session_id)
        .ok_or_else(|| AppError::InvalidInput(format!("Session '{}' not found", session_id)))?;
    let events = state.db.list_session_events(&session_id)?;
    let payload = serde_json::json!({
        "schema_version": 1,
        "app_version": env!("CARGO_PKG_VERSION"),
        "exported_at": Utc::now().to_rfc3339(),
        "session": session,
        "events": events
    });
    Ok(serde_json::to_string_pretty(&payload)?)
}

// ---- Local Agent Memory ----

#[tauri::command]
pub fn list_memories(state: State<'_, AppState>) -> AppResult<Vec<MemoryItemRecord>> {
    state.db.list_memories()
}

#[tauri::command]
pub fn upsert_memory(
    state: State<'_, AppState>,
    mut memory: MemoryItemRecord,
) -> AppResult<MemoryItemRecord> {
    let trimmed = memory.content.trim().to_string();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Memory content cannot be empty".into(),
        ));
    }
    let now = Utc::now();
    if memory.id.trim().is_empty() {
        memory.id = uuid::Uuid::new_v4().to_string();
        memory.created_at = now;
    }
    memory.content = trimmed;
    if memory.category.trim().is_empty() {
        memory.category = "Preferences".into();
    }
    memory.updated_at = now;
    state.db.upsert_memory(&memory)?;
    state.logger.info("memory", format!("Saved local memory item ({})", memory.category));
    Ok(memory)
}

#[tauri::command]
pub fn delete_memory(state: State<'_, AppState>, memory_id: String) -> AppResult<bool> {
    let deleted = state.db.delete_memory(&memory_id)?;
    if deleted {
        state.logger.info("memory", format!("Deleted memory item {}", memory_id));
    }
    Ok(deleted)
}

// ---- Desktop Perception ----

#[tauri::command]
pub fn get_monitors() -> AppResult<Vec<MonitorInfo>> {
    list_monitors()
}

#[tauri::command]
pub fn get_visible_windows() -> AppResult<Vec<WindowInfo>> {
    list_visible_windows()
}

#[tauri::command]
pub async fn capture_desktop_preview(
    state: State<'_, AppState>,
    include_ocr: Option<bool>,
) -> AppResult<DesktopObservation> {
    let settings = state.db.load_settings()?;
    observe_desktop(
        settings.capture,
        settings.observation,
        None,
        None,
        include_ocr.unwrap_or(false),
    )
    .await
}

// ---- Agent Orchestration & Control ----

#[tauri::command]
pub fn get_agent_state(state: State<'_, AppState>) -> AgentStateSnapshot {
    state.orchestrator.current_state()
}

#[tauri::command]
pub async fn start_agent_task(
    state: State<'_, AppState>,
    instruction: String,
    endpoint_id: Option<String>,
    continue_context: Option<bool>,
) -> AppResult<String> {
    state.orchestrator.start_task_with_options(
        instruction,
        endpoint_id,
        continue_context.unwrap_or(false),
    )
}

#[tauri::command]
pub fn stop_agent_task(state: State<'_, AppState>) -> AppResult<()> {
    state.orchestrator.cancel_current_task();
    Ok(())
}

#[tauri::command]
pub fn pause_agent_task(state: State<'_, AppState>) -> AppResult<()> {
    state.orchestrator.pause()
}

#[tauri::command]
pub fn resume_agent_task(state: State<'_, AppState>) -> AppResult<()> {
    state.orchestrator.resume()
}

#[tauri::command]
pub fn step_once_agent_task(state: State<'_, AppState>) -> AppResult<()> {
    state.orchestrator.step_once()
}

#[tauri::command]
pub fn resolve_approval(
    state: State<'_, AppState>,
    approval_id: String,
    decision: ApprovalDecision,
) -> AppResult<()> {
    state.orchestrator.submit_approval(&approval_id, decision)
}

#[tauri::command]
pub fn reply_to_agent(
    state: State<'_, AppState>,
    reply: String,
    is_sensitive: Option<bool>,
) -> AppResult<()> {
    state
        .orchestrator
        .submit_user_reply(reply, is_sensitive.unwrap_or(false))
}

#[tauri::command]
pub fn inject_user_guidance(state: State<'_, AppState>, message: String) -> AppResult<()> {
    state.orchestrator.inject_user_guidance(message)
}

#[tauri::command]
pub async fn enqueue_agent_task(
    state: State<'_, AppState>,
    instruction: String,
    endpoint_id: Option<String>,
    continue_context: Option<bool>,
) -> AppResult<String> {
    state.orchestrator.enqueue_task(
        instruction,
        endpoint_id,
        continue_context.unwrap_or(false),
    )
}

#[tauri::command]
pub fn remove_queued_task(state: State<'_, AppState>, queue_id: String) -> AppResult<bool> {
    state.orchestrator.remove_queued_task(&queue_id)
}

#[tauri::command]
pub fn clear_task_queue(state: State<'_, AppState>) -> AppResult<()> {
    state.orchestrator.clear_task_queue();
    Ok(())
}

// ---- Voice ----

#[tauri::command]
pub async fn transcribe_voice(
    state: State<'_, AppState>,
    audio_base64: String,
    mime_type: String,
) -> AppResult<TranscriptionResult> {
    let settings = state.db.load_settings()?;
    state
        .voice
        .transcribe_audio(&settings.voice, &audio_base64, &mime_type)
        .await
}

#[tauri::command]
pub async fn synthesize_voice(
    state: State<'_, AppState>,
    text: String,
) -> AppResult<SpeechSynthesisResult> {
    let settings = state.db.load_settings()?;
    state.voice.synthesize_speech(&settings.voice, &text).await
}

#[tauri::command]
pub fn interrupt_voice(state: State<'_, AppState>) -> AppResult<()> {
    state.voice.interrupt();
    Ok(())
}

// ---- History & Diagnostics ----

#[tauri::command]
pub fn list_task_sessions(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> AppResult<Vec<TaskSessionRecord>> {
    state.db.list_sessions(limit.unwrap_or(30))
}

#[tauri::command]
pub fn list_session_events(
    state: State<'_, AppState>,
    session_id: String,
) -> AppResult<Vec<TaskEventRecord>> {
    state.db.list_session_events(&session_id)
}

#[tauri::command]
pub fn delete_task_session(state: State<'_, AppState>, session_id: String) -> AppResult<bool> {
    let deleted = state.db.delete_session(&session_id)?;
    if deleted {
        state.logger.info("history", format!("Deleted task session {}", session_id));
    }
    Ok(deleted)
}

#[tauri::command]
pub fn clear_task_history(state: State<'_, AppState>) -> AppResult<()> {
    state.db.clear_history()?;
    state.logger.info("privacy", "Task history cleared");
    Ok(())
}

#[tauri::command]
pub fn list_task_checkpoints(
    state: State<'_, AppState>,
    session_id: String,
) -> AppResult<Vec<crate::models::TaskCheckpointRecord>> {
    state.db.list_task_checkpoints(&session_id)
}

#[tauri::command]
pub fn list_file_backups(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> AppResult<Vec<crate::models::FileBackupRecord>> {
    state.db.list_file_backups(limit.unwrap_or(50))
}

#[tauri::command]
pub fn restore_file_backup(
    state: State<'_, AppState>,
    backup_id: String,
) -> AppResult<String> {
    let record = state
        .db
        .get_file_backup(&backup_id)?
        .ok_or_else(|| AppError::InvalidInput(format!("Backup '{}' not found", backup_id)))?;
    let settings = state.db.load_settings()?;
    let msg = crate::perception::fs_tools::safe_restore_file_backup(
        &record,
        &settings.observation.allowed_fs_roots,
    )?;
    state.db.mark_file_backup_restored(&record.id)?;
    state
        .logger
        .info("backups", format!("Restored backup {} -> {}", record.id, record.original_path));
    Ok(msg)
}

#[tauri::command]
pub fn delete_file_backup(
    state: State<'_, AppState>,
    backup_id: String,
) -> AppResult<bool> {
    if let Some(rec) = state.db.get_file_backup(&backup_id)? {
        let _ = std::fs::remove_file(&rec.backup_path);
    }
    state.db.delete_file_backup(&backup_id)
}

#[tauri::command]
pub fn diff_file_backup(
    state: State<'_, AppState>,
    backup_id: String,
) -> AppResult<String> {
    let record = state
        .db
        .get_file_backup(&backup_id)?
        .ok_or_else(|| AppError::InvalidInput(format!("Backup '{}' not found", backup_id)))?;
    let settings = state.db.load_settings()?;
    crate::perception::fs_tools::safe_diff_backup_against_current(
        &record,
        &settings.observation.allowed_fs_roots,
    )
}

#[tauri::command]
pub fn prune_file_backups(
    state: State<'_, AppState>,
    keep: usize,
) -> AppResult<usize> {
    let pruned = state.db.prune_file_backups(keep)?;
    for rec in &pruned {
        let _ = std::fs::remove_file(&rec.backup_path);
    }
    let removed = pruned.len();
    if removed > 0 {
        state.logger.info(
            "backups",
            format!("Pruned {} old workspace file backup(s) (keep={})", removed, keep),
        );
    }
    Ok(removed)
}

#[tauri::command]
pub fn list_diagnostic_logs(
    state: State<'_, AppState>,
    limit: Option<usize>,
    level: Option<String>,
) -> Vec<DiagnosticLogEntry> {
    state
        .logger
        .list(limit.unwrap_or(200), level.as_deref())
}

#[tauri::command]
pub fn clear_diagnostic_logs(state: State<'_, AppState>) {
    state.logger.clear();
}

#[tauri::command]
pub fn export_diagnostic_logs(state: State<'_, AppState>) -> String {
    state.logger.export_text()
}

#[tauri::command]
pub fn get_system_diagnostics(state: State<'_, AppState>) -> SystemDiagnostics {
    let monitor_count = list_monitors().map(|m| m.len()).unwrap_or(0);
    let endpoint_count = state.endpoints.list_endpoints().map(|e| e.len()).unwrap_or(0);
    SystemDiagnostics {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        monitor_count,
        ocr_languages: available_ocr_languages(),
        log_file_path: state.logger.log_file_path(),
        endpoint_count,
        cli_path: resolve_cli_path_status(None).ok(),
        platform_tools: probe_platform_tools(),
    }
}

#[tauri::command]
pub fn get_cli_path_status() -> AppResult<CliPathStatus> {
    resolve_cli_path_status(None)
}

#[tauri::command]
pub fn install_cli_path(state: State<'_, AppState>) -> AppResult<CliPathStatus> {
    let (status, changed) = install_cli_to_path(None)?;
    state.logger.info(
        "cli",
        format!(
            "CLI PATH install requested for '{}' (changed={})",
            status.cli_dir, changed
        ),
    );
    Ok(status)
}

#[tauri::command]
pub fn uninstall_cli_path(state: State<'_, AppState>) -> AppResult<CliPathStatus> {
    let (status, changed) = uninstall_cli_from_path(None)?;
    state.logger.info(
        "cli",
        format!(
            "CLI PATH uninstall requested for '{}' (changed={})",
            status.cli_dir, changed
        ),
    );
    Ok(status)
}

// ---- Optional On-Demand Local LLM (llama.cpp) ----

#[tauri::command]
pub fn get_local_llm_status(state: State<'_, AppState>) -> AppResult<LocalLlmStatusSnapshot> {
    state.local_llm.get_status()
}

#[tauri::command]
pub fn detect_local_llm_hardware(state: State<'_, AppState>) -> AppResult<LocalLlmStatusSnapshot> {
    let _ = state.local_llm.get_or_detect_hardware(true);
    state.local_llm.get_status()
}

#[tauri::command]
pub async fn save_local_llm_settings(
    state: State<'_, AppState>,
    local_settings: LocalLlmSettings,
) -> AppResult<LocalLlmStatusSnapshot> {
    state.local_llm.save_local_settings(local_settings).await?;
    state.local_llm.get_status()
}

#[tauri::command]
pub async fn install_local_llm(
    app: AppHandle,
    state: State<'_, AppState>,
    request: LocalLlmInstallRequest,
) -> AppResult<LocalLlmStatusSnapshot> {
    let app_clone = app.clone();
    let cb: crate::local_llm::installer::ProgressCallback = std::sync::Arc::new(move |ev| {
        let _ = app_clone.emit("local-llm://progress", &ev);
    });
    state.local_llm.install(request, Some(cb)).await
}

#[tauri::command]
pub fn cancel_local_llm_download(state: State<'_, AppState>) -> bool {
    state.local_llm.cancel_download()
}

#[tauri::command]
pub async fn start_local_llm_server(
    state: State<'_, AppState>,
) -> AppResult<LocalLlmStatusSnapshot> {
    state.local_llm.start_server(false).await
}

#[tauri::command]
pub async fn stop_local_llm_server(
    state: State<'_, AppState>,
) -> AppResult<LocalLlmStatusSnapshot> {
    state.local_llm.stop_server().await
}

#[tauri::command]
pub async fn uninstall_local_llm(
    state: State<'_, AppState>,
    request: LocalLlmUninstallRequest,
) -> AppResult<LocalLlmUninstallResult> {
    state.local_llm.uninstall(request).await
}

/// Registers configured global shortcuts (emergency stop & show/focus window).
pub fn register_global_shortcuts(app: &AppHandle, settings: &AppSettings) -> AppResult<()> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let stop_shortcut = settings.shortcuts.global_stop_shortcut.trim().to_string();
    if !stop_shortcut.is_empty() {
        let app_for_stop = app.clone();
        if let Err(err) = gs.on_shortcut(stop_shortcut.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                if let Some(st) = app_for_stop.try_state::<AppState>() {
                    st.orchestrator.cancel_current_task();
                    st.voice.interrupt();
                }
            }
        }) {
            if let Some(st) = app.try_state::<AppState>() {
                st.logger.warn(
                    "shortcuts",
                    format!(
                        "Could not register global stop shortcut '{}': {}",
                        stop_shortcut, err
                    ),
                );
            }
        }
    }

    let toggle_shortcut = settings.shortcuts.toggle_window_shortcut.trim().to_string();
    if !toggle_shortcut.is_empty() && toggle_shortcut != stop_shortcut {
        let app_for_toggle = app.clone();
        let _ = gs.on_shortcut(toggle_shortcut.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                if let Some(win) = app_for_toggle.get_webview_window("main") {
                    let visible = win.is_visible().unwrap_or(false);
                    let minimized = win.is_minimized().unwrap_or(false);
                    let focused = win.is_focused().unwrap_or(false);
                    if visible && !minimized && focused {
                        let _ = win.minimize();
                    } else {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                }
            }
        });
    }

    let ptt_shortcut = settings.shortcuts.push_to_talk_shortcut.trim().to_string();
    if !ptt_shortcut.is_empty()
        && ptt_shortcut != stop_shortcut
        && ptt_shortcut != toggle_shortcut
    {
        let app_for_voice = app.clone();
        let _ = gs.on_shortcut(ptt_shortcut.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let _ = app_for_voice.emit("ui://toggle-voice", ());
            }
        });
    }

    Ok(())
}
