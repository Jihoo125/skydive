use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Supported wire protocols for AI providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiProtocol {
    ChatCompletions,
    Responses,
    AnthropicMessages,
    GeminiGenerateContent,
}

impl Default for ApiProtocol {
    fn default() -> Self {
        Self::ChatCompletions
    }
}

fn default_true() -> bool {
    true
}

/// Capability profile for an endpoint's configured model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelCapabilities {
    pub supports_vision: bool,
    #[serde(default = "default_true")]
    pub supports_video_stream: bool,
    #[serde(default)]
    pub max_video_frames_per_turn: Option<u32>,
    pub image_max_dimension: Option<u32>,
    pub image_max_bytes: Option<u64>,
    pub supports_structured_json: bool,
    pub supports_streaming: bool,
    pub supports_tool_calling: bool,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
}

impl Default for ModelCapabilities {
    fn default() -> Self {
        Self {
            supports_vision: true,
            supports_video_stream: true,
            max_video_frames_per_turn: Some(4),
            image_max_dimension: Some(1536),
            image_max_bytes: Some(2 * 1024 * 1024),
            supports_structured_json: true,
            supports_streaming: true,
            supports_tool_calling: false,
            context_window: Some(128_000),
            max_output_tokens: Some(4096),
        }
    }
}

/// Configuration for a single custom or standard AI endpoint.
/// API keys are NEVER stored in this struct or serialized to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EndpointConfig {
    pub id: String,
    pub provider_name: String,
    pub display_name: String,
    pub base_url: String,
    pub api_path: String,
    pub model_id: String,
    pub protocol: ApiProtocol,
    pub auth_header_name: String,
    pub auth_prefix: String,
    pub custom_headers: HashMap<String, String>,
    pub timeout_seconds: u64,
    pub max_retries: u32,
    pub temperature: Option<f32>,
    pub custom_params: serde_json::Value,
    pub capabilities: ModelCapabilities,
    /// Optional per-1M input token price in USD for real-time spend estimation.
    #[serde(default)]
    pub input_cost_per_1m_usd: Option<f64>,
    /// Optional per-1M output token price in USD for real-time spend estimation.
    #[serde(default)]
    pub output_cost_per_1m_usd: Option<f64>,
    pub is_default: bool,
    /// Computed runtime flag indicating whether a credential exists in secure OS storage.
    #[serde(default)]
    pub has_api_key: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Default for EndpointConfig {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            provider_name: "openai-compatible".to_string(),
            display_name: "Custom Endpoint".to_string(),
            base_url: String::new(),
            api_path: "/chat/completions".to_string(),
            model_id: String::new(),
            protocol: ApiProtocol::ChatCompletions,
            auth_header_name: "Authorization".to_string(),
            auth_prefix: "Bearer ".to_string(),
            custom_headers: HashMap::new(),
            timeout_seconds: 60,
            max_retries: 2,
            temperature: Some(0.2),
            custom_params: serde_json::json!({}),
            capabilities: ModelCapabilities::default(),
            input_cost_per_1m_usd: None,
            output_cost_per_1m_usd: None,
            is_default: false,
            has_api_key: false,
            created_at: now,
            updated_at: now,
        }
    }
}

/// Payload for creating or updating an endpoint (optionally updating the stored secret).
#[derive(Debug, Clone, Deserialize)]
pub struct EndpointUpsertRequest {
    pub config: EndpointConfig,
    /// `Some("")` removes the stored key, `Some("sk-...")` saves it securely, `None` leaves existing key untouched.
    pub api_key: Option<String>,
}

/// Portable endpoint export container (strictly redacted of all secrets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointExportBundle {
    pub schema_version: u32,
    pub exported_at: DateTime<Utc>,
    pub note: String,
    pub endpoints: Vec<EndpointConfig>,
}

/// Result of testing an endpoint connection or vision capability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointTestResult {
    pub ok: bool,
    pub test_type: String,
    pub endpoint_id: String,
    pub protocol: ApiProtocol,
    pub http_status: Option<u16>,
    pub latency_ms: u64,
    pub model_reported: Option<String>,
    pub response_preview: Option<String>,
    pub error_message: Option<String>,
    pub detected_capabilities: Option<ModelCapabilities>,
}

/// Observation permissions (read-only sensing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservationPermissions {
    pub allow_screen_capture: bool,
    pub allow_uia_inspection: bool,
    pub allow_ocr: bool,
    pub redact_password_fields: bool,
    pub blur_sensitive_regions_in_capture: bool,
    pub blur_sensitive_in_overlay: bool,
    pub mask_sensitive_replies: bool,
    pub blocked_window_patterns: Vec<String>,
    pub allow_filesystem_read: bool,
    pub allowed_fs_roots: Vec<String>,
}

impl Default for ObservationPermissions {
    fn default() -> Self {
        Self {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: vec![
                "1Password".to_string(),
                "Bitwarden".to_string(),
                "KeePass".to_string(),
                "LastPass".to_string(),
            ],
            allow_filesystem_read: false,
            allowed_fs_roots: Vec::new(),
        }
    }
}

/// Execution permissions (mutating desktop actions).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutionPermissions {
    pub allow_mouse_control: bool,
    pub allow_keyboard_input: bool,
    pub allow_app_switching: bool,
    pub allow_app_launch: bool,
    pub allow_shell_commands: bool,
    pub allow_filesystem_write: bool,
    pub require_confirmation_for_consequential: bool,
    pub require_confirmation_for_all_actions: bool,
    pub require_confirmation_for_sensitive_windows: bool,
    pub require_confirmation_for_form_submit: bool,
    pub require_confirmation_for_file_deletion: bool,
    pub allowed_window_patterns: Vec<String>,
}

impl Default for ExecutionPermissions {
    fn default() -> Self {
        Self {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            allow_filesystem_write: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
            allowed_window_patterns: Vec::new(),
        }
    }
}

/// Curated 1-click safety permission presets balancing convenience and guardrails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionProfile {
    Strict,
    Balanced,
    PowerUser,
}

impl PermissionProfile {
    pub fn parse_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "strict" | "safe" | "locked" => Some(Self::Strict),
            "balanced" | "default" | "standard" => Some(Self::Balanced),
            "power" | "power_user" | "poweruser" | "dev" | "developer" => Some(Self::PowerUser),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Strict => "Strict",
            Self::Balanced => "Balanced",
            Self::PowerUser => "Power User",
        }
    }
}

/// Applies a named Safety Profile preset to `AppSettings` without clearing user allowlists or privacy blur.
pub fn apply_permission_profile(settings: &mut AppSettings, profile: PermissionProfile) {
    match profile {
        PermissionProfile::Strict => {
            settings.observation.allow_filesystem_read = false;
            settings.execution.allow_mouse_control = true;
            settings.execution.allow_keyboard_input = true;
            settings.execution.allow_app_switching = true;
            settings.execution.allow_app_launch = false;
            settings.execution.allow_shell_commands = false;
            settings.execution.allow_filesystem_write = false;
            settings.execution.require_confirmation_for_consequential = true;
            settings.execution.require_confirmation_for_all_actions = true;
            settings.execution.require_confirmation_for_sensitive_windows = true;
            settings.execution.require_confirmation_for_form_submit = true;
            settings.execution.require_confirmation_for_file_deletion = true;
        }
        PermissionProfile::Balanced => {
            settings.observation.allow_filesystem_read = false;
            settings.execution.allow_mouse_control = true;
            settings.execution.allow_keyboard_input = true;
            settings.execution.allow_app_switching = true;
            settings.execution.allow_app_launch = false;
            settings.execution.allow_shell_commands = false;
            settings.execution.allow_filesystem_write = false;
            settings.execution.require_confirmation_for_consequential = true;
            settings.execution.require_confirmation_for_all_actions = false;
            settings.execution.require_confirmation_for_sensitive_windows = true;
            settings.execution.require_confirmation_for_form_submit = true;
            settings.execution.require_confirmation_for_file_deletion = true;
        }
        PermissionProfile::PowerUser => {
            settings.observation.allow_filesystem_read = true;
            settings.execution.allow_mouse_control = true;
            settings.execution.allow_keyboard_input = true;
            settings.execution.allow_app_switching = true;
            settings.execution.allow_app_launch = true;
            settings.execution.allow_shell_commands = false;
            settings.execution.allow_filesystem_write = true;
            settings.execution.require_confirmation_for_consequential = true;
            settings.execution.require_confirmation_for_all_actions = false;
            settings.execution.require_confirmation_for_sensitive_windows = true;
            settings.execution.require_confirmation_for_form_submit = true;
            settings.execution.require_confirmation_for_file_deletion = true;
        }
    }
}

/// Screen capture & perception tuning settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    pub target_monitor_id: Option<String>,
    pub capture_all_monitors: bool,
    pub max_image_dimension: u32,
    pub jpeg_quality: u8,
    pub image_format: String,
    pub min_capture_interval_ms: u64,
    pub max_uia_elements: usize,
    pub uia_max_depth: usize,
    pub ocr_language: Option<String>,
    pub annotate_screenshots_with_som: bool,
    /// Enables continuous motion-filtered temporal video-frame streaming to vision/video models.
    #[serde(default)]
    pub video_stream_enabled: bool,
    /// Target background keyframe sampling rate (0.25–4.0 FPS) while video stream mode is active.
    #[serde(default = "default_video_stream_fps")]
    pub video_stream_fps: f32,
    /// Maximum chronological frames packaged per model turn (2–8).
    #[serde(default = "default_video_stream_max_frames")]
    pub video_stream_max_frames: usize,
    /// Max width/height (px) for intermediate video-stream frames (saves tokens & bandwidth).
    #[serde(default = "default_video_stream_max_dim")]
    pub video_stream_max_dimension: u32,
    /// Packaging mode: `"temporal_frames"` (multi-image sequence) or `"contact_sheet"` (1 stitched storyboard).
    #[serde(default = "default_video_stream_mode")]
    pub video_stream_mode: String,
    /// Minimum dHash Hamming distance to accept a new motion keyframe (0 = accept all, 2 = skip static).
    #[serde(default = "default_video_stream_motion_threshold")]
    pub video_stream_motion_threshold: u32,
}

fn default_video_stream_fps() -> f32 {
    1.0
}
fn default_video_stream_max_frames() -> usize {
    4
}
fn default_video_stream_max_dim() -> u32 {
    768
}
fn default_video_stream_mode() -> String {
    "temporal_frames".to_string()
}
fn default_video_stream_motion_threshold() -> u32 {
    2
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            target_monitor_id: None,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg".to_string(),
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: None,
            annotate_screenshots_with_som: true,
            video_stream_enabled: false,
            video_stream_fps: 1.0,
            video_stream_max_frames: 4,
            video_stream_max_dimension: 768,
            video_stream_mode: "temporal_frames".to_string(),
            video_stream_motion_threshold: 2,
        }
    }
}

/// Keyboard shortcut settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutSettings {
    pub global_stop_shortcut: String,
    pub push_to_talk_shortcut: String,
    pub toggle_window_shortcut: String,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            global_stop_shortcut: "Ctrl+Shift+X".to_string(),
            push_to_talk_shortcut: "Ctrl+Shift+Space".to_string(),
            toggle_window_shortcut: "Ctrl+Shift+K".to_string(),
        }
    }
}

/// Voice input/output settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    pub enabled: bool,
    pub stt_provider: String, // "browser_speech" | "custom_endpoint"
    pub stt_base_url: String,
    pub stt_api_path: String,
    pub stt_model: String,
    pub stt_language: String,
    pub tts_enabled: bool,
    pub tts_provider: String, // "windows_speech" | "custom_endpoint"
    pub tts_base_url: String,
    pub tts_api_path: String,
    pub tts_model: String,
    pub tts_voice: String,
    pub tts_rate: f32,
    pub microphone_device_id: Option<String>,
    pub input_mode: String, // "push_to_talk" | "vad"
    pub vad_threshold: f32,
    pub vad_silence_ms: u64,
    #[serde(default)]
    pub has_voice_api_key: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            stt_provider: "browser_speech".to_string(),
            stt_base_url: String::new(),
            stt_api_path: "/audio/transcriptions".to_string(),
            stt_model: String::new(),
            stt_language: "en-US".to_string(),
            tts_enabled: false,
            tts_provider: "windows_speech".to_string(),
            tts_base_url: String::new(),
            tts_api_path: "/audio/speech".to_string(),
            tts_model: String::new(),
            tts_voice: String::new(),
            tts_rate: 1.0,
            microphone_device_id: None,
            input_mode: "push_to_talk".to_string(),
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
        }
    }
}

/// Appearance and visual overlay settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: String, // "dark" | "light" | "system"
    pub compact_mode: bool,
    pub show_desktop_overlay: bool,
    pub highlight_ui_elements: bool,
    pub show_cursor_annotations: bool,
    pub reduce_motion: bool,
    pub play_attention_chimes: bool,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
            play_attention_chimes: true,
        }
    }
}

/// Privacy & telemetry settings (zero telemetry by default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub save_task_history: bool,
    pub store_screenshots_in_history: bool,
    pub privacy_blur_mode: bool,
    pub log_level: String,
    pub max_history_sessions: usize,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info".to_string(),
            max_history_sessions: 100,
        }
    }
}

/// Agent orchestration behavior settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub max_steps_per_task: u32,
    pub max_tokens_per_task: Option<u64>,
    pub max_cost_usd_per_task: Option<f64>,
    pub action_settle_delay_ms: u64,
    pub smooth_cursor_movement: bool,
    pub prefer_uia_over_coordinates: bool,
    pub stream_responses: bool,
    pub auto_hide_window_during_capture: bool,
    pub dry_run_mode: bool,
    pub step_by_step_mode: bool,
    pub corner_failsafe_enabled: bool,
    pub custom_instructions: String,
    pub fallback_endpoint_id: Option<String>,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            max_steps_per_task: 25,
            max_tokens_per_task: None,
            max_cost_usd_per_task: None,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
            dry_run_mode: false,
            step_by_step_mode: false,
            corner_failsafe_enabled: true,
            custom_instructions: String::new(),
            fallback_endpoint_id: None,
        }
    }
}

/// Optional on-demand local LLM (llama.cpp / llama-server) settings.
/// Strictly opt-in (`enabled: false` by default) with zero impact on existing users.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalLlmSettings {
    pub enabled: bool,
    pub selected_model_id: String,
    /// Optional manual backend override: `None` = Auto, or `Some("cuda" | "vulkan" | "cpu")`.
    pub backend_override: Option<String>,
    /// Hugging Face Hub (or compatible mirror) base URL for GGUF & mmproj downloads.
    pub hf_mirror_base_url: String,
    /// Configurable llama.cpp release tag (`"latest"` or pinned release such as `"b5120"`).
    pub llama_cpp_release_tag: String,
    /// Context window size passed to `llama-server --ctx-size`.
    pub context_size: u32,
    /// Optional GPU layer offload override (`None` = auto based on hardware/VRAM).
    pub gpu_layers: Option<i32>,
    /// Optional fixed localhost port (`None` = automatic free port on 127.0.0.1).
    pub preferred_port: Option<u16>,
    /// Endpoint ID registered in SQLite by the local inference manager.
    pub managed_endpoint_id: Option<String>,
    /// Tracks whether the user dismissed the Quick Start local model suggestion.
    pub onboarding_dismissed: bool,
}

impl Default for LocalLlmSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            selected_model_id: "qwen3.5-4b-q4".to_string(),
            backend_override: None,
            hf_mirror_base_url: "https://huggingface.co".to_string(),
            llama_cpp_release_tag: "latest".to_string(),
            context_size: 8192,
            gpu_layers: None,
            preferred_port: None,
            managed_endpoint_id: None,
            onboarding_dismissed: false,
        }
    }
}

/// Complete application settings persisted in SQLite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub observation: ObservationPermissions,
    pub execution: ExecutionPermissions,
    pub capture: CaptureSettings,
    pub shortcuts: ShortcutSettings,
    pub voice: VoiceSettings,
    pub appearance: AppearanceSettings,
    pub privacy: PrivacySettings,
    pub agent: AgentSettings,
    #[serde(default)]
    pub local_llm: LocalLlmSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            observation: ObservationPermissions::default(),
            execution: ExecutionPermissions::default(),
            capture: CaptureSettings::default(),
            shortcuts: ShortcutSettings::default(),
            voice: VoiceSettings::default(),
            appearance: AppearanceSettings::default(),
            privacy: PrivacySettings::default(),
            agent: AgentSettings::default(),
            local_llm: LocalLlmSettings::default(),
        }
    }
}

/// A persisted task session summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSessionRecord {
    pub id: String,
    pub instruction: String,
    pub endpoint_id: Option<String>,
    pub model_id: Option<String>,
    pub status: String,
    pub summary: Option<String>,
    pub step_count: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A single step or event within a task session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEventRecord {
    pub id: String,
    pub session_id: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub risk_level: Option<String>,
    pub timestamp: DateTime<Utc>,
}

/// In-memory & exported diagnostic log entry (strictly redacted).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticLogEntry {
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub module: String,
    pub message: String,
}

/// Reusable saved natural-language desktop workflow / macro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub instruction: String,
    pub category: String,
    pub endpoint_id: Option<String>,
    pub pinned: bool,
    pub run_count: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Metadata for a user-saved desktop/sudo credential in the encrypted Vault.
/// The secret value itself lives ONLY in Windows Credential Manager and is never serialized.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEntryMetadata {
    pub id: String,
    pub label: String,
    pub username: Option<String>,
    pub match_hints: Vec<String>,
    pub notes: String,
    pub has_secret: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Payload for creating or updating a Vault credential entry.
#[derive(Debug, Clone, Deserialize)]
pub struct VaultUpsertRequest {
    pub id: Option<String>,
    pub label: String,
    pub username: Option<String>,
    pub match_hints: Vec<String>,
    pub notes: String,
    pub secret: Option<String>,
}

/// A locally discovered model from Ollama, LM Studio, or vLLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredLocalModel {
    pub server_name: String,
    pub base_url: String,
    pub api_path: String,
    pub model_id: String,
    pub protocol: ApiProtocol,
    pub likely_vision: bool,
}

/// Real-time execution & token usage telemetry for an active or completed task session.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionMetrics {
    pub elapsed_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub actions_executed: u32,
    pub uia_actions: u32,
    pub coordinate_actions: u32,
    pub approvals_requested: u32,
    pub sensitive_regions_blurred: u32,
    #[serde(default)]
    pub model_calls: u32,
    #[serde(default)]
    pub last_model_latency_ms: u64,
    #[serde(default)]
    pub total_model_latency_ms: u64,
    #[serde(default)]
    pub estimated_cost_usd: f64,
}

/// Computes estimated USD spend from prompt & completion tokens using optional per-1M pricing.
pub fn estimate_token_cost_usd(
    prompt_tokens: u64,
    completion_tokens: u64,
    input_per_1m_usd: Option<f64>,
    output_per_1m_usd: Option<f64>,
) -> f64 {
    let in_cost = input_per_1m_usd
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|rate| (prompt_tokens as f64 / 1_000_000.0) * rate)
        .unwrap_or(0.0);
    let out_cost = output_per_1m_usd
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|rate| (completion_tokens as f64 / 1_000_000.0) * rate)
        .unwrap_or(0.0);
    in_cost + out_cost
}

/// Persistent local user fact / preference stored in SQLite for agent memory (zero cloud sync).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryItemRecord {
    pub id: String,
    pub category: String,
    pub content: String,
    pub enabled: bool,
    pub pinned: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A pending instruction waiting in the sequential Multi-Task Queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedTaskItem {
    pub id: String,
    pub instruction: String,
    pub endpoint_id: Option<String>,
    pub continue_context: bool,
    pub enqueued_at: DateTime<Utc>,
}

/// Local snapshot of a workspace file captured automatically before an agent overwrite,
/// append, move-overwrite, or archive-delete so users can 1-click rollback changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileBackupRecord {
    pub id: String,
    pub session_id: Option<String>,
    pub operation: String,
    pub original_path: String,
    pub backup_path: String,
    pub byte_size: u64,
    pub restored: bool,
    pub created_at: DateTime<Utc>,
}

/// Structured per-step checkpoint persisted in SQLite for post-mortem inspection & auditing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskCheckpointRecord {
    pub id: String,
    pub session_id: String,
    pub step_number: u32,
    pub active_window: Option<String>,
    pub reasoning_summary: String,
    pub actions_count: u32,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
    pub created_at: DateTime<Utc>,
}
