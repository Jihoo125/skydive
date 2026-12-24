export type ApiProtocol =
  | "chat_completions"
  | "responses"
  | "anthropic_messages"
  | "gemini_generate_content";

export interface ModelCapabilities {
  supports_vision: boolean;
  image_max_dimension: number | null;
  image_max_bytes: number | null;
  supports_structured_json: boolean;
  supports_streaming: boolean;
  supports_tool_calling: boolean;
  context_window: number | null;
  max_output_tokens: number | null;
}

export interface EndpointConfig {
  id: string;
  provider_name: string;
  display_name: string;
  base_url: string;
  api_path: string;
  model_id: string;
  protocol: ApiProtocol;
  auth_header_name: string;
  auth_prefix: string;
  custom_headers: Record<string, string>;
  timeout_seconds: number;
  max_retries: number;
  temperature: number | null;
  custom_params: Record<string, unknown>;
  capabilities: ModelCapabilities;
  input_cost_per_1m_usd?: number | null;
  output_cost_per_1m_usd?: number | null;
  is_default: boolean;
  has_api_key: boolean;
  created_at: string;
  updated_at: string;
}

export interface EndpointUpsertRequest {
  config: EndpointConfig;
  api_key: string | null;
}

export interface EndpointExportBundle {
  schema_version: number;
  exported_at: string;
  note: string;
  endpoints: EndpointConfig[];
}

export interface EndpointTestResult {
  ok: boolean;
  test_type: string;
  endpoint_id: string;
  protocol: ApiProtocol;
  http_status: number | null;
  latency_ms: number;
  model_reported: string | null;
  response_preview: string | null;
  error_message: string | null;
  detected_capabilities: ModelCapabilities | null;
}

export interface ObservationPermissions {
  allow_screen_capture: boolean;
  allow_uia_inspection: boolean;
  allow_ocr: boolean;
  redact_password_fields: boolean;
  blur_sensitive_regions_in_capture: boolean;
  blur_sensitive_in_overlay: boolean;
  mask_sensitive_replies: boolean;
  blocked_window_patterns: string[];
  allow_filesystem_read?: boolean;
  allowed_fs_roots?: string[];
}

export interface ExecutionPermissions {
  allow_mouse_control: boolean;
  allow_keyboard_input: boolean;
  allow_app_switching: boolean;
  allow_app_launch: boolean;
  allow_shell_commands: boolean;
  allow_filesystem_write?: boolean;
  require_confirmation_for_consequential: boolean;
  require_confirmation_for_all_actions: boolean;
  require_confirmation_for_sensitive_windows: boolean;
  require_confirmation_for_form_submit: boolean;
  require_confirmation_for_file_deletion: boolean;
  allowed_window_patterns?: string[];
}

export interface CaptureSettings {
  target_monitor_id: string | null;
  capture_all_monitors: boolean;
  max_image_dimension: number;
  jpeg_quality: number;
  image_format: string;
  min_capture_interval_ms: number;
  max_uia_elements: number;
  uia_max_depth: number;
  ocr_language: string | null;
  annotate_screenshots_with_som?: boolean;
}

export interface ShortcutSettings {
  global_stop_shortcut: string;
  push_to_talk_shortcut: string;
  toggle_window_shortcut: string;
}

export interface VoiceSettings {
  enabled: boolean;
  stt_provider: "browser_speech" | "custom_endpoint" | string;
  stt_base_url: string;
  stt_api_path: string;
  stt_model: string;
  stt_language: string;
  tts_enabled: boolean;
  tts_provider: "windows_speech" | "custom_endpoint" | string;
  tts_base_url: string;
  tts_api_path: string;
  tts_model: string;
  tts_voice: string;
  tts_rate: number;
  microphone_device_id: string | null;
  input_mode: "push_to_talk" | "vad" | string;
  vad_threshold: number;
  vad_silence_ms: number;
  has_voice_api_key: boolean;
}

export interface AppearanceSettings {
  theme: "dark" | "light" | "system" | string;
  compact_mode: boolean;
  show_desktop_overlay: boolean;
  highlight_ui_elements: boolean;
  show_cursor_annotations: boolean;
  reduce_motion: boolean;
  play_attention_chimes?: boolean;
}

export interface PrivacySettings {
  save_task_history: boolean;
  store_screenshots_in_history: boolean;
  privacy_blur_mode: boolean;
  log_level: string;
  max_history_sessions: number;
}

export interface AgentSettings {
  max_steps_per_task: number;
  max_tokens_per_task?: number | null;
  max_cost_usd_per_task?: number | null;
  action_settle_delay_ms: number;
  smooth_cursor_movement: boolean;
  prefer_uia_over_coordinates: boolean;
  stream_responses: boolean;
  auto_hide_window_during_capture: boolean;
  dry_run_mode?: boolean;
  step_by_step_mode?: boolean;
  corner_failsafe_enabled?: boolean;
  custom_instructions?: string;
  fallback_endpoint_id?: string | null;
}

export interface LocalLlmSettings {
  enabled: boolean;
  selected_model_id: string;
  backend_override: string | null;
  hf_mirror_base_url: string;
  llama_cpp_release_tag: string;
  context_size: number;
  gpu_layers: number | null;
  preferred_port: number | null;
  managed_endpoint_id: string | null;
  onboarding_dismissed: boolean;
}

export interface AppSettings {
  observation: ObservationPermissions;
  execution: ExecutionPermissions;
  capture: CaptureSettings;
  shortcuts: ShortcutSettings;
  voice: VoiceSettings;
  appearance: AppearanceSettings;
  privacy: PrivacySettings;
  agent: AgentSettings;
  local_llm?: LocalLlmSettings;
}

export interface MonitorInfo {
  id: string;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  work_x: number;
  work_y: number;
  work_width: number;
  work_height: number;
  scale_factor: number;
  is_primary: boolean;
}

export interface WindowInfo {
  hwnd: number;
  title: string;
  class_name: string;
  process_id: number;
  process_name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  is_foreground: boolean;
  is_minimized: boolean;
}

export interface CapturedFrame {
  monitor_id: string;
  origin_x: number;
  origin_y: number;
  physical_width: number;
  physical_height: number;
  encoded_width: number;
  encoded_height: number;
  mime_type: string;
  base64_data: string;
  byte_size: number;
  perceptual_hash: string;
  captured_at: string;
}

export interface UiElementNode {
  id: string;
  name: string;
  control_type: string;
  automation_id: string;
  class_name: string;
  value: string | null;
  is_enabled: boolean;
  is_offscreen: boolean;
  is_keyboard_focusable: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
  center_x: number;
  center_y: number;
}

export interface OcrLineResult {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface OcrOutput {
  available: boolean;
  language: string | null;
  full_text: string;
  lines: OcrLineResult[];
  note: string | null;
}

export interface SensitiveRegion {
  x: number;
  y: number;
  width: number;
  height: number;
  reason: string;
  source: string;
}

export interface DesktopObservation {
  captured_at: string;
  monitors: MonitorInfo[];
  active_window: WindowInfo | null;
  visible_windows: WindowInfo[];
  screenshot: CapturedFrame | null;
  ui_elements: UiElementNode[];
  ocr: OcrOutput | null;
  sensitive_regions?: SensitiveRegion[];
  som_annotated_count?: number;
  blocked_window_detected: string | null;
  changed_since_previous: boolean;
}

export type RiskLevel = "read_only" | "low" | "medium" | "high" | "blocked";

export interface ApprovalRequestPayload {
  id: string;
  session_id: string;
  action_label: string;
  action_detail: string;
  risk_level: RiskLevel;
  reasons: string[];
  target_x: number | null;
  target_y: number | null;
  window_title: string | null;
  can_trust_window_for_session?: boolean;
}

export type ApprovalDecision =
  | { decision: "approve" }
  | { decision: "approve_and_pause" }
  | { decision: "approve_for_session" }
  | { decision: "deny"; reason?: string };

export interface VaultEntryMetadata {
  id: string;
  label: string;
  username: string | null;
  match_hints: string[];
  notes: string;
  has_secret: boolean;
  created_at: string;
  updated_at: string;
}

export interface VaultUpsertRequest {
  id: string | null;
  label: string;
  username: string | null;
  match_hints: string[];
  notes: string;
  secret: string | null;
}

export interface WorkflowRecord {
  id: string;
  name: string;
  description: string;
  instruction: string;
  category: string;
  endpoint_id: string | null;
  pinned: boolean;
  run_count: number;
  created_at: string;
  updated_at: string;
}

export interface DiscoveredLocalModel {
  server_name: string;
  base_url: string;
  api_path: string;
  model_id: string;
  protocol: ApiProtocol;
  likely_vision: boolean;
}

export interface MemoryItemRecord {
  id: string;
  category: string;
  content: string;
  enabled: boolean;
  pinned: boolean;
  created_at: string;
  updated_at: string;
}

export interface QueuedTaskItem {
  id: string;
  instruction: string;
  endpoint_id: string | null;
  continue_context: boolean;
  enqueued_at: string;
}

export interface SessionMetrics {
  elapsed_ms: number;
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
  actions_executed: number;
  uia_actions: number;
  coordinate_actions: number;
  approvals_requested: number;
  sensitive_regions_blurred: number;
  model_calls?: number;
  last_model_latency_ms?: number;
  total_model_latency_ms?: number;
  estimated_cost_usd?: number;
}

export interface UserQuestionPayload {
  id: string;
  session_id: string;
  question: string;
  options: string[];
  is_sensitive?: boolean;
  suggested_vault_entries?: VaultEntryMetadata[];
}

export type AgentStatus =
  | "idle"
  | "observing"
  | "thinking"
  | "executing"
  | "paused"
  | "awaiting_approval"
  | "awaiting_user_input"
  | "completed"
  | "cancelled"
  | "error";

export interface AgentStateSnapshot {
  session_id: string | null;
  status: AgentStatus;
  instruction: string | null;
  endpoint_id: string | null;
  model_id: string | null;
  step_number: number;
  max_steps: number;
  reasoning_summary: string;
  plan_steps: string[];
  current_action: string | null;
  final_message: string | null;
  pending_approval: ApprovalRequestPayload | null;
  pending_question: UserQuestionPayload | null;
  error_message: string | null;
  paused: boolean;
  metrics?: SessionMetrics;
  queued_tasks?: QueuedTaskItem[];
}

export interface StreamDeltaPayload {
  session_id: string;
  step_number: number;
  delta: string;
  reset: boolean;
}

export interface TaskSessionRecord {
  id: string;
  instruction: string;
  endpoint_id: string | null;
  model_id: string | null;
  status: string;
  summary: string | null;
  step_count: number;
  created_at: string;
  updated_at: string;
}

export interface TaskEventRecord {
  id: string;
  session_id: string;
  kind: string;
  title: string;
  detail: string;
  risk_level: string | null;
  timestamp: string;
}

export interface FileBackupRecord {
  id: string;
  session_id: string | null;
  operation: string;
  original_path: string;
  backup_path: string;
  byte_size: number;
  restored: boolean;
  created_at: string;
}

export interface TaskCheckpointRecord {
  id: string;
  session_id: string;
  step_number: number;
  active_window: string | null;
  reasoning_summary: string;
  actions_count: number;
  total_tokens: number;
  estimated_cost_usd: number;
  created_at: string;
}

export interface OverlayElementBox {
  id: string;
  label: string;
  control_type: string;
  x: number;
  y: number;
  width: number;
  height: number;
  is_target: boolean;
}

export interface OverlayUpdatePayload {
  active: boolean;
  status_text: string;
  origin_x: number;
  origin_y: number;
  target_x: number | null;
  target_y: number | null;
  target_label: string | null;
  show_elements: boolean;
  show_cursor_annotations: boolean;
  blur_sensitive_regions?: boolean;
  sensitive_regions?: SensitiveRegion[];
  elements: OverlayElementBox[];
  ripple_nonce: number;
  step_number?: number;
  max_steps?: number;
  dry_run?: boolean;
  queued_count?: number;
}

export interface DiagnosticLogEntry {
  timestamp: string;
  level: string;
  module: string;
  message: string;
}

export interface PlatformToolStatus {
  name: string;
  role: string;
  available: boolean;
  install_hint: string | null;
}

export interface CliPathStatus {
  cli_dir: string;
  cli_binary: string;
  cli_binary_exists: boolean;
  on_path: boolean;
}

export interface SystemDiagnostics {
  app_version: string;
  os: string;
  arch: string;
  monitor_count: number;
  ocr_languages: string[];
  log_file_path: string | null;
  endpoint_count: number;
  cli_path?: CliPathStatus | null;
  platform_tools?: PlatformToolStatus[];
}

export interface TranscriptionResult {
  text: string;
  language: string | null;
}

export interface SpeechSynthesisResult {
  mime_type: string;
  audio_base64: string;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_notes: string;
}

export type LocalBackend = "cuda" | "vulkan" | "cpu";
export type FitStatus = "recommended" | "compatible_with_warning" | "exceeds_memory";

export interface GpuDeviceInfo {
  vendor: string;
  name: string;
  dedicated_vram_mb: number | null;
  is_integrated_or_unified: boolean;
  cuda_compatible: boolean;
  vulkan_compatible: boolean;
  driver_version: string | null;
}

export interface HardwareProfile {
  os: string;
  arch: string;
  platform_supported: boolean;
  total_ram_mb: number;
  available_ram_mb: number;
  gpus: GpuDeviceInfo[];
  best_dedicated_vram_mb: number | null;
  nvidia_driver_version: string | null;
  cuda_available: boolean;
  vulkan_available: boolean;
  notes: string[];
}

export interface BackendSelection {
  selected: LocalBackend;
  auto_recommended: LocalBackend;
  is_override: boolean;
  validated: boolean;
  warning: string | null;
  reason: string;
}

export interface LocalVisionModelSpec {
  id: string;
  display_name: string;
  tier_label: string;
  architecture: string;
  supports_vision: boolean;
  repo_id: string;
  revision: string;
  gguf_filename: string;
  mmproj_filename: string;
  estimated_gguf_bytes: number;
  estimated_mmproj_bytes: number;
  min_recommended_vram_mb: number;
  min_recommended_ram_mb: number;
  kv_cache_mb_per_8k_ctx: number;
  min_llama_cpp_build: number;
  notes: string;
}

export interface ModelRecommendation {
  model: LocalVisionModelSpec;
  fit: FitStatus;
  is_top_pick: boolean;
  estimated_runtime_memory_mb: number;
  recommended_gpu_layers: number;
  vision_compatible: boolean;
  warnings: string[];
  rationale: string;
}

export interface InstalledBinaryManifest {
  release_tag: string;
  build_number: number | null;
  backend: LocalBackend;
  platform: string;
  executable_path: string;
  bin_dir: string;
  archive_name: string;
  archive_sha256: string | null;
  installed_at: string;
}

export interface InstalledModelManifest {
  model_id: string;
  display_name: string;
  architecture: string;
  supports_vision: boolean;
  repo_id: string;
  revision: string;
  gguf_filename: string;
  mmproj_filename: string;
  gguf_path: string;
  mmproj_path: string;
  gguf_bytes: number;
  mmproj_bytes: number;
  gguf_sha256: string;
  mmproj_sha256: string;
  installed_at: string;
}

export type LocalServerState =
  | { state: "stopped" }
  | { state: "starting" }
  | { state: "running" }
  | { state: "stopping" }
  | { state: "crashed"; message: string }
  | { state: "error"; message: string };

export interface ProcessStatusView {
  status: LocalServerState;
  pid: number | null;
  port: number | null;
  endpoint_url: string | null;
  model_id: string | null;
  logs: string[];
}

export interface LocalLlmProgressEvent {
  active: boolean;
  stage: string;
  file_name: string;
  file_index: number;
  total_files: number;
  downloaded_bytes: number;
  total_bytes: number | null;
  overall_percent: number;
  message: string;
}

export interface LocalLlmStatusSnapshot {
  settings: LocalLlmSettings;
  hardware: HardwareProfile;
  backend: BackendSelection;
  recommendations: ModelRecommendation[];
  installed_binary: InstalledBinaryManifest | null;
  installed_models: InstalledModelManifest[];
  server: ProcessStatusView;
  download_progress: LocalLlmProgressEvent | null;
  managed_endpoint_exists: boolean;
  data_root: string;
}

export interface LocalLlmInstallRequest {
  confirmed: boolean;
  model_id?: string | null;
  backend_override?: string | null;
  hf_mirror_base_url?: string | null;
  release_tag?: string | null;
  install_binary: boolean;
  install_model: boolean;
  force_reinstall_binary?: boolean;
}

export interface LocalLlmUninstallRequest {
  confirmed: boolean;
  remove_binaries: boolean;
  remove_models: boolean;
  remove_endpoint: boolean;
}

export interface LocalLlmUninstallResult {
  stopped_server: boolean;
  removed_binaries: boolean;
  removed_models: boolean;
  removed_endpoint: boolean;
  summary: string;
}
