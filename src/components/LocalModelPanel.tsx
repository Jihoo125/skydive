import React, { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Download,
  HardDrive,
  Loader2,
  Play,
  RefreshCw,
  Server,
  Square,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import { api, formatError } from "@/api/tauri";
import type {
  LocalLlmProgressEvent,
  LocalLlmStatusSnapshot,
  ModelRecommendation,
} from "@/types";

interface LocalModelPanelProps {
  onRefreshEndpoints: () => Promise<void>;
  onNotify: (msg: string, kind?: "info" | "success" | "error") => void;
}

function formatGiB(bytes: number): string {
  const gb = bytes / (1024 * 1024 * 1024);
  return gb >= 1 ? `${gb.toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / (1024 * 1024)))} MB`;
}

function formatRamMb(mb: number): string {
  if (mb <= 0) return "Unknown";
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`;
}

function serverStateLabel(status: LocalLlmStatusSnapshot["server"]["status"]): {
  text: string;
  badgeClass: string;
} {
  switch (status.state) {
    case "running":
      return { text: "Running", badgeClass: "badge-success" };
    case "starting":
      return { text: "Starting…", badgeClass: "badge-accent" };
    case "stopping":
      return { text: "Stopping…", badgeClass: "badge-warning" };
    case "crashed":
      return { text: "Crashed", badgeClass: "badge-danger" };
    case "error":
      return { text: "Error", badgeClass: "badge-danger" };
    default:
      return { text: "Stopped", badgeClass: "badge-neutral" };
  }
}

export const LocalModelPanel: React.FC<LocalModelPanelProps> = ({
  onRefreshEndpoints,
  onNotify,
}) => {
  const [status, setStatus] = useState<LocalLlmStatusSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [scanningHw, setScanningHw] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [serverBusy, setServerBusy] = useState(false);
  const [progress, setProgress] = useState<LocalLlmProgressEvent | null>(null);

  const [selectedModelId, setSelectedModelId] = useState("qwen3.5-4b-q4");
  const [backendOverride, setBackendOverride] = useState<string>("auto");
  const [mirrorUrl, setMirrorUrl] = useState("https://huggingface.co");
  const [releaseTag, setReleaseTag] = useState("latest");
  const [contextSize, setContextSize] = useState(8192);

  // Explicit download confirmation state (never downloads without user clicking Confirm)
  const [confirmInstallOpen, setConfirmInstallOpen] = useState(false);

  // Granular uninstall controls with explicit confirmation
  const [removeBinaries, setRemoveBinaries] = useState(true);
  const [removeModels, setRemoveModels] = useState(true);
  const [removeEndpoint, setRemoveEndpoint] = useState(true);
  const [confirmUninstallOpen, setConfirmUninstallOpen] = useState(false);
  const [uninstalling, setUninstalling] = useState(false);
  const [showLogs, setShowLogs] = useState(false);

  const syncFromSnapshot = useCallback((snap: LocalLlmStatusSnapshot) => {
    setStatus(snap);
    setSelectedModelId(snap.settings.selected_model_id || "qwen3.5-4b-q4");
    setBackendOverride(snap.settings.backend_override ?? "auto");
    setMirrorUrl(snap.settings.hf_mirror_base_url || "https://huggingface.co");
    setReleaseTag(snap.settings.llama_cpp_release_tag || "latest");
    setContextSize(snap.settings.context_size || 8192);
    if (snap.download_progress) {
      setProgress(snap.download_progress);
      setInstalling(Boolean(snap.download_progress.active));
    }
  }, []);

  const loadStatus = useCallback(async () => {
    setLoading(true);
    try {
      const snap = await api.getLocalLlmStatus();
      if (snap) syncFromSnapshot(snap);
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setLoading(false);
    }
  }, [onNotify, syncFromSnapshot]);

  useEffect(() => {
    void loadStatus();
    let unlisten: (() => void) | null = null;
    void api
      .onLocalLlmProgress((ev) => {
        setProgress(ev);
        setInstalling(ev.active);
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, [loadStatus]);

  const handleRefreshHardware = async () => {
    setScanningHw(true);
    try {
      const snap = await api.detectLocalLlmHardware();
      if (snap) syncFromSnapshot(snap);
      onNotify("Refreshed hardware detection and model recommendations.", "info");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setScanningHw(false);
    }
  };

  const handleSaveConfig = async (overrides?: {
    enabled?: boolean;
    selected_model_id?: string;
    backend_override?: string | null;
    hf_mirror_base_url?: string;
    llama_cpp_release_tag?: string;
    context_size?: number;
  }) => {
    if (!status) return;
    const next = {
      ...status.settings,
      selected_model_id: overrides?.selected_model_id ?? selectedModelId,
      backend_override:
        overrides?.backend_override !== undefined
          ? overrides.backend_override
          : backendOverride === "auto"
            ? null
            : backendOverride,
      hf_mirror_base_url: overrides?.hf_mirror_base_url ?? mirrorUrl.trim(),
      llama_cpp_release_tag: overrides?.llama_cpp_release_tag ?? (releaseTag.trim() || "latest"),
      context_size: overrides?.context_size ?? contextSize,
      enabled: overrides?.enabled ?? status.settings.enabled,
    };
    try {
      const snap = await api.saveLocalLlmSettings(next);
      if (snap) syncFromSnapshot(snap);
      onNotify(
        overrides?.enabled === false
          ? "Local inference disabled and managed server stopped (downloaded files kept)."
          : "Saved local model configuration.",
        "success"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleConfirmedInstall = async () => {
    setConfirmInstallOpen(false);
    setInstalling(true);
    try {
      const snap = await api.installLocalLlm({
        confirmed: true,
        model_id: selectedModelId,
        backend_override: backendOverride === "auto" ? "" : backendOverride,
        hf_mirror_base_url: mirrorUrl.trim(),
        release_tag: releaseTag.trim() || "latest",
        install_binary: true,
        install_model: true,
        force_reinstall_binary: false,
      });
      if (snap) syncFromSnapshot(snap);
      onNotify("Downloaded llama.cpp and selected vision model + projector.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setInstalling(false);
    }
  };

  const handleCancelDownload = async () => {
    try {
      await api.cancelLocalLlmDownload();
      setInstalling(false);
      onNotify("Download cancelled and partial files cleaned up.", "info");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleStartServer = async () => {
    setServerBusy(true);
    try {
      const snap = await api.startLocalLlmServer();
      if (snap) syncFromSnapshot(snap);
      await onRefreshEndpoints();
      onNotify(
        `Local llama-server started at ${snap?.server.endpoint_url ?? "127.0.0.1"} and registered as an OpenAI-compatible endpoint.`,
        "success"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setServerBusy(false);
    }
  };

  const handleStopServer = async () => {
    setServerBusy(true);
    try {
      const snap = await api.stopLocalLlmServer();
      if (snap) syncFromSnapshot(snap);
      onNotify("Managed local llama-server stopped.", "info");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setServerBusy(false);
    }
  };

  const handleConfirmedUninstall = async () => {
    if (!removeBinaries && !removeModels && !removeEndpoint) {
      onNotify("Select at least one component to remove.", "info");
      return;
    }
    setUninstalling(true);
    setConfirmUninstallOpen(false);
    try {
      const res = await api.uninstallLocalLlm({
        confirmed: true,
        remove_binaries: removeBinaries,
        remove_models: removeModels,
        remove_endpoint: removeEndpoint,
      });
      await loadStatus();
      await onRefreshEndpoints();
      onNotify(res?.summary || "Removed selected local LLM components.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setUninstalling(false);
    }
  };

  if (loading && !status) {
    return (
      <div className="section-card" style={{ padding: 18, display: "flex", alignItems: "center", gap: 8 }}>
        <Loader2 size={15} className="spin" />
        <span>Inspecting local hardware and managed llama.cpp status…</span>
      </div>
    );
  }

  if (!status) {
    return (
      <div className="section-card">
        <p className="section-desc">Local LLM management is available inside the Open Skydive desktop runtime.</p>
      </div>
    );
  }

  const selectedRec: ModelRecommendation | undefined = status.recommendations.find(
    (r) => r.model.id === selectedModelId
  );
  const selectedModelInstalled = status.installed_models.some(
    (m) => m.model_id === selectedModelId
  );
  const binaryInstalled = Boolean(status.installed_binary);
  const isRunning = status.server.status.state === "running";
  const serverBadge = serverStateLabel(status.server.status);
  const estTotalBytes =
    (selectedRec
      ? selectedRec.model.estimated_gguf_bytes + selectedRec.model.estimated_mmproj_bytes
      : 3_400_000_000) + (binaryInstalled ? 0 : 120_000_000);

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 12 }} data-testid="local-model-panel">
      {/* Header & Opt-In Toggle */}
      <div className="section-card">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "flex-start", gap: 10, flexWrap: "wrap" }}>
          <div>
            <h3 className="section-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <Server size={16} style={{ color: "var(--accent)" }} />
              <span>Optional Local LLM (Managed llama.cpp)</span>
              <span className={`badge ${serverBadge.badgeClass}`}>{serverBadge.text}</span>
            </h3>
            <p className="section-desc">
              Run a vision-capable model 100% locally via <code>llama-server</code> bound exclusively to <code>127.0.0.1</code> and registered through the standard OpenAI-compatible adapter. Nothing is downloaded until you explicitly confirm.
            </p>
          </div>
          <label style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12.5, fontWeight: 600, cursor: "pointer" }}>
            <input
              type="checkbox"
              aria-label="Enable local inference"
              checked={status.settings.enabled}
              onChange={(e) => {
                const want = e.target.checked;
                if (!want) {
                  void handleSaveConfig({ enabled: false });
                } else if (binaryInstalled && selectedModelInstalled) {
                  void handleStartServer();
                } else {
                  void handleSaveConfig({ enabled: true });
                  onNotify("Install llama.cpp and a vision model below, then click Start Local Server.", "info");
                }
              }}
            />
            <span>Enable Local Inference</span>
          </label>
        </div>

        {/* Server Status & Lifecycle Bar */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
            flexWrap: "wrap",
            padding: "8px 10px",
            borderRadius: 8,
            background: "var(--bg-input)",
            fontSize: 12,
          }}
        >
          <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
            <div>
              <strong>Endpoint:</strong>{" "}
              <span style={{ fontFamily: "var(--font-mono)" }}>
                {status.server.endpoint_url ?? "Not running (localhost-only 127.0.0.1)"}
              </span>
              {status.server.pid && (
                <span className="badge badge-neutral" style={{ marginLeft: 6 }}>
                  PID {status.server.pid}
                </span>
              )}
            </div>
            <div style={{ color: "var(--text-secondary)", fontSize: 11.5 }}>
              <strong>llama.cpp:</strong>{" "}
              {status.installed_binary
                ? `${status.installed_binary.release_tag} (${status.installed_binary.backend.toUpperCase()})`
                : "Not installed yet"}{" "}
              • <strong>Downloaded models:</strong> {status.installed_models.length}
            </div>
            {(status.server.status.state === "crashed" || status.server.status.state === "error") && (
              <div style={{ color: "var(--danger)", fontSize: 11.5 }}>
                {status.server.status.message}
              </div>
            )}
          </div>
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            {!isRunning ? (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={serverBusy || installing || !binaryInstalled || !selectedModelInstalled}
                onClick={() => void handleStartServer()}
                aria-label="Start local llama server"
              >
                {serverBusy ? <Loader2 size={13} className="spin" /> : <Play size={13} />}
                Start Local Server
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-danger btn-sm"
                disabled={serverBusy}
                onClick={() => void handleStopServer()}
                aria-label="Stop local llama server"
              >
                {serverBusy ? <Loader2 size={13} className="spin" /> : <Square size={13} />}
                Stop Server
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => setShowLogs((v) => !v)}
            >
              <Terminal size={13} /> {showLogs ? "Hide Logs" : `Logs (${status.server.logs.length})`}
            </button>
          </div>
        </div>

        {showLogs && (
          <pre
            data-testid="local-llm-logs"
            style={{
              margin: 0,
              padding: 8,
              borderRadius: 6,
              background: "var(--bg-elevated)",
              border: "1px solid var(--border)",
              fontFamily: "var(--font-mono)",
              fontSize: 11,
              maxHeight: 160,
              overflow: "auto",
              whiteSpace: "pre-wrap",
            }}
          >
            {status.server.logs.length > 0
              ? status.server.logs.join("\n")
              : "No managed llama-server logs yet."}
          </pre>
        )}
      </div>

      {/* Hardware Detection & Backend Override */}
      <div className="section-card">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
          <h4 className="section-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
            <Cpu size={15} /> Hardware Detection &amp; Backend
          </h4>
          <button
            type="button"
            className="btn btn-sm"
            disabled={scanningHw}
            onClick={() => void handleRefreshHardware()}
          >
            {scanningHw ? <Loader2 size={12} className="spin" /> : <RefreshCw size={12} />} Re-scan
          </button>
        </div>

        <div className="form-grid-3">
          <div style={{ padding: 8, borderRadius: 6, background: "var(--bg-input)", fontSize: 12 }}>
            <div style={{ fontSize: 11, color: "var(--text-muted)" }}>Platform</div>
            <div style={{ fontWeight: 600 }}>
              {status.hardware.os} / {status.hardware.arch}
            </div>
          </div>
          <div style={{ padding: 8, borderRadius: 6, background: "var(--bg-input)", fontSize: 12 }}>
            <div style={{ fontSize: 11, color: "var(--text-muted)" }}>System RAM</div>
            <div style={{ fontWeight: 600 }}>
              {formatRamMb(status.hardware.total_ram_mb)} total ({formatRamMb(status.hardware.available_ram_mb)} free)
            </div>
          </div>
          <div style={{ padding: 8, borderRadius: 6, background: "var(--bg-input)", fontSize: 12 }}>
            <div style={{ fontSize: 11, color: "var(--text-muted)" }}>Dedicated GPU VRAM</div>
            <div style={{ fontWeight: 600 }}>
              {status.hardware.best_dedicated_vram_mb
                ? formatRamMb(status.hardware.best_dedicated_vram_mb)
                : "None detected (CPU / Shared)"}
            </div>
          </div>
        </div>

        {status.hardware.gpus.length > 0 && (
          <div style={{ display: "flex", flexWrap: "wrap", gap: 6, fontSize: 11.5 }}>
            {status.hardware.gpus.map((g, idx) => (
              <span key={`${g.name}-${idx}`} className="badge badge-neutral">
                {g.vendor}: {g.name}
                {g.dedicated_vram_mb
                  ? ` (${formatRamMb(g.dedicated_vram_mb)} VRAM)`
                  : g.is_integrated_or_unified
                    ? " (Integrated / Shared)"
                    : ""}
              </span>
            ))}
          </div>
        )}

        <div className="form-grid-3" style={{ alignItems: "end" }}>
          <div className="field">
            <label>Inference Backend</label>
            <select
              className="select"
              aria-label="Local inference backend"
              value={backendOverride}
              onChange={(e) => {
                const v = e.target.value;
                setBackendOverride(v);
                void handleSaveConfig({ backend_override: v === "auto" ? null : v });
              }}
            >
              <option value="auto">
                Auto ({status.backend.auto_recommended.toUpperCase()})
              </option>
              <option value="cuda">NVIDIA CUDA</option>
              <option value="vulkan">Vulkan GPU</option>
              <option value="cpu">CPU Only</option>
            </select>
          </div>
          <div className="field">
            <label>Context Window (--ctx-size)</label>
            <input
              className="input"
              type="number"
              min={2048}
              max={65536}
              step={1024}
              value={contextSize}
              onChange={(e) => setContextSize(Number(e.target.value) || 8192)}
              onBlur={() => void handleSaveConfig({ context_size: contextSize })}
            />
          </div>
          <div className="field">
            <label>llama.cpp Release Tag</label>
            <input
              className="input"
              value={releaseTag}
              placeholder="latest or b5120"
              onChange={(e) => setReleaseTag(e.target.value)}
              onBlur={() => void handleSaveConfig({ llama_cpp_release_tag: releaseTag })}
            />
          </div>
        </div>

        <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>{status.backend.reason}</div>
        {status.backend.warning && (
          <div style={{ display: "flex", gap: 6, alignItems: "center", fontSize: 12, color: "var(--warning)" }}>
            <AlertTriangle size={14} /> <span>{status.backend.warning}</span>
          </div>
        )}
      </div>

      {/* Vision Model Selection & Explicit Download Confirmation */}
      <div className="section-card">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
          <div>
            <h4 className="section-title">Vision Model &amp; Projector Selection</h4>
            <p className="section-desc">
              Each model downloads both its GGUF weights and matching <code>--mmproj</code> vision projector from the same repository revision. Recommendations account for KV cache, projector memory, and OS overhead.
            </p>
          </div>
        </div>

        <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          {status.recommendations.map((rec) => {
            const isSel = rec.model.id === selectedModelId;
            const isDownloaded = status.installed_models.some((m) => m.model_id === rec.model.id);
            const totalDl = rec.model.estimated_gguf_bytes + rec.model.estimated_mmproj_bytes;
            return (
              <label
                key={rec.model.id}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: 4,
                  padding: "8px 10px",
                  borderRadius: 8,
                  border: isSel ? "1.5px solid var(--accent)" : "1px solid var(--border)",
                  background: isSel ? "var(--bg-input)" : "transparent",
                  cursor: "pointer",
                }}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <input
                      type="radio"
                      name="local-vision-model"
                      checked={isSel}
                      onChange={() => {
                        setSelectedModelId(rec.model.id);
                        void handleSaveConfig({ selected_model_id: rec.model.id });
                      }}
                    />
                    <span style={{ fontWeight: 650, fontSize: 13 }}>{rec.model.display_name}</span>
                    {rec.is_top_pick && <span className="badge badge-accent">Recommended</span>}
                    {isDownloaded && (
                      <span className="badge badge-success">
                        <CheckCircle2 size={10} /> Installed
                      </span>
                    )}
                    {rec.fit === "compatible_with_warning" && (
                      <span className="badge badge-warning">Tight Memory</span>
                    )}
                    {rec.fit === "exceeds_memory" && (
                      <span className="badge badge-danger">Exceeds Memory</span>
                    )}
                  </div>
                  <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    Download ~{formatGiB(totalDl)} • Runtime ~{formatRamMb(rec.estimated_runtime_memory_mb)}
                  </div>
                </div>
                <div style={{ fontSize: 11.5, color: "var(--text-secondary)", paddingLeft: 22 }}>
                  {rec.model.tier_label} — {rec.rationale} (<code>{rec.model.gguf_filename}</code> + <code>{rec.model.mmproj_filename}</code>)
                </div>
                {rec.warnings.map((w, wi) => (
                  <div
                    key={wi}
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: 5,
                      paddingLeft: 22,
                      fontSize: 11.5,
                      color: rec.fit === "exceeds_memory" ? "var(--danger)" : "var(--warning)",
                    }}
                  >
                    <AlertTriangle size={12} style={{ flexShrink: 0 }} />
                    <span>{w}</span>
                  </div>
                ))}
              </label>
            );
          })}
        </div>

        {/* Mirror URL */}
        <div className="field" style={{ marginTop: 6 }}>
          <label>Hugging Face Mirror Base URL</label>
          <input
            className="input"
            aria-label="Hugging Face mirror base URL"
            value={mirrorUrl}
            onChange={(e) => setMirrorUrl(e.target.value)}
            onBlur={() => void handleSaveConfig({ hf_mirror_base_url: mirrorUrl })}
            placeholder="https://huggingface.co"
          />
          <span className="toggle-hint">
            Defaults to official Hugging Face Hub; change to any HTTPS Hugging Face-compatible mirror if needed.
          </span>
        </div>

        {/* Download trigger / Explicit Confirmation Box */}
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center", marginTop: 4 }}>
          {!installing ? (
            <button
              type="button"
              className="btn btn-primary btn-sm"
              aria-label="Download and install local model"
              onClick={() => setConfirmInstallOpen(true)}
            >
              <Download size={13} />
              {binaryInstalled && selectedModelInstalled
                ? "Re-verify / Update Selected Model"
                : binaryInstalled
                  ? `Download ${selectedRec?.model.display_name ?? "Model"}`
                  : "Install llama.cpp & Download Model"}
            </button>
          ) : (
            <button
              type="button"
              className="btn btn-danger btn-sm"
              aria-label="Cancel local model download"
              onClick={() => void handleCancelDownload()}
            >
              <XCircle size={13} /> Cancel Download
            </button>
          )}
          <span style={{ fontSize: 11.5, color: "var(--text-muted)" }}>
            Stored in <code>{status.data_root}</code>
          </span>
        </div>

        {confirmInstallOpen && !installing && (
          <div
            data-testid="local-install-confirm"
            style={{
              padding: 10,
              borderRadius: 8,
              border: "1px solid var(--warning)",
              background: "var(--bg-input)",
              display: "flex",
              flexDirection: "column",
              gap: 6,
              fontSize: 12,
            }}
          >
            <div style={{ fontWeight: 650, display: "flex", alignItems: "center", gap: 6 }}>
              <HardDrive size={14} style={{ color: "var(--warning)" }} />
              Confirm Large Download (~{formatGiB(estTotalBytes)})
            </div>
            <div>
              This will download {!binaryInstalled ? `official llama.cpp (${status.backend.selected.toUpperCase()}) + ` : ""}
              <strong>{selectedRec?.model.display_name ?? selectedModelId}</strong> and its matching vision projector (<code>{selectedRec?.model.mmproj_filename ?? "mmproj"}</code>) from <code>{mirrorUrl}</code> into Open Skydive&apos;s local data folder.
            </div>
            <div style={{ display: "flex", gap: 8 }}>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                aria-label="Confirm and start download"
                onClick={() => void handleConfirmedInstall()}
              >
                <Download size={12} /> Confirm &amp; Start Download
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setConfirmInstallOpen(false)}
              >
                Cancel
              </button>
            </div>
          </div>
        )}

        {progress && (progress.active || progress.stage === "completed" || progress.stage === "cancelled" || progress.stage === "error") && (
          <div style={{ display: "flex", flexDirection: "column", gap: 4, marginTop: 4 }} data-testid="local-download-progress">
            <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11.5 }}>
              <span>{progress.message || progress.stage}</span>
              <span>{Math.round(progress.overall_percent)}%</span>
            </div>
            <div style={{ height: 6, borderRadius: 4, background: "var(--bg-input)", overflow: "hidden" }}>
              <div
                style={{
                  height: "100%",
                  width: `${Math.min(100, Math.max(0, progress.overall_percent))}%`,
                  background: progress.stage === "error" ? "var(--danger)" : "var(--accent)",
                  transition: "width 120ms linear",
                }}
              />
            </div>
          </div>
        )}
      </div>

      {/* Granular Uninstall (Requires Confirmation) */}
      <div className="section-card">
        <h4 className="section-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
          <Trash2 size={14} /> Uninstall Managed Local LLM Components
        </h4>
        <p className="section-desc">
          Remove only the components you choose. Disabling local inference above keeps all files on disk. Open Skydive never deletes files outside its managed <code>local_llm</code> folder.
        </p>
        <div style={{ display: "flex", gap: 14, flexWrap: "wrap", fontSize: 12 }}>
          <label style={{ display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
            <input
              type="checkbox"
              aria-label="Uninstall llama.cpp binaries"
              checked={removeBinaries}
              onChange={(e) => setRemoveBinaries(e.target.checked)}
            />
            Remove llama.cpp binaries
          </label>
          <label style={{ display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
            <input
              type="checkbox"
              aria-label="Uninstall downloaded models"
              checked={removeModels}
              onChange={(e) => setRemoveModels(e.target.checked)}
            />
            Remove downloaded model &amp; projector files
          </label>
          <label style={{ display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
            <input
              type="checkbox"
              aria-label="Uninstall local endpoint config"
              checked={removeEndpoint}
              onChange={(e) => setRemoveEndpoint(e.target.checked)}
            />
            Remove local endpoint configuration
          </label>
        </div>

        <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
          {!confirmUninstallOpen ? (
            <button
              type="button"
              className="btn btn-danger btn-sm"
              disabled={uninstalling || (!removeBinaries && !removeModels && !removeEndpoint)}
              onClick={() => setConfirmUninstallOpen(true)}
              aria-label="Request local LLM uninstall"
            >
              <Trash2 size={12} /> Uninstall Selected…
            </button>
          ) : (
            <>
              <button
                type="button"
                className="btn btn-danger btn-sm"
                disabled={uninstalling}
                onClick={() => void handleConfirmedUninstall()}
                aria-label="Confirm local LLM uninstall"
              >
                {uninstalling ? <Loader2 size={12} className="spin" /> : <Trash2 size={12} />}
                Confirm Permanent Removal
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setConfirmUninstallOpen(false)}
              >
                Cancel
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
