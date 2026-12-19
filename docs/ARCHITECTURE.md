# Open Skydive Architecture

Open Skydive is structured as a modular **Tauri 2** desktop application with a native **Rust** backend and a **React + TypeScript + Vite** frontend. Every major subsystem is isolated behind traits and domain models so AI providers, perception pipelines, interaction backends, and voice services remain decoupled and testable.

## High-Level Module Map

```mermaid
flowchart TB
    UI["Desktop UI (React + TypeScript + Fluent CSS)"]
    HUD["Transparent Click-Through HUD Window (/overlay.html)"]
    IPC["Tauri IPC Commands & Event Bus (src-tauri/src/commands)"]

    ORCH["Task Orchestration Engine (agent)"]
    SAFETY["Safety, Risk Classifier & Approval Gate (safety)"]
    AI["AI Provider Abstraction & Endpoint Manager (ai)"]
    PERC["Desktop Perception Engine (perception)"]
    INTER["Windows Interaction Engine (interaction)"]
    VOICE["Modular Voice Engine (voice + Web Audio/VAD)"]
    STORE["SQLite Storage & Windows Credential Manager (storage)"]
    LOG["Redacting Diagnostic Logger (logging)"]

    UI <--> IPC
    HUD <--> IPC
    IPC --> ORCH
    IPC --> AI
    IPC --> PERC
    IPC --> VOICE
    IPC --> STORE
    IPC --> LOG

    ORCH --> PERC
    ORCH --> AI
    ORCH --> SAFETY
    ORCH --> INTER
    ORCH --> STORE
    AI --> STORE
    VOICE --> STORE
```

## Module Breakdown (`src-tauri/src/`)

| # | Module | Responsibility |
|---|---|---|
| 1 | `src/` (Frontend) | Floating command bar, Activity & Reasoning panel, live Desktop Perception canvas, Endpoint Manager, 9-tab Settings workspace, transparent HUD overlay, Dark/Light Fluent themes. |
| 2 | `ai/mod.rs` | `AiProviderAdapter` trait, `EndpointManager` CRUD, validation, redacted import/export, connection & synthetic-PNG vision probes. |
| 3 | `ai/chat_completions.rs` & `ai/responses_api.rs` | Explicit wire-protocol adapters for OpenAI Chat Completions (`/chat/completions`) and OpenAI Responses API (`/responses`), including SSE streaming and vision/non-vision message adaptation. |
| 4 | `ai/client.rs` | `reqwest` HTTP client with custom auth headers, custom headers, configurable timeouts, retry with exponential backoff, secret-redacted error extraction, and `CancellationToken` abort. |
| 5 | `perception/capture.rs` | Per-monitor high-DPI enumeration (`EnumDisplayMonitors`, `GetDpiForMonitor`), Win32 GDI `BitBlt`/`GetDIBits` screen capture, configurable resize/JPEG/PNG encoding, coordinate mapping, and 64-bit dHash change detection. |
| 6 | `perception/windows_info.rs` | Visible non-cloaked top-level window enumeration, foreground window inspection, process resolution, and window focus switching. |
| 7 | `perception/uia.rs` & `perception/ocr.rs` | Breadth-first Windows UI Automation (`IUIAutomation`) element tree inspection with password redaction, UIA `InvokePattern`/`ValuePattern` execution, and native Windows 10/11 WinRT OCR (`Windows.Media.Ocr`). |
| 8 | `interaction/` | `InteractionBackend` trait (`Win32InteractionBackend` + `MockInteractionBackend`), coordinate resolution (preferring semantic UIA element centers), smooth eased Win32 `SendInput` mouse & Unicode keyboard control. |
| 9 | `safety/mod.rs` | Hard observation/execution permission enforcement, action risk classifier, shell executable blocklist, prompt-injection detector, `PauseController`, and async `ApprovalGate`. |
| 10 | `agent/mod.rs` | `TaskOrchestrator` implementing the 8-step observe → plan → validate → approve → execute → settle → observe → evaluate loop with streaming deltas and instant cancellation. |
| 11 | `voice/mod.rs` + `src/voice/voiceEngine.ts` | Microphone enumeration, Web Audio level meter, Push-to-Talk & VAD WAV recording, Browser Speech / custom `/audio/transcriptions` STT, Windows Speech / custom `/audio/speech` TTS, and immediate interruption. |
| 12 | `storage/` & `logging/` | Bundled SQLite database (`endpoints`, `settings`, `task_sessions`, `task_events`), `CredentialStore` (`WindowsCredentialStore` + DPAPI helpers + `MemoryCredentialStore`), and secret-redacting ring-buffer + file diagnostics logger. |

## Execution Cycle

```mermaid
sequenceDiagram
    participant User
    participant UI
    participant Orchestrator
    participant Perception
    participant AI as Configured AI Endpoint
    participant Safety
    participant Interaction as Windows Interaction

    User->>UI: Natural-language / Voice instruction
    UI->>Orchestrator: start_agent_task(instruction, endpoint_id)
    loop Step 1..N (until Completed / Cancelled)
        Orchestrator->>Perception: Observe (Screen + Windows + UIA + OCR)
        Perception-->>Orchestrator: DesktopObservation + dHash diff
        Orchestrator->>Safety: Scan for sensitive window & prompt injection
        Orchestrator->>AI: Stream structured action plan (Chat or Responses)
        AI-->>UI: Live streaming deltas
        AI-->>Orchestrator: AgentPlanResponse (reasoning, plan, actions)
        loop Proposed Actions
            Orchestrator->>Safety: Assess permissions & consequential risk
            alt Requires User Confirmation
                Safety-->>UI: ApprovalRequestPayload
                User->>UI: Approve / Approve & Pause / Deny
                UI->>Orchestrator: resolve_approval
            end
            Orchestrator->>Interaction: Execute (UIA pattern first, Win32 SendInput fallback)
        end
        Orchestrator->>Orchestrator: Settle delay & re-observe updated desktop
    end
    Orchestrator-->>UI: Completed summary & hide HUD overlay
```

## Multi-Monitor High-DPI Coordinate Mapping

Windows virtual desktops can span multiple monitors with arbitrary DPI scaling (e.g., 100%, 125%, 150%, 200%) and negative origins (when a secondary monitor is positioned left of or above the primary display).

1. `main.rs` enables `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` before creating windows so Win32 APIs operate in physical pixels.
2. Screenshots are resized down to `max_image_dimension` (capped by model limits) before encoding to reduce bandwidth and latency.
3. When sending observations to a vision model, both UIA element centers and OCR bounding boxes are projected into the encoded image's pixel space (`0..encoded_width, 0..encoded_height`).
4. When the model returns an action:
   - If `element_id` matches a captured UIA node, Open Skydive uses the node's exact physical desktop center `(center_x, center_y)` directly (and prefers `IUIAutomationInvokePattern` / `IUIAutomationValuePattern`).
   - Otherwise, `map_image_to_desktop` maps `(x, y)` back into physical virtual desktop coordinates `(origin_x + round(x * phys_w / enc_w), origin_y + round(y * phys_h / enc_h))`.
5. `to_absolute_virtual_coords` maps physical virtual coordinates against `SM_XVIRTUALSCREEN..SM_CXVIRTUALSCREEN` into Win32 `SendInput` normalized `[0..65535]` space with `MOUSEEVENTF_VIRTUALDESK`.
