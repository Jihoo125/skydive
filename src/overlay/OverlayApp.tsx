import React, { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { OverlayUpdatePayload } from "@/types";

export const OverlayApp: React.FC = () => {
  const [state, setState] = useState<OverlayUpdatePayload | null>(null);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void listen<OverlayUpdatePayload>("overlay://update", (ev) => {
      setState(ev.payload);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  if (!state || !state.active) {
    return null;
  }

  const dpr = window.devicePixelRatio || 1;
  const toCssX = (physX: number) => (physX - state.origin_x) / dpr;
  const toCssY = (physY: number) => (physY - state.origin_y) / dpr;
  const toCssLen = (phys: number) => phys / dpr;

  return (
    <div
      style={{
        position: "fixed",
        inset: 0,
        pointerEvents: "none",
        userSelect: "none",
        fontFamily: '"Segoe UI Variable", "Segoe UI", sans-serif',
      }}
    >
      {/* Subtle Active Border Glow */}
      <div
        style={{
          position: "fixed",
          inset: 0,
          border: "3px solid rgba(14, 165, 233, 0.55)",
          boxSizing: "border-box",
          boxShadow: "inset 0 0 28px rgba(14, 165, 233, 0.22)",
        }}
      />

      {/* Top Execution Indicator Pill with Step Progress & Queue Telemetry */}
      <div
        style={{
          position: "fixed",
          top: 14,
          left: "50%",
          transform: "translateX(-50%)",
          background: "rgba(12, 16, 23, 0.90)",
          color: "#f8fafc",
          border: state.dry_run
            ? "1px solid rgba(245, 158, 11, 0.75)"
            : "1px solid rgba(56, 189, 248, 0.55)",
          borderRadius: 999,
          padding: "7px 16px",
          fontSize: 13,
          fontWeight: 600,
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          gap: 4,
          boxShadow: "0 8px 24px rgba(0,0,0,0.45)",
          minWidth: 260,
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
          <span
            style={{
              width: 9,
              height: 9,
              borderRadius: "50%",
              background: state.dry_run ? "#f59e0b" : "#38bdf8",
              boxShadow: state.dry_run ? "0 0 10px #f59e0b" : "0 0 10px #38bdf8",
            }}
          />
          <span>Open Skydive</span>
          {state.dry_run && (
            <span
              style={{
                background: "rgba(245, 158, 11, 0.22)",
                color: "#fbbf24",
                border: "1px solid rgba(245, 158, 11, 0.55)",
                borderRadius: 999,
                padding: "1px 7px",
                fontSize: 10.5,
                fontWeight: 700,
              }}
            >
              DRY RUN
            </span>
          )}
          <span style={{ color: "#94a3b8" }}>•</span>
          <span>{state.status_text}</span>
          {(state.queued_count ?? 0) > 0 && (
            <span
              style={{
                background: "rgba(168, 85, 247, 0.22)",
                color: "#d8b4fe",
                border: "1px solid rgba(168, 85, 247, 0.5)",
                borderRadius: 999,
                padding: "1px 7px",
                fontSize: 10.5,
                fontWeight: 700,
              }}
            >
              +{state.queued_count} queued
            </span>
          )}
        </div>
        {(state.step_number ?? 0) > 0 && (state.max_steps ?? 0) > 0 && (
          <div
            style={{
              width: "100%",
              height: 3,
              background: "rgba(148, 163, 184, 0.25)",
              borderRadius: 999,
              overflow: "hidden",
            }}
          >
            <div
              style={{
                width: `${Math.min(
                  100,
                  Math.round(((state.step_number ?? 0) / Math.max(1, state.max_steps ?? 1)) * 100)
                )}%`,
                height: "100%",
                background: state.dry_run ? "#f59e0b" : "#38bdf8",
                transition: "width 0.25s ease",
              }}
            />
          </div>
        )}
      </div>

      {/* Frosted Privacy Blur Masks Over Detected Sensitive Fields */}
      {state.blur_sensitive_regions &&
        (state.sensitive_regions ?? []).map((reg, idx) => (
          <div
            key={`priv-${idx}`}
            style={{
              position: "fixed",
              left: toCssX(reg.x),
              top: toCssY(reg.y),
              width: Math.max(16, toCssLen(reg.width)),
              height: Math.max(16, toCssLen(reg.height)),
              backdropFilter: "blur(18px)",
              WebkitBackdropFilter: "blur(18px)",
              background: "rgba(12, 16, 23, 0.78)",
              border: "1.5px solid rgba(245, 158, 11, 0.75)",
              borderRadius: 6,
              boxSizing: "border-box",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              color: "#fbbf24",
              fontSize: 11,
              fontWeight: 700,
              letterSpacing: "0.04em",
            }}
          >
            PRIVATE
          </div>
        ))}

      {/* Detected UI Element Outlines */}
      {state.show_elements &&
        state.elements.map((el) => (
          <div
            key={el.id}
            style={{
              position: "fixed",
              left: toCssX(el.x),
              top: toCssY(el.y),
              width: Math.max(4, toCssLen(el.width)),
              height: Math.max(4, toCssLen(el.height)),
              border: el.is_target
                ? "2px solid #38bdf8"
                : "1px solid rgba(56, 189, 248, 0.4)",
              background: el.is_target
                ? "rgba(56, 189, 248, 0.16)"
                : "rgba(56, 189, 248, 0.03)",
              borderRadius: 4,
              boxSizing: "border-box",
            }}
          >
            {el.is_target && (
              <span
                style={{
                  position: "absolute",
                  top: -20,
                  left: 0,
                  background: "#0284c7",
                  color: "#ffffff",
                  fontSize: 11,
                  fontWeight: 700,
                  padding: "1px 6px",
                  borderRadius: 4,
                  whiteSpace: "nowrap",
                }}
              >
                {el.id}: {el.label.slice(0, 32)}
              </span>
            )}
          </div>
        ))}

      {/* Active Target Crosshair & Ripple */}
      {state.show_cursor_annotations &&
        state.target_x !== null &&
        state.target_y !== null && (
          <div
            key={state.ripple_nonce}
            style={{
              position: "fixed",
              left: toCssX(state.target_x) - 22,
              top: toCssY(state.target_y) - 22,
              width: 44,
              height: 44,
              borderRadius: "50%",
              border: "3px solid #38bdf8",
              background: "rgba(14, 165, 233, 0.22)",
              boxShadow: "0 0 18px rgba(56, 189, 248, 0.7)",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            <div
              style={{
                width: 8,
                height: 8,
                borderRadius: "50%",
                background: "#ffffff",
              }}
            />
          </div>
        )}
    </div>
  );
};
