import React, { useEffect, useMemo, useRef, useState } from "react";
import { Command, Search, X } from "lucide-react";

export interface PaletteCommand {
  id: string;
  group: string;
  label: string;
  hint?: string;
  keywords?: string;
  run: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  commands: PaletteCommand[];
  onClose: () => void;
}

export const CommandPalette: React.FC<CommandPaletteProps> = ({
  open,
  commands,
  onClose,
}) => {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setSelectedIndex(0);
      window.setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return commands;
    return commands.filter(
      (c) =>
        c.label.toLowerCase().includes(q) ||
        c.group.toLowerCase().includes(q) ||
        (c.hint ?? "").toLowerCase().includes(q) ||
        (c.keywords ?? "").toLowerCase().includes(q)
    );
  }, [commands, query]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  if (!open) return null;

  const executeSelected = (idx: number) => {
    const cmd = filtered[idx];
    if (!cmd) return;
    onClose();
    cmd.run();
  };

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Command Palette"
      onClick={onClose}
    >
      <div
        className="modal-shell"
        style={{
          width: "min(620px, 92vw)",
          height: "min(480px, 80vh)",
          alignSelf: "flex-start",
          marginTop: "6vh",
        }}
        onClick={(e) => e.stopPropagation()}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 8,
            padding: "10px 14px",
            borderBottom: "1px solid var(--border-subtle)",
            background: "var(--bg-mica)",
          }}
        >
          <Search size={15} style={{ color: "var(--accent)", flexShrink: 0 }} />
          <input
            ref={inputRef}
            className="input"
            style={{ border: "none", background: "transparent", padding: "4px 2px", fontSize: 14 }}
            aria-label="Search commands"
            placeholder="Type a command, workflow, endpoint, or setting… (Enter to run, Esc to close)"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setSelectedIndex((i) => Math.min(Math.max(0, filtered.length - 1), i + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setSelectedIndex((i) => Math.max(0, i - 1));
              } else if (e.key === "Enter") {
                e.preventDefault();
                executeSelected(selectedIndex);
              }
            }}
          />
          <button
            type="button"
            className="btn btn-icon btn-ghost"
            onClick={onClose}
            aria-label="Close command palette"
          >
            <X size={15} />
          </button>
        </div>

        <div style={{ flex: 1, overflowY: "auto", padding: 8, display: "flex", flexDirection: "column", gap: 4 }}>
          {filtered.length === 0 ? (
            <div style={{ textAlign: "center", color: "var(--text-muted)", padding: 28 }}>
              <Command size={22} style={{ opacity: 0.45, marginBottom: 6 }} />
              <div>No matching commands found.</div>
            </div>
          ) : (
            filtered.map((cmd, idx) => (
              <button
                key={cmd.id}
                type="button"
                className={`endpoint-list-item ${idx === selectedIndex ? "selected" : ""}`}
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  justifyContent: "space-between",
                  padding: "8px 11px",
                }}
                onMouseEnter={() => setSelectedIndex(idx)}
                onClick={() => executeSelected(idx)}
              >
                <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
                  <span className="badge badge-neutral" style={{ flexShrink: 0 }}>
                    {cmd.group}
                  </span>
                  <span style={{ fontWeight: 550, fontSize: 13 }}>{cmd.label}</span>
                </div>
                {cmd.hint && (
                  <span style={{ fontSize: 11.5, color: "var(--text-muted)", flexShrink: 0 }}>
                    {cmd.hint}
                  </span>
                )}
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
