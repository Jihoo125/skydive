import React from "react";
import {
  Mic,
  MicOff,
  Pause,
  Play,
  Send,
  Square,
  VolumeX,
  Sparkles,
  Loader2,
} from "lucide-react";
import type { AgentStateSnapshot, AppSettings } from "@/types";
import type { VoiceState } from "@/voice/voiceEngine";

const EXAMPLE_PROMPTS = [
  "Summarize the information displayed in this window.",
  "Open Chrome and search for Python tutorials.",
  "Find the settings menu and enable dark mode.",
  "Open Notepad and draft a short project checklist.",
];

interface CommandBarProps {
  instruction: string;
  onInstructionChange: (val: string) => void;
  onSubmit: () => void;
  onStop: () => void;
  onPause: () => void;
  onResume: () => void;
  agentState: AgentStateSnapshot;
  settings: AppSettings;
  hasEndpoint: boolean;
  voiceState: VoiceState;
  voiceLevel: number;
  interimTranscript: string;
  onVoiceStart: () => void;
  onVoiceStop: () => void;
  onVoiceInterrupt: () => void;
}

const ACTIVE_STATUSES = new Set([
  "observing",
  "thinking",
  "executing",
  "paused",
  "awaiting_approval",
  "awaiting_user_input",
]);

function statusLabel(status: AgentStateSnapshot["status"]): {
  text: string;
  badgeClass: string;
  dotColor: string;
  pulse: boolean;
} {
  switch (status) {
    case "observing":
      return { text: "Observing Desktop", badgeClass: "badge-accent", dotColor: "#38bdf8", pulse: true };
    case "thinking":
      return { text: "Planning Next Step", badgeClass: "badge-purple", dotColor: "#818cf8", pulse: true };
    case "executing":
      return { text: "Executing Action", badgeClass: "badge-accent", dotColor: "#0ea5e9", pulse: true };
    case "paused":
      return { text: "Paused", badgeClass: "badge-warning", dotColor: "#f59e0b", pulse: false };
    case "awaiting_approval":
      return { text: "Awaiting Confirmation", badgeClass: "badge-warning", dotColor: "#f59e0b", pulse: true };
    case "awaiting_user_input":
      return { text: "Needs Your Reply", badgeClass: "badge-accent", dotColor: "#38bdf8", pulse: true };
    case "completed":
      return { text: "Completed", badgeClass: "badge-success", dotColor: "#10b981", pulse: false };
    case "cancelled":
      return { text: "Stopped", badgeClass: "badge-danger", dotColor: "#ef4444", pulse: false };
    case "error":
      return { text: "Error", badgeClass: "badge-danger", dotColor: "#ef4444", pulse: false };
    default:
      return { text: "Ready", badgeClass: "badge-neutral", dotColor: "#64748b", pulse: false };
  }
}

export const CommandBar: React.FC<CommandBarProps> = ({
  instruction,
  onInstructionChange,
  onSubmit,
  onStop,
  onPause,
  onResume,
  agentState,
  settings,
  hasEndpoint,
  voiceState,
  voiceLevel,
  interimTranscript,
  onVoiceStart,
  onVoiceStop,
  onVoiceInterrupt,
}) => {
  const isRunning = ACTIVE_STATUSES.has(agentState.status);
  const badge = statusLabel(agentState.status);
  const isPtt = settings.voice.input_mode === "push_to_talk";

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (!isRunning && instruction.trim()) {
        onSubmit();
      }
    }
  };

  return (
    <section
      className={`command-card ${isRunning ? "running" : ""}`}
      aria-label="Floating Command Interface"
    >
      <div className="command-input-row">
        <textarea
          className="command-textarea"
          rows={2}
          placeholder={
            hasEndpoint
              ? "Tell Open Skydive what to do on your Windows desktop… (Enter to run, Shift+Enter for new line)"
              : "Configure an AI endpoint in Settings to get started, or draft your instruction here…"
          }
          value={interimTranscript ? `${instruction}${instruction ? " " : ""}${interimTranscript}` : instruction}
          onChange={(e) => onInstructionChange(e.target.value)}
          onKeyDown={handleKeyDown}
          aria-label="Desktop agent instruction"
        />

        <div className="command-actions">
          {settings.voice.enabled && (
            <div className="mic-btn-wrapper">
              {voiceState === "listening" ? (
                <button
                  type="button"
                  className="btn btn-warning"
                  onClick={onVoiceStop}
                  onMouseUp={isPtt ? onVoiceStop : undefined}
                  title="Stop listening and transcribe"
                  aria-label="Stop voice recording"
                >
                  <MicOff size={16} />
                  <span>{isPtt ? "Release" : "Stop Mic"}</span>
                  <span
                    className="mic-level-bar"
                    style={{ transform: `scaleX(${Math.max(0.08, voiceLevel)})` }}
                  />
                </button>
              ) : voiceState === "transcribing" ? (
                <button
                  type="button"
                  className="btn btn-warning"
                  onClick={onVoiceInterrupt}
                  title="Cancel transcription"
                >
                  <Loader2 size={16} className="spin" />
                  <span>Cancel Voice</span>
                </button>
              ) : voiceState === "speaking" ? (
                <button
                  type="button"
                  className="btn btn-warning"
                  onClick={onVoiceInterrupt}
                  title="Interrupt voice speech output"
                >
                  <VolumeX size={16} />
                  <span>Mute</span>
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-icon"
                  onMouseDown={isPtt ? onVoiceStart : undefined}
                  onClick={!isPtt ? onVoiceStart : undefined}
                  title={
                    isPtt
                      ? "Hold to speak (Push-to-Talk)"
                      : "Click to start voice input (Voice Activity Detection)"
                  }
                  aria-label="Voice input"
                >
                  <Mic size={16} />
                </button>
              )}
            </div>
          )}

          {isRunning ? (
            <>
              {agentState.paused ? (
                <button type="button" className="btn btn-primary" onClick={onResume}>
                  <Play size={15} />
                  <span>Resume</span>
                </button>
              ) : (
                <button type="button" className="btn" onClick={onPause}>
                  <Pause size={15} />
                  <span>Pause</span>
                </button>
              )}
              <button
                type="button"
                className="btn btn-danger"
                onClick={onStop}
                title={`Emergency Stop (${settings.shortcuts.global_stop_shortcut})`}
              >
                <Square size={14} fill="currentColor" />
                <span>Stop</span>
              </button>
            </>
          ) : (
            <button
              type="button"
              className="btn btn-primary"
              onClick={onSubmit}
              disabled={!instruction.trim() || !hasEndpoint}
              title={hasEndpoint ? "Run instruction" : "Add an AI endpoint in Settings first"}
            >
              <Send size={15} />
              <span>Run</span>
            </button>
          )}
        </div>
      </div>

      <div className="command-meta-row">
        <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
          <span className={`badge ${badge.badgeClass}`}>
            <span
              className={`status-dot ${badge.pulse ? "pulse" : ""}`}
              style={{ background: badge.dotColor }}
            />
            {badge.text}
          </span>

          {agentState.step_number > 0 && (
            <span className="badge badge-neutral">
              Step {agentState.step_number}/{agentState.max_steps}
            </span>
          )}

          {agentState.current_action && (
            <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>
              {agentState.current_action}
            </span>
          )}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          <span className="badge badge-neutral" title="Global emergency stop shortcut">
            Emergency Stop: {settings.shortcuts.global_stop_shortcut}
          </span>
        </div>
      </div>

      {!isRunning && (
        <div className="example-chips">
          <Sparkles size={13} style={{ color: "var(--text-muted)" }} />
          {EXAMPLE_PROMPTS.map((ex) => (
            <button
              key={ex}
              type="button"
              className="chip-btn"
              onClick={() => onInstructionChange(ex)}
            >
              {ex}
            </button>
          ))}
        </div>
      )}
    </section>
  );
};
