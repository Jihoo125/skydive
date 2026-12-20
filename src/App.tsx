import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  CheckCircle2,
  Cpu,
  EyeOff,
  Maximize2,
  Minimize2,
  Moon,
  Settings,
  Shield,
  Sun,
  Zap,
} from "lucide-react";
import { api, formatError } from "@/api/tauri";
import { ActivityPanel } from "@/components/ActivityPanel";
import { CommandBar } from "@/components/CommandBar";
import { DesktopVisualizer } from "@/components/DesktopVisualizer";
import { SettingsModal, type SettingsTab } from "@/components/SettingsModal";
import { WorkflowsModal } from "@/components/WorkflowsModal";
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
  WorkflowRecord,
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
    allowed_window_patterns: [],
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
    dry_run_mode: false,
    step_by_step_mode: false,
    corner_failsafe_enabled: true,
    custom_instructions: "",
    fallback_endpoint_id: null,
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
  const [workflows, setWorkflows] = useState<WorkflowRecord[]>([]);
  const [workflowsOpen, setWorkflowsOpen] = useState(false);
  const [miniMode, setMiniMode] = useState(false);
  const [monitors, setMonitors] = useState<import("@/types").MonitorInfo[]>([]);
  const [continueContext, setContinueContext] = useState(false);
  const [miniReplyText, setMiniReplyText] = useState("");
  const [startDelaySec, setStartDelaySec] = useState(0);
  const [countdownRemaining, setCountdownRemaining] = useState<number | null>(null);
  const countdownTimerRef = useRef<number | null>(null);

  const cancelCountdown = useCallback(() => {
    if (countdownTimerRef.current !== null) {
      window.clearInterval(countdownTimerRef.current);
      countdownTimerRef.current = null;
    }
    setCountdownRemaining(null);
  }, []);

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
  const voiceStateRef = useRef(voiceState);
  voiceStateRef.current = voiceState;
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

  const refreshWorkflows = useCallback(async () => {
    try {
      const list = await api.listWorkflows();
      if (Array.isArray(list)) setWorkflows(list);
    } catch {
      // ignore
    }
  }, []);

  const toggleMiniMode = useCallback(() => {
    setMiniMode((prev) => {
      const next = !prev;
      void api.setMiniMode(next).catch(() => {});
      return next;
    });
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
    void refreshWorkflows();
    void api
      .getMonitors()
      .then((m) => {
        if (Array.isArray(m)) setMonitors(m);
      })
      .catch(() => {});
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
        const u6 = await api.onToggleMiniMode(() => {
          toggleMiniMode();
        });
        const u7 = await api.onToggleVoice(() => {
          const curVoice = settingsRef.current.voice;
          if (!curVoice.enabled) return;
          if (voiceStateRef.current === "listening") {
            void voiceCtrlRef.current?.stopAndTranscribe();
          } else if (voiceStateRef.current === "idle") {
            void voiceCtrlRef.current?.startListening(curVoice);
          } else {
            voiceCtrlRef.current?.interrupt();
          }
        });
        if (mounted) {
          unlisteners = [u1, u2, u3, u4, u5, u6, u7];
        } else {
          [u1, u2, u3, u4, u5, u6, u7].forEach((fn) => fn());
        }
      } catch {
        // Running inside non-Tauri browser/jsdom test context
      }
    };
    void subscribe();

    return () => {
      mounted = false;
      cancelCountdown();
      unlisteners.forEach((fn) => fn());
      voiceCtrlRef.current?.interrupt();
    };
  }, [refreshEndpoints, refreshSessions, refreshWorkflows, toggleMiniMode, cancelCountdown]);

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

  // Auto-resize Mini Command Bar cleanly when an approval or clarification prompt appears
  useEffect(() => {
    if (!miniMode) return;
    const needsExtra = Boolean(agentState.pending_approval || agentState.pending_question);
    void api.setMiniMode(true, needsExtra ? 285 : 178).catch(() => {});
  }, [miniMode, agentState.pending_approval, agentState.pending_question]);

  // In-app keyboard shortcuts (Esc to stop, Ctrl+K focus input, Ctrl+M mini bar, Ctrl+B privacy blur, Ctrl+, settings)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !settingsOpen && !workflowsOpen) {
        if (
          ["observing", "thinking", "executing", "paused", "awaiting_approval"].includes(
            agentState.status
          )
        ) {
          void api.stopAgentTask();
        }
        return;
      }
      if (e.ctrlKey && !e.shiftKey && !e.altKey) {
        const key = e.key.toLowerCase();
        if (key === "k") {
          e.preventDefault();
          document.getElementById("skydive-command-input")?.focus();
        } else if (key === "m") {
          e.preventDefault();
          toggleMiniMode();
        } else if (key === ",") {
          e.preventDefault();
          setSettingsOpen((prev) => !prev);
        } else if (key === "b") {
          e.preventDefault();
          const cur = settingsRef.current;
          void handleSaveSettings({
            ...cur,
            privacy: { ...cur.privacy, privacy_blur_mode: !cur.privacy.privacy_blur_mode },
          });
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [agentState.status, settingsOpen, workflowsOpen, toggleMiniMode]);

  const handleSaveSettings = async (next: AppSettings) => {
    setSettings(next);
    try {
      const saved = await api.saveSettings(next);
      setSettings(saved);
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const launchTaskImmediate = async (prompt: string) => {
    setEvents([]);
    setStreamBuffer("");
    try {
      await api.startAgentTask(prompt, activeEndpointId || null, continueContext);
      setInstruction("");
      setContinueContext(false);
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleStartTask = async () => {
    const prompt = instruction.trim();
    if (!prompt) return;
    if (startDelaySec <= 0) {
      await launchTaskImmediate(prompt);
      return;
    }
    cancelCountdown();
    let remaining = startDelaySec;
    setCountdownRemaining(remaining);
    countdownTimerRef.current = window.setInterval(() => {
      remaining -= 1;
      if (remaining <= 0) {
        cancelCountdown();
        void launchTaskImmediate(prompt);
      } else {
        setCountdownRemaining(remaining);
      }
    }, 1000);
  };

  const handleInjectGuidance = async () => {
    const msg = instruction.trim();
    if (!msg) return;
    try {
      await api.injectUserGuidance(msg);
      setInstruction("");
      notify("Sent live guidance to running agent.", "success");
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleStopTask = async () => {
    cancelCountdown();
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

  const handleStepOnceTask = async () => {
    try {
      await api.stepOnceAgentTask();
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleCopyResult = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      notify("Copied task result to clipboard.", "success");
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleSaveAsWorkflow = async (promptText: string) => {
    const clean = promptText.trim();
    if (!clean) return;
    const title = clean.length > 42 ? `${clean.slice(0, 42)}…` : clean;
    const now = new Date().toISOString();
    try {
      await api.upsertWorkflow({
        id: "",
        name: title,
        description: "Saved from task history",
        instruction: clean,
        category: "Custom",
        endpoint_id: activeEndpointId || null,
        pinned: true,
        run_count: 0,
        created_at: now,
        updated_at: now,
      });
      await refreshWorkflows();
      notify(`Saved "${title}" to Workflows.`, "success");
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleDeleteSession = async (sessionId: string) => {
    try {
      await api.deleteTaskSession(sessionId);
      if (selectedHistoryId === sessionId) {
        setSelectedHistoryId(null);
        setHistoryEvents([]);
      }
      await refreshSessions();
      notify("Deleted task session from history.", "info");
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

  const handleReplyWithVault = async (vaultEntryId: string) => {
    try {
      await api.replyWithVaultSecret(vaultEntryId);
      notify("Filled secret securely from Windows Credential Manager.", "success");
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleRunWorkflow = async (wf: WorkflowRecord) => {
    setEvents([]);
    setStreamBuffer("");
    try {
      await api.runWorkflow(wf.id, activeEndpointId || null);
      void refreshWorkflows();
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

  const handleExportMarkdown = async (sessionId: string) => {
    try {
      const md = await api.exportSessionMarkdown(sessionId);
      const blob = new Blob([md], { type: "text/markdown" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `open-skydive-report-${sessionId.slice(0, 8)}.md`;
      a.click();
      URL.revokeObjectURL(url);
      notify("Exported Markdown task report.", "success");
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

  const recentInstructions = useMemo(() => {
    const seen = new Set<string>();
    const list: string[] = [];
    for (const s of sessions) {
      const clean = s.instruction.trim();
      if (clean && !seen.has(clean)) {
        seen.add(clean);
        list.push(clean);
      }
      if (list.length >= 25) break;
    }
    return list;
  }, [sessions]);

  const handleRunParameterizedInstruction = async (
    resolvedPrompt: string,
    workflowEndpointId: string | null
  ) => {
    setEvents([]);
    setStreamBuffer("");
    try {
      await api.startAgentTask(
        resolvedPrompt,
        workflowEndpointId || activeEndpointId || null,
        false
      );
    } catch (err) {
      notify(formatError(err), "error");
    }
  };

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
                  {activeEndpoint.protocol === "responses"
                    ? "Responses"
                    : activeEndpoint.protocol === "anthropic_messages"
                    ? "Anthropic"
                    : activeEndpoint.protocol === "gemini_generate_content"
                    ? "Gemini"
                    : "Chat"}
                </span>
                {activeEndpoint.capabilities.supports_vision ? (
                  <span className="badge badge-purple">Vision</span>
                ) : (
                  <span className="badge badge-neutral">UIA+OCR</span>
                )}
              </>
            )}
          </div>

          {!miniMode && (
            <button
              type="button"
              className="btn"
              onClick={() => setWorkflowsOpen(true)}
              title="Open Saved Workflows & Quick Macros"
            >
              <Zap size={15} style={{ color: "var(--accent)" }} />
              <span>Workflows</span>
            </button>
          )}

          <button
            type="button"
            className="btn btn-icon"
            onClick={toggleMiniMode}
            title={miniMode ? "Expand to Full Workspace" : "Switch to Always-on-Top Mini Command Bar"}
            aria-label={miniMode ? "Expand workspace" : "Mini command bar"}
          >
            {miniMode ? <Maximize2 size={15} /> : <Minimize2 size={15} />}
          </button>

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
          onInjectGuidance={() => void handleInjectGuidance()}
          onStop={() => void handleStopTask()}
          onPause={() => void handlePauseTask()}
          onResume={() => void handleResumeTask()}
          onStepOnce={() => void handleStepOnceTask()}
          agentState={agentState}
          settings={settings}
          hasEndpoint={endpoints.length > 0}
          workflows={workflows}
          recentInstructions={recentInstructions}
          miniMode={miniMode}
          continueContext={continueContext}
          onContinueContextChange={setContinueContext}
          startDelaySec={startDelaySec}
          onStartDelayChange={setStartDelaySec}
          countdownRemaining={countdownRemaining}
          onCancelCountdown={cancelCountdown}
          onToggleDryRun={(enabled) =>
            void handleSaveSettings({
              ...settings,
              agent: { ...settings.agent, dry_run_mode: enabled },
            })
          }
          onToggleStepByStep={(enabled) =>
            void handleSaveSettings({
              ...settings,
              agent: { ...settings.agent, step_by_step_mode: enabled },
            })
          }
          onRunWorkflow={(wf) => void handleRunWorkflow(wf)}
          onOpenWorkflows={() => setWorkflowsOpen(true)}
          voiceState={voiceState}
          voiceLevel={voiceLevel}
          interimTranscript={interimTranscript}
          onVoiceStart={() => void voiceCtrlRef.current?.startListening(settings.voice)}
          onVoiceStop={() => void voiceCtrlRef.current?.stopAndTranscribe()}
          onVoiceInterrupt={() => voiceCtrlRef.current?.interrupt()}
        />

        {/* Compact inline approval banner when in Mini Command HUD mode */}
        {miniMode && agentState.pending_approval && (
          <div className="approval-card" style={{ padding: "8px 12px" }}>
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <span style={{ fontWeight: 600, fontSize: 12.5 }}>
                Confirm: {agentState.pending_approval.action_label}
              </span>
              <div style={{ display: "flex", gap: 6 }}>
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={() => void handleApprove(agentState.pending_approval!.id, { decision: "approve" })}
                >
                  Approve
                </button>
                <button
                  type="button"
                  className="btn btn-danger btn-sm"
                  onClick={() =>
                    void handleApprove(agentState.pending_approval!.id, {
                      decision: "deny",
                      reason: "Denied by user",
                    })
                  }
                >
                  Deny
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Compact inline clarification & Vault fill banner when in Mini Command HUD mode */}
        {miniMode && agentState.pending_question && (
          <div className="question-card" style={{ padding: "8px 12px", gap: 6 }}>
            <div style={{ fontSize: 12.5, fontWeight: 600 }}>
              {agentState.pending_question.question}
            </div>
            {agentState.pending_question.suggested_vault_entries &&
              agentState.pending_question.suggested_vault_entries.length > 0 && (
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  {agentState.pending_question.suggested_vault_entries.map((entry) => (
                    <button
                      key={entry.id}
                      type="button"
                      className="btn btn-warning btn-sm"
                      onClick={() => void handleReplyWithVault(entry.id)}
                    >
                      Fill from Vault: {entry.label}
                    </button>
                  ))}
                </div>
              )}
            <div style={{ display: "flex", gap: 6 }}>
              <input
                className={`input ${
                  agentState.pending_question.is_sensitive ? "sensitive-input-blurred" : ""
                }`}
                type={agentState.pending_question.is_sensitive ? "password" : "text"}
                placeholder={
                  agentState.pending_question.is_sensitive
                    ? "Enter sensitive reply (masked)…"
                    : "Type reply…"
                }
                value={miniReplyText}
                onChange={(e) => setMiniReplyText(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && miniReplyText.trim()) {
                    void handleReplyToQuestion(
                      miniReplyText.trim(),
                      Boolean(agentState.pending_question?.is_sensitive)
                    );
                    setMiniReplyText("");
                  }
                }}
              />
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() => {
                  if (!miniReplyText.trim()) return;
                  void handleReplyToQuestion(
                    miniReplyText.trim(),
                    Boolean(agentState.pending_question?.is_sensitive)
                  );
                  setMiniReplyText("");
                }}
              >
                Reply
              </button>
            </div>
          </div>
        )}

        {/* B. Activity Panel & C. Desktop Interaction Visualization */}
        {!miniMode && (
          <div className="split-grid">
            <ActivityPanel
              agentState={agentState}
              events={events}
              streamBuffer={streamBuffer}
              sessions={sessions}
              privacyBlurMode={Boolean(settings.privacy.privacy_blur_mode)}
              onApprove={(id, dec) => void handleApprove(id, dec)}
              onReplyToQuestion={(ans, isSens) => void handleReplyToQuestion(ans, isSens)}
              onReplyWithVault={(entryId) => void handleReplyWithVault(entryId)}
              onExportMarkdown={(sid) => void handleExportMarkdown(sid)}
              onCopyResult={(txt) => void handleCopyResult(txt)}
              onRerunInstruction={(instr) => {
                setInstruction(instr);
                document.getElementById("skydive-command-input")?.focus();
              }}
              onSaveAsWorkflow={(instr) => void handleSaveAsWorkflow(instr)}
              onDeleteSession={(sid) => void handleDeleteSession(sid)}
              onSelectHistorySession={(sid) => void handleSelectHistory(sid)}
              selectedHistoryId={selectedHistoryId}
              historyEvents={historyEvents}
            />

            <DesktopVisualizer
              observation={observation}
              overlayState={overlayState}
              monitors={monitors}
              settings={settings}
              capturing={capturing}
              onCaptureNow={(withOcr) => void handleCapturePreview(withOcr)}
              onSelectMonitor={(val) => {
                const capture =
                  val === "__all__"
                    ? { ...settings.capture, capture_all_monitors: true, target_monitor_id: null }
                    : {
                        ...settings.capture,
                        capture_all_monitors: false,
                        target_monitor_id: val || null,
                      };
                void handleSaveSettings({ ...settings, capture });
              }}
              onInsertElementIntoPrompt={(snippet) =>
                setInstruction((prev) => (prev.trim() ? `${prev.trim()} ${snippet}` : snippet))
              }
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
        )}
      </main>

      {/* Workflows Library Modal */}
      <WorkflowsModal
        open={workflowsOpen}
        workflows={workflows}
        hasEndpoint={endpoints.length > 0}
        onClose={() => setWorkflowsOpen(false)}
        onRefresh={refreshWorkflows}
        onRunWorkflow={(wf) => void handleRunWorkflow(wf)}
        onRunCustomInstruction={(prompt, epId) =>
          void handleRunParameterizedInstruction(prompt, epId)
        }
        onNotify={notify}
      />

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
