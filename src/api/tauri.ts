import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentStateSnapshot,
  AppSettings,
  ApprovalDecision,
  CliPathStatus,
  DesktopObservation,
  DiagnosticLogEntry,
  DiscoveredLocalModel,
  EndpointConfig,
  EndpointExportBundle,
  EndpointTestResult,
  EndpointUpsertRequest,
  FileBackupRecord,
  LocalLlmInstallRequest,
  LocalLlmProgressEvent,
  LocalLlmSettings,
  LocalLlmStatusSnapshot,
  LocalLlmUninstallRequest,
  LocalLlmUninstallResult,
  MemoryItemRecord,
  MonitorInfo,
  OverlayUpdatePayload,
  SpeechSynthesisResult,
  StreamDeltaPayload,
  SystemDiagnostics,
  TaskCheckpointRecord,
  TaskEventRecord,
  TaskSessionRecord,
  TranscriptionResult,
  UpdateCheckResult,
  VaultEntryMetadata,
  VaultUpsertRequest,
  WindowInfo,
  WorkflowRecord,
} from "@/types";

export function formatError(err: unknown): string {
  if (typeof err === "string") return err;
  if (err && typeof err === "object") {
    const rec = err as Record<string, unknown>;
    if (typeof rec.message === "string") return rec.message;
  }
  return String(err);
}

export const api = {
  // Settings
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<AppSettings>("save_settings", { settings }),
  exportSettingsJson: () => invoke<string>("export_settings_json"),
  importSettingsJson: (bundleJson: string) =>
    invoke<AppSettings>("import_settings_json", { bundleJson }),
  setVoiceApiKey: (apiKey: string) =>
    invoke<boolean>("set_voice_api_key", { apiKey }),

  // Endpoints
  listEndpoints: () => invoke<EndpointConfig[]>("list_endpoints"),
  upsertEndpoint: (request: EndpointUpsertRequest) =>
    invoke<EndpointConfig>("upsert_endpoint", { request }),
  duplicateEndpoint: (endpointId: string) =>
    invoke<EndpointConfig>("duplicate_endpoint", { endpointId }),
  deleteEndpoint: (endpointId: string) =>
    invoke<void>("delete_endpoint", { endpointId }),
  setDefaultEndpoint: (endpointId: string) =>
    invoke<EndpointConfig>("set_default_endpoint", { endpointId }),
  exportEndpoints: () => invoke<EndpointExportBundle>("export_endpoints"),
  importEndpoints: (bundleJson: string) =>
    invoke<EndpointConfig[]>("import_endpoints", { bundleJson }),
  testEndpointConnection: (endpointId: string) =>
    invoke<EndpointTestResult>("test_endpoint_connection", { endpointId }),
  testEndpointVision: (endpointId: string) =>
    invoke<EndpointTestResult>("test_endpoint_vision", { endpointId }),
  fetchEndpointModels: (endpointId: string) =>
    invoke<string[]>("fetch_endpoint_models", { endpointId }),
  discoverLocalModels: () => invoke<DiscoveredLocalModel[]>("discover_local_models"),

  // Saved Workflows
  listWorkflows: () => invoke<WorkflowRecord[]>("list_workflows"),
  upsertWorkflow: (workflow: WorkflowRecord) =>
    invoke<WorkflowRecord>("upsert_workflow", { workflow }),
  deleteWorkflow: (workflowId: string) =>
    invoke<void>("delete_workflow", { workflowId }),
  exportWorkflowsJson: () => invoke<string>("export_workflows_json"),
  importWorkflowsJson: (bundleJson: string) =>
    invoke<WorkflowRecord[]>("import_workflows_json", { bundleJson }),
  runWorkflow: (workflowId: string, endpointOverride: string | null) =>
    invoke<string>("run_workflow", { workflowId, endpointOverride }),

  // Encrypted Credential Vault
  listVaultEntries: () => invoke<VaultEntryMetadata[]>("list_vault_entries"),
  upsertVaultEntry: (request: VaultUpsertRequest) =>
    invoke<VaultEntryMetadata>("upsert_vault_entry", { request }),
  deleteVaultEntry: (entryId: string) =>
    invoke<void>("delete_vault_entry", { entryId }),
  replyWithVaultSecret: (entryId: string) =>
    invoke<void>("reply_with_vault_secret", { entryId }),

  // Window Mode, Updates & Report Export
  setMiniMode: (enabled: boolean, expandedHeight?: number) =>
    invoke<void>("set_mini_mode", { enabled, expandedHeight }),
  checkForUpdates: () => invoke<UpdateCheckResult>("check_for_updates"),
  exportSessionMarkdown: (sessionId: string) =>
    invoke<string>("export_session_markdown", { sessionId }),
  exportSessionJson: (sessionId: string) =>
    invoke<string>("export_session_json", { sessionId }),

  // Local Agent Memory
  listMemories: () => invoke<MemoryItemRecord[]>("list_memories"),
  upsertMemory: (memory: MemoryItemRecord) =>
    invoke<MemoryItemRecord>("upsert_memory", { memory }),
  deleteMemory: (memoryId: string) =>
    invoke<boolean>("delete_memory", { memoryId }),

  // Perception
  getMonitors: () => invoke<MonitorInfo[]>("get_monitors"),
  getVisibleWindows: () => invoke<WindowInfo[]>("get_visible_windows"),
  captureDesktopPreview: (includeOcr = false) =>
    invoke<DesktopObservation>("capture_desktop_preview", { includeOcr }),

  // Agent Control
  getAgentState: () => invoke<AgentStateSnapshot>("get_agent_state"),
  startAgentTask: (
    instruction: string,
    endpointId: string | null,
    continueContext = false
  ) => invoke<string>("start_agent_task", { instruction, endpointId, continueContext }),
  stopAgentTask: () => invoke<void>("stop_agent_task"),
  pauseAgentTask: () => invoke<void>("pause_agent_task"),
  resumeAgentTask: () => invoke<void>("resume_agent_task"),
  stepOnceAgentTask: () => invoke<void>("step_once_agent_task"),
  resolveApproval: (approvalId: string, decision: ApprovalDecision) =>
    invoke<void>("resolve_approval", { approvalId, decision }),
  replyToAgent: (reply: string, isSensitive = false) =>
    invoke<void>("reply_to_agent", { reply, isSensitive }),
  injectUserGuidance: (message: string) =>
    invoke<void>("inject_user_guidance", { message }),
  enqueueAgentTask: (
    instruction: string,
    endpointId: string | null,
    continueContext = false
  ) => invoke<string>("enqueue_agent_task", { instruction, endpointId, continueContext }),
  removeQueuedTask: (queueId: string) =>
    invoke<boolean>("remove_queued_task", { queueId }),
  clearTaskQueue: () => invoke<void>("clear_task_queue"),

  // Voice
  transcribeVoice: (audioBase64: string, mimeType: string) =>
    invoke<TranscriptionResult>("transcribe_voice", { audioBase64, mimeType }),
  synthesizeVoice: (text: string) =>
    invoke<SpeechSynthesisResult>("synthesize_voice", { text }),
  interruptVoice: () => invoke<void>("interrupt_voice"),

  // History & Diagnostics
  listTaskSessions: (limit = 30) =>
    invoke<TaskSessionRecord[]>("list_task_sessions", { limit }),
  listSessionEvents: (sessionId: string) =>
    invoke<TaskEventRecord[]>("list_session_events", { sessionId }),
  listTaskCheckpoints: (sessionId: string) =>
    invoke<TaskCheckpointRecord[]>("list_task_checkpoints", { sessionId }),
  deleteTaskSession: (sessionId: string) =>
    invoke<boolean>("delete_task_session", { sessionId }),
  clearTaskHistory: () => invoke<void>("clear_task_history"),
  listFileBackups: (limit = 50) =>
    invoke<FileBackupRecord[]>("list_file_backups", { limit }),
  restoreFileBackup: (backupId: string) =>
    invoke<string>("restore_file_backup", { backupId }),
  deleteFileBackup: (backupId: string) =>
    invoke<boolean>("delete_file_backup", { backupId }),
  diffFileBackup: (backupId: string) =>
    invoke<string>("diff_file_backup", { backupId }),
  pruneFileBackups: (keep = 10) =>
    invoke<number>("prune_file_backups", { keep }),
  listDiagnosticLogs: (limit = 200, level?: string) =>
    invoke<DiagnosticLogEntry[]>("list_diagnostic_logs", { limit, level }),
  clearDiagnosticLogs: () => invoke<void>("clear_diagnostic_logs"),
  exportDiagnosticLogs: () => invoke<string>("export_diagnostic_logs"),
  getSystemDiagnostics: () => invoke<SystemDiagnostics>("get_system_diagnostics"),
  getCliPathStatus: () => invoke<CliPathStatus>("get_cli_path_status"),
  installCliPath: () => invoke<CliPathStatus>("install_cli_path"),
  uninstallCliPath: () => invoke<CliPathStatus>("uninstall_cli_path"),

  // Optional On-Demand Local LLM (llama.cpp)
  getLocalLlmStatus: () => invoke<LocalLlmStatusSnapshot>("get_local_llm_status"),
  detectLocalLlmHardware: () => invoke<LocalLlmStatusSnapshot>("detect_local_llm_hardware"),
  saveLocalLlmSettings: (localSettings: LocalLlmSettings) =>
    invoke<LocalLlmStatusSnapshot>("save_local_llm_settings", { localSettings }),
  installLocalLlm: (request: LocalLlmInstallRequest) =>
    invoke<LocalLlmStatusSnapshot>("install_local_llm", { request }),
  cancelLocalLlmDownload: () => invoke<boolean>("cancel_local_llm_download"),
  startLocalLlmServer: () => invoke<LocalLlmStatusSnapshot>("start_local_llm_server"),
  stopLocalLlmServer: () => invoke<LocalLlmStatusSnapshot>("stop_local_llm_server"),
  uninstallLocalLlm: (request: LocalLlmUninstallRequest) =>
    invoke<LocalLlmUninstallResult>("uninstall_local_llm", { request }),

  // Events
  onLocalLlmProgress: (cb: (payload: LocalLlmProgressEvent) => void): Promise<UnlistenFn> =>
    listen<LocalLlmProgressEvent>("local-llm://progress", (e) => cb(e.payload)),
  onAgentState: (cb: (payload: AgentStateSnapshot) => void): Promise<UnlistenFn> =>
    listen<AgentStateSnapshot>("agent://state", (e) => cb(e.payload)),
  onStreamDelta: (cb: (payload: StreamDeltaPayload) => void): Promise<UnlistenFn> =>
    listen<StreamDeltaPayload>("agent://stream", (e) => cb(e.payload)),
  onTaskEvent: (cb: (payload: TaskEventRecord) => void): Promise<UnlistenFn> =>
    listen<TaskEventRecord>("agent://event", (e) => cb(e.payload)),
  onObservation: (cb: (payload: DesktopObservation) => void): Promise<UnlistenFn> =>
    listen<DesktopObservation>("agent://observation", (e) => cb(e.payload)),
  onOverlayUpdate: (cb: (payload: OverlayUpdatePayload) => void): Promise<UnlistenFn> =>
    listen<OverlayUpdatePayload>("overlay://update", (e) => cb(e.payload)),
  onToggleMiniMode: (cb: () => void): Promise<UnlistenFn> =>
    listen("ui://toggle-mini-mode", () => cb()),
  onToggleVoice: (cb: () => void): Promise<UnlistenFn> =>
    listen("ui://toggle-voice", () => cb()),
};
