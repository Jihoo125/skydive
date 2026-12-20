import React, { useState } from "react";
import {
  Camera,
  Copy,
  Crosshair,
  Download,
  Eye,
  EyeOff,
  FileText,
  Layers,
  Loader2,
  Lock,
  Maximize2,
  Monitor,
  Search,
  ShieldAlert,
  X,
} from "lucide-react";
import type {
  AppSettings,
  DesktopObservation,
  MonitorInfo,
  OverlayUpdatePayload,
  UiElementNode,
} from "@/types";

interface DesktopVisualizerProps {
  observation: DesktopObservation | null;
  observationHistory?: DesktopObservation[];
  overlayState: OverlayUpdatePayload | null;
  monitors?: MonitorInfo[];
  settings: AppSettings;
  capturing: boolean;
  onCaptureNow: (withOcr: boolean) => void;
  onSelectMonitor?: (monitorValue: string) => void;
  onInsertElementIntoPrompt?: (snippet: string) => void;
  onCopyOcrText?: (text: string) => void;
  onToggleOverlaySetting: (enabled: boolean) => void;
  onToggleHighlightSetting: (enabled: boolean) => void;
}

export const DesktopVisualizer: React.FC<DesktopVisualizerProps> = ({
  observation,
  observationHistory = [],
  overlayState,
  monitors = [],
  settings,
  capturing,
  onCaptureNow,
  onSelectMonitor,
  onInsertElementIntoPrompt,
  onCopyOcrText,
  onToggleOverlaySetting,
  onToggleHighlightSetting,
}) => {
  const [hoveredEl, setHoveredEl] = useState<UiElementNode | null>(null);
  const [selectedEl, setSelectedEl] = useState<UiElementNode | null>(null);
  const [pickedCoord, setPickedCoord] = useState<{ x: number; y: number } | null>(null);
  const [inspectTab, setInspectTab] = useState<"elements" | "ocr" | "windows">("elements");
  const [inspectFilter, setInspectFilter] = useState("");
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const [historyIndex, setHistoryIndex] = useState<number | null>(null);

  const displayedObs =
    historyIndex !== null && observationHistory[historyIndex]
      ? observationHistory[historyIndex]
      : observation;

  const shot = displayedObs?.screenshot ?? null;
  const elements = displayedObs?.ui_elements ?? [];
  const filterNorm = inspectFilter.trim().toLowerCase();
  const filteredElements = filterNorm
    ? elements.filter(
        (el) =>
          el.id.toLowerCase().includes(filterNorm) ||
          el.name.toLowerCase().includes(filterNorm) ||
          el.control_type.toLowerCase().includes(filterNorm) ||
          (el.value ?? "").toLowerCase().includes(filterNorm)
      )
    : elements;
  const filteredWindows = filterNorm
    ? (displayedObs?.visible_windows ?? []).filter(
        (w) =>
          w.title.toLowerCase().includes(filterNorm) ||
          w.process_name.toLowerCase().includes(filterNorm)
      )
    : displayedObs?.visible_windows ?? [];

  const handleDownloadScreenshot = () => {
    if (!shot || privacyBlur) return;
    const ext = shot.mime_type.includes("png") ? "png" : "jpg";
    const a = document.createElement("a");
    a.href = `data:${shot.mime_type};base64,${shot.base64_data}`;
    a.download = `open-skydive-capture-${Date.now()}.${ext}`;
    a.click();
  };
  const sensitiveRegions = displayedObs?.sensitive_regions ?? [];
  const privacyBlur = Boolean(settings.privacy.privacy_blur_mode);
  const availableMonitors =
    monitors.length > 0 ? monitors : displayedObs?.monitors ?? [];
  const monitorSelectValue = settings.capture.capture_all_monitors
    ? "__all__"
    : settings.capture.target_monitor_id ?? "";
  const activeInspectEl = selectedEl ?? hoveredEl;

  const handlePreviewClick = (e: React.MouseEvent<HTMLImageElement>) => {
    if (!shot) return;
    const rect = e.currentTarget.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    // Account for object-fit: contain letterboxing inside the preview stage
    const imgAspect = shot.physical_width / Math.max(1, shot.physical_height);
    const boxAspect = rect.width / rect.height;
    let renderW = rect.width;
    let renderH = rect.height;
    let offsetX = 0;
    let offsetY = 0;
    if (boxAspect > imgAspect) {
      renderW = rect.height * imgAspect;
      offsetX = (rect.width - renderW) / 2;
    } else {
      renderH = rect.width / imgAspect;
      offsetY = (rect.height - renderH) / 2;
    }
    const relX = (e.clientX - rect.left - offsetX) / renderW;
    const relY = (e.clientY - rect.top - offsetY) / renderH;
    if (relX < 0 || relX > 1 || relY < 0 || relY > 1) return;
    const desktopX = Math.round(shot.origin_x + relX * shot.physical_width);
    const desktopY = Math.round(shot.origin_y + relY * shot.physical_height);
    setPickedCoord({ x: desktopX, y: desktopY });
  };

  // Project physical desktop coords into viewBox [0..physical_width, 0..physical_height]
  const vbWidth = shot?.physical_width ?? 1920;
  const vbHeight = shot?.physical_height ?? 1080;
  const originX = shot?.origin_x ?? 0;
  const originY = shot?.origin_y ?? 0;

  return (
    <section className="panel" aria-label="Desktop Interaction Visualization">
      <div className="panel-header">
        <div className="panel-title">
          <Monitor size={15} style={{ color: "var(--accent)" }} />
          <span>Desktop Perception &amp; Target View</span>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
          {availableMonitors.length > 0 && onSelectMonitor && (
            <select
              className="select"
              style={{ width: "auto", padding: "4px 8px", fontSize: 12 }}
              aria-label="Target monitor"
              value={monitorSelectValue}
              onChange={(e) => onSelectMonitor(e.target.value)}
              title="Choose which display Open Skydive observes"
            >
              <option value="">Primary Display</option>
              {availableMonitors.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name.split("[")[0].trim()} ({m.width}×{m.height})
                </option>
              ))}
              {availableMonitors.length > 1 && <option value="__all__">All Monitors</option>}
            </select>
          )}
          <button
            type="button"
            className={`btn btn-sm ${settings.appearance.highlight_ui_elements ? "btn-primary" : ""}`}
            onClick={() => onToggleHighlightSetting(!settings.appearance.highlight_ui_elements)}
            title="Highlight detected UI Automation elements"
          >
            <Layers size={13} />
            <span>Elements</span>
          </button>
          <button
            type="button"
            className={`btn btn-sm ${settings.appearance.show_desktop_overlay ? "btn-primary" : ""}`}
            onClick={() => onToggleOverlaySetting(!settings.appearance.show_desktop_overlay)}
            title="Show live click-through visual annotations on your desktop"
          >
            <Eye size={13} />
            <span>HUD</span>
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onCaptureNow(true)}
            disabled={capturing}
            title="Capture current desktop screenshot, UI Automation tree, and OCR"
          >
            {capturing ? <Loader2 size={13} /> : <Camera size={13} />}
            <span>Inspect Now</span>
          </button>
          {shot && (
            <>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setLightboxOpen(true)}
                title="Expand desktop preview into fullscreen inspection lightbox"
                aria-label="Expand preview"
              >
                <Maximize2 size={13} />
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={handleDownloadScreenshot}
                disabled={privacyBlur}
                title={
                  privacyBlur
                    ? "Disabled while Privacy Blur Mode is active"
                    : "Download current captured frame (with sensitive regions blurred)"
                }
                aria-label="Download screenshot"
              >
                <Download size={13} />
              </button>
            </>
          )}
        </div>
      </div>

      <div className="panel-body">
        {displayedObs?.blocked_window_detected && (
          <div className="approval-card" style={{ padding: 10 }}>
            <div className="approval-title">
              <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <ShieldAlert size={15} />
                Privacy Shield Active
              </span>
            </div>
            <div style={{ fontSize: 12.5 }}>
              Screen capture withheld for sensitive window:{" "}
              <strong>{displayedObs.blocked_window_detected}</strong>
            </div>
          </div>
        )}

        {/* Live Desktop Preview with SVG Annotations */}
        <div className="preview-stage">
          {shot ? (
            <>
              <img
                className={`preview-img ${privacyBlur ? "privacy-blur-img" : ""}`}
                src={`data:${shot.mime_type};base64,${shot.base64_data}`}
                alt="Latest observed desktop frame"
                style={{ cursor: "crosshair" }}
                onClick={handlePreviewClick}
                title="Click anywhere on the preview to pick desktop coordinates"
              />
              {privacyBlur && (
                <div className="preview-privacy-banner">
                  <EyeOff size={22} />
                  <span>Privacy Blur Mode Active</span>
                </div>
              )}
              <svg
                className="preview-svg"
                viewBox={`0 0 ${vbWidth} ${vbHeight}`}
                preserveAspectRatio="xMidYMid meet"
              >
                {settings.observation.blur_sensitive_in_overlay &&
                  sensitiveRegions.map((reg, idx) => {
                    const rx = reg.x - originX;
                    const ry = reg.y - originY;
                    return (
                      <g key={`sens-${idx}`}>
                        <rect
                          x={rx}
                          y={ry}
                          width={Math.max(12, reg.width)}
                          height={Math.max(12, reg.height)}
                          fill="rgba(12, 16, 23, 0.86)"
                          stroke="#f59e0b"
                          strokeWidth={3}
                          rx={6}
                        />
                        <text
                          x={rx + 8}
                          y={ry + Math.min(reg.height - 6, 22)}
                          fill="#fbbf24"
                          fontSize={16}
                          fontWeight="bold"
                        >
                          PRIVATE ({reg.reason})
                        </text>
                      </g>
                    );
                  })}

                {settings.appearance.highlight_ui_elements &&
                  elements.slice(0, 65).map((el) => {
                    const rx = el.x - originX;
                    const ry = el.y - originY;
                    const isHover = activeInspectEl?.id === el.id;
                    return (
                      <g key={el.id}>
                        <rect
                          x={rx}
                          y={ry}
                          width={Math.max(4, el.width)}
                          height={Math.max(4, el.height)}
                          fill={isHover ? "rgba(56,189,248,0.22)" : "rgba(56,189,248,0.06)"}
                          stroke={isHover ? "#38bdf8" : "rgba(56,189,248,0.65)"}
                          strokeWidth={isHover ? 4 : 2}
                          rx={4}
                        />
                        {isHover && (
                          <text
                            x={rx + 4}
                            y={Math.max(18, ry - 6)}
                            fill="#ffffff"
                            fontSize={22}
                            fontWeight="bold"
                          >
                            [{el.id}] {el.name || el.control_type}
                          </text>
                        )}
                      </g>
                    );
                  })}

                {/* User-picked coordinate pin */}
                {pickedCoord && (
                  <g transform={`translate(${pickedCoord.x - originX}, ${pickedCoord.y - originY})`}>
                    <circle r={24} fill="rgba(245,158,11,0.22)" stroke="#f59e0b" strokeWidth={4} />
                    <circle r={6} fill="#f59e0b" stroke="#ffffff" strokeWidth={2} />
                  </g>
                )}

                {/* Active Interaction Target Reticle */}
                {settings.appearance.show_cursor_annotations &&
                  overlayState?.target_x !== null &&
                  overlayState?.target_x !== undefined &&
                  overlayState?.target_y !== null &&
                  overlayState?.target_y !== undefined && (
                    <g
                      transform={`translate(${overlayState.target_x - originX}, ${
                        overlayState.target_y - originY
                      })`}
                    >
                      <circle
                        r={34}
                        fill="rgba(14,165,233,0.18)"
                        stroke="#38bdf8"
                        strokeWidth={4}
                      />
                      <circle r={8} fill="#38bdf8" stroke="#ffffff" strokeWidth={3} />
                      <line x1={-46} y1={0} x2={-16} y2={0} stroke="#ffffff" strokeWidth={3} />
                      <line x1={16} y1={0} x2={46} y2={0} stroke="#ffffff" strokeWidth={3} />
                      <line x1={0} y1={-46} x2={0} y2={-16} stroke="#ffffff" strokeWidth={3} />
                      <line x1={0} y1={16} x2={0} y2={46} stroke="#ffffff" strokeWidth={3} />
                    </g>
                  )}
              </svg>
            </>
          ) : (
            <div style={{ textAlign: "center", color: "var(--text-muted)", padding: 20 }}>
              <Monitor size={30} style={{ opacity: 0.45, marginBottom: 8 }} />
              <div>Click <strong>Inspect Now</strong> or run a task to observe your desktop.</div>
            </div>
          )}
        </div>

        {pickedCoord && (
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 8,
              padding: "6px 10px",
              borderRadius: 8,
              background: "var(--warning-soft)",
              border: "1px solid var(--warning)",
              fontSize: 12,
              flexWrap: "wrap",
            }}
          >
            <span>
              Picked desktop coordinate: <strong>({pickedCoord.x}, {pickedCoord.y})</strong>
            </span>
            <div style={{ display: "flex", gap: 6 }}>
              {onInsertElementIntoPrompt && (
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={() =>
                    onInsertElementIntoPrompt(`at desktop coordinates (${pickedCoord.x}, ${pickedCoord.y})`)
                  }
                >
                  Insert Coords
                </button>
              )}
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setPickedCoord(null)}
              >
                Clear
              </button>
            </div>
          </div>
        )}

        {/* Step Frame Filmstrip Scrubber (Replay recent observed frames) */}
        {observationHistory.length > 1 && (
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 5,
              flexWrap: "wrap",
              padding: "4px 6px",
              borderRadius: 8,
              background: "var(--bg-input)",
              border: "1px solid var(--border-subtle)",
            }}
            aria-label="Observed step frames filmstrip"
          >
            <span style={{ fontSize: 11, fontWeight: 600, color: "var(--text-secondary)", marginRight: 2 }}>
              Frames:
            </span>
            <button
              type="button"
              className={`tab-btn ${historyIndex === null ? "active" : ""}`}
              onClick={() => setHistoryIndex(null)}
            >
              Live
            </button>
            {observationHistory.map((frameObs, idx) => (
              <button
                key={`${frameObs.captured_at}-${idx}`}
                type="button"
                className={`tab-btn ${historyIndex === idx ? "active" : ""}`}
                title={
                  frameObs.active_window
                    ? `Frame ${idx + 1}: ${frameObs.active_window.title}`
                    : `Frame ${idx + 1}`
                }
                onClick={() => setHistoryIndex(idx)}
              >
                #{idx + 1}
              </button>
            ))}
          </div>
        )}

        {/* Metadata Strip */}
        <div className="preview-toolbar">
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap", alignItems: "center" }}>
            {displayedObs?.active_window && (
              <span className="badge badge-neutral" title={displayedObs.active_window.title}>
                Window: {displayedObs.active_window.title.slice(0, 34)}
                {displayedObs.active_window.title.length > 34 ? "…" : ""}
              </span>
            )}
            {shot && (
              <span className="badge badge-neutral">
                {shot.encoded_width}×{shot.encoded_height} ({Math.round(shot.byte_size / 1024)} KB)
              </span>
            )}
            {(displayedObs?.som_annotated_count ?? 0) > 0 && (
              <span
                className="badge badge-purple"
                title="Set-of-Mark numbered visual element tags painted directly onto the vision frame"
              >
                SoM: {displayedObs!.som_annotated_count} tags
              </span>
            )}
            {sensitiveRegions.length > 0 && (
              <span className="badge badge-warning" title="Sensitive fields automatically blurred">
                <Lock size={11} />
                {sensitiveRegions.length} sensitive blurred
              </span>
            )}
            {overlayState?.target_label && overlayState.active && (
              <span className="badge badge-accent">
                <Crosshair size={11} />
                {overlayState.target_label}
              </span>
            )}
          </div>

          <div className="tabs-bar">
            <button
              type="button"
              className={`tab-btn ${inspectTab === "elements" ? "active" : ""}`}
              onClick={() => setInspectTab("elements")}
            >
              UI Elements ({elements.length})
            </button>
            <button
              type="button"
              className={`tab-btn ${inspectTab === "ocr" ? "active" : ""}`}
              onClick={() => setInspectTab("ocr")}
            >
              <FileText size={11} style={{ verticalAlign: "-1px", marginRight: 3 }} />
              OCR ({displayedObs?.ocr?.lines.length ?? 0})
            </button>
            <button
              type="button"
              className={`tab-btn ${inspectTab === "windows" ? "active" : ""}`}
              onClick={() => setInspectTab("windows")}
            >
              Windows ({displayedObs?.visible_windows.length ?? 0})
            </button>
          </div>
        </div>

        {/* Semantic Perception Inspector */}
        {displayedObs && (
          <div style={{ position: "relative" }}>
            <Search
              size={12}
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
              style={{ paddingLeft: 26, fontSize: 12, paddingTop: 5, paddingBottom: 5 }}
              aria-label="Filter desktop inspector"
              placeholder={
                inspectTab === "elements"
                  ? "Filter UI elements by ID, name, or control type…"
                  : inspectTab === "ocr"
                  ? "Filter recognized OCR lines…"
                  : "Filter open windows by title or process…"
              }
              value={inspectFilter}
              onChange={(e) => setInspectFilter(e.target.value)}
            />
          </div>
        )}
        {inspectTab === "elements" && (
          <>
            {selectedEl && (
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 8,
                  padding: "6px 9px",
                  borderRadius: 8,
                  background: "var(--accent-soft)",
                  border: "1px solid var(--accent)",
                  fontSize: 12,
                  flexWrap: "wrap",
                }}
              >
                <span>
                  <strong>[{selectedEl.id}]</strong> {selectedEl.control_type}
                  {selectedEl.name ? ` "${selectedEl.name}"` : ""} • Center ({selectedEl.center_x},{" "}
                  {selectedEl.center_y})
                </span>
                {onInsertElementIntoPrompt && (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={() =>
                      onInsertElementIntoPrompt(
                        `element ${selectedEl.id} (${selectedEl.control_type}${
                          selectedEl.name ? ` "${selectedEl.name}"` : ""
                        } at ${selectedEl.center_x},${selectedEl.center_y})`
                      )
                    }
                  >
                    Reference in Prompt
                  </button>
                )}
              </div>
            )}
            <div className="element-pill-list">
              {filteredElements.length === 0 ? (
                <span style={{ fontSize: 12, color: "var(--text-muted)" }}>
                  {elements.length === 0
                    ? "No UI Automation elements captured yet."
                    : "No UI Automation elements match your filter."}
                </span>
              ) : (
                filteredElements.slice(0, 50).map((el) => (
                  <button
                    key={el.id}
                    type="button"
                    className={`element-pill ${
                      selectedEl?.id === el.id || hoveredEl?.id === el.id ? "active" : ""
                    }`}
                    onMouseEnter={() => setHoveredEl(el)}
                    onMouseLeave={() => setHoveredEl(null)}
                    onClick={() => setSelectedEl(selectedEl?.id === el.id ? null : el)}
                  >
                    <strong>{el.id}</strong> {el.control_type}
                    {el.name ? `: ${el.name.slice(0, 26)}` : ""}
                  </button>
                ))
              )}
            </div>
          </>
        )}

        {inspectTab === "ocr" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            {displayedObs?.ocr?.available && displayedObs.ocr.full_text && onCopyOcrText && (
              <div style={{ display: "flex", justifyContent: "flex-end" }}>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  onClick={() => onCopyOcrText(displayedObs.ocr!.full_text)}
                  title="Copy recognized OCR text to clipboard"
                >
                  <Copy size={12} /> Copy OCR Text
                </button>
              </div>
            )}
            <div
              className={`stream-box ${privacyBlur ? "privacy-blur-text" : ""}`}
              style={{ maxHeight: 135 }}
            >
              {displayedObs?.ocr?.available
                ? filterNorm
                  ? displayedObs.ocr.lines
                      .filter((l) => l.text.toLowerCase().includes(filterNorm))
                      .map((l) => l.text)
                      .join("\n") || "(No OCR lines match your filter)"
                  : displayedObs.ocr.full_text || "(No text recognized on screen)"
                : displayedObs?.ocr?.note ?? "Run Inspect Now to perform native Windows OCR."}
            </div>
          </div>
        )}

        {inspectTab === "windows" && (
          <div className="element-pill-list">
            {filteredWindows.length === 0 ? (
              <span style={{ fontSize: 12, color: "var(--text-muted)" }}>
                No matching open windows.
              </span>
            ) : (
              filteredWindows.map((w) => (
                <button
                  key={w.hwnd}
                  type="button"
                  className={`element-pill ${w.is_foreground ? "active" : ""}`}
                  title="Click to reference this window in your prompt"
                  onClick={() =>
                    onInsertElementIntoPrompt?.(
                      `window "${w.title}" (${w.process_name})`
                    )
                  }
                >
                  {w.title.slice(0, 34)} ({w.process_name})
                </button>
              ))
            )}
          </div>
        )}
      </div>

      {/* Fullscreen Desktop Preview Lightbox */}
      {lightboxOpen && shot && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Expanded Desktop Preview"
          onClick={() => setLightboxOpen(false)}
        >
          <div
            className="modal-shell"
            style={{ width: "min(96vw, 1360px)", height: "min(92vh, 880px)" }}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="modal-header">
              <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 650 }}>
                <Monitor size={15} style={{ color: "var(--accent)" }} />
                <span>
                  Expanded Desktop Preview ({shot.physical_width}×{shot.physical_height})
                </span>
                {pickedCoord && (
                  <span className="badge badge-warning">
                    Picked: ({pickedCoord.x}, {pickedCoord.y})
                  </span>
                )}
              </div>
              <div style={{ display: "flex", gap: 6 }}>
                {pickedCoord && onInsertElementIntoPrompt && (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    onClick={() => {
                      onInsertElementIntoPrompt(
                        `at desktop coordinates (${pickedCoord.x}, ${pickedCoord.y})`
                      );
                      setLightboxOpen(false);
                    }}
                  >
                    Insert Coords
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-icon btn-ghost"
                  onClick={() => setLightboxOpen(false)}
                  aria-label="Close expanded preview"
                >
                  <X size={16} />
                </button>
              </div>
            </div>
            <div style={{ flex: 1, padding: 12, display: "flex", minHeight: 0 }}>
              <div className="preview-stage" style={{ flex: 1, aspectRatio: "auto" }}>
                <img
                  className={`preview-img ${privacyBlur ? "privacy-blur-img" : ""}`}
                  src={`data:${shot.mime_type};base64,${shot.base64_data}`}
                  alt="Expanded observed desktop frame"
                  style={{ cursor: "crosshair" }}
                  onClick={handlePreviewClick}
                />
                {privacyBlur && (
                  <div className="preview-privacy-banner">
                    <EyeOff size={24} />
                    <span>Privacy Blur Mode Active</span>
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
};
