# Open Skydive

**An independent, open-source 100% Pure-Rust AI desktop & mobile agent for Windows 10/11, Linux x64, macOS 14–27 (Apple Silicon & Intel) & Android (ARM64 & x86_64 APK + Termux CLI) — zero Node.js, zero Electron/WebView, and native OS APIs.**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: Windows, Linux, macOS & Android](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS%2014%2B%20%7C%20Android-0078D6.svg)](#installation)
[![Discord](https://img.shields.io/badge/Discord-Join%20the%20community-5865F2.svg?logo=discord&logoColor=white)](https://discord.gg/HvtgTzGvCg)

Open Skydive lets you observe, understand, and control your Windows desktop using natural-language text or voice instructions, powered by **any compatible AI model and custom API endpoint you choose** — cloud or 100% local — with zero vendor lock-in.

> **Independence Notice:** Open Skydive is an independent open-source project with its own architecture, codebase, and branding. It is not affiliated with, endorsed by, or dependent on OpenAI's proprietary Skydive product or internal APIs.

---

## Demo

Prompt: *"open a terminal and install and run neofetch"* — running on Windows 11 with a custom OpenAI-compatible endpoint. In this clip, Open Skydive automatically blocks direct shell execution via its safety engine, adapts by opening Ubuntu (WSL2) inside Windows Terminal, prompts the user interactively for `sudo` confirmation (blurred for privacy), installs `neofetch`, and executes it while displaying the live HUD overlay.

[![Watch Open Skydive Demo](assets/demo-poster.png)](https://github.com/Jihoo125/skydive/blob/main/assets/demo.mp4)

- **[Watch demo video (`assets/demo.mp4`, 9.2 MB)](assets/demo.mp4)**
- **[Direct download from Release v0.1.0 (`open-skydive-demo.mp4`)](https://github.com/Jihoo125/skydive/releases/download/v0.1.0/open-skydive-demo.mp4)**

---

## Key Features

- **Provider-Independent Multi-Protocol AI Endpoint Manager (4 Native Protocols + Local Discovery)**
  - Connect OpenAI, Anthropic Claude, Google Gemini, OpenAI-compatible gateways, local inference servers (Ollama, LM Studio, vLLM, llama.cpp), or custom HTTP providers without editing source code.
  - Explicit wire-protocol selection per endpoint: **OpenAI Chat Completions** (`/chat/completions`), **OpenAI Responses** (`/responses`), **Anthropic Messages** (`/v1/messages`), and **Google Gemini** (`/models/{model}:generateContent`).
  - **Scan Local Servers**: 1-click discovery of running Ollama, LM Studio, vLLM, and llama.cpp models on localhost.
  - Full control over Base URL, API path, Model ID, custom auth headers, custom HTTP headers, timeout, retries, optional temperature, custom JSON parameters, and explicit capability toggles (Vision, Streaming, Structured JSON, Tool Calling, Context Window, Max Output Tokens).
  - Switch endpoints and models live without restarting, with built-in **Test Connection** and **Test Vision Support** diagnostics.
  - Secure API key storage in **Windows Credential Manager** (with Windows DPAPI support); secrets are never written to SQLite, logs, error messages, or exported JSON configs.

- **Saved Workflows, Encrypted Credential Vault & System Tray HUD (v0.2.0)**
  - **Saved Workflows & Macros**: Create, edit, pin, and launch reusable multi-step natural-language tasks from SQLite with run-count tracking.
  - **Encrypted Credential Vault**: Store desktop/`sudo`/app passwords in Windows Credential Manager with match hints; when the agent requests a credential, click **Fill from Vault** to inject it inside Rust without ever displaying or logging the secret.
  - **Windows System Tray & Always-on-Top Mini Command Bar**: Collapse Open Skydive into a sleek floating Skydive-style command pill or control it directly from the Windows system tray.
  - **Live Telemetry & Markdown Reports**: Real-time token usage, elapsed time, UIA vs. coordinate action breakdown, blurred-region counters, and 1-click **Export Markdown Report**.
  - **Win32 Clipboard Read & Write Actions**: Fast native clipboard copy/paste and secret-redacted clipboard reading for multi-line code and text workflows.
  - **Dry-Run Mode, Live Mid-Run Guidance & Start Delay (v0.2.2)**: Simulate AI plans safely without OS input, steer a running agent mid-task with live nudges without restarting, pick exact coordinates directly on the preview screenshot, export/import workflows as JSON, and launch tasks with an optional 3s/5s/10s countdown timer.
  - **Window Snapping, Safe URLs, Step-by-Step Debugging & Corner Failsafe (v0.2.3)**: Native Win32 `window_action` (maximize, minimize, restore, snap left/right across multi-monitor work areas, close with confirmation), strict HTTP(S)-only `open_url` via `ShellExecuteW`, **Step-by-Step Mode** + **Step Once** single-step execution, physical **Top-Left Corner Emergency Failsafe**, persistent **Custom Agent Instructions**, global voice shortcut wiring, History search/re-run/delete/save-as-workflow, and live UIA/OCR/window filtering with blurred frame download.
  - **Failover Endpoints, Remote Model Discovery, Window Allowlist & Template Workflows (v0.2.4)**: Automatic **Fallback Endpoint Failover** when a primary provider errors mid-task, live **Fetch Models** (`/models` discovery for OpenAI, OpenAI-compatible, Anthropic, and Gemini endpoints), optional **Window Scope Allowlist** confirmation guard, **Triple-Click** paragraph selection (`click_count: 3`), **Parameterized Workflow Templates** (`{{variable}}` & `{{var=default}}`), **Prompt History Recall** (`Alt+↑/↓`), automatic SQLite history retention pruning, redacted **Settings Backup Export/Import**, editable global voice shortcut, and 1-click **Diagnostics Bundle Copy**.
  - **Set-of-Mark Visual Grounding, Multi-Task Queue, Local Agent Memory, Command Palette & Sandboxed Workspace Inspection (v0.3.0)**:
    - **Set-of-Mark (SoM) Grounding**: Pure-Rust visual annotation engine paints numbered `[e1]`, `[e2]` bounding boxes directly onto vision frames (after sensitive-region pixel blur, strictly skipping private regions) for dramatically higher vision click accuracy.
    - **Sequential Multi-Task Queue**: Chain multiple desktop tasks back-to-back with `+ Queue` or `/queue <task>`, with automatic sequential advancement on clean completion and safe halt on stop/error.
    - **Local Persistent Agent Memory**: Store durable local preferences and workspace facts in SQLite (`Settings → Agent Memory`) with pinning and enable/disable toggles — zero cloud sync.
    - **Sandboxed Read-Only Workspace Inspection**: Opt-in `list_directory` and `read_text_file` perception actions with optional allowed folder roots, 8 KB cap, binary rejection, automatic secret redaction, and hard blocks on `.ssh`, `.aws`, `.env`, keys, and system credential paths.
    - **`Ctrl+P` Command Palette & Inline `/slash` Commands**: Search and run workflows, switch endpoints, toggle modes, or open any setting via `Ctrl+P`, or type `/dry`, `/step`, `/blur`, `/mini`, `/inspect`, `/queue`, `/clear`, `/help` directly in the command bar.
    - **Upgraded Desktop HUD & Structured JSON Audit Export**: Floating desktop HUD now displays a live step progress bar, `DRY RUN` indicator, and queue depth pill, alongside 1-click JSON audit trail export and UIA/coordinate grounding analytics.
  - **Smart Screen-Change Wait, Approval Payload Inspector & Lightbox Polish (v0.3.1)**: Adaptive `wait_for_change` perceptual polling action that returns early as soon as the desktop updates, live per-call model latency telemetry, dynamic Windows System Tray status tooltips, collapsible **Inspect Action Payload** JSON preview inside confirmation gates, live timeline event filters (`All` / `Actions` / `Reasoning` / `Warnings & Errors`), 1-click **Retry Task** on errors, and a fullscreen Desktop Visualizer lightbox with 1-click **Copy OCR Text**.
  - **Session Window Trust, Workspace Text Search, Step Filmstrip & Attention Chimes (v0.3.2)**: **Trust Window (Session)** approval option that streamlines non-destructive actions in the current sensitive window while strictly preserving confirmation gates on High-risk actions (shell/delete/submit/close), sandboxed recursive `search_in_files` workspace search (skipping `.git`/`node_modules`/sensitive files with secret redaction), **Step Frame Filmstrip Scrubber** (`Live` + last 10 observed frames) in Desktop Visualizer, toggleable **Web Audio Attention Chimes** for approvals/replies/completion, average model latency telemetry, and inline `/memory <fact>` & `/clearqueue` slash commands.
  - **Bundled `skydive` CLI with Installer PATH Setup & Native Linux x64 Edition (v0.3.3)**:
    - **`skydive` CLI (`skydive.exe` on Windows, `/usr/bin/skydive` on Linux)**: Full terminal interface sharing the same SQLite database, endpoints, memory, workflows, and safety gates (`skydive run`, `skydive observe`, `skydive endpoints list|test`, `skydive workflows list`, `skydive memory list|add`, `skydive doctor`, `skydive path install|uninstall|status`).
    - **Windows NSIS & MSI PATH Integration**: Both Windows installers bundle `skydive.exe` right beside `open-skydive.exe`. The NSIS installer interactively prompts to add Open Skydive CLI to your User `PATH` (using safe Win32 `REG_EXPAND_SZ` registry updates + automatic uninstall cleanup), and the MSI installer registers `PATH` automatically (opt-out with `msiexec /i ... ADDTOPATH=0`).
    - **Native Linux x64 Edition (`.deb`, `.rpm`, `.AppImage` + `skydive` CLI)**: Native Linux screen capture (`grim` on Wayland; `maim`/`scrot`/`import`/`gnome-screenshot` on X11), multi-monitor `xrandr` geometry, EWMH window management (`wmctrl`/`xdotool`), local Tesseract OCR, `xdotool`/`ydotool`/`wtype` input, `wl-copy`/`xclip`/`xsel` clipboard, `xdg-open` safe URLs, and fail-closed Freedesktop Secret Service (`secret-tool` / GNOME Keyring / KWallet) credential storage.
  - **Terminal-First CLI Power-Up, GUI PATH Toggle, Backend Readiness Matrix & OS-Aware Prompts (v0.3.4)**:
    - **Full Headless CLI Endpoint & Workflow Control**: Configure endpoints directly from the terminal with `skydive endpoints add --name ... --url ... --model ... --api-key-env ... --default`, switch/delete endpoints (`endpoints default`, `endpoints delete`), execute parameterized saved workflows (`skydive workflows run "<name>" --var key=value`), inspect recent task sessions (`skydive history --limit 10`), and emit machine-readable `--json` output (including `skydive run - --json` reading instructions from `stdin`).
    - **1-Click GUI PATH Manager & Desktop Backend Readiness**: Toggle `skydive` on your user `PATH` directly inside **Settings → Logs & Diagnostics**, and inspect live readiness for every platform backend (with exact `sudo apt install ...` hints on Linux and WinRT OCR pack checks on Windows).
    - **OS-Aware Agent Prompts & Wayland Enhancements**: Automatically adapts system prompts and tool examples for Linux (X11/Wayland, `/home/...`, `xdg-open`) vs. Windows 10/11, adds `wlr-randr` Wayland multi-monitor parsing, and expands Wayland `ydotool`/`wtype` click, Enter, and key-press fallbacks.
  - **Unattended CLI Execution Flag (`--dangerously-skip-permissions`) & Terminal Permission Manager (v0.3.5)**:
    - **`--dangerously-skip-permissions`** on `skydive run` and `skydive workflows run`: Explicitly unlocks all desktop execution permissions (including app launching, URL opening, shell commands, and workspace file reads) and auto-approves confirmation gates **for that single run only**, while keeping sensitive-region pixel blur & password redaction active and automatically restoring your saved SQLite permissions on exit, error, or `Ctrl+C`.
    - **`skydive permissions show | set <key> <true|false>`**: Inspect or permanently toggle individual desktop permissions right from your terminal (e.g., `skydive permissions set allow_app_launch true`).
  - **Pilot Flight Stats, Instant CLI Snapshots & Wildcard Fun Pack (v0.3.6)**:
    - **`skydive stats [--json]` & `/stats`**: Lifetime SQLite analytics with **Pilot Rank** progression (`Trainee Parachutist` → `Tandem Jumper` → `Solo Skydiver` → `Wing-Suit Ace` → `Stratosphere Legend`), completion rate, total steps, and top model.
    - **`skydive snap [--out <file>] [--blur]`**: 1-command terminal desktop screenshot capture with optional Open Skydive sensitive-region pixel blur baked in.
    - **Surprise Me! Dice, Retro Fanfare & Easter Eggs**: Click the **Dice** icon in the command bar (or run `/surprise`) to roll a fresh desktop prompt idea; enjoy `skydive fortune` (ASCII skydiver + pilot quotes), `skydive roll [NdM]` / `/roll`, `skydive coin` / `/coin`, `/confetti`, `/party` neon shimmer mode, and the classic Konami Code (`↑↑↓↓←→←→BA`) Easter egg!
  - **Authenticated Credential Encryption & Fail-Closed OS Keyring (v0.3.7)**: Replaced custom stream cipher with standard **AES-256-GCM** (`aes-gcm`) authenticated encryption using fresh 96-bit `OsRng` nonces, header AAD binding, zeroized OS-protected 256-bit keys (Windows DPAPI), and strictly fail-closed Linux Freedesktop Secret Service storage (never silently falls back to unprotected local files when no OS keyring is available).
  - **Symlink-Safe Recursive Traversal & Per-Entry Canonical Root Containment (v0.3.8)**: Hardened `safe_list_directory` and `safe_search_in_files` to skip symlinks without dereferencing, canonicalize every discovered entry, enforce allowed-root containment on every resolved path (blocking symlinks and Windows NTFS junctions that point outside allowed roots), and prevent directory traversal cycles.
  - **Bounded Streaming Workspace Reads (v0.3.9)**: Replaced full-file `std::fs::read` in `safe_read_text_file` and `safe_search_in_files` with a bounded `File::open` + `.take(limit + 1)` reader so large files never load into memory beyond their strict byte cap.
  - **Dependency Audit Cleanup, Redirect Credential Protection & Unix File Permissions (v0.3.10)**: Upgraded Vitest to v5.1.2 (eliminating all critical/moderate `npm audit` vulnerabilities — `0 vulnerabilities`), added strict same-origin HTTP redirect enforcement in AI & Voice clients so custom auth headers (`x-api-key`, `api-key`, custom tokens) can never leak across origins or HTTPS→HTTP downgrades, moved Linux transient screenshots/OCR files out of world-readable `/tmp` into private `0700` directories, enforced `0700`/`0600` owner-only permissions on SQLite DB & diagnostic logs on Unix, and expanded secret redaction for GitHub, AWS, Google, and Anthropic tokens.
  - **Shell Completions, Concurrent Local Model Auto-Import & Terminal Session Replay (v0.3.11)**:
    - **`skydive completions <bash|zsh|fish|powershell>`**: Generates ready-to-source tab-completion scripts for PowerShell, Bash, Zsh, and Fish.
    - **`skydive endpoints scan [--import] [--json]`**: Probes local Ollama, LM Studio, vLLM, and llama.cpp servers **concurrently** (4× faster, redirect-disabled) and optionally imports discovered models straight into SQLite in one command.
    - **`skydive history show <id|latest> [--json|--markdown]` & `skydive update-check [--json]`**: Inspect past task timelines by `latest` or short ID prefix, export Markdown/JSON audit reports right from the terminal, and check GitHub Releases manually from CLI.
  - **Safety Profiles, Approval-Gated Workspace Writes, Interactive `skydive chat` REPL & Token Budget Guards (v0.4.0)**:
    - **1-Click Safety Profile Presets (`Strict` / `Balanced` / `Power User`)**: Apply curated guardrail bundles instantly in **Settings → Permissions & Safety** or via `skydive permissions profile <strict|balanced|power>`.
    - **Sandboxed, Approval-Gated Workspace File Writing (`write_text_file`)**: Opt-in `allow_filesystem_write` action strictly confined to configured **Allowed Folder Roots**, rejecting symlinks, parent traversal (`..`), and sensitive filenames (`.env`/`.pem`/`.ssh`), capped at 256 KiB, written atomically, and **always** gated by High-risk user approval.
    - **Interactive Multi-Turn CLI REPL (`skydive chat`)**: Persistent terminal session carrying context across turns with `/help`, `/dry`, `/clear`, `/exit`, `--max-tokens`, and `--dangerously-skip-permissions`.
    - **Per-Task Token Budget Guard (`max_tokens_per_task` / `--max-tokens`)**: Set a hard token cap in Settings or CLI so runs halt cleanly with a budget summary before burning runaway API credits.
    - **Live Activity Timeline Search & 1-Click Copy**: Filter live reasoning/action events in real time and copy visible timeline logs with one click.
  - **Sandboxed File Append & Directory Creation Primitives (v0.4.1)**: Added `safe_create_directory` and `safe_append_text_file` to `fs_tools` with strict allowed-root canonical containment, symlink & traversal rejection, sensitive-path blocks, and 256 KiB cumulative write caps.
  - **Approval-Gated `append_text_file` & `create_directory` Agent Actions (v0.4.2)**: Wired both workspace creation/append actions end-to-end across prompts, JSON parser, interaction resolver, High-risk confirmation gates, and the agent orchestrator.
  - **Full CLI Agent Memory Manager (v0.4.3)**: Added `skydive memory search "<query>"`, `delete <id|prefix>`, `pin`/`unpin`, and `enable`/`disable` with short ID display.
  - **CLI Workflows Authoring & Portability (v0.4.4)**: Added `skydive workflows add`, `delete`, `export [--out <file>]`, and `import <file.json>` for terminal-first macro management.
  - **CLI Redacted Settings & Endpoints Backup/Restore (v0.4.5)**: Added `skydive settings export|import` and `skydive endpoints export|import` with strict secret redaction so portable JSON backups never include API keys or OS credentials.
  - **CLI Encrypted Credential Vault Manager (v0.4.6)**: Added `skydive vault list [--json]`, `add --label ... [--secret-env VAR]`, and `delete <id|prefix|label>` to manage OS-keystore-backed vault entries from the terminal without ever printing stored secrets.
  - **CLI Sequential Batch Runner & History Maintenance (v0.4.7)**: Added `skydive batch <tasks.txt|-> [--stop-on-error]` for running comment-aware multi-task files sequentially, plus `skydive history delete <id|latest>`, `prune --keep <n>`, and `clear --yes`.
  - **CLI Desktop Monitors & Window Control (v0.4.8)**: Added `skydive monitors [--json]`, `skydive windows list [--json]`, `windows focus`, and `windows action <maximize|minimize|restore|snap_left|snap_right|close>` for direct multi-monitor and window management from the terminal.
  - **CLI Clipboard Utilities, Safe HTTP(S) URL Opener & Synced Shell Completions (v0.4.9)**: Added `skydive clipboard get [--redact]`, `clipboard set <text|->`, HTTP(S)-only `skydive open <url>` (blocking `file://`/`javascript:`), and synchronized Bash/Zsh/Fish/PowerShell tab-completions across all v0.4.x commands.
  - **Command Palette Safety Profiles & Live Token Budget Meter (v0.4.10)**: Added 1-click `Safety Profile: Strict / Balanced / Power User` actions to the `Ctrl+P` Command Palette and upgraded the CommandBar token pill into a live `used / budget (%)` meter with automatic warning/danger color thresholds.
  - **GUI Agent Memory Search, Category Filter & JSON Export (v0.4.11)**: Added real-time keyword search, category filtering with match count badge, and 1-click portable JSON export to **Settings → Agent Memory**.
  - **Release Notifier Verification, Docs Sync & Full Suite Audit (v0.4.12)**: Added automated Vitest coverage for the Discord release announcement builder (verifying `@everyone` mentions, changelog extraction, Windows/Linux asset URLs, and zero hardcoded webhooks), refreshed README download links to `0.4.12`, and verified the full frontend + Rust unit & integration test suites with 0 npm audit vulnerabilities.
  - **Live Cost Estimation & Spend Guards, Sandboxed File Discovery/Organizer & CLI Watch Mode (v0.5.0)**:
    - **Real-Time Cost Estimation & Per-Task USD Spend Budget Guards**: Configure optional Input & Output `$/1M tokens` pricing per endpoint in **Settings → AI Endpoints** or via `skydive endpoints pricing <id> --input <$/1M> --output <$/1M>`; monitor live spend with color-coded ≥80%/≥100% warning pills in the CommandBar; and enforce hard per-task USD spend caps (`max_cost_usd_per_task` / `--max-cost <usd>`) so tasks stop cleanly before overspending.
    - **Sandboxed Workspace File Organizer (`find_files` & `move_or_rename_path`)**: Symlink-safe glob/extension file discovery (`find_files`, read-only under `allow_filesystem_read`) paired with High-risk approval-gated `move_or_rename_path` strictly confined to configured **Allowed Folder Roots** (blocking symlinks, `..` traversal, `.env`/`.ssh`/key files, root moves, and accidental overwrites) — enabling clean natural-language folder organization.
    - **Recurring Terminal Watch Loop (`skydive watch`)**: Run periodic desktop checks with `skydive watch --interval <sec> "<instruction>" [--max-runs <n>] [--max-cost <usd>] [--dry-run]`, with graceful `Ctrl+C` shutdown and full shell completions sync.
    - **GUI History Analytics Bar & Inline `/profile` / `/cost` Commands**: Live **Pilot Rank**, completion rate, and step telemetry banner right inside the Activity Panel History tab, plus instant `/profile <strict|balanced|power>` and `/cost` inline slash commands.
  - **Sandboxed `file_info` & `copy_file` Workspace Primitives (v0.5.1)**: Added `safe_file_info` (read-only metadata + text line count) and `safe_copy_file` (root-contained, symlink-safe, sensitive-path-blocked, 25 MiB capped file copy) to `fs_tools`.
  - **Approval-Gated `file_info` & `copy_file` Agent Actions (v0.5.2)**: Wired read-only `file_info` (`allow_filesystem_read`) and High-risk approval-gated `copy_file` (`allow_filesystem_write`) end-to-end across prompts, parser, interaction, safety, and the agent loop.
  - **CLI Sandboxed Workspace Inspection (`skydive fs`) (v0.5.3)**: Added `skydive fs list`, `read`, `find`, `search`, and `info` reusing Open Skydive's symlink-safe, allowed-root-contained, secret-redacting workspace tools right from the terminal.
  - **CLI Diagnostic Log Tailer & Markdown Doctor Report (v0.5.4)**: Added `skydive logs [--level <lvl>] [--limit <n>] [--json]`, `skydive logs clear`, and `skydive doctor --markdown` for copy-pasteable bug-report diagnostics.
  - **CLI Remote Model Discovery, Endpoint Cloning & Custom Headers (v0.5.5)**: Added `skydive endpoints models [id] [--json]`, `endpoints duplicate <id>` (securely cloning OS credentials without exposing secrets), and `endpoints header <id> <name> <value> | --remove <name>`.
  - **CLI History Search & Portable CSV / Markdown / JSON Export (v0.5.6)**: Added `skydive history search "<query>" [--status <st>]` and `skydive history export [--format csv|json|markdown] [--out <file>]` with RFC-4180 CSV escaping and formula-injection neutralization.
  - **CLI Config Manager & Allowed Folder Roots Control (v0.5.7)**: Added `skydive config show [--json]`, `config set <key> <value>` (steps, token/USD caps, theme, dry-run, custom instructions), and `config roots list|add|remove|clear` for terminal-first workspace sandboxing.
  - **CLI Workflow Inspector & Curated Starter Seeder (v0.5.8)**: Added `skydive workflows show <name|id> [--json]` (extracting declared `{{variables}}`) and idempotent `skydive workflows seed` to populate 6 ready-to-run desktop productivity workflows.
  - **Synced Shell Completions & JSON Version Output (v0.5.9)**: Added `skydive version --json` and synchronized Bash, Zsh, Fish, and PowerShell completions across all v0.5.x CLI commands (`fs`, `logs`, `config`, `watch`, `endpoints`, `history`, `workflows`).
  - **1-Click Model Pricing Presets in Endpoint Manager (v0.5.10)**: Added quick-fill pricing preset buttons (`Local / Free`, `GPT-4o`, `GPT-4o-mini`, `Claude Sonnet`, `Gemini Flash`) right inside **Settings → AI Endpoints** for instant live USD spend tracking.
  - **Command Palette Cost Budget Presets & Activity Panel Live Spend Badge (v0.5.11)**: Added `Cost Budget Cap: $0.25 / $1.00 / Unlimited` entries to the `Ctrl+P` Command Palette and a live `Est. Spend` telemetry pill inside the Activity Panel.
  - **v0.5.x Consolidation, Notifier Sync & Full Suite Audit (v0.5.12)**: Synchronized Discord release notifier tests and README download links to `0.5.12` and verified the complete 125-test frontend + Rust unit & integration suite with 0 npm audit vulnerabilities.
  - **Automatic Pre-Mutation Workspace Backups, 1-Click Rollback, Reversible Safe Delete & Structured Step Checkpoints (v0.6.0)**:
    - **Automatic Pre-Write / Pre-Delete Backup Snapshots & 1-Click Rollback**: Before overwriting, appending to, or removing any existing workspace file inside Allowed Folder Roots, Open Skydive automatically saves a local backup snapshot under `app_data_dir/backups/` and records it in SQLite (`file_backups`). Roll back any change atomically in 1 click inside **Settings → Privacy & Backups** or via `skydive backups list | restore <id|prefix> | delete <id|prefix>`.
    - **Reversible Workspace File Removal (`archive_delete_file`)**: High-risk approval-gated workspace file deletion strictly confined to Allowed Folder Roots that **always** commits a recoverable backup snapshot before removing the file, rejecting symlinks, directories, `..` traversal, and sensitive files (`.env`/`.ssh`/keys).
    - **Structured Per-Step Task Checkpoints (`task_checkpoints`)**: Automatically persists step-by-step checkpoints (step #, active window, reasoning summary, action count, cumulative tokens, and estimated USD spend) in SQLite — inspectable right inside **Activity Panel → History** or via `skydive history checkpoints <id|latest> [--json]`.
  - **Sandboxed File Diff & Streaming SHA-256 Checksum Primitives (v0.6.1)**: Added pure-Rust FIPS 180-4 streaming `safe_file_checksum`, secret-redacted `safe_file_diff`, and `safe_diff_backup_against_current` in `fs_tools`.
  - **Read-Only `file_diff` & `file_checksum` Agent Actions (v0.6.2)**: Wired both integrity and line-diff inspection tools end-to-end across prompts, parser, interaction, safety (`allow_filesystem_read`), and the agent loop.
  - **CLI File Checksum, Workspace Diff & Pre-Rollback Backup Diff (v0.6.3)**: Added `skydive fs hash <file>`, `skydive fs diff <a> <b>`, and `skydive backups diff <id|prefix>` to preview secret-redacted line differences before restoring any backup.
  - **CLI Backup Retention Pruning & Cleanup (v0.6.4)**: Added `skydive backups prune --keep <n>` and confirmation-gated `skydive backups clear --yes` backed by SQLite retention helpers that also clean up on-disk `.bak` snapshots.
  - **CLI Health Check & Environment Inspector (v0.6.5)**: Added `skydive doctor --check` (returns exit code `2` with actionable remediation hints when endpoints or capture backends are missing) and `skydive env [--json]` to inspect resolved data, database, log, and backup disk footprint with zero secrets.
  - **CLI Redacted Audit Bundle Export (v0.6.6)**: Added `skydive audit export [--out <file>] [--limit <n>]` producing a portable JSON bundle of sanitized settings, endpoints, sessions, step checkpoints, and backup metadata with strict API key, sensitive header, and bearer-token redaction.
  - **CLI Memory JSON Export & Import (v0.6.7)**: Added `skydive memory export [--out <file>]` and `skydive memory import <file.json>` fully compatible with Open Skydive's GUI Memory Manager JSON format.
  - **CLI Per-Command Topic Help & Synced Shell Completions (v0.6.8)**: Added focused `skydive help <topic>` reference pages across all 19 command groups and synchronized Bash, Zsh, Fish, and PowerShell completions for `env`, `audit`, `doctor --check`, `fs hash|diff`, `backups diff|prune|clear`, and `memory export|import`.
  - **GUI Agent Memory 1-Click JSON Import (v0.6.9)**: Added portable **Import JSON** right beside **Export JSON** in **Settings → Agent Memory**, seamlessly compatible with `skydive memory export` backups.
  - **GUI Workspace Backup Diff Preview & Retention Prune Controls (v0.6.10)**: Added inline secret-redacted **Diff** preview toggles per backup snapshot and a 1-click **Prune (Keep 10)** button in **Settings → Privacy & Backups**, backed by new `diff_file_backup` and `prune_file_backups` Tauri IPC commands.
  - **v0.6.x Consolidation, Discord Notifier Sync & Full Suite Audit (v0.6.11)**: Synchronized Discord release notifier tests and README Windows/Linux download links to `0.6.11`, verified zero npm audit vulnerabilities, and validated the full 140-test frontend + Rust unit & integration test suite.
  - **Optional On-Demand Local Vision LLM Integration via `llama.cpp` (v0.7.0)**:
    - **100% Opt-In & Zero-Bloat Installer**: Default installers remain lightweight with zero bundled binaries or GGUF models; existing users who skip local setup experience zero behavior change.
    - **Hardware Detection & Memory-Aware Vision Model Recommender**: Detects OS/arch (`Windows x64` & `Linux x64`), system RAM, discrete NVIDIA/CUDA & Vulkan GPUs (never conflating integrated/shared memory with dedicated VRAM), selects `CUDA → Vulkan → CPU` with manual override, and recommends paired GGUF + `--mmproj` vision tiers (`Qwen3.5-4B`, `Qwen3.5-9B Q4`, `Qwen3.5-27B Q4`, `Qwen4-35B-A3B`) with KV-cache & OS memory warnings.
    - **Verified On-Demand Downloads & Localhost-Only Managed `llama-server`**: Downloads official `llama.cpp` releases and Hugging Face GGUF + matching `--mmproj` projectors (with configurable mirror URL, resumable HTTP Range support, SHA-256 verification, zip/tar-slip protection, progress bars, and cancellation cleanup) into `app_data_dir/local_llm/`. Launches `llama-server` strictly bound to `127.0.0.1`, registers it through Open Skydive's existing OpenAI-compatible endpoint adapter, and cleans up child processes on stop or app exit.
    - **Quick Start, Settings Console & `skydive local` CLI**: Opt-in `Use Local Model (auto-install llama.cpp)` in Quick Start, full controls + granular uninstall in **Settings → AI Endpoints → Local Model**, and `skydive local status|install|start|stop|uninstall` (preserving `skydive endpoints scan --import`).
  - **Pure-Rust `eframe`/`egui` Native Desktop GUI Foundation (v0.7.1)**: Introduced the zero-WebView, zero-Node pure-Rust GUI architecture (`src-tauri/src/gui/`) with `AppCore`, `NativeEventSink`, Windows 11 Fluent Dark/Light theming, endpoint selector header, Quick Start local-model banner, and the `open-skydive-gui` native binary.
  - **Pure-Rust Command Bar, Inline `/slash` Commands & Activity/History Panel (v0.7.2)**: Ported the full Command Bar (prompt recall, `/slash` commands, Multi-Task Queue, Dry-Run/Step-by-Step, live token & USD spend meters) and Activity/History Panel (interactive Confirmation Gates with payload preview, Vault credential fill, timeline filters/search/copy, Pilot Rank banner, and SQLite step checkpoints) into native `egui`.
  - **Pure-Rust Live Desktop Visualizer, GPU Frame Decoding & Filmstrip Scrubber (v0.7.3)**: Added native `egui` desktop preview (`visualizer.rs`) decoding captured PNG/JPEG frames into GPU textures with Privacy Blur shield, live UIA bounding-box + target crosshair overlays, click-to-insert physical coordinates, Step Frame Filmstrip Scrubber, and searchable UIA/OCR/Windows inspectors.
  - **Pure-Rust AI Endpoints Manager & Local Model (`llama.cpp`) Settings Console (v0.7.4)**: Ported the complete AI Endpoints Manager (provider templates, OS API keys, pricing presets, `/models` fetch, local scan, connection/vision tests, redacted JSON export/import) and Local Model (`llama.cpp`) console (hardware/VRAM inspection, model tiers with memory warnings, explicit download confirmation, progress bar, cancel, server controls, granular confirmed uninstall) into native `egui`.
  - **Complete Pure-Rust Settings Suite — Permissions, Memory, Vault, Backups & Diagnostics (v0.7.5)**: Ported all remaining Settings sections (`settings_view.rs`) into native `egui`: Permissions & 1-click Safety Profiles, Local Persistent Agent Memory with clipboard JSON transfer, OS Encrypted Credential Vault, General/Agent budgets & failover, Capture/OCR/SoM tuning, Privacy & Workspace File Backups (inline secret-redacted Diff, 1-click Restore, Prune), and Diagnostics (CLI PATH installer, backend readiness matrix, redacted live logs).
  - **Pure-Rust Workflows Library, `Ctrl+P` Command Palette, Always-on-Top Mini Bar & Win32 Global Stop Hotkey (v0.7.6)**: Added native `egui` Workflows Library (`modals.rs`) with `{{var}}` template fill, starter seeding, and JSON clipboard transfer; instant `Ctrl+P` Command Palette across workflows, endpoints, safety profiles, cost caps, and local `llama.cpp` server controls; native Always-on-Top Mini Command Bar viewport mode; and a zero-Tauri Win32 `RegisterHotKey` Global Emergency Stop listener (`hotkeys.rs`).
  - **Primary GUI Cutover & Complete Tauri Removal (v0.7.7)**: Cut over the primary `open-skydive` binary directly to the pure-Rust `eframe`/`egui` GUI, extracted pure-Rust `update.rs`, and stripped all Tauri/WebView2/WebKitGTK/wry/tao crates, `commands/mod.rs`, `build.rs`, `tauri.conf.json`, and `capabilities/`.
  - **Root Pure-Rust Repository Promotion & Pure-Rust Discord Notifiers (v0.7.8)**: Promoted the Cargo crate (`Cargo.toml`, `src/`, `tests/`, `icons/`, `packaging/`) directly to the repository root, removed all Node.js/npm/React/TypeScript/Vite files, and added pure-Rust `skydive release-notify` & `skydive pr-notify` (`src/notify.rs`) with full unit test coverage and zero hardcoded webhook URLs.
  - **100% Pure-Rust Cross-Platform CI & Native Packaging (v0.7.9)**: Rewrote GitHub Actions (`windows-ci.yml` & `discord-pr-notify.yml`) with zero Node.js, zero npm, and zero WebKitGTK/GTK3 dependencies; added standalone Windows NSIS installer (`packaging/windows/installer.nsi` bundling GUI + CLI + safe PATH registration) and native Linux `.deb` builder (`packaging/linux/build-deb.sh`).
  - **100% Pure-Rust Documentation Rewrite & Final Release Audit (v0.7.10)**: Completed the `v0.7.1–v0.7.10` pure-Rust migration with refreshed Pure-Rust architecture & build guides (`README.md`, `docs/ARCHITECTURE.md`, `docs/BUILDING.md`), updated `0.7.10` Windows & Linux download links, verified zero Tauri/Node/WebView/zbus dependencies in `Cargo.lock`, and passed the full 150-test Rust unit & integration test suite + CLI smoke audit.
  - **Pure-Rust Custom Self-Extracting Installer Engine (`open-skydive-setup`) (v0.7.11)**: Built Open Skydive's own pure-Rust single-file installer engine (`src/installer/`) with trailing `SKYDINST` SHA-256-verified deflate payloads, zip-slip defense, transactional atomic staging & rollback, upgrade detection, receipt-bounded uninstallation, and `--pack`/`--verify`/`--install --silent`/`--uninstall` CLI modes.
  - **Pure-Rust Fluent `egui` Installer Wizard GUI (v0.7.12)**: Added the native 5-step Windows 11 Fluent Dark/Light installer wizard (`src/installer/gui.rs`) with embedded Open Skydive logo, SHA-256 verification badge, upgrade detection, embedded MIT license acceptance, disk space readout, component checkboxes, animated background install progress & live log viewer, and launch-on-finish.
  - **Native OS Installer Integration — Win32 COM `.lnk` Shortcuts, Registry, Process Guard & Linux XDG (v0.7.13)**: Added `src/installer/platform.rs` with zero-shell native Win32 COM (`IShellLinkW`/`IPersistFile`) Start Menu & Desktop shortcuts, Windows Add/Remove Programs (`HKCU\...\Uninstall\OpenSkydive`) registration & previous-install discovery, running-process lock detection with 1-click "Close Running App & Retry" (`--force-close`), Windows post-exit self-delete scheduling, and Linux XDG `.desktop` + icon installation.
  - **Built-in Pure-Rust Uninstaller, SHA-256 Integrity Verifier & Repair/Modify Mode (v0.7.14)**: Added interactive Maintenance & Uninstall GUI mode (auto-launched by `Uninstall.exe` or `--uninstall`) with 1-click SHA-256 integrity verification (`--check-install`), in-place PATH/shortcut modification, Repair/Reinstall, and safe opt-in user-data removal (preserving SQLite history & local models by default).
  - **Installer UX Polish, Hardware Readiness Preview, Native Window Icon & Enterprise `--log` Transcripts (v0.7.15)**: Added non-blocking hardware & local-LLM readiness preview on the Welcome screen, native taskbar/window icon embedding, keyboard navigation (`Enter`/`Esc` with cancel guard), Copy Error & Log, Open Install Folder, and unattended `--log <file>` timestamped transcript logging.
  - **CI Cutover to 100% Pure-Rust Custom Installer, NSIS Retirement & End-to-End Audit (v0.7.16)**: Replaced NSIS (`makensis`) completely with `open-skydive-setup --pack` in Windows & Linux GitHub Actions with live `--verify` → `--install --silent` → `--check-install` → `--uninstall --silent` CI smoke tests, updated Discord release download embeds and docs to `0.7.16`, and verified the packed self-extracting installer end-to-end on Windows.
  - **Native Intel macOS (`x86_64-apple-darwin`) Edition (v0.8.0)**:
    - **Native macOS Desktop Engine**: Built-in `screencapture` multi-monitor Retina screen capture (`system_profiler SPDisplaysDataType`), native CoreGraphics JXA + optional `cliclick` mouse/drag/scroll, System Events keyboard & `Cmd` shortcuts, AppleScript window focus/maximize/minimize/snap/close, `pbcopy`/`pbpaste` clipboard, `open` HTTP(S) browser & app launching, optional Homebrew `tesseract` OCR, and macOS-aware agent prompts.
    - **Fail-Closed macOS Keychain Storage**: Stores API keys and Credential Vault secrets strictly in macOS Keychain (`/usr/bin/security -i` with `-X <hex>` over stdin so secrets never appear in `ps` process arguments).
    - **Intel macOS Local LLM (`llama.cpp`) & Packaging**: Added `PlatformTarget::MacosX64` (`macos-x64` release selection, `sysctl hw.memsize` RAM & `system_profiler` GPU detection), macOS Pure-Rust Custom Installer (`open-skydive-0.8.0-macos-x64-setup`) creating `~/Applications/Open Skydive.app`, standalone `.app` bundle (`Open-Skydive_0.8.0_macos-x64.tar.gz`), and native `macos-15-intel` GitHub Actions CI & release publishing.
  - **All Currently Supported macOS Versions (macOS 14 Sonoma, 15 Sequoia & 26 Tahoe — Apple Silicon `arm64` + Intel `x64`) & Cross-Platform CI Fixes (v0.8.1)**:
    - **Apple Silicon (`aarch64-apple-darwin`) + Intel (`x86_64-apple-darwin`) Builds**: Targets `MACOSX_DEPLOYMENT_TARGET=14.0` (`LSMinimumSystemVersion=14.0`) across all currently supported macOS releases (macOS 14 Sonoma, 15 Sequoia, and 26 Tahoe), with native CI test & build jobs on `macos-15` (Apple Silicon), `macos-15-intel` (Intel), and `macos-26` (macOS 26 Tahoe runtime verification).
    - **Apple Silicon `llama.cpp` & macOS Process Management**: Added `PlatformTarget::MacosArm64` (`macos-arm64` binary selector), native macOS `ps`/`kill` managed `llama-server` lifecycle verification (`process.rs`), and `"cmd"`/`"command"`/`"option"` key parsing in `parse_virtual_key`.
    - **Cross-Platform Installer Test Fix**: Made `validate_install_dir` reject bare Windows drive roots and `\` traversal segments identically on Unix/macOS/Windows, resolving the Linux/macOS CI test failure.
  - **macOS 27 Apple Silicon Native Support, AMFI-Signed Installer Bundles & Cross-Platform CI Reliability (v0.8.2)**:
    - **macOS 27 Apple Silicon (`xcode-27` / `aarch64-apple-darwin`)**: Added full native build, runtime test verification, and release packaging on **macOS 27 Apple Silicon** (building universal `MACOSX_DEPLOYMENT_TARGET=14.0` arm64 binaries spanning macOS 14 Sonoma, 15 Sequoia, 26 Tahoe, and 27) alongside macOS 26 Tahoe runtime verification and macOS 14–26 Intel x64 support.
    - **Apple Silicon AMFI-Compliant Signed Installer Bundles (`Open Skydive Installer.app`)**: Introduced standalone SHA-256-verified `.skydinst` payload containers (`--pack-payload` → `Contents/Resources/installer-payload.skydinst`) and automatic ad-hoc `codesign --force --deep --sign -` signing for both `Open Skydive.app` and `Open Skydive Installer.app`, preventing Apple Silicon Mach-O signature invalidation (`SIGKILL`) on macOS 14–27.
    - **CI Test & Process Lifecycle Fixes**: Fixed the mocked `llama.cpp` release integration test to serve `macos-arm64` and `macos-x64` archives, eliminated Unix zombie-process race conditions in `is_managed_process_alive` / `stop_sync` (`process.rs`), and added structured CI error annotations across all 5 runners.
  - **Built-in SHA-256 Verified Updater, Video Streaming Model Support, 1-Click Local Model Management & Transactional Move Safety (v0.8.3)**:
    - **Built-in Cross-Platform Self-Updater (`src/update.rs`, GUI & `skydive update`)**: Automatically detects the right official release package for Windows x64, Linux x64, macOS Apple Silicon (`arm64`), or macOS Intel (`x64`), streams downloads with progress & cancel controls, strictly verifies `SHA256SUMS.txt` and embedded `SKYDINST` payload integrity (failing closed on mismatch), and launches the verified installer directly from the GUI header/Diagnostics panel or via `skydive update check|download|apply`.
    - **Video Streaming Model Engine (`src/perception/video_stream.rs`)**: Adds opt-in continuous motion-filtered temporal desktop streaming (`0.25–4.0 fps`, dHash motion gating to skip static frames, Privacy Blur & blocked-window shielded) with dual packaging modes — **Temporal Multi-Frame Stream** (ordered chronological frames across OpenAI, Responses, Anthropic, Gemini, and local Qwen3.5-VL/Qwen4-VL) and **Storyboard Contact Sheet** (single stitched JPEG grid for 1-image models) — controllable via the header `Video Stream` toggle, `/stream`, Settings → Capture, Endpoints capability flags, and `skydive config set video_stream_*`.
    - **1-Click Local Model Management (`llama.cpp`)**: Adds **1-Click Setup & Start** (confirmed auto-select of hardware top pick + binary/model/mmproj download + localhost server start + default endpoint activation), per-model **1-Click Switch & Start**, **Restart**, and **1-Click Health Check** in both the GUI (`Local AI` header button, Local Model Console, `Ctrl+P` Command Palette) and CLI (`skydive local quickstart --yes`, `skydive local use <model>`, `skydive local health`).
    - **Transactional Move/Rename Overwrite Protection (PR #8)**: Prevents data loss in `safe_move_or_rename_path` (`src/perception/fs_tools.rs`) by rejecting canonicalized same-path self-moves before any overwrite and staging overwritten destinations to a sibling rollback backup until `rename` succeeds.
    - **Complete Windows Release Staging Fix**: Fixed PowerShell GUI-subsystem synchronous invocation (`Start-Process -Wait -PassThru`) in Windows CI so portable `open-skydive-*-windows-x64.exe` and `skydive-*-windows-x64.exe` binaries always ship alongside `Open-Skydive_*_x64-setup.exe`.
  - **Android Core Target, Keystore Bridge & Platform Layer (v0.8.4)**: Gated desktop `eframe` dependencies off Android targets (`aarch64-linux-android` & `x86_64-linux-android`), added Android/Termux data-directory resolution (`OPEN_SKYDIVE_DATA_DIR`), `probe_platform_tools()` Android backend readiness checks, fail-closed `AndroidKeystoreMasterKeyProvider` AES-256-GCM credential storage, and Android-aware agent prompts.
  - **Native Android Perception Engine — Display DPI, `screencap`, `uiautomator` XML & Window Focus (v0.8.5)**: Added `parse_android_wm_display` (`wm size`/`wm density`), stdout-streaming `screencap -p` PNG screen capture, `parse_android_uiautomator_xml` Accessibility/UIAutomator XML tree inspection with automatic `password="true"` redaction, and `parse_android_dumpsys_focus` foreground activity detection.
  - **Native Android Touch, Gesture, Keyboard, Clipboard & App/URL Interaction Engine (v0.8.6)**: Added Android `to_android_keycode` (`Home`/`Back`/`Recents`/`Volume`/alphanumeric), `escape_android_input_text`, directional touch-scroll swipes, `/system/bin/input` tap/long-press/swipe/text/keyevent/keycombination execution, `termux-clipboard` support, `/system/bin/am start` safe HTTP(S) URL opening, and `monkey`/`am start -n` Android package launching.
  - **Android Hardware Detection, Local `llama.cpp` ARM64/x86_64 & Self-Updater Targets (v0.8.7)**: Added `PlatformTarget::AndroidArm64` and `PlatformTarget::AndroidX64`, Android `/proc/meminfo` & unified-memory Vulkan detection, Android `llama.cpp` release asset matching and `/proc` managed child lifecycle, plus SHA-256 self-updater asset matching for Android APKs and Termux packages.
  - **Native Android App Project & Zero-Gradle APK + Termux Packagers (v0.8.8)**: Added `packaging/android/` with a pure Android SDK `MainActivity` (hardware-backed Android Keystore AES-256-GCM master-key bridge, native dark command bar, emergency Stop, endpoint editor, live streaming output console), `SkydiveAccessibilityService` (password-redacted XML tree & gesture dispatch), zero-Gradle `build-apk.sh` (`aapt2`/`javac`/`d8`/`zipalign`/`apksigner`), and `build-termux.sh` packager.
  - **Android NDK/APK Cross-Compilation CI Job, Termux OCR & Discord Release Notifications (v0.8.9)**: Added the `android-build` GitHub Actions job cross-compiling `aarch64-linux-android` and `x86_64-linux-android` pure-Rust binaries via Android NDK LLVM, building & signing `Open-Skydive_<ver>_android.apk` + `open-skydive-<ver>-android-arm64-termux.tar.gz`, attaching Android assets to GitHub Releases & `SHA256SUMS.txt`, enabling optional Android `tesseract` OCR, and updating `skydive release-notify` Discord embeds with Android downloads.
  - **Android ADB Bridge CLI (`skydive android`), Complete Android Guide & Full Suite Audit (v0.8.10)**: Added `skydive android devices|screenshot|ui|tap|swipe|key|install-apk` (with `--serial`, `--json`, password-redacted `uiautomator` XML parsing, and synced Bash/Zsh/Fish/PowerShell completions), authored [docs/ANDROID.md](docs/ANDROID.md), refreshed Windows/Linux/macOS/Android docs to `v0.8.10`, and verified the full workspace unit & mocked integration test suite.

- **Native Windows Desktop Perception & Interaction**
  - High-DPI per-monitor-v2 aware screen capture with multi-monitor support and configurable resolution/JPEG/PNG quality.
  - **Windows UI Automation (UIA)** semantic tree inspection and pattern execution (`InvokePattern`, `ValuePattern`) with automatic password field redaction.
  - Native **Windows 10/11 WinRT OCR** (`Windows.Media.Ocr`) fallback with zero external binaries.
  - Smooth, cancellable Win32 `SendInput` mouse movement, clicking, dragging, scrolling, full Unicode text typing, keyboard shortcuts, and window switching.
  - Perceptual difference hashing (dHash) to detect unchanged screens and avoid wasteful model calls.

- **Safety & User Control First**
  - Configurable **Global Emergency Stop shortcut** (default `Ctrl+Shift+X`) plus `Esc` in-app and prominent red Stop button for instant cancellation.
  - Live **Pause / Resume** controls.
  - Strict separation between **Observation Permissions** and **Execution Permissions**.
  - **Confirmation Gate** before consequential actions (Send, Submit, Delete, Shift+Delete, Purchase, App Launch, sensitive windows like terminals/email/banking).
  - Sensitive window privacy blocklist (e.g., password managers withheld from capture by default).
  - **Sensitive Info Blur & Redaction (v0.1.1):** Automatic pixel-blur of detected password fields, API keys, tokens, and card numbers inside captured screenshots before preview/AI upload; frosted HUD overlay privacy masks; auto-masked & log-redacted clarification inputs for passwords/secrets; and a 1-click **Privacy Blur** mode in the header for screen sharing or recording.
  - Prompt-injection framing (`<untrusted_screen_observation>`) and on-screen injection pattern detection.
  - Shell/script execution disabled by default and always gated by explicit per-action approval.

- **Polished Windows 11 Fluent UI & Visual HUD**
  - Floating natural-language command bar with live status indicator and streaming model output.
  - Real-time Activity & Reasoning panel with plan checklist, approval cards, clarification prompts, and local SQLite task history.
  - Live Desktop Perception preview with highlighted UIA boxes, OCR inspector, and optional click-through transparent desktop HUD overlay.
  - Dark, Light, and System themes.

- **Modular Voice Interaction**
  - Push-to-Talk and Voice Activity Detection (VAD) modes with real microphone selection and level meter.
  - Speech-to-Text via WebView Speech Recognition or custom OpenAI-compatible `/audio/transcriptions` (e.g., Whisper / local `whisper.cpp`).
  - Optional Text-to-Speech via native Windows Speech Synthesis or custom `/audio/speech`, with instant voice interruption.

---

## Quick Start

### Installation (Windows x64, Linux x64, macOS 14–27 & Android ARM64/x86_64)

#### Windows 10/11 x64 (Pure-Rust Custom Installer, GUI + `skydive` CLI)
1. Download `Open-Skydive_0.8.10_x64-setup.exe` (our 100% Pure-Rust Fluent self-extracting installer bundling GUI + CLI + SHA-256 verification + built-in Uninstaller/Repair + optional PATH setup), `open-skydive-0.8.10-windows-x64.exe` (portable GUI), or `skydive-0.8.10-windows-x64.exe` (standalone CLI) from [GitHub Releases](https://github.com/Jihoo125/skydive/releases).
2. Run `Open-Skydive_0.8.10_x64-setup.exe` (or deploy silently with `--install --silent --add-to-path --log install.log`) — no administrator/UAC elevation required. Toggle PATH anytime inside **Settings → Logs & Diagnostics**, via `Uninstall.exe`, or via `skydive path install` / `skydive path uninstall`.
3. Open a new terminal and verify with `skydive doctor`, check/install future updates with `skydive update check` / `skydive update apply --yes`, or launch **Open Skydive** and configure **Settings → AI Endpoints** (or choose the optional **1-Click Local Model** setup in Quick Start).

#### macOS 14 Sonoma / 15 Sequoia / 26 Tahoe / 27 (Apple Silicon `arm64`) & macOS 14–26 (Intel `x64`)
1. Download for your Mac from [GitHub Releases](https://github.com/Jihoo125/skydive/releases):
   - **Apple Silicon (M1–M4+, macOS 14/15/26/27)**: `Open-Skydive_0.8.10_macos-arm64-installer.tar.gz` (signed `Open Skydive Installer.app` with Pure-Rust Fluent GUI + CLI + PATH setup), `Open-Skydive_0.8.10_macos-arm64.tar.gz` (standalone signed `Open Skydive.app`), or standalone `skydive-0.8.10-macos-arm64`.
   - **Intel Mac (`x86_64`, macOS 14/15/26)**: `Open-Skydive_0.8.10_macos-x64-installer.tar.gz` (signed `Open Skydive Installer.app`), `Open-Skydive_0.8.10_macos-x64.tar.gz` (standalone signed `Open Skydive.app`), or standalone `skydive-0.8.10-macos-x64`.
2. Extract and run the signed installer (e.g. Apple Silicon):
   ```bash
   tar -xzf Open-Skydive_0.8.10_macos-arm64-installer.tar.gz
   open "Open Skydive Installer.app"
   ```
   *(Optional Homebrew helpers for faster mouse clicks & local OCR: `brew install cliclick tesseract`.)*
3. Grant **Screen Recording** and **Accessibility** permissions in **System Settings → Privacy & Security** when prompted, then run `skydive doctor` or launch **Open Skydive** from `~/Applications`!

#### Linux x64 (Pure-Rust Custom Installer, `.deb` & Standalone GUI + `skydive` CLI)
1. Download `open-skydive-0.8.10-linux-x64-setup` (pure-Rust Fluent self-extracting installer), `open-skydive_0.8.10_amd64.deb`, `open-skydive-0.8.10-linux-x64`, or `skydive-0.8.10-linux-x64` from [GitHub Releases](https://github.com/Jihoo125/skydive/releases).
2. Install desktop helper packages for full screen capture, input, OCR, and keyring support:
   ```bash
   # X11 (Ubuntu / Debian)
   sudo apt install scrot xdotool wmctrl xclip tesseract-ocr libsecret-tools gnome-keyring

   # Wayland (Ubuntu / Debian)
   sudo apt install grim wl-clipboard wtype ydotool wlr-randr tesseract-ocr libsecret-tools gnome-keyring
   ```
3. Run `chmod +x open-skydive-0.8.10-linux-x64-setup && ./open-skydive-0.8.10-linux-x64-setup` (user-local install with XDG `.desktop` + PATH) or install the `.deb` package (`sudo apt install ./open-skydive_0.8.10_amd64.deb`), then run `skydive doctor` or `open-skydive`!

#### Android 8–16 (Universal Signed APK — ARM64 & x86_64 — & Termux CLI)
1. Download `Open-Skydive_0.8.10_android.apk` (universal ARM64 + x86_64 APK with native dark UI, Accessibility Service, and hardware Android Keystore encryption), `open-skydive-0.8.10-android-arm64-termux.tar.gz` (Termux CLI installer), or standalone `skydive-0.8.10-android-arm64` / `skydive-0.8.10-android-x64` from [GitHub Releases](https://github.com/Jihoo125/skydive/releases).
2. Install directly on your Android device or push over USB/ADB from desktop:
   ```bash
   skydive android install-apk Open-Skydive_0.8.10_android.apk
   skydive android devices
   ```
3. See [docs/ANDROID.md](docs/ANDROID.md) for Accessibility Service setup, Termux installation, ADB companion commands, and building APKs from source.

### Example Custom Endpoint Configuration

| Field | Example (Custom Cloud) | Example (Local Ollama) |
|---|---|---|
| Display Name | `My Vision Model` | `Local Qwen2.5-VL` |
| Base URL | `https://api.example.com/v1` | `http://localhost:11434/v1` |
| API Path | `/chat/completions` | `/chat/completions` |
| Model ID | `my-vision-model` | `qwen2.5vl:7b` |
| Protocol | `OpenAI Chat Completions API` | `OpenAI Chat Completions API` |
| API Key | User-provided secret (Windows Credential Manager) | *(optional)* |

See [docs/API_PROVIDERS.md](docs/API_PROVIDERS.md) for Responses API, LM Studio, vLLM, custom headers, and capability settings.

---

## Building & Testing From Source (100% Pure Rust)

Prerequisites: Rust stable (`1.78+`) — zero Node.js, zero npm, zero WebView2/WebKitGTK!
- **Windows x64**: Visual Studio Build Tools (C++ workload + Windows 10/11 SDK) + optional NSIS (`makensis`) for installer packaging.
- **Linux x64**: `build-essential pkg-config libssl-dev libxdo-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libgl1-mesa-dev dpkg-dev`.

```powershell
# 1. Run all Rust unit + mocked HTTP/SSE integration tests (requires no API keys)
.\scripts\with-msvc.ps1 cargo test --workspace

# 2. Launch the pure-Rust egui desktop GUI
.\scripts\with-msvc.ps1 cargo run --bin open-skydive

# 3. Run the skydive CLI directly
.\scripts\with-msvc.ps1 cargo run --bin skydive -- doctor

# 4. Build optimized release GUI + CLI binaries
.\scripts\with-msvc.ps1 cargo build --release --bins
```

Full Windows & Linux packaging instructions live in [docs/BUILDING.md](docs/BUILDING.md).

---

## Community

Join the Open Skydive Discord server for release updates, setup help, and feature discussion:

- **[Join the Open Skydive Discord](https://discord.gg/HvtgTzGvCg)**

---

## Documentation

- [Architecture Overview](docs/ARCHITECTURE.md)
- [Android Installation & Build Guide](docs/ANDROID.md)
- [AI Providers & Custom Endpoints Guide](docs/API_PROVIDERS.md)
- [Building & Packaging Guide](docs/BUILDING.md)
- [Troubleshooting Guide](docs/TROUBLESHOOTING.md)
- [Security Policy & Threat Model](SECURITY.md)
- [Contributing Guide](CONTRIBUTING.md)
- [Code of Conduct](CODE_OF_CONDUCT.md)

---

## License & Contact

Open Skydive is released under the [MIT License](LICENSE).

- **Maintainer:** Jihoo Lee ([jihoo.lee@jihoo125.it.kr](mailto:jihoo.lee@jihoo125.it.kr))
- **Repository:** https://github.com/Jihoo125/skydive
- **Discord:** https://discord.gg/HvtgTzGvCg
