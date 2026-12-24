import React, { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Brain,
  CheckCircle2,
  Copy,
  Cpu,
  Download,
  Eye,
  FileTerminal,
  KeyRound,
  Keyboard,
  Lock,
  Mic,
  Palette,
  RefreshCw,
  RotateCcw,
  Shield,
  Sliders,
  Terminal,
  Trash2,
  Upload,
  Volume2,
  X,
} from "lucide-react";
import { api, formatError } from "@/api/tauri";
import { EndpointManager } from "@/components/EndpointManager";
import { MemoryManager } from "@/components/MemoryManager";
import { VaultManager } from "@/components/VaultManager";
import { listMicrophones, type AudioInputDevice } from "@/voice/voiceEngine";
import type {
  AppSettings,
  DiagnosticLogEntry,
  EndpointConfig,
  FileBackupRecord,
  MonitorInfo,
  SystemDiagnostics,
  UpdateCheckResult,
} from "@/types";

export type SettingsTab =
  | "endpoints"
  | "memory"
  | "vault"
  | "permissions"
  | "general"
  | "capture"
  | "voice"
  | "shortcuts"
  | "appearance"
  | "privacy"
  | "diagnostics";

interface SettingsModalProps {
  open: boolean;
  initialTab: SettingsTab;
  initialEndpointsSubTab?: "endpoints" | "local";
  settings: AppSettings;
  endpoints: EndpointConfig[];
  onClose: () => void;
  onSaveSettings: (next: AppSettings) => Promise<void>;
  onRefreshEndpoints: () => Promise<void>;
  onNotify: (msg: string, kind?: "info" | "success" | "error") => void;
  onTestSpeak: (sample: string, voiceSettings: AppSettings["voice"]) => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  initialTab,
  initialEndpointsSubTab = "endpoints",
  settings,
  endpoints,
  onClose,
  onSaveSettings,
  onRefreshEndpoints,
  onNotify,
  onTestSpeak,
}) => {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [monitors, setMonitors] = useState<MonitorInfo[]>([]);
  const [mics, setMics] = useState<AudioInputDevice[]>([]);
  const [voiceKeyInput, setVoiceKeyInput] = useState("");
  const [logs, setLogs] = useState<DiagnosticLogEntry[]>([]);
  const [logLevel, setLogLevel] = useState("ALL");
  const [diag, setDiag] = useState<SystemDiagnostics | null>(null);
  const [blockedInput, setBlockedInput] = useState("");
  const [allowedFsRootsInput, setAllowedFsRootsInput] = useState("");
  const [allowedWindowsInput, setAllowedWindowsInput] = useState("");
  const [customInstructionsInput, setCustomInstructionsInput] = useState("");
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [updatingCliPath, setUpdatingCliPath] = useState(false);
  const [fileBackups, setFileBackups] = useState<FileBackupRecord[]>([]);
  const [backupDiffs, setBackupDiffs] = useState<Record<string, string>>({});
  const [loadingDiffId, setLoadingDiffId] = useState<string | null>(null);
  const settingsImportRef = useRef<HTMLInputElement | null>(null);

  const handleToggleCliPath = async (install: boolean) => {
    setUpdatingCliPath(true);
    try {
      const nextStatus = install
        ? await api.installCliPath()
        : await api.uninstallCliPath();
      setDiag((prev) => (prev ? { ...prev, cli_path: nextStatus } : prev));
      onNotify(
        install
          ? `Added '${nextStatus.cli_dir}' to your user PATH. Open a new terminal to run 'skydive'.`
          : `Removed '${nextStatus.cli_dir}' from your user PATH.`,
        "success"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setUpdatingCliPath(false);
    }
  };

  const handleCheckUpdates = async () => {
    setCheckingUpdate(true);
    try {
      const res = await api.checkForUpdates();
      setUpdateInfo(res);
      onNotify(
        res.update_available
          ? `Open Skydive v${res.latest_version} is available!`
          : `You are on the latest version (v${res.current_version}).`,
        res.update_available ? "info" : "success"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setCheckingUpdate(false);
    }
  };

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab, open]);

  useEffect(() => {
    setDraft(settings);
    setBlockedInput(settings.observation.blocked_window_patterns.join("\n"));
    setAllowedFsRootsInput((settings.observation.allowed_fs_roots ?? []).join("\n"));
    setAllowedWindowsInput((settings.execution.allowed_window_patterns ?? []).join("\n"));
    setCustomInstructionsInput(settings.agent.custom_instructions ?? "");
  }, [settings]);

  useEffect(() => {
    if (!open) return;
    void api.getMonitors().then(setMonitors).catch(() => {});
    void listMicrophones().then(setMics);
    void api.getSystemDiagnostics().then(setDiag).catch(() => {});
    void api.listDiagnosticLogs(250, logLevel).then(setLogs).catch(() => {});
    void api
      .listFileBackups(50)
      .then((list) => {
        if (Array.isArray(list)) setFileBackups(list);
      })
      .catch(() => {});
  }, [open, logLevel]);

  const handleRestoreBackup = async (backupId: string) => {
    try {
      const msg = await api.restoreFileBackup(backupId);
      const list = await api.listFileBackups(50).catch(() => []);
      if (Array.isArray(list)) setFileBackups(list);
      onNotify(msg || "Restored workspace file backup.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleDeleteBackup = async (backupId: string) => {
    try {
      await api.deleteFileBackup(backupId);
      setFileBackups((prev) => prev.filter((b) => b.id !== backupId));
      setBackupDiffs((prev) => {
        const next = { ...prev };
        delete next[backupId];
        return next;
      });
      onNotify("Deleted backup snapshot.", "info");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleToggleBackupDiff = async (backupId: string) => {
    if (backupDiffs[backupId] !== undefined) {
      setBackupDiffs((prev) => {
        const next = { ...prev };
        delete next[backupId];
        return next;
      });
      return;
    }
    setLoadingDiffId(backupId);
    try {
      const diffText = await api.diffFileBackup(backupId);
      setBackupDiffs((prev) => ({ ...prev, [backupId]: diffText }));
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setLoadingDiffId(null);
    }
  };

  const handlePruneBackups = async (keep: number) => {
    try {
      const removed = await api.pruneFileBackups(keep);
      const list = await api.listFileBackups(50).catch(() => []);
      if (Array.isArray(list)) setFileBackups(list);
      setBackupDiffs({});
      onNotify(
        removed > 0
          ? `Pruned ${removed} old backup snapshot(s) (kept newest ${keep}).`
          : `All backups are already within the ${keep}-snapshot limit.`,
        removed > 0 ? "success" : "info"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  if (!open) return null;

  const commitSettings = async (next: AppSettings) => {
    setDraft(next);
    await onSaveSettings(next);
  };

  const handleSaveVoiceKey = async () => {
    try {
      const hasKey = await api.setVoiceApiKey(voiceKeyInput);
      setVoiceKeyInput("");
      setDraft({ ...draft, voice: { ...draft.voice, has_voice_api_key: hasKey } });
      onNotify(
        hasKey ? "Voice API key stored in OS Credential Store." : "Voice API key cleared.",
        "success"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleCopyLogs = async () => {
    try {
      const text = await api.exportDiagnosticLogs();
      await navigator.clipboard.writeText(text);
      onNotify("Copied redacted diagnostic logs to clipboard.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleCopyDiagnosticsBundle = async () => {
    try {
      const [sys, logText] = await Promise.all([
        api.getSystemDiagnostics(),
        api.exportDiagnosticLogs(),
      ]);
      const bundle = [
        "=== Open Skydive System Diagnostics ===",
        JSON.stringify(sys, null, 2),
        "",
        "=== Redacted Diagnostic Logs ===",
        logText,
      ].join("\n");
      await navigator.clipboard.writeText(bundle);
      onNotify("Copied full system diagnostics & redacted logs bundle.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleExportSettingsBackup = async () => {
    try {
      const json = await api.exportSettingsJson();
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "open-skydive-settings-backup.json";
      a.click();
      URL.revokeObjectURL(url);
      onNotify("Exported settings backup JSON (API keys & Vault secrets excluded).", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleImportSettingsBackup = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const imported = await api.importSettingsJson(text);
      setDraft(imported);
      await onSaveSettings(imported);
      onNotify("Restored settings from JSON backup.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      e.target.value = "";
    }
  };

  const handleClearHistory = async () => {
    try {
      await api.clearTaskHistory();
      onNotify("Cleared all local task history.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const navItems: Array<{ id: SettingsTab; label: string; icon: React.ReactNode }> = [
    { id: "endpoints", label: "AI Endpoints", icon: <Cpu size={15} /> },
    { id: "memory", label: "Agent Memory", icon: <Brain size={15} /> },
    { id: "vault", label: "Credential Vault", icon: <KeyRound size={15} /> },
    { id: "permissions", label: "Permissions & Safety", icon: <Shield size={15} /> },
    { id: "general", label: "General & Agent", icon: <Sliders size={15} /> },
    { id: "capture", label: "Capture & OCR", icon: <Eye size={15} /> },
    { id: "voice", label: "Voice", icon: <Mic size={15} /> },
    { id: "shortcuts", label: "Shortcuts", icon: <Keyboard size={15} /> },
    { id: "appearance", label: "Appearance", icon: <Palette size={15} /> },
    { id: "privacy", label: "Privacy", icon: <Lock size={15} /> },
    { id: "diagnostics", label: "Logs & Diagnostics", icon: <FileTerminal size={15} /> },
  ];

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label="Settings">
      <div className="modal-shell">
        <div className="modal-header">
          <span style={{ fontWeight: 650, fontSize: 15 }}>Open Skydive Settings</span>
          <button type="button" className="btn btn-icon btn-ghost" onClick={onClose} aria-label="Close settings">
            <X size={17} />
          </button>
        </div>

        <div className="settings-layout">
          <nav className="settings-nav" aria-label="Settings sections">
            {navItems.map((item) => (
              <button
                key={item.id}
                type="button"
                className={`nav-item ${tab === item.id ? "active" : ""}`}
                onClick={() => setTab(item.id)}
              >
                {item.icon}
                <span>{item.label}</span>
              </button>
            ))}
          </nav>

          <div className="settings-content">
            {tab === "endpoints" && (
              <EndpointManager
                endpoints={endpoints}
                initialSubTab={initialEndpointsSubTab}
                onRefresh={onRefreshEndpoints}
                onNotify={onNotify}
              />
            )}

            {tab === "memory" && <MemoryManager onNotify={onNotify} />}

            {tab === "vault" && <VaultManager onNotify={onNotify} />}

            {tab === "permissions" && (
              <>
                <div className="section-card">
                  <h3 className="section-title">Safety Profile Presets</h3>
                  <p className="section-desc">
                    Apply a balanced set of observation and execution guardrails in one click. Fine-tune individual toggles below anytime.
                  </p>
                  <div className="form-grid-3">
                    {(
                      [
                        {
                          id: "strict",
                          title: "Strict",
                          desc: "Confirm every action; app launch & workspace file tools disabled.",
                          apply: () => ({
                            ...draft,
                            observation: { ...draft.observation, allow_filesystem_read: false },
                            execution: {
                              ...draft.execution,
                              allow_mouse_control: true,
                              allow_keyboard_input: true,
                              allow_app_switching: true,
                              allow_app_launch: false,
                              allow_shell_commands: false,
                              allow_filesystem_write: false,
                              require_confirmation_for_consequential: true,
                              require_confirmation_for_all_actions: true,
                              require_confirmation_for_sensitive_windows: true,
                              require_confirmation_for_form_submit: true,
                              require_confirmation_for_file_deletion: true,
                            },
                          }),
                        },
                        {
                          id: "balanced",
                          title: "Balanced",
                          desc: "Recommended default: confirms consequential & sensitive actions.",
                          apply: () => ({
                            ...draft,
                            observation: { ...draft.observation, allow_filesystem_read: false },
                            execution: {
                              ...draft.execution,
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
                            },
                          }),
                        },
                        {
                          id: "power",
                          title: "Power User",
                          desc: "Enables app launch & sandboxed workspace read/write (still confirms writes & risky clicks).",
                          apply: () => ({
                            ...draft,
                            observation: { ...draft.observation, allow_filesystem_read: true },
                            execution: {
                              ...draft.execution,
                              allow_mouse_control: true,
                              allow_keyboard_input: true,
                              allow_app_switching: true,
                              allow_app_launch: true,
                              allow_shell_commands: false,
                              allow_filesystem_write: true,
                              require_confirmation_for_consequential: true,
                              require_confirmation_for_all_actions: false,
                              require_confirmation_for_sensitive_windows: true,
                              require_confirmation_for_form_submit: true,
                              require_confirmation_for_file_deletion: true,
                            },
                          }),
                        },
                      ] as const
                    ).map((preset) => (
                      <button
                        key={preset.id}
                        type="button"
                        className="btn"
                        style={{
                          flexDirection: "column",
                          alignItems: "flex-start",
                          textAlign: "left",
                          padding: "10px 12px",
                          height: "auto",
                          gap: 4,
                        }}
                        onClick={() => {
                          void commitSettings(preset.apply()).then(() =>
                            onNotify(`Applied '${preset.title}' Safety Profile.`, "success")
                          );
                        }}
                      >
                        <span style={{ fontWeight: 650, fontSize: 13 }}>{preset.title}</span>
                        <span style={{ fontSize: 11.5, color: "var(--text-secondary)", whiteSpace: "normal" }}>
                          {preset.desc}
                        </span>
                      </button>
                    ))}
                  </div>
                </div>

                <div className="section-card">
                  <h3 className="section-title">Observation Permissions (Read-Only)</h3>
                  <p className="section-desc">
                    Controls what desktop state Open Skydive is allowed to observe. Observation is strictly separated from action execution.
                  </p>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Desktop Screen Capture</span>
                      <span className="toggle-hint">Capture display frames for vision-capable models and preview.</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.allow_screen_capture}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: { ...draft.observation, allow_screen_capture: e.target.checked },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Windows UI Automation Inspection</span>
                      <span className="toggle-hint">Read semantic buttons, text inputs, and menus from the active window.</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.allow_uia_inspection}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: { ...draft.observation, allow_uia_inspection: e.target.checked },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Native Windows OCR</span>
                      <span className="toggle-hint">Extract on-screen text when UI Automation semantic data is incomplete.</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.allow_ocr}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: { ...draft.observation, allow_ocr: e.target.checked },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Redact Password Fields</span>
                      <span className="toggle-hint">Replace UIA password field values with [REDACTED_PASSWORD].</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.redact_password_fields}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: { ...draft.observation, redact_password_fields: e.target.checked },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Blur Sensitive Regions in Captured Screenshots</span>
                      <span className="toggle-hint">Pixel-blur detected password boxes, API keys, tokens, and card numbers before preview or AI upload.</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.blur_sensitive_regions_in_capture}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: {
                            ...draft.observation,
                            blur_sensitive_regions_in_capture: e.target.checked,
                          },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Blur Sensitive Fields on Desktop HUD &amp; Preview</span>
                      <span className="toggle-hint">Render frosted privacy shields over detected sensitive inputs during live runs.</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.blur_sensitive_in_overlay}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: {
                            ...draft.observation,
                            blur_sensitive_in_overlay: e.target.checked,
                          },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Auto-Mask Sensitive Clarification Replies</span>
                      <span className="toggle-hint">Blur and mask password/sudo/secret replies and redact them from Activity logs and SQLite history.</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.observation.mask_sensitive_replies}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: {
                            ...draft.observation,
                            mask_sensitive_replies: e.target.checked,
                          },
                        })
                      }
                    />
                  </div>
                  <div className="field">
                    <label>Sensitive Window Blocklist (one window title/process pattern per line)</label>
                    <textarea
                      className="textarea"
                      rows={3}
                      value={blockedInput}
                      onChange={(e) => setBlockedInput(e.target.value)}
                      onBlur={() =>
                        void commitSettings({
                          ...draft,
                          observation: {
                            ...draft.observation,
                            blocked_window_patterns: blockedInput
                              .split("\n")
                              .map((s) => s.trim())
                              .filter(Boolean),
                          },
                        })
                      }
                    />
                  </div>
                  <div className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">Allow Sandboxed Read-Only Workspace File Inspection</span>
                      <span className="toggle-hint">Opt-in read-only folder listing and UTF-8 text file reading (8 KB cap, auto-redacts API keys, always blocks .ssh/.env/.pem/keys).</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={Boolean(draft.observation.allow_filesystem_read)}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          observation: {
                            ...draft.observation,
                            allow_filesystem_read: e.target.checked,
                          },
                        })
                      }
                    />
                  </div>
                  {draft.observation.allow_filesystem_read && (
                    <div className="field">
                      <label>Allowed Workspace Folder Roots (Optional — one absolute folder path per line)</label>
                      <textarea
                        className="textarea"
                        rows={2}
                        placeholder="e.g., C:\Users\Me\Projects&#10;Leave empty to allow any non-sensitive folder"
                        value={allowedFsRootsInput}
                        onChange={(e) => setAllowedFsRootsInput(e.target.value)}
                        onBlur={() =>
                          void commitSettings({
                            ...draft,
                            observation: {
                              ...draft.observation,
                              allowed_fs_roots: allowedFsRootsInput
                                .split("\n")
                                .map((s) => s.trim())
                                .filter(Boolean),
                            },
                          })
                        }
                      />
                    </div>
                  )}
                </div>

                <div className="section-card">
                  <h3 className="section-title">Execution Permissions &amp; Confirmation Gates</h3>
                  <p className="section-desc">
                    Controls which actions the agent can perform on your Windows desktop and when explicit confirmation is required.
                  </p>
                  {(
                    [
                      ["allow_mouse_control", "Allow Mouse Control", "Move cursor, click, drag, and scroll."],
                      ["allow_keyboard_input", "Allow Keyboard Input", "Type text and press keyboard shortcuts."],
                      ["allow_app_switching", "Allow Window Switching", "Focus and bring open applications to foreground."],
                      ["allow_app_launch", "Allow Launching Applications", "Launch desktop apps (requires confirmation when enabled)."],
                      ["allow_filesystem_write", "Allow Workspace File Writing (Sandboxed, Approval-Gated)", "Create/update UTF-8 text files strictly inside Allowed Folder Roots (always prompts for approval)."],
                      ["allow_shell_commands", "Allow Shell / Script Executables", "Off by default. Even when enabled, shell commands ALWAYS require explicit per-action approval."],
                      ["require_confirmation_for_consequential", "Confirm Consequential Actions", "Pause before Send, Submit, Delete, Purchase, Uninstall, or App Launch."],
                      ["require_confirmation_for_form_submit", "Confirm Form Submits & Sending Messages", "Ask before pressing Enter / Ctrl+Enter in mail, chat, or forms."],
                      ["require_confirmation_for_file_deletion", "Confirm File Deletion Actions", "Ask before Delete or Shift+Delete actions."],
                      ["require_confirmation_for_sensitive_windows", "Confirm Actions in Sensitive Windows", "Ask before mutating terminals, email, chat, banking, or credential tools."],
                      ["require_confirmation_for_all_actions", "Strict Mode: Confirm Every Action", "Require manual approval before every single desktop action."],
                    ] as const
                  ).map(([key, label, hint]) => (
                    <div key={key} className="toggle-row">
                      <div className="toggle-info">
                        <span className="toggle-label">{label}</span>
                        <span className="toggle-hint">{hint}</span>
                      </div>
                      <input
                        type="checkbox"
                        checked={Boolean(draft.execution[key])}
                        onChange={(e) =>
                          void commitSettings({
                            ...draft,
                            execution: { ...draft.execution, [key]: e.target.checked },
                          })
                        }
                      />
                    </div>
                  ))}
                  <div className="field" style={{ marginTop: 8 }}>
                    <label>Window Scope Allowlist (Optional — one window title or process per line)</label>
                    <textarea
                      className="textarea"
                      rows={2}
                      placeholder="Leave empty for any non-blocked window. Example:&#10;Chrome&#10;Visual Studio Code"
                      value={allowedWindowsInput}
                      onChange={(e) => setAllowedWindowsInput(e.target.value)}
                      onBlur={() =>
                        void commitSettings({
                          ...draft,
                          execution: {
                            ...draft.execution,
                            allowed_window_patterns: allowedWindowsInput
                              .split("\n")
                              .map((s) => s.trim())
                              .filter(Boolean),
                          },
                        })
                      }
                    />
                    <span className="toggle-hint">
                      When non-empty, mutating actions inside any foreground app outside this list require explicit confirmation.
                    </span>
                  </div>
                </div>
              </>
            )}

            {tab === "general" && (
              <div className="section-card">
                <h3 className="section-title">General &amp; Agent Orchestration</h3>
                <div className="form-grid-3">
                  <div className="field">
                    <label>Max Steps Per Task</label>
                    <input
                      className="input"
                      type="number"
                      min={1}
                      max={100}
                      value={draft.agent.max_steps_per_task}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          agent: { ...draft.agent, max_steps_per_task: Number(e.target.value) || 25 },
                        })
                      }
                    />
                  </div>
                  <div className="field">
                    <label>Token Budget Cap (Optional)</label>
                    <input
                      className="input"
                      type="number"
                      min={0}
                      step={5000}
                      placeholder="Unlimited"
                      aria-label="Max token budget per task"
                      value={draft.agent.max_tokens_per_task ?? ""}
                      onChange={(e) => {
                        const raw = e.target.value.trim();
                        const parsed = raw === "" ? null : Math.max(0, Number(raw) || 0);
                        void commitSettings({
                          ...draft,
                          agent: {
                            ...draft.agent,
                            max_tokens_per_task: parsed && parsed > 0 ? parsed : null,
                          },
                        });
                      }}
                    />
                  </div>
                  <div className="field">
                    <label>Cost Budget Cap ($ USD, Optional)</label>
                    <input
                      className="input"
                      type="number"
                      min={0}
                      step="0.05"
                      placeholder="Unlimited"
                      aria-label="Max USD cost budget per task"
                      value={draft.agent.max_cost_usd_per_task ?? ""}
                      onChange={(e) => {
                        const raw = e.target.value.trim();
                        const parsed = raw === "" ? null : Math.max(0, Number(raw) || 0);
                        void commitSettings({
                          ...draft,
                          agent: {
                            ...draft.agent,
                            max_cost_usd_per_task: parsed && parsed > 0 ? parsed : null,
                          },
                        });
                      }}
                    />
                  </div>
                  <div className="field">
                    <label>UI Settle Delay After Action (ms)</label>
                    <input
                      className="input"
                      type="number"
                      min={100}
                      max={5000}
                      value={draft.agent.action_settle_delay_ms}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          agent: {
                            ...draft.agent,
                            action_settle_delay_ms: Number(e.target.value) || 650,
                          },
                        })
                      }
                    />
                  </div>
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Prefer Windows UI Automation over Raw Coordinates</span>
                    <span className="toggle-hint">Invoke buttons and set edit values semantically when reliable UIA patterns exist.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.agent.prefer_uia_over_coordinates}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: { ...draft.agent, prefer_uia_over_coordinates: e.target.checked },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Smooth Cursor Movement</span>
                    <span className="toggle-hint">Glide cursor smoothly so you can follow every action visually.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.agent.smooth_cursor_movement}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: { ...draft.agent, smooth_cursor_movement: e.target.checked },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Stream Model Responses</span>
                    <span className="toggle-hint">Display live token deltas while the model plans (when supported by endpoint).</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.agent.stream_responses}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: { ...draft.agent, stream_responses: e.target.checked },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Auto-Hide Open Skydive Window During Capture</span>
                    <span className="toggle-hint">Briefly hides Open Skydive while capturing screenshots so single-monitor setups see cleanly underneath.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.agent.auto_hide_window_during_capture}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: {
                          ...draft.agent,
                          auto_hide_window_during_capture: e.target.checked,
                        },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Dry-Run / Simulation Mode</span>
                    <span className="toggle-hint">Observe desktop, plan with AI, and validate safety gates without moving your mouse or sending keystrokes.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={Boolean(draft.agent.dry_run_mode)}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: {
                          ...draft.agent,
                          dry_run_mode: e.target.checked,
                        },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Step-by-Step Debugging Mode</span>
                    <span className="toggle-hint">Automatically pause after every AI step so you can inspect results and click Step Once or Resume.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={Boolean(draft.agent.step_by_step_mode)}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: {
                          ...draft.agent,
                          step_by_step_mode: e.target.checked,
                        },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Top-Left Corner Emergency Failsafe</span>
                    <span className="toggle-hint">Slamming your mouse cursor into the top-left corner of your desktop immediately halts active agent runs.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.agent.corner_failsafe_enabled !== false}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: {
                          ...draft.agent,
                          corner_failsafe_enabled: e.target.checked,
                        },
                      })
                    }
                  />
                </div>
                <div className="field" style={{ marginTop: 6 }}>
                  <label>Automatic Fallback Endpoint (Optional Failover)</label>
                  <select
                    className="select"
                    aria-label="Fallback AI endpoint"
                    value={draft.agent.fallback_endpoint_id ?? ""}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        agent: {
                          ...draft.agent,
                          fallback_endpoint_id: e.target.value || null,
                        },
                      })
                    }
                  >
                    <option value="">None (Disabled)</option>
                    {endpoints.map((ep) => (
                      <option key={ep.id} value={ep.id}>
                        {ep.display_name} ({ep.model_id})
                      </option>
                    ))}
                  </select>
                  <span className="toggle-hint">
                    If the active endpoint fails mid-task (e.g., rate limit or server error), Open Skydive automatically fails over to this endpoint.
                  </span>
                </div>
                <div className="field" style={{ marginTop: 8 }}>
                  <label>Persistent Custom Agent Instructions (Optional)</label>
                  <textarea
                    className="textarea"
                    rows={3}
                    placeholder="e.g., Prefer Chrome over Edge, use keyboard shortcuts when possible, keep summaries concise…"
                    value={customInstructionsInput}
                    onChange={(e) => setCustomInstructionsInput(e.target.value)}
                    onBlur={() =>
                      void commitSettings({
                        ...draft,
                        agent: {
                          ...draft.agent,
                          custom_instructions: customInstructionsInput.trim(),
                        },
                      })
                    }
                  />
                  <span className="toggle-hint">
                    Appended to every task as user preferences (cannot override system safety rules or confirmation gates).
                  </span>
                </div>
              </div>
            )}

            {tab === "capture" && (
              <div className="section-card">
                <h3 className="section-title">Screen Capture, Multi-Monitor &amp; OCR</h3>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Set-of-Mark (SoM) Visual Element Tags on Screenshots</span>
                    <span className="toggle-hint">Paint numbered [e1], [e2] bounding boxes directly onto vision frames for higher click accuracy (strictly skips blurred sensitive areas).</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.capture.annotate_screenshots_with_som !== false}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        capture: {
                          ...draft.capture,
                          annotate_screenshots_with_som: e.target.checked,
                        },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Capture Entire Virtual Desktop (All Monitors)</span>
                    <span className="toggle-hint">Combine all attached monitors into one observation frame.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.capture.capture_all_monitors}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        capture: { ...draft.capture, capture_all_monitors: e.target.checked },
                      })
                    }
                  />
                </div>

                <div className="form-grid-2">
                  <div className="field">
                    <label>Target Display</label>
                    <select
                      className="select"
                      disabled={draft.capture.capture_all_monitors}
                      value={draft.capture.target_monitor_id ?? ""}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: {
                            ...draft.capture,
                            target_monitor_id: e.target.value || null,
                          },
                        })
                      }
                    >
                      <option value="">Primary Display (Auto)</option>
                      {monitors.map((m) => (
                        <option key={m.id} value={m.id}>
                          {m.name} — {m.width}×{m.height} ({Math.round(m.scale_factor * 100)}% DPI)
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="field">
                    <label>OCR Language</label>
                    <select
                      className="select"
                      value={draft.capture.ocr_language ?? ""}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: { ...draft.capture, ocr_language: e.target.value || null },
                        })
                      }
                    >
                      <option value="">Windows User Profile Default</option>
                      {(diag?.ocr_languages ?? []).map((lang) => (
                        <option key={lang} value={lang}>
                          {lang}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                <div className="form-grid-3">
                  <div className="field">
                    <label>Max Screenshot Dimension (px)</label>
                    <input
                      className="input"
                      type="number"
                      min={480}
                      max={3840}
                      value={draft.capture.max_image_dimension}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: {
                            ...draft.capture,
                            max_image_dimension: Number(e.target.value) || 1280,
                          },
                        })
                      }
                    />
                  </div>
                  <div className="field">
                    <label>Image Encoding</label>
                    <select
                      className="select"
                      value={draft.capture.image_format}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: { ...draft.capture, image_format: e.target.value },
                        })
                      }
                    >
                      <option value="jpeg">JPEG (Compact, faster upload)</option>
                      <option value="png">PNG (Lossless crisp text)</option>
                    </select>
                  </div>
                  <div className="field">
                    <label>JPEG Quality ({draft.capture.jpeg_quality}%)</label>
                    <input
                      type="range"
                      min={40}
                      max={95}
                      value={draft.capture.jpeg_quality}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: { ...draft.capture, jpeg_quality: Number(e.target.value) },
                        })
                      }
                    />
                  </div>
                </div>

                <div className="form-grid-2">
                  <div className="field">
                    <label>Max UIA Elements Inspected</label>
                    <input
                      className="input"
                      type="number"
                      min={20}
                      max={600}
                      value={draft.capture.max_uia_elements}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: { ...draft.capture, max_uia_elements: Number(e.target.value) || 220 },
                        })
                      }
                    />
                  </div>
                  <div className="field">
                    <label>UIA Tree Max Depth</label>
                    <input
                      className="input"
                      type="number"
                      min={3}
                      max={20}
                      value={draft.capture.uia_max_depth}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          capture: { ...draft.capture, uia_max_depth: Number(e.target.value) || 10 },
                        })
                      }
                    />
                  </div>
                </div>
              </div>
            )}

            {tab === "voice" && (
              <div className="section-card">
                <h3 className="section-title">Modular Voice Interaction (STT &amp; TTS)</h3>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Enable Voice Input</span>
                    <span className="toggle-hint">Switch seamlessly between voice and text commands during a session.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.voice.enabled}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        voice: { ...draft.voice, enabled: e.target.checked },
                      })
                    }
                  />
                </div>

                <div className="form-grid-2">
                  <div className="field">
                    <label>Microphone Device</label>
                    <select
                      className="select"
                      value={draft.voice.microphone_device_id ?? ""}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          voice: { ...draft.voice, microphone_device_id: e.target.value || null },
                        })
                      }
                    >
                      <option value="">System Default Microphone</option>
                      {mics.map((m) => (
                        <option key={m.deviceId} value={m.deviceId}>
                          {m.label}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="field">
                    <label>Voice Trigger Mode</label>
                    <select
                      className="select"
                      value={draft.voice.input_mode}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          voice: { ...draft.voice, input_mode: e.target.value },
                        })
                      }
                    >
                      <option value="push_to_talk">Push-to-Talk (Hold Mic Button)</option>
                      <option value="vad">Voice Activity Detection (Auto-Stop on Silence)</option>
                    </select>
                  </div>
                </div>

                {draft.voice.input_mode === "vad" && (
                  <div className="form-grid-2">
                    <div className="field">
                      <label>VAD Sensitivity Threshold ({draft.voice.vad_threshold.toFixed(2)})</label>
                      <input
                        type="range"
                        min={0.01}
                        max={0.2}
                        step={0.01}
                        value={draft.voice.vad_threshold}
                        onChange={(e) =>
                          void commitSettings({
                            ...draft,
                            voice: { ...draft.voice, vad_threshold: Number(e.target.value) },
                          })
                        }
                      />
                    </div>
                    <div className="field">
                      <label>Silence Auto-Stop Delay (ms)</label>
                      <input
                        className="input"
                        type="number"
                        min={400}
                        max={4000}
                        value={draft.voice.vad_silence_ms}
                        onChange={(e) =>
                          void commitSettings({
                            ...draft,
                            voice: { ...draft.voice, vad_silence_ms: Number(e.target.value) || 1200 },
                          })
                        }
                      />
                    </div>
                  </div>
                )}

                <div className="form-grid-2">
                  <div className="field">
                    <label>Speech-to-Text (STT) Provider</label>
                    <select
                      className="select"
                      value={draft.voice.stt_provider}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          voice: { ...draft.voice, stt_provider: e.target.value },
                        })
                      }
                    >
                      <option value="browser_speech">WebView Speech Recognition (Zero Config)</option>
                      <option value="custom_endpoint">Custom OpenAI-Compatible Endpoint (Whisper / Local)</option>
                    </select>
                  </div>
                  <div className="field">
                    <label>Language Tag</label>
                    <input
                      className="input"
                      value={draft.voice.stt_language}
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          voice: { ...draft.voice, stt_language: e.target.value },
                        })
                      }
                      placeholder="en-US"
                    />
                  </div>
                </div>

                {draft.voice.stt_provider === "custom_endpoint" && (
                  <div className="form-grid-3">
                    <div className="field">
                      <label>STT Base URL</label>
                      <input
                        className="input"
                        value={draft.voice.stt_base_url}
                        onChange={(e) =>
                          void commitSettings({
                            ...draft,
                            voice: { ...draft.voice, stt_base_url: e.target.value },
                          })
                        }
                        placeholder="http://localhost:8000/v1"
                      />
                    </div>
                    <div className="field">
                      <label>STT Path</label>
                      <input
                        className="input"
                        value={draft.voice.stt_api_path}
                        onChange={(e) =>
                          void commitSettings({
                            ...draft,
                            voice: { ...draft.voice, stt_api_path: e.target.value },
                          })
                        }
                      />
                    </div>
                    <div className="field">
                      <label>STT Model ID</label>
                      <input
                        className="input"
                        value={draft.voice.stt_model}
                        onChange={(e) =>
                          void commitSettings({
                            ...draft,
                            voice: { ...draft.voice, stt_model: e.target.value },
                          })
                        }
                        placeholder="whisper-1"
                      />
                    </div>
                  </div>
                )}

                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Enable Text-to-Speech (TTS) Summaries</span>
                    <span className="toggle-hint">Read final agent summaries aloud when a task finishes.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.voice.tts_enabled}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        voice: { ...draft.voice, tts_enabled: e.target.checked },
                      })
                    }
                  />
                </div>

                {draft.voice.tts_enabled && (
                  <>
                    <div className="form-grid-2">
                      <div className="field">
                        <label>TTS Provider</label>
                        <select
                          className="select"
                          value={draft.voice.tts_provider}
                          onChange={(e) =>
                            void commitSettings({
                              ...draft,
                              voice: { ...draft.voice, tts_provider: e.target.value },
                            })
                          }
                        >
                          <option value="windows_speech">Windows Built-in Speech Synthesis</option>
                          <option value="custom_endpoint">Custom OpenAI-Compatible /audio/speech</option>
                        </select>
                      </div>
                      <div className="field">
                        <label>Speech Rate ({draft.voice.tts_rate.toFixed(1)}×)</label>
                        <input
                          type="range"
                          min={0.6}
                          max={1.8}
                          step={0.1}
                          value={draft.voice.tts_rate}
                          onChange={(e) =>
                            void commitSettings({
                              ...draft,
                              voice: { ...draft.voice, tts_rate: Number(e.target.value) },
                            })
                          }
                        />
                      </div>
                    </div>

                    {draft.voice.tts_provider === "custom_endpoint" && (
                      <div className="form-grid-3">
                        <div className="field">
                          <label>TTS Base URL</label>
                          <input
                            className="input"
                            value={draft.voice.tts_base_url}
                            onChange={(e) =>
                              void commitSettings({
                                ...draft,
                                voice: { ...draft.voice, tts_base_url: e.target.value },
                              })
                            }
                          />
                        </div>
                        <div className="field">
                          <label>TTS Model</label>
                          <input
                            className="input"
                            value={draft.voice.tts_model}
                            onChange={(e) =>
                              void commitSettings({
                                ...draft,
                                voice: { ...draft.voice, tts_model: e.target.value },
                              })
                            }
                            placeholder="tts-1"
                          />
                        </div>
                        <div className="field">
                          <label>TTS Voice</label>
                          <input
                            className="input"
                            value={draft.voice.tts_voice}
                            onChange={(e) =>
                              void commitSettings({
                                ...draft,
                                voice: { ...draft.voice, tts_voice: e.target.value },
                              })
                            }
                            placeholder="alloy"
                          />
                        </div>
                      </div>
                    )}

                    <div>
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() =>
                          onTestSpeak("Open Skydive voice output is ready.", draft.voice)
                        }
                      >
                        <Volume2 size={13} /> Test Speech Output
                      </button>
                    </div>
                  </>
                )}

                <div className="field">
                  <label>
                    Voice API Key (optional, for custom STT/TTS endpoints){" "}
                    {draft.voice.has_voice_api_key && (
                      <span className="badge badge-success">Stored securely</span>
                    )}
                  </label>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      className="input"
                      type="password"
                      value={voiceKeyInput}
                      onChange={(e) => setVoiceKeyInput(e.target.value)}
                      placeholder="Enter new voice API key or leave blank to clear"
                    />
                    <button type="button" className="btn btn-sm" onClick={handleSaveVoiceKey}>
                      Save Key
                    </button>
                  </div>
                </div>
              </div>
            )}

            {tab === "shortcuts" && (
              <div className="section-card">
                <h3 className="section-title">Keyboard Shortcuts</h3>
                <p className="section-desc">
                  Global shortcuts work even when Open Skydive is in the background. Avoid OS-reserved combinations like Ctrl+Shift+Esc.
                </p>
                <div className="form-grid-3">
                  <div className="field">
                    <label>Global Emergency Stop Shortcut</label>
                    <input
                      className="input"
                      value={draft.shortcuts.global_stop_shortcut}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          shortcuts: { ...draft.shortcuts, global_stop_shortcut: e.target.value },
                        })
                      }
                      onBlur={() => void commitSettings(draft)}
                    />
                  </div>
                  <div className="field">
                    <label>Focus / Toggle Window</label>
                    <input
                      className="input"
                      value={draft.shortcuts.toggle_window_shortcut}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          shortcuts: { ...draft.shortcuts, toggle_window_shortcut: e.target.value },
                        })
                      }
                      onBlur={() => void commitSettings(draft)}
                    />
                  </div>
                  <div className="field">
                    <label>Global Voice Toggle Shortcut</label>
                    <input
                      className="input"
                      value={draft.shortcuts.push_to_talk_shortcut}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          shortcuts: { ...draft.shortcuts, push_to_talk_shortcut: e.target.value },
                        })
                      }
                      onBlur={() => void commitSettings(draft)}
                    />
                  </div>
                </div>

                <div style={{ marginTop: 6 }}>
                  <div style={{ fontWeight: 600, fontSize: 12.5, marginBottom: 6 }}>
                    In-App Quick Shortcuts
                  </div>
                  <div style={{ display: "grid", gridTemplateColumns: "repeat(2, minmax(0, 1fr))", gap: 6, fontSize: 12, color: "var(--text-secondary)" }}>
                    <div><span className="badge badge-neutral">Ctrl+K</span> Focus Command Bar</div>
                    <div><span className="badge badge-neutral">Ctrl+P</span> Open Command Palette</div>
                    <div><span className="badge badge-neutral">Ctrl+M</span> Toggle Mini Command Bar</div>
                    <div><span className="badge badge-neutral">Ctrl+B</span> Toggle Privacy Blur Mode</div>
                    <div><span className="badge badge-neutral">Ctrl+,</span> Open Settings</div>
                    <div><span className="badge badge-neutral">Alt+↑ / ↓</span> Recall Prompt History</div>
                    <div><span className="badge badge-neutral">/dry /step /queue</span> Inline Slash Commands</div>
                    <div><span className="badge badge-neutral">Esc</span> Stop Active Task (when focused)</div>
                  </div>
                </div>
              </div>
            )}

            {tab === "appearance" && (
              <div className="section-card">
                <h3 className="section-title">Appearance &amp; Visual Annotations</h3>
                <div className="field">
                  <label>Theme</label>
                  <div style={{ display: "flex", gap: 8 }}>
                    {(["dark", "light", "system"] as const).map((t) => (
                      <button
                        key={t}
                        type="button"
                        className={`btn ${draft.appearance.theme === t ? "btn-primary" : ""}`}
                        onClick={() =>
                          void commitSettings({
                            ...draft,
                            appearance: { ...draft.appearance, theme: t },
                          })
                        }
                      >
                        {t[0].toUpperCase() + t.slice(1)}
                      </button>
                    ))}
                  </div>
                </div>

                {(
                  [
                    ["show_desktop_overlay", "Desktop HUD Overlay", "Show click-through target reticles and status pill on your desktop while running."],
                    ["highlight_ui_elements", "Highlight Detected UI Elements", "Draw subtle outlines around semantic Windows UI Automation controls."],
                    ["show_cursor_annotations", "Show Cursor Target Annotations", "Animate crosshair and click ripples on interaction targets."],
                    ["play_attention_chimes", "Play Soft Attention Sound Chimes", "Play a subtle audio chime when confirmation, user reply, or task completion occurs."],
                    ["compact_mode", "Compact Layout", "Tighter padding for smaller screens or side-by-side workflows."],
                    ["reduce_motion", "Reduce Motion", "Minimize animations and transitions."],
                  ] as const
                ).map(([key, label, hint]) => (
                  <div key={key} className="toggle-row">
                    <div className="toggle-info">
                      <span className="toggle-label">{label}</span>
                      <span className="toggle-hint">{hint}</span>
                    </div>
                    <input
                      type="checkbox"
                      checked={
                        key === "play_attention_chimes"
                          ? draft.appearance.play_attention_chimes !== false
                          : Boolean(draft.appearance[key])
                      }
                      onChange={(e) =>
                        void commitSettings({
                          ...draft,
                          appearance: { ...draft.appearance, [key]: e.target.checked },
                        })
                      }
                    />
                  </div>
                ))}
              </div>
            )}

            {tab === "privacy" && (
              <div className="section-card">
                <h3 className="section-title">Privacy &amp; Local Data</h3>
                <p className="section-desc">
                  Open Skydive collects zero telemetry. All settings and optional session history are stored locally in SQLite on your machine.
                </p>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Privacy Blur Mode (Screen-Share / Recording Safe)</span>
                    <span className="toggle-hint">Blurs desktop preview, OCR text, streaming output, activity details, and clarification inputs across the UI.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.privacy.privacy_blur_mode}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        privacy: { ...draft.privacy, privacy_blur_mode: e.target.checked },
                      })
                    }
                  />
                </div>
                <div className="toggle-row">
                  <div className="toggle-info">
                    <span className="toggle-label">Save Local Task History</span>
                    <span className="toggle-hint">Record past instructions and action logs locally in SQLite.</span>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.privacy.save_task_history}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        privacy: { ...draft.privacy, save_task_history: e.target.checked },
                      })
                    }
                  />
                </div>
                <div className="field" style={{ maxWidth: 280 }}>
                  <label>Max Retained History Sessions (auto-pruned)</label>
                  <input
                    className="input"
                    type="number"
                    min={5}
                    max={5000}
                    value={draft.privacy.max_history_sessions}
                    onChange={(e) =>
                      void commitSettings({
                        ...draft,
                        privacy: {
                          ...draft.privacy,
                          max_history_sessions: Math.max(5, Number(e.target.value) || 100),
                        },
                      })
                    }
                  />
                </div>
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => void handleExportSettingsBackup()}
                  >
                    <Download size={13} /> Export Settings Backup
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => settingsImportRef.current?.click()}
                  >
                    <Upload size={13} /> Import Settings Backup
                  </button>
                  <input
                    ref={settingsImportRef}
                    type="file"
                    accept="application/json,.json"
                    style={{ display: "none" }}
                    onChange={(e) => void handleImportSettingsBackup(e)}
                  />
                  <button type="button" className="btn btn-danger btn-sm" onClick={handleClearHistory}>
                    <Trash2 size={13} /> Clear All Task History
                  </button>
                </div>

                <div
                  className="section-card"
                  style={{ marginTop: 10, padding: 12 }}
                  aria-label="Workspace File Backups and Rollback"
                >
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                    <div>
                      <div style={{ fontWeight: 650, fontSize: 13 }}>
                        Workspace File Backups &amp; 1-Click Rollback ({fileBackups.length})
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                        Automatic local snapshots captured before agent overwrites, appends, or archive-deletes.
                      </div>
                    </div>
                    {fileBackups.length > 0 && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        aria-label="Prune old backups keeping 10"
                        onClick={() => void handlePruneBackups(10)}
                        title="Keep the 10 newest workspace backup snapshots and delete older ones"
                      >
                        <Trash2 size={12} /> Prune (Keep 10)
                      </button>
                    )}
                  </div>
                  {fileBackups.length === 0 ? (
                    <div style={{ fontSize: 12, color: "var(--text-muted)", paddingTop: 6 }}>
                      No workspace file backups recorded yet.
                    </div>
                  ) : (
                    <div style={{ display: "flex", flexDirection: "column", gap: 6, marginTop: 6 }}>
                      {fileBackups.map((bak) => (
                        <div
                          key={bak.id}
                          style={{
                            display: "flex",
                            flexDirection: "column",
                            gap: 6,
                            padding: "6px 8px",
                            borderRadius: 6,
                            background: "var(--bg-input)",
                            fontSize: 12,
                          }}
                        >
                          <div
                            style={{
                              display: "flex",
                              alignItems: "center",
                              justifyContent: "space-between",
                              gap: 8,
                            }}
                          >
                            <div style={{ minWidth: 0, flex: 1 }}>
                              <div style={{ fontFamily: "var(--font-mono)", fontSize: 11.5, wordBreak: "break-all" }}>
                                {bak.original_path}
                              </div>
                              <div style={{ display: "flex", gap: 6, flexWrap: "wrap", marginTop: 2, fontSize: 11, color: "var(--text-muted)" }}>
                                <span className="badge badge-neutral">{bak.operation}</span>
                                <span>{bak.byte_size.toLocaleString()} B</span>
                                {bak.restored && <span className="badge badge-success">Restored</span>}
                              </div>
                            </div>
                            <div style={{ display: "flex", gap: 4, flexShrink: 0 }}>
                              <button
                                type="button"
                                className="btn btn-sm"
                                aria-label={`Diff backup ${bak.id}`}
                                disabled={loadingDiffId === bak.id}
                                onClick={() => void handleToggleBackupDiff(bak.id)}
                                title="Preview secret-redacted line diff between backup and live file"
                              >
                                <Eye size={12} /> {backupDiffs[bak.id] !== undefined ? "Hide Diff" : "Diff"}
                              </button>
                              <button
                                type="button"
                                className="btn btn-primary btn-sm"
                                aria-label={`Restore backup ${bak.id}`}
                                onClick={() => void handleRestoreBackup(bak.id)}
                              >
                                <RotateCcw size={12} /> Restore
                              </button>
                              <button
                                type="button"
                                className="btn btn-sm btn-ghost"
                                aria-label={`Delete backup ${bak.id}`}
                                onClick={() => void handleDeleteBackup(bak.id)}
                              >
                                <Trash2 size={12} />
                              </button>
                            </div>
                          </div>
                          {backupDiffs[bak.id] !== undefined && (
                            <pre
                              data-testid="backup-diff-preview"
                              style={{
                                margin: 0,
                                padding: 8,
                                borderRadius: 6,
                                background: "var(--bg-elevated)",
                                border: "1px solid var(--border)",
                                fontFamily: "var(--font-mono)",
                                fontSize: 11,
                                maxHeight: 200,
                                overflow: "auto",
                                whiteSpace: "pre-wrap",
                                wordBreak: "break-word",
                              }}
                            >
                              {backupDiffs[bak.id]}
                            </pre>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {tab === "diagnostics" && (
              <div className="section-card">
                <h3 className="section-title">Logs &amp; System Diagnostics</h3>
                {diag && (
                  <div className="form-grid-3">
                    <div className="section-card" style={{ padding: 10 }}>
                      <div style={{ fontSize: 11, color: "var(--text-muted)" }}>Application</div>
                      <div style={{ fontWeight: 600 }}>
                        v{diag.app_version} ({diag.os}/{diag.arch})
                      </div>
                    </div>
                    <div className="section-card" style={{ padding: 10 }}>
                      <div style={{ fontSize: 11, color: "var(--text-muted)" }}>Displays &amp; Endpoints</div>
                      <div style={{ fontWeight: 600 }}>
                        {diag.monitor_count} display(s) • {diag.endpoint_count} endpoint(s)
                      </div>
                    </div>
                    <div className="section-card" style={{ padding: 10 }}>
                      <div style={{ fontSize: 11, color: "var(--text-muted)" }}>Local OCR Packs</div>
                      <div style={{ fontWeight: 600 }}>
                        {diag.ocr_languages.length > 0
                          ? diag.ocr_languages.join(", ")
                          : "None detected"}
                      </div>
                    </div>
                  </div>
                )}

                {diag?.cli_path && (
                  <div
                    className="section-card"
                    style={{
                      padding: 12,
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: 10,
                      flexWrap: "wrap",
                    }}
                  >
                    <div style={{ display: "flex", flexDirection: "column", gap: 3 }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 600, fontSize: 13 }}>
                        <Terminal size={14} />
                        <span>CLI (`skydive`) &amp; PATH Integration</span>
                        <span
                          className={`pill ${diag.cli_path.on_path ? "pill-success" : "pill-warning"}`}
                          style={{ fontSize: 11 }}
                        >
                          {diag.cli_path.on_path ? "On PATH" : "Not on PATH"}
                        </span>
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--text-secondary)", fontFamily: "var(--font-mono)" }}>
                        {diag.cli_path.cli_dir}
                        {!diag.cli_path.cli_binary_exists && " (skydive binary not built alongside dev binary)"}
                      </div>
                    </div>
                    <div style={{ display: "flex", gap: 6 }}>
                      {!diag.cli_path.on_path ? (
                        <button
                          type="button"
                          className="btn btn-primary btn-sm"
                          disabled={updatingCliPath}
                          onClick={() => void handleToggleCliPath(true)}
                        >
                          <Terminal size={12} />{" "}
                          {updatingCliPath ? "Updating…" : "Add skydive to PATH"}
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={updatingCliPath}
                          onClick={() => void handleToggleCliPath(false)}
                        >
                          {updatingCliPath ? "Updating…" : "Remove from PATH"}
                        </button>
                      )}
                    </div>
                  </div>
                )}

                {diag?.platform_tools && diag.platform_tools.length > 0 && (
                  <div className="section-card" style={{ padding: 12 }}>
                    <div style={{ fontWeight: 600, fontSize: 13, marginBottom: 8 }}>
                      Desktop Backend Readiness ({diag.os})
                    </div>
                    <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(220px, 1fr))", gap: 8 }}>
                      {diag.platform_tools.map((tool) => (
                        <div
                          key={`${tool.role}-${tool.name}`}
                          style={{
                            border: "1px solid var(--border-subtle)",
                            borderRadius: 8,
                            padding: "8px 10px",
                            background: "var(--bg-subtle)",
                            display: "flex",
                            flexDirection: "column",
                            gap: 3,
                          }}
                        >
                          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6 }}>
                            <span style={{ fontSize: 11, color: "var(--text-muted)", fontWeight: 600 }}>
                              {tool.role}
                            </span>
                            {tool.available ? (
                              <CheckCircle2 size={13} style={{ color: "var(--success)" }} />
                            ) : (
                              <AlertTriangle size={13} style={{ color: "var(--warning)" }} />
                            )}
                          </div>
                          <div style={{ fontSize: 12.5, fontWeight: 600 }}>{tool.name}</div>
                          {tool.install_hint && (
                            <div
                              style={{
                                fontSize: 11,
                                color: "var(--text-secondary)",
                                fontFamily: "var(--font-mono)",
                                marginTop: 2,
                              }}
                            >
                              {tool.install_hint}
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                  <div style={{ fontSize: 12.5 }}>
                    {updateInfo ? (
                      updateInfo.update_available ? (
                        <span style={{ color: "var(--accent-hover)", fontWeight: 600 }}>
                          Update available: v{updateInfo.latest_version} (current v{updateInfo.current_version}) —{" "}
                          <a href={updateInfo.release_url} target="_blank" rel="noreferrer" style={{ color: "var(--accent-hover)" }}>
                            Open GitHub Release
                          </a>
                        </span>
                      ) : (
                        <span style={{ color: "var(--success)" }}>
                          Up to date (v{updateInfo.current_version})
                        </span>
                      )
                    ) : (
                      <span style={{ color: "var(--text-secondary)" }}>
                        Check GitHub Releases for newer Open Skydive versions (manual, zero telemetry).
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={checkingUpdate}
                    onClick={() => void handleCheckUpdates()}
                  >
                    <RefreshCw size={12} /> {checkingUpdate ? "Checking…" : "Check for Updates"}
                  </button>
                </div>

                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                  <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                    <select
                      className="select"
                      style={{ width: 120 }}
                      value={logLevel}
                      onChange={(e) => setLogLevel(e.target.value)}
                    >
                      <option value="ALL">All Levels</option>
                      <option value="INFO">INFO</option>
                      <option value="WARN">WARN</option>
                      <option value="ERROR">ERROR</option>
                    </select>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() =>
                        void api.listDiagnosticLogs(250, logLevel).then(setLogs).catch(() => {})
                      }
                    >
                      <RefreshCw size={12} /> Refresh
                    </button>
                  </div>
                  <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => void handleCopyDiagnosticsBundle()}
                    >
                      <Copy size={12} /> Copy Diagnostics Bundle
                    </button>
                    <button type="button" className="btn btn-sm" onClick={handleCopyLogs}>
                      Copy Redacted Logs
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => {
                        void api.clearDiagnosticLogs().then(() => setLogs([]));
                      }}
                    >
                      Clear
                    </button>
                  </div>
                </div>

                <div className="log-table">
                  {logs.length === 0 ? (
                    <div style={{ color: "var(--text-muted)", padding: 12 }}>No log entries.</div>
                  ) : (
                    logs.map((l, i) => (
                      <div key={i} className="log-row">
                        <span style={{ color: "var(--text-muted)" }}>
                          {new Date(l.timestamp).toLocaleTimeString()}
                        </span>
                        <span
                          style={{
                            fontWeight: 700,
                            color:
                              l.level === "ERROR"
                                ? "var(--danger)"
                                : l.level === "WARN"
                                ? "var(--warning)"
                                : "var(--accent)",
                          }}
                        >
                          {l.level}
                        </span>
                        <span style={{ color: "var(--text-secondary)" }}>[{l.module}]</span>
                        <span>{l.message}</span>
                      </div>
                    ))
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
