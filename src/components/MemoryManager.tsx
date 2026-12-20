import React, { useCallback, useEffect, useState } from "react";
import { Bookmark, Brain, Plus, Save, Trash2 } from "lucide-react";
import { api, formatError } from "@/api/tauri";
import type { MemoryItemRecord } from "@/types";

interface MemoryManagerProps {
  onNotify: (msg: string, kind?: "info" | "success" | "error") => void;
}

const CATEGORIES = ["Preferences", "Paths", "Workflows", "Context", "Custom"];

function blankMemory(): MemoryItemRecord {
  const now = new Date().toISOString();
  return {
    id: "",
    category: "Preferences",
    content: "",
    enabled: true,
    pinned: false,
    created_at: now,
    updated_at: now,
  };
}

export const MemoryManager: React.FC<MemoryManagerProps> = ({ onNotify }) => {
  const [memories, setMemories] = useState<MemoryItemRecord[]>([]);
  const [draft, setDraft] = useState<MemoryItemRecord>(blankMemory());
  const [editing, setEditing] = useState(false);

  const loadMemories = useCallback(async () => {
    try {
      const list = await api.listMemories();
      if (Array.isArray(list)) setMemories(list);
    } catch {
      // ignore outside Tauri
    }
  }, []);

  useEffect(() => {
    void loadMemories();
  }, [loadMemories]);

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.upsertMemory(draft);
      await loadMemories();
      setDraft(blankMemory());
      setEditing(false);
      onNotify("Saved local agent memory fact.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleToggle = async (item: MemoryItemRecord, field: "enabled" | "pinned") => {
    try {
      await api.upsertMemory({ ...item, [field]: !item[field] });
      await loadMemories();
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await api.deleteMemory(id);
      await loadMemories();
      onNotify("Deleted memory item.", "info");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
      <div className="section-card">
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
          <div>
            <h3 className="section-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <Brain size={16} style={{ color: "var(--accent)" }} />
              <span>Local Persistent Agent Memory</span>
            </h3>
            <p className="section-desc">
              Teach Open Skydive durable facts and preferences (stored 100% locally in SQLite — zero cloud sync). Enabled facts are injected into task prompts without ever overriding safety rules. Never store passwords here; use the encrypted Credential Vault instead.
            </p>
          </div>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            onClick={() => {
              setDraft(blankMemory());
              setEditing(true);
            }}
          >
            <Plus size={13} /> Add Memory
          </button>
        </div>

        {editing && (
          <form
            onSubmit={handleSave}
            style={{
              display: "flex",
              flexDirection: "column",
              gap: 10,
              padding: 12,
              borderRadius: 8,
              border: "1px solid var(--border-strong)",
              background: "var(--bg-input)",
            }}
          >
            <div className="form-grid-2">
              <div className="field">
                <label>Category</label>
                <select
                  className="select"
                  value={draft.category}
                  onChange={(e) => setDraft({ ...draft, category: e.target.value })}
                >
                  {CATEGORIES.map((c) => (
                    <option key={c} value={c}>
                      {c}
                    </option>
                  ))}
                </select>
              </div>
              <div className="field" style={{ justifyContent: "flex-end" }}>
                <label style={{ display: "flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
                  <input
                    type="checkbox"
                    checked={draft.pinned}
                    onChange={(e) => setDraft({ ...draft, pinned: e.target.checked })}
                  />
                  Pin high-priority fact
                </label>
              </div>
            </div>
            <div className="field">
              <label>Fact / Preference *</label>
              <textarea
                className="textarea"
                rows={2}
                required
                aria-label="Memory fact content"
                value={draft.content}
                onChange={(e) => setDraft({ ...draft, content: e.target.value })}
                placeholder="e.g., My coding projects are stored in D:\Projects and I prefer VS Code."
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 6 }}>
              <button type="button" className="btn btn-sm" onClick={() => setEditing(false)}>
                Cancel
              </button>
              <button type="submit" className="btn btn-primary btn-sm">
                <Save size={13} /> Save Memory
              </button>
            </div>
          </form>
        )}

        {memories.length === 0 ? (
          <div style={{ fontSize: 12.5, color: "var(--text-muted)", padding: "12px 4px" }}>
            No saved memories yet. Click <strong>Add Memory</strong> to store persistent local preferences for your desktop agent.
          </div>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {memories.map((m) => (
              <div
                key={m.id}
                className="section-card"
                style={{
                  padding: "9px 12px",
                  gap: 6,
                  opacity: m.enabled ? 1 : 0.58,
                }}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    <input
                      type="checkbox"
                      checked={m.enabled}
                      aria-label={`Enable memory ${m.content}`}
                      onChange={() => void handleToggle(m, "enabled")}
                    />
                    <span className="badge badge-neutral">{m.category}</span>
                    {m.pinned && <span className="badge badge-warning">Pinned</span>}
                  </div>
                  <div style={{ display: "flex", gap: 4 }}>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={() => void handleToggle(m, "pinned")}
                      title={m.pinned ? "Unpin" : "Pin"}
                    >
                      <Bookmark size={12} fill={m.pinned ? "currentColor" : "none"} />
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={() => {
                        setDraft(m);
                        setEditing(true);
                      }}
                    >
                      Edit
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-ghost"
                      onClick={() => void handleDelete(m.id)}
                      aria-label="Delete memory"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                </div>
                <div style={{ fontSize: 13 }}>{m.content}</div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
