import React, { useRef, useState } from "react";
import { Bookmark, Copy, Download, Play, Plus, Save, SlidersHorizontal, Trash2, Upload, X, Zap } from "lucide-react";
import { api, formatError } from "@/api/tauri";
import { extractTemplateVars, fillTemplateVars } from "@/utils/templates";
import type { WorkflowRecord } from "@/types";

interface WorkflowsModalProps {
  open: boolean;
  workflows: WorkflowRecord[];
  hasEndpoint: boolean;
  onClose: () => void;
  onRefresh: () => Promise<void>;
  onRunWorkflow: (workflow: WorkflowRecord) => void;
  onRunCustomInstruction?: (instruction: string, endpointId: string | null) => void;
  onNotify: (msg: string, kind?: "info" | "success" | "error") => void;
}

function emptyWorkflow(): WorkflowRecord {
  const now = new Date().toISOString();
  return {
    id: "",
    name: "",
    description: "",
    instruction: "",
    category: "Productivity",
    endpoint_id: null,
    pinned: true,
    run_count: 0,
    created_at: now,
    updated_at: now,
  };
}

export const WorkflowsModal: React.FC<WorkflowsModalProps> = ({
  open,
  workflows,
  hasEndpoint,
  onClose,
  onRefresh,
  onRunWorkflow,
  onRunCustomInstruction,
  onNotify,
}) => {
  const [draft, setDraft] = useState<WorkflowRecord>(emptyWorkflow());
  const [editing, setEditing] = useState(false);
  const [filter, setFilter] = useState("");
  const [paramWorkflow, setParamWorkflow] = useState<WorkflowRecord | null>(null);
  const [paramValues, setParamValues] = useState<Record<string, string>>({});
  const importRef = useRef<HTMLInputElement | null>(null);

  if (!open) return null;

  const handleTriggerRun = (wf: WorkflowRecord) => {
    const vars = extractTemplateVars(wf.instruction);
    if (vars.length > 0 && onRunCustomInstruction) {
      const defaults: Record<string, string> = {};
      for (const v of vars) {
        defaults[v.name] = v.defaultValue;
      }
      setParamWorkflow(wf);
      setParamValues(defaults);
      return;
    }
    onRunWorkflow(wf);
    onClose();
  };

  const handleLaunchParameterized = (e: React.FormEvent) => {
    e.preventDefault();
    if (!paramWorkflow || !onRunCustomInstruction) return;
    const resolved = fillTemplateVars(paramWorkflow.instruction, paramValues);
    onRunCustomInstruction(resolved, paramWorkflow.endpoint_id);
    setParamWorkflow(null);
    setParamValues({});
    onClose();
  };

  const handleExport = async () => {
    try {
      const json = await api.exportWorkflowsJson();
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "open-skydive-workflows.json";
      a.click();
      URL.revokeObjectURL(url);
      onNotify("Exported saved workflows JSON.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleImport = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const imported = await api.importWorkflowsJson(text);
      await onRefresh();
      onNotify(`Imported ${imported.length} workflow(s).`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      e.target.value = "";
    }
  };

  const handleDuplicate = async (wf: WorkflowRecord) => {
    try {
      await api.upsertWorkflow({
        ...wf,
        id: "",
        name: `${wf.name} (Copy)`,
        run_count: 0,
      });
      await onRefresh();
      onNotify(`Duplicated "${wf.name}".`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const filtered = workflows.filter((w) => {
    const q = filter.trim().toLowerCase();
    if (!q) return true;
    return (
      w.name.toLowerCase().includes(q) ||
      w.instruction.toLowerCase().includes(q) ||
      w.category.toLowerCase().includes(q)
    );
  });

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.upsertWorkflow(draft);
      await onRefresh();
      setEditing(false);
      setDraft(emptyWorkflow());
      onNotify(`Saved workflow "${draft.name}".`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await api.deleteWorkflow(id);
      await onRefresh();
      onNotify("Workflow deleted.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleTogglePin = async (wf: WorkflowRecord) => {
    try {
      await api.upsertWorkflow({ ...wf, pinned: !wf.pinned });
      await onRefresh();
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label="Saved Workflows">
      <div className="modal-shell" style={{ width: "min(880px, 94vw)", height: "min(640px, 88vh)" }}>
        <div className="modal-header">
          <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 650, fontSize: 15 }}>
            <Zap size={16} style={{ color: "var(--accent)" }} />
            <span>Saved Workflows &amp; Quick Macros</span>
          </div>
          <button type="button" className="btn btn-icon btn-ghost" onClick={onClose} aria-label="Close workflows">
            <X size={17} />
          </button>
        </div>

        <div className="settings-content" style={{ flex: 1 }}>
          <div style={{ display: "flex", gap: 8, alignItems: "center", justifyContent: "space-between", flexWrap: "wrap" }}>
            <input
              className="input"
              style={{ maxWidth: 320 }}
              placeholder="Search workflows by name, category, or prompt…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              <button type="button" className="btn btn-sm" onClick={() => void handleExport()}>
                <Download size={13} /> Export
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => importRef.current?.click()}
              >
                <Upload size={13} /> Import
              </button>
              <input
                ref={importRef}
                type="file"
                accept="application/json,.json"
                style={{ display: "none" }}
                onChange={(e) => void handleImport(e)}
              />
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() => {
                  setDraft(emptyWorkflow());
                  setEditing(true);
                }}
              >
                <Plus size={14} /> New Workflow
              </button>
            </div>
          </div>

          {paramWorkflow && (
            <form className="section-card" onSubmit={handleLaunchParameterized}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                <span style={{ fontWeight: 650, display: "flex", alignItems: "center", gap: 6 }}>
                  <SlidersHorizontal size={14} style={{ color: "var(--accent)" }} />
                  Fill Parameters: {paramWorkflow.name}
                </span>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  onClick={() => setParamWorkflow(null)}
                >
                  Cancel
                </button>
              </div>
              <div className="form-grid-2">
                {extractTemplateVars(paramWorkflow.instruction).map((v) => (
                  <div key={v.name} className="field">
                    <label>{v.name}</label>
                    <input
                      className="input"
                      required={!v.defaultValue}
                      value={paramValues[v.name] ?? ""}
                      onChange={(e) =>
                        setParamValues((prev) => ({ ...prev, [v.name]: e.target.value }))
                      }
                      placeholder={v.defaultValue ? `Default: ${v.defaultValue}` : `Enter ${v.name}…`}
                    />
                  </div>
                ))}
              </div>
              <div
                style={{
                  fontSize: 12,
                  color: "var(--text-secondary)",
                  background: "var(--bg-input)",
                  padding: "6px 8px",
                  borderRadius: 6,
                }}
              >
                <strong>Preview:</strong> {fillTemplateVars(paramWorkflow.instruction, paramValues)}
              </div>
              <div style={{ display: "flex", justifyContent: "flex-end", gap: 6 }}>
                <button type="button" className="btn btn-sm" onClick={() => setParamWorkflow(null)}>
                  Cancel
                </button>
                <button type="submit" className="btn btn-primary btn-sm">
                  <Play size={13} /> Run With Parameters
                </button>
              </div>
            </form>
          )}

          {editing && (
            <form className="section-card" onSubmit={handleSave}>
              <div style={{ fontWeight: 650 }}>
                {draft.id ? `Edit Workflow: ${draft.name}` : "Create Reusable Workflow"}
              </div>
              <div className="form-grid-2">
                <div className="field">
                  <label>Name *</label>
                  <input
                    className="input"
                    required
                    value={draft.name}
                    onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                    placeholder="e.g. Clean Up Screenshots"
                  />
                </div>
                <div className="field">
                  <label>Category</label>
                  <input
                    className="input"
                    value={draft.category}
                    onChange={(e) => setDraft({ ...draft, category: e.target.value })}
                    placeholder="Productivity / Files / Dev / Browser"
                  />
                </div>
              </div>
              <div className="field">
                <label>Short Description</label>
                <input
                  className="input"
                  value={draft.description}
                  onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                  placeholder="What does this workflow accomplish?"
                />
              </div>
              <div className="field">
                <label>Natural-Language Instruction *</label>
                <textarea
                  className="textarea"
                  rows={3}
                  required
                  value={draft.instruction}
                  onChange={(e) => setDraft({ ...draft, instruction: e.target.value })}
                  placeholder="Describe the steps or goal for Open Skydive… (Tip: use {{topic}} or {{browser=Chrome}} for fillable parameters)"
                />
              </div>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <input
                    type="checkbox"
                    checked={draft.pinned}
                    onChange={(e) => setDraft({ ...draft, pinned: e.target.checked })}
                  />
                  Pin to Floating Command Bar
                </label>
                <div style={{ display: "flex", gap: 6 }}>
                  <button type="button" className="btn btn-sm" onClick={() => setEditing(false)}>
                    Cancel
                  </button>
                  <button type="submit" className="btn btn-primary btn-sm">
                    <Save size={13} /> Save Workflow
                  </button>
                </div>
              </div>
            </form>
          )}

          <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(260px, 1fr))", gap: 10 }}>
            {filtered.map((wf) => (
              <div key={wf.id} className="section-card" style={{ padding: 12, gap: 8 }}>
                <div style={{ display: "flex", alignItems: "flex-start", justifyContent: "space-between", gap: 6 }}>
                  <div>
                    <div style={{ fontWeight: 650, fontSize: 13.5 }}>{wf.name}</div>
                    <div style={{ display: "flex", gap: 5, marginTop: 3, flexWrap: "wrap" }}>
                      <span className="badge badge-neutral">{wf.category}</span>
                      {extractTemplateVars(wf.instruction).length > 0 && (
                        <span className="badge badge-purple">Template</span>
                      )}
                      {wf.run_count > 0 && (
                        <span className="badge badge-accent">{wf.run_count} runs</span>
                      )}
                    </div>
                  </div>
                  <button
                    type="button"
                    className={`btn btn-sm ${wf.pinned ? "btn-warning" : "btn-ghost"}`}
                    onClick={() => void handleTogglePin(wf)}
                    title={wf.pinned ? "Unpin from Command Bar" : "Pin to Command Bar"}
                  >
                    <Bookmark size={12} fill={wf.pinned ? "currentColor" : "none"} />
                  </button>
                </div>

                {wf.description && (
                  <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>{wf.description}</div>
                )}
                <div
                  style={{
                    fontSize: 11.5,
                    color: "var(--text-muted)",
                    background: "var(--bg-input)",
                    padding: "6px 8px",
                    borderRadius: 6,
                  }}
                >
                  {wf.instruction}
                </div>

                <div style={{ display: "flex", gap: 6, marginTop: "auto" }}>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={!hasEndpoint}
                    onClick={() => handleTriggerRun(wf)}
                  >
                    <Play size={12} /> Run
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      setDraft(wf);
                      setEditing(true);
                    }}
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-ghost"
                    onClick={() => void handleDuplicate(wf)}
                    title="Duplicate workflow"
                  >
                    <Copy size={12} />
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-ghost"
                    onClick={() => void handleDelete(wf.id)}
                    title="Delete workflow"
                  >
                    <Trash2 size={12} />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
};
