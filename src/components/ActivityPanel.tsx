import React, { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  BookmarkPlus,
  CheckCircle2,
  Clock,
  Code2,
  Copy,
  Download,
  Eye,
  EyeOff,
  HelpCircle,
  History,
  Info,
  KeyRound,
  Lock,
  Play,
  RotateCcw,
  Search,
  ShieldAlert,
  Sparkles,
  Trash2,
  XCircle,
} from "lucide-react";
import type {
  AgentStateSnapshot,
  ApprovalDecision,
  TaskCheckpointRecord,
  TaskEventRecord,
  TaskSessionRecord,
} from "@/types";
import { computePilotRank } from "@/utils/fun";

interface ActivityPanelProps {
  agentState: AgentStateSnapshot;
  events: TaskEventRecord[];
  streamBuffer: string;
  sessions: TaskSessionRecord[];
  privacyBlurMode?: boolean;
  onApprove: (approvalId: string, decision: ApprovalDecision) => void;
  onReplyToQuestion: (reply: string, isSensitive: boolean) => void;
  onReplyWithVault?: (vaultEntryId: string) => void;
  onExportMarkdown?: (sessionId: string) => void;
  onExportJson?: (sessionId: string) => void;
  onCopyResult?: (text: string) => void;
  onRerunInstruction?: (instruction: string) => void;
  onRetryTask?: (instruction: string) => void;
  onSaveAsWorkflow?: (instruction: string) => void;
  onDeleteSession?: (sessionId: string) => void;
  onSelectHistorySession: (sessionId: string) => void;
  selectedHistoryId: string | null;
  historyEvents: TaskEventRecord[];
  historyCheckpoints?: TaskCheckpointRecord[];
}

function formatTime(iso: string): string {
  try {
    return new Date(iso).toLocaleTimeString([], {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
  } catch {
    return "";
  }
}

function eventIcon(kind: string) {
  switch (kind) {
    case "completed":
    case "approval_granted":
      return <CheckCircle2 size={15} style={{ color: "var(--success)", flexShrink: 0, marginTop: 2 }} />;
    case "warning":
    case "approval_requested":
      return <AlertTriangle size={15} style={{ color: "var(--warning)", flexShrink: 0, marginTop: 2 }} />;
    case "error":
    case "approval_denied":
    case "cancelled":
      return <XCircle size={15} style={{ color: "var(--danger)", flexShrink: 0, marginTop: 2 }} />;
    case "question":
      return <HelpCircle size={15} style={{ color: "var(--accent)", flexShrink: 0, marginTop: 2 }} />;
    case "reasoning":
      return <Sparkles size={15} style={{ color: "var(--purple)", flexShrink: 0, marginTop: 2 }} />;
    default:
      return <Info size={15} style={{ color: "var(--accent)", flexShrink: 0, marginTop: 2 }} />;
  }
}

export const ActivityPanel: React.FC<ActivityPanelProps> = ({
  agentState,
  events,
  streamBuffer,
  sessions,
  privacyBlurMode = false,
  onApprove,
  onReplyToQuestion,
  onReplyWithVault,
  onExportMarkdown,
  onExportJson,
  onCopyResult,
  onRerunInstruction,
  onRetryTask,
  onSaveAsWorkflow,
  onDeleteSession,
  onSelectHistorySession,
  selectedHistoryId,
  historyEvents,
  historyCheckpoints = [],
}) => {
  const [tab, setTab] = useState<"live" | "history">("live");
  const [liveFilter, setLiveFilter] = useState<"all" | "actions" | "reasoning" | "alerts">("all");
  const [liveQuery, setLiveQuery] = useState("");
  const [showApprovalPayload, setShowApprovalPayload] = useState(false);
  const [historyQuery, setHistoryQuery] = useState("");
  const [historyStatusFilter, setHistoryStatusFilter] = useState("all");
  const [denyReason, setDenyReason] = useState("");
  const [replyText, setReplyText] = useState("");
  const [maskReply, setMaskReply] = useState(false);
  const [revealReply, setRevealReply] = useState(false);

  const filteredSessions = sessions.filter((s) => {
    if (historyStatusFilter !== "all" && s.status !== historyStatusFilter) return false;
    const q = historyQuery.trim().toLowerCase();
    if (!q) return true;
    return (
      s.instruction.toLowerCase().includes(q) ||
      (s.model_id ?? "").toLowerCase().includes(q) ||
      (s.summary ?? "").toLowerCase().includes(q)
    );
  });

  const approval = agentState.pending_approval;
  const question = agentState.pending_question;

  const filteredLiveEvents = events.filter((ev) => {
    const matchesTab =
      liveFilter === "all"
        ? true
        : liveFilter === "actions"
        ? ev.kind === "action"
        : liveFilter === "reasoning"
        ? ev.kind === "reasoning"
        : ["warning", "error", "approval_requested", "approval_denied", "cancelled"].includes(
            ev.kind
          );
    if (!matchesTab) return false;
    const q = liveQuery.trim().toLowerCase();
    if (!q) return true;
    return (
      ev.title.toLowerCase().includes(q) ||
      ev.detail.toLowerCase().includes(q) ||
      ev.kind.toLowerCase().includes(q)
    );
  });

  const handleCopyTimeline = () => {
    const lines = filteredLiveEvents.map(
      (ev) => `[${formatTime(ev.timestamp)}] [${ev.kind.toUpperCase()}] ${ev.title} — ${ev.detail}`
    );
    const joined = lines.join("\n");
    if (onCopyResult) {
      onCopyResult(joined);
    } else if (navigator.clipboard) {
      void navigator.clipboard.writeText(joined);
    }
  };

  useEffect(() => {
    setShowApprovalPayload(false);
  }, [approval?.id]);

  useEffect(() => {
    if (question) {
      setMaskReply(Boolean(question.is_sensitive) || privacyBlurMode);
      setRevealReply(false);
    }
  }, [question?.id, question?.is_sensitive, privacyBlurMode]);

  const handleSendReply = (answer: string) => {
    const trimmed = answer.trim();
    if (!trimmed) return;
    onReplyToQuestion(trimmed, maskReply || Boolean(question?.is_sensitive));
    setReplyText("");
    setRevealReply(false);
  };

  return (
    <section className="panel" aria-label="Activity Panel">
      <div className="panel-header">
        <div className="panel-title">
          <Activity size={15} style={{ color: "var(--accent)" }} />
          <span>Activity &amp; Reasoning</span>
        </div>
        <div className="tabs-bar">
          <button
            type="button"
            className={`tab-btn ${tab === "live" ? "active" : ""}`}
            onClick={() => setTab("live")}
          >
            Live ({events.length})
          </button>
          <button
            type="button"
            className={`tab-btn ${tab === "history" ? "active" : ""}`}
            onClick={() => setTab("history")}
          >
            <History size={12} style={{ verticalAlign: "-1px", marginRight: 4 }} />
            History ({sessions.length})
          </button>
        </div>
      </div>

      <div className="panel-body">
        {tab === "live" ? (
          <>
            {/* Interactive Consequential Action Approval Gate */}
            {approval && (
              <div className="approval-card" role="alertdialog" aria-label="User approval required">
                <div className="approval-title">
                  <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    <ShieldAlert size={16} />
                    Confirmation Required Before Action
                  </span>
                  <span className="badge badge-danger">Risk: {approval.risk_level}</span>
                </div>

                <div style={{ fontWeight: 600 }}>{approval.action_label}</div>
                {approval.window_title && (
                  <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                    Active window: <strong>{approval.window_title}</strong>
                    {approval.target_x !== null && approval.target_y !== null
                      ? ` • Target (${approval.target_x}, ${approval.target_y})`
                      : ""}
                  </div>
                )}

                {approval.reasons.length > 0 && (
                  <ul className="approval-reasons">
                    {approval.reasons.map((r, i) => (
                      <li key={i}>{r}</li>
                    ))}
                  </ul>
                )}

                {approval.action_detail && (
                  <div>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={() => setShowApprovalPayload((p) => !p)}
                    >
                      <Code2 size={12} />{" "}
                      {showApprovalPayload ? "Hide Action Payload" : "Inspect Action Payload"}
                    </button>
                    {showApprovalPayload && (
                      <pre
                        className="stream-box"
                        aria-label="Approval action payload"
                        style={{ marginTop: 6, maxHeight: 120, whiteSpace: "pre-wrap" }}
                      >
                        {(() => {
                          try {
                            return JSON.stringify(JSON.parse(approval.action_detail), null, 2);
                          } catch {
                            return approval.action_detail;
                          }
                        })()}
                      </pre>
                    )}
                  </div>
                )}

                <input
                  className="input"
                  placeholder="Optional note if denying (helps agent choose another approach)…"
                  value={denyReason}
                  onChange={(e) => setDenyReason(e.target.value)}
                />

                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={() => {
                      onApprove(approval.id, { decision: "approve" });
                      setDenyReason("");
                    }}
                  >
                    Approve Action
                  </button>
                  {approval.can_trust_window_for_session && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      title="Trust non-destructive actions in this window for the remainder of this task (High-risk actions still ask confirmation)"
                      onClick={() => {
                        onApprove(approval.id, { decision: "approve_for_session" });
                        setDenyReason("");
                      }}
                    >
                      Trust Window (Session)
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      onApprove(approval.id, { decision: "approve_and_pause" });
                      setDenyReason("");
                    }}
                  >
                    Approve &amp; Pause After
                  </button>
                  <button
                    type="button"
                    className="btn btn-danger btn-sm"
                    onClick={() => {
                      onApprove(approval.id, {
                        decision: "deny",
                        reason: denyReason.trim() || "Denied by user",
                      });
                      setDenyReason("");
                    }}
                  >
                    Deny
                  </button>
                </div>
              </div>
            )}

            {/* Interactive Clarification Prompt */}
            {question && (
              <div className="question-card" role="dialog" aria-label="Agent clarification request">
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6, flexWrap: "wrap" }}>
                  <span style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 650, color: "var(--accent-hover)" }}>
                    <HelpCircle size={16} />
                    <span>Open Skydive needs clarification</span>
                  </span>
                  {maskReply && (
                    <span className="badge badge-warning">
                      <Lock size={11} />
                      Sensitive reply — blurred &amp; redacted from logs
                    </span>
                  )}
                </div>
                <div>{question.question}</div>
                {question.suggested_vault_entries &&
                  question.suggested_vault_entries.length > 0 &&
                  onReplyWithVault && (
                    <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                      <span style={{ fontSize: 11.5, fontWeight: 600, color: "var(--warning)" }}>
                        1-Click Encrypted Vault Fill:
                      </span>
                      {question.suggested_vault_entries.map((entry) => (
                        <button
                          key={entry.id}
                          type="button"
                          className="btn btn-warning btn-sm"
                          onClick={() => onReplyWithVault(entry.id)}
                          title="Fill directly from Windows Credential Manager without showing secret on screen"
                        >
                          <KeyRound size={12} />
                          <span>
                            Fill from Vault: {entry.label}
                            {entry.username ? ` (${entry.username})` : ""}
                          </span>
                        </button>
                      ))}
                    </div>
                  )}
                {question.options.length > 0 && (
                  <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                    {question.options.map((opt) => (
                      <button
                        key={opt}
                        type="button"
                        className="btn btn-sm"
                        onClick={() => handleSendReply(opt)}
                      >
                        {opt}
                      </button>
                    ))}
                  </div>
                )}
                <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                  <input
                    className={`input ${maskReply && !revealReply ? "sensitive-input-blurred" : ""}`}
                    type={maskReply && !revealReply ? "password" : "text"}
                    autoComplete="off"
                    placeholder={
                      maskReply
                        ? "Enter sensitive value (masked & redacted from history)…"
                        : "Type your reply…"
                    }
                    value={replyText}
                    onChange={(e) => setReplyText(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") handleSendReply(replyText);
                    }}
                    aria-label="Clarification reply"
                  />
                  <button
                    type="button"
                    className={`btn btn-sm ${maskReply ? "btn-warning" : ""}`}
                    onClick={() => {
                      setMaskReply((prev) => !prev);
                      setRevealReply(false);
                    }}
                    title="Toggle sensitive input blur and log redaction"
                    aria-label="Toggle sensitive reply mask"
                  >
                    <Lock size={13} />
                  </button>
                  {maskReply && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => setRevealReply((prev) => !prev)}
                      title={revealReply ? "Hide input" : "Temporarily peek at input"}
                      aria-label={revealReply ? "Hide sensitive reply" : "Reveal sensitive reply"}
                    >
                      {revealReply ? <EyeOff size={13} /> : <Eye size={13} />}
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={() => handleSendReply(replyText)}
                  >
                    Reply
                  </button>
                </div>
              </div>
            )}

            {/* Current Reasoning & Structured Plan */}
            {(agentState.reasoning_summary || streamBuffer || agentState.plan_steps.length > 0) && (
              <div className="reasoning-card">
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                  <span style={{ fontWeight: 600, fontSize: 12.5 }}>Current AI Reasoning</span>
                  {agentState.model_id && (
                    <span className="badge badge-neutral">{agentState.model_id}</span>
                  )}
                </div>

                {agentState.reasoning_summary && (
                  <div style={{ fontSize: 13 }}>{agentState.reasoning_summary}</div>
                )}

                {agentState.plan_steps.length > 0 && (
                  <ol className="plan-list">
                    {agentState.plan_steps.map((step, i) => (
                      <li key={i}>{step}</li>
                    ))}
                  </ol>
                )}

                {agentState.status === "thinking" && streamBuffer && (
                  <div
                    className={`stream-box ${privacyBlurMode ? "privacy-blur-text" : ""}`}
                    aria-label="Streaming model response"
                  >
                    {streamBuffer}
                  </div>
                )}
              </div>
            )}

            {/* Live Telemetry & Metrics Strip with UIA/Coord Ratio Bar */}
            {agentState.metrics &&
              (agentState.metrics.actions_executed > 0 || agentState.metrics.total_tokens > 0) && (
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                    <span className="badge badge-neutral">
                      Actions: {agentState.metrics.actions_executed} (UIA: {agentState.metrics.uia_actions}, Coord: {agentState.metrics.coordinate_actions})
                    </span>
                    {agentState.metrics.total_tokens > 0 && (
                      <span className="badge badge-purple">
                        Tokens: {agentState.metrics.total_tokens.toLocaleString()} ({agentState.metrics.prompt_tokens.toLocaleString()} in / {agentState.metrics.completion_tokens.toLocaleString()} out)
                      </span>
                    )}
                    {(agentState.metrics.estimated_cost_usd ?? 0) > 0 && (
                      <span
                        className="badge badge-success"
                        data-testid="activity-cost-badge"
                        title="Estimated USD model spend computed from endpoint input/output pricing"
                      >
                        Est. Spend: ${(agentState.metrics.estimated_cost_usd ?? 0).toFixed(4)}
                      </span>
                    )}
                    {(agentState.metrics.model_calls ?? 0) > 0 && (
                      <span
                        className="badge badge-neutral"
                        title="Model calls completed, average latency, and most recent response latency"
                      >
                        {agentState.metrics.model_calls} call(s) •{" "}
                        {agentState.metrics.total_model_latency_ms
                          ? `avg ${(
                              agentState.metrics.total_model_latency_ms /
                              Math.max(1, agentState.metrics.model_calls!) /
                              1000
                            ).toFixed(2)}s`
                          : `${((agentState.metrics.last_model_latency_ms ?? 0) / 1000).toFixed(2)}s last`}
                      </span>
                    )}
                    {agentState.metrics.sensitive_regions_blurred > 0 && (
                      <span className="badge badge-warning">
                        Blurred Regions: {agentState.metrics.sensitive_regions_blurred}
                      </span>
                    )}
                    {agentState.session_id && (onExportMarkdown || onExportJson) && (
                      <div style={{ display: "flex", gap: 4, marginLeft: "auto" }}>
                        {onExportMarkdown && (
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() => onExportMarkdown(agentState.session_id!)}
                          >
                            <Download size={12} /> MD
                          </button>
                        )}
                        {onExportJson && (
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() => onExportJson(agentState.session_id!)}
                          >
                            <Download size={12} /> JSON
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                  {agentState.metrics.actions_executed > 0 && (
                    <div
                      title={`Semantic UIA grounding ratio: ${Math.round(
                        (agentState.metrics.uia_actions /
                          Math.max(1, agentState.metrics.actions_executed)) *
                          100
                      )}%`}
                      style={{
                        height: 4,
                        borderRadius: 999,
                        background: "var(--bg-input)",
                        overflow: "hidden",
                        display: "flex",
                      }}
                    >
                      <div
                        style={{
                          width: `${Math.round(
                            (agentState.metrics.uia_actions /
                              Math.max(1, agentState.metrics.actions_executed)) *
                              100
                          )}%`,
                          background: "var(--accent)",
                        }}
                      />
                      <div style={{ flex: 1, background: "var(--purple)" }} />
                    </div>
                  )}
                </div>
              )}

            {/* Final Answer / Error Card */}
            {agentState.final_message && agentState.status === "completed" && (
              <div className="event-item kind-completed">
                <CheckCircle2 size={16} style={{ color: "var(--success)", flexShrink: 0, marginTop: 2 }} />
                <div className="event-content">
                  <div className="event-head">
                    <div className="event-title">Task Result</div>
                    <div style={{ display: "flex", gap: 6 }}>
                      {onCopyResult && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onCopyResult(agentState.final_message!)}
                          title="Copy final answer to clipboard"
                        >
                          <Copy size={12} /> Copy
                        </button>
                      )}
                      {onSaveAsWorkflow && agentState.instruction && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onSaveAsWorkflow(agentState.instruction!)}
                          title="Save this task as a reusable workflow"
                        >
                          <BookmarkPlus size={12} /> Save Workflow
                        </button>
                      )}
                    </div>
                  </div>
                  <div className="event-detail" style={{ color: "var(--text-primary)" }}>
                    {agentState.final_message}
                  </div>
                </div>
              </div>
            )}

            {agentState.error_message && agentState.status === "error" && (
              <div className="event-item kind-error">
                <XCircle size={16} style={{ color: "var(--danger)", flexShrink: 0, marginTop: 2 }} />
                <div className="event-content">
                  <div className="event-head">
                    <div className="event-title">Execution Stopped</div>
                    {onRetryTask && agentState.instruction && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => onRetryTask(agentState.instruction!)}
                      >
                        <RotateCcw size={12} /> Retry Task
                      </button>
                    )}
                  </div>
                  <div className="event-detail" style={{ color: "var(--text-primary)" }}>
                    {agentState.error_message}
                  </div>
                </div>
              </div>
            )}

            {/* Timeline */}
            {events.length === 0 ? (
              <div
                style={{
                  textAlign: "center",
                  padding: "28px 16px",
                  color: "var(--text-muted)",
                }}
              >
                <Clock size={26} style={{ opacity: 0.5, marginBottom: 6 }} />
                <div>No actions yet. Enter an instruction above or press the mic to begin.</div>
              </div>
            ) : (
              <>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                  {(
                    [
                      ["all", `All (${events.length})`],
                      ["actions", "Actions"],
                      ["reasoning", "Reasoning"],
                      ["alerts", "Warnings & Errors"],
                    ] as const
                  ).map(([key, label]) => (
                    <button
                      key={key}
                      type="button"
                      className={`tab-btn ${liveFilter === key ? "active" : ""}`}
                      onClick={() => setLiveFilter(key)}
                    >
                      {label}
                    </button>
                  ))}
                  <div style={{ display: "flex", alignItems: "center", gap: 4, marginLeft: "auto" }}>
                    <div style={{ position: "relative", display: "flex", alignItems: "center" }}>
                      <Search
                        size={12}
                        style={{ position: "absolute", left: 8, color: "var(--text-muted)", pointerEvents: "none" }}
                      />
                      <input
                        className="input"
                        style={{ padding: "4px 8px 4px 24px", fontSize: 12, width: 150 }}
                        placeholder="Search timeline…"
                        aria-label="Filter live events"
                        value={liveQuery}
                        onChange={(e) => setLiveQuery(e.target.value)}
                      />
                    </div>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={handleCopyTimeline}
                      title="Copy visible live events to clipboard"
                      aria-label="Copy timeline"
                    >
                      <Copy size={12} />
                    </button>
                  </div>
                </div>
                <div className="event-list">
                  {filteredLiveEvents.length === 0 ? (
                    <div style={{ fontSize: 12, color: "var(--text-muted)", padding: 10 }}>
                      No events match this filter.
                    </div>
                  ) : (
                    filteredLiveEvents.map((ev) => (
                      <div key={ev.id} className={`event-item kind-${ev.kind}`}>
                        {eventIcon(ev.kind)}
                        <div className="event-content">
                          <div className="event-head">
                            <span className="event-title">{ev.title}</span>
                            <span className="event-time">{formatTime(ev.timestamp)}</span>
                          </div>
                          <div
                            className={`event-detail ${
                              privacyBlurMode && ev.kind !== "instruction" && ev.kind !== "completed"
                                ? "privacy-blur-text"
                                : ""
                            }`}
                          >
                            {ev.detail}
                          </div>
                        </div>
                      </div>
                    ))
                  )}
                </div>
              </>
            )}
          </>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {sessions.length > 0 && (() => {
              const completed = sessions.filter((s) => s.status === "completed").length;
              const rate = Math.round((completed / sessions.length) * 100);
              const totalSteps = sessions.reduce((acc, s) => acc + (s.step_count || 0), 0);
              const { rank } = computePilotRank(completed);
              return (
                <div
                  data-testid="history-analytics-bar"
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    flexWrap: "wrap",
                    gap: 6,
                    padding: "7px 10px",
                    borderRadius: 8,
                    background: "var(--bg-input)",
                    border: "1px solid var(--border-subtle)",
                    fontSize: 12,
                  }}
                >
                  <span style={{ fontWeight: 650, color: "var(--accent-hover)" }}>
                    Pilot Rank: {rank}
                  </span>
                  <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                    <span className="badge badge-neutral">{sessions.length} runs</span>
                    <span className="badge badge-success">{rate}% success</span>
                    <span className="badge badge-purple">{totalSteps} steps</span>
                  </div>
                </div>
              );
            })()}
            {sessions.length > 0 && (
              <div style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap" }}>
                <div style={{ position: "relative", flex: 1, minWidth: 160 }}>
                  <Search
                    size={13}
                    style={{
                      position: "absolute",
                      left: 9,
                      top: "50%",
                      transform: "translateY(-50%)",
                      color: "var(--text-muted)",
                    }}
                  />
                  <input
                    className="input"
                    style={{ paddingLeft: 28, fontSize: 12 }}
                    aria-label="Search task history"
                    placeholder="Filter history by instruction, summary, or model…"
                    value={historyQuery}
                    onChange={(e) => setHistoryQuery(e.target.value)}
                  />
                </div>
                <select
                  className="select"
                  aria-label="Filter history status"
                  style={{ width: "auto", fontSize: 12, padding: "6px 8px" }}
                  value={historyStatusFilter}
                  onChange={(e) => setHistoryStatusFilter(e.target.value)}
                >
                  <option value="all">All statuses</option>
                  <option value="completed">Completed</option>
                  <option value="error">Error</option>
                  <option value="cancelled">Cancelled</option>
                </select>
              </div>
            )}
            {filteredSessions.length === 0 ? (
              <div style={{ color: "var(--text-muted)", textAlign: "center", padding: 24 }}>
                {sessions.length === 0
                  ? "No past task sessions recorded."
                  : "No task sessions match your current filter."}
              </div>
            ) : (
              filteredSessions.map((s) => (
                <div key={s.id} className="section-card" style={{ padding: 10, gap: 6 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
                    <button
                      type="button"
                      className="btn-ghost"
                      style={{
                        textAlign: "left",
                        fontWeight: 600,
                        padding: 0,
                        border: "none",
                        cursor: "pointer",
                        flex: 1,
                      }}
                      onClick={() => onSelectHistorySession(s.id)}
                    >
                      {s.instruction}
                    </button>
                    <span
                      className={`badge ${
                        s.status === "completed"
                          ? "badge-success"
                          : s.status === "error" || s.status === "cancelled"
                          ? "badge-danger"
                          : "badge-neutral"
                      }`}
                    >
                      {s.status} ({s.step_count} steps)
                    </span>
                  </div>
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 6, flexWrap: "wrap", fontSize: 11.5, color: "var(--text-muted)" }}>
                    <span>
                      {s.model_id ?? "Unknown model"} • {new Date(s.created_at).toLocaleString()}
                    </span>
                    <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                      {onRerunInstruction && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onRerunInstruction(s.instruction)}
                          title="Load this instruction into the command bar"
                        >
                          <Play size={12} /> Re-run
                        </button>
                      )}
                      {onSaveAsWorkflow && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onSaveAsWorkflow(s.instruction)}
                          title="Save this instruction as a reusable workflow"
                        >
                          <BookmarkPlus size={12} /> Workflow
                        </button>
                      )}
                      {onExportMarkdown && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onExportMarkdown(s.id)}
                          title="Export session report as Markdown"
                        >
                          <Download size={12} /> MD
                        </button>
                      )}
                      {onExportJson && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onExportJson(s.id)}
                          title="Export full structured session audit log as JSON"
                        >
                          <Download size={12} /> JSON
                        </button>
                      )}
                      {onDeleteSession && (
                        <button
                          type="button"
                          className="btn btn-sm btn-ghost"
                          onClick={() => onDeleteSession(s.id)}
                          title="Delete this session from history"
                          aria-label="Delete session"
                        >
                          <Trash2 size={12} />
                        </button>
                      )}
                    </div>
                  </div>
                  {s.summary && (
                    <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>{s.summary}</div>
                  )}
                  {selectedHistoryId === s.id && historyCheckpoints.length > 0 && (
                    <div
                      data-testid="history-checkpoints-list"
                      style={{
                        marginTop: 6,
                        padding: "6px 8px",
                        borderRadius: 6,
                        background: "var(--bg-input)",
                        display: "flex",
                        flexDirection: "column",
                        gap: 4,
                        fontSize: 11.5,
                      }}
                    >
                      <div style={{ fontWeight: 650, color: "var(--accent-hover)" }}>
                        Step Checkpoints ({historyCheckpoints.length})
                      </div>
                      {historyCheckpoints.map((cp) => (
                        <div key={cp.id} style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
                          <span className="badge badge-neutral">Step {cp.step_number}</span>
                          {cp.total_tokens > 0 && (
                            <span className="badge badge-purple">{cp.total_tokens.toLocaleString()} tok</span>
                          )}
                          {cp.estimated_cost_usd > 0 && (
                            <span className="badge badge-success">${cp.estimated_cost_usd.toFixed(4)}</span>
                          )}
                          <span style={{ color: "var(--text-secondary)" }}>{cp.reasoning_summary}</span>
                        </div>
                      ))}
                    </div>
                  )}
                  {selectedHistoryId === s.id && historyEvents.length > 0 && (
                    <div className="event-list" style={{ marginTop: 6 }}>
                      {historyEvents.map((ev) => (
                        <div key={ev.id} className="event-item">
                          {eventIcon(ev.kind)}
                          <div className="event-content">
                            <div className="event-head">
                              <span className="event-title">{ev.title}</span>
                              <span className="event-time">{formatTime(ev.timestamp)}</span>
                            </div>
                            <div
                        className={`event-detail ${
                          privacyBlurMode && ev.kind !== "instruction" && ev.kind !== "completed"
                            ? "privacy-blur-text"
                            : ""
                        }`}
                      >
                        {ev.detail}
                      </div>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              ))
            )}
          </div>
        )}
      </div>
    </section>
  );
};
