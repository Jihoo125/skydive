import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  CheckCircle2,
  Cpu,
  EyeOff,
  Moon,
  Settings,
  Shield,
  Sun,
} from "lucide-react";
import { api, formatError } from "@/api/tauri";
import { ActivityPanel } from "@/components/ActivityPanel";
import { CommandBar } from "@/components/CommandBar";
import { DesktopVisualizer } from "@/components/DesktopVisualizer";
import { SettingsModal, type SettingsTab } from "@/components/SettingsModal";
import { VoiceController, type VoiceState } from "@/voice/voiceEngine";
import type {
  AgentStateSnapshot,
  AppSettings,
  ApprovalDecision,
  DesktopObservation,
  EndpointConfig,
  OverlayUpdatePayload,
  TaskEventRecord,
  TaskSessionRecord,
} from "@/types";

const DEFAULT_AGENT_STATE: AgentStateSnapshot = {
  session_id: null,
  status: "idle",
  instruction: null,
  endpoint_id: null,
  model_id: null,
  step_number: 0,
  max_steps: 25,
  reasoning_summary: "",
  plan_steps: [],
  current_action: null,
  final_message: null,
  pending_approval: null,
  pending_question: null,
  error_message: null,
  paused: false,
};

const DEFAULT_SETTINGS: AppSettings = {
  observation: {
    allow_screen_capture: true,
    allow_uia_inspection: true,
    allow_ocr: true,
    redact_password_fields: true,
    blur_sensitive_regions_in_capture: true,
    blur_sensitive_in_overlay: true,
    mask_sensitive_replies: true,
    blocked_window_patterns: ["1Password", "Bitwarden", "KeePass", "LastPass"],
  },
  execution: {
    allow_mouse_control: true,
    allow_keyboard_input: true,
    allow_app_switching: true,
    allow_app_launch: false,
    allow_shell_commands: false,
    require_confirmation_for_consequential: true,
    require_confirmation_for_all_actions: false,
    require_confirmation_for_sensitive_windows: true,
    require_confirmation_for_form_submit: true,
    require_confirmation_for_file_deletion: true,
  },
  capture: {
    target_monitor_id: null,
    capture_all_monitors: false,
    max_image_dimension: 1280,
    jpeg_quality: 78,
    image_format: "jpeg",
    min_capture_interval_ms: 400,
    max_uia_elements: 220,
    uia_max_depth: 10,
    ocr_language: null,
  },
  shortcuts: {
    global_stop_shortcut: "Ctrl+Shift+X",
    push_to_talk_shortcut: "Ctrl+Shift+Space",
    toggle_window_shortcut: "Ctrl+Shift+K",
  },
  voice: {
    enabled: true,
    stt_provider: "browser_speech",
    stt_base_url: "",
    stt_api_path: "/audio/transcriptions",
    stt_model: "",
    stt_language: "en-US",
    tts_enabled: false,
    tts_provider: "windows_speech",
    tts_base_url: "",
    tts_api_path: "/audio/speech",
    tts_model: "",
    tts_voice: "",
    tts_rate: 1.0,
    microphone_device_id: null,
    input_mode: "push_to_talk",
    vad_threshold: 0.04,
    vad_silence_ms: 1200,
    has_voice_api_key: false,
  },
  appearance: {
    theme: "dark",
    compact_mode: false,
    show_desktop_overlay: true,
    highlight_ui_elements: true,
    show_cursor_annotations: true,
    reduce_motion: false,
  },
  privacy: {
    save_task_history: true,
    store_screenshots_in_history: false,
    privacy_blur_mode: false,
    log_level: "info",
    max_history_sessions: 100,
  },
  agent: {
    max_steps_per_task: 25,
    action_settle_delay_ms: 650,
    smooth_cursor_movement: true,
    prefer_uia_over_coordinates: true,
    stream_responses: true,
    auto_hide_window_during_capture: false,
  },
};

export const App: React.FC = () => {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [endpoints, setEndpoints] = useState<EndpointConfig[]>([]);
  const [activeEndpointId, setActiveEndpointId] = useState<string>("");
  const [instruction, setInstruction] = useState("");
  const [agentState, setAgentState] = useState<AgentStateSnapshot>(DEFAULT_AGENT_STATE);
  const [events, setEvents] = useState<TaskEventRecord[]>([]);
  const [streamBuffer, setStreamBuffer] = useState("");
  const [observation, setObservation] = useState<DesktopObservation | null>(null);
  const [overlayState, setOverlayState] = useState<OverlayUpdatePayload | null>(null);
  const [sessions, setSessions] = useState<TaskSessionRecord[]>([]);
  const [selectedHistoryId, setSelectedHistoryId] = useState<string | null>(null);
  const [historyEvents, setHistoryEvents] = useState<TaskEventRecord[]>([]);
  const [capturing, setCapturing] = useState(false);

  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("endpoints");
  const [toast, setToast] = useState<{ msg: string; kind: "info" | "success" | "error" } | null>(
    null
  );

  const [voiceState, setVoiceState] = useState<VoiceState>("idle");
  const [voiceLevel, setVoiceLevel] = useState(0);
  const [interimTranscript, setInterimTranscript] = useState("");

  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const lastSpokenSessionRef = useRef<string | null>(null);

  const notify = useCallback((msg: string, kind: "info" | "success" | "error" = "info") => {
    setToast({ msg, kind });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(null), 4200);
    return () => window.clearTimeout(id);
  }, [toast]);

  // Voice controller lifecycle
  const voiceCtrlRef = useRef<VoiceController | null>(null);
  if (!voiceCtrlRef.current) {
    voiceCtrlRef.current = new VoiceController({
      onStateChange: setVoiceState,
      onLevelChange: setVoiceLevel,
      onInterimText: setInterimTranscript,
      onFinalTranscript: (text) => {
        setInterimTranscript("");
        setInstruction((prev) => (prev.trim() ? `${prev.trim()} ${text}` : text));
      },
      onError: (msg) => notify(msg, "error"),
    });
  }

  const refreshEndpoints = useCallback(async () => {
    try {
      const list = await api.listEndpoints();
      setEndpoints(list);
      setActiveEndpointId((current) => {
        if (current && list.some((e) => e.id === current)) return current;
        const def = list.find((e) => e.is_default) ?? list[0];
        return def?.id ?? "";
      });
    } catch {
      // ignore if outside Tauri preview
    }
  }, []);

  const refreshSessions = useCallback(async () => {
    try {
      const list = await api.listTaskSessions(30);
      setSessions(list);
    } catch {
      // ignore
    }
  }, []);

  // Initial load & Tauri event subscriptions
  useEffect(() => {
    void api
      .getSettings()
      .then((s) => {
        if (s) setSettings(s);
      })
      .catch(() => {});
    void refreshEndpoints();
    void refreshSessions();
    void api
      .getAgentState()
      .then((st) => {
        if (st) setAgentState(st);
      })
      .catch(() => {});

    let unlisteners: Array<() => void> = [];
    let mounted = true;

    const subscribe = async () => {
      try {
        const u1 = await api.onAgentState((st) => {
          setAgentState(st);
          if (st.status === "completed" || st.status === "cancelled" || st.status === "error") {
            void refreshSessions();
          }
          if (
            st.status === "completed" &&
            st.final_message &&
            st.session_id &&
            lastSpokenSessionRef.current !== st.session_id &&
            settingsRef.current.voice.tts_enabled
          ) {
            lastSpokenSessionRef.current = st.session_id;
            void voiceCtrlRef.current?.speak(st.final_message, settingsRef.current.voice);
          }
        });
        const u2 = await api.onStreamDelta((d) => {
          setStreamBuffer((prev) => (d.reset ? d.delta : prev + d.delta));
        });
        const u3 = await api.onTaskEvent((ev) => {
          setEvents((prev) => [...prev.slice(-199), ev]);
        });
        const u4 = await api.onObservation((obs) => {
          setObservation(obs);
        });
        const u5 = await api.onOverlayUpdate((ov) => {
          setOverlayState(ov);
        });
        if (mounted) {
          unlisteners = [u1, u2, u3, u4, u5];
        } else {
          [u1, u2, u3, u4, u5].forEach((fn) => fn());
        }
      } catch {
        // Running inside non-Tauri browser/jsdom test context
      }
    };
    void subscribe();

    return () => {
      mounted = false;
      unlisteners.forEach((fn) => fn());
      voiceCtrlRef.current?.interrupt();
    };
  }, [refreshEndpoints, refreshSessions]);

  // Apply Dark / Light / System theme
  const resolvedTheme = useMemo(() => {
    if (settings.appearance.theme === "light") return "light";
    if (settings.appearance.theme === "dark") return "dark";
    if (typeof window !== "undefined" && window.matchMedia?.("(prefers-color-scheme: light)").matches) {
      return "light";
    }
    return "dark";
  }, [settings.appearance.theme]);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolvedTheme);
  }, [resolvedTheme]);

  // Escape key cancels active task when main window has focus
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !settingsOpen) {
        if (
          ["observing", "thinking", "executing", "paused", "awaiting_approval"].includes(
            agentState.status
          )
        ) {
          void api.stopAgentTask();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [agentState.status, settingsOpen]);

  const handleSaveSettings = async (next: AppSettings) => {
    setSettings(next);
    try {
      const saved = await api.saveSettings(next);
      setSettings(saved);
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleStartTask = async () => {
    const prompt = instruction.trim();
    if (!prompt) return;
    setEvents([]);
    setStreamBuffer("");
    try {
      await api.startAgentTask(prompt, activeEndpointId || null);
      setInstruction("");
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleStopTask = async () => {
    voiceCtrlRef.current?.interrupt();
    try {
      await api.stopAgentTask();
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handlePauseTask = async () => {
    try {
      await api.pauseAgentTask();
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleResumeTask = async () => {
    try {
      await api.resumeAgentTask();
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleApprove = async (approvalId: string, decision: ApprovalDecision) => {
    try {
      await api.resolveApproval(approvalId, decision);
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleReplyToQuestion = async (reply: string, isSensitive: boolean) => {
    try {
      await api.replyToAgent(reply, isSensitive);
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleCapturePreview = async (withOcr: boolean) => {
    setCapturing(true);
    try {
      const obs = await api.captureDesktopPreview(withOcr);
      setObservation(obs);
    } catch (err) {
      notify(formatError(err), "error");
    } finally {
      setCapturing(false);
    }
  };

  const handleSelectHistory = async (sessionId: string) => {
    if (selectedHistoryId === sessionId) {
      setSelectedHistoryId(null);
      setHistoryEvents([]);
      return;
    }
    setSelectedHistoryId(sessionId);
    try {
      const evs = await api.listSessionEvents(sessionId);
      setHistoryEvents(evs);
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const activeEndpoint = endpoints.find((e) => e.id === activeEndpointId) ?? null;

  return (
    <div
      className={`app-shell ${settings.appearance.compact_mode ? "compact" : ""} ${
        settings.appearance.reduce_motion ? "reduce-motion" : ""
      }`}
    >
      {/* Top Bar */}
      <header className="app-header">
        <div className="brand-group">
          <img className="brand-logo" src="/logo.svg" alt="Open Skydive logo" />
          <div>
            <div className="brand-title">Open Skydive</div>
            <div className="brand-subtitle">Open-Source Windows AI Desktop Agent</div>
          </div>
        </div>

        <div className="header-controls">
          {/* Live Model / Endpoint Switcher (no restart required) */}
          <div className="endpoint-switcher" title="Switch active AI endpoint without restarting">
            <Cpu size={14} style={{ color: "var(--accent)" }} />
            <select
              aria-label="Active AI endpoint"
              value={activeEndpointId}
              onChange={(e) => {
                const id = e.target.value;
                setActiveEndpointId(id);
                if (id) {
                  void api.setDefaultEndpoint(id).then(() => refreshEndpoints()).catch(() => {});
                }
              }}
            >
              {endpoints.length === 0 ? (
                <option value="">No endpoint configured</option>
              ) : (
                endpoints.map((ep) => (
                  <option key={ep.id} value={ep.id}>
                    {ep.display_name} ({ep.model_id})
                  </option>
                ))
              )}
            </select>
            {activeEndpoint && (
              <>
                <span className="badge badge-neutral">
                  {activeEndpoint.protocol === "responses" ? "Responses" : "Chat"}
                </span>
                {activeEndpoint.capabilities.supports_vision ? (
                  <span className="badge badge-purple">Vision</span>
                ) : (
                  <span className="badge badge-neutral">UIA+OCR</span>
                )}
              </>
            )}
          </div>

          <button
            type="button"
            className={`btn ${settings.privacy.privacy_blur_mode ? "btn-warning" : ""}`}
            title="Toggle Privacy Blur Mode for screen sharing or recording"
            aria-label="Toggle privacy blur"
            onClick={() =>
              void handleSaveSettings({
                ...settings,
                privacy: {
                  ...settings.privacy,
                  privacy_blur_mode: !settings.privacy.privacy_blur_mode,
                },
              })
            }
          >
            {settings.privacy.privacy_blur_mode ? <EyeOff size={15} /> : <Shield size={15} />}
            <span>{settings.privacy.privacy_blur_mode ? "Blur On" : "Privacy Blur"}</span>
          </button>

          <button
            type="button"
            className="btn btn-icon"
            title={`Switch to ${resolvedTheme === "dark" ? "Light" : "Dark"} theme`}
            aria-label="Toggle theme"
            onClick={() =>
              void handleSaveSettings({
                ...settings,
                appearance: {
                  ...settings.appearance,
                  theme: resolvedTheme === "dark" ? "light" : "dark",
                },
              })
            }
          >
            {resolvedTheme === "dark" ? <Sun size={16} /> : <Moon size={16} />}
          </button>

          <button
            type="button"
            className="btn"
            onClick={() => {
              setSettingsTab("endpoints");
              setSettingsOpen(true);
            }}
          >
            <Settings size={15} />
            <span>Settings</span>
          </button>
        </div>
      </header>

      <main className="workspace-container">
        {endpoints.length === 0 && (
          <div className="setup-banner">
            <div>
              <strong>Connect your AI endpoint to begin.</strong> Open Skydive works with OpenAI, OpenAI-compatible gateways, local Ollama/LM Studio/vLLM servers, and custom providers.
            </div>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              onClick={() => {
                setSettingsTab("endpoints");
                setSettingsOpen(true);
              }}
            >
              Configure AI Endpoint
            </button>
          </div>
        )}

        {/* A. Floating Command Interface */}
        <CommandBar
          instruction={instruction}
          onInstructionChange={setInstruction}
          onSubmit={() => void handleStartTask()}
          onStop={() => void handleStopTask()}
          onPause={() => void handlePauseTask()}
          onResume={() => void handleResumeTask()}
          agentState={agentState}
          settings={settings}
          hasEndpoint={endpoints.length > 0}
          voiceState={voiceState}
          voiceLevel={voiceLevel}
          interimTranscript={interimTranscript}
          onVoiceStart={() => void voiceCtrlRef.current?.startListening(settings.voice)}
          onVoiceStop={() => void voiceCtrlRef.current?.stopAndTranscribe()}
          onVoiceInterrupt={() => voiceCtrlRef.current?.interrupt()}
        />

        {/* B. Activity Panel & C. Desktop Interaction Visualization */}
        <div className="split-grid">
          <ActivityPanel
            agentState={agentState}
            events={events}
            streamBuffer={streamBuffer}
            sessions={sessions}
            privacyBlurMode={Boolean(settings.privacy.privacy_blur_mode)}
            onApprove={(id, dec) => void handleApprove(id, dec)}
            onReplyToQuestion={(ans, isSens) => void handleReplyToQuestion(ans, isSens)}
            onSelectHistorySession={(sid) => void handleSelectHistory(sid)}
            selectedHistoryId={selectedHistoryId}
            historyEvents={historyEvents}
          />

          <DesktopVisualizer
            observation={observation}
            overlayState={overlayState}
            settings={settings}
            capturing={capturing}
            onCaptureNow={(withOcr) => void handleCapturePreview(withOcr)}
            onToggleOverlaySetting={(enabled) =>
              void handleSaveSettings({
                ...settings,
                appearance: { ...settings.appearance, show_desktop_overlay: enabled },
              })
            }
            onToggleHighlightSetting={(enabled) =>
              void handleSaveSettings({
                ...settings,
                appearance: { ...settings.appearance, highlight_ui_elements: enabled },
              })
            }
          />
        </div>
      </main>

      {/* D. Settings Modal */}
      <SettingsModal
        open={settingsOpen}
        initialTab={settingsTab}
        settings={settings}
        endpoints={endpoints}
        onClose={() => setSettingsOpen(false)}
        onSaveSettings={handleSaveSettings}
        onRefreshEndpoints={refreshEndpoints}
        onNotify={notify}
        onTestSpeak={(sample, voiceCfg) => void voiceCtrlRef.current?.speak(sample, voiceCfg)}
      />

      {toast && (
        <div className={`toast ${toast.kind}`} role="status">
          {toast.kind === "error" ? (
            <AlertCircle size={16} style={{ color: "var(--danger)", flexShrink: 0 }} />
          ) : (
            <CheckCircle2 size={16} style={{ color: "var(--success)", flexShrink: 0 }} />
          )}
          <span>{toast.msg}</span>
        </div>
      )}
    </div>
  );
};

export default App;
