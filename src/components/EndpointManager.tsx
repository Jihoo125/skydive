import React, { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  Copy,
  Download,
  Eye,
  KeyRound,
  Loader2,
  Plus,
  Plug,
  Radar,
  Save,
  Star,
  Trash2,
  Upload,
  XCircle,
} from "lucide-react";
import { api, formatError } from "@/api/tauri";
import { LocalModelPanel } from "@/components/LocalModelPanel";
import type {
  ApiProtocol,
  DiscoveredLocalModel,
  EndpointConfig,
  EndpointTestResult,
} from "@/types";

interface EndpointManagerProps {
  endpoints: EndpointConfig[];
  initialSubTab?: "endpoints" | "local";
  onRefresh: () => Promise<void>;
  onNotify: (msg: string, kind?: "info" | "success" | "error") => void;
}

interface ProviderTemplate {
  label: string;
  provider_name: string;
  display_name: string;
  base_url: string;
  api_path: string;
  model_id: string;
  protocol: ApiProtocol;
  auth_header_name: string;
  auth_prefix: string;
  supports_vision: boolean;
}

const TEMPLATES: ProviderTemplate[] = [
  {
    label: "OpenAI-Compatible",
    provider_name: "openai-compatible",
    display_name: "OpenAI-Compatible Endpoint",
    base_url: "https://api.example.com/v1",
    api_path: "/chat/completions",
    model_id: "",
    protocol: "chat_completions",
    auth_header_name: "Authorization",
    auth_prefix: "Bearer ",
    supports_vision: true,
  },
  {
    label: "OpenAI (Responses API)",
    provider_name: "openai",
    display_name: "OpenAI Responses",
    base_url: "https://api.openai.com/v1",
    api_path: "/responses",
    model_id: "",
    protocol: "responses",
    auth_header_name: "Authorization",
    auth_prefix: "Bearer ",
    supports_vision: true,
  },
  {
    label: "OpenAI (Chat Completions)",
    provider_name: "openai",
    display_name: "OpenAI Chat",
    base_url: "https://api.openai.com/v1",
    api_path: "/chat/completions",
    model_id: "",
    protocol: "chat_completions",
    auth_header_name: "Authorization",
    auth_prefix: "Bearer ",
    supports_vision: true,
  },
  {
    label: "Anthropic Messages",
    provider_name: "anthropic",
    display_name: "Anthropic Claude",
    base_url: "https://api.anthropic.com/v1",
    api_path: "/messages",
    model_id: "",
    protocol: "anthropic_messages",
    auth_header_name: "x-api-key",
    auth_prefix: "",
    supports_vision: true,
  },
  {
    label: "Google Gemini",
    provider_name: "google-gemini",
    display_name: "Google Gemini",
    base_url: "https://generativelanguage.googleapis.com/v1beta",
    api_path: "/models/{model}:generateContent",
    model_id: "",
    protocol: "gemini_generate_content",
    auth_header_name: "x-goog-api-key",
    auth_prefix: "",
    supports_vision: true,
  },
  {
    label: "Local Ollama",
    provider_name: "local-ollama",
    display_name: "Local Ollama",
    base_url: "http://localhost:11434/v1",
    api_path: "/chat/completions",
    model_id: "",
    protocol: "chat_completions",
    auth_header_name: "Authorization",
    auth_prefix: "Bearer ",
    supports_vision: true,
  },
  {
    label: "Local LM Studio / vLLM",
    provider_name: "local-server",
    display_name: "Local Inference Server",
    base_url: "http://localhost:1234/v1",
    api_path: "/chat/completions",
    model_id: "",
    protocol: "chat_completions",
    auth_header_name: "Authorization",
    auth_prefix: "Bearer ",
    supports_vision: false,
  },
  {
    label: "Custom Provider",
    provider_name: "custom",
    display_name: "Custom AI Provider",
    base_url: "",
    api_path: "/chat/completions",
    model_id: "",
    protocol: "chat_completions",
    auth_header_name: "Authorization",
    auth_prefix: "Bearer ",
    supports_vision: false,
  },
];

function createBlankEndpoint(tpl: ProviderTemplate = TEMPLATES[0]): EndpointConfig {
  const now = new Date().toISOString();
  return {
    id: "",
    provider_name: tpl.provider_name,
    display_name: tpl.display_name,
    base_url: tpl.base_url,
    api_path: tpl.api_path,
    model_id: tpl.model_id,
    protocol: tpl.protocol,
    auth_header_name: tpl.auth_header_name,
    auth_prefix: tpl.auth_prefix,
    custom_headers: {},
    timeout_seconds: 60,
    max_retries: 2,
    temperature: 0.2,
    custom_params: {},
    capabilities: {
      supports_vision: tpl.supports_vision,
      image_max_dimension: 1536,
      image_max_bytes: 2 * 1024 * 1024,
      supports_structured_json: true,
      supports_streaming: true,
      supports_tool_calling: false,
      context_window: 128000,
      max_output_tokens: 4096,
    },
    is_default: false,
    has_api_key: false,
    created_at: now,
    updated_at: now,
  };
}

export const EndpointManager: React.FC<EndpointManagerProps> = ({
  endpoints,
  initialSubTab = "endpoints",
  onRefresh,
  onNotify,
}) => {
  const [subTab, setSubTab] = useState<"endpoints" | "local">(initialSubTab);
  const [selectedId, setSelectedId] = useState<string | "new">(
    endpoints[0]?.id ?? "new"
  );

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);
  const [explicitNew, setExplicitNew] = useState(false);
  const [draft, setDraft] = useState<EndpointConfig>(() =>
    endpoints[0] ? structuredClone(endpoints[0]) : createBlankEndpoint()
  );
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [clearStoredKey, setClearStoredKey] = useState(false);
  const [headersRows, setHeadersRows] = useState<Array<{ key: string; value: string }>>([]);
  const [customParamsText, setCustomParamsText] = useState("{}");
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState<"connection" | "vision" | null>(null);
  const [testResult, setTestResult] = useState<EndpointTestResult | null>(null);
  const [scanningLocal, setScanningLocal] = useState(false);
  const [discoveredLocal, setDiscoveredLocal] = useState<DiscoveredLocalModel[]>([]);
  const [fetchingModels, setFetchingModels] = useState(false);
  const [remoteModels, setRemoteModels] = useState<string[]>([]);
  const importInputRef = useRef<HTMLInputElement | null>(null);

  const handleFetchModels = async () => {
    if (!draft.id) {
      onNotify("Save this endpoint first to fetch models from its /models route.", "info");
      return;
    }
    setFetchingModels(true);
    try {
      const list = await api.fetchEndpointModels(draft.id);
      setRemoteModels(list);
      if (list.length === 0) {
        onNotify("Endpoint /models returned an empty list.", "info");
      } else {
        onNotify(`Loaded ${list.length} model ID(s) from endpoint.`, "success");
      }
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setFetchingModels(false);
    }
  };

  const handleScanLocal = async () => {
    setScanningLocal(true);
    try {
      const models = await api.discoverLocalModels();
      setDiscoveredLocal(models);
      if (models.length === 0) {
        onNotify(
          "No running local inference servers detected on ports 11434 (Ollama), 1234 (LM Studio), 8000, or 8080.",
          "info"
        );
      } else {
        onNotify(`Discovered ${models.length} local model(s). Click one to import.`, "success");
      }
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setScanningLocal(false);
    }
  };

  const handleImportDiscovered = async (m: DiscoveredLocalModel) => {
    const ep = createBlankEndpoint({
      label: m.server_name,
      provider_name: "local-discovered",
      display_name: `${m.server_name} — ${m.model_id}`,
      base_url: m.base_url,
      api_path: m.api_path,
      model_id: m.model_id,
      protocol: m.protocol,
      auth_header_name: "Authorization",
      auth_prefix: "Bearer ",
      supports_vision: m.likely_vision,
    });
    try {
      const saved = await api.upsertEndpoint({ config: ep, api_key: null });
      await onRefresh();
      setExplicitNew(false);
      setSelectedId(saved.id);
      onNotify(`Added local endpoint "${saved.display_name}".`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const loadIntoDraft = (ep: EndpointConfig) => {
    setDraft(structuredClone(ep));
    setApiKeyInput("");
    setClearStoredKey(false);
    setHeadersRows(
      Object.entries(ep.custom_headers ?? {}).map(([key, value]) => ({ key, value }))
    );
    setCustomParamsText(JSON.stringify(ep.custom_params ?? {}, null, 2));
    setTestResult(null);
    setRemoteModels([]);
  };

  useEffect(() => {
    if (selectedId === "new") {
      if (!explicitNew && endpoints.length > 0) {
        setSelectedId(endpoints[0].id);
        loadIntoDraft(endpoints[0]);
      }
      return;
    }
    const found = endpoints.find((e) => e.id === selectedId);
    if (found) {
      loadIntoDraft(found);
    } else if (endpoints.length > 0) {
      setSelectedId(endpoints[0].id);
      loadIntoDraft(endpoints[0]);
    } else {
      setSelectedId("new");
      loadIntoDraft(createBlankEndpoint());
    }
  }, [endpoints, selectedId, explicitNew]);

  const handleStartNew = (tpl: ProviderTemplate) => {
    setExplicitNew(true);
    setSelectedId("new");
    loadIntoDraft(createBlankEndpoint(tpl));
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    let parsedParams: Record<string, unknown> = {};
    try {
      const val = JSON.parse(customParamsText.trim() || "{}");
      if (typeof val !== "object" || val === null || Array.isArray(val)) {
        onNotify("Custom model parameters must be a JSON object (e.g. {\"seed\": 42}).", "error");
        return;
      }
      parsedParams = val as Record<string, unknown>;
    } catch (err) {
      onNotify(`Invalid JSON in custom parameters: ${formatError(err)}`, "error");
      return;
    }

    const custom_headers: Record<string, string> = {};
    for (const row of headersRows) {
      const k = row.key.trim();
      if (k) custom_headers[k] = row.value;
    }

    const configToSave: EndpointConfig = {
      ...draft,
      custom_headers,
      custom_params: parsedParams,
    };

    const keyPayload: string | null = clearStoredKey
      ? ""
      : apiKeyInput.trim().length > 0
      ? apiKeyInput.trim()
      : null;

    setSaving(true);
    try {
      const saved = await api.upsertEndpoint({
        config: configToSave,
        api_key: keyPayload,
      });
      await onRefresh();
      setExplicitNew(false);
      setSelectedId(saved.id);
      setApiKeyInput("");
      setClearStoredKey(false);
      onNotify(`Saved endpoint "${saved.display_name}".`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setSaving(false);
    }
  };

  const handleDuplicate = async () => {
    if (!draft.id) return;
    try {
      const copy = await api.duplicateEndpoint(draft.id);
      await onRefresh();
      setSelectedId(copy.id);
      onNotify(`Duplicated endpoint as "${copy.display_name}".`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleDelete = async () => {
    if (!draft.id) return;
    try {
      await api.deleteEndpoint(draft.id);
      await onRefresh();
      setSelectedId("new");
      onNotify("Endpoint deleted and credential removed.", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleSetDefault = async () => {
    if (!draft.id) return;
    try {
      const ep = await api.setDefaultEndpoint(draft.id);
      await onRefresh();
      onNotify(`"${ep.display_name}" is now the default endpoint.`, "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleTest = async (kind: "connection" | "vision") => {
    if (!draft.id) {
      onNotify("Save the endpoint first before testing.", "error");
      return;
    }
    setTesting(kind);
    setTestResult(null);
    try {
      const res =
        kind === "connection"
          ? await api.testEndpointConnection(draft.id)
          : await api.testEndpointVision(draft.id);
      setTestResult(res);
      if (res.ok) {
        onNotify(
          `${kind === "vision" ? "Vision" : "Connection"} test passed in ${res.latency_ms}ms.`,
          "success"
        );
      } else {
        onNotify(res.error_message || "Endpoint test failed.", "error");
      }
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      setTesting(null);
    }
  };

  const handleExport = async () => {
    try {
      const bundle = await api.exportEndpoints();
      const json = JSON.stringify(bundle, null, 2);
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "open-skydive-endpoints.json";
      a.click();
      URL.revokeObjectURL(url);
      onNotify("Exported endpoints JSON (API keys excluded for security).", "success");
    } catch (err) {
      onNotify(formatError(err), "error");
    }
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const imported = await api.importEndpoints(text);
      await onRefresh();
      if (imported[0]) setSelectedId(imported[0].id);
      onNotify(
        `Imported ${imported.length} endpoint(s). Add API keys in Credential Manager as needed.`,
        "success"
      );
    } catch (err) {
      onNotify(formatError(err), "error");
    } finally {
      e.target.value = "";
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
      <div style={{ display: "flex", gap: 6, borderBottom: "1px solid var(--border)", paddingBottom: 8 }}>
        <button
          type="button"
          className={`btn btn-sm ${subTab === "endpoints" ? "btn-primary" : ""}`}
          onClick={() => setSubTab("endpoints")}
          aria-label="Custom and Cloud Endpoints tab"
        >
          Custom &amp; Cloud Endpoints
        </button>
        <button
          type="button"
          className={`btn btn-sm ${subTab === "local" ? "btn-primary" : ""}`}
          onClick={() => setSubTab("local")}
          aria-label="Local Model llama.cpp tab"
        >
          Local Model (llama.cpp)
        </button>
      </div>

      {subTab === "local" ? (
        <LocalModelPanel onRefreshEndpoints={onRefresh} onNotify={onNotify} />
      ) : (
        <>
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          flexWrap: "wrap",
          gap: 8,
        }}
      >
        <div>
          <h3 className="section-title">Model Providers &amp; Custom AI Endpoints</h3>
          <p className="section-desc">
            Connect any OpenAI, OpenAI-compatible, local inference (Ollama/LM Studio/vLLM), or custom HTTP endpoint. API keys are stored encrypted via Windows Credential Manager and never exported.
          </p>
        </div>
        <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
          <button
            type="button"
            className="btn btn-sm"
            disabled={scanningLocal}
            onClick={() => void handleScanLocal()}
            title="Scan localhost for running Ollama, LM Studio, vLLM, or llama.cpp models"
          >
            {scanningLocal ? <Loader2 size={13} /> : <Radar size={13} />}
            <span>Scan Local Servers</span>
          </button>
          <button type="button" className="btn btn-sm" onClick={handleExport}>
            <Download size={13} />
            <span>Export JSON</span>
          </button>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => importInputRef.current?.click()}
          >
            <Upload size={13} />
            <span>Import JSON</span>
          </button>
          <input
            ref={importInputRef}
            type="file"
            accept="application/json,.json"
            style={{ display: "none" }}
            onChange={handleImportFile}
          />
        </div>
      </div>

      {/* Quick Template Starter Strip */}
      <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
        <span style={{ fontSize: 12, color: "var(--text-secondary)", fontWeight: 600 }}>
          New from template:
        </span>
        {TEMPLATES.map((tpl) => (
          <button
            key={tpl.label}
            type="button"
            className="btn btn-sm"
            onClick={() => handleStartNew(tpl)}
          >
            <Plus size={12} />
            <span>{tpl.label}</span>
          </button>
        ))}
      </div>

      {discoveredLocal.length > 0 && (
        <div className="section-card" style={{ padding: 10, gap: 6 }}>
          <div style={{ fontWeight: 600, fontSize: 12.5 }}>
            Discovered Local Models ({discoveredLocal.length})
          </div>
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            {discoveredLocal.map((m, idx) => (
              <button
                key={`${m.base_url}-${m.model_id}-${idx}`}
                type="button"
                className="btn btn-sm"
                onClick={() => void handleImportDiscovered(m)}
              >
                <Plus size={12} />
                <span>
                  {m.server_name}: {m.model_id} {m.likely_vision ? "(Vision)" : ""}
                </span>
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="endpoints-grid">
        {/* Saved Endpoints List */}
        <div className="endpoint-list">
          {endpoints.length === 0 ? (
            <div className="section-card" style={{ color: "var(--text-muted)", fontSize: 12.5 }}>
              No endpoints configured yet. Fill in the form on the right and click Save Endpoint.
            </div>
          ) : (
            endpoints.map((ep) => (
              <button
                key={ep.id}
                type="button"
                className={`endpoint-list-item ${selectedId === ep.id ? "selected" : ""}`}
                onClick={() => {
                  setExplicitNew(false);
                  setSelectedId(ep.id);
                }}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 4 }}>
                  <span style={{ fontWeight: 650, fontSize: 13 }}>{ep.display_name}</span>
                  {ep.is_default && (
                    <span className="badge badge-accent">
                      <Star size={10} fill="currentColor" /> Default
                    </span>
                  )}
                </div>
                <div style={{ fontSize: 11.5, color: "var(--text-secondary)", overflow: "hidden", textOverflow: "ellipsis" }}>
                  {ep.model_id || "(no model)"}
                </div>
                <div style={{ display: "flex", gap: 4, flexWrap: "wrap", marginTop: 2 }}>
                  <span className="badge badge-neutral">
                    {ep.protocol === "responses"
                      ? "Responses"
                      : ep.protocol === "anthropic_messages"
                      ? "Anthropic"
                      : ep.protocol === "gemini_generate_content"
                      ? "Gemini"
                      : "Chat"}
                  </span>
                  {ep.provider_name === "local-llama-cpp" && (
                    <span className="badge badge-success">Local Managed</span>
                  )}
                  {ep.capabilities.supports_vision && (
                    <span className="badge badge-purple">Vision</span>
                  )}
                  {ep.has_api_key && (
                    <span className="badge badge-success">
                      <KeyRound size={10} /> Key
                    </span>
                  )}
                </div>
              </button>
            ))
          )}
        </div>

        {/* Editor Form */}
        <form className="section-card" onSubmit={handleSave}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
            <span style={{ fontWeight: 650 }}>
              {selectedId === "new" ? "New AI Endpoint" : `Edit: ${draft.display_name}`}
            </span>
            {draft.id && (
              <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                {!draft.is_default && (
                  <button type="button" className="btn btn-sm" onClick={handleSetDefault}>
                    <Star size={12} /> Set Default
                  </button>
                )}
                <button type="button" className="btn btn-sm" onClick={handleDuplicate}>
                  <Copy size={12} /> Duplicate
                </button>
                <button type="button" className="btn btn-danger btn-sm" onClick={handleDelete}>
                  <Trash2 size={12} /> Delete
                </button>
              </div>
            )}
          </div>

          <div className="form-grid-2">
            <div className="field">
              <label>Display Name *</label>
              <input
                className="input"
                required
                value={draft.display_name}
                onChange={(e) => setDraft({ ...draft, display_name: e.target.value })}
                placeholder="e.g. My Vision Model"
              />
            </div>
            <div className="field">
              <label>Provider Name</label>
              <input
                className="input"
                value={draft.provider_name}
                onChange={(e) => setDraft({ ...draft, provider_name: e.target.value })}
                placeholder="openai / openai-compatible / local / custom"
              />
            </div>
          </div>

          <div className="form-grid-2">
            <div className="field">
              <label>Base URL *</label>
              <input
                className="input"
                required
                value={draft.base_url}
                onChange={(e) => setDraft({ ...draft, base_url: e.target.value })}
                placeholder="https://api.example.com/v1"
              />
            </div>
            <div className="field">
              <label>API Endpoint Path</label>
              <input
                className="input"
                value={draft.api_path}
                onChange={(e) => setDraft({ ...draft, api_path: e.target.value })}
                placeholder="/chat/completions or /responses"
              />
            </div>
          </div>

          <div className="form-grid-2">
            <div className="field">
              <label style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6 }}>
                <span>Model ID *</span>
                {draft.id && (
                  <button
                    type="button"
                    className="btn btn-sm btn-ghost"
                    style={{ padding: "1px 6px", fontSize: 11 }}
                    disabled={fetchingModels}
                    onClick={() => void handleFetchModels()}
                    title="Query this endpoint's /models API to browse available model IDs"
                  >
                    {fetchingModels ? "Fetching…" : "Fetch Models"}
                  </button>
                )}
              </label>
              <input
                className="input"
                required
                value={draft.model_id}
                onChange={(e) => setDraft({ ...draft, model_id: e.target.value })}
                placeholder="e.g. gpt-4.1, qwen2.5-vl, custom-model"
              />
              {remoteModels.length > 0 && (
                <select
                  className="select"
                  aria-label="Choose fetched model ID"
                  style={{ marginTop: 4, fontSize: 12 }}
                  value={remoteModels.includes(draft.model_id) ? draft.model_id : ""}
                  onChange={(e) => {
                    if (e.target.value) {
                      setDraft({ ...draft, model_id: e.target.value });
                    }
                  }}
                >
                  <option value="">Select from {remoteModels.length} fetched model(s)…</option>
                  {remoteModels.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </select>
              )}
            </div>
            <div className="field">
              <label>API Protocol *</label>
              <select
                className="select"
                value={draft.protocol}
                onChange={(e) => {
                  const proto = e.target.value as ApiProtocol;
                  let nextPath = draft.api_path;
                  let nextAuthHeader = draft.auth_header_name;
                  let nextAuthPrefix = draft.auth_prefix;
                  if (proto === "responses") {
                    nextPath = "/responses";
                  } else if (proto === "chat_completions") {
                    nextPath = "/chat/completions";
                  } else if (proto === "anthropic_messages") {
                    nextPath = "/messages";
                    if (nextAuthHeader === "Authorization") {
                      nextAuthHeader = "x-api-key";
                      nextAuthPrefix = "";
                    }
                  } else if (proto === "gemini_generate_content") {
                    nextPath = "/models/{model}:generateContent";
                    if (nextAuthHeader === "Authorization") {
                      nextAuthHeader = "x-goog-api-key";
                      nextAuthPrefix = "";
                    }
                  }
                  setDraft({
                    ...draft,
                    protocol: proto,
                    api_path: nextPath,
                    auth_header_name: nextAuthHeader,
                    auth_prefix: nextAuthPrefix,
                  });
                }}
              >
                <option value="chat_completions">OpenAI Chat Completions API (/chat/completions)</option>
                <option value="responses">OpenAI Responses API (/responses)</option>
                <option value="anthropic_messages">Anthropic Messages API (/v1/messages)</option>
                <option value="gemini_generate_content">Google Gemini API (/models/&#123;model&#125;:generateContent)</option>
              </select>
            </div>
          </div>

          {/* Secure API Key */}
          <div className="field">
            <label style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <span>API Key (stored encrypted in Windows Credential Manager)</span>
              {draft.has_api_key && !clearStoredKey && (
                <span className="badge badge-success">
                  <KeyRound size={11} /> Key stored securely
                </span>
              )}
            </label>
            <div style={{ display: "flex", gap: 6 }}>
              <input
                className="input"
                type="password"
                autoComplete="off"
                value={apiKeyInput}
                onChange={(e) => {
                  setApiKeyInput(e.target.value);
                  setClearStoredKey(false);
                }}
                placeholder={
                  draft.has_api_key && !clearStoredKey
                    ? "•••••••••••••••• (leave blank to keep stored key)"
                    : "Enter API key (optional for local servers)"
                }
              />
              {draft.has_api_key && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    setApiKeyInput("");
                    setClearStoredKey(true);
                  }}
                >
                  Clear Key
                </button>
              )}
            </div>
          </div>

          {/* Auth Header, Timeout, Retries, Temperature */}
          <div className="form-grid-3">
            <div className="field">
              <label>Auth Header</label>
              <input
                className="input"
                value={draft.auth_header_name}
                onChange={(e) => setDraft({ ...draft, auth_header_name: e.target.value })}
                placeholder="Authorization"
              />
            </div>
            <div className="field">
              <label>Auth Prefix</label>
              <input
                className="input"
                value={draft.auth_prefix}
                onChange={(e) => setDraft({ ...draft, auth_prefix: e.target.value })}
                placeholder="Bearer "
              />
            </div>
            <div className="field">
              <label>
                <input
                  type="checkbox"
                  checked={draft.temperature !== null}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      temperature: e.target.checked ? 0.2 : null,
                    })
                  }
                />{" "}
                Temperature
              </label>
              <input
                className="input"
                type="number"
                step="0.05"
                min="0"
                max="2"
                disabled={draft.temperature === null}
                value={draft.temperature ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    temperature: e.target.value === "" ? null : Number(e.target.value),
                  })
                }
              />
            </div>
          </div>

          <div className="form-grid-3">
            <div className="field">
              <label>Timeout (sec)</label>
              <input
                className="input"
                type="number"
                min={1}
                max={600}
                value={draft.timeout_seconds}
                onChange={(e) =>
                  setDraft({ ...draft, timeout_seconds: Number(e.target.value) || 60 })
                }
              />
            </div>
            <div className="field">
              <label>Max Retries</label>
              <input
                className="input"
                type="number"
                min={0}
                max={5}
                value={draft.max_retries}
                onChange={(e) =>
                  setDraft({ ...draft, max_retries: Number(e.target.value) || 0 })
                }
              />
            </div>
            <div className="field">
              <label>Max Output Tokens</label>
              <input
                className="input"
                type="number"
                min={64}
                max={128000}
                value={draft.capabilities.max_output_tokens ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    capabilities: {
                      ...draft.capabilities,
                      max_output_tokens: e.target.value ? Number(e.target.value) : null,
                    },
                  })
                }
              />
            </div>
          </div>

          <div className="form-grid-2">
            <div className="field">
              <label>Input Price ($ USD / 1M tokens, optional)</label>
              <input
                className="input"
                type="number"
                step="0.01"
                min={0}
                max={10000}
                aria-label="Input cost per 1M tokens USD"
                placeholder="e.g. 2.50 (blank or 0 for local)"
                value={draft.input_cost_per_1m_usd ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    input_cost_per_1m_usd:
                      e.target.value.trim() === "" ? null : Math.max(0, Number(e.target.value) || 0),
                  })
                }
              />
            </div>
            <div className="field">
              <label>Output Price ($ USD / 1M tokens, optional)</label>
              <input
                className="input"
                type="number"
                step="0.01"
                min={0}
                max={10000}
                aria-label="Output cost per 1M tokens USD"
                placeholder="e.g. 10.00 (blank or 0 for local)"
                value={draft.output_cost_per_1m_usd ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    output_cost_per_1m_usd:
                      e.target.value.trim() === "" ? null : Math.max(0, Number(e.target.value) || 0),
                  })
                }
              />
            </div>
          </div>

          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 6,
              flexWrap: "wrap",
              marginTop: -4,
            }}
            aria-label="Model pricing presets"
          >
            <span style={{ fontSize: 11.5, color: "var(--text-muted)" }}>Pricing presets:</span>
            {(
              [
                ["Local / Free ($0/$0)", 0, 0],
                ["GPT-4o ($2.50/$10)", 2.5, 10],
                ["GPT-4o-mini ($0.15/$0.60)", 0.15, 0.6],
                ["Claude Sonnet ($3/$15)", 3, 15],
                ["Gemini Flash ($0.15/$0.60)", 0.15, 0.6],
              ] as const
            ).map(([label, inUsd, outUsd]) => (
              <button
                key={label}
                type="button"
                className="btn btn-sm btn-ghost"
                style={{ fontSize: 11, padding: "2px 7px" }}
                onClick={() =>
                  setDraft({
                    ...draft,
                    input_cost_per_1m_usd: inUsd,
                    output_cost_per_1m_usd: outUsd,
                  })
                }
              >
                {label}
              </button>
            ))}
          </div>

          {/* Model Capabilities */}
          <div>
            <div style={{ fontWeight: 600, fontSize: 12, color: "var(--text-secondary)", marginBottom: 6 }}>
              Model Capabilities (disable unsupported features for OpenAI-compatible servers)
            </div>
            <div style={{ display: "flex", flexWrap: "wrap", gap: 14 }}>
              <label style={{ display: "flex", alignItems: "center", gap: 5 }}>
                <input
                  type="checkbox"
                  checked={draft.capabilities.supports_vision}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      capabilities: { ...draft.capabilities, supports_vision: e.target.checked },
                    })
                  }
                />
                Vision / Image Input
              </label>
              <label style={{ display: "flex", alignItems: "center", gap: 5 }}>
                <input
                  type="checkbox"
                  checked={draft.capabilities.supports_streaming}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      capabilities: { ...draft.capabilities, supports_streaming: e.target.checked },
                    })
                  }
                />
                Streaming (SSE)
              </label>
              <label style={{ display: "flex", alignItems: "center", gap: 5 }}>
                <input
                  type="checkbox"
                  checked={draft.capabilities.supports_structured_json}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      capabilities: {
                        ...draft.capabilities,
                        supports_structured_json: e.target.checked,
                      },
                    })
                  }
                />
                Structured JSON Mode
              </label>
              <label style={{ display: "flex", alignItems: "center", gap: 5 }}>
                <input
                  type="checkbox"
                  checked={draft.capabilities.supports_tool_calling}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      capabilities: {
                        ...draft.capabilities,
                        supports_tool_calling: e.target.checked,
                      },
                    })
                  }
                />
                Tool Calling
              </label>
            </div>
          </div>

          <div className="form-grid-2">
            <div className="field">
              <label>Image Max Dimension (px)</label>
              <input
                className="input"
                type="number"
                min={320}
                max={4096}
                value={draft.capabilities.image_max_dimension ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    capabilities: {
                      ...draft.capabilities,
                      image_max_dimension: e.target.value ? Number(e.target.value) : null,
                    },
                  })
                }
              />
            </div>
            <div className="field">
              <label>Context Window (tokens)</label>
              <input
                className="input"
                type="number"
                min={1024}
                value={draft.capabilities.context_window ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    capabilities: {
                      ...draft.capabilities,
                      context_window: e.target.value ? Number(e.target.value) : null,
                    },
                  })
                }
              />
            </div>
          </div>

          {/* Custom HTTP Headers */}
          <div className="field">
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <label>Custom HTTP Headers</label>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setHeadersRows([...headersRows, { key: "", value: "" }])}
              >
                <Plus size={12} /> Add Header
              </button>
            </div>
            {headersRows.map((row, idx) => (
              <div key={idx} style={{ display: "flex", gap: 6, marginTop: 4 }}>
                <input
                  className="input"
                  placeholder="Header name (e.g. HTTP-Referer)"
                  value={row.key}
                  onChange={(e) => {
                    const next = [...headersRows];
                    next[idx] = { ...row, key: e.target.value };
                    setHeadersRows(next);
                  }}
                />
                <input
                  className="input"
                  placeholder="Value"
                  value={row.value}
                  onChange={(e) => {
                    const next = [...headersRows];
                    next[idx] = { ...row, value: e.target.value };
                    setHeadersRows(next);
                  }}
                />
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setHeadersRows(headersRows.filter((_, i) => i !== idx))}
                >
                  ×
                </button>
              </div>
            ))}
          </div>

          {/* Custom Model JSON Parameters */}
          <div className="field">
            <label>Custom Model Parameters (JSON object merged into request body)</label>
            <textarea
              className="textarea"
              rows={2}
              style={{ fontFamily: "var(--font-mono)", fontSize: 12 }}
              value={customParamsText}
              onChange={(e) => setCustomParamsText(e.target.value)}
            />
          </div>

          {/* Action Row */}
          <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
            <button type="submit" className="btn btn-primary" disabled={saving}>
              {saving ? <Loader2 size={14} /> : <Save size={14} />}
              <span>Save Endpoint</span>
            </button>
            <button
              type="button"
              className="btn"
              disabled={!draft.id || testing !== null}
              onClick={() => handleTest("connection")}
            >
              {testing === "connection" ? <Loader2 size={14} /> : <Plug size={14} />}
              <span>Test Connection</span>
            </button>
            <button
              type="button"
              className="btn"
              disabled={!draft.id || testing !== null}
              onClick={() => handleTest("vision")}
            >
              {testing === "vision" ? <Loader2 size={14} /> : <Eye size={14} />}
              <span>Test Vision Support</span>
            </button>
          </div>

          {/* Diagnostic Test Result */}
          {testResult && (
            <div
              className={`event-item ${testResult.ok ? "kind-completed" : "kind-error"}`}
              style={{ marginTop: 4 }}
            >
              {testResult.ok ? (
                <CheckCircle2 size={16} style={{ color: "var(--success)", flexShrink: 0 }} />
              ) : (
                <XCircle size={16} style={{ color: "var(--danger)", flexShrink: 0 }} />
              )}
              <div className="event-content">
                <div className="event-head">
                  <span className="event-title">
                    {testResult.test_type === "vision" ? "Vision Probe" : "Connection Check"}{" "}
                    {testResult.ok ? "Passed" : "Failed"}
                  </span>
                  <span className="event-time">
                    {testResult.latency_ms}ms
                    {testResult.http_status ? ` • HTTP ${testResult.http_status}` : ""}
                  </span>
                </div>
                {testResult.model_reported && (
                  <div className="event-detail">Model: {testResult.model_reported}</div>
                )}
                {testResult.response_preview && (
                  <div className="event-detail">Response: {testResult.response_preview}</div>
                )}
                {testResult.error_message && (
                  <div className="event-detail" style={{ color: "var(--text-primary)" }}>
                    {testResult.error_message}
                  </div>
                )}
              </div>
            </div>
          )}
        </form>
      </div>
        </>
      )}
    </div>
  );
};
