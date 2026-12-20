import React, { useEffect, useState } from "react";
import { KeyRound, Lock, Plus, Save, Trash2 } from "lucide-react";
import { api, formatError } from "@/api/tauri";
import type { VaultEntryMetadata } from "@/types";

interface VaultManagerProps {
  onNotify: (msg: string, kind?: "info" | "success" | "error") => void;
}

export const VaultManager: React.FC<VaultManagerProps> = ({ onNotify }) => {
  const [entries, setEntries] = useState<VaultEntryMetadata[]>([]);
  const [id, setId] = useState<string | null>(null);
  const [label, setLabel] = useState("");
  const [username, setUsername] = useState("");
  const [hintsText, setHintsText] = useState("");
  const [notes, setNotes] = useState("");
  const [secret, setSecret] = useState("");

  const refresh = async () => {
    try {
      const list = await api.listVaultEntries();
      setEntries(list);
    } catch {
      // ignore
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  const resetForm = () => {
    setId(null);
    setLabel("");
    setUsername("");
    setHintsText("");
    setNotes("");
    setSecret("");
  };

  const selectEntry = (e: VaultEntryMetadata) => {
    setId(e.id);
    setLabel(e.label);
    setUsername(e.username ?? "");
    setHintsText(e.match_hints.join(", "));
    setNotes(e.notes);
    setSecret("");
  };

  const handleSave = async (ev: React.FormEvent) => {
    ev.preventDefault();
    try {
      const hints = hintsText
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      const saved = await api.upsertVaultEntry({
        id,
        label,
        username: username.trim() || null,
        match_hints: hints,
        notes,
        secret: secret.length > 0 ? secret : null,
      });
      await refresh();
      selectEntry(saved);
      onNotify(`Saved encrypted vault entry "${saved.label}".`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleDelete = async (entryId: string) => {
    try {
      await api.deleteVaultEntry(entryId);
      await refresh();
      if (id === entryId) resetForm();
      onNotify("Vault entry and stored Windows credential deleted.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
      <div>
        <h3 className="section-title">Encrypted Credential Vault (1-Click Auto-Fill)</h3>
        <p className="section-desc">
          Store desktop/sudo/app passwords encrypted in Windows Credential Manager. When Open Skydive asks for a password in a clarification prompt, you can click <strong>Fill from Vault</strong> — the secret passes directly inside Rust without ever rendering in the UI or logs.
        </p>
      </div>

      <div className="endpoints-grid">
        <div className="endpoint-list">
          <button type="button" className="btn btn-sm" onClick={resetForm}>
            <Plus size={13} /> New Vault Entry
          </button>
          {entries.length === 0 ? (
            <div className="section-card" style={{ color: "var(--text-muted)", fontSize: 12.5 }}>
              No vault credentials stored yet.
            </div>
          ) : (
            entries.map((entry) => (
              <button
                key={entry.id}
                type="button"
                className={`endpoint-list-item ${id === entry.id ? "selected" : ""}`}
                onClick={() => selectEntry(entry)}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 4 }}>
                  <span style={{ fontWeight: 650, fontSize: 13 }}>{entry.label}</span>
                  {entry.has_secret && (
                    <span className="badge badge-success">
                      <Lock size={10} /> Stored
                    </span>
                  )}
                </div>
                {entry.username && (
                  <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    User: {entry.username}
                  </div>
                )}
                {entry.match_hints.length > 0 && (
                  <div style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    Hints: {entry.match_hints.join(", ")}
                  </div>
                )}
              </button>
            ))
          )}
        </div>

        <form className="section-card" onSubmit={handleSave}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <span style={{ fontWeight: 650 }}>
              {id ? `Edit Vault Entry: ${label}` : "Add Encrypted Credential"}
            </span>
            {id && (
              <button
                type="button"
                className="btn btn-danger btn-sm"
                onClick={() => void handleDelete(id)}
              >
                <Trash2 size={12} /> Delete
              </button>
            )}
          </div>

          <div className="form-grid-2">
            <div className="field">
              <label>Label *</label>
              <input
                className="input"
                required
                value={label}
                onChange={(e) => setLabel(e.target.value)}
                placeholder="e.g. Ubuntu WSL sudo"
              />
            </div>
            <div className="field">
              <label>Username (optional)</label>
              <input
                className="input"
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder="e.g. iris8"
              />
            </div>
          </div>

          <div className="field">
            <label>Auto-Suggest Match Hints (comma-separated)</label>
            <input
              className="input"
              value={hintsText}
              onChange={(e) => setHintsText(e.target.value)}
              placeholder="sudo, ubuntu, wsl, terminal"
            />
          </div>

          <div className="field">
            <label>Secret / Password (encrypted in Windows Credential Manager)</label>
            <input
              className="input"
              type="password"
              autoComplete="off"
              required={!id}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder={id ? "•••••••• (leave blank to keep stored secret)" : "Enter password or secret"}
            />
          </div>

          <div className="field">
            <label>Notes (optional)</label>
            <input
              className="input"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder="Local development machine password"
            />
          </div>

          <div style={{ display: "flex", gap: 8 }}>
            <button type="submit" className="btn btn-primary">
              <Save size={14} /> Save Encrypted Entry
            </button>
            <span style={{ display: "inline-flex", alignItems: "center", gap: 5, fontSize: 12, color: "var(--text-muted)" }}>
              <KeyRound size={13} /> Never stored in SQLite or logs
            </span>
          </div>
        </form>
      </div>
    </div>
  );
};
