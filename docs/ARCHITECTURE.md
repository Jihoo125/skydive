# Open Skydive Architecture (100% Pure Rust)

Open Skydive is a **100% Pure-Rust** desktop application (`open-skydive` GUI built with **`eframe`/`egui`** + `skydive` terminal CLI) sharing a single modular library crate (`open_skydive_lib`) with zero Node.js, zero Electron/WebView, and zero Tauri runtime overhead. Every major subsystem is isolated behind traits and domain models so AI providers, perception pipelines, interaction backends, local LLM lifecycle management, and voice services remain decoupled and testable.

## High-Level Module Map

```mermaid
flowchart TB
    GUI["Pure-Rust Desktop GUI (src/gui — eframe / egui)"]
    CLI["Pure-Rust Terminal CLI (src/cli — skydive)"]
    CORE["Shared Application Core (AppCore & AgentEventSink)"]

    ORCH["Task Orchestration Engine (src/agent)"]
    SAFETY["Safety, Risk Classifier & Approval Gate (src/safety)"]
    AI["AI Provider Abstraction & Endpoint Manager (src/ai)"]
    LOCAL["On-Demand Local LLM Manager (src/local_llm — llama.cpp)"]
    PERC["Desktop Perception & Workspace Tools (src/perception)"]
    INTER["OS Interaction Engine (src/interaction)"]
    VOICE["Modular Voice Engine (src/voice)"]
    STORE["SQLite Storage, AEAD/OS Keystore & Vault (src/storage, src/vault)"]
    LOG["Redacting Diagnostic Logger & Notifier (src/logging, src/notify)"]

    GUI --> CORE
    CLI --> CORE
    CORE --> ORCH
    CORE --> AI
    CORE --> LOCAL
    CORE --> PERC
    CORE --> VOICE
    CORE --> STORE
    CORE --> LOG

    ORCH --> PERC
    ORCH --> AI
    ORCH --> SAFETY
    ORCH --> INTER
    ORCH --> STORE
    LOCAL --> AI
    AI --> STORE
    VOICE --> STORE
```

## Module Breakdown (`src/`)

| # | Module | Responsibility |
|---|---|---|
| 1 | `src/gui/` | Pure-Rust `eframe`/`egui` Fluent Dark/Light desktop interface: `command_bar.rs` (`/slash` commands, prompt recall, Multi-Task Queue, budget meters), `activity_panel.rs` (live reasoning, Confirmation Gates, Vault autofill, History + Pilot Rank + Checkpoints), `visualizer.rs` (GPU PNG/JPEG frame rendering, Privacy Blur, UIA/target overlays, filmstrip scrubber, click-to-insert coords), `endpoints_view.rs`, `local_model_view.rs`, `settings_view.rs`, `modals.rs` (Workflows Library & `Ctrl+P` Command Palette), and `hotkeys.rs` (Win32 `RegisterHotKey` Global Stop + in-app shortcuts). |
| 2 | `src/cli/` | Full headless `skydive` CLI (`run`, `chat`, `watch`, `batch`, `observe`, `snap`, `endpoints`, `local`, `workflows`, `memory`, `vault`, `permissions`, `config`, `fs`, `backups`, `history`, `audit`, `logs`, `doctor`, `env`, `monitors`, `windows`, `clipboard`, `open`, `path`, `completions`, `release-notify`, `pr-notify`). |
| 3 | `src/ai/` | `AiProviderAdapter` trait, `EndpointManager` CRUD, redacted export/import, `/models` discovery, concurrent local Ollama/LM Studio/vLLM/llama.cpp scanner, connection & synthetic-PNG vision probes, and 4 native protocol adapters (`chat_completions.rs`, `responses_api.rs`, `anthropic.rs`, `gemini.rs`) with same-origin redirect protection. |
| 4 | `src/local_llm/` | Opt-in on-demand `llama.cpp` subsystem: `hardware.rs` (OS/RAM/CUDA/Vulkan detection & vision model tier recommender), `installer.rs` (verified resumable downloads, Xet CDN `x-linked-etag` SHA-256 checks, zip/tar-slip defense), and `process.rs` (localhost-only `127.0.0.1` managed `llama-server` lifecycle & cleanup on exit). |
| 5 | `src/perception/` | Multi-monitor high-DPI capture (`capture.rs`), sensitive-region pixel blur (`privacy_blur.rs`), Set-of-Mark `[e1]` visual tags (`som.rs`), Windows UIA (`uia.rs`), WinRT/Tesseract OCR (`ocr.rs`), window management (`windows_info.rs`), and symlink-safe, root-contained, bounded workspace filesystem tools (`fs_tools.rs`) with automatic pre-mutation backups, SHA-256 hashing, and secret-redacted line diffs. |
| 6 | `src/interaction/` | `InteractionBackend` trait (`Win32InteractionBackend` + Linux X11/Wayland backend + `MockInteractionBackend`), UIA-first coordinate resolution, smooth mouse movement/clicks, clipboard read/write, strict HTTP(S)-only URL launching, and physical top-left corner failsafe. |
| 7 | `src/safety/` | Strict Observation vs. Execution permission separation, 1-click Safety Profiles (`Strict`/`Balanced`/`Power User`), Window Scope Allowlist, risk classifier, prompt-injection detection, `PauseController`, and async `ApprovalGate`. |
| 8 | `src/agent/` | `TaskOrchestrator` with observe → plan → validate → approve → execute → settle loop, Dry-Run, Step-by-Step debugging, live mid-run guidance, fallback endpoint auto-failover, token & USD spend budget guards, sequential Multi-Task Queue, perceptual `wait_for_change`, and SQLite step checkpoints. |
| 9 | `src/storage/` & `src/vault/` | Bundled SQLite storage (`endpoints`, `settings`, `task_sessions`, `task_events`, `task_checkpoints`, `workflows`, `vault_entries`, `agent_memories`, `file_backups`), AES-256-GCM authenticated encryption backed by OS-protected keys (Windows Credential Manager / DPAPI; fail-closed Linux Freedesktop Secret Service), and encrypted desktop Credential Vault. |
| 10 | `src/logging/`, `src/update.rs`, `src/notify.rs` | Secret-redacting ring-buffer + `0600` file diagnostic logger, GitHub release semver update checker, and pure-Rust Discord release/PR webhook notifiers (`release-notify` / `pr-notify`). |
| 11 | `src/installer/` (`open-skydive-setup`) | 100% Pure-Rust single-file self-extracting custom installer: `SKYDINST` SHA-256-verified deflate payload engine (`payload.rs`), transactional install/upgrade/repair/uninstall (`ops.rs`), Win32 COM `.lnk` shortcuts + Add/Remove Programs Registry + running-process guard + Linux XDG integration (`platform.rs`), and 5-step Fluent `egui` Install & Maintenance Wizard (`gui.rs`). |

## Execution Cycle

```mermaid
sequenceDiagram
    participant User
    participant UI as egui GUI / skydive CLI
    participant Orchestrator
    participant Perception
    participant AI as Configured AI Endpoint (Cloud or Local llama-server)
    participant Safety
    participant Interaction as Native OS Interaction

    User->>UI: Natural-language / Voice instruction
    UI->>Orchestrator: start_task_with_options(instruction, endpoint_id)
    loop Step 1..N (until Completed / Cancelled / Budget Cap)
        Orchestrator->>Perception: Observe (Screen + Privacy Blur + SoM + UIA + OCR)
        Perception-->>Orchestrator: DesktopObservation + dHash diff
        Orchestrator->>Safety: Scan for sensitive window & prompt injection
        Orchestrator->>AI: Stream structured action plan
        AI-->>UI: Live streaming deltas via AgentEventSink
        AI-->>Orchestrator: AgentPlanResponse (reasoning, plan, actions)
        loop Proposed Actions
            Orchestrator->>Safety: Assess permissions & consequential risk
            alt Requires User Confirmation
                Safety-->>UI: ApprovalRequestPayload
                User->>UI: Approve / Trust Window / Approve & Pause / Deny
                UI->>Orchestrator: submit_approval
            end
            Orchestrator->>Interaction: Execute (UIA pattern first, OS input fallback)
        end
        Orchestrator->>Orchestrator: Persist step checkpoint, settle & re-observe
    end
    Orchestrator-->>UI: Completed summary
```

## Multi-Monitor High-DPI Coordinate Mapping

Windows virtual desktops can span multiple monitors with arbitrary DPI scaling (e.g., 100%, 125%, 150%, 200%) and negative origins.

1. `src/main.rs` enables `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` before opening the native `eframe` window so Win32 APIs operate in physical pixels.
2. Screenshots are resized down to `max_image_dimension` (capped by model limits) before encoding to reduce bandwidth and latency.
3. UIA element centers and OCR bounding boxes are projected into the encoded image's pixel space (`0..encoded_width, 0..encoded_height`).
4. Actions prefer semantic UIA node centers (`IUIAutomationInvokePattern` / `IUIAutomationValuePattern`) when available, falling back to `map_image_to_desktop` and Win32 `SendInput` normalized `[0..65535]` `MOUSEEVENTF_VIRTUALDESK` coordinates.
