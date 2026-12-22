import React, { useState } from "react";
import {
  Compass,
  Dices,
  FlaskConical,
  ListPlus,
  Mic,
  MicOff,
  Pause,
  Play,
  Send,
  Square,
  StepForward,
  Timer,
  VolumeX,
  Sparkles,
  Loader2,
  X,
  Zap,
} from "lucide-react";
import type { AgentStateSnapshot, AppSettings, WorkflowRecord } from "@/types";
import type { VoiceState } from "@/voice/voiceEngine";

interface CommandBarProps {
  instruction: string;
  onInstructionChange: (val: string) => void;
  onSubmit: () => void;
  onInjectGuidance?: () => void;
  onEnqueueTask?: () => void;
  onRemoveQueuedTask?: (queueId: string) => void;
  onClearTaskQueue?: () => void;
  onStop: () => void;
  onPause: () => void;
  onResume: () => void;
  onStepOnce?: () => void;
  agentState: AgentStateSnapshot;
  settings: AppSettings;
  hasEndpoint: boolean;
  workflows: WorkflowRecord[];
  recentInstructions?: string[];
  miniMode?: boolean;
  continueContext?: boolean;
  onContinueContextChange?: (val: boolean) => void;
  startDelaySec?: number;
  onStartDelayChange?: (sec: number) => void;
  countdownRemaining?: number | null;
  onCancelCountdown?: () => void;
  onToggleDryRun?: (enabled: boolean) => void;
  onToggleStepByStep?: (enabled: boolean) => void;
  onRunWorkflow: (wf: WorkflowRecord) => void;
  onOpenWorkflows: () => void;
  onSurpriseMe?: () => void;
  partyMode?: boolean;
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
  onInjectGuidance,
  onEnqueueTask,
  onRemoveQueuedTask,
  onClearTaskQueue,
  onStop,
  onPause,
  onResume,
  onStepOnce,
  agentState,
  settings,
  hasEndpoint,
  workflows,
  recentInstructions = [],
  miniMode = false,
  continueContext = false,
  onContinueContextChange,
  startDelaySec = 0,
  onStartDelayChange,
  countdownRemaining = null,
  onCancelCountdown,
  onToggleDryRun,
  onToggleStepByStep,
  onRunWorkflow,
  onOpenWorkflows,
  onSurpriseMe,
  partyMode = false,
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
  const pinnedWorkflows = workflows.filter((w) => w.pinned).slice(0, 5);
  const metrics = agentState.metrics;
  const [historyIdx, setHistoryIdx] = useState<number>(-1);
  const [draftBeforeHistory, setDraftBeforeHistory] = useState<string>("");

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      setHistoryIdx(-1);
      if (isRunning && onInjectGuidance && instruction.trim()) {
        onInjectGuidance();
      } else if (!isRunning && instruction.trim()) {
        onSubmit();
      }
      return;
    }

    if (!isRunning && recentInstructions.length > 0 && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      const target = e.currentTarget;
      const singleLine = !instruction.includes("\n");
      const atStart = target.selectionStart === 0 && target.selectionEnd === 0;
      const atEnd =
        target.selectionStart === instruction.length &&
        target.selectionEnd === instruction.length;
      if (e.key === "ArrowUp" && (e.altKey || instruction === "" || (singleLine && atStart))) {
        e.preventDefault();
        if (historyIdx === -1) {
          setDraftBeforeHistory(instruction);
        }
        const nextIdx = Math.min(recentInstructions.length - 1, historyIdx + 1);
        setHistoryIdx(nextIdx);
        onInstructionChange(recentInstructions[nextIdx]);
      } else if (e.key === "ArrowDown" && historyIdx >= 0 && (e.altKey || (singleLine && atEnd))) {
        e.preventDefault();
        const nextIdx = historyIdx - 1;
        setHistoryIdx(nextIdx);
        onInstructionChange(nextIdx < 0 ? draftBeforeHistory : recentInstructions[nextIdx]);
      }
    }
  };

  return (
    <section
      className={`command-card ${isRunning ? "running" : ""} ${partyMode ? "party-mode" : ""}`}
      aria-label="Floating Command Interface"
    >
      <div className="command-input-row">
        <textarea
          id="skydive-command-input"
          className="command-textarea"
          rows={miniMode ? 1 : 2}
          placeholder={
            isRunning
              ? "Guide the running agent (Enter) or click + Queue to chain a follow-up task…"
              : hasEndpoint
              ? "Tell Open Skydive what to do… (Enter to run • /dry /step /blur /queue /help • Ctrl+P Palette)"
              : "Configure an AI endpoint in Settings to get started, or draft your instruction here…"
          }
          value={interimTranscript ? `${instruction}${instruction ? " " : ""}${interimTranscript}` : instruction}
          onChange={(e) => {
            setHistoryIdx(-1);
            onInstructionChange(e.target.value);
          }}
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
              {onInjectGuidance && instruction.trim() && (
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={onInjectGuidance}
                  title="Send live mid-run guidance to the agent without restarting"
                >
                  <Compass size={15} />
                  <span>Guide</span>
                </button>
              )}
              {onEnqueueTask && instruction.trim() && (
                <button
                  type="button"
                  className="btn"
                  onClick={onEnqueueTask}
                  title="Queue this instruction to run automatically after the current task finishes"
                >
                  <ListPlus size={15} />
                  <span>+ Queue</span>
                </button>
              )}
              {agentState.paused ? (
                <>
                  {onStepOnce && (
                    <button
                      type="button"
                      className="btn"
                      onClick={onStepOnce}
                      title="Execute exactly one AI step and automatically pause again"
                    >
                      <StepForward size={15} />
                      <span>Step Once</span>
                    </button>
                  )}
                  <button type="button" className="btn btn-primary" onClick={onResume}>
                    <Play size={15} />
                    <span>Resume</span>
                  </button>
                </>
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
          ) : countdownRemaining !== null ? (
            <button
              type="button"
              className="btn btn-warning"
              onClick={onCancelCountdown}
              title="Cancel delayed launch"
            >
              <Timer size={15} />
              <span>Starting in {countdownRemaining}s (Cancel)</span>
            </button>
          ) : (
            <>
              {!miniMode && onStartDelayChange && (
                <select
                  className="select"
                  aria-label="Start delay"
                  style={{ width: "auto", padding: "7px 8px", fontSize: 12 }}
                  value={startDelaySec}
                  onChange={(e) => onStartDelayChange(Number(e.target.value))}
                  title="Optional countdown before starting so you can focus another app"
                >
                  <option value={0}>Now</option>
                  <option value={3}>3s delay</option>
                  <option value={5}>5s delay</option>
                  <option value={10}>10s delay</option>
                </select>
              )}
              {!miniMode && onSurpriseMe && (
                <button
                  type="button"
                  className="btn btn-icon"
                  onClick={onSurpriseMe}
                  title="Surprise Me! Fill a random desktop prompt idea (/surprise)"
                  aria-label="Surprise me with a random prompt"
                >
                  <Dices size={16} />
                </button>
              )}
              <button
                type="button"
                className="btn btn-primary"
                onClick={onSubmit}
                disabled={!instruction.trim() || !hasEndpoint}
                title={hasEndpoint ? "Run instruction" : "Add an AI endpoint in Settings first"}
              >
                <Send size={15} />
                <span>{settings.agent.dry_run_mode ? "Simulate" : "Run"}</span>
              </button>
            </>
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

          {metrics && metrics.total_tokens > 0 && (() => {
            const cap = settings.agent.max_tokens_per_task;
            const hasCap = typeof cap === "number" && cap > 0;
            const pct = hasCap ? Math.min(999, Math.round((metrics.total_tokens / cap) * 100)) : 0;
            const cls = hasCap
              ? pct >= 100
                ? "badge-danger"
                : pct >= 80
                ? "badge-warning"
                : "badge-purple"
              : "badge-purple";
            return (
              <span
                className={`badge ${cls}`}
                data-testid="token-budget-badge"
                title={
                  hasCap
                    ? `Token budget: ${metrics.total_tokens.toLocaleString()} / ${cap.toLocaleString()} (${pct}%)`
                    : "Total model tokens used in this session"
                }
              >
                {hasCap
                  ? `${metrics.total_tokens.toLocaleString()} / ${cap.toLocaleString()} tok (${pct}%)`
                  : `${metrics.total_tokens.toLocaleString()} tok`}
              </span>
            );
          })()}

          {metrics && (metrics.estimated_cost_usd ?? 0) > 0 && (() => {
            const spent = metrics.estimated_cost_usd ?? 0;
            const costCap = settings.agent.max_cost_usd_per_task;
            const hasCostCap = typeof costCap === "number" && costCap > 0;
            const pct = hasCostCap ? Math.min(999, Math.round((spent / costCap) * 100)) : 0;
            const cls = hasCostCap
              ? pct >= 100
                ? "badge-danger"
                : pct >= 80
                ? "badge-warning"
                : "badge-success"
              : "badge-neutral";
            return (
              <span
                className={`badge ${cls}`}
                data-testid="cost-budget-badge"
                title={
                  hasCostCap
                    ? `Estimated spend: $${spent.toFixed(4)} / $${costCap.toFixed(4)} USD (${pct}%)`
                    : `Estimated model spend: $${spent.toFixed(4)} USD`
                }
              >
                {hasCostCap
                  ? `$${spent.toFixed(4)} / $${costCap.toFixed(2)} (${pct}%)`
                  : `$${spent.toFixed(4)}`}
              </span>
            );
          })()}

          {metrics && metrics.elapsed_ms > 0 && (
            <span className="badge badge-neutral">
              {(metrics.elapsed_ms / 1000).toFixed(1)}s
            </span>
          )}

          {agentState.current_action && (
            <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>
              {agentState.current_action}
            </span>
          )}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
          {onToggleDryRun && (
            <button
              type="button"
              className={`btn btn-sm ${settings.agent.dry_run_mode ? "btn-warning" : ""}`}
              onClick={() => onToggleDryRun(!settings.agent.dry_run_mode)}
              title="Simulate AI planning and safety checks without moving mouse or typing"
              aria-label="Toggle dry-run simulation mode"
            >
              <FlaskConical size={12} />
              <span>{settings.agent.dry_run_mode ? "Dry-Run ON" : "Dry-Run"}</span>
            </button>
          )}
          {onToggleStepByStep && (
            <button
              type="button"
              className={`btn btn-sm ${settings.agent.step_by_step_mode ? "btn-primary" : ""}`}
              onClick={() => onToggleStepByStep(!settings.agent.step_by_step_mode)}
              title="Automatically pause after each AI step so you can inspect and single-step"
              aria-label="Toggle step-by-step mode"
            >
              <StepForward size={12} />
              <span>{settings.agent.step_by_step_mode ? "Step Mode ON" : "Step Mode"}</span>
            </button>
          )}
          {!isRunning && agentState.session_id && onContinueContextChange && (
            <label
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: 5,
                fontSize: 11.5,
                color: "var(--text-secondary)",
                cursor: "pointer",
              }}
              title="Carry over the previous task's summary as follow-up context"
            >
              <input
                type="checkbox"
                checked={continueContext}
                onChange={(e) => onContinueContextChange(e.target.checked)}
              />
              Follow-up context
            </label>
          )}
          <span className="badge badge-neutral" title="Global emergency stop shortcut">
            Emergency Stop: {settings.shortcuts.global_stop_shortcut}
          </span>
        </div>
      </div>

      {(agentState.queued_tasks?.length ?? 0) > 0 && (
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 6,
            flexWrap: "wrap",
            paddingTop: 6,
            borderTop: "1px solid var(--border-subtle)",
          }}
          aria-label="Sequential Task Queue"
        >
          <span className="badge badge-purple">
            Queue ({agentState.queued_tasks!.length})
          </span>
          {agentState.queued_tasks!.map((item, idx) => (
            <span
              key={item.id}
              className="badge badge-neutral"
              style={{ display: "inline-flex", alignItems: "center", gap: 5, maxWidth: 280 }}
              title={item.instruction}
            >
              <span>
                #{idx + 1}: {item.instruction.slice(0, 36)}
                {item.instruction.length > 36 ? "…" : ""}
              </span>
              {onRemoveQueuedTask && (
                <button
                  type="button"
                  className="btn-ghost"
                  style={{ border: "none", padding: 0, cursor: "pointer", display: "inline-flex" }}
                  aria-label={`Remove queued task ${idx + 1}`}
                  onClick={() => onRemoveQueuedTask(item.id)}
                >
                  <X size={11} />
                </button>
              )}
            </span>
          ))}
          {onClearTaskQueue && (
            <button
              type="button"
              className="btn btn-sm btn-ghost"
              style={{ marginLeft: "auto", fontSize: 11 }}
              onClick={onClearTaskQueue}
            >
              Clear Queue
            </button>
          )}
        </div>
      )}

      {!isRunning && !miniMode && (
        <div className="example-chips">
          <Sparkles size={13} style={{ color: "var(--text-muted)" }} />
          {pinnedWorkflows.map((wf) => (
            <button
              key={wf.id}
              type="button"
              className="chip-btn"
              title={wf.instruction}
              onClick={() => onInstructionChange(wf.instruction)}
              onDoubleClick={() => hasEndpoint && onRunWorkflow(wf)}
            >
              {wf.name}
            </button>
          ))}
          <button
            type="button"
            className="chip-btn"
            style={{ borderColor: "var(--accent)", color: "var(--accent-hover)" }}
            onClick={onOpenWorkflows}
          >
            <Zap size={11} style={{ verticalAlign: "-1px", marginRight: 3 }} />
            All Workflows ({workflows.length})
          </button>
        </div>
      )}
    </section>
  );
};
