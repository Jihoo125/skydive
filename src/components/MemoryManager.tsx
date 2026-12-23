import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Bookmark, Brain, Download, Plus, Save, Search, Trash2, Upload } from "lucide-react";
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
  const [searchQuery, setSearchQuery] = useState("");
  const [categoryFilter, setCategoryFilter] = useState("All");
  const importInputRef = useRef<HTMLInputElement | null>(null);

  const availableCategories = useMemo(() => {
    const set = new Set<string>(CATEGORIES);
    for (const m of memories) {
      if (m.category.trim()) set.add(m.category.trim());
    }
    return ["All", ...Array.from(set)];
  }, [memories]);

  const filteredMemories = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return memories.filter((m) => {
      if (categoryFilter !== "All" && m.category !== categoryFilter) return false;
      if (!q) return true;
      return (
        m.content.toLowerCase().includes(q) || m.category.toLowerCase().includes(q)
      );
    });
  }, [memories, searchQuery, categoryFilter]);

  const handleExportJson = () => {
    const payload = JSON.stringify(
      {
        schema_version: 1,
        exported_at: new Date().toISOString(),
        memories,
      },
      null,
      2
    );
    const blob = new Blob([payload], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "open-skydive-memories.json";
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
    onNotify(`Exported ${memories.length} memory item(s) to JSON.`, "success");
  };

  const handleImportJson = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const raw =
        typeof file.text === "function"
          ? await file.text()
          : await new Response(file).text();
      const parsed = JSON.parse(raw) as unknown;
      const list = Array.isArray(parsed)
        ? parsed
        : parsed && typeof parsed === "object" && Array.isArray((parsed as { memories?: unknown }).memories)
          ? (parsed as { memories: unknown[] }).memories
          : null;
      if (!list) {
        onNotify("Invalid memories JSON: expected an array or { memories: [...] }.", "error");
        return;
      }
      const now = new Date().toISOString();
      let imported = 0;
      for (const entry of list) {
        if (!entry || typeof entry !== "object") continue;
        const rec = entry as Record<string, unknown>;
        const content = typeof rec.content === "string" ? rec.content.trim() : "";
        if (!content) continue;
        const item: MemoryItemRecord = {
          id: typeof rec.id === "string" ? rec.id.trim() : "",
          category:
            typeof rec.category === "string" && rec.category.trim()
              ? rec.category.trim()
              : "Preferences",
          content,
          enabled: typeof rec.enabled === "boolean" ? rec.enabled : true,
          pinned: typeof rec.pinned === "boolean" ? rec.pinned : false,
          created_at: typeof rec.created_at === "string" && rec.created_at ? rec.created_at : now,
          updated_at: typeof rec.updated_at === "string" && rec.updated_at ? rec.updated_at : now,
        };
        await api.upsertMemory(item);
        imported += 1;
      }
      await loadMemories();
      if (imported === 0) {
        onNotify("No valid memory items found in JSON file.", "info");
      } else {
        onNotify(`Imported ${imported} local memory item(s) from JSON.`, "success");
      }
    } catch (err) {
      onNotify(`Memory import failed: ${formatError(err)}`, "error");
    } finally {
      e.target.value = "";
    }
  };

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
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => importInputRef.current?.click()}
              aria-label="Import memories JSON"
              title="Import local agent memories from a portable JSON file"
            >
              <Upload size={13} /> Import JSON
            </button>
            <input
              ref={importInputRef}
              type="file"
              accept="application/json,.json"
              aria-label="Import memories JSON file"
              style={{ display: "none" }}
              onChange={(e) => void handleImportJson(e)}
            />
            <button
              type="button"
              className="btn btn-sm"
              disabled={memories.length === 0}
              onClick={handleExportJson}
              aria-label="Export memories JSON"
              title="Download saved local agent memories as portable JSON"
            >
              <Download size={13} /> Export JSON
            </button>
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
        </div>

        {memories.length > 0 && (
          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <div style={{ position: "relative", flex: "1 1 220px" }}>
              <Search
                size={13}
                style={{
                  position: "absolute",
                  left: 9,
                  top: "50%",
                  transform: "translateY(-50%)",
                  color: "var(--text-muted)",
                  pointerEvents: "none",
                }}
              />
              <input
                type="search"
                className="input"
                style={{ paddingLeft: 28, fontSize: 12.5 }}
                aria-label="Search agent memories"
                placeholder="Search memories by keyword or category…"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
              />
            </div>
            <select
              className="select"
              style={{ width: "auto", minWidth: 130, fontSize: 12.5 }}
              aria-label="Filter memories by category"
              value={categoryFilter}
              onChange={(e) => setCategoryFilter(e.target.value)}
            >
              {availableCategories.map((c) => (
                <option key={c} value={c}>
                  {c === "All" ? "All Categories" : c}
                </option>
              ))}
            </select>
            <span className="badge badge-neutral">
              {filteredMemories.length} / {memories.length}
            </span>
          </div>
        )}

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
        ) : filteredMemories.length === 0 ? (
          <div style={{ fontSize: 12.5, color: "var(--text-muted)", padding: "12px 4px" }}>
            No memories match your current search or category filter.
          </div>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {filteredMemories.map((m) => (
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
