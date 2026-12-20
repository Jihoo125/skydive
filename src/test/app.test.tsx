import { describe, expect, it, vi, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import App from "@/App";
import { ActivityPanel } from "@/components/ActivityPanel";
import { encodeWavPcm16 } from "@/voice/voiceEngine";
import type { AgentStateSnapshot, EndpointConfig } from "@/types";

const mockedInvoke = vi.mocked(invoke);

const sampleEndpoint: EndpointConfig = {
  id: "ep-1",
  provider_name: "openai-compatible",
  display_name: "Custom Vision",
  base_url: "https://api.example.com/v1",
  api_path: "/chat/completions",
  model_id: "my-vision-model",
  protocol: "chat_completions",
  auth_header_name: "Authorization",
  auth_prefix: "Bearer ",
  custom_headers: {},
  timeout_seconds: 60,
  max_retries: 2,
  temperature: 0.2,
  custom_params: {},
  capabilities: {
    supports_vision: true,
    image_max_dimension: 1536,
    image_max_bytes: 2097152,
    supports_structured_json: true,
    supports_streaming: true,
    supports_tool_calling: false,
    context_window: 128000,
    max_output_tokens: 4096,
  },
  is_default: true,
  has_api_key: true,
  created_at: new Date().toISOString(),
  updated_at: new Date().toISOString(),
};

describe("Open Skydive Frontend", () => {
  beforeEach(() => {
    mockedInvoke.mockReset();
    mockedInvoke.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "list_endpoints":
          return [sampleEndpoint];
        case "list_task_sessions":
        case "list_workflows":
        case "list_vault_entries":
          return [];
        case "get_monitors":
          return [];
        case "list_diagnostic_logs":
          return [];
        case "get_system_diagnostics":
          return {
            app_version: "0.1.0",
            os: "windows",
            arch: "x86_64",
            monitor_count: 1,
            ocr_languages: ["en-US"],
            log_file_path: null,
            endpoint_count: 1,
          };
        case "save_settings":
          return (mockedInvoke.mock.calls.at(-1)?.[1] as { settings: unknown })?.settings;
        case "start_agent_task":
          return "sess-123";
        default:
          return undefined;
      }
    });
  });

  it("renders main workspace, switches endpoints, and submits natural-language instruction", async () => {
    render(<App />);

    await waitFor(() => {
      expect(screen.getByText("Open Skydive")).toBeInTheDocument();
      expect(screen.getByDisplayValue("Custom Vision (my-vision-model)")).toBeInTheDocument();
    });

    const input = screen.getByLabelText("Desktop agent instruction");
    fireEvent.change(input, { target: { value: "Open Notepad and type hello" } });
    fireEvent.click(screen.getByRole("button", { name: /run/i }));

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("start_agent_task", {
        instruction: "Open Notepad and type hello",
        endpointId: "ep-1",
      });
    });
  });

  it("opens Settings and lets users edit and test custom AI endpoints", async () => {
    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "list_endpoints") return [sampleEndpoint];
      if (cmd === "test_endpoint_connection") {
        return {
          ok: true,
          test_type: "connection",
          endpoint_id: "ep-1",
          protocol: "chat_completions",
          http_status: 200,
          latency_ms: 42,
          model_reported: "my-vision-model",
          response_preview: "OK",
          error_message: null,
          detected_capabilities: null,
        };
      }
      if (cmd === "list_task_sessions" || cmd === "get_monitors" || cmd === "list_diagnostic_logs") {
        return [];
      }
      return undefined;
    });

    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: /^Settings$/i }));

    await waitFor(() => {
      expect(screen.getByText("Model Providers & Custom AI Endpoints")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: /test connection/i })).not.toBeDisabled();
    });

    fireEvent.click(screen.getByRole("button", { name: /test connection/i }));

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("test_endpoint_connection", {
        endpointId: "ep-1",
      });
      expect(screen.getByText(/Connection Check Passed/i)).toBeInTheDocument();
    });
  });

  it("renders approval request cards and dispatches user approve/deny decisions", () => {
    const onApprove = vi.fn();
    const stateWithApproval: AgentStateSnapshot = {
      session_id: "s1",
      status: "awaiting_approval",
      instruction: "Delete temporary file",
      endpoint_id: "ep-1",
      model_id: "my-vision-model",
      step_number: 1,
      max_steps: 25,
      reasoning_summary: "Ready to delete file",
      plan_steps: ["Press Delete"],
      current_action: "Waiting for approval",
      final_message: null,
      pending_approval: {
        id: "appr-99",
        session_id: "s1",
        action_label: "Press Shift+Delete",
        action_detail: "{}",
        risk_level: "high",
        reasons: ["Shift+Delete permanently deletes files without Recycle Bin."],
        target_x: null,
        target_y: null,
        window_title: "File Explorer",
      },
      pending_question: null,
      error_message: null,
      paused: false,
    };

    render(
      <ActivityPanel
        agentState={stateWithApproval}
        events={[]}
        streamBuffer=""
        sessions={[]}
        onApprove={onApprove}
        onReplyToQuestion={vi.fn()}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );

    expect(screen.getByText(/Confirmation Required Before Action/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^Approve Action$/i }));
    expect(onApprove).toHaveBeenCalledWith("appr-99", { decision: "approve" });
  });

  it("encodes mono Float32 PCM chunks into a valid RIFF/WAVE header", () => {
    const samples = new Float32Array([0, 0.5, -0.5, 1.0]);
    const wav = encodeWavPcm16([samples], 16000);
    expect(wav.length).toBe(44 + 4 * 2);
    expect(String.fromCharCode(...wav.slice(0, 4))).toBe("RIFF");
    expect(String.fromCharCode(...wav.slice(8, 12))).toBe("WAVE");
  });

  it("auto-masks and blurs sensitive clarification replies and sends isSensitive=true", () => {
    const onReply = vi.fn();
    const stateWithSensitiveQ: AgentStateSnapshot = {
      session_id: "s2",
      status: "awaiting_user_input",
      instruction: "Install neofetch",
      endpoint_id: "ep-1",
      model_id: "my-vision-model",
      step_number: 2,
      max_steps: 25,
      reasoning_summary: "Need sudo password",
      plan_steps: ["Enter sudo password"],
      current_action: null,
      final_message: null,
      pending_approval: null,
      pending_question: {
        id: "q-1",
        session_id: "s2",
        question: "What is the sudo password for Ubuntu?",
        options: [],
        is_sensitive: true,
      },
      error_message: null,
      paused: false,
    };

    render(
      <ActivityPanel
        agentState={stateWithSensitiveQ}
        events={[]}
        streamBuffer=""
        sessions={[]}
        onApprove={vi.fn()}
        onReplyToQuestion={onReply}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );

    const input = screen.getByLabelText("Clarification reply") as HTMLInputElement;
    expect(input.type).toBe("password");
    expect(input.className).toContain("sensitive-input-blurred");
    expect(screen.getByText(/Sensitive reply/i)).toBeInTheDocument();

    fireEvent.change(input, { target: { value: "my-secret-pass" } });
    fireEvent.click(screen.getByRole("button", { name: /^Reply$/i }));
    expect(onReply).toHaveBeenCalledWith("my-secret-pass", true);
  });

  it("toggles Privacy Blur Mode from the header bar", async () => {
    render(<App />);
    const blurBtn = await screen.findByRole("button", { name: /toggle privacy blur/i });
    fireEvent.click(blurBtn);

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "save_settings",
        expect.objectContaining({
          settings: expect.objectContaining({
            privacy: expect.objectContaining({ privacy_blur_mode: true }),
          }),
        })
      );
    });
  });

  it("renders 1-click Encrypted Vault Fill chips for sensitive prompts and toggles Mini Command Bar", async () => {
    const onVault = vi.fn();
    const stateWithVault: AgentStateSnapshot = {
      session_id: "s3",
      status: "awaiting_user_input",
      instruction: "Install package",
      endpoint_id: "ep-1",
      model_id: "my-vision-model",
      step_number: 1,
      max_steps: 25,
      reasoning_summary: "Need sudo",
      plan_steps: [],
      current_action: null,
      final_message: null,
      pending_approval: null,
      pending_question: {
        id: "q-vault",
        session_id: "s3",
        question: "What is the sudo password for Ubuntu?",
        options: [],
        is_sensitive: true,
        suggested_vault_entries: [
          {
            id: "v-1",
            label: "Ubuntu WSL sudo",
            username: "iris8",
            match_hints: ["sudo", "ubuntu"],
            notes: "",
            has_secret: true,
            created_at: new Date().toISOString(),
            updated_at: new Date().toISOString(),
          },
        ],
      },
      error_message: null,
      paused: false,
    };

    render(
      <ActivityPanel
        agentState={stateWithVault}
        events={[]}
        streamBuffer=""
        sessions={[]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onReplyWithVault={onVault}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );

    const vaultBtn = screen.getByRole("button", { name: /Fill from Vault: Ubuntu WSL sudo/i });
    fireEvent.click(vaultBtn);
    expect(onVault).toHaveBeenCalledWith("v-1");
  });

  it("switches to Mini Command Bar mode via header toggle", async () => {
    render(<App />);
    const miniBtn = await screen.findByRole("button", { name: /mini command bar/i });
    fireEvent.click(miniBtn);
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("set_mini_mode", { enabled: true });
    });
  });
});
