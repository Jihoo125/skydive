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
    fireEvent.click(screen.getByRole("button", { name: /^Run$/i }));

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("start_agent_task", {
        instruction: "Open Notepad and type hello",
        endpointId: "ep-1",
        continueContext: false,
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

  it("switches to Mini Command Bar mode via header toggle and Ctrl+M shortcut", async () => {
    render(<App />);
    const miniBtn = await screen.findByRole("button", { name: /mini command bar/i });
    fireEvent.click(miniBtn);
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("set_mini_mode", {
        enabled: true,
        expandedHeight: undefined,
      });
    });

    // Pressing Ctrl+M toggles back out of mini mode
    fireEvent.keyDown(window, { key: "m", ctrlKey: true });
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("set_mini_mode", {
        enabled: false,
        expandedHeight: undefined,
      });
    });
  });

  it("lets users select a UI element in DesktopVisualizer and insert its reference into the prompt", async () => {
    const { DesktopVisualizer } = await import("@/components/DesktopVisualizer");
    const onInsert = vi.fn();
    render(
      <DesktopVisualizer
        observation={{
          captured_at: new Date().toISOString(),
          monitors: [
            {
              id: "monitor-1",
              name: "Display 1 (Primary)",
              x: 0,
              y: 0,
              width: 1920,
              height: 1080,
              work_x: 0,
              work_y: 0,
              work_width: 1920,
              work_height: 1040,
              scale_factor: 1,
              is_primary: true,
            },
          ],
          active_window: null,
          visible_windows: [],
          screenshot: null,
          ui_elements: [
            {
              id: "e7",
              name: "Search Box",
              control_type: "Edit",
              automation_id: "search",
              class_name: "Edit",
              value: null,
              is_enabled: true,
              is_offscreen: false,
              is_keyboard_focusable: true,
              x: 100,
              y: 50,
              width: 300,
              height: 40,
              center_x: 250,
              center_y: 70,
            },
          ],
          ocr: null,
          sensitive_regions: [],
          blocked_window_detected: null,
          changed_since_previous: true,
        }}
        overlayState={null}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: true,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        capturing={false}
        onCaptureNow={vi.fn()}
        onInsertElementIntoPrompt={onInsert}
        onToggleOverlaySetting={vi.fn()}
        onToggleHighlightSetting={vi.fn()}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: /e7 Edit: Search Box/i }));
    fireEvent.click(screen.getByRole("button", { name: /Reference in Prompt/i }));
    expect(onInsert).toHaveBeenCalledWith('element e7 (Edit "Search Box" at 250,70)');
  });

  it("toggles Dry-Run simulation mode and supports live mid-run Guide nudge", async () => {
    render(<App />);
    const dryBtn = await screen.findByRole("button", {
      name: /toggle dry-run simulation mode/i,
    });
    fireEvent.click(dryBtn);
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "save_settings",
        expect.objectContaining({
          settings: expect.objectContaining({
            agent: expect.objectContaining({ dry_run_mode: true }),
          }),
        })
      );
    });

    // Also verify CommandBar shows Guide button while running
    const { CommandBar } = await import("@/components/CommandBar");
    const onGuide = vi.fn();
    render(
      <CommandBar
        instruction="Click the second tab"
        onInstructionChange={vi.fn()}
        onSubmit={vi.fn()}
        onInjectGuidance={onGuide}
        onStop={vi.fn()}
        onPause={vi.fn()}
        onResume={vi.fn()}
        agentState={{
          session_id: "run-1",
          status: "observing",
          instruction: "Open Chrome",
          endpoint_id: "ep-1",
          model_id: "m",
          step_number: 2,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: "Observing",
          final_message: null,
          pending_approval: null,
          pending_question: null,
          error_message: null,
          paused: false,
        }}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
            dry_run_mode: true,
          },
        }}
        hasEndpoint={true}
        workflows={[]}
        onRunWorkflow={vi.fn()}
        onOpenWorkflows={vi.fn()}
        voiceState="idle"
        voiceLevel={0}
        interimTranscript=""
        onVoiceStart={vi.fn()}
        onVoiceStop={vi.fn()}
        onVoiceInterrupt={vi.fn()}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: /^Guide$/i }));
    expect(onGuide).toHaveBeenCalledTimes(1);
  });

  it("renders Step Once when paused and supports History search, re-run, and delete", async () => {
    const { CommandBar } = await import("@/components/CommandBar");
    const onStepOnce = vi.fn();
    const onToggleStep = vi.fn();

    render(
      <CommandBar
        instruction=""
        onInstructionChange={vi.fn()}
        onSubmit={vi.fn()}
        onStop={vi.fn()}
        onPause={vi.fn()}
        onResume={vi.fn()}
        onStepOnce={onStepOnce}
        onToggleStepByStep={onToggleStep}
        agentState={{
          session_id: "s-step",
          status: "paused",
          instruction: "Snap Chrome left",
          endpoint_id: "ep-1",
          model_id: "m",
          step_number: 1,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: "Paused after step",
          final_message: null,
          pending_approval: null,
          pending_question: null,
          error_message: null,
          paused: true,
        }}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
            dry_run_mode: false,
            step_by_step_mode: true,
            corner_failsafe_enabled: true,
            custom_instructions: "",
          },
        }}
        hasEndpoint={true}
        workflows={[]}
        onRunWorkflow={vi.fn()}
        onOpenWorkflows={vi.fn()}
        voiceState="idle"
        voiceLevel={0}
        interimTranscript=""
        onVoiceStart={vi.fn()}
        onVoiceStop={vi.fn()}
        onVoiceInterrupt={vi.fn()}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: /Step Once/i }));
    expect(onStepOnce).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: /Toggle step-by-step mode/i }));
    expect(onToggleStep).toHaveBeenCalledWith(false);

    const onRerun = vi.fn();
    const onDelete = vi.fn();
    render(
      <ActivityPanel
        agentState={{
          session_id: null,
          status: "idle",
          instruction: null,
          endpoint_id: null,
          model_id: null,
          step_number: 0,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: null,
          final_message: null,
          pending_approval: null,
          pending_question: null,
          error_message: null,
          paused: false,
        }}
        events={[]}
        streamBuffer=""
        sessions={[
          {
            id: "hist-1",
            instruction: "Organize Downloads folder",
            endpoint_id: "ep-1",
            model_id: "gpt-4o",
            status: "completed",
            summary: "Sorted 12 files",
            step_count: 3,
            created_at: new Date().toISOString(),
            updated_at: new Date().toISOString(),
          },
          {
            id: "hist-2",
            instruction: "Open VS Code",
            endpoint_id: "ep-1",
            model_id: "claude-3-7",
            status: "error",
            summary: "Blocked",
            step_count: 1,
            created_at: new Date().toISOString(),
            updated_at: new Date().toISOString(),
          },
        ]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onRerunInstruction={onRerun}
        onDeleteSession={onDelete}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: /History \(2\)/i }));
    fireEvent.change(screen.getByLabelText("Search task history"), {
      target: { value: "Downloads" },
    });
    expect(screen.getByText("Organize Downloads folder")).toBeInTheDocument();
    expect(screen.queryByText("Open VS Code")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Re-run/i }));
    expect(onRerun).toHaveBeenCalledWith("Organize Downloads folder");
    fireEvent.click(screen.getByRole("button", { name: /Delete session/i }));
    expect(onDelete).toHaveBeenCalledWith("hist-1");
  });

  it("fills parameterized workflow templates and recalls prompt history with ArrowUp", async () => {
    const { extractTemplateVars, fillTemplateVars } = await import("@/utils/templates");
    const { WorkflowsModal } = await import("@/components/WorkflowsModal");
    const { CommandBar } = await import("@/components/CommandBar");

    const vars = extractTemplateVars("Open {{browser=Chrome}} and search {{topic}} in {{browser}}");
    expect(vars).toEqual([
      { name: "browser", defaultValue: "Chrome" },
      { name: "topic", defaultValue: "" },
    ]);
    expect(
      fillTemplateVars("Open {{browser=Chrome}} and search {{topic}}", { topic: "Tauri 2" })
    ).toBe("Open Chrome and search Tauri 2");

    const onRunCustom = vi.fn();
    render(
      <WorkflowsModal
        open={true}
        workflows={[
          {
            id: "wf-tpl",
            name: "Browser Research",
            description: "Parameterized web search",
            instruction: "Open {{browser=Chrome}} and search for {{topic}}",
            category: "Browser",
            endpoint_id: "ep-1",
            pinned: true,
            run_count: 0,
            created_at: new Date().toISOString(),
            updated_at: new Date().toISOString(),
          },
        ]}
        hasEndpoint={true}
        onClose={vi.fn()}
        onRefresh={vi.fn(async () => {})}
        onRunWorkflow={vi.fn()}
        onRunCustomInstruction={onRunCustom}
        onNotify={vi.fn()}
      />
    );

    expect(screen.getByText("Template")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^Run$/i }));
    const topicInput = screen.getByPlaceholderText("Enter topic…");
    fireEvent.change(topicInput, { target: { value: "Rust async patterns" } });
    fireEvent.click(screen.getByRole("button", { name: /Run With Parameters/i }));
    expect(onRunCustom).toHaveBeenCalledWith(
      "Open Chrome and search for Rust async patterns",
      "ep-1"
    );

    const onChange = vi.fn();
    render(
      <CommandBar
        instruction=""
        onInstructionChange={onChange}
        onSubmit={vi.fn()}
        onStop={vi.fn()}
        onPause={vi.fn()}
        onResume={vi.fn()}
        agentState={{
          session_id: null,
          status: "idle",
          instruction: null,
          endpoint_id: null,
          model_id: null,
          step_number: 0,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: null,
          final_message: null,
          pending_approval: null,
          pending_question: null,
          error_message: null,
          paused: false,
        }}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
            allowed_window_patterns: [],
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
            dry_run_mode: false,
            step_by_step_mode: false,
            corner_failsafe_enabled: true,
            custom_instructions: "",
            fallback_endpoint_id: null,
          },
        }}
        hasEndpoint={true}
        workflows={[]}
        recentInstructions={["Check git status", "Open Calculator"]}
        onRunWorkflow={vi.fn()}
        onOpenWorkflows={vi.fn()}
        voiceState="idle"
        voiceLevel={0}
        interimTranscript=""
        onVoiceStart={vi.fn()}
        onVoiceStop={vi.fn()}
        onVoiceInterrupt={vi.fn()}
      />
    );

    const textarea = screen.getByLabelText("Desktop agent instruction");
    fireEvent.keyDown(textarea, { key: "ArrowUp" });
    expect(onChange).toHaveBeenCalledWith("Check git status");
  });

  it("opens Command Palette via Ctrl+P, handles /help slash command, renders Task Queue & MemoryManager", async () => {
    const { CommandBar } = await import("@/components/CommandBar");
    const { MemoryManager } = await import("@/components/MemoryManager");

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Open Skydive")).toBeInTheDocument();
    });

    // Open Command Palette via Ctrl+P and toggle Dry-Run Mode
    fireEvent.keyDown(window, { key: "p", ctrlKey: true });
    const paletteSearch = await screen.findByLabelText("Search commands");
    fireEvent.change(paletteSearch, { target: { value: "Dry-Run" } });
    fireEvent.keyDown(paletteSearch, { key: "Enter" });
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "save_settings",
        expect.objectContaining({
          settings: expect.objectContaining({
            agent: expect.objectContaining({ dry_run_mode: true }),
          }),
        })
      );
    });

    // Test inline /help slash command does not launch start_agent_task
    const cmdInput = screen.getByLabelText("Desktop agent instruction");
    fireEvent.change(cmdInput, { target: { value: "/help" } });
    fireEvent.keyDown(cmdInput, { key: "Enter" });
    await waitFor(() => {
      expect(screen.getByText(/Slash commands: \/dry/i)).toBeInTheDocument();
    });
    expect(mockedInvoke).not.toHaveBeenCalledWith("start_agent_task", expect.anything());

    // Test Sequential Task Queue strip rendering & removal
    const onRemoveQueue = vi.fn();
    render(
      <CommandBar
        instruction=""
        onInstructionChange={vi.fn()}
        onSubmit={vi.fn()}
        onStop={vi.fn()}
        onPause={vi.fn()}
        onResume={vi.fn()}
        onRemoveQueuedTask={onRemoveQueue}
        agentState={{
          session_id: "s-run",
          status: "executing",
          instruction: "Task 1",
          endpoint_id: "ep-1",
          model_id: "m",
          step_number: 1,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: "Executing",
          final_message: null,
          pending_approval: null,
          pending_question: null,
          error_message: null,
          paused: false,
          queued_tasks: [
            {
              id: "q-99",
              instruction: "Open VS Code and run tests",
              endpoint_id: "ep-1",
              continue_context: true,
              enqueued_at: new Date().toISOString(),
            },
          ],
        }}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
            allow_filesystem_read: false,
            allowed_fs_roots: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
            allowed_window_patterns: [],
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
            annotate_screenshots_with_som: true,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
            dry_run_mode: false,
            step_by_step_mode: false,
            corner_failsafe_enabled: true,
            custom_instructions: "",
            fallback_endpoint_id: null,
          },
        }}
        hasEndpoint={true}
        workflows={[]}
        onRunWorkflow={vi.fn()}
        onOpenWorkflows={vi.fn()}
        voiceState="idle"
        voiceLevel={0}
        interimTranscript=""
        onVoiceStart={vi.fn()}
        onVoiceStop={vi.fn()}
        onVoiceInterrupt={vi.fn()}
      />
    );
    expect(screen.getByText(/Queue \(1\)/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Remove queued task 1/i }));
    expect(onRemoveQueue).toHaveBeenCalledWith("q-99");

    // Test Local Agent Memory Manager CRUD
    render(<MemoryManager onNotify={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: /Add Memory/i }));
    fireEvent.change(screen.getByLabelText("Memory fact content"), {
      target: { value: "Default editor is VS Code" },
    });
    fireEvent.click(screen.getByRole("button", { name: /Save Memory/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "upsert_memory",
        expect.objectContaining({
          memory: expect.objectContaining({ content: "Default editor is VS Code" }),
        })
      );
    });
  });

  it("inspects approval JSON payload, filters live timeline, retries error tasks, and opens DesktopVisualizer lightbox", async () => {
    const { DesktopVisualizer } = await import("@/components/DesktopVisualizer");
    const onRetry = vi.fn();
    const onCopyOcr = vi.fn();

    render(
      <ActivityPanel
        agentState={{
          session_id: "s-err",
          status: "error",
          instruction: "Open Docs",
          endpoint_id: "ep-1",
          model_id: "m",
          step_number: 1,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: null,
          final_message: null,
          pending_approval: {
            id: "a-inspect",
            session_id: "s-err",
            action_label: "Open URL https://docs.python.org",
            action_detail: JSON.stringify({ type: "open_url", url: "https://docs.python.org" }),
            risk_level: "medium",
            reasons: ["Opening URL requires confirmation"],
            target_x: null,
            target_y: null,
            window_title: "Desktop",
          },
          pending_question: null,
          error_message: "Network timeout",
          paused: false,
        }}
        events={[
          {
            id: "ev-act",
            session_id: "s-err",
            kind: "action",
            title: "Click Search",
            detail: "Clicked e1",
            risk_level: "low",
            timestamp: new Date().toISOString(),
          },
          {
            id: "ev-warn",
            session_id: "s-err",
            kind: "warning",
            title: "Slow response",
            detail: "Retrying request",
            risk_level: "medium",
            timestamp: new Date().toISOString(),
          },
        ]}
        streamBuffer=""
        sessions={[]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onRetryTask={onRetry}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );

    // Inspect Approval Payload JSON
    fireEvent.click(screen.getByRole("button", { name: /Inspect Action Payload/i }));
    expect(screen.getByLabelText("Approval action payload")).toHaveTextContent(
      "https://docs.python.org"
    );

    // Filter live timeline to Warnings & Errors only
    fireEvent.click(screen.getByRole("button", { name: /Warnings & Errors/i }));
    expect(screen.getByText("Slow response")).toBeInTheDocument();
    expect(screen.queryByText("Click Search")).not.toBeInTheDocument();

    // 1-click Retry Task on Error card
    fireEvent.click(screen.getByRole("button", { name: /Retry Task/i }));
    expect(onRetry).toHaveBeenCalledWith("Open Docs");

    // DesktopVisualizer Fullscreen Lightbox & OCR copy
    render(
      <DesktopVisualizer
        observation={{
          captured_at: new Date().toISOString(),
          monitors: [],
          active_window: null,
          visible_windows: [],
          screenshot: {
            monitor_id: "m1",
            origin_x: 0,
            origin_y: 0,
            physical_width: 1920,
            physical_height: 1080,
            encoded_width: 960,
            encoded_height: 540,
            mime_type: "image/png",
            base64_data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
            byte_size: 68,
            perceptual_hash: "0000",
            captured_at: new Date().toISOString(),
          },
          ui_elements: [],
          ocr: {
            available: true,
            language: "en-US",
            full_text: "Hello OCR World",
            lines: [{ text: "Hello OCR World", x: 10, y: 10, width: 100, height: 20 }],
            note: null,
          },
          som_annotated_count: 5,
          blocked_window_detected: null,
          changed_since_previous: true,
        }}
        overlayState={null}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        capturing={false}
        onCaptureNow={vi.fn()}
        onCopyOcrText={onCopyOcr}
        onToggleOverlaySetting={vi.fn()}
        onToggleHighlightSetting={vi.fn()}
      />
    );

    expect(screen.getByText(/SoM: 5 tags/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Expand preview/i }));
    expect(screen.getByRole("dialog", { name: /Expanded Desktop Preview/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Close expanded preview/i }));

    fireEvent.click(screen.getByRole("button", { name: /OCR \(1\)/i }));
    fireEvent.click(screen.getByRole("button", { name: /Copy OCR Text/i }));
    expect(onCopyOcr).toHaveBeenCalledWith("Hello OCR World");
  });

  it("supports Trust Window (Session) approval, Step Filmstrip scrubber, and /memory slash command", async () => {
    const { DesktopVisualizer } = await import("@/components/DesktopVisualizer");
    const onApprove = vi.fn();

    render(
      <ActivityPanel
        agentState={{
          session_id: "s-trust",
          status: "awaiting_approval",
          instruction: "Type in Terminal",
          endpoint_id: "ep-1",
          model_id: "m",
          step_number: 1,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: null,
          final_message: null,
          pending_approval: {
            id: "a-trust-1",
            session_id: "s-trust",
            action_label: "Type echo hello",
            action_detail: "{}",
            risk_level: "medium",
            reasons: ["Sensitive window"],
            target_x: null,
            target_y: null,
            window_title: "Windows Terminal",
            can_trust_window_for_session: true,
          },
          pending_question: null,
          error_message: null,
          paused: false,
        }}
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

    fireEvent.click(screen.getByRole("button", { name: /Trust Window \(Session\)/i }));
    expect(onApprove).toHaveBeenCalledWith("a-trust-1", { decision: "approve_for_session" });

    const mkObs = (title: string) => ({
      captured_at: new Date().toISOString(),
      monitors: [],
      active_window: {
        hwnd: 1,
        title,
        class_name: "C",
        process_id: 1,
        process_name: "app.exe",
        x: 0,
        y: 0,
        width: 800,
        height: 600,
        is_foreground: true,
        is_minimized: false,
      },
      visible_windows: [],
      screenshot: null,
      ui_elements: [],
      ocr: null,
      blocked_window_detected: null,
      changed_since_previous: true,
    });

    const obs1 = mkObs("Step One Window");
    const obs2 = mkObs("Step Two Live Window");
    render(
      <DesktopVisualizer
        observation={obs2}
        observationHistory={[obs1, obs2]}
        overlayState={null}
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
            play_attention_chimes: true,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        capturing={false}
        onCaptureNow={vi.fn()}
        onToggleOverlaySetting={vi.fn()}
        onToggleHighlightSetting={vi.fn()}
      />
    );

    expect(screen.getByText(/Window: Step Two Live Window/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^#1$/i }));
    expect(screen.getByText(/Window: Step One Window/i)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^Live$/i }));
    expect(screen.getByText(/Window: Step Two Live Window/i)).toBeInTheDocument();

    // Test /memory slash command saves local fact directly via upsert_memory
    render(<App />);
    const cmdInput = await screen.findByLabelText("Desktop agent instruction");
    fireEvent.change(cmdInput, { target: { value: "/memory My repos live in D:\\Code" } });
    fireEvent.keyDown(cmdInput, { key: "Enter" });
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "upsert_memory",
        expect.objectContaining({
          memory: expect.objectContaining({ content: "My repos live in D:\\Code" }),
        })
      );
    });
  });

  it("renders CLI PATH toggle and Desktop Backend Readiness in Settings Diagnostics", async () => {
    const { SettingsModal } = await import("@/components/SettingsModal");
    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "get_system_diagnostics") {
        return {
          app_version: "0.3.4",
          os: "linux",
          arch: "x86_64",
          monitor_count: 2,
          ocr_languages: ["eng"],
          log_file_path: "/tmp/skydive.log",
          endpoint_count: 1,
          cli_path: {
            cli_dir: "/opt/open-skydive",
            cli_binary: "/opt/open-skydive/skydive",
            cli_binary_exists: true,
            on_path: false,
          },
          platform_tools: [
            { name: "grim", role: "Screen Capture", available: true, install_hint: null },
            {
              name: "xdotool",
              role: "Desktop Input",
              available: false,
              install_hint: "sudo apt install xdotool",
            },
          ],
        };
      }
      if (cmd === "install_cli_path") {
        return {
          cli_dir: "/opt/open-skydive",
          cli_binary: "/opt/open-skydive/skydive",
          cli_binary_exists: true,
          on_path: true,
        };
      }
      if (cmd === "get_monitors" || cmd === "list_diagnostic_logs") return [];
      return undefined;
    });

    const onNotify = vi.fn();
    render(
      <SettingsModal
        open={true}
        initialTab="diagnostics"
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
            play_attention_chimes: true,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        endpoints={[sampleEndpoint]}
        onClose={vi.fn()}
        onSaveSettings={vi.fn()}
        onRefreshEndpoints={vi.fn()}
        onNotify={onNotify}
        onTestSpeak={vi.fn()}
      />
    );

    expect(await screen.findByText(/Desktop Backend Readiness \(linux\)/i)).toBeInTheDocument();
    expect(screen.getByText("sudo apt install xdotool")).toBeInTheDocument();
    expect(screen.getByText("Not on PATH")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Add skydive to PATH/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("install_cli_path");
      expect(screen.getByText("On PATH")).toBeInTheDocument();
    });
  });

  it("rolls random prompts with Surprise Me button and supports /confetti, /party, /roll, and /stats", async () => {
    const { computePilotRank, pickRandomPrompt, rollDiceNotation, SURPRISE_PROMPTS } = await import(
      "@/utils/fun"
    );

    const first = pickRandomPrompt();
    expect(SURPRISE_PROMPTS).toContain(first);
    expect(pickRandomPrompt(first)).not.toBe(first);
    expect(computePilotRank(0).rank).toBe("Trainee Parachutist");
    expect(computePilotRank(30).rank).toBe("Wing-Suit Ace");
    const rolled = rollDiceNotation("3d6");
    expect(rolled).not.toBeNull();
    expect(rolled!.rolls).toHaveLength(3);
    expect(rolled!.total).toBeGreaterThanOrEqual(3);
    expect(rolled!.total).toBeLessThanOrEqual(18);

    render(<App />);
    const diceBtn = await screen.findByRole("button", {
      name: /Surprise me with a random prompt/i,
    });
    fireEvent.click(diceBtn);

    const input = screen.getByLabelText("Desktop agent instruction") as HTMLTextAreaElement;
    expect(SURPRISE_PROMPTS).toContain(input.value);

    // Trigger /confetti and verify confetti layer mounts
    fireEvent.change(input, { target: { value: "/confetti" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByTestId("confetti-layer")).toBeInTheDocument();

    // Trigger /party and verify command card activates party-mode class
    fireEvent.change(input, { target: { value: "/party" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => {
      const cmdCard = screen.getByLabelText("Floating Command Interface");
      expect(cmdCard.className).toContain("party-mode");
    });

    // Trigger /roll 2d20
    fireEvent.change(input, { target: { value: "/roll 2d20" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText(/Rolled 2d20 ->/i)).toBeInTheDocument();
  });

  it("applies Safety Profile presets in Settings and filters live timeline events in ActivityPanel", async () => {
    const { SettingsModal } = await import("@/components/SettingsModal");
    const onSave = vi.fn().mockResolvedValue(undefined);
    const onNotify = vi.fn();

    render(
      <SettingsModal
        open={true}
        initialTab="permissions"
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
            allow_filesystem_read: false,
            allowed_fs_roots: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            allow_filesystem_write: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
            play_attention_chimes: true,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            max_tokens_per_task: null,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        endpoints={[sampleEndpoint]}
        onClose={vi.fn()}
        onSaveSettings={onSave}
        onRefreshEndpoints={vi.fn()}
        onNotify={onNotify}
        onTestSpeak={vi.fn()}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: /Power User/i }));
    await waitFor(() => {
      expect(onSave).toHaveBeenCalledWith(
        expect.objectContaining({
          observation: expect.objectContaining({ allow_filesystem_read: true }),
          execution: expect.objectContaining({
            allow_app_launch: true,
            allow_filesystem_write: true,
            allow_shell_commands: false,
          }),
        })
      );
    });

    // Verify ActivityPanel live timeline search filters events
    const idleState: AgentStateSnapshot = {
      session_id: "s-1",
      status: "completed",
      instruction: "Test",
      endpoint_id: "ep-1",
      model_id: "m",
      step_number: 2,
      max_steps: 25,
      reasoning_summary: "",
      plan_steps: [],
      current_action: null,
      final_message: null,
      pending_approval: null,
      pending_question: null,
      error_message: null,
      paused: false,
    };
    const now = new Date().toISOString();
    render(
      <ActivityPanel
        agentState={idleState}
        events={[
          { id: "e1", session_id: "s-1", kind: "action", title: "Clicked Search", detail: "Found query box", risk_level: null, timestamp: now },
          { id: "e2", session_id: "s-1", kind: "reasoning", title: "Step 2 plan", detail: "Inspecting Notepad window", risk_level: null, timestamp: now },
        ]}
        streamBuffer=""
        sessions={[]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );
    const searchInput = screen.getByLabelText("Filter live events");
    fireEvent.change(searchInput, { target: { value: "Notepad" } });
    expect(screen.getByText("Step 2 plan")).toBeInTheDocument();
    expect(screen.queryByText("Clicked Search")).not.toBeInTheDocument();
  });

  it("switches Safety Profiles from Ctrl+P Command Palette and renders live token budget meter warnings", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Open Skydive")).toBeInTheDocument();
    });

    fireEvent.keyDown(window, { key: "p", ctrlKey: true });
    const strictBtn = await screen.findByText("Safety Profile: Strict");
    fireEvent.click(strictBtn);

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "save_settings",
        expect.objectContaining({
          settings: expect.objectContaining({
            execution: expect.objectContaining({
              require_confirmation_for_all_actions: true,
              allow_shell_commands: false,
            }),
          }),
        })
      );
    });

    const { CommandBar } = await import("@/components/CommandBar");
    const baseState: AgentStateSnapshot = {
      session_id: "s-budget",
      status: "thinking",
      instruction: "Test budget",
      endpoint_id: "ep-1",
      model_id: "gpt-4o",
      step_number: 3,
      max_steps: 25,
      reasoning_summary: "",
      plan_steps: [],
      current_action: "Planning",
      final_message: null,
      pending_approval: null,
      pending_question: null,
      error_message: null,
      paused: false,
      metrics: {
        prompt_tokens: 6000,
        completion_tokens: 2500,
        total_tokens: 8500,
        model_calls: 3,
        actions_executed: 2,
        uia_actions: 2,
        coordinate_actions: 0,
        approvals_requested: 0,
        sensitive_regions_blurred: 0,
        elapsed_ms: 4200,
      },
    };
    const baseSettings = {
      observation: {
        allow_screen_capture: true,
        allow_uia_inspection: true,
        allow_ocr: true,
        redact_password_fields: true,
        blur_sensitive_regions_in_capture: true,
        blur_sensitive_in_overlay: true,
        mask_sensitive_replies: true,
        blocked_window_patterns: [],
      },
      execution: {
        allow_mouse_control: true,
        allow_keyboard_input: true,
        allow_app_switching: true,
        allow_app_launch: false,
        allow_shell_commands: false,
        require_confirmation_for_consequential: true,
        require_confirmation_for_all_actions: false,
        require_confirmation_for_sensitive_windows: true,
        require_confirmation_for_form_submit: true,
        require_confirmation_for_file_deletion: true,
      },
      capture: {
        target_monitor_id: null,
        capture_all_monitors: false,
        max_image_dimension: 1280,
        jpeg_quality: 78,
        image_format: "jpeg" as const,
        min_capture_interval_ms: 400,
        max_uia_elements: 220,
        uia_max_depth: 10,
        ocr_language: null,
      },
      shortcuts: {
        global_stop_shortcut: "Ctrl+Shift+X",
        push_to_talk_shortcut: "Ctrl+Shift+Space",
        toggle_window_shortcut: "Ctrl+Shift+K",
      },
      voice: {
        enabled: false,
        stt_provider: "browser_speech" as const,
        stt_base_url: "",
        stt_api_path: "/audio/transcriptions",
        stt_model: "",
        stt_language: "en-US",
        tts_enabled: false,
        tts_provider: "windows_speech" as const,
        tts_base_url: "",
        tts_api_path: "/audio/speech",
        tts_model: "",
        tts_voice: "",
        tts_rate: 1,
        microphone_device_id: null,
        input_mode: "push_to_talk" as const,
        vad_threshold: 0.04,
        vad_silence_ms: 1200,
        has_voice_api_key: false,
      },
      appearance: {
        theme: "dark" as const,
        compact_mode: false,
        show_desktop_overlay: true,
        highlight_ui_elements: true,
        show_cursor_annotations: true,
        reduce_motion: false,
      },
      privacy: {
        save_task_history: true,
        store_screenshots_in_history: false,
        privacy_blur_mode: false,
        log_level: "info",
        max_history_sessions: 100,
      },
      agent: {
        max_steps_per_task: 25,
        max_tokens_per_task: 10000,
        action_settle_delay_ms: 650,
        smooth_cursor_movement: true,
        prefer_uia_over_coordinates: true,
        stream_responses: true,
        auto_hide_window_during_capture: false,
      },
    };

    render(
      <CommandBar
        instruction=""
        onInstructionChange={vi.fn()}
        onSubmit={vi.fn()}
        onStop={vi.fn()}
        onPause={vi.fn()}
        onResume={vi.fn()}
        agentState={baseState}
        settings={baseSettings}
        hasEndpoint={true}
        workflows={[]}
        onRunWorkflow={vi.fn()}
        onOpenWorkflows={vi.fn()}
        voiceState="idle"
        voiceLevel={0}
        interimTranscript=""
        onVoiceStart={vi.fn()}
        onVoiceStop={vi.fn()}
        onVoiceInterrupt={vi.fn()}
      />
    );

    const badge = screen.getByTestId("token-budget-badge");
    expect(badge.textContent).toContain("8,500 / 10,000 tok (85%)");
    expect(badge.className).toContain("badge-warning");
  });

  it("filters local agent memories by search/category and exports JSON in MemoryManager", async () => {
    const now = new Date().toISOString();
    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "list_memories") {
        return [
          {
            id: "m-1",
            category: "Paths",
            content: "Projects live in A:\\skydv",
            enabled: true,
            pinned: true,
            created_at: now,
            updated_at: now,
          },
          {
            id: "m-2",
            category: "Preferences",
            content: "Prefer concise bullet summaries",
            enabled: true,
            pinned: false,
            created_at: now,
            updated_at: now,
          },
        ];
      }
      return undefined;
    });

    const createUrlSpy = vi.fn(() => "blob:mock-mem");
    const revokeUrlSpy = vi.fn();
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => {});
    Object.defineProperty(URL, "createObjectURL", { value: createUrlSpy, configurable: true });
    Object.defineProperty(URL, "revokeObjectURL", { value: revokeUrlSpy, configurable: true });

    const { MemoryManager } = await import("@/components/MemoryManager");
    const onNotify = vi.fn();
    render(<MemoryManager onNotify={onNotify} />);

    expect(await screen.findByText("Projects live in A:\\skydv")).toBeInTheDocument();
    expect(screen.getByText("Prefer concise bullet summaries")).toBeInTheDocument();

    // Filter by category
    fireEvent.change(screen.getByLabelText("Filter memories by category"), {
      target: { value: "Paths" },
    });
    expect(screen.getByText("Projects live in A:\\skydv")).toBeInTheDocument();
    expect(screen.queryByText("Prefer concise bullet summaries")).not.toBeInTheDocument();

    // Reset category and filter by search query
    fireEvent.change(screen.getByLabelText("Filter memories by category"), {
      target: { value: "All" },
    });
    fireEvent.change(screen.getByLabelText("Search agent memories"), {
      target: { value: "concise" },
    });
    expect(screen.getByText("Prefer concise bullet summaries")).toBeInTheDocument();
    expect(screen.queryByText("Projects live in A:\\skydv")).not.toBeInTheDocument();

    // Export JSON
    fireEvent.click(screen.getByRole("button", { name: /Export memories JSON/i }));
    expect(createUrlSpy).toHaveBeenCalledTimes(1);
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(revokeUrlSpy).toHaveBeenCalledWith("blob:mock-mem");
    expect(onNotify).toHaveBeenCalledWith(
      expect.stringContaining("Exported 2 memory item(s)"),
      "success"
    );
    clickSpy.mockRestore();
  });

  it("renders v0.5.0 live USD cost budget pill, /profile slash command, and History Pilot Analytics bar", async () => {
    render(<App />);
    const input = await screen.findByLabelText("Desktop agent instruction");
    fireEvent.change(input, { target: { value: "/profile power" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "save_settings",
        expect.objectContaining({
          settings: expect.objectContaining({
            observation: expect.objectContaining({ allow_filesystem_read: true }),
            execution: expect.objectContaining({
              allow_app_launch: true,
              allow_filesystem_write: true,
              allow_shell_commands: false,
            }),
          }),
        })
      );
    });

    const { CommandBar } = await import("@/components/CommandBar");
    const costState: AgentStateSnapshot = {
      session_id: "s-cost",
      status: "thinking",
      instruction: "Organize files",
      endpoint_id: "ep-1",
      model_id: "gpt-4o",
      step_number: 2,
      max_steps: 25,
      reasoning_summary: "",
      plan_steps: [],
      current_action: null,
      final_message: null,
      pending_approval: null,
      pending_question: null,
      error_message: null,
      paused: false,
      metrics: {
        prompt_tokens: 4000,
        completion_tokens: 1000,
        total_tokens: 5000,
        actions_executed: 1,
        uia_actions: 1,
        coordinate_actions: 0,
        approvals_requested: 0,
        sensitive_regions_blurred: 0,
        elapsed_ms: 2100,
        estimated_cost_usd: 0.42,
      },
    };
    const costSettings = {
      observation: {
        allow_screen_capture: true,
        allow_uia_inspection: true,
        allow_ocr: true,
        redact_password_fields: true,
        blur_sensitive_regions_in_capture: true,
        blur_sensitive_in_overlay: true,
        mask_sensitive_replies: true,
        blocked_window_patterns: [],
      },
      execution: {
        allow_mouse_control: true,
        allow_keyboard_input: true,
        allow_app_switching: true,
        allow_app_launch: false,
        allow_shell_commands: false,
        require_confirmation_for_consequential: true,
        require_confirmation_for_all_actions: false,
        require_confirmation_for_sensitive_windows: true,
        require_confirmation_for_form_submit: true,
        require_confirmation_for_file_deletion: true,
      },
      capture: {
        target_monitor_id: null,
        capture_all_monitors: false,
        max_image_dimension: 1280,
        jpeg_quality: 78,
        image_format: "jpeg" as const,
        min_capture_interval_ms: 400,
        max_uia_elements: 220,
        uia_max_depth: 10,
        ocr_language: null,
      },
      shortcuts: {
        global_stop_shortcut: "Ctrl+Shift+X",
        push_to_talk_shortcut: "Ctrl+Shift+Space",
        toggle_window_shortcut: "Ctrl+Shift+K",
      },
      voice: {
        enabled: false,
        stt_provider: "browser_speech" as const,
        stt_base_url: "",
        stt_api_path: "/audio/transcriptions",
        stt_model: "",
        stt_language: "en-US",
        tts_enabled: false,
        tts_provider: "windows_speech" as const,
        tts_base_url: "",
        tts_api_path: "/audio/speech",
        tts_model: "",
        tts_voice: "",
        tts_rate: 1,
        microphone_device_id: null,
        input_mode: "push_to_talk" as const,
        vad_threshold: 0.04,
        vad_silence_ms: 1200,
        has_voice_api_key: false,
      },
      appearance: {
        theme: "dark" as const,
        compact_mode: false,
        show_desktop_overlay: true,
        highlight_ui_elements: true,
        show_cursor_annotations: true,
        reduce_motion: false,
      },
      privacy: {
        save_task_history: true,
        store_screenshots_in_history: false,
        privacy_blur_mode: false,
        log_level: "info",
        max_history_sessions: 100,
      },
      agent: {
        max_steps_per_task: 25,
        max_tokens_per_task: null,
        max_cost_usd_per_task: 0.5,
        action_settle_delay_ms: 650,
        smooth_cursor_movement: true,
        prefer_uia_over_coordinates: true,
        stream_responses: true,
        auto_hide_window_during_capture: false,
      },
    };

    render(
      <CommandBar
        instruction=""
        onInstructionChange={vi.fn()}
        onSubmit={vi.fn()}
        onStop={vi.fn()}
        onPause={vi.fn()}
        onResume={vi.fn()}
        agentState={costState}
        settings={costSettings}
        hasEndpoint={true}
        workflows={[]}
        onRunWorkflow={vi.fn()}
        onOpenWorkflows={vi.fn()}
        voiceState="idle"
        voiceLevel={0}
        interimTranscript=""
        onVoiceStart={vi.fn()}
        onVoiceStop={vi.fn()}
        onVoiceInterrupt={vi.fn()}
      />
    );

    const costBadge = screen.getByTestId("cost-budget-badge");
    expect(costBadge.textContent).toContain("$0.4200 / $0.50 (84%)");
    expect(costBadge.className).toContain("badge-warning");

    // Verify History Pilot Analytics Bar in ActivityPanel
    const now = new Date().toISOString();
    render(
      <ActivityPanel
        agentState={costState}
        events={[]}
        streamBuffer=""
        sessions={[
          { id: "h1", instruction: "Task 1", endpoint_id: null, model_id: "gpt-4o", status: "completed", summary: null, step_count: 3, created_at: now, updated_at: now },
          { id: "h2", instruction: "Task 2", endpoint_id: null, model_id: "gpt-4o", status: "completed", summary: null, step_count: 4, created_at: now, updated_at: now },
          { id: "h3", instruction: "Task 3", endpoint_id: null, model_id: "gpt-4o", status: "completed", summary: null, step_count: 2, created_at: now, updated_at: now },
        ]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: /History \(3\)/i }));
    const bar = screen.getByTestId("history-analytics-bar");
    expect(bar.textContent).toContain("Tandem Jumper");
    expect(bar.textContent).toContain("100% success");
    expect(bar.textContent).toContain("9 steps");
  });

  it("fills per-1M token pricing via 1-click presets in EndpointManager", async () => {
    const { EndpointManager } = await import("@/components/EndpointManager");
    render(
      <EndpointManager
        endpoints={[sampleEndpoint]}
        onRefresh={vi.fn().mockResolvedValue(undefined)}
        onNotify={vi.fn()}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: /Claude Sonnet \(\$3\/\$15\)/i }));
    const inInput = screen.getByLabelText("Input cost per 1M tokens USD") as HTMLInputElement;
    const outInput = screen.getByLabelText("Output cost per 1M tokens USD") as HTMLInputElement;
    expect(inInput.value).toBe("3");
    expect(outInput.value).toBe("15");

    fireEvent.click(screen.getByRole("button", { name: /Local \/ Free \(\$0\/\$0\)/i }));
    expect(inInput.value).toBe("0");
    expect(outInput.value).toBe("0");
  });

  it("sets per-task USD cost caps from Command Palette and displays Est. Spend badge in ActivityPanel", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Open Skydive")).toBeInTheDocument();
    });

    fireEvent.keyDown(window, { key: "p", ctrlKey: true });
    const capBtn = await screen.findByText("Cost Budget Cap: $0.25 / task");
    fireEvent.click(capBtn);

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "save_settings",
        expect.objectContaining({
          settings: expect.objectContaining({
            agent: expect.objectContaining({ max_cost_usd_per_task: 0.25 }),
          }),
        })
      );
    });

    const spendState: AgentStateSnapshot = {
      session_id: "s-spend",
      status: "completed",
      instruction: "Check spend badge",
      endpoint_id: "ep-1",
      model_id: "gpt-4o",
      step_number: 1,
      max_steps: 25,
      reasoning_summary: "Done",
      plan_steps: [],
      current_action: null,
      final_message: "All done",
      pending_approval: null,
      pending_question: null,
      error_message: null,
      paused: false,
      metrics: {
        prompt_tokens: 10000,
        completion_tokens: 2000,
        total_tokens: 12000,
        actions_executed: 1,
        uia_actions: 1,
        coordinate_actions: 0,
        approvals_requested: 0,
        sensitive_regions_blurred: 0,
        elapsed_ms: 950,
        estimated_cost_usd: 0.1234,
      },
    };
    render(
      <ActivityPanel
        agentState={spendState}
        events={[]}
        streamBuffer=""
        sessions={[]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId={null}
        historyEvents={[]}
      />
    );
    expect(screen.getByTestId("activity-cost-badge").textContent).toContain("Est. Spend: $0.1234");
  });

  it("supports v0.6.0 1-click Workspace Backup Rollback in Settings and Step Checkpoints in History", async () => {
    const now = new Date().toISOString();
    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "list_file_backups") {
        return [
          {
            id: "bak-060",
            session_id: "s-060",
            operation: "archive_delete_file",
            original_path: "A:\\work\\draft.txt",
            backup_path: "A:\\backups\\bak-060.bak",
            byte_size: 512,
            restored: false,
            created_at: now,
          },
        ];
      }
      if (cmd === "restore_file_backup") {
        return "Restored 512 bytes -> A:\\work\\draft.txt";
      }
      if (cmd === "get_monitors" || cmd === "list_diagnostic_logs") return [];
      return undefined;
    });

    const { SettingsModal } = await import("@/components/SettingsModal");
    const onNotify = vi.fn();
    render(
      <SettingsModal
        open={true}
        initialTab="privacy"
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        endpoints={[sampleEndpoint]}
        onClose={vi.fn()}
        onSaveSettings={vi.fn().mockResolvedValue(undefined)}
        onRefreshEndpoints={vi.fn().mockResolvedValue(undefined)}
        onNotify={onNotify}
        onTestSpeak={vi.fn()}
      />
    );

    expect(await screen.findByText("A:\\work\\draft.txt")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Restore backup bak-060/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("restore_file_backup", { backupId: "bak-060" });
      expect(onNotify).toHaveBeenCalledWith(
        expect.stringContaining("Restored 512 bytes"),
        "success"
      );
    });

    // Verify Step Checkpoints render inside expanded ActivityPanel History item
    const baseState: AgentStateSnapshot = {
      session_id: null,
      status: "idle",
      instruction: null,
      endpoint_id: null,
      model_id: null,
      step_number: 0,
      max_steps: 25,
      reasoning_summary: "",
      plan_steps: [],
      current_action: null,
      final_message: null,
      pending_approval: null,
      pending_question: null,
      error_message: null,
      paused: false,
    };
    render(
      <ActivityPanel
        agentState={baseState}
        events={[]}
        streamBuffer=""
        sessions={[
          {
            id: "s-060",
            instruction: "Clean workspace safely",
            endpoint_id: null,
            model_id: "gpt-4o",
            status: "completed",
            summary: "Archived draft.txt",
            step_count: 2,
            created_at: now,
            updated_at: now,
          },
        ]}
        onApprove={vi.fn()}
        onReplyToQuestion={vi.fn()}
        onSelectHistorySession={vi.fn()}
        selectedHistoryId="s-060"
        historyEvents={[]}
        historyCheckpoints={[
          {
            id: "cp-1",
            session_id: "s-060",
            step_number: 1,
            active_window: "Workspace",
            reasoning_summary: "Archived draft.txt with backup",
            actions_count: 1,
            total_tokens: 1500,
            estimated_cost_usd: 0.006,
            created_at: now,
          },
        ]}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: /History \(1\)/i }));
    const cpList = screen.getByTestId("history-checkpoints-list");
    expect(cpList.textContent).toContain("Step 1");
    expect(cpList.textContent).toContain("1,500 tok");
    expect(cpList.textContent).toContain("$0.0060");
    expect(cpList.textContent).toContain("Archived draft.txt with backup");
  });

  it("supports v0.6.9 1-click JSON import in MemoryManager", async () => {
    const now = new Date().toISOString();
    const stored: Array<{
      id: string;
      category: string;
      content: string;
      enabled: boolean;
      pinned: boolean;
      created_at: string;
      updated_at: string;
    }> = [];
    mockedInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "list_memories") return [...stored];
      if (cmd === "upsert_memory") {
        const payload = (args as { memory: (typeof stored)[number] }).memory;
        stored.push({ ...payload, id: payload.id || `mem-${stored.length + 1}` });
        return stored[stored.length - 1];
      }
      return undefined;
    });

    const { MemoryManager } = await import("@/components/MemoryManager");
    const onNotify = vi.fn();
    render(<MemoryManager onNotify={onNotify} />);

    expect(screen.getByRole("button", { name: /Import memories JSON/i })).toBeInTheDocument();
    const input = screen.getByLabelText("Import memories JSON file") as HTMLInputElement;
    const jsonText = JSON.stringify({
      schema_version: 1,
      memories: [
        {
          id: "mem-imp-1",
          category: "Paths",
          content: "Repos live in A:\\skydv",
          enabled: true,
          pinned: true,
          created_at: now,
          updated_at: now,
        },
        {
          content: "Use concise diffs",
          category: "Preferences",
        },
      ],
    });
    const file = new File([jsonText], "memories.json", { type: "application/json" });
    fireEvent.change(input, { target: { files: [file] } });

    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "upsert_memory",
        expect.objectContaining({
          memory: expect.objectContaining({ content: "Repos live in A:\\skydv", pinned: true }),
        })
      );
      expect(mockedInvoke).toHaveBeenCalledWith(
        "upsert_memory",
        expect.objectContaining({
          memory: expect.objectContaining({ content: "Use concise diffs" }),
        })
      );
      expect(onNotify).toHaveBeenCalledWith(
        "Imported 2 local memory item(s) from JSON.",
        "success"
      );
    });
    expect(await screen.findByText("Repos live in A:\\skydv")).toBeInTheDocument();
  });

  it("supports v0.6.10 inline Backup Diff preview and Prune Old Backups in Settings", async () => {
    const now = new Date().toISOString();
    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "list_file_backups") {
        return [
          {
            id: "bak-0610",
            session_id: "s-0610",
            operation: "write_text_file",
            original_path: "A:\\work\\notes.md",
            backup_path: "A:\\backups\\bak-0610.bak",
            byte_size: 256,
            restored: false,
            created_at: now,
          },
        ];
      }
      if (cmd === "diff_file_backup") {
        return "--- backup\n+++ live\n- old line\n+ updated line";
      }
      if (cmd === "prune_file_backups") {
        return 3;
      }
      if (cmd === "get_monitors" || cmd === "list_diagnostic_logs") return [];
      return undefined;
    });

    const { SettingsModal } = await import("@/components/SettingsModal");
    const onNotify = vi.fn();
    render(
      <SettingsModal
        open={true}
        initialTab="privacy"
        settings={{
          observation: {
            allow_screen_capture: true,
            allow_uia_inspection: true,
            allow_ocr: true,
            redact_password_fields: true,
            blur_sensitive_regions_in_capture: true,
            blur_sensitive_in_overlay: true,
            mask_sensitive_replies: true,
            blocked_window_patterns: [],
          },
          execution: {
            allow_mouse_control: true,
            allow_keyboard_input: true,
            allow_app_switching: true,
            allow_app_launch: false,
            allow_shell_commands: false,
            require_confirmation_for_consequential: true,
            require_confirmation_for_all_actions: false,
            require_confirmation_for_sensitive_windows: true,
            require_confirmation_for_form_submit: true,
            require_confirmation_for_file_deletion: true,
          },
          capture: {
            target_monitor_id: null,
            capture_all_monitors: false,
            max_image_dimension: 1280,
            jpeg_quality: 78,
            image_format: "jpeg",
            min_capture_interval_ms: 400,
            max_uia_elements: 220,
            uia_max_depth: 10,
            ocr_language: null,
          },
          shortcuts: {
            global_stop_shortcut: "Ctrl+Shift+X",
            push_to_talk_shortcut: "Ctrl+Shift+Space",
            toggle_window_shortcut: "Ctrl+Shift+K",
          },
          voice: {
            enabled: false,
            stt_provider: "browser_speech",
            stt_base_url: "",
            stt_api_path: "/audio/transcriptions",
            stt_model: "",
            stt_language: "en-US",
            tts_enabled: false,
            tts_provider: "windows_speech",
            tts_base_url: "",
            tts_api_path: "/audio/speech",
            tts_model: "",
            tts_voice: "",
            tts_rate: 1,
            microphone_device_id: null,
            input_mode: "push_to_talk",
            vad_threshold: 0.04,
            vad_silence_ms: 1200,
            has_voice_api_key: false,
          },
          appearance: {
            theme: "dark",
            compact_mode: false,
            show_desktop_overlay: true,
            highlight_ui_elements: true,
            show_cursor_annotations: true,
            reduce_motion: false,
          },
          privacy: {
            save_task_history: true,
            store_screenshots_in_history: false,
            privacy_blur_mode: false,
            log_level: "info",
            max_history_sessions: 100,
          },
          agent: {
            max_steps_per_task: 25,
            action_settle_delay_ms: 650,
            smooth_cursor_movement: true,
            prefer_uia_over_coordinates: true,
            stream_responses: true,
            auto_hide_window_during_capture: false,
          },
        }}
        endpoints={[sampleEndpoint]}
        onClose={vi.fn()}
        onSaveSettings={vi.fn().mockResolvedValue(undefined)}
        onRefreshEndpoints={vi.fn().mockResolvedValue(undefined)}
        onNotify={onNotify}
        onTestSpeak={vi.fn()}
      />
    );

    expect(await screen.findByText("A:\\work\\notes.md")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Diff backup bak-0610/i }));
    const preview = await screen.findByTestId("backup-diff-preview");
    expect(preview.textContent).toContain("+ updated line");
    expect(mockedInvoke).toHaveBeenCalledWith("diff_file_backup", { backupId: "bak-0610" });

    fireEvent.click(screen.getByRole("button", { name: /Prune old backups keeping 10/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("prune_file_backups", { keep: 10 });
      expect(onNotify).toHaveBeenCalledWith(
        "Pruned 3 old backup snapshot(s) (kept newest 10).",
        "success"
      );
    });
  });

  it("supports v0.7.0 Quick Start opt-in local LLM banner and Settings Local Model explicit download/uninstall confirmations", async () => {
    const sampleLocalStatus = {
      settings: {
        enabled: false,
        selected_model_id: "qwen3.5-4b-q4",
        backend_override: null,
        hf_mirror_base_url: "https://huggingface.co",
        llama_cpp_release_tag: "latest",
        context_size: 8192,
        gpu_layers: null,
        preferred_port: null,
        managed_endpoint_id: null,
        onboarding_dismissed: false,
      },
      hardware: {
        os: "windows",
        arch: "x86_64",
        platform_supported: true,
        total_ram_mb: 16384,
        available_ram_mb: 11200,
        gpus: [
          {
            vendor: "NVIDIA",
            name: "NVIDIA GeForce RTX 4060",
            dedicated_vram_mb: 8192,
            is_integrated_or_unified: false,
            cuda_compatible: true,
            vulkan_compatible: true,
            driver_version: "560.94",
          },
        ],
        best_dedicated_vram_mb: 8192,
        nvidia_driver_version: "560.94",
        cuda_available: true,
        vulkan_available: true,
        notes: [],
      },
      backend: {
        selected: "cuda",
        auto_recommended: "cuda",
        is_override: false,
        validated: true,
        warning: null,
        reason: "Compatible NVIDIA GPU & driver (560.94) detected; CUDA selected.",
      },
      recommendations: [
        {
          model: {
            id: "qwen3.5-4b-q4",
            display_name: "Qwen3.5-4B Vision (Q4_K_M)",
            tier_label: "6–8 GB VRAM (Balanced Starter)",
            architecture: "qwen3vl",
            supports_vision: true,
            repo_id: "unsloth/Qwen3.5-4B-GGUF",
            revision: "main",
            gguf_filename: "Qwen3.5-4B-Q4_K_M.gguf",
            mmproj_filename: "mmproj-F16.gguf",
            estimated_gguf_bytes: 2850000000,
            estimated_mmproj_bytes: 520000000,
            min_recommended_vram_mb: 5500,
            min_recommended_ram_mb: 8192,
            kv_cache_mb_per_8k_ctx: 512,
            min_llama_cpp_build: 4800,
            notes: "Fast vision model",
          },
          fit: "recommended",
          is_top_pick: true,
          estimated_runtime_memory_mb: 4750,
          recommended_gpu_layers: 99,
          vision_compatible: true,
          warnings: [],
          rationale: "Fits in dedicated VRAM with full GPU offload.",
        },
        {
          model: {
            id: "qwen3.5-27b-q4",
            display_name: "Qwen3.5-27B Vision (Q4_K_M)",
            tier_label: "16–24 GB VRAM (High Accuracy)",
            architecture: "qwen3vl",
            supports_vision: true,
            repo_id: "unsloth/Qwen3.5-27B-GGUF",
            revision: "main",
            gguf_filename: "Qwen3.5-27B-Q4_K_M.gguf",
            mmproj_filename: "mmproj-F16.gguf",
            estimated_gguf_bytes: 16600000000,
            estimated_mmproj_bytes: 850000000,
            min_recommended_vram_mb: 16384,
            min_recommended_ram_mb: 24576,
            kv_cache_mb_per_8k_ctx: 1536,
            min_llama_cpp_build: 4800,
            notes: "High precision tier",
          },
          fit: "exceeds_memory",
          is_top_pick: false,
          estimated_runtime_memory_mb: 19200,
          recommended_gpu_layers: 0,
          vision_compatible: true,
          warnings: ["May exceed available memory (requires ~19200 MB)."],
          rationale: "Insufficient VRAM and RAM.",
        },
      ],
      installed_binary: null,
      installed_models: [],
      server: {
        status: { state: "stopped" },
        pid: null,
        port: null,
        endpoint_url: null,
        model_id: null,
        logs: [],
      },
      download_progress: null,
      managed_endpoint_exists: false,
      data_root: "C:\\Users\\demo\\AppData\\Roaming\\org.openskydive.desktop\\local_llm",
    };

    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "get_local_llm_status") return sampleLocalStatus;
      if (cmd === "install_local_llm") {
        return {
          ...sampleLocalStatus,
          installed_binary: {
            release_tag: "b5120",
            build_number: 5120,
            backend: "cuda",
            platform: "windows-x86_64",
            executable_path: "C:\\local_llm\\bin\\llama-server.exe",
            bin_dir: "C:\\local_llm\\bin",
            archive_name: "llama-b5120-bin-win-cuda-x64.zip",
            archive_sha256: "abc",
            installed_at: new Date().toISOString(),
          },
          installed_models: [
            {
              model_id: "qwen3.5-4b-q4",
              display_name: "Qwen3.5-4B Vision (Q4_K_M)",
              architecture: "qwen3vl",
              supports_vision: true,
              repo_id: "unsloth/Qwen3.5-4B-GGUF",
              revision: "main",
              gguf_filename: "Qwen3.5-4B-Q4_K_M.gguf",
              mmproj_filename: "mmproj-F16.gguf",
              gguf_path: "C:\\local_llm\\models\\qwen3.5-4b-q4\\Qwen3.5-4B-Q4_K_M.gguf",
              mmproj_path: "C:\\local_llm\\models\\qwen3.5-4b-q4\\mmproj-F16.gguf",
              gguf_bytes: 2850000000,
              mmproj_bytes: 520000000,
              gguf_sha256: "aaa",
              mmproj_sha256: "bbb",
              installed_at: new Date().toISOString(),
            },
          ],
        };
      }
      if (cmd === "start_local_llm_server") {
        return {
          ...sampleLocalStatus,
          settings: { ...sampleLocalStatus.settings, enabled: true },
          server: {
            status: { state: "running" },
            pid: 4242,
            port: 18420,
            endpoint_url: "http://127.0.0.1:18420/v1",
            model_id: "qwen3.5-4b-q4",
            logs: ["ready"],
          },
        };
      }
      if (cmd === "uninstall_local_llm") {
        return {
          stopped_server: true,
          removed_binaries: true,
          removed_models: false,
          removed_endpoint: true,
          summary: "Removed llama.cpp binaries, local endpoint configuration.",
        };
      }
      return undefined;
    });

    const { LocalModelPanel } = await import("@/components/LocalModelPanel");
    const onRefresh = vi.fn().mockResolvedValue(undefined);
    const onNotify = vi.fn();
    render(<LocalModelPanel onRefreshEndpoints={onRefresh} onNotify={onNotify} />);

    // Hardware & model tiers render, including Exceeds Memory warning; zero downloads initiated automatically
    expect(await screen.findByText(/NVIDIA GeForce RTX 4060/i)).toBeInTheDocument();
    expect(screen.getByText(/Qwen3.5-4B Vision/i)).toBeInTheDocument();
    expect(screen.getByText(/May exceed available memory/i)).toBeInTheDocument();
    expect(mockedInvoke).not.toHaveBeenCalledWith("install_local_llm", expect.anything());

    // Clicking Download opens explicit confirmation box first (still no download!)
    fireEvent.click(screen.getByRole("button", { name: /Download and install local model/i }));
    expect(screen.getByTestId("local-install-confirm")).toBeInTheDocument();
    expect(mockedInvoke).not.toHaveBeenCalledWith("install_local_llm", expect.anything());

    // Clicking Confirm & Start Download invokes install_local_llm with confirmed: true
    fireEvent.click(screen.getByRole("button", { name: /Confirm and start download/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith(
        "install_local_llm",
        expect.objectContaining({
          request: expect.objectContaining({
            confirmed: true,
            model_id: "qwen3.5-4b-q4",
            install_binary: true,
            install_model: true,
          }),
        })
      );
    });

    // After install completes, Start Local Server launches localhost server and refreshes endpoints
    fireEvent.click(screen.getByRole("button", { name: /Start local llama server/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("start_local_llm_server");
      expect(onRefresh).toHaveBeenCalled();
    });
    expect(await screen.findByText("http://127.0.0.1:18420/v1")).toBeInTheDocument();

    // Granular uninstall: uncheck models, confirm removal of binaries + endpoint only
    fireEvent.click(screen.getByLabelText("Uninstall downloaded models"));
    fireEvent.click(screen.getByRole("button", { name: /Request local LLM uninstall/i }));
    fireEvent.click(screen.getByRole("button", { name: /Confirm local LLM uninstall/i }));
    await waitFor(() => {
      expect(mockedInvoke).toHaveBeenCalledWith("uninstall_local_llm", {
        request: {
          confirmed: true,
          remove_binaries: true,
          remove_models: false,
          remove_endpoint: true,
        },
      });
    });
  });

  it("exposes opt-in Use Local Model (auto-install llama.cpp) in Quick Start without triggering automatic downloads", async () => {
    mockedInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === "list_endpoints") return [];
      if (cmd === "list_workflows") return [];
      if (cmd === "list_task_sessions") return [];
      if (cmd === "get_monitors") return [];
      if (cmd === "get_agent_state") {
        return {
          session_id: null,
          status: "idle",
          instruction: null,
          endpoint_id: null,
          model_id: null,
          step_number: 0,
          max_steps: 25,
          reasoning_summary: "",
          plan_steps: [],
          current_action: null,
          final_message: null,
          pending_approval: null,
          pending_question: null,
          error_message: null,
          paused: false,
        };
      }
      if (cmd === "get_local_llm_status") {
        return {
          settings: {
            enabled: false,
            selected_model_id: "qwen3.5-4b-q4",
            backend_override: null,
            hf_mirror_base_url: "https://huggingface.co",
            llama_cpp_release_tag: "latest",
            context_size: 8192,
            gpu_layers: null,
            preferred_port: null,
            managed_endpoint_id: null,
            onboarding_dismissed: false,
          },
          hardware: {
            os: "windows",
            arch: "x86_64",
            platform_supported: true,
            total_ram_mb: 16384,
            available_ram_mb: 12000,
            gpus: [],
            best_dedicated_vram_mb: null,
            nvidia_driver_version: null,
            cuda_available: false,
            vulkan_available: false,
            notes: [],
          },
          backend: {
            selected: "cpu",
            auto_recommended: "cpu",
            is_override: false,
            validated: true,
            warning: null,
            reason: "CPU fallback.",
          },
          recommendations: [],
          installed_binary: null,
          installed_models: [],
          server: {
            status: { state: "stopped" },
            pid: null,
            port: null,
            endpoint_url: null,
            model_id: null,
            logs: [],
          },
          download_progress: null,
          managed_endpoint_exists: false,
          data_root: "C:\\demo\\local_llm",
        };
      }
      return undefined;
    });

    const { App } = await import("@/App");
    render(<App />);

    const banner = await screen.findByTestId("quick-start-banner");
    expect(banner.textContent).toContain("Use Local Model (auto-install llama.cpp)");
    // Strictly opt-in: neither get_local_llm_status nor install_local_llm is called on startup!
    expect(mockedInvoke).not.toHaveBeenCalledWith("get_local_llm_status");
    expect(mockedInvoke).not.toHaveBeenCalledWith("install_local_llm", expect.anything());

    // Clicking the Quick Start local button opens Settings -> AI Endpoints -> Local Model
    fireEvent.click(
      screen.getByRole("button", { name: /Use Local Model \(auto-install llama\.cpp\)/i })
    );
    expect(await screen.findByTestId("local-model-panel")).toBeInTheDocument();
    expect(mockedInvoke).not.toHaveBeenCalledWith("install_local_llm", expect.anything());
  });
});
