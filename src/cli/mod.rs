use crate::agent::{AgentEventSink, AgentStateSnapshot, StreamDeltaPayload, TaskOrchestrator};
use crate::ai::EndpointManager;
use crate::error::{AppError, AppResult};
use crate::interaction::input_win32::{
    open_url_in_browser, read_clipboard_text, validate_safe_url, write_clipboard_text,
};
use crate::logging::{redact_secrets, DiagnosticLogger};
use crate::models::{
    apply_permission_profile, ApiProtocol, AppSettings, EndpointConfig, EndpointUpsertRequest,
    MemoryItemRecord, PermissionProfile, TaskEventRecord, VaultEntryMetadata, VaultUpsertRequest,
    WorkflowRecord,
};
use crate::overlay::OverlayUpdatePayload;
use crate::perception::capture::list_monitors;
use crate::perception::windows_info::{
    focus_window, list_visible_windows, perform_window_action, WindowOperation,
};
use crate::perception::{observe_desktop, DesktopObservation};
use crate::safety::ApprovalDecision;
use crate::storage::credentials::default_credential_store;
use crate::storage::Database;
use crate::vault::CredentialVault;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlatformToolStatus {
    pub name: String,
    pub role: String,
    pub available: bool,
    pub install_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliPathStatus {
    pub cli_dir: String,
    pub cli_binary: String,
    pub cli_binary_exists: bool,
    pub on_path: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CliCommand {
    Help {
        topic: Option<String>,
    },
    Version {
        as_json: bool,
    },
    Doctor {
        as_json: bool,
        as_markdown: bool,
        check: bool,
    },
    Env {
        as_json: bool,
    },
    AuditExport {
        out_path: Option<String>,
        limit: usize,
    },
    Logs {
        limit: usize,
        level: Option<String>,
        as_json: bool,
        clear: bool,
    },
    EndpointsList,
    EndpointsAdd {
        name: String,
        base_url: String,
        model_id: String,
        protocol: ApiProtocol,
        api_key: Option<String>,
        api_key_env: Option<String>,
        set_default: bool,
        supports_vision: bool,
    },
    EndpointsDefault {
        endpoint_id: String,
    },
    EndpointsDelete {
        endpoint_id: String,
    },
    EndpointsTest {
        endpoint_id: Option<String>,
    },
    EndpointsScan {
        import_found: bool,
        as_json: bool,
    },
    EndpointsExport {
        out_path: Option<String>,
    },
    EndpointsImport {
        file_path: String,
    },
    EndpointsPricing {
        endpoint_id: String,
        input_per_1m: Option<f64>,
        output_per_1m: Option<f64>,
        clear: bool,
    },
    EndpointsModels {
        endpoint_id: Option<String>,
        as_json: bool,
    },
    EndpointsDuplicate {
        endpoint_id: String,
    },
    EndpointsHeader {
        endpoint_id: String,
        name: String,
        value: Option<String>,
        remove: bool,
    },
    SettingsExport {
        out_path: Option<String>,
    },
    SettingsImport {
        file_path: String,
    },
    ConfigShow {
        as_json: bool,
    },
    ConfigSet {
        key: String,
        value: String,
    },
    ConfigRoots {
        action: String,
        path: Option<String>,
    },
    VaultList {
        as_json: bool,
    },
    VaultAdd {
        label: String,
        username: Option<String>,
        hints: Vec<String>,
        notes: String,
        secret: Option<String>,
        secret_env: Option<String>,
    },
    VaultDelete {
        target: String,
    },
    WorkflowsList,
    WorkflowsAdd {
        name: String,
        instruction: String,
        category: String,
        description: String,
        pinned: bool,
    },
    WorkflowsDelete {
        name_or_id: String,
    },
    WorkflowsExport {
        out_path: Option<String>,
    },
    WorkflowsImport {
        file_path: String,
    },
    WorkflowsShow {
        name_or_id: String,
        as_json: bool,
    },
    WorkflowsSeed,
    WorkflowsRun {
        name_or_id: String,
        vars: HashMap<String, String>,
        endpoint_id: Option<String>,
        dry_run: bool,
        max_steps: Option<u32>,
        max_tokens: Option<u64>,
        max_cost_usd: Option<f64>,
        as_json: bool,
        dangerously_skip_permissions: bool,
    },
    PermissionsShow {
        as_json: bool,
    },
    PermissionsSet {
        key: String,
        value: bool,
    },
    PermissionsProfile {
        profile: PermissionProfile,
    },
    Chat {
        endpoint_id: Option<String>,
        dry_run: bool,
        max_steps: Option<u32>,
        max_tokens: Option<u64>,
        max_cost_usd: Option<f64>,
        dangerously_skip_permissions: bool,
    },
    Watch {
        instruction: String,
        interval_secs: u64,
        max_runs: Option<u32>,
        endpoint_id: Option<String>,
        dry_run: bool,
        max_steps: Option<u32>,
        max_tokens: Option<u64>,
        max_cost_usd: Option<f64>,
        dangerously_skip_permissions: bool,
    },
    History {
        limit: usize,
        as_json: bool,
    },
    HistoryShow {
        session_id: String,
        as_json: bool,
        as_markdown: bool,
    },
    HistoryDelete {
        session_id: String,
    },
    HistoryPrune {
        keep: usize,
    },
    HistoryClear {
        confirmed: bool,
    },
    HistorySearch {
        query: String,
        status: Option<String>,
        limit: usize,
        as_json: bool,
    },
    HistoryExport {
        format: String,
        out_path: Option<String>,
        limit: usize,
    },
    HistoryCheckpoints {
        session_id: String,
        as_json: bool,
    },
    BackupsList {
        limit: usize,
        as_json: bool,
    },
    BackupsRestore {
        id_or_prefix: String,
    },
    BackupsDelete {
        id_or_prefix: String,
    },
    BackupsDiff {
        id_or_prefix: String,
    },
    BackupsPrune {
        keep: usize,
    },
    BackupsClear {
        confirmed: bool,
    },
    Batch {
        file_path: String,
        endpoint_id: Option<String>,
        dry_run: bool,
        max_steps: Option<u32>,
        max_tokens: Option<u64>,
        max_cost_usd: Option<f64>,
        stop_on_error: bool,
        dangerously_skip_permissions: bool,
    },
    MemoryList,
    MemoryAdd {
        category: String,
        content: String,
    },
    MemorySearch {
        query: String,
    },
    MemoryDelete {
        id_or_prefix: String,
    },
    MemoryUpdateFlag {
        id_or_prefix: String,
        pinned: Option<bool>,
        enabled: Option<bool>,
    },
    MemoryExport {
        out_path: Option<String>,
    },
    MemoryImport {
        file_path: String,
    },
    Observe {
        include_ocr: bool,
        as_json: bool,
    },
    Run {
        instruction: String,
        endpoint_id: Option<String>,
        dry_run: bool,
        max_steps: Option<u32>,
        max_tokens: Option<u64>,
        max_cost_usd: Option<f64>,
        as_json: bool,
        dangerously_skip_permissions: bool,
    },
    PathInstall {
        dir: Option<String>,
    },
    PathUninstall {
        dir: Option<String>,
    },
    PathStatus {
        dir: Option<String>,
    },
    Stats {
        as_json: bool,
    },
    Fortune {
        plain: bool,
    },
    Roll {
        spec: String,
    },
    Coin,
    Snap {
        out_path: Option<String>,
        blur_sensitive: bool,
    },
    Completions {
        shell: String,
    },
    UpdateCheck {
        as_json: bool,
    },
    UpdateDownload {
        out_dir: Option<String>,
        as_json: bool,
    },
    UpdateApply {
        confirmed: bool,
        silent: bool,
        install_dir: Option<String>,
    },
    AndroidDevices {
        as_json: bool,
    },
    AndroidScreenshot {
        serial: Option<String>,
        out_path: Option<String>,
    },
    AndroidUi {
        serial: Option<String>,
        as_json: bool,
    },
    AndroidTap {
        serial: Option<String>,
        x: i32,
        y: i32,
    },
    AndroidSwipe {
        serial: Option<String>,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u32,
    },
    AndroidKey {
        serial: Option<String>,
        key: String,
    },
    AndroidInstallApk {
        serial: Option<String>,
        apk_path: String,
    },
    Monitors {
        as_json: bool,
    },
    WindowsList {
        as_json: bool,
    },
    WindowsFocus {
        hwnd: Option<isize>,
        title: Option<String>,
        process: Option<String>,
    },
    WindowsAction {
        operation: WindowOperation,
        hwnd: Option<isize>,
        title: Option<String>,
        process: Option<String>,
    },
    ClipboardGet {
        redact: bool,
    },
    ClipboardSet {
        text: String,
    },
    OpenUrl {
        url: String,
    },
    FsList {
        path: String,
    },
    FsRead {
        path: String,
        max_bytes: Option<usize>,
    },
    FsFind {
        path: String,
        pattern: Option<String>,
        extension: Option<String>,
        max_results: Option<usize>,
    },
    FsSearch {
        path: String,
        query: String,
        max_results: Option<usize>,
    },
    FsInfo {
        path: String,
    },
    FsHash {
        path: String,
    },
    FsDiff {
        path_a: String,
        path_b: String,
    },
    LocalStatus {
        as_json: bool,
    },
    LocalStart {
        model_id: Option<String>,
        backend: Option<String>,
        port: Option<u16>,
        as_json: bool,
    },
    LocalStop {
        as_json: bool,
    },
    LocalInstall {
        model_id: Option<String>,
        backend: Option<String>,
        mirror: Option<String>,
        release_tag: Option<String>,
        install_binary: bool,
        install_model: bool,
        confirmed: bool,
    },
    LocalUninstall {
        remove_binaries: bool,
        remove_models: bool,
        remove_endpoint: bool,
        confirmed: bool,
    },
    LocalQuickstart {
        model_id: Option<String>,
        backend: Option<String>,
        mirror: Option<String>,
        release_tag: Option<String>,
        confirmed: bool,
        as_json: bool,
    },
    LocalUse {
        model_id: String,
        as_json: bool,
    },
    LocalHealth {
        as_json: bool,
    },
    ReleaseNotify {
        dry_run: bool,
        tag: Option<String>,
        repo: Option<String>,
    },
    PrNotify {
        dry_run: bool,
        event_path: Option<String>,
    },
}

pub fn cli_usage() -> &'static str {
    r#"Open Skydive CLI (skydive) — Open-Source AI Desktop Agent for Windows & Linux

USAGE:
  skydive <COMMAND> [OPTIONS]

COMMANDS:
  run "<instruction>"              Run a desktop task interactively (use "-" to read stdin)
      --endpoint <id>              Use a specific configured AI endpoint ID
      --dry-run                    Simulate planning & safety gates without OS input
      --max-steps <n>              Override max steps for this run
      --max-tokens <n>             Stop cleanly if token usage reaches this budget
      --max-cost <usd>             Stop cleanly if estimated USD spend reaches this budget
      --json                       Print machine-readable JSON run summary on completion
      --dangerously-skip-permissions
                                   Unlock all execution permissions (including app launch & shell)
                                   and auto-approve confirmations for THIS run only
  chat [OPTIONS]                   Start an interactive multi-turn terminal agent REPL
      --endpoint <id>              Use a specific configured AI endpoint ID
      --dry-run                    Simulate planning without OS input
      --max-steps <n>              Override max steps per turn
      --max-tokens <n>             Set per-turn token budget cap
      --max-cost <usd>             Set per-turn estimated USD spend budget cap
      --dangerously-skip-permissions
                                   Unlock all execution permissions for this chat session
  watch --interval <sec> "<task>"  Run a recurring desktop task on a timer (Ctrl+C to stop)
      --max-runs <n>               Optional cap on total iterations
      --endpoint <id>              Override endpoint for each run
      --dry-run                    Simulate without OS input
      --max-steps <n>              Override max steps per iteration
      --max-tokens <n>             Set per-iteration token budget cap
      --max-cost <usd>             Set per-iteration estimated USD spend cap
      --dangerously-skip-permissions
                                   Unlock all execution permissions for this watch loop only
  batch <file.txt|-> [OPTIONS]     Run a newline-delimited list of tasks sequentially (# comments ignored)
      --stop-on-error              Halt batch immediately if any task fails
      --endpoint <id>              Override endpoint for all tasks
      --dry-run                    Simulate without OS input
      --max-steps <n>              Override max steps per task
      --max-tokens <n>             Set per-task token budget cap
      --dangerously-skip-permissions
                                   Unlock all execution permissions for this batch only
  observe [--ocr] [--json]         Inspect active window, monitors, UI elements, and optional OCR
  monitors [--json]                List detected displays with resolution, coordinates, and DPI scale
  windows list [--json]            List visible desktop windows (HWND, PID, process, title, bounds)
  windows focus [--title <q>] [--process <p>] [--hwnd <h>]
                                   Bring a matching desktop window to the foreground
  windows action <maximize|minimize|restore|snap_left|snap_right|close> [--title <q>] [--process <p>] [--hwnd <h>]
                                   Snap, resize, restore, or close a desktop window from CLI
  clipboard get [--redact]         Read OS clipboard text (pass --redact to mask API keys/tokens)
  clipboard set <text|->           Copy text (or stdin via "-") into the OS clipboard
  open <https://...>               Open a validated HTTP(S) URL safely in the default browser
  fs list <dir>                    List folder entries safely (skips symlinks & sensitive files)
  fs read <file> [--max-bytes <n>] Read plain-text file with bounded cap & secret redaction
  fs find <dir> [--pattern <glob>] [--ext <ext>] [--max <n>]
                                   Recursively discover files by glob or extension (symlink-safe)
  fs search <dir> "<query>" [--max <n>]
                                   Recursively search plain-text workspace files (secret-redacted)
  fs info <path>                   Inspect file/folder metadata, byte size, modified time & lines
  fs hash <file>                   Compute streaming FIPS 180-4 SHA-256 checksum of a file
  fs diff <file_a> <file_b>        Compare line-by-line differences between two text files
  permissions show [--json]        Show current desktop observation & execution permissions
  permissions set <key> <bool>     Permanently toggle a permission (e.g. allow_app_launch true)
  permissions profile <strict|balanced|power>
                                   Apply a 1-click Safety Profile preset to SQLite settings
  endpoints list                   List configured AI endpoints (secrets are never printed)
  endpoints add                    Add a new AI endpoint from the terminal (key stored securely)
      --name <label>               Display name (required)
      --url <base_url>             Base URL, e.g. https://api.openai.com/v1 (required)
      --model <model_id>           Model ID, e.g. gpt-4o or llama3.2-vision (required)
      --protocol <proto>           chat | responses | anthropic | gemini (default: chat)
      --api-key-env <VAR>          Read secret from environment variable (recommended)
      --api-key <secret>           Provide API key directly
      --default                    Set this endpoint as default
      --no-vision                  Mark model as text/UIA/OCR-only (no image upload)
  endpoints default <id>           Set an existing endpoint as default
  endpoints delete <id>            Delete an endpoint and wipe its OS credential
  endpoints test [id]              Test connectivity to default or specified endpoint
  endpoints scan [--import] [--json]
                                   Scan localhost (Ollama/LM Studio/vLLM/llama.cpp) for models
  endpoints export [--out <file>]  Export redacted endpoint configs as JSON (zero API keys)
  endpoints import <file.json>     Import endpoints from a redacted JSON bundle
  endpoints pricing <id> --input <$/1M> --output <$/1M> | --clear
                                   Configure per-1M token pricing for live USD spend estimation
  endpoints models [id] [--json]   Fetch available remote /models IDs from an endpoint
  endpoints duplicate <id>         Clone an endpoint configuration (and securely clone its OS key)
  endpoints header <id> <k> <v> | --remove <k>
                                   Add, update, or remove a custom HTTP header on an endpoint
  settings export [--out <file>]   Export redacted app settings backup JSON (zero secrets)
  settings import <file.json>      Restore app settings from a JSON backup file
  config show [--json]             Display core agent, capture, and appearance settings
  config set <key> <value>         Update a setting (e.g. max_cost_usd_per_task 0.50, theme dark)
  config roots list|add|remove|clear [dir]
                                   Manage sandboxed Allowed Folder Roots for workspace tools
  vault list [--json]              List encrypted credential vault entries (secrets never printed)
  vault add --label <l> [--username <u>] [--hints "a,b"] [--secret-env VAR | --secret <s>]
                                   Save an encrypted credential entry to the OS Credential Store
  vault delete <id|prefix|label>   Delete a vault entry and wipe its secret from the OS keystore
  workflows list                   List saved SQLite workflows
  workflows add --name <n> --prompt <p> [--category <c>] [--pin]
                                   Create a new reusable workflow from CLI
  workflows delete <name|id>       Delete a saved workflow by name or ID prefix
  workflows export [--out <file>]  Export all workflows as portable JSON
  workflows import <file.json>     Import workflows from a JSON file
  workflows show <name|id> [--json]
                                   Inspect a saved workflow's full prompt & {{variables}}
  workflows seed                   Add curated starter workflows idempotently to SQLite
  workflows run <name|id>          Run a saved workflow with optional {{var}} substitution
      --var key=value              Provide template variable (repeatable)
      --endpoint <id>              Override endpoint for this run
      --dry-run                    Simulate without OS input
      --max-steps <n>              Override max steps
      --json                       Print machine-readable JSON result
      --dangerously-skip-permissions
                                   Unlock all execution permissions & auto-approve for THIS run only
  history [--limit <n>] [--json]   List recent local SQLite task sessions
  history show <id|latest> [--json|--markdown]
                                   Inspect or export a session's chronological event timeline
  history delete <id|prefix|latest>
                                   Delete a single local task session from SQLite
  history prune --keep <n>         Keep only the newest <n> task sessions and prune older ones
  history clear --yes              Delete all local task history sessions (requires --yes)
  history search "<query>" [--status <st>] [--limit <n>] [--json]
                                   Search saved task history by instruction, summary, or model
  history export [--format csv|json|markdown] [--out <file>] [--limit <n>]
                                   Export task history table to CSV, JSON, or Markdown
  history checkpoints <id|latest> [--json]
                                   Show structured per-step checkpoints (tokens, USD spend, reasoning)
  backups list [--limit <n>] [--json]
                                   List recoverable workspace file backups taken before edits/deletes
  backups restore <id|prefix>      1-command rollback of a backed-up workspace file
  backups diff <id|prefix>         Preview secret-redacted line diff between backup and live file
  backups delete <id|prefix>       Delete a local backup snapshot from disk and SQLite
  backups prune --keep <n>         Keep the newest <n> backups and delete older snapshots
  backups clear --yes              Delete all local workspace file backups (requires --yes)
  memory list                      List saved local SQLite agent memory facts
  memory add "<fact>"              Save a new local agent memory fact
      --category <name>            Optional category (default: Preferences)
  memory search "<query>"          Search saved memory facts by keyword or category
  memory delete <id|prefix>        Delete a saved memory fact by ID or short prefix
  memory pin|unpin <id|prefix>     Pin or unpin a memory fact for top prompt priority
  memory enable|disable <id|pref>  Enable or disable a memory fact without deleting it
  memory export [--out <file>]     Export local agent memories as portable JSON
  memory import <file.json>        Import local agent memories from JSON
  doctor [--json|--markdown] [--check]
                                   Print OS, monitors, backend readiness, and health status
  env [--json]                     Show resolved app data, SQLite DB, log, and backup disk footprint
  audit export [--out <file>] [--limit <n>]
                                   Export a strictly redacted JSON audit bundle (zero secrets)
  local status [--json]            Show hardware detection, llama.cpp install, models & server status
  local install [--model <id>] [--backend <auto|cuda|vulkan|cpu>] [--mirror <url>] --yes
                                   Download optional llama.cpp binary + matching vision model/mmproj
  local start [--model <id>] [--port <n>] [--json]
                                   Launch managed localhost-only llama-server and register endpoint
  local stop [--json]              Stop the managed local llama-server gracefully
  local uninstall [--binaries] [--models] [--endpoint] [--all] --yes
                                   Selectively remove managed local LLM binaries, models, or endpoint
  help [topic]                     Show full usage or focused help for a specific command topic
  logs [--level <lvl>] [--limit <n>] [--json] | logs clear
                                   Tail or clear local secret-redacted diagnostic logs
  stats [--json]                   Show lifetime Pilot Rank, completion rate, and SQLite telemetry
  snap [--out <file>] [--blur]     Capture desktop screenshot to PNG/JPEG (optional sensitive blur)
  fortune [--plain]                Print ASCII skydiver art + a random pilot fortune
  roll [NdM]                       Roll dice (default: 1d6, e.g. 2d20, 3d6, d100)
  coin                             Flip a coin (Heads or Tails)
  completions <bash|zsh|fish|powershell>
                                   Generate shell tab-completion script for skydive
  update-check [--json]            Check GitHub Releases for a newer Open Skydive version
  path install [--dir <path>]      Add Open Skydive CLI directory to your user PATH
  path uninstall [--dir <path>]    Remove Open Skydive CLI directory from your user PATH
  path status [--dir <path>]       Check whether Open Skydive CLI directory is on PATH

FLAGS:
  -h, --help                       Show this help message
  -V, --version                    Show version information

EXAMPLES:
  skydive doctor
  skydive endpoints add --name "OpenAI" --url https://api.openai.com/v1 --model gpt-4o --api-key-env OPENAI_API_KEY --default
  skydive endpoints test
  skydive observe --ocr
  skydive run "Summarize the active window" --json
  skydive run --dangerously-skip-permissions "open notepad, make a new file, enter hi"
  skydive chat --dry-run
  skydive permissions profile power
  skydive permissions set allow_app_launch true
  skydive workflows run "Research Topic" --var topic="Rust Tauri 2" --dry-run
  skydive history --limit 10
  skydive stats
  skydive snap --out desktop.png --blur
  skydive fortune
  skydive roll 2d20
  skydive endpoints scan --import
  skydive history show latest --markdown
  skydive completions powershell | Out-String | Invoke-Expression
  skydive update-check
  skydive path install"#
}

/// Returns focused help text for a single CLI command topic (`skydive help <topic>`).
pub fn cli_topic_help(topic: &str) -> Option<&'static str> {
    match topic.trim().to_ascii_lowercase().as_str() {
        "run" => Some(
            "skydive run \"<instruction>\" [OPTIONS]\n\n\
             Run an interactive desktop agent task (pass '-' to read instruction from stdin).\n\n\
             OPTIONS:\n\
               --endpoint, -e <id>             Use a specific configured AI endpoint\n\
               --dry-run                       Simulate planning & safety checks without OS input\n\
               --max-steps <n>                 Override max steps for this run\n\
               --max-tokens <n>                Stop cleanly if total token usage hits budget\n\
               --max-cost <usd>                Stop cleanly if estimated USD spend hits cap\n\
               --json                          Emit machine-readable JSON run summary\n\
               --dangerously-skip-permissions  Unlock execution permissions for THIS run only\n\n\
             EXAMPLE:\n\
               skydive run --max-cost 0.25 \"Summarize the active window\"",
        ),
        "chat" | "repl" => Some(
            "skydive chat [OPTIONS]\n\n\
             Start an interactive multi-turn terminal agent REPL carrying context across turns.\n\
             In-session commands: /help, /dry, /clear, /exit.\n\n\
             OPTIONS:\n\
               --endpoint, -e <id>   Use a specific AI endpoint\n\
               --dry-run             Simulate planning without OS input\n\
               --max-steps <n>       Override max steps per turn\n\
               --max-tokens <n>      Per-turn token cap\n\
               --max-cost <usd>      Per-turn estimated USD cap",
        ),
        "watch" => Some(
            "skydive watch --interval <sec> \"<instruction>\" [OPTIONS]\n\n\
             Execute a recurring desktop observation/task loop on a fixed interval (Ctrl+C to stop).\n\n\
             OPTIONS:\n\
               --interval, -i <sec>  Seconds between runs (default: 60)\n\
               --max-runs <n>        Optional cap on total iterations\n\
               --max-cost <usd>      Per-iteration estimated USD spend guard\n\
               --dry-run             Simulate without OS input",
        ),
        "batch" => Some(
            "skydive batch <tasks.txt|-> [OPTIONS]\n\n\
             Run newline-delimited instructions sequentially (blank lines & # comments ignored).\n\n\
             OPTIONS:\n\
               --stop-on-error       Stop immediately if any task fails\n\
               --endpoint <id>       Override AI endpoint for every task\n\
               --dry-run             Simulate without OS input\n\
               --max-cost <usd>      Per-task USD spend cap",
        ),
        "fs" | "workspace" => Some(
            "skydive fs <SUBCOMMAND> [OPTIONS]\n\n\
             Sandboxed workspace inspection tools respecting Allowed Folder Roots & secret redaction.\n\n\
             SUBCOMMANDS:\n\
               list <dir>                             List entries (skips symlinks & sensitive files)\n\
               read <file> [--max-bytes <n>]          Bounded plain-text read with secret redaction\n\
               find <dir> [--pattern <g>] [--ext <e>] Symlink-safe recursive file discovery\n\
               search <dir> \"<query>\" [--max <n>]     Recursive secret-redacted text search\n\
               info <path>                            Metadata, size, modified time & line count\n\
               hash <file>                            Streaming FIPS 180-4 SHA-256 checksum\n\
               diff <file_a> <file_b>                 Secret-redacted line-by-line diff",
        ),
        "backups" | "backup" | "rollback" => Some(
            "skydive backups <SUBCOMMAND>\n\n\
             Inspect, diff, restore, and prune automatic pre-mutation workspace file backups.\n\n\
             SUBCOMMANDS:\n\
               list [--limit <n>] [--json]  List recorded backup snapshots\n\
               diff <id|prefix>             Preview redacted line diff against live file\n\
               restore <id|prefix>          Atomically roll back file from snapshot\n\
               delete <id|prefix>           Remove a single backup snapshot\n\
               prune --keep <n>             Keep newest <n> snapshots and delete older ones\n\
               clear --yes                  Delete all workspace backup snapshots",
        ),
        "endpoints" => Some(
            "skydive endpoints <SUBCOMMAND>\n\n\
             Manage AI providers & models with OS-keystore-backed API keys.\n\n\
             SUBCOMMANDS:\n\
               list                                          List configured endpoints\n\
               add --name <n> --url <u> --model <m> [...]    Add endpoint (--api-key-env recommended)\n\
               default <id>                                  Set default endpoint\n\
               delete <id>                                   Delete endpoint & wipe OS credential\n\
               test [id]                                     Test live connectivity\n\
               scan [--import] [--json]                      Probe local Ollama/LM Studio/vLLM\n\
               models [id] [--json]                          Fetch remote /models catalog\n\
               duplicate <id>                                Clone endpoint (and OS key)\n\
               header <id> <k> <v> | --remove <k>            Manage custom HTTP headers\n\
               pricing <id> --input <$/1M> --output <$/1M>   Configure spend estimation rates\n\
               export [--out <file>] | import <file.json>    Redacted portable config transfer",
        ),
        "workflows" => Some(
            "skydive workflows <SUBCOMMAND>\n\n\
             Create, inspect, seed, and execute reusable desktop workflows.\n\n\
             SUBCOMMANDS:\n\
               list                                          List saved workflows\n\
               show <name|id> [--json]                       Show full prompt & {{variables}}\n\
               add --name <n> --prompt <p> [--category <c>]  Save a workflow\n\
               delete <name|id>                              Delete a workflow\n\
               seed                                          Idempotently add 6 starter workflows\n\
               export [--out <file>] | import <file.json>    Portable JSON export/import\n\
               run <name|id> [--var k=v] [--dry-run]         Execute workflow with template vars",
        ),
        "history" => Some(
            "skydive history [SUBCOMMAND|OPTIONS]\n\n\
             Inspect, search, export, and maintain local SQLite task sessions.\n\n\
             SUBCOMMANDS:\n\
               [--limit <n>] [--json]                        List recent sessions\n\
               show <id|latest> [--json|--markdown]          Show full chronological event log\n\
               checkpoints <id|latest> [--json]              Inspect per-step tokens & USD spend\n\
               search \"<query>\" [--status <st>] [--json]     Search sessions by keyword/status\n\
               export [--format csv|json|markdown] [--out f] Export session table\n\
               delete <id|latest> | prune --keep <n> | clear --yes",
        ),
        "memory" => Some(
            "skydive memory <SUBCOMMAND>\n\n\
             Manage 100% local SQLite persistent agent memory facts.\n\n\
             SUBCOMMANDS:\n\
               list                                  List all memory facts\n\
               add \"<fact>\" [--category <name>]      Save a new fact\n\
               search \"<query>\"                      Search facts by keyword/category\n\
               pin|unpin <id|prefix>                 Toggle top prompt priority\n\
               enable|disable <id|prefix>            Toggle prompt injection without deleting\n\
               delete <id|prefix>                    Delete a memory fact\n\
               export [--out <file>]                 Export memories to portable JSON\n\
               import <file.json>                    Import memories from JSON",
        ),
        "config" => Some(
            "skydive config <SUBCOMMAND>\n\n\
             Inspect and modify core settings and sandboxed Allowed Folder Roots.\n\n\
             SUBCOMMANDS:\n\
               show [--json]                      Show current agent/capture/appearance config\n\
               set <key> <value>                  Update a setting (e.g. max_cost_usd_per_task 0.5)\n\
               roots list|add|remove|clear [dir]  Manage workspace Allowed Folder Roots",
        ),
        "permissions" => Some(
            "skydive permissions <SUBCOMMAND>\n\n\
             Inspect or configure observation & execution safety permissions.\n\n\
             SUBCOMMANDS:\n\
               show [--json]                      Display all permission toggles\n\
               set <key> <true|false>             Toggle a permission (e.g. allow_app_launch true)\n\
               profile <strict|balanced|power>    Apply a curated Safety Profile preset",
        ),
        "vault" => Some(
            "skydive vault <SUBCOMMAND>\n\n\
             Manage encrypted desktop/app credentials stored in the OS Credential Store.\n\n\
             SUBCOMMANDS:\n\
               list [--json]                                         List vault metadata (never secrets)\n\
               add --label <l> [--username <u>] [--secret-env VAR]   Save encrypted vault entry\n\
               delete <id|prefix|label>                              Delete entry & wipe secret",
        ),
        "audit" => Some(
            "skydive audit export [--out <file>] [--limit <n>]\n\n\
             Export a strictly redacted JSON audit bundle containing sanitized settings,\n\
             endpoints (zero API keys), task sessions + step checkpoints, and backup metadata.",
        ),
        "doctor" => Some(
            "skydive doctor [--json|--markdown] [--check]\n\n\
             Inspect OS platform, displays, OCR packs, endpoints, CLI PATH, and desktop backends.\n\
             Pass --check (or --ci) to exit with code 2 when endpoints or screen capture are missing.",
        ),
        "env" | "environment" => Some(
            "skydive env [--json]\n\n\
             Print resolved app data directory, SQLite database path & size, log file path & size,\n\
             backups folder footprint, OS/arch, and CLI executable path (zero secrets).",
        ),
        "logs" | "log" => Some(
            "skydive logs [--level <lvl>] [--limit <n>] [--json] | skydive logs clear\n\n\
             Tail or clear Open Skydive's secret-redacted local diagnostic log.",
        ),
        "windows" | "win" => Some(
            "skydive windows <list|focus|action>\n\n\
             SUBCOMMANDS:\n\
               list [--json]                                List visible desktop windows\n\
               focus [--title <q>] [--process <p>] [--hwnd] Focus a window\n\
               action <maximize|minimize|restore|snap_left|snap_right|close> [filters]",
        ),
        "clipboard" | "clip" => Some(
            "skydive clipboard <get|set>\n\n\
             SUBCOMMANDS:\n\
               get [--redact]   Read OS clipboard text (--redact masks API keys & tokens)\n\
               set <text|->     Write text (or stdin via '-') to the OS clipboard",
        ),
        "local" | "llama" => Some(
            "skydive local <status|quickstart|install|start|use|stop|health|uninstall>\n\n\
             Manage optional on-demand local vision LLM inference powered by llama.cpp (localhost-only).\n\n\
             SUBCOMMANDS:\n\
               status [--json]                                        Inspect hardware, backend, models & server\n\
               quickstart [--model <id>] [--backend <b|auto>] [--mirror <url>] --yes [--json]\n\
                                                                      1-Click install llama.cpp + model + start + set default\n\
               install [--model <id>] [--backend <auto|cuda|vulkan|cpu>] [--mirror <url>] --yes\n\
                                                                      Download llama.cpp + GGUF & matching --mmproj\n\
               start [--model <id>] [--backend <b|auto>] [--port <n>] [--json]\n\
                                                                      Start managed 127.0.0.1 llama-server & register endpoint\n\
               use <model-id> [--json]                                1-Click switch to an installed model, restart & activate\n\
               stop [--json]                                          Gracefully stop managed llama-server\n\
               health [--json]                                        1-Click verify binary, GGUF + mmproj & live /health\n\
               uninstall [--binaries] [--models] [--endpoint] [--all] --yes\n\
                                                                      Selectively remove managed binaries, models, or endpoint",
        ),
        "update" | "updater" | "update-check" => Some(
            "skydive update <check|download|apply>\n\n\
             Check, download, SHA-256 verify, and apply official Open Skydive releases.\n\n\
             SUBCOMMANDS:\n\
               check [--json]                                         Check GitHub Releases for a newer version\n\
               download [--out <dir>] [--json]                        Download & SHA-256 verify platform installer\n\
               apply [--silent] [--dir <path>] --yes                  Download, verify & launch platform updater",
        ),
        "android" | "adb" => Some(
            "skydive android <devices|screenshot|ui|tap|swipe|key|install-apk>\n\n\
             Inspect and control USB/wireless Android devices over ADB from Windows, Linux, or macOS.\n\n\
             SUBCOMMANDS:\n\
               devices [--json]                                       List connected ADB Android devices\n\
               screenshot [--serial <id>] [--out <file.png>]          Capture device screenshot via screencap -p\n\
               ui [--serial <id>] [--json]                            Dump & parse password-redacted UIAutomator XML\n\
               tap <x> <y> [--serial <id>]                            Send touch tap at physical pixel coordinates\n\
               swipe <x1> <y1> <x2> <y2> [ms] [--serial <id>]         Send touch swipe gesture\n\
               key <Home|Back|Enter|Recents|...> [--serial <id>]      Send mapped Android KeyEvent keycode\n\
               install-apk <path.apk> [--serial <id>]                 Install or upgrade Open Skydive APK via adb install -r",
        ),
        _ => None,
    }
}

fn parse_protocol_flag(raw: &str) -> Result<ApiProtocol, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chat" | "chat_completions" | "openai" => Ok(ApiProtocol::ChatCompletions),
        "responses" | "responses_api" => Ok(ApiProtocol::Responses),
        "anthropic" | "claude" | "anthropic_messages" => Ok(ApiProtocol::AnthropicMessages),
        "gemini" | "google" | "gemini_generate_content" => Ok(ApiProtocol::GeminiGenerateContent),
        other => Err(format!(
            "Unsupported --protocol '{}'. Use chat, responses, anthropic, or gemini.",
            other
        )),
    }
}

/// Extracts unique `{{variable}}` names declared inside a workflow prompt template.
pub fn extract_workflow_template_vars(template: &str) -> Vec<String> {
    let re = regex::Regex::new(r"\{\{\s*([a-zA-Z0-9_.\-]+)\s*\}\}").expect("valid var regex");
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for caps in re.captures_iter(template) {
        if let Some(m) = caps.get(1) {
            let k = m.as_str().to_string();
            if seen.insert(k.clone()) {
                out.push(k);
            }
        }
    }
    out
}

/// Returns curated starter workflows suitable for immediate desktop productivity.
pub fn builtin_starter_workflows() -> Vec<WorkflowRecord> {
    let now = Utc::now();
    let specs = [
        (
            "Summarize Active Window",
            "Productivity",
            "Read and summarize key information visible in the active window without clicking.",
            "Observe the active window and give me a concise bullet-point summary of the key information, status, and any action items shown on screen.",
            true,
        ),
        (
            "Organize Folder by File Type",
            "Workspace",
            "Discover files in an allowed folder and group them cleanly into subfolders by extension.",
            "Inspect {{folder}} using find_files, propose a clean subfolder grouping by file type (Documents, Images, Archives, Code), create directories, and move files using move_or_rename_path.",
            true,
        ),
        (
            "Research Topic in Browser",
            "Web",
            "Open the default browser and search for a topic.",
            "Open the web browser, search for {{topic}}, open the most authoritative documentation page, and summarize the top 5 takeaways.",
            false,
        ),
        (
            "Inspect Workspace TODOs",
            "Development",
            "Scan a local project folder for TODO and FIXME annotations.",
            "Use search_in_files on {{folder}} to find all TODO and FIXME markers, then present them grouped by file path.",
            false,
        ),
        (
            "Tile Two Windows Side by Side",
            "Windowing",
            "Snap two open windows neatly into left and right screen halves.",
            "Snap the window matching {{left_app}} to the left half using window_action snap_left and snap {{right_app}} to the right half using snap_right.",
            false,
        ),
        (
            "Extract Screen Table to Markdown",
            "Productivity",
            "Transcribe visible tabular data into a clean Markdown table.",
            "Read the table or structured list currently visible in the active window and output it as a clean GitHub-Flavored Markdown table.",
            false,
        ),
    ];
    specs
        .into_iter()
        .map(|(name, category, description, instruction, pinned)| WorkflowRecord {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            description: description.into(),
            instruction: instruction.into(),
            category: category.into(),
            endpoint_id: None,
            pinned,
            run_count: 0,
            created_at: now,
            updated_at: now,
        })
        .collect()
}

/// Inserts starter workflows into SQLite without duplicating existing workflow names.
pub fn seed_starter_workflows(db: &Database) -> AppResult<usize> {
    let existing_names: HashSet<String> = db
        .list_workflows()?
        .into_iter()
        .map(|w| w.name.to_ascii_lowercase())
        .collect();
    let mut added = 0usize;
    for wf in builtin_starter_workflows() {
        if !existing_names.contains(&wf.name.to_ascii_lowercase()) {
            db.upsert_workflow(&wf)?;
            added += 1;
        }
    }
    Ok(added)
}

/// Replaces `{{var_name}}` placeholders in a workflow template.
/// Returns `(rendered_text, missing_variable_names)`.
pub fn substitute_workflow_vars(
    template: &str,
    vars: &HashMap<String, String>,
) -> (String, Vec<String>) {
    let re = regex::Regex::new(r"\{\{\s*([a-zA-Z0-9_.\-]+)\s*\}\}").expect("valid var regex");
    let mut missing = Vec::new();
    let mut seen_missing = HashSet::new();

    let rendered = re.replace_all(template, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if let Some(val) = vars.get(key) {
            val.clone()
        } else {
            if seen_missing.insert(key.to_string()) {
                missing.push(key.to_string());
            }
            caps.get(0).map(|m| m.as_str()).unwrap_or("").to_string()
        }
    });

    (rendered.into_owned(), missing)
}

/// Parses command-line arguments (excluding argv[0]) into a structured `CliCommand`.
pub fn parse_cli_args(args: &[String]) -> Result<CliCommand, String> {
    if args.is_empty() {
        return Ok(CliCommand::Help { topic: None });
    }

    let first = args[0].as_str();
    match first {
        "-h" | "--help" | "help" => Ok(CliCommand::Help {
            topic: args.get(1).cloned(),
        }),
        "-V" | "--version" | "version" => {
            let as_json = args[1..].iter().any(|a| a == "--json");
            Ok(CliCommand::Version { as_json })
        }
        "doctor" => {
            let mut as_json = false;
            let mut as_markdown = false;
            let mut check = false;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--json" => as_json = true,
                    "--markdown" | "--md" => as_markdown = true,
                    "--check" | "--ci" => check = true,
                    other => return Err(format!("Unknown doctor option '{}'", other)),
                }
            }
            Ok(CliCommand::Doctor {
                as_json,
                as_markdown,
                check,
            })
        }
        "env" | "environment" => {
            let mut as_json = false;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--json" => as_json = true,
                    other => return Err(format!("Unknown env option '{}'", other)),
                }
            }
            Ok(CliCommand::Env { as_json })
        }
        "audit" => {
            let start_idx = match args.get(1).map(String::as_str) {
                Some("export") => 2,
                Some(other) if !other.starts_with('-') => {
                    return Err(format!(
                        "Unknown 'audit' subcommand '{}'. Use: skydive audit export [--out <file>] [--limit <n>]",
                        other
                    ))
                }
                _ => 1,
            };
            let mut out_path = None;
            let mut limit = 50usize;
            let mut i = start_idx;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" | "-o" => {
                        out_path = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--out requires a file path".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    "--limit" | "-n" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--limit requires a positive count".to_string())?;
                        limit = val
                            .parse::<usize>()
                            .map_err(|_| format!("Invalid --limit '{}'", val))?
                            .clamp(1, 500);
                        i += 2;
                    }
                    other => return Err(format!("Unknown 'audit export' option '{}'", other)),
                }
            }
            Ok(CliCommand::AuditExport { out_path, limit })
        }
        "logs" | "log" => {
            if matches!(args.get(1).map(String::as_str), Some("clear" | "reset")) {
                return Ok(CliCommand::Logs {
                    limit: 0,
                    level: None,
                    as_json: false,
                    clear: true,
                });
            }
            let mut limit = 50usize;
            let mut level = None;
            let mut as_json = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--limit" | "-n" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--limit requires a line count".to_string())?;
                        limit = val
                            .parse::<usize>()
                            .map_err(|_| format!("Invalid --limit '{}'", val))?
                            .clamp(1, 2000);
                        i += 2;
                    }
                    "--level" | "-l" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--level requires info|warn|error|debug".to_string())?;
                        level = Some(val.trim().to_ascii_uppercase());
                        i += 2;
                    }
                    "--json" => {
                        as_json = true;
                        i += 1;
                    }
                    other => return Err(format!("Unknown 'logs' option '{}'", other)),
                }
            }
            Ok(CliCommand::Logs {
                limit,
                level,
                as_json,
                clear: false,
            })
        }
        "endpoints" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => Ok(CliCommand::EndpointsList),
                "test" => Ok(CliCommand::EndpointsTest {
                    endpoint_id: args.get(2).cloned(),
                }),
                "scan" | "discover" => {
                    let mut import_found = false;
                    let mut as_json = false;
                    for a in &args[2..] {
                        match a.as_str() {
                            "--import" | "--add" => import_found = true,
                            "--json" => as_json = true,
                            other => {
                                return Err(format!("Unknown 'endpoints scan' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::EndpointsScan {
                        import_found,
                        as_json,
                    })
                }
                "export" => {
                    let mut out_path = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--out" | "-o") {
                            out_path = Some(
                                args.get(i + 1)
                                    .ok_or_else(|| "--out requires a file path".to_string())?
                                    .clone(),
                            );
                            i += 2;
                        } else {
                            out_path = Some(args[i].clone());
                            i += 1;
                        }
                    }
                    Ok(CliCommand::EndpointsExport { out_path })
                }
                "import" => {
                    let fp = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive endpoints import <file.json>".to_string())?;
                    Ok(CliCommand::EndpointsImport { file_path: fp })
                }
                "pricing" | "price" => {
                    let endpoint_id = args.get(2).cloned().ok_or_else(|| {
                        "Usage: skydive endpoints pricing <endpoint_id> --input <$/1M> --output <$/1M> | --clear"
                            .to_string()
                    })?;
                    let mut input_per_1m = None;
                    let mut output_per_1m = None;
                    let mut clear = false;
                    let mut i = 3;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--input" | "--in" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--input requires a USD/1M number".to_string())?;
                                let v: f64 = raw.parse().map_err(|_| {
                                    format!("Invalid --input price '{}'", raw)
                                })?;
                                if !v.is_finite() || v < 0.0 {
                                    return Err("--input price must be >= 0".into());
                                }
                                input_per_1m = Some(v);
                                i += 2;
                            }
                            "--output" | "--out-cost" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--output requires a USD/1M number".to_string())?;
                                let v: f64 = raw.parse().map_err(|_| {
                                    format!("Invalid --output price '{}'", raw)
                                })?;
                                if !v.is_finite() || v < 0.0 {
                                    return Err("--output price must be >= 0".into());
                                }
                                output_per_1m = Some(v);
                                i += 2;
                            }
                            "--clear" | "--reset" => {
                                clear = true;
                                i += 1;
                            }
                            other => {
                                return Err(format!("Unknown 'endpoints pricing' option '{}'", other))
                            }
                        }
                    }
                    if !clear && input_per_1m.is_none() && output_per_1m.is_none() {
                        return Err(
                            "Provide --input <$/1M>, --output <$/1M>, or --clear".into(),
                        );
                    }
                    Ok(CliCommand::EndpointsPricing {
                        endpoint_id,
                        input_per_1m,
                        output_per_1m,
                        clear,
                    })
                }
                "models" | "fetch-models" => {
                    let mut endpoint_id = None;
                    let mut as_json = false;
                    for a in &args[2..] {
                        if a == "--json" {
                            as_json = true;
                        } else if !a.starts_with('-') && endpoint_id.is_none() {
                            endpoint_id = Some(a.clone());
                        } else {
                            return Err(format!("Unknown 'endpoints models' option '{}'", a));
                        }
                    }
                    Ok(CliCommand::EndpointsModels {
                        endpoint_id,
                        as_json,
                    })
                }
                "duplicate" | "dup" | "clone" => {
                    let id = args.get(2).cloned().ok_or_else(|| {
                        "Usage: skydive endpoints duplicate <endpoint_id>".to_string()
                    })?;
                    Ok(CliCommand::EndpointsDuplicate { endpoint_id: id })
                }
                "header" | "headers" => {
                    let endpoint_id = args.get(2).cloned().ok_or_else(|| {
                        "Usage: skydive endpoints header <id> <name> <value> | --remove <name>"
                            .to_string()
                    })?;
                    if matches!(args.get(3).map(String::as_str), Some("--remove" | "--rm" | "remove"))
                    {
                        let name = args.get(4).cloned().ok_or_else(|| {
                            "Usage: skydive endpoints header <id> --remove <header_name>".to_string()
                        })?;
                        return Ok(CliCommand::EndpointsHeader {
                            endpoint_id,
                            name,
                            value: None,
                            remove: true,
                        });
                    }
                    let name = args.get(3).cloned().ok_or_else(|| {
                        "Usage: skydive endpoints header <id> <name> <value>".to_string()
                    })?;
                    let value = args[4..].join(" ");
                    if value.is_empty() {
                        return Err(
                            "Usage: skydive endpoints header <id> <name> <value> | --remove <name>"
                                .into(),
                        );
                    }
                    Ok(CliCommand::EndpointsHeader {
                        endpoint_id,
                        name,
                        value: Some(value),
                        remove: false,
                    })
                }
                "default" | "use" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive endpoints default <endpoint_id>".to_string())?;
                    Ok(CliCommand::EndpointsDefault { endpoint_id: id })
                }
                "delete" | "rm" | "remove" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive endpoints delete <endpoint_id>".to_string())?;
                    Ok(CliCommand::EndpointsDelete { endpoint_id: id })
                }
                "add" => {
                    let mut name = String::new();
                    let mut base_url = String::new();
                    let mut model_id = String::new();
                    let mut protocol = ApiProtocol::ChatCompletions;
                    let mut api_key = None;
                    let mut api_key_env = None;
                    let mut set_default = false;
                    let mut supports_vision = true;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--name" => {
                                name = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--name requires a value".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--url" | "--base-url" => {
                                base_url = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--url requires a base URL".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--model" => {
                                model_id = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--model requires a model ID".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--protocol" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--protocol requires a value".to_string())?;
                                protocol = parse_protocol_flag(raw)?;
                                i += 2;
                            }
                            "--api-key" => {
                                api_key = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--api-key requires a value".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--api-key-env" => {
                                api_key_env = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--api-key-env requires an env var name".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--default" => {
                                set_default = true;
                                i += 1;
                            }
                            "--no-vision" => {
                                supports_vision = false;
                                i += 1;
                            }
                            other => return Err(format!("Unknown 'endpoints add' option '{}'", other)),
                        }
                    }
                    if name.trim().is_empty()
                        || base_url.trim().is_empty()
                        || model_id.trim().is_empty()
                    {
                        return Err(
                            "Usage: skydive endpoints add --name <label> --url <base_url> --model <model_id> [--protocol chat|responses|anthropic|gemini] [--api-key-env VAR] [--default]".into()
                        );
                    }
                    Ok(CliCommand::EndpointsAdd {
                        name: name.trim().to_string(),
                        base_url: base_url.trim().to_string(),
                        model_id: model_id.trim().to_string(),
                        protocol,
                        api_key,
                        api_key_env,
                        set_default,
                        supports_vision,
                    })
                }
                other => Err(format!(
                    "Unknown 'endpoints' subcommand '{}'. Use 'list', 'add', 'default <id>', 'delete <id>', 'test [id]', 'scan', 'export', or 'import'.",
                    other
                )),
            }
        }
        "settings" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("");
            match sub {
                "export" => {
                    let mut out_path = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--out" | "-o") {
                            out_path = Some(
                                args.get(i + 1)
                                    .ok_or_else(|| "--out requires a file path".to_string())?
                                    .clone(),
                            );
                            i += 2;
                        } else {
                            out_path = Some(args[i].clone());
                            i += 1;
                        }
                    }
                    Ok(CliCommand::SettingsExport { out_path })
                }
                "import" => {
                    let fp = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive settings import <file.json>".to_string())?;
                    Ok(CliCommand::SettingsImport { file_path: fp })
                }
                other => Err(format!(
                    "Unknown 'settings' subcommand '{}'. Use 'export [--out <file>]' or 'import <file.json>'.",
                    other
                )),
            }
        }
        "config" | "cfg" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("show");
            match sub {
                "show" | "list" | "get" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::ConfigShow { as_json })
                }
                "set" => {
                    let key = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive config set <key> <value>".to_string())?;
                    let value = args[3..].join(" ");
                    if args.len() < 4 {
                        return Err("Usage: skydive config set <key> <value>".into());
                    }
                    Ok(CliCommand::ConfigSet { key, value })
                }
                "roots" | "allowed-roots" => {
                    let action = args
                        .get(2)
                        .map(|s| s.trim().to_ascii_lowercase())
                        .unwrap_or_else(|| "list".into());
                    match action.as_str() {
                        "list" | "ls" => Ok(CliCommand::ConfigRoots {
                            action: "list".into(),
                            path: None,
                        }),
                        "clear" => Ok(CliCommand::ConfigRoots {
                            action: "clear".into(),
                            path: None,
                        }),
                        "add" | "remove" | "rm" => {
                            let p = args[3..].join(" ").trim().to_string();
                            if p.is_empty() {
                                return Err(format!(
                                    "Usage: skydive config roots {} <folder_path>",
                                    action
                                ));
                            }
                            Ok(CliCommand::ConfigRoots {
                                action: if action == "rm" { "remove".into() } else { action },
                                path: Some(p),
                            })
                        }
                        other => Err(format!(
                            "Unknown 'config roots' action '{}'. Use list, add <dir>, remove <dir>, or clear.",
                            other
                        )),
                    }
                }
                other => Err(format!(
                    "Unknown 'config' subcommand '{}'. Use show, set <key> <value>, or roots.",
                    other
                )),
            }
        }
        "vault" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::VaultList { as_json })
                }
                "add" | "create" => {
                    let mut label = String::new();
                    let mut username = None;
                    let mut hints: Vec<String> = Vec::new();
                    let mut notes = String::new();
                    let mut secret = None;
                    let mut secret_env = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--label" | "--name" => {
                                label = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--label requires a value".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--username" | "--user" => {
                                username = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--username requires a value".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--hints" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--hints requires comma-separated keywords".to_string())?;
                                hints.extend(
                                    raw.split(',')
                                        .map(|s| s.trim().to_string())
                                        .filter(|s| !s.is_empty()),
                                );
                                i += 2;
                            }
                            "--notes" => {
                                notes = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--notes requires a value".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--secret-env" => {
                                secret_env = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--secret-env requires an env var name".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--secret" => {
                                secret = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--secret requires a value".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => return Err(format!("Unknown 'vault add' option '{}'", other)),
                        }
                    }
                    if label.trim().is_empty() {
                        return Err(
                            "Usage: skydive vault add --label \"<name>\" [--username <u>] [--hints \"sudo,wsl\"] [--secret-env VAR]"
                                .into(),
                        );
                    }
                    Ok(CliCommand::VaultAdd {
                        label: label.trim().to_string(),
                        username,
                        hints,
                        notes,
                        secret,
                        secret_env,
                    })
                }
                "delete" | "rm" | "remove" => {
                    let target = args[2..].join(" ").trim().to_string();
                    if target.is_empty() {
                        return Err("Usage: skydive vault delete <id|prefix|label>".into());
                    }
                    Ok(CliCommand::VaultDelete { target })
                }
                other => Err(format!(
                    "Unknown 'vault' subcommand '{}'. Use 'list', 'add', or 'delete <id|prefix|label>'.",
                    other
                )),
            }
        }
        "workflows" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => Ok(CliCommand::WorkflowsList),
                "add" | "create" => {
                    let mut name = String::new();
                    let mut instruction = String::new();
                    let mut category = "General".to_string();
                    let mut description = String::new();
                    let mut pinned = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--name" => {
                                name = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--name requires a value".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--prompt" | "--instruction" => {
                                instruction = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--prompt requires an instruction".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--category" => {
                                category = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--category requires a value".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--description" | "--desc" => {
                                description = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--description requires a value".to_string())?
                                    .clone();
                                i += 2;
                            }
                            "--pin" | "--pinned" => {
                                pinned = true;
                                i += 1;
                            }
                            other => return Err(format!("Unknown 'workflows add' option '{}'", other)),
                        }
                    }
                    if name.trim().is_empty() || instruction.trim().is_empty() {
                        return Err(
                            "Usage: skydive workflows add --name \"<name>\" --prompt \"<instruction>\" [--category <cat>] [--pin]".into(),
                        );
                    }
                    Ok(CliCommand::WorkflowsAdd {
                        name: name.trim().to_string(),
                        instruction: instruction.trim().to_string(),
                        category: category.trim().to_string(),
                        description: description.trim().to_string(),
                        pinned,
                    })
                }
                "delete" | "rm" | "remove" => {
                    let target = args[2..].join(" ").trim().to_string();
                    if target.is_empty() {
                        return Err("Usage: skydive workflows delete <name-or-id>".into());
                    }
                    Ok(CliCommand::WorkflowsDelete { name_or_id: target })
                }
                "export" => {
                    let mut out_path = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--out" | "-o") {
                            out_path = Some(
                                args.get(i + 1)
                                    .ok_or_else(|| "--out requires a file path".to_string())?
                                    .clone(),
                            );
                            i += 2;
                        } else {
                            out_path = Some(args[i].clone());
                            i += 1;
                        }
                    }
                    Ok(CliCommand::WorkflowsExport { out_path })
                }
                "import" => {
                    let fp = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive workflows import <file.json>".to_string())?;
                    Ok(CliCommand::WorkflowsImport { file_path: fp })
                }
                "show" | "inspect" | "get" => {
                    let mut as_json = false;
                    let mut parts = Vec::new();
                    for a in &args[2..] {
                        if a == "--json" {
                            as_json = true;
                        } else {
                            parts.push(a.clone());
                        }
                    }
                    let target = parts.join(" ").trim().to_string();
                    if target.is_empty() {
                        return Err("Usage: skydive workflows show <name-or-id> [--json]".into());
                    }
                    Ok(CliCommand::WorkflowsShow {
                        name_or_id: target,
                        as_json,
                    })
                }
                "seed" | "init" | "starters" => Ok(CliCommand::WorkflowsSeed),
                "run" => {
                    let mut name_parts = Vec::new();
                    let mut vars = HashMap::new();
                    let mut endpoint_id = None;
                    let mut dry_run = false;
                    let mut max_steps = None;
                    let mut max_tokens = None;
                    let mut max_cost_usd = None;
                    let mut as_json = false;
                    let mut dangerously_skip_permissions = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--var" | "-v" => {
                                let pair = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--var requires key=value".to_string())?;
                                let Some((k, v)) = pair.split_once('=') else {
                                    return Err(format!(
                                        "Invalid --var '{}'. Expected key=value.",
                                        pair
                                    ));
                                };
                                vars.insert(k.trim().to_string(), v.to_string());
                                i += 2;
                            }
                            "--endpoint" | "-e" => {
                                endpoint_id = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--endpoint requires an endpoint ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--dry-run" => {
                                dry_run = true;
                                i += 1;
                            }
                            "--dangerously-skip-permissions" => {
                                dangerously_skip_permissions = true;
                                i += 1;
                            }
                            "--max-steps" => {
                                let val = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--max-steps requires a number".to_string())?;
                                let n: u32 = val
                                    .parse()
                                    .map_err(|_| format!("Invalid --max-steps value '{}'", val))?;
                                max_steps = Some(n.clamp(1, 100));
                                i += 2;
                            }
                            "--max-tokens" => {
                                let val = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--max-tokens requires a number".to_string())?;
                                let n: u64 = val
                                    .parse()
                                    .map_err(|_| format!("Invalid --max-tokens value '{}'", val))?;
                                max_tokens = Some(n.max(500));
                                i += 2;
                            }
                            "--max-cost" => {
                                let val = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--max-cost requires a USD amount".to_string())?;
                                let c: f64 = val
                                    .parse()
                                    .map_err(|_| format!("Invalid --max-cost value '{}'", val))?;
                                if !c.is_finite() || c <= 0.0 {
                                    return Err("--max-cost must be a positive USD number".into());
                                }
                                max_cost_usd = Some(c);
                                i += 2;
                            }
                            "--json" => {
                                as_json = true;
                                i += 1;
                            }
                            other => {
                                name_parts.push(other.to_string());
                                i += 1;
                            }
                        }
                    }
                    let name_or_id = name_parts.join(" ").trim().to_string();
                    if name_or_id.is_empty() {
                        return Err(
                            "Usage: skydive workflows run <name-or-id> [--var key=value] [--dry-run] [--dangerously-skip-permissions]"
                                .into(),
                        );
                    }
                    Ok(CliCommand::WorkflowsRun {
                        name_or_id,
                        vars,
                        endpoint_id,
                        dry_run,
                        max_steps,
                        max_tokens,
                        max_cost_usd,
                        as_json,
                        dangerously_skip_permissions,
                    })
                }
                other => Err(format!(
                    "Unknown 'workflows' subcommand '{}'. Use 'list' or 'run <name-or-id>'.",
                    other
                )),
            }
        }
        "permissions" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("show");
            match sub {
                "show" | "list" | "status" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::PermissionsShow { as_json })
                }
                "set" => {
                    let key = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| {
                            "Usage: skydive permissions set <permission_key> <true|false>".to_string()
                        })?;
                    let raw_val = args
                        .get(3)
                        .ok_or_else(|| {
                            "Usage: skydive permissions set <permission_key> <true|false>".to_string()
                        })?;
                    let value = match raw_val.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" | "yes" | "on" | "enable" => true,
                        "false" | "0" | "no" | "off" | "disable" => false,
                        other => {
                            return Err(format!(
                                "Invalid boolean value '{}'. Use true or false.",
                                other
                            ))
                        }
                    };
                    Ok(CliCommand::PermissionsSet { key, value })
                }
                "profile" => {
                    let raw = args.get(2).ok_or_else(|| {
                        "Usage: skydive permissions profile <strict|balanced|power>".to_string()
                    })?;
                    let profile = PermissionProfile::parse_loose(raw).ok_or_else(|| {
                        format!(
                            "Unknown profile '{}'. Choose strict, balanced, or power.",
                            raw
                        )
                    })?;
                    Ok(CliCommand::PermissionsProfile { profile })
                }
                other => Err(format!(
                    "Unknown 'permissions' subcommand '{}'. Use 'show', 'set <key> <true|false>', or 'profile <strict|balanced|power>'.",
                    other
                )),
            }
        }
        "history" => {
            if let Some(sub) = args.get(1).map(String::as_str) {
                match sub {
                    "show" => {
                        let mut session_id = String::new();
                        let mut as_json = false;
                        let mut as_markdown = false;
                        for a in &args[2..] {
                            match a.as_str() {
                                "--json" => as_json = true,
                                "--markdown" | "--md" => as_markdown = true,
                                other if !other.starts_with('-') && session_id.is_empty() => {
                                    session_id = other.to_string();
                                }
                                other => {
                                    return Err(format!("Unknown 'history show' option '{}'", other))
                                }
                            }
                        }
                        if session_id.is_empty() {
                            return Err(
                                "Usage: skydive history show <session-id|latest> [--json|--markdown]"
                                    .into(),
                            );
                        }
                        return Ok(CliCommand::HistoryShow {
                            session_id,
                            as_json,
                            as_markdown,
                        });
                    }
                    "delete" | "rm" | "remove" => {
                        let sid = args.get(2).cloned().ok_or_else(|| {
                            "Usage: skydive history delete <session-id|prefix|latest>".to_string()
                        })?;
                        return Ok(CliCommand::HistoryDelete { session_id: sid });
                    }
                    "prune" => {
                        let mut keep: Option<usize> = None;
                        let mut i = 2;
                        while i < args.len() {
                            if matches!(args[i].as_str(), "--keep" | "-k") {
                                let raw = args.get(i + 1).ok_or_else(|| {
                                    "--keep requires a positive integer".to_string()
                                })?;
                                keep = Some(
                                    raw.parse::<usize>()
                                        .map_err(|_| format!("Invalid --keep value '{}'", raw))?
                                        .clamp(1, 5000),
                                );
                                i += 2;
                            } else {
                                keep = Some(
                                    args[i]
                                        .parse::<usize>()
                                        .map_err(|_| {
                                            format!("Unknown 'history prune' option '{}'", args[i])
                                        })?
                                        .clamp(1, 5000),
                                );
                                i += 1;
                            }
                        }
                        let keep = keep.ok_or_else(|| {
                            "Usage: skydive history prune --keep <n>".to_string()
                        })?;
                        return Ok(CliCommand::HistoryPrune { keep });
                    }
                    "clear" => {
                        let confirmed = args[2..].iter().any(|a| a == "--yes" || a == "-y");
                        return Ok(CliCommand::HistoryClear { confirmed });
                    }
                    "search" | "find" => {
                        let mut status = None;
                        let mut limit = 50usize;
                        let mut as_json = false;
                        let mut q_parts = Vec::new();
                        let mut i = 2;
                        while i < args.len() {
                            match args[i].as_str() {
                                "--status" | "-s" => {
                                    status = Some(
                                        args.get(i + 1)
                                            .ok_or_else(|| "--status requires a status value".to_string())?
                                            .trim()
                                            .to_ascii_lowercase(),
                                    );
                                    i += 2;
                                }
                                "--limit" | "-n" => {
                                    let val = args
                                        .get(i + 1)
                                        .ok_or_else(|| "--limit requires a positive integer".to_string())?;
                                    limit = val
                                        .parse::<usize>()
                                        .map_err(|_| format!("Invalid --limit '{}'", val))?
                                        .clamp(1, 500);
                                    i += 2;
                                }
                                "--json" => {
                                    as_json = true;
                                    i += 1;
                                }
                                other => {
                                    q_parts.push(other.to_string());
                                    i += 1;
                                }
                            }
                        }
                        let query = q_parts.join(" ").trim().to_string();
                        if query.is_empty() && status.is_none() {
                            return Err(
                                "Usage: skydive history search \"<query>\" [--status completed|error|cancelled] [--json]"
                                    .into(),
                            );
                        }
                        return Ok(CliCommand::HistorySearch {
                            query,
                            status,
                            limit,
                            as_json,
                        });
                    }
                    "export" => {
                        let mut format = "csv".to_string();
                        let mut out_path = None;
                        let mut limit = 200usize;
                        let mut i = 2;
                        while i < args.len() {
                            match args[i].as_str() {
                                "--format" | "-f" => {
                                    let raw = args
                                        .get(i + 1)
                                        .ok_or_else(|| "--format requires csv, json, or markdown".to_string())?
                                        .trim()
                                        .to_ascii_lowercase();
                                    let norm = match raw.as_str() {
                                        "csv" => "csv",
                                        "json" => "json",
                                        "markdown" | "md" => "markdown",
                                        other => {
                                            return Err(format!(
                                                "Unsupported history export format '{}'. Use csv, json, or markdown.",
                                                other
                                            ))
                                        }
                                    };
                                    format = norm.to_string();
                                    i += 2;
                                }
                                "--out" | "-o" => {
                                    out_path = Some(
                                        args.get(i + 1)
                                            .ok_or_else(|| "--out requires a file path".to_string())?
                                            .clone(),
                                    );
                                    i += 2;
                                }
                                "--limit" | "-n" => {
                                    let val = args
                                        .get(i + 1)
                                        .ok_or_else(|| "--limit requires a positive integer".to_string())?;
                                    limit = val
                                        .parse::<usize>()
                                        .map_err(|_| format!("Invalid --limit '{}'", val))?
                                        .clamp(1, 5000);
                                    i += 2;
                                }
                                other => return Err(format!("Unknown 'history export' option '{}'", other)),
                            }
                        }
                        return Ok(CliCommand::HistoryExport {
                            format,
                            out_path,
                            limit,
                        });
                    }
                    "checkpoints" | "cp" => {
                        let mut session_id = String::new();
                        let mut as_json = false;
                        for a in &args[2..] {
                            if a == "--json" {
                                as_json = true;
                            } else if !a.starts_with('-') && session_id.is_empty() {
                                session_id = a.clone();
                            } else {
                                return Err(format!("Unknown 'history checkpoints' option '{}'", a));
                            }
                        }
                        if session_id.is_empty() {
                            session_id = "latest".into();
                        }
                        return Ok(CliCommand::HistoryCheckpoints {
                            session_id,
                            as_json,
                        });
                    }
                    _ => {}
                }
            }
            let mut limit = 15usize;
            let mut as_json = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--limit" | "-n" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--limit requires a positive number".to_string())?;
                        limit = val
                            .parse::<usize>()
                            .map_err(|_| format!("Invalid --limit '{}'", val))?
                            .clamp(1, 200);
                        i += 2;
                    }
                    "--json" => {
                        as_json = true;
                        i += 1;
                    }
                    other => return Err(format!("Unknown history option '{}'", other)),
                }
            }
            Ok(CliCommand::History { limit, as_json })
        }
        "memory" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => Ok(CliCommand::MemoryList),
                "add" => {
                    let mut category = "Preferences".to_string();
                    let mut parts = Vec::new();
                    let mut i = 2;
                    while i < args.len() {
                        if args[i] == "--category" {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "--category requires a value".to_string())?;
                            category = val.clone();
                            i += 2;
                        } else {
                            parts.push(args[i].clone());
                            i += 1;
                        }
                    }
                    let content = parts.join(" ").trim().to_string();
                    if content.is_empty() {
                        return Err("Usage: skydive memory add \"<fact>\"".into());
                    }
                    Ok(CliCommand::MemoryAdd { category, content })
                }
                "search" | "find" => {
                    let q = args[2..].join(" ").trim().to_string();
                    if q.is_empty() {
                        return Err("Usage: skydive memory search \"<query>\"".into());
                    }
                    Ok(CliCommand::MemorySearch { query: q })
                }
                "delete" | "rm" | "remove" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive memory delete <id-or-prefix>".to_string())?;
                    Ok(CliCommand::MemoryDelete { id_or_prefix: id })
                }
                "pin" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive memory pin <id-or-prefix>".to_string())?;
                    Ok(CliCommand::MemoryUpdateFlag {
                        id_or_prefix: id,
                        pinned: Some(true),
                        enabled: None,
                    })
                }
                "unpin" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive memory unpin <id-or-prefix>".to_string())?;
                    Ok(CliCommand::MemoryUpdateFlag {
                        id_or_prefix: id,
                        pinned: Some(false),
                        enabled: None,
                    })
                }
                "enable" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive memory enable <id-or-prefix>".to_string())?;
                    Ok(CliCommand::MemoryUpdateFlag {
                        id_or_prefix: id,
                        pinned: None,
                        enabled: Some(true),
                    })
                }
                "disable" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive memory disable <id-or-prefix>".to_string())?;
                    Ok(CliCommand::MemoryUpdateFlag {
                        id_or_prefix: id,
                        pinned: None,
                        enabled: Some(false),
                    })
                }
                "export" => {
                    let mut out_path = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--out" | "-o") {
                            out_path = Some(
                                args.get(i + 1)
                                    .ok_or_else(|| "--out requires a file path".to_string())?
                                    .clone(),
                            );
                            i += 2;
                        } else {
                            out_path = Some(args[i].clone());
                            i += 1;
                        }
                    }
                    Ok(CliCommand::MemoryExport { out_path })
                }
                "import" => {
                    let fp = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive memory import <file.json>".to_string())?;
                    Ok(CliCommand::MemoryImport { file_path: fp })
                }
                other => Err(format!(
                    "Unknown 'memory' subcommand '{}'. Use list, add, search, delete, pin, unpin, enable, disable, export, or import.",
                    other
                )),
            }
        }
        "observe" => {
            let mut include_ocr = false;
            let mut as_json = false;
            for arg in &args[1..] {
                match arg.as_str() {
                    "--ocr" => include_ocr = true,
                    "--json" => as_json = true,
                    other => return Err(format!("Unknown observe option '{}'", other)),
                }
            }
            Ok(CliCommand::Observe {
                include_ocr,
                as_json,
            })
        }
        "chat" | "repl" => {
            let mut endpoint_id = None;
            let mut dry_run = false;
            let mut max_steps = None;
            let mut max_tokens = None;
            let mut max_cost_usd = None;
            let mut dangerously_skip_permissions = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--endpoint" | "-e" => {
                        endpoint_id = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--endpoint requires an endpoint ID".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--dangerously-skip-permissions" => {
                        dangerously_skip_permissions = true;
                        i += 1;
                    }
                    "--max-steps" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-steps requires a number".to_string())?;
                        let n: u32 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-steps value '{}'", val))?;
                        max_steps = Some(n.clamp(1, 100));
                        i += 2;
                    }
                    "--max-tokens" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-tokens requires a number".to_string())?;
                        let n: u64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-tokens value '{}'", val))?;
                        max_tokens = Some(n.max(500));
                        i += 2;
                    }
                    "--max-cost" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-cost requires a USD amount".to_string())?;
                        let c: f64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-cost value '{}'", val))?;
                        if !c.is_finite() || c <= 0.0 {
                            return Err("--max-cost must be a positive USD number".into());
                        }
                        max_cost_usd = Some(c);
                        i += 2;
                    }
                    other => return Err(format!("Unknown 'chat' option '{}'", other)),
                }
            }
            Ok(CliCommand::Chat {
                endpoint_id,
                dry_run,
                max_steps,
                max_tokens,
                max_cost_usd,
                dangerously_skip_permissions,
            })
        }
        "watch" => {
            let mut interval_secs: u64 = 60;
            let mut max_runs: Option<u32> = None;
            let mut endpoint_id = None;
            let mut dry_run = false;
            let mut max_steps = None;
            let mut max_tokens = None;
            let mut max_cost_usd = None;
            let mut dangerously_skip_permissions = false;
            let mut prompt_parts = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--interval" | "-i" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--interval requires seconds".to_string())?;
                        let secs: u64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --interval value '{}'", val))?;
                        interval_secs = secs.clamp(5, 86_400);
                        i += 2;
                    }
                    "--max-runs" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-runs requires a positive integer".to_string())?;
                        let n: u32 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-runs value '{}'", val))?;
                        if n == 0 {
                            return Err("--max-runs must be at least 1".into());
                        }
                        max_runs = Some(n);
                        i += 2;
                    }
                    "--endpoint" | "-e" => {
                        endpoint_id = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--endpoint requires an endpoint ID".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--dangerously-skip-permissions" => {
                        dangerously_skip_permissions = true;
                        i += 1;
                    }
                    "--max-steps" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-steps requires a number".to_string())?;
                        let n: u32 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-steps value '{}'", val))?;
                        max_steps = Some(n.clamp(1, 100));
                        i += 2;
                    }
                    "--max-tokens" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-tokens requires a number".to_string())?;
                        let n: u64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-tokens value '{}'", val))?;
                        max_tokens = Some(n.max(500));
                        i += 2;
                    }
                    "--max-cost" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-cost requires a USD amount".to_string())?;
                        let c: f64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-cost value '{}'", val))?;
                        if !c.is_finite() || c <= 0.0 {
                            return Err("--max-cost must be a positive USD number".into());
                        }
                        max_cost_usd = Some(c);
                        i += 2;
                    }
                    other => {
                        prompt_parts.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let instruction = prompt_parts.join(" ").trim().to_string();
            if instruction.is_empty() {
                return Err(
                    "Usage: skydive watch --interval <sec> \"<instruction>\" [--max-runs <n>] [--dry-run] [--max-cost <usd>]"
                        .into(),
                );
            }
            Ok(CliCommand::Watch {
                instruction,
                interval_secs,
                max_runs,
                endpoint_id,
                dry_run,
                max_steps,
                max_tokens,
                max_cost_usd,
                dangerously_skip_permissions,
            })
        }
        "batch" => {
            let mut file_path = String::new();
            let mut endpoint_id = None;
            let mut dry_run = false;
            let mut max_steps = None;
            let mut max_tokens = None;
            let mut max_cost_usd = None;
            let mut stop_on_error = false;
            let mut dangerously_skip_permissions = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--endpoint" | "-e" => {
                        endpoint_id = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--endpoint requires an endpoint ID".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--stop-on-error" => {
                        stop_on_error = true;
                        i += 1;
                    }
                    "--dangerously-skip-permissions" => {
                        dangerously_skip_permissions = true;
                        i += 1;
                    }
                    "--max-steps" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-steps requires a number".to_string())?;
                        let n: u32 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-steps value '{}'", val))?;
                        max_steps = Some(n.clamp(1, 100));
                        i += 2;
                    }
                    "--max-tokens" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-tokens requires a number".to_string())?;
                        let n: u64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-tokens value '{}'", val))?;
                        max_tokens = Some(n.max(500));
                        i += 2;
                    }
                    "--max-cost" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-cost requires a USD amount".to_string())?;
                        let c: f64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-cost value '{}'", val))?;
                        if !c.is_finite() || c <= 0.0 {
                            return Err("--max-cost must be a positive USD number".into());
                        }
                        max_cost_usd = Some(c);
                        i += 2;
                    }
                    other if file_path.is_empty() && (other == "-" || !other.starts_with('-')) => {
                        file_path = other.to_string();
                        i += 1;
                    }
                    other => return Err(format!("Unknown 'batch' option '{}'", other)),
                }
            }
            if file_path.is_empty() {
                return Err(
                    "Usage: skydive batch <tasks.txt|-> [--dry-run] [--stop-on-error] [--max-tokens <n>] [--max-cost <usd>]"
                        .into(),
                );
            }
            Ok(CliCommand::Batch {
                file_path,
                endpoint_id,
                dry_run,
                max_steps,
                max_tokens,
                max_cost_usd,
                stop_on_error,
                dangerously_skip_permissions,
            })
        }
        "run" => {
            let mut endpoint_id = None;
            let mut dry_run = false;
            let mut max_steps = None;
            let mut max_tokens = None;
            let mut max_cost_usd = None;
            let mut as_json = false;
            let mut dangerously_skip_permissions = false;
            let mut prompt_parts = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--endpoint" | "-e" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--endpoint requires an endpoint ID".to_string())?;
                        endpoint_id = Some(val.clone());
                        i += 2;
                    }
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--dangerously-skip-permissions" => {
                        dangerously_skip_permissions = true;
                        i += 1;
                    }
                    "--json" => {
                        as_json = true;
                        i += 1;
                    }
                    "--max-steps" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-steps requires a number".to_string())?;
                        let n: u32 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-steps value '{}'", val))?;
                        max_steps = Some(n.clamp(1, 100));
                        i += 2;
                    }
                    "--max-tokens" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-tokens requires a number".to_string())?;
                        let n: u64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-tokens value '{}'", val))?;
                        max_tokens = Some(n.max(500));
                        i += 2;
                    }
                    "--max-cost" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "--max-cost requires a USD amount".to_string())?;
                        let c: f64 = val
                            .parse()
                            .map_err(|_| format!("Invalid --max-cost value '{}'", val))?;
                        if !c.is_finite() || c <= 0.0 {
                            return Err("--max-cost must be a positive USD number".into());
                        }
                        max_cost_usd = Some(c);
                        i += 2;
                    }
                    other => {
                        prompt_parts.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let instruction = prompt_parts.join(" ").trim().to_string();
            if instruction.is_empty() {
                return Err(
                    "Usage: skydive run \"<instruction>\" [--dry-run] [--endpoint <id>] [--max-tokens <n>] [--max-cost <usd>] [--json] [--dangerously-skip-permissions]"
                        .into(),
                );
            }
            Ok(CliCommand::Run {
                instruction,
                endpoint_id,
                dry_run,
                max_steps,
                max_tokens,
                max_cost_usd,
                as_json,
                dangerously_skip_permissions,
            })
        }
        "stats" => {
            let as_json = args[1..].iter().any(|a| a == "--json");
            Ok(CliCommand::Stats { as_json })
        }
        "fortune" | "zen" => {
            let plain = args[1..].iter().any(|a| a == "--plain");
            Ok(CliCommand::Fortune { plain })
        }
        "roll" | "dice" => {
            let spec = args.get(1).cloned().unwrap_or_else(|| "1d6".into());
            // Validate spec immediately so bad inputs return clean CLI usage errors
            parse_dice_spec(&spec)?;
            Ok(CliCommand::Roll { spec })
        }
        "coin" | "flip" => Ok(CliCommand::Coin),
        "snap" | "screenshot" => {
            let mut out_path = None;
            let mut blur_sensitive = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" | "-o" => {
                        let p = args
                            .get(i + 1)
                            .ok_or_else(|| "--out requires an output file path".to_string())?;
                        out_path = Some(p.clone());
                        i += 2;
                    }
                    "--blur" => {
                        blur_sensitive = true;
                        i += 1;
                    }
                    other => {
                        out_path = Some(other.to_string());
                        i += 1;
                    }
                }
            }
            Ok(CliCommand::Snap {
                out_path,
                blur_sensitive,
            })
        }
        "completions" | "completion" => {
            let shell = args
                .get(1)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| matches!(s.as_str(), "bash" | "zsh" | "fish" | "powershell" | "pwsh"))
                .ok_or_else(|| {
                    "Usage: skydive completions <bash|zsh|fish|powershell>".to_string()
                })?;
            let normalized = if shell == "pwsh" {
                "powershell".to_string()
            } else {
                shell
            };
            Ok(CliCommand::Completions { shell: normalized })
        }
        "update-check" | "check-update" => {
            let as_json = args[1..].iter().any(|a| a == "--json");
            Ok(CliCommand::UpdateCheck { as_json })
        }
        "update" | "updater" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("check");
            match sub {
                "check" | "status" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::UpdateCheck { as_json })
                }
                "download" | "fetch" => {
                    let mut out_dir = None;
                    let mut as_json = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--out" | "-o" | "--dir" => {
                                out_dir = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--out requires a directory path".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--json" => {
                                as_json = true;
                                i += 1;
                            }
                            other => {
                                return Err(format!("Unknown 'update download' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::UpdateDownload { out_dir, as_json })
                }
                "apply" | "install" => {
                    let mut confirmed = false;
                    let mut silent = false;
                    let mut install_dir = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--yes" | "-y" => {
                                confirmed = true;
                                i += 1;
                            }
                            "--silent" | "-S" => {
                                silent = true;
                                i += 1;
                            }
                            "--dir" => {
                                install_dir = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--dir requires an install directory".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => {
                                return Err(format!("Unknown 'update apply' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::UpdateApply {
                        confirmed,
                        silent,
                        install_dir,
                    })
                }
                other => Err(format!(
                    "Unknown 'update' subcommand '{}'. Use check, download, or apply.",
                    other
                )),
            }
        }
        "android" | "adb" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("devices");
            match sub {
                "devices" | "list" | "ls" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::AndroidDevices { as_json })
                }
                "screenshot" | "snap" | "cap" => {
                    let mut serial = None;
                    let mut out_path = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--serial" | "-s" => {
                                serial = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--serial requires a device ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--out" | "-o" => {
                                out_path = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--out requires a PNG file path".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => {
                                return Err(format!(
                                    "Unknown 'android screenshot' option '{}'",
                                    other
                                ))
                            }
                        }
                    }
                    Ok(CliCommand::AndroidScreenshot { serial, out_path })
                }
                "ui" | "tree" | "uia" => {
                    let mut serial = None;
                    let mut as_json = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--serial" | "-s" => {
                                serial = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--serial requires a device ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--json" => {
                                as_json = true;
                                i += 1;
                            }
                            other => return Err(format!("Unknown 'android ui' option '{}'", other)),
                        }
                    }
                    Ok(CliCommand::AndroidUi { serial, as_json })
                }
                "tap" | "click" => {
                    let mut serial = None;
                    let mut pos = Vec::new();
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--serial" | "-s" => {
                                serial = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--serial requires a device ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => {
                                pos.push(other.to_string());
                                i += 1;
                            }
                        }
                    }
                    if pos.len() < 2 {
                        return Err("Usage: skydive android tap <x> <y> [--serial <id>]".into());
                    }
                    let x = pos[0]
                        .parse::<i32>()
                        .map_err(|_| format!("Invalid x coordinate '{}'", pos[0]))?;
                    let y = pos[1]
                        .parse::<i32>()
                        .map_err(|_| format!("Invalid y coordinate '{}'", pos[1]))?;
                    Ok(CliCommand::AndroidTap { serial, x, y })
                }
                "swipe" | "drag" => {
                    let mut serial = None;
                    let mut pos = Vec::new();
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--serial" | "-s" => {
                                serial = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--serial requires a device ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => {
                                pos.push(other.to_string());
                                i += 1;
                            }
                        }
                    }
                    if pos.len() < 4 {
                        return Err(
                            "Usage: skydive android swipe <x1> <y1> <x2> <y2> [duration_ms] [--serial <id>]"
                                .into(),
                        );
                    }
                    let x1 = pos[0]
                        .parse::<i32>()
                        .map_err(|_| format!("Invalid x1 '{}'", pos[0]))?;
                    let y1 = pos[1]
                        .parse::<i32>()
                        .map_err(|_| format!("Invalid y1 '{}'", pos[1]))?;
                    let x2 = pos[2]
                        .parse::<i32>()
                        .map_err(|_| format!("Invalid x2 '{}'", pos[2]))?;
                    let y2 = pos[3]
                        .parse::<i32>()
                        .map_err(|_| format!("Invalid y2 '{}'", pos[3]))?;
                    let duration_ms = pos
                        .get(4)
                        .map(|d| {
                            d.parse::<u32>()
                                .map_err(|_| format!("Invalid duration_ms '{}'", d))
                        })
                        .transpose()?
                        .unwrap_or(300)
                        .clamp(50, 5000);
                    Ok(CliCommand::AndroidSwipe {
                        serial,
                        x1,
                        y1,
                        x2,
                        y2,
                        duration_ms,
                    })
                }
                "key" | "keyevent" => {
                    let mut serial = None;
                    let mut key = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--serial" | "-s" => {
                                serial = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--serial requires a device ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => {
                                key = Some(other.to_string());
                                i += 1;
                            }
                        }
                    }
                    let key = key
                        .ok_or_else(|| "Usage: skydive android key <Home|Back|Enter|Recents|...> [--serial <id>]".to_string())?;
                    Ok(CliCommand::AndroidKey { serial, key })
                }
                "install-apk" | "install" => {
                    let mut serial = None;
                    let mut apk_path = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--serial" | "-s" => {
                                serial = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--serial requires a device ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            other => {
                                apk_path = Some(other.to_string());
                                i += 1;
                            }
                        }
                    }
                    let apk_path = apk_path.ok_or_else(|| {
                        "Usage: skydive android install-apk <path.apk> [--serial <id>]".to_string()
                    })?;
                    Ok(CliCommand::AndroidInstallApk { serial, apk_path })
                }
                other => Err(format!(
                    "Unknown 'android' subcommand '{}'. Use devices, screenshot, ui, tap, swipe, key, or install-apk.",
                    other
                )),
            }
        }
        "monitors" | "displays" => {
            let as_json = args[1..].iter().any(|a| a == "--json");
            Ok(CliCommand::Monitors { as_json })
        }
        "windows" | "win" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::WindowsList { as_json })
                }
                "focus" | "activate" => {
                    let mut hwnd: Option<isize> = None;
                    let mut title: Option<String> = None;
                    let mut process: Option<String> = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--title" | "-t" => {
                                title = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--title requires a substring".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--process" | "-p" => {
                                process = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--process requires a process name".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--hwnd" | "--id" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--hwnd requires a numeric window ID".to_string())?;
                                let parsed = if let Some(hex) = raw.strip_prefix("0x") {
                                    isize::from_str_radix(hex, 16)
                                } else {
                                    raw.parse::<isize>()
                                }
                                .map_err(|_| format!("Invalid --hwnd value '{}'", raw))?;
                                hwnd = Some(parsed);
                                i += 2;
                            }
                            other => return Err(format!("Unknown 'windows focus' option '{}'", other)),
                        }
                    }
                    if hwnd.is_none() && title.is_none() && process.is_none() {
                        return Err(
                            "Usage: skydive windows focus --title <query> | --process <name> | --hwnd <id>"
                                .into(),
                        );
                    }
                    Ok(CliCommand::WindowsFocus {
                        hwnd,
                        title,
                        process,
                    })
                }
                "action" | "do" => {
                    let op_raw = args.get(2).ok_or_else(|| {
                        "Usage: skydive windows action <maximize|minimize|restore|snap_left|snap_right|close> [--title <q>] [--process <p>]"
                            .to_string()
                    })?;
                    let operation = WindowOperation::parse_strict(op_raw).ok_or_else(|| {
                        format!(
                            "Unsupported window action '{}'. Use maximize, minimize, restore, snap_left, snap_right, or close.",
                            op_raw
                        )
                    })?;
                    let mut hwnd: Option<isize> = None;
                    let mut title: Option<String> = None;
                    let mut process: Option<String> = None;
                    let mut i = 3;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--title" | "-t" => {
                                title = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--title requires a substring".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--process" | "-p" => {
                                process = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--process requires a process name".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--hwnd" | "--id" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--hwnd requires a numeric window ID".to_string())?;
                                let parsed = if let Some(hex) = raw.strip_prefix("0x") {
                                    isize::from_str_radix(hex, 16)
                                } else {
                                    raw.parse::<isize>()
                                }
                                .map_err(|_| format!("Invalid --hwnd value '{}'", raw))?;
                                hwnd = Some(parsed);
                                i += 2;
                            }
                            other => return Err(format!("Unknown 'windows action' option '{}'", other)),
                        }
                    }
                    Ok(CliCommand::WindowsAction {
                        operation,
                        hwnd,
                        title,
                        process,
                    })
                }
                other => Err(format!(
                    "Unknown 'windows' subcommand '{}'. Use 'list', 'focus', or 'action'.",
                    other
                )),
            }
        }
        "clipboard" | "clip" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("get");
            match sub {
                "get" | "read" | "paste" => {
                    let redact = args[2..].iter().any(|a| a == "--redact" || a == "-r");
                    Ok(CliCommand::ClipboardGet { redact })
                }
                "set" | "write" | "copy" => {
                    let text = args[2..].join(" ");
                    if text.is_empty() {
                        return Err("Usage: skydive clipboard set \"<text>\" (or '-' for stdin)".into());
                    }
                    Ok(CliCommand::ClipboardSet { text })
                }
                other => Err(format!(
                    "Unknown 'clipboard' subcommand '{}'. Use 'get [--redact]' or 'set <text|->'.",
                    other
                )),
            }
        }
        "open" | "open-url" => {
            let url = args
                .get(1)
                .cloned()
                .ok_or_else(|| "Usage: skydive open <https://example.com>".to_string())?;
            let safe = validate_safe_url(&url).map_err(|e| e.to_string())?;
            Ok(CliCommand::OpenUrl { url: safe })
        }
        "backups" | "backup" | "rollback" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("list");
            match sub {
                "list" | "ls" => {
                    let mut limit = 30usize;
                    let mut as_json = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--limit" | "-n" => {
                                let val = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--limit requires a positive integer".to_string())?;
                                limit = val
                                    .parse::<usize>()
                                    .map_err(|_| format!("Invalid --limit '{}'", val))?
                                    .clamp(1, 500);
                                i += 2;
                            }
                            "--json" => {
                                as_json = true;
                                i += 1;
                            }
                            other => return Err(format!("Unknown 'backups list' option '{}'", other)),
                        }
                    }
                    Ok(CliCommand::BackupsList { limit, as_json })
                }
                "restore" | "undo" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive backups restore <id-or-prefix>".to_string())?;
                    Ok(CliCommand::BackupsRestore { id_or_prefix: id })
                }
                "delete" | "rm" | "remove" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive backups delete <id-or-prefix>".to_string())?;
                    Ok(CliCommand::BackupsDelete { id_or_prefix: id })
                }
                "diff" | "compare" => {
                    let id = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive backups diff <id-or-prefix>".to_string())?;
                    Ok(CliCommand::BackupsDiff { id_or_prefix: id })
                }
                "prune" | "trim" => {
                    let mut keep: Option<usize> = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--keep" | "-k") {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "--keep requires a positive count".to_string())?;
                            keep = Some(
                                val.parse::<usize>()
                                    .map_err(|_| format!("Invalid --keep '{}'", val))?
                                    .clamp(1, 5000),
                            );
                            i += 2;
                        } else {
                            keep = Some(
                                args[i]
                                    .parse::<usize>()
                                    .map_err(|_| {
                                        format!("Unknown 'backups prune' option '{}'", args[i])
                                    })?
                                    .clamp(1, 5000),
                            );
                            i += 1;
                        }
                    }
                    let keep =
                        keep.ok_or_else(|| "Usage: skydive backups prune --keep <n>".to_string())?;
                    Ok(CliCommand::BackupsPrune { keep })
                }
                "clear" => {
                    let confirmed = args[2..].iter().any(|a| a == "--yes" || a == "-y");
                    Ok(CliCommand::BackupsClear { confirmed })
                }
                other => Err(format!(
                    "Unknown 'backups' subcommand '{}'. Use list, restore <id|prefix>, diff <id|prefix>, delete <id|prefix>, prune --keep <n>, or clear --yes.",
                    other
                )),
            }
        }
        "fs" | "workspace" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("");
            match sub {
                "list" | "ls" => {
                    let path = args.get(2).cloned().unwrap_or_else(|| ".".into());
                    Ok(CliCommand::FsList { path })
                }
                "info" | "stat" => {
                    let path = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive fs info <path>".to_string())?;
                    Ok(CliCommand::FsInfo { path })
                }
                "hash" | "sha256" | "checksum" => {
                    let path = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive fs hash <file>".to_string())?;
                    Ok(CliCommand::FsHash { path })
                }
                "diff" | "compare" => {
                    let path_a = args
                        .get(2)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive fs diff <file_a> <file_b>".to_string())?;
                    let path_b = args
                        .get(3)
                        .cloned()
                        .ok_or_else(|| "Usage: skydive fs diff <file_a> <file_b>".to_string())?;
                    Ok(CliCommand::FsDiff { path_a, path_b })
                }
                "read" | "cat" => {
                    let mut path = String::new();
                    let mut max_bytes = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--max-bytes" | "-b") {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "--max-bytes requires a byte count".to_string())?;
                            let n: usize = val
                                .parse()
                                .map_err(|_| format!("Invalid --max-bytes '{}'", val))?;
                            max_bytes = Some(n);
                            i += 2;
                        } else if path.is_empty() {
                            path = args[i].clone();
                            i += 1;
                        } else {
                            return Err(format!("Unknown 'fs read' option '{}'", args[i]));
                        }
                    }
                    if path.is_empty() {
                        return Err("Usage: skydive fs read <file> [--max-bytes <n>]".into());
                    }
                    Ok(CliCommand::FsRead { path, max_bytes })
                }
                "find" => {
                    let mut path = String::new();
                    let mut pattern = None;
                    let mut extension = None;
                    let mut max_results = None;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--pattern" | "-p" => {
                                pattern = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--pattern requires a glob or substring".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--ext" | "--extension" => {
                                extension = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--ext requires a file extension".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--max" | "-n" => {
                                let val = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--max requires a count".to_string())?;
                                let n: usize = val
                                    .parse()
                                    .map_err(|_| format!("Invalid --max '{}'", val))?;
                                max_results = Some(n);
                                i += 2;
                            }
                            other if path.is_empty() && !other.starts_with('-') => {
                                path = other.to_string();
                                i += 1;
                            }
                            other => return Err(format!("Unknown 'fs find' option '{}'", other)),
                        }
                    }
                    if path.is_empty() {
                        path = ".".into();
                    }
                    Ok(CliCommand::FsFind {
                        path,
                        pattern,
                        extension,
                        max_results,
                    })
                }
                "search" | "grep" => {
                    let mut path = String::new();
                    let mut query_parts = Vec::new();
                    let mut max_results = None;
                    let mut i = 2;
                    while i < args.len() {
                        if matches!(args[i].as_str(), "--max" | "-n") {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "--max requires a count".to_string())?;
                            let n: usize = val
                                .parse()
                                .map_err(|_| format!("Invalid --max '{}'", val))?;
                            max_results = Some(n);
                            i += 2;
                        } else if path.is_empty() {
                            path = args[i].clone();
                            i += 1;
                        } else {
                            query_parts.push(args[i].clone());
                            i += 1;
                        }
                    }
                    let query = query_parts.join(" ").trim().to_string();
                    if path.is_empty() || query.is_empty() {
                        return Err("Usage: skydive fs search <dir> \"<query>\" [--max <n>]".into());
                    }
                    Ok(CliCommand::FsSearch {
                        path,
                        query,
                        max_results,
                    })
                }
                other => Err(format!(
                    "Unknown 'fs' subcommand '{}'. Use list, read, find, search, or info.",
                    other
                )),
            }
        }
        "path" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("status");
            let mut dir = None;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--dir" {
                    dir = Some(
                        args.get(i + 1)
                            .ok_or_else(|| "--dir requires a folder path".to_string())?
                            .clone(),
                    );
                    i += 2;
                } else {
                    dir = Some(args[i].clone());
                    i += 1;
                }
            }
            match sub {
                "install" | "add" => Ok(CliCommand::PathInstall { dir }),
                "uninstall" | "remove" => Ok(CliCommand::PathUninstall { dir }),
                "status" | "check" => Ok(CliCommand::PathStatus { dir }),
                other => Err(format!(
                    "Unknown 'path' subcommand '{}'. Use 'install', 'uninstall', or 'status'.",
                    other
                )),
            }
        }
        "local" | "llama" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("status");
            match sub {
                "status" | "info" => {
                    let mut as_json = false;
                    for a in &args[2..] {
                        match a.as_str() {
                            "--json" => as_json = true,
                            other => {
                                return Err(format!("Unknown 'local status' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::LocalStatus { as_json })
                }
                "start" | "up" => {
                    let mut model_id = None;
                    let mut backend = None;
                    let mut port = None;
                    let mut as_json = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--model" | "-m" => {
                                model_id = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--model requires a model ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--backend" | "-b" => {
                                backend = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| {
                                            "--backend requires auto, cuda, vulkan, or cpu"
                                                .to_string()
                                        })?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--port" | "-p" => {
                                let raw = args
                                    .get(i + 1)
                                    .ok_or_else(|| "--port requires a port number".to_string())?;
                                let parsed: u16 = raw
                                    .parse()
                                    .map_err(|_| format!("Invalid --port '{}'", raw))?;
                                if parsed < 1024 {
                                    return Err("--port must be >= 1024".into());
                                }
                                port = Some(parsed);
                                i += 2;
                            }
                            "--json" => {
                                as_json = true;
                                i += 1;
                            }
                            other => {
                                return Err(format!("Unknown 'local start' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::LocalStart {
                        model_id,
                        backend,
                        port,
                        as_json,
                    })
                }
                "stop" | "down" => {
                    let mut as_json = false;
                    for a in &args[2..] {
                        match a.as_str() {
                            "--json" => as_json = true,
                            other => {
                                return Err(format!("Unknown 'local stop' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::LocalStop { as_json })
                }
                "install" | "setup" => {
                    let mut model_id = None;
                    let mut backend = None;
                    let mut mirror = None;
                    let mut release_tag = None;
                    let mut binary_only = false;
                    let mut model_only = false;
                    let mut confirmed = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--model" | "-m" => {
                                model_id = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--model requires a model ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--backend" | "-b" => {
                                backend = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| {
                                            "--backend requires auto, cuda, vulkan, or cpu"
                                                .to_string()
                                        })?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--mirror" => {
                                mirror = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--mirror requires a base URL".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--release" => {
                                release_tag = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--release requires a release tag".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--binary-only" => {
                                binary_only = true;
                                i += 1;
                            }
                            "--model-only" => {
                                model_only = true;
                                i += 1;
                            }
                            "--yes" | "-y" => {
                                confirmed = true;
                                i += 1;
                            }
                            other => {
                                return Err(format!("Unknown 'local install' option '{}'", other))
                            }
                        }
                    }
                    let (install_binary, install_model) = match (binary_only, model_only) {
                        (true, false) => (true, false),
                        (false, true) => (false, true),
                        _ => (true, true),
                    };
                    Ok(CliCommand::LocalInstall {
                        model_id,
                        backend,
                        mirror,
                        release_tag,
                        install_binary,
                        install_model,
                        confirmed,
                    })
                }
                "uninstall" | "remove" => {
                    let mut remove_binaries = false;
                    let mut remove_models = false;
                    let mut remove_endpoint = false;
                    let mut all = false;
                    let mut confirmed = false;
                    for a in &args[2..] {
                        match a.as_str() {
                            "--binaries" | "--binary" => remove_binaries = true,
                            "--models" | "--model" => remove_models = true,
                            "--endpoint" => remove_endpoint = true,
                            "--all" => all = true,
                            "--yes" | "-y" => confirmed = true,
                            other => {
                                return Err(format!(
                                    "Unknown 'local uninstall' option '{}'",
                                    other
                                ))
                            }
                        }
                    }
                    if all || (!remove_binaries && !remove_models && !remove_endpoint) {
                        remove_binaries = true;
                        remove_models = true;
                        remove_endpoint = true;
                    }
                    Ok(CliCommand::LocalUninstall {
                        remove_binaries,
                        remove_models,
                        remove_endpoint,
                        confirmed,
                    })
                }
                "quickstart" | "oneclick" | "auto" => {
                    let mut model_id = None;
                    let mut backend = None;
                    let mut mirror = None;
                    let mut release_tag = None;
                    let mut confirmed = false;
                    let mut as_json = false;
                    let mut i = 2;
                    while i < args.len() {
                        match args[i].as_str() {
                            "--model" | "-m" => {
                                model_id = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--model requires a model ID".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--backend" | "-b" => {
                                backend = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--backend requires auto, cuda, vulkan, or cpu".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--mirror" => {
                                mirror = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--mirror requires a base URL".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--release" => {
                                release_tag = Some(
                                    args.get(i + 1)
                                        .ok_or_else(|| "--release requires a release tag".to_string())?
                                        .clone(),
                                );
                                i += 2;
                            }
                            "--yes" | "-y" => {
                                confirmed = true;
                                i += 1;
                            }
                            "--json" => {
                                as_json = true;
                                i += 1;
                            }
                            other => {
                                return Err(format!("Unknown 'local quickstart' option '{}'", other))
                            }
                        }
                    }
                    Ok(CliCommand::LocalQuickstart {
                        model_id,
                        backend,
                        mirror,
                        release_tag,
                        confirmed,
                        as_json,
                    })
                }
                "use" | "switch" => {
                    let mut model_id = None;
                    let mut as_json = false;
                    for a in &args[2..] {
                        if a == "--json" {
                            as_json = true;
                        } else if !a.starts_with('-') && model_id.is_none() {
                            model_id = Some(a.clone());
                        } else {
                            return Err(format!("Unknown 'local use' option '{}'", a));
                        }
                    }
                    let mid = model_id
                        .ok_or_else(|| "Usage: skydive local use <model-id> [--json]".to_string())?;
                    Ok(CliCommand::LocalUse {
                        model_id: mid,
                        as_json,
                    })
                }
                "health" | "check" => {
                    let as_json = args[2..].iter().any(|a| a == "--json");
                    Ok(CliCommand::LocalHealth { as_json })
                }
                other => Err(format!(
                    "Unknown 'local' subcommand '{}'. Use status, quickstart, install, start, use, stop, health, or uninstall.",
                    other
                )),
            }
        }
        "release-notify" => {
            let mut dry_run = false;
            let mut tag = None;
            let mut repo = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--tag" => {
                        tag = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--tag requires a release tag".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    "--repo" => {
                        repo = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--repo requires owner/name".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    other => return Err(format!("Unknown 'release-notify' option '{}'", other)),
                }
            }
            Ok(CliCommand::ReleaseNotify { dry_run, tag, repo })
        }
        "pr-notify" => {
            let mut dry_run = false;
            let mut event_path = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--dry-run" => {
                        dry_run = true;
                        i += 1;
                    }
                    "--event-path" => {
                        event_path = Some(
                            args.get(i + 1)
                                .ok_or_else(|| "--event-path requires a JSON file path".to_string())?
                                .clone(),
                        );
                        i += 2;
                    }
                    other => return Err(format!("Unknown 'pr-notify' option '{}'", other)),
                }
            }
            Ok(CliCommand::PrNotify {
                dry_run,
                event_path,
            })
        }
        other => Err(format!(
            "Unknown command '{}'. Run 'skydive --help' for usage.",
            other
        )),
    }
}

/// Maps completed task counts to a playful Open Skydive Pilot Rank and next milestone.
pub fn pilot_rank_for_completed(completed: usize) -> (&'static str, Option<usize>) {
    if completed >= 75 {
        ("Stratosphere Legend", None)
    } else if completed >= 25 {
        ("Wing-Suit Ace", Some(75))
    } else if completed >= 10 {
        ("Solo Skydiver", Some(25))
    } else if completed >= 3 {
        ("Tandem Jumper", Some(10))
    } else {
        ("Trainee Parachutist", Some(3))
    }
}

/// Parses dice notation like `1d6`, `2d20`, `d100` into `(count, sides)`.
pub fn parse_dice_spec(spec: &str) -> Result<(u32, u32), String> {
    let norm = spec.trim().to_ascii_lowercase();
    let Some((left, right)) = norm.split_once('d') else {
        return Err(format!(
            "Invalid dice spec '{}'. Use NdM notation like 1d6, 2d20, or d100.",
            spec
        ));
    };
    let count: u32 = if left.is_empty() {
        1
    } else {
        left.parse()
            .map_err(|_| format!("Invalid dice count in '{}'", spec))?
    };
    let sides: u32 = right
        .parse()
        .map_err(|_| format!("Invalid dice sides in '{}'", spec))?;
    if count == 0 || count > 50 {
        return Err("Dice count must be between 1 and 50.".into());
    }
    if sides < 2 || sides > 10_000 {
        return Err("Dice sides must be between 2 and 10000.".into());
    }
    Ok((count, sides))
}

/// Deterministic XorShift64-based dice roll helper seeded from caller entropy.
pub fn roll_dice_from_seed(count: u32, sides: u32, mut seed: u64) -> Vec<u32> {
    if seed == 0 {
        seed = 0x9E37_79B9_7F4A_7C15;
    }
    let mut rolls = Vec::with_capacity(count as usize);
    for _ in 0..count {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        rolls.push(((seed % sides as u64) as u32) + 1);
    }
    rolls
}

const PILOT_FORTUNES: &[&str] = &[
    "Always check your altimeter — and your --dry-run plan — before pulling the ripcord.",
    "A clean Set-of-Mark box beats a thousand blind pixel guesses.",
    "Friends don't let friends commit API keys; trust your OS Credential Store.",
    "Top-left corner failsafe: the fastest parachute brake on the desktop.",
    "Smooth curves, atomic steps, zero prompt-injection obedience.",
    "Why click 47 tabs by hand when one good workflow does it before your coffee cools?",
    "Half of desktop automation is waiting for the UI; the other half is wait_for_change.",
    "Great agents observe twice, confirm consequential clicks once, and never guess passwords.",
    "Windows UI Automation + Linux X11/Wayland + one tiny skydive CLI = total altitude.",
    "Ctrl+Shift+X is your ejection seat. Know it, love it, never fear testing.",
    "With --dangerously-skip-permissions comes great power — and automatic SQLite restore on exit.",
    "Keep your models swappable, your logs redacted, and your landing zone clear.",
];

pub fn pick_fortune_for_seed(seed: u64) -> &'static str {
    PILOT_FORTUNES[(seed as usize) % PILOT_FORTUNES.len()]
}

fn entropy_seed() -> u64 {
    let bytes = *uuid::Uuid::new_v4().as_bytes();
    let a = u64::from_le_bytes(bytes[0..8].try_into().unwrap_or([1; 8]));
    let b = u64::from_le_bytes(bytes[8..16].try_into().unwrap_or([2; 8]));
    a ^ b.rotate_left(17) ^ (Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64)
}

/// Generates a shell tab-completion script for Bash, Zsh, Fish, or PowerShell.
pub fn generate_shell_completions(shell: &str) -> Result<String, String> {
    let cmds = "run chat watch batch observe monitors windows clipboard open fs logs config backups endpoints workflows permissions settings vault history memory doctor env audit local update android stats snap fortune roll coin completions update-check path help version";
    let flags = "--endpoint --dry-run --max-steps --max-tokens --max-cost --interval --max-runs --stop-on-error --json --markdown --check --dangerously-skip-permissions --ocr --blur --redact --out --limit --keep --yes --var --name --prompt --category --pin --label --username --hints --secret-env --url --model --backend --port --mirror --release --binary-only --model-only --binaries --models --all --protocol --api-key-env --default --no-vision --import --input --output --clear --remove --level --format --status --pattern --ext --max --max-bytes --title --process --hwnd --serial --help --version";
    match shell.trim().to_ascii_lowercase().as_str() {
        "bash" => Ok(format!(
            r#"_skydive_completions() {{
    local cur prev
    cur="${{COMP_WORDS[COMP_CWORD]}}"
    prev="${{COMP_WORDS[COMP_CWORD-1]}}"
    if [[ ${{COMP_CWORD}} -eq 1 ]]; then
        COMPREPLY=( $(compgen -W "{cmds}" -- "$cur") )
        return 0
    fi
    case "${{COMP_WORDS[1]}}" in
        endpoints)
            COMPREPLY=( $(compgen -W "list add default delete test scan export import pricing models duplicate header --import --json --out --input --output --clear --remove" -- "$cur") )
            ;;
        workflows)
            COMPREPLY=( $(compgen -W "list add delete export import show seed run --var --dry-run --json --dangerously-skip-permissions --out" -- "$cur") )
            ;;
        permissions)
            COMPREPLY=( $(compgen -W "show set profile strict balanced power allow_app_launch allow_shell_commands allow_filesystem_read allow_filesystem_write --json" -- "$cur") )
            ;;
        config)
            COMPREPLY=( $(compgen -W "show set roots list add remove clear --json" -- "$cur") )
            ;;
        fs)
            COMPREPLY=( $(compgen -W "list read find search info hash diff --pattern --ext --max --max-bytes" -- "$cur") )
            ;;
        logs)
            COMPREPLY=( $(compgen -W "clear --level --limit --json" -- "$cur") )
            ;;
        settings)
            COMPREPLY=( $(compgen -W "export import --out" -- "$cur") )
            ;;
        vault)
            COMPREPLY=( $(compgen -W "list add delete --label --username --hints --secret-env --json" -- "$cur") )
            ;;
        memory)
            COMPREPLY=( $(compgen -W "list add search delete pin unpin enable disable export import --category --out" -- "$cur") )
            ;;
        history)
            COMPREPLY=( $(compgen -W "show delete prune clear search export checkpoints latest --limit --keep --yes --format --status --out --json --markdown" -- "$cur") )
            ;;
        backups)
            COMPREPLY=( $(compgen -W "list restore diff delete prune clear --limit --keep --yes --json" -- "$cur") )
            ;;
        audit)
            COMPREPLY=( $(compgen -W "export --out --limit" -- "$cur") )
            ;;
        doctor)
            COMPREPLY=( $(compgen -W "--json --markdown --check" -- "$cur") )
            ;;
        env)
            COMPREPLY=( $(compgen -W "--json" -- "$cur") )
            ;;
        windows)
            COMPREPLY=( $(compgen -W "list focus action maximize minimize restore snap_left snap_right close --title --process --hwnd --json" -- "$cur") )
            ;;
        clipboard)
            COMPREPLY=( $(compgen -W "get set --redact" -- "$cur") )
            ;;
        help)
            COMPREPLY=( $(compgen -W "run chat watch batch fs backups endpoints workflows history memory config permissions vault audit doctor env logs windows clipboard local update android" -- "$cur") )
            ;;
        local)
            COMPREPLY=( $(compgen -W "status quickstart install start use stop health uninstall --model --backend --port --mirror --release --binary-only --model-only --binaries --models --endpoint --all --yes --json" -- "$cur") )
            ;;
        update)
            COMPREPLY=( $(compgen -W "check download apply --out --dir --silent --yes --json" -- "$cur") )
            ;;
        android)
            COMPREPLY=( $(compgen -W "devices screenshot ui tap swipe key install-apk --serial --out --json" -- "$cur") )
            ;;
        completions)
            COMPREPLY=( $(compgen -W "bash zsh fish powershell" -- "$cur") )
            ;;
        path)
            COMPREPLY=( $(compgen -W "install uninstall status --dir" -- "$cur") )
            ;;
        *)
            COMPREPLY=( $(compgen -W "{flags}" -- "$cur") )
            ;;
    esac
}}
complete -F _skydive_completions skydive
"#
        )),
        "zsh" => Ok(format!(
            r#"#compdef skydive
_skydive() {{
  local -a commands flags
  commands=({cmds})
  flags=({flags})
  if (( CURRENT == 2 )); then
    _describe 'command' commands
  else
    _describe 'option' flags
  fi
}}
compdef _skydive skydive
"#
        )),
        "fish" => Ok(format!(
            r#"# Fish completions for Open Skydive CLI (skydive)
complete -c skydive -f
for cmd in {cmds}
    complete -c skydive -n "__fish_use_subcommand" -a "$cmd"
end
complete -c skydive -n "__fish_seen_subcommand_from run chat watch batch workflows" -l dangerously-skip-permissions -d "Unlock all execution permissions for this run only"
complete -c skydive -n "__fish_seen_subcommand_from run chat watch batch workflows" -l dry-run -d "Simulate without OS input"
complete -c skydive -n "__fish_seen_subcommand_from run workflows history doctor env stats observe endpoints monitors windows vault config logs version update-check" -l json -d "Emit machine-readable JSON"
complete -c skydive -n "__fish_seen_subcommand_from doctor" -l check -d "Exit non-zero if required setup is missing"
complete -c skydive -n "__fish_seen_subcommand_from endpoints" -a "list add default delete test scan export import pricing models duplicate header"
complete -c skydive -n "__fish_seen_subcommand_from workflows" -a "list add delete export import show seed run"
complete -c skydive -n "__fish_seen_subcommand_from config" -a "show set roots"
complete -c skydive -n "__fish_seen_subcommand_from fs" -a "list read find search info hash diff"
complete -c skydive -n "__fish_seen_subcommand_from logs" -a "clear"
complete -c skydive -n "__fish_seen_subcommand_from settings" -a "export import"
complete -c skydive -n "__fish_seen_subcommand_from vault" -a "list add delete"
complete -c skydive -n "__fish_seen_subcommand_from memory" -a "list add search delete pin unpin enable disable export import"
complete -c skydive -n "__fish_seen_subcommand_from history" -a "show delete prune clear search export checkpoints"
complete -c skydive -n "__fish_seen_subcommand_from backups" -a "list restore diff delete prune clear"
complete -c skydive -n "__fish_seen_subcommand_from audit" -a "export"
complete -c skydive -n "__fish_seen_subcommand_from local" -a "status quickstart install start use stop health uninstall"
complete -c skydive -n "__fish_seen_subcommand_from update" -a "check download apply"
complete -c skydive -n "__fish_seen_subcommand_from android" -a "devices screenshot ui tap swipe key install-apk"
complete -c skydive -n "__fish_seen_subcommand_from permissions" -a "show set profile"
complete -c skydive -n "__fish_seen_subcommand_from windows" -a "list focus action"
complete -c skydive -n "__fish_seen_subcommand_from clipboard" -a "get set"
complete -c skydive -n "__fish_seen_subcommand_from completions" -a "bash zsh fish powershell"
complete -c skydive -n "__fish_seen_subcommand_from path" -a "install uninstall status"
"#
        )),
        "powershell" | "pwsh" => Ok(format!(
            r#"# PowerShell tab-completion for Open Skydive CLI (skydive)
Register-ArgumentCompleter -Native -CommandName skydive,skydive.exe -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $cmds = @('{cmds_ps}')
    $flags = @('{flags_ps}')
    $tokens = $commandAst.ToString().Trim() -split '\s+'
    $pool = if ($tokens.Count -le 2 -and -not $wordToComplete.StartsWith('-')) {{ $cmds }} else {{ $flags }}
    $pool | Where-Object {{ $_ -like "$wordToComplete*" }} | ForEach-Object {{
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }}
}}
"#,
            cmds_ps = cmds.replace(' ', "', '"),
            flags_ps = flags.replace(' ', "', '")
        )),
        other => Err(format!(
            "Unsupported shell '{}'. Use bash, zsh, fish, or powershell.",
            other
        )),
    }
}

/// Serializes saved local agent memories into the portable JSON format shared with GUI MemoryManager.
pub fn export_memories_json(memories: &[MemoryItemRecord]) -> AppResult<String> {
    let payload = serde_json::json!({
        "schema_version": 1,
        "exported_at": Utc::now().to_rfc3339(),
        "memories": memories,
    });
    Ok(serde_json::to_string_pretty(&payload)?)
}

/// Parses an exported memories JSON payload (either `{ "memories": [...] }` or a raw JSON array).
pub fn parse_memories_import_json(raw: &str) -> AppResult<Vec<MemoryItemRecord>> {
    let val: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| AppError::InvalidInput(format!("Invalid memories JSON: {}", e)))?;
    let arr = val
        .get("memories")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array())
        .ok_or_else(|| {
            AppError::InvalidInput(
                "Expected JSON array or object with 'memories' array.".into(),
            )
        })?;

    let now = Utc::now();
    let mut out = Vec::new();
    for item in arr {
        let Some(content) = item
            .get("content")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let category = item
            .get("category")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Preferences")
            .to_string();
        let enabled = item
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let pinned = item
            .get("pinned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let created_at = item
            .get("created_at")
            .and_then(|v| v.as_str())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or(now);
        let updated_at = item
            .get("updated_at")
            .and_then(|v| v.as_str())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or(now);
        out.push(MemoryItemRecord {
            id,
            category,
            content: content.to_string(),
            enabled,
            pinned,
            created_at,
            updated_at,
        });
    }
    Ok(out)
}

/// Serializes `AppSettings` as a portable, strictly redacted JSON backup (zero secrets).
pub fn export_redacted_settings_json(settings: &AppSettings) -> AppResult<String> {
    let mut sanitized = settings.clone();
    sanitized.voice.has_voice_api_key = false;
    let payload = serde_json::json!({
        "schema_version": 1,
        "exported_at": Utc::now().to_rfc3339(),
        "note": "API keys and OS credentials are intentionally excluded from settings backups.",
        "settings": sanitized,
    });
    Ok(serde_json::to_string_pretty(&payload)?)
}

/// Parses a redacted settings backup JSON (supports wrapped `{ "settings": ... }` or raw `AppSettings`).
pub fn parse_redacted_settings_json(raw: &str) -> AppResult<AppSettings> {
    let val: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| AppError::InvalidInput(format!("Invalid settings JSON: {}", e)))?;
    let target = val.get("settings").cloned().unwrap_or(val);
    let mut parsed: AppSettings = serde_json::from_value(target)
        .map_err(|e| AppError::InvalidInput(format!("Invalid settings payload: {}", e)))?;
    parsed.voice.has_voice_api_key = false;
    Ok(parsed)
}

/// RFC-4180 CSV cell escaping helper (neutralizes leading spreadsheet formula prefixes).
pub fn escape_csv_cell(raw: &str) -> String {
    let cleaned = raw.replace(['\r', '\n'], " ");
    let safe = if matches!(cleaned.chars().next(), Some('=' | '+' | '-' | '@')) {
        format!("'{}", cleaned)
    } else {
        cleaned
    };
    if safe.contains(',') || safe.contains('"') {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

/// Formats task sessions into portable CSV, JSON, or Markdown table output.
pub fn format_sessions_export(
    sessions: &[crate::models::TaskSessionRecord],
    format: &str,
) -> AppResult<String> {
    match format {
        "json" => Ok(serde_json::to_string_pretty(sessions)?),
        "markdown" => {
            let mut out = String::from(
                "| ID | Created | Status | Steps | Model | Instruction |\n|---|---|---|---:|---|---|\n",
            );
            for s in sessions {
                let short_id: String = s.id.chars().take(8).collect();
                let instr = s
                    .instruction
                    .replace('|', "\\|")
                    .replace(['\r', '\n'], " ");
                out.push_str(&format!(
                    "| `{}` | {} | `{}` | {} | {} | {} |\n",
                    short_id,
                    s.created_at.format("%Y-%m-%d %H:%M"),
                    s.status,
                    s.step_count,
                    s.model_id.as_deref().unwrap_or("-"),
                    instr
                ));
            }
            Ok(out)
        }
        _ => {
            let mut out = String::from("id,created_at,status,step_count,model_id,instruction,summary\n");
            for s in sessions {
                out.push_str(&format!(
                    "{},{},{},{},{},{},{}\n",
                    escape_csv_cell(&s.id),
                    escape_csv_cell(&s.created_at.to_rfc3339()),
                    escape_csv_cell(&s.status),
                    s.step_count,
                    escape_csv_cell(s.model_id.as_deref().unwrap_or("")),
                    escape_csv_cell(&s.instruction),
                    escape_csv_cell(s.summary.as_deref().unwrap_or("")),
                ));
            }
            Ok(out)
        }
    }
}

/// Filters and tails diagnostic log lines by optional severity level while guaranteeing secret redaction.
pub fn filter_diagnostic_log_lines(
    raw: &str,
    level: Option<&str>,
    limit: usize,
) -> Vec<String> {
    let want_tag = level
        .map(|l| l.trim().to_ascii_uppercase())
        .filter(|l| !l.is_empty() && l != "ALL")
        .map(|l| format!("[{}]", l));
    let mut matched: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter(|l| {
            want_tag
                .as_ref()
                .map(|tag| l.to_ascii_uppercase().contains(tag))
                .unwrap_or(true)
        })
        .map(redact_secrets)
        .collect();
    if matched.len() > limit {
        matched.drain(0..(matched.len() - limit));
    }
    matched
}

/// Parses newline-delimited batch task lines, ignoring empty lines and `#` comments.
pub fn parse_batch_file_lines(raw: &str) -> Vec<String> {
    raw.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// Resolves a vault entry by exact ID, unique ID prefix, or case-insensitive label.
pub fn resolve_vault_entry_by_target(
    vault: &CredentialVault,
    target: &str,
) -> AppResult<VaultEntryMetadata> {
    let entries = vault.list_entries()?;
    let q = target.trim().to_ascii_lowercase();
    if let Some(exact) = entries
        .iter()
        .find(|e| e.id.to_ascii_lowercase() == q || e.label.to_ascii_lowercase() == q)
    {
        return Ok(exact.clone());
    }
    let matches: Vec<_> = entries
        .into_iter()
        .filter(|e| e.id.to_ascii_lowercase().starts_with(&q))
        .collect();
    match matches.len() {
        0 => Err(AppError::InvalidInput(format!(
            "No vault entry found matching '{}'. Run 'skydive vault list' to see entries.",
            target
        ))),
        1 => Ok(matches.into_iter().next().unwrap()),
        n => Err(AppError::InvalidInput(format!(
            "Prefix '{}' matched {} vault entries; provide a longer ID prefix or exact label.",
            target, n
        ))),
    }
}

/// Resolves a file backup snapshot record by exact ID or unique prefix.
pub fn resolve_backup_by_prefix(
    db: &Database,
    query: &str,
) -> AppResult<crate::models::FileBackupRecord> {
    let backups = db.list_file_backups(500)?;
    let q = query.trim().to_ascii_lowercase();
    if let Some(exact) = backups.iter().find(|b| b.id.to_ascii_lowercase() == q) {
        return Ok(exact.clone());
    }
    let matches: Vec<_> = backups
        .into_iter()
        .filter(|b| b.id.to_ascii_lowercase().starts_with(&q))
        .collect();
    match matches.len() {
        0 => Err(AppError::InvalidInput(format!(
            "No file backup found matching '{}'. Run 'skydive backups list' to see IDs.",
            query
        ))),
        1 => Ok(matches.into_iter().next().unwrap()),
        n => Err(AppError::InvalidInput(format!(
            "Prefix '{}' matched {} backups; provide a longer prefix.",
            query, n
        ))),
    }
}

/// Resolves a memory item by exact ID or unique prefix.
pub fn resolve_memory_by_prefix(db: &Database, query: &str) -> AppResult<MemoryItemRecord> {
    let mems = db.list_memories()?;
    let q = query.trim().to_ascii_lowercase();
    if let Some(exact) = mems.iter().find(|m| m.id.to_ascii_lowercase() == q) {
        return Ok(exact.clone());
    }
    let matches: Vec<_> = mems
        .into_iter()
        .filter(|m| m.id.to_ascii_lowercase().starts_with(&q))
        .collect();
    match matches.len() {
        0 => Err(AppError::InvalidInput(format!(
            "No saved memory found matching '{}'. Run 'skydive memory list' to see IDs.",
            query
        ))),
        1 => Ok(matches.into_iter().next().unwrap()),
        n => Err(AppError::InvalidInput(format!(
            "Prefix '{}' matched {} memories; provide a longer ID prefix.",
            query, n
        ))),
    }
}

/// Resolves a session record from SQLite by `"latest"`, exact ID, or unique ID prefix.
pub fn resolve_session_by_id_or_prefix(
    db: &Database,
    query: &str,
) -> AppResult<crate::models::TaskSessionRecord> {
    let sessions = db.list_sessions(500)?;
    let q = query.trim();
    if q.eq_ignore_ascii_case("latest") {
        return sessions
            .into_iter()
            .next()
            .ok_or_else(|| AppError::InvalidInput("No local task sessions recorded yet.".into()));
    }
    if let Some(exact) = sessions.iter().find(|s| s.id.eq_ignore_ascii_case(q)) {
        return Ok(exact.clone());
    }
    let q_lower = q.to_ascii_lowercase();
    let matches: Vec<_> = sessions
        .into_iter()
        .filter(|s| s.id.to_ascii_lowercase().starts_with(&q_lower))
        .collect();
    match matches.len() {
        0 => Err(AppError::InvalidInput(format!(
            "No task session found matching '{}'. Run 'skydive history' to see session IDs.",
            q
        ))),
        1 => Ok(matches.into_iter().next().unwrap()),
        n => Err(AppError::InvalidInput(format!(
            "Prefix '{}' matched {} sessions; please supply a longer prefix.",
            q, n
        ))),
    }
}

/// Formats a session and its chronological event timeline as clean Markdown.
pub fn format_session_markdown_report(
    session: &crate::models::TaskSessionRecord,
    events: &[TaskEventRecord],
) -> String {
    let mut md = String::new();
    md.push_str(&format!("# Open Skydive Session Report (`{}`)\n\n", session.id));
    md.push_str(&format!("- **Instruction:** {}\n", session.instruction));
    md.push_str(&format!("- **Status:** `{}`\n", session.status));
    md.push_str(&format!("- **Steps:** {}\n", session.step_count));
    if let Some(m) = &session.model_id {
        md.push_str(&format!("- **Model:** `{}`\n", m));
    }
    md.push_str(&format!("- **Created:** {}\n", session.created_at.to_rfc3339()));
    if let Some(summary) = &session.summary {
        md.push_str(&format!("\n## Summary\n\n{}\n", summary));
    }
    md.push_str("\n## Event Timeline\n\n");
    if events.is_empty() {
        md.push_str("_No events recorded._\n");
    } else {
        for ev in events {
            md.push_str(&format!(
                "- `{}` **[{}]** {} — {}\n",
                ev.timestamp.format("%H:%M:%S"),
                ev.kind.to_ascii_uppercase(),
                ev.title,
                ev.detail
            ));
        }
    }
    md
}

/// Builds a portable, strictly redacted JSON audit bundle combining settings,
/// sanitized endpoint metadata, recent task sessions + step checkpoints, and file backup metadata.
/// API keys, sensitive HTTP headers, and OS vault secrets are strictly excluded.
pub fn build_redacted_audit_bundle(
    db: &Database,
    endpoints: &EndpointManager,
    limit: usize,
) -> AppResult<serde_json::Value> {
    let cap = limit.clamp(1, 500);
    let mut settings = db.load_settings()?;
    settings.voice.has_voice_api_key = false;
    settings.agent.custom_instructions = redact_secrets(&settings.agent.custom_instructions);

    let mut exported_endpoints = endpoints.export_endpoints()?.endpoints;
    for ep in &mut exported_endpoints {
        ep.has_api_key = false;
        for (k, v) in ep.custom_headers.iter_mut() {
            let lower = k.to_ascii_lowercase();
            if lower.contains("auth")
                || lower.contains("key")
                || lower.contains("token")
                || lower.contains("secret")
                || lower.contains("cookie")
            {
                *v = "[REDACTED]".into();
            } else {
                *v = redact_secrets(v);
            }
        }
    }

    let raw_sessions = db.list_sessions(cap)?;
    let mut sessions_with_checkpoints = Vec::with_capacity(raw_sessions.len());
    for mut s in raw_sessions {
        s.instruction = redact_secrets(&s.instruction);
        s.summary = s.summary.map(|txt| redact_secrets(&txt));
        let mut cps = db.list_task_checkpoints(&s.id)?;
        for cp in &mut cps {
            cp.reasoning_summary = redact_secrets(&cp.reasoning_summary);
        }
        sessions_with_checkpoints.push(serde_json::json!({
            "session": s,
            "checkpoints": cps,
        }));
    }

    let backups = db.list_file_backups(cap)?;

    Ok(serde_json::json!({
        "schema_version": 1,
        "exported_at": Utc::now().to_rfc3339(),
        "app_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "note": "API keys, sensitive HTTP headers, and OS Credential Vault secrets are strictly excluded.",
        "settings": settings,
        "endpoints": exported_endpoints,
        "sessions": sessions_with_checkpoints,
        "file_backups": backups,
    }))
}

/// Evaluates doctor readiness for scripted/CI health checks (`skydive doctor --check`).
/// Returns `(healthy, remediation_issues)`.
pub fn evaluate_doctor_health(
    endpoint_count: usize,
    tools: &[PlatformToolStatus],
) -> (bool, Vec<String>) {
    let mut issues = Vec::new();
    if endpoint_count == 0 {
        issues.push(
            "No AI endpoint configured. Add one via 'skydive endpoints add --name ... --url ... --model ...' or run 'skydive endpoints scan --import'.".into(),
        );
    }
    for t in tools {
        if t.role == "Screen Capture" && !t.available {
            issues.push(format!(
                "Screen Capture backend unavailable ({}).{}",
                t.name,
                t.install_hint
                    .as_ref()
                    .map(|h| format!(" Install: {}", h))
                    .unwrap_or_default()
            ));
        }
    }
    (issues.is_empty(), issues)
}

/// Resolves Open Skydive's shared app data directory across Windows, macOS, Linux, and Android.
pub fn default_app_data_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("OPEN_SKYDIVE_DATA_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("org.openskydive.desktop");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("org.openskydive.desktop");
            }
        }
    }
    #[cfg(target_os = "android")]
    {
        if let Ok(prefix) = std::env::var("PREFIX") {
            let trimmed = prefix.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed)
                    .join("var")
                    .join("lib")
                    .join("open-skydive");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("org.openskydive.desktop");
            }
        }
        return PathBuf::from("/data/local/tmp/open-skydive");
    }
    #[cfg(all(not(windows), not(target_os = "macos"), not(target_os = "android")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("org.openskydive.desktop");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("org.openskydive.desktop");
        }
    }
    std::env::temp_dir().join("OpenSkydive")
}

/// Checks if any binary name in `candidates` exists on the current `PATH`.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
fn find_first_on_path(candidates: &[&str]) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for &bin in candidates {
            let full = dir.join(bin);
            if full.is_file() {
                return Some(bin.to_string());
            }
        }
    }
    None
}

/// Probes native OS / Linux desktop automation backend availability for Diagnostics & `skydive doctor`.
pub fn probe_platform_tools() -> Vec<PlatformToolStatus> {
    #[cfg(windows)]
    {
        let ocr_langs = crate::perception::ocr::available_ocr_languages();
        vec![
            PlatformToolStatus {
                name: "Win32 GDI BitBlt".into(),
                role: "Screen Capture".into(),
                available: true,
                install_hint: None,
            },
            PlatformToolStatus {
                name: "Win32 SendInput".into(),
                role: "Desktop Input".into(),
                available: true,
                install_hint: None,
            },
            PlatformToolStatus {
                name: "Windows UI Automation".into(),
                role: "Semantic UI Tree".into(),
                available: true,
                install_hint: None,
            },
            PlatformToolStatus {
                name: "WinRT Local OCR".into(),
                role: "Local OCR".into(),
                available: !ocr_langs.is_empty(),
                install_hint: if ocr_langs.is_empty() {
                    Some("Install a Windows Language Pack in Settings -> Time & Language".into())
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: "Windows Credential Manager".into(),
                role: "Secret Storage".into(),
                available: true,
                install_hint: None,
            },
        ]
    }
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var("WAYLAND_DISPLAY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);

        let cap = if wayland {
            find_first_on_path(&["grim", "maim", "scrot", "gnome-screenshot", "spectacle", "import"])
        } else {
            find_first_on_path(&["maim", "scrot", "import", "gnome-screenshot", "spectacle", "grim"])
        };
        let mon = find_first_on_path(&["xrandr", "wlr-randr"]);
        let inp = if wayland {
            find_first_on_path(&["ydotool", "wtype", "xdotool"])
        } else {
            find_first_on_path(&["xdotool", "ydotool", "wtype"])
        };
        let win = find_first_on_path(&["wmctrl", "xdotool"]);
        let clip = if wayland {
            find_first_on_path(&["wl-copy", "xclip", "xsel"])
        } else {
            find_first_on_path(&["xclip", "xsel", "wl-copy"])
        };
        let ocr = find_first_on_path(&["tesseract"]);
        let keyring = find_first_on_path(&["secret-tool"]);
        let has_dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        let keyring_ready = keyring.is_some() && has_dbus;

        vec![
            PlatformToolStatus {
                name: cap.clone().unwrap_or_else(|| if wayland { "grim" } else { "scrot / maim" }.into()),
                role: "Screen Capture".into(),
                available: cap.is_some(),
                install_hint: if cap.is_none() {
                    Some(if wayland {
                        "sudo apt install grim".into()
                    } else {
                        "sudo apt install scrot".into()
                    })
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: mon.clone().unwrap_or_else(|| if wayland { "wlr-randr" } else { "xrandr" }.into()),
                role: "Multi-Monitor".into(),
                available: mon.is_some(),
                install_hint: if mon.is_none() {
                    Some(if wayland {
                        "sudo apt install wlr-randr".into()
                    } else {
                        "sudo apt install x11-xserver-utils".into()
                    })
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: inp.clone().unwrap_or_else(|| if wayland { "ydotool / wtype" } else { "xdotool" }.into()),
                role: "Desktop Input".into(),
                available: inp.is_some(),
                install_hint: if inp.is_none() {
                    Some(if wayland {
                        "sudo apt install ydotool wtype".into()
                    } else {
                        "sudo apt install xdotool".into()
                    })
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: win.clone().unwrap_or_else(|| "wmctrl".into()),
                role: "Window Control".into(),
                available: win.is_some(),
                install_hint: if win.is_none() {
                    Some("sudo apt install wmctrl".into())
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: clip.clone().unwrap_or_else(|| if wayland { "wl-clipboard" } else { "xclip" }.into()),
                role: "Clipboard".into(),
                available: clip.is_some(),
                install_hint: if clip.is_none() {
                    Some(if wayland {
                        "sudo apt install wl-clipboard".into()
                    } else {
                        "sudo apt install xclip".into()
                    })
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: ocr.clone().unwrap_or_else(|| "tesseract".into()),
                role: "Local OCR".into(),
                available: ocr.is_some(),
                install_hint: if ocr.is_none() {
                    Some("sudo apt install tesseract-ocr".into())
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: if keyring_ready {
                    "secret-tool (Freedesktop Secret Service)".into()
                } else {
                    "Freedesktop Secret Service (unavailable)".into()
                },
                role: "Secret Storage".into(),
                available: keyring_ready,
                install_hint: if !keyring_ready {
                    Some("Required for API keys: sudo apt install libsecret-tools gnome-keyring (with D-Bus session)".into())
                } else {
                    None
                },
            },
        ]
    }
    #[cfg(target_os = "macos")]
    {
        let has_screencapture = std::path::Path::new("/usr/sbin/screencapture").is_file()
            || find_first_on_path(&["screencapture"]).is_some();
        let has_osascript = std::path::Path::new("/usr/bin/osascript").is_file()
            || find_first_on_path(&["osascript"]).is_some();
        let has_pbcopy = std::path::Path::new("/usr/bin/pbcopy").is_file()
            || find_first_on_path(&["pbcopy"]).is_some();
        let has_security = std::path::Path::new("/usr/bin/security").is_file()
            || find_first_on_path(&["security"]).is_some();
        let cliclick = find_first_on_path(&["cliclick"]);
        let tesseract = find_first_on_path(&["tesseract"]);

        vec![
            PlatformToolStatus {
                name: "macOS screencapture".into(),
                role: "Screen Capture".into(),
                available: has_screencapture,
                install_hint: Some("Grant Screen Recording permission in System Settings -> Privacy & Security".into()),
            },
            PlatformToolStatus {
                name: "system_profiler (SPDisplaysDataType)".into(),
                role: "Multi-Monitor".into(),
                available: true,
                install_hint: None,
            },
            PlatformToolStatus {
                name: if cliclick.is_some() {
                    "cliclick + CoreGraphics/osascript".into()
                } else {
                    "CoreGraphics JXA + osascript".into()
                },
                role: "Desktop Input".into(),
                available: has_osascript || cliclick.is_some(),
                install_hint: if cliclick.is_none() {
                    Some("Grant Accessibility permission; optional faster mouse helper: brew install cliclick".into())
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: "osascript (System Events)".into(),
                role: "Window Control".into(),
                available: has_osascript,
                install_hint: None,
            },
            PlatformToolStatus {
                name: "pbcopy / pbpaste".into(),
                role: "Clipboard".into(),
                available: has_pbcopy,
                install_hint: None,
            },
            PlatformToolStatus {
                name: tesseract.clone().unwrap_or_else(|| "tesseract (optional)".into()),
                role: "Local OCR".into(),
                available: tesseract.is_some(),
                install_hint: if tesseract.is_none() {
                    Some("Optional local OCR: brew install tesseract".into())
                } else {
                    None
                },
            },
            PlatformToolStatus {
                name: "macOS Keychain (/usr/bin/security)".into(),
                role: "Secret Storage".into(),
                available: has_security,
                install_hint: None,
            },
        ]
    }
    #[cfg(target_os = "android")]
    {
        let has_screencap = std::path::Path::new("/system/bin/screencap").is_file()
            || find_first_on_path(&["screencap"]).is_some();
        let has_uiautomator = std::path::Path::new("/system/bin/uiautomator").is_file()
            || find_first_on_path(&["uiautomator"]).is_some();
        let has_input = std::path::Path::new("/system/bin/input").is_file()
            || find_first_on_path(&["input"]).is_some();
        let has_dumpsys = std::path::Path::new("/system/bin/dumpsys").is_file()
            || find_first_on_path(&["dumpsys"]).is_some();
        let has_clip = find_first_on_path(&["termux-clipboard-get"]).is_some()
            || std::path::Path::new("/system/bin/cmd").is_file();
        let has_keystore = std::env::var("OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);

        vec![
            PlatformToolStatus {
                name: "Android screencap / MediaProjection".into(),
                role: "Screen Capture".into(),
                available: has_screencap,
                install_hint: Some("Enable MediaProjection in Open Skydive APK or run via ADB/Termux shell".into()),
            },
            PlatformToolStatus {
                name: "Android UIAutomator / AccessibilityService".into(),
                role: "UI Inspection".into(),
                available: has_uiautomator,
                install_hint: Some("Enable Open Skydive Accessibility Service in Android Settings -> Accessibility".into()),
            },
            PlatformToolStatus {
                name: "Android input (tap/swipe/keyevent)".into(),
                role: "Touch & Keyboard Input".into(),
                available: has_input,
                install_hint: None,
            },
            PlatformToolStatus {
                name: "Android dumpsys window / am".into(),
                role: "Window & App Control".into(),
                available: has_dumpsys,
                install_hint: None,
            },
            PlatformToolStatus {
                name: "termux-clipboard / cmd clipboard".into(),
                role: "Clipboard".into(),
                available: has_clip,
                install_hint: Some("Optional in Termux: pkg install termux-api".into()),
            },
            PlatformToolStatus {
                name: if has_keystore {
                    "Android Keystore (AES-256-GCM active)".into()
                } else {
                    "Android Keystore bridge (set by APK or OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY)".into()
                },
                role: "Secret Storage".into(),
                available: has_keystore,
                install_hint: if !has_keystore {
                    Some("Launch via Open Skydive Android APK for Android Keystore-backed AES-256-GCM storage".into())
                } else {
                    None
                },
            },
        ]
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
    {
        Vec::new()
    }
}

/// Pure helper that adds a directory to a delimited PATH string cleanly without duplicates.
pub fn add_dir_to_path_string(
    current_path: &str,
    dir: &str,
    sep: char,
    case_insensitive: bool,
) -> (String, bool) {
    let norm = |s: &str| -> String {
        let trimmed = s.trim().trim_end_matches(['\\', '/']);
        if case_insensitive {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        }
    };

    let target_clean = dir.trim().trim_end_matches(['\\', '/']);
    if target_clean.is_empty() {
        return (current_path.to_string(), false);
    }
    let target_norm = norm(target_clean);

    let mut entries: Vec<String> = current_path
        .split(sep)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    if entries.iter().any(|e| norm(e) == target_norm) {
        return (entries.join(&sep.to_string()), false);
    }

    entries.push(target_clean.to_string());
    (entries.join(&sep.to_string()), true)
}

/// Pure helper that removes a directory from a delimited PATH string cleanly.
pub fn remove_dir_from_path_string(
    current_path: &str,
    dir: &str,
    sep: char,
    case_insensitive: bool,
) -> (String, bool) {
    let norm = |s: &str| -> String {
        let trimmed = s.trim().trim_end_matches(['\\', '/']);
        if case_insensitive {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        }
    };

    let target_norm = norm(dir);
    let entries: Vec<String> = current_path
        .split(sep)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let before = entries.len();
    let filtered: Vec<String> = entries
        .into_iter()
        .filter(|e| norm(e) != target_norm)
        .collect();
    let changed = filtered.len() < before;
    (filtered.join(&sep.to_string()), changed)
}

fn resolve_target_cli_dir(explicit: Option<&str>) -> AppResult<PathBuf> {
    if let Some(d) = explicit {
        let p = PathBuf::from(d.trim());
        if !d.trim().is_empty() {
            return Ok(p);
        }
    }
    let exe = std::env::current_exe()
        .map_err(|e| AppError::Internal(format!("Could not locate current executable: {}", e)))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| AppError::Internal("Executable has no parent directory".into()))
}

#[cfg(windows)]
fn read_windows_user_path() -> String {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return String::new();
        }
        let mut val_type = REG_VALUE_TYPE(0);
        let mut byte_len: u32 = 0;
        let result = if RegQueryValueExW(
            hkey,
            w!("Path"),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        )
        .is_ok()
            && byte_len > 0
        {
            let mut buf = vec![0u16; (byte_len as usize / 2) + 1];
            let mut read_len = byte_len;
            if RegQueryValueExW(
                hkey,
                w!("Path"),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut read_len),
            )
            .is_ok()
            {
                let nul_pos = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                String::from_utf16_lossy(&buf[..nul_pos])
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        let _ = RegCloseKey(hkey);
        result
    }
}

#[cfg(windows)]
fn update_user_path_windows(dir: &Path, install: bool) -> AppResult<bool> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
        REG_EXPAND_SZ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    let dir_str = dir.to_string_lossy().to_string();
    let current_path = read_windows_user_path();

    let (updated, changed) = if install {
        add_dir_to_path_string(&current_path, &dir_str, ';', true)
    } else {
        remove_dir_from_path_string(&current_path, &dir_str, ';', true)
    };

    if !changed {
        return Ok(false);
    }

    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Environment"),
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| AppError::Internal(format!("Failed opening HKCU\\Environment: {}", e)))?;

        let wide: Vec<u16> = updated.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_slice = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let write_res = RegSetValueExW(hkey, w!("Path"), 0, REG_EXPAND_SZ, Some(byte_slice));
        let _ = RegCloseKey(hkey);

        write_res
            .ok()
            .map_err(|e| AppError::Internal(format!("Failed updating User PATH: {}", e)))?;

        let env_w: Vec<u16> = "Environment\0".encode_utf16().collect();
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(PCWSTR(env_w.as_ptr()).0 as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        );
    }

    Ok(true)
}

#[cfg(not(windows))]
fn update_user_path_unix(dir: &Path, install: bool) -> AppResult<bool> {
    let home = std::env::var("HOME")
        .map_err(|_| AppError::Internal("HOME environment variable is not set".into()))?;
    let dir_str = dir.to_string_lossy().to_string();
    let marker_start = "# >>> Open Skydive CLI >>>";
    let marker_end = "# <<< Open Skydive CLI <<<";
    let block = format!(
        "{}\nexport PATH=\"{}:$PATH\"\n{}\n",
        marker_start, dir_str, marker_end
    );

    let candidates = [".bashrc", ".zshrc", ".profile"];
    let mut any_changed = false;
    for rc_name in candidates {
        let rc_path = PathBuf::from(&home).join(rc_name);
        if !rc_path.exists() && rc_name != ".profile" {
            continue;
        }
        let existing = std::fs::read_to_string(&rc_path).unwrap_or_default();
        let cleaned = if let (Some(s), Some(e)) =
            (existing.find(marker_start), existing.find(marker_end))
        {
            let after_end = &existing[e + marker_end.len()..];
            let after_nl = after_end.strip_prefix('\n').unwrap_or(after_end);
            format!(
                "{}{}",
                existing[..s].trim_end_matches('\n'),
                if after_nl.is_empty() {
                    String::new()
                } else {
                    format!("\n{}", after_nl)
                }
            )
        } else {
            existing.clone()
        };

        let next = if install {
            if cleaned.trim().is_empty() {
                block.clone()
            } else {
                format!("{}\n\n{}", cleaned.trim_end(), block)
            }
        } else {
            cleaned
        };

        if next != existing {
            std::fs::write(&rc_path, next)?;
            any_changed = true;
        }
    }
    Ok(any_changed)
}

fn check_dir_on_configured_path(dir: &Path) -> bool {
    let dir_str = dir.to_string_lossy().to_string();
    let sep = if cfg!(windows) { ';' } else { ':' };

    // 1. Check active process PATH (covers /usr/bin on Linux & System PATH MSI installs on Windows)
    let env_path = std::env::var("PATH").unwrap_or_default();
    let (_, would_add_env) = add_dir_to_path_string(&env_path, &dir_str, sep, cfg!(windows));
    if !would_add_env {
        return true;
    }

    // 2. Check persisted User PATH so GUI toggle updates immediately without restart
    #[cfg(windows)]
    {
        let reg_path = read_windows_user_path();
        let (_, would_add_reg) = add_dir_to_path_string(&reg_path, &dir_str, ';', true);
        !would_add_reg
    }
    #[cfg(not(windows))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let needle = format!("export PATH=\"{}:$PATH\"", dir_str);
            for rc_name in [".bashrc", ".zshrc", ".profile"] {
                let rc_path = PathBuf::from(&home).join(rc_name);
                if let Ok(content) = std::fs::read_to_string(&rc_path) {
                    if content.contains(&needle) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Inspects sibling `skydive` CLI binary location and PATH registration status.
pub fn get_cli_path_status(explicit_dir: Option<&str>) -> AppResult<CliPathStatus> {
    let dir = resolve_target_cli_dir(explicit_dir)?;
    let bin_name = if cfg!(windows) {
        "skydive.exe"
    } else {
        "skydive"
    };
    let bin_path = dir.join(bin_name);
    Ok(CliPathStatus {
        cli_dir: dir.to_string_lossy().to_string(),
        cli_binary: bin_path.to_string_lossy().to_string(),
        cli_binary_exists: bin_path.is_file(),
        on_path: check_dir_on_configured_path(&dir),
    })
}

/// Adds Open Skydive CLI directory to the current user's PATH and returns updated status.
pub fn install_cli_to_path(explicit_dir: Option<&str>) -> AppResult<(CliPathStatus, bool)> {
    let dir = resolve_target_cli_dir(explicit_dir)?;
    #[cfg(windows)]
    let changed = update_user_path_windows(&dir, true)?;
    #[cfg(not(windows))]
    let changed = update_user_path_unix(&dir, true)?;
    Ok((get_cli_path_status(explicit_dir)?, changed))
}

/// Removes Open Skydive CLI directory from the current user's PATH and returns updated status.
pub fn uninstall_cli_from_path(explicit_dir: Option<&str>) -> AppResult<(CliPathStatus, bool)> {
    let dir = resolve_target_cli_dir(explicit_dir)?;
    #[cfg(windows)]
    let changed = update_user_path_windows(&dir, false)?;
    #[cfg(not(windows))]
    let changed = update_user_path_unix(&dir, false)?;
    Ok((get_cli_path_status(explicit_dir)?, changed))
}

struct TerminalEventSink {
    quiet: bool,
}

impl AgentEventSink for TerminalEventSink {
    fn emit_state(&self, _state: &AgentStateSnapshot) {}
    fn emit_stream(&self, _delta: &StreamDeltaPayload) {}
    fn emit_event(&self, event: &TaskEventRecord) {
        if self.quiet {
            return;
        }
        let tag = event.kind.to_ascii_uppercase();
        println!("[{}] {} — {}", tag, event.title, event.detail);
    }
    fn emit_observation(&self, _obs: &DesktopObservation) {}
    fn emit_overlay(
        &self,
        _settings: &crate::models::AppSettings,
        _obs: Option<&DesktopObservation>,
        _payload: OverlayUpdatePayload,
    ) {
    }
    fn hide_overlay(&self) {}
}

/// Executes a parsed `CliCommand` and returns an OS exit code (`0` = success).
pub async fn run_cli(cmd: CliCommand) -> i32 {
    match run_cli_inner(cmd).await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("Error: {}", err);
            1
        }
    }
}

/// Temporarily unlocks all execution & read-only observation permissions for a single CLI run
/// when `--dangerously-skip-permissions` is explicitly passed. Privacy blur & password redaction stay intact.
pub fn apply_dangerously_skip_permissions(settings: &mut AppSettings) {
    settings.observation.allow_screen_capture = true;
    settings.observation.allow_uia_inspection = true;
    settings.observation.allow_ocr = true;
    settings.observation.allow_filesystem_read = true;

    settings.execution.allow_mouse_control = true;
    settings.execution.allow_keyboard_input = true;
    settings.execution.allow_app_switching = true;
    settings.execution.allow_app_launch = true;
    settings.execution.allow_shell_commands = true;
    settings.execution.allow_filesystem_write = true;
    settings.execution.require_confirmation_for_consequential = false;
    settings.execution.require_confirmation_for_all_actions = false;
    settings.execution.require_confirmation_for_sensitive_windows = false;
    settings.execution.require_confirmation_for_form_submit = false;
    settings.execution.require_confirmation_for_file_deletion = false;
    settings.execution.allowed_window_patterns.clear();
}

fn parse_loose_bool(raw: &str) -> AppResult<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" | "enable" => Ok(true),
        "false" | "0" | "no" | "off" | "disable" => Ok(false),
        other => Err(AppError::InvalidInput(format!(
            "Invalid boolean '{}'. Use true or false.",
            other
        ))),
    }
}

/// Applies a named configuration key/value update from `skydive config set <key> <value>`.
pub fn apply_config_setting(settings: &mut AppSettings, key: &str, value: &str) -> AppResult<()> {
    let k = key.trim().to_ascii_lowercase();
    let v = value.trim();
    match k.as_str() {
        "max_steps_per_task" | "max_steps" => {
            let n: u32 = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid integer '{}'", v)))?;
            settings.agent.max_steps_per_task = n.clamp(1, 100);
        }
        "max_tokens_per_task" | "max_tokens" => {
            if matches!(v.to_ascii_lowercase().as_str(), "none" | "null" | "unlimited" | "0") {
                settings.agent.max_tokens_per_task = None;
            } else {
                let n: u64 = v
                    .parse()
                    .map_err(|_| AppError::InvalidInput(format!("Invalid token cap '{}'", v)))?;
                settings.agent.max_tokens_per_task = Some(n.max(500));
            }
        }
        "max_cost_usd_per_task" | "max_cost" => {
            if matches!(v.to_ascii_lowercase().as_str(), "none" | "null" | "unlimited" | "0" | "0.0")
            {
                settings.agent.max_cost_usd_per_task = None;
            } else {
                let c: f64 = v
                    .parse()
                    .map_err(|_| AppError::InvalidInput(format!("Invalid USD cap '{}'", v)))?;
                if !c.is_finite() || c <= 0.0 {
                    return Err(AppError::InvalidInput("USD cost cap must be positive".into()));
                }
                settings.agent.max_cost_usd_per_task = Some(c);
            }
        }
        "action_settle_delay_ms" => {
            let ms: u64 = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid delay '{}'", v)))?;
            settings.agent.action_settle_delay_ms = ms.clamp(100, 5000);
        }
        "dry_run_mode" => settings.agent.dry_run_mode = parse_loose_bool(v)?,
        "step_by_step_mode" => settings.agent.step_by_step_mode = parse_loose_bool(v)?,
        "corner_failsafe_enabled" => settings.agent.corner_failsafe_enabled = parse_loose_bool(v)?,
        "stream_responses" => settings.agent.stream_responses = parse_loose_bool(v)?,
        "prefer_uia_over_coordinates" => {
            settings.agent.prefer_uia_over_coordinates = parse_loose_bool(v)?
        }
        "smooth_cursor_movement" => settings.agent.smooth_cursor_movement = parse_loose_bool(v)?,
        "custom_instructions" => settings.agent.custom_instructions = v.to_string(),
        "theme" => {
            let t = v.to_ascii_lowercase();
            if !matches!(t.as_str(), "dark" | "light" | "system") {
                return Err(AppError::InvalidInput(
                    "theme must be 'dark', 'light', or 'system'".into(),
                ));
            }
            settings.appearance.theme = t;
        }
        "annotate_screenshots_with_som" => {
            settings.capture.annotate_screenshots_with_som = parse_loose_bool(v)?
        }
        "video_stream_enabled" | "video_stream" => {
            settings.capture.video_stream_enabled = parse_loose_bool(v)?
        }
        "video_stream_fps" => {
            let fps: f32 = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid FPS '{}'", v)))?;
            if !fps.is_finite() || fps <= 0.0 {
                return Err(AppError::InvalidInput("video_stream_fps must be positive".into()));
            }
            settings.capture.video_stream_fps = fps.clamp(0.25, 4.0);
        }
        "video_stream_max_frames" => {
            let n: usize = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid frame count '{}'", v)))?;
            settings.capture.video_stream_max_frames = n.clamp(1, 8);
        }
        "video_stream_max_dimension" => {
            let px: u32 = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid pixel dimension '{}'", v)))?;
            settings.capture.video_stream_max_dimension = px.clamp(384, 1280);
        }
        "video_stream_mode" => {
            let m = crate::perception::video_stream::VideoStreamMode::parse_loose(v);
            settings.capture.video_stream_mode = m.as_str().to_string();
        }
        "video_stream_motion_threshold" => {
            let t: u32 = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid motion threshold '{}'", v)))?;
            settings.capture.video_stream_motion_threshold = t.clamp(0, 32);
        }
        "max_history_sessions" => {
            let n: usize = v
                .parse()
                .map_err(|_| AppError::InvalidInput(format!("Invalid integer '{}'", v)))?;
            settings.privacy.max_history_sessions = n.clamp(10, 5000);
        }
        "save_task_history" => settings.privacy.save_task_history = parse_loose_bool(v)?,
        other => {
            return Err(AppError::InvalidInput(format!(
                "Unknown config key '{}'. Run 'skydive config show' to inspect supported keys.",
                other
            )));
        }
    }
    Ok(())
}

/// Applies a single named permission boolean from `skydive permissions set <key> <true|false>`.
pub fn apply_permission_flag(settings: &mut AppSettings, key: &str, value: bool) -> AppResult<()> {
    match key.trim().to_ascii_lowercase().as_str() {
        "allow_screen_capture" => settings.observation.allow_screen_capture = value,
        "allow_uia_inspection" => settings.observation.allow_uia_inspection = value,
        "allow_ocr" => settings.observation.allow_ocr = value,
        "allow_filesystem_read" => settings.observation.allow_filesystem_read = value,
        "redact_password_fields" => settings.observation.redact_password_fields = value,
        "blur_sensitive_regions_in_capture" => {
            settings.observation.blur_sensitive_regions_in_capture = value
        }
        "allow_mouse_control" => settings.execution.allow_mouse_control = value,
        "allow_keyboard_input" => settings.execution.allow_keyboard_input = value,
        "allow_app_switching" => settings.execution.allow_app_switching = value,
        "allow_app_launch" => settings.execution.allow_app_launch = value,
        "allow_shell_commands" => settings.execution.allow_shell_commands = value,
        "allow_filesystem_write" => settings.execution.allow_filesystem_write = value,
        "require_confirmation_for_consequential" => {
            settings.execution.require_confirmation_for_consequential = value
        }
        "require_confirmation_for_all_actions" => {
            settings.execution.require_confirmation_for_all_actions = value
        }
        "require_confirmation_for_sensitive_windows" => {
            settings.execution.require_confirmation_for_sensitive_windows = value
        }
        "require_confirmation_for_form_submit" => {
            settings.execution.require_confirmation_for_form_submit = value
        }
        "require_confirmation_for_file_deletion" => {
            settings.execution.require_confirmation_for_file_deletion = value
        }
        other => {
            return Err(AppError::InvalidInput(format!(
                "Unknown permission key '{}'. Run 'skydive permissions show' to list valid keys.",
                other
            )));
        }
    }
    Ok(())
}

/// RAII guard ensuring temporary per-run CLI overrides (dry-run, max-steps, --dangerously-skip-permissions)
/// are always restored in SQLite even on error, early return, or cancellation.
struct SettingsRestoreGuard {
    db: Database,
    original: AppSettings,
    active: bool,
}

impl Drop for SettingsRestoreGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = self.db.save_settings(&self.original);
        }
    }
}

async fn execute_interactive_task(
    db: &Database,
    endpoints: &EndpointManager,
    vault: CredentialVault,
    logger: DiagnosticLogger,
    instruction: String,
    endpoint_id: Option<String>,
    dry_run: bool,
    max_steps: Option<u32>,
    max_tokens: Option<u64>,
    max_cost_usd: Option<f64>,
    as_json: bool,
    dangerously_skip_permissions: bool,
    continue_context: bool,
) -> AppResult<i32> {
    let resolved_instruction = if instruction == "-" {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        let trimmed = buf.trim().to_string();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput(
                "No instruction provided on stdin".into(),
            ));
        }
        trimmed
    } else {
        instruction
    };

    let original_settings = db.load_settings()?;
    let mut effective_settings = original_settings.clone();
    let needs_override = dry_run
        || max_steps.is_some()
        || max_tokens.is_some()
        || max_cost_usd.is_some()
        || dangerously_skip_permissions;
    if dry_run {
        effective_settings.agent.dry_run_mode = true;
    }
    if let Some(ms) = max_steps {
        effective_settings.agent.max_steps_per_task = ms;
    }
    if let Some(mt) = max_tokens {
        effective_settings.agent.max_tokens_per_task = Some(mt);
    }
    if let Some(mc) = max_cost_usd {
        effective_settings.agent.max_cost_usd_per_task = Some(mc);
    }
    if dangerously_skip_permissions {
        apply_dangerously_skip_permissions(&mut effective_settings);
    }
    if needs_override {
        db.save_settings(&effective_settings)?;
    }
    let _restore_guard = SettingsRestoreGuard {
        db: db.clone(),
        original: original_settings,
        active: needs_override,
    };

    let orchestrator = TaskOrchestrator::new(db.clone(), endpoints.clone(), logger);
    orchestrator.attach_vault(vault);
    orchestrator.attach_sink(Arc::new(TerminalEventSink { quiet: as_json }));

    let orch_ctrlc = orchestrator.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("\n[Ctrl+C] Stopping Open Skydive immediately...");
            orch_ctrlc.cancel_current_task();
        }
    });

    if dangerously_skip_permissions {
        eprintln!(
            "[WARNING] --dangerously-skip-permissions active: all execution permissions unlocked and confirmations auto-approved for this run only. Press Ctrl+C anytime to stop."
        );
    }

    if !as_json {
        let mode_badge = match (dry_run, dangerously_skip_permissions) {
            (true, true) => " [DRY RUN | SKIP PERMISSIONS]",
            (true, false) => " [DRY RUN]",
            (false, true) => " [SKIP PERMISSIONS]",
            (false, false) => "",
        };
        println!(
            "Open Skydive CLI v{} — Starting task{}...",
            env!("CARGO_PKG_VERSION"),
            mode_badge
        );
    }

    let session_id = orchestrator.start_task_with_options(
        resolved_instruction.clone(),
        endpoint_id,
        continue_context,
    )?;

    let mut handled_approval_id = String::new();
    let mut handled_question_id = String::new();

    let (exit_code, final_state) = loop {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        let st = orchestrator.current_state();

        if let Some(appr) = st.pending_approval.clone() {
            if appr.id != handled_approval_id {
                handled_approval_id = appr.id.clone();
                if dangerously_skip_permissions {
                    if as_json {
                        eprintln!("[AUTO-APPROVED] {} (Risk: {:?})", appr.action_label, appr.risk_level);
                    } else {
                        println!("[AUTO-APPROVED] {} (Risk: {:?})", appr.action_label, appr.risk_level);
                    }
                    let _ = orchestrator.submit_approval(&appr.id, ApprovalDecision::Approve);
                } else {
                    eprintln!("\n=== CONFIRMATION REQUIRED (Risk: {:?}) ===", appr.risk_level);
                    eprintln!("Action: {}", appr.action_label);
                    for r in &appr.reasons {
                        eprintln!("  - {}", r);
                    }
                    let prompt = if appr.can_trust_window_for_session {
                        "Approve? [a]pprove / [t]rust window for session / [d]eny: "
                    } else {
                        "Approve? [a]pprove / [d]eny: "
                    };
                    let answer = read_line_prompt_stderr(prompt);
                    let dec = match answer.trim().to_ascii_lowercase().as_str() {
                        "a" | "y" | "yes" | "approve" => ApprovalDecision::Approve,
                        "t" | "trust" if appr.can_trust_window_for_session => {
                            ApprovalDecision::ApproveForSession
                        }
                        _ => ApprovalDecision::Deny {
                            reason: Some("Denied in CLI".into()),
                        },
                    };
                    let _ = orchestrator.submit_approval(&appr.id, dec);
                }
            }
        }

        if let Some(q) = st.pending_question.clone() {
            if q.id != handled_question_id {
                handled_question_id = q.id.clone();
                eprintln!("\n=== AGENT QUESTION ===");
                eprintln!("{}", q.question);
                if !q.options.is_empty() {
                    eprintln!("Options: {}", q.options.join(" | "));
                }
                let reply = read_line_prompt_stderr("Your reply: ");
                let _ = orchestrator.submit_user_reply(reply, q.is_sensitive);
            }
        }

        match st.status {
            crate::agent::AgentStatus::Completed => break (0, st),
            crate::agent::AgentStatus::Cancelled => break (130, st),
            crate::agent::AgentStatus::Error => break (1, st),
            _ => {}
        }
    };

    drop(_restore_guard);

    if as_json {
        let summary = serde_json::json!({
            "session_id": session_id,
            "instruction": resolved_instruction,
            "status": final_state.status,
            "dry_run": dry_run,
            "dangerously_skip_permissions": dangerously_skip_permissions,
            "steps": final_state.step_number,
            "model_id": final_state.model_id,
            "final_message": final_state.final_message,
            "error_message": final_state.error_message,
            "metrics": final_state.metrics,
        });
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        match final_state.status {
            crate::agent::AgentStatus::Completed => {
                if let Some(msg) = final_state.final_message {
                    println!("\nResult:\n{}", msg);
                }
                if final_state.metrics.total_tokens > 0 || final_state.metrics.estimated_cost_usd > 0.0 {
                    let cost_str = if final_state.metrics.estimated_cost_usd > 0.0 {
                        format!(" | est. cost ${:.4}", final_state.metrics.estimated_cost_usd)
                    } else {
                        String::new()
                    };
                    println!(
                        "Stats: {} step(s) | {} token(s){}",
                        final_state.step_number, final_state.metrics.total_tokens, cost_str
                    );
                }
            }
            crate::agent::AgentStatus::Cancelled => {
                println!("\nTask cancelled.");
            }
            crate::agent::AgentStatus::Error => {
                eprintln!(
                    "\nTask failed: {}",
                    final_state
                        .error_message
                        .unwrap_or_else(|| "Unknown error".into())
                );
            }
            _ => {}
        }
    }

    Ok(exit_code)
}

async fn run_cli_inner(cmd: CliCommand) -> AppResult<i32> {
    match cmd {
        CliCommand::Help { topic } => {
            if let Some(t) = topic {
                if let Some(doc) = cli_topic_help(&t) {
                    println!("{}", doc);
                    return Ok(0);
                }
                return Err(AppError::InvalidInput(format!(
                    "Unknown help topic '{}'. Try: run, chat, watch, batch, fs, backups, endpoints, workflows, history, memory, config, permissions, vault, audit, doctor, env, logs, windows, or clipboard.",
                    t
                )));
            }
            println!("{}", cli_usage());
            return Ok(0);
        }
        CliCommand::Version { as_json } => {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "name": "open-skydive-cli",
                        "version": env!("CARGO_PKG_VERSION"),
                        "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH,
                    }))?
                );
            } else {
                println!("open-skydive-cli {}", env!("CARGO_PKG_VERSION"));
            }
            return Ok(0);
        }
        CliCommand::Fortune { plain } => {
            let quote = pick_fortune_for_seed(entropy_seed());
            if !plain {
                println!("      .-\"\"\"-.");
                println!("    .'  ___  '.   Open Skydive v{}", env!("CARGO_PKG_VERSION"));
                println!("   /  .'   '.  \\");
                println!("  |__/_______\\__|");
                println!("     \\  \\ /  /");
                println!("      \\  o  /");
                println!("       '-|-'");
                println!("        / \\");
                println!();
            }
            println!("  \"{}\"", quote);
            return Ok(0);
        }
        CliCommand::Roll { spec } => {
            let (count, sides) =
                parse_dice_spec(&spec).map_err(AppError::InvalidInput)?;
            let rolls = roll_dice_from_seed(count, sides, entropy_seed());
            let total: u64 = rolls.iter().map(|&r| r as u64).sum();
            let list = rolls
                .iter()
                .map(|r| r.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            if count == 1 {
                println!("Rolled 1d{} -> [{}]", sides, list);
            } else {
                println!("Rolled {}d{} -> [{}] (total = {})", count, sides, list, total);
            }
            return Ok(0);
        }
        CliCommand::Coin => {
            let heads = (entropy_seed() & 1) == 0;
            println!("   .-----.");
            println!("  / {} \\", if heads { "HEADS" } else { "TAILS" });
            println!("  \\  {}  /", if heads { "H" } else { "T" });
            println!("   '-----'");
            return Ok(0);
        }
        CliCommand::Completions { shell } => {
            let script = generate_shell_completions(&shell).map_err(AppError::InvalidInput)?;
            print!("{}", script);
            return Ok(0);
        }
        CliCommand::Monitors { as_json } => {
            let monitors = list_monitors()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&monitors)?);
                return Ok(0);
            }
            if monitors.is_empty() {
                println!("No monitors detected.");
                return Ok(0);
            }
            for (idx, m) in monitors.iter().enumerate() {
                println!(
                    "#{} {} {} | {}x{} at ({},{}) | scale {:.0}%",
                    idx + 1,
                    if m.is_primary { "[PRIMARY]" } else { "         " },
                    m.name,
                    m.width,
                    m.height,
                    m.x,
                    m.y,
                    m.scale_factor * 100.0
                );
            }
            return Ok(0);
        }
        CliCommand::WindowsList { as_json } => {
            let windows = list_visible_windows()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&windows)?);
                return Ok(0);
            }
            if windows.is_empty() {
                println!("No visible windows found.");
                return Ok(0);
            }
            for w in windows {
                let flag = if w.is_foreground {
                    "*"
                } else if w.is_minimized {
                    "-"
                } else {
                    " "
                };
                println!(
                    "{} hwnd={:<10} pid={:<6} {:<20} {}x{} @({},{})  {}",
                    flag,
                    w.hwnd,
                    w.process_id,
                    w.process_name.chars().take(20).collect::<String>(),
                    w.width,
                    w.height,
                    w.x,
                    w.y,
                    w.title
                );
            }
            return Ok(0);
        }
        CliCommand::WindowsFocus {
            hwnd,
            title,
            process,
        } => {
            let win = focus_window(hwnd, title.as_deref(), process.as_deref())?;
            println!(
                "Focused window '{}' (process={}, hwnd={}).",
                win.title, win.process_name, win.hwnd
            );
            return Ok(0);
        }
        CliCommand::WindowsAction {
            operation,
            hwnd,
            title,
            process,
        } => {
            let win = perform_window_action(operation, hwnd, title.as_deref(), process.as_deref())?;
            println!(
                "Performed {:?} on window '{}' (process={}, hwnd={}).",
                operation, win.title, win.process_name, win.hwnd
            );
            return Ok(0);
        }
        CliCommand::ClipboardGet { redact } => {
            let raw = read_clipboard_text()?;
            let out = if redact { redact_secrets(&raw) } else { raw };
            print!("{}", out);
            if !out.ends_with('\n') && !out.is_empty() {
                println!();
            }
            return Ok(0);
        }
        CliCommand::ClipboardSet { text } => {
            let payload = if text == "-" {
                let mut buf = String::new();
                io::stdin().read_to_string(&mut buf)?;
                buf
            } else {
                text
            };
            write_clipboard_text(&payload)?;
            println!("Copied {} character(s) to OS clipboard.", payload.chars().count());
            return Ok(0);
        }
        CliCommand::OpenUrl { url } => {
            let opened = open_url_in_browser(&url)?;
            println!("Opened URL in default browser: {}", opened);
            return Ok(0);
        }
        CliCommand::UpdateCheck { as_json } => {
            let logger = DiagnosticLogger::new(None);
            let check = crate::update::check_github_latest_release(&logger).await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&check)?);
            } else if check.update_available {
                println!(
                    "Update available: v{} -> v{}\n  Asset  : {}\n  Release: {}\n  Run 'skydive update apply --yes' to download, SHA-256 verify, and install.",
                    check.current_version,
                    check.latest_version,
                    check
                        .recommended_asset_name
                        .as_deref()
                        .unwrap_or("see release page"),
                    check.release_url
                );
            } else {
                println!(
                    "Open Skydive v{} is up to date (latest: v{}).",
                    check.current_version, check.latest_version
                );
            }
            return Ok(0);
        }
        CliCommand::UpdateDownload { out_dir, as_json } => {
            let data_dir = default_app_data_dir();
            let logger = DiagnosticLogger::new(None);
            let check = crate::update::check_github_latest_release(&logger).await?;
            let dest = out_dir
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("updates"));
            let cancel = CancellationToken::new();
            let cb: crate::update::UpdateProgressCallback = Arc::new(move |ev| {
                if !as_json && !ev.message.is_empty() {
                    println!("[{:>5.1}%] {}", ev.percent, ev.message);
                }
            });
            let res = crate::update::download_and_verify_update(&check, &dest, &cancel, Some(cb))
                .await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                println!(
                    "Verified Open Skydive v{} downloaded to: {}\n  SHA-256: {} (checksum_verified={}, payload_verified={})",
                    res.version, res.file_path, res.sha256, res.checksum_verified, res.payload_verified
                );
            }
            return Ok(0);
        }
        CliCommand::UpdateApply {
            confirmed,
            silent,
            install_dir,
        } => {
            if !confirmed {
                return Err(AppError::InvalidInput(
                    "Applying an update downloads and executes the verified platform installer. Re-run with '--yes' to proceed."
                        .into(),
                ));
            }
            let data_dir = default_app_data_dir();
            let logger = DiagnosticLogger::new(None);
            let check = crate::update::check_github_latest_release(&logger).await?;
            let dest = data_dir.join("updates");
            let cancel = CancellationToken::new();
            let cb: crate::update::UpdateProgressCallback = Arc::new(|ev| {
                if !ev.message.is_empty() {
                    println!("[{:>5.1}%] {}", ev.percent, ev.message);
                }
            });
            let res = crate::update::download_and_verify_update(&check, &dest, &cancel, Some(cb))
                .await?;
            let dir_path = install_dir.map(PathBuf::from);
            let msg = crate::update::launch_downloaded_update(
                std::path::Path::new(&res.file_path),
                silent,
                dir_path.as_deref(),
            )?;
            println!("{}", msg);
            return Ok(0);
        }
        CliCommand::AndroidDevices { as_json } => {
            let out = run_adb_command(None, &["devices", "-l"])?;
            let devices = parse_adb_devices_output(&String::from_utf8_lossy(&out));
            if as_json {
                println!("{}", serde_json::to_string_pretty(&devices)?);
            } else if devices.is_empty() {
                println!("No Android devices connected via ADB. Enable USB/Wireless Debugging and run 'adb devices'.");
            } else {
                println!("Connected Android Devices ({}):", devices.len());
                for d in &devices {
                    println!(
                        "  {} | state={} | model={}",
                        d.serial,
                        d.state,
                        d.model.as_deref().unwrap_or("unknown")
                    );
                }
            }
            return Ok(0);
        }
        CliCommand::AndroidScreenshot { serial, out_path } => {
            let png_bytes = run_adb_command(serial.as_deref(), &["exec-out", "screencap", "-p"])?;
            if png_bytes.len() < 8 || &png_bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
                return Err(AppError::Perception(
                    "ADB screencap did not return valid PNG image bytes.".into(),
                ));
            }
            let target = out_path.unwrap_or_else(|| {
                format!(
                    "android-screenshot-{}.png",
                    Utc::now().format("%Y%m%d-%H%M%S")
                )
            });
            std::fs::write(&target, &png_bytes)?;
            println!(
                "Saved Android screenshot ({} bytes) to {}",
                png_bytes.len(),
                target
            );
            return Ok(0);
        }
        CliCommand::AndroidUi { serial, as_json } => {
            let _ = run_adb_command(
                serial.as_deref(),
                &["shell", "uiautomator", "dump", "/data/local/tmp/skydive_ui.xml"],
            )?;
            let xml_bytes = run_adb_command(
                serial.as_deref(),
                &["exec-out", "cat", "/data/local/tmp/skydive_ui.xml"],
            )?;
            let _ = run_adb_command(
                serial.as_deref(),
                &["shell", "rm", "-f", "/data/local/tmp/skydive_ui.xml"],
            );
            let xml = String::from_utf8_lossy(&xml_bytes);
            let nodes = crate::perception::uia::parse_android_uiautomator_xml(&xml, 120, true);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&nodes)?);
            } else {
                println!("Parsed {} UI elements from Android screen:", nodes.len());
                for el in &nodes {
                    println!(
                        "  [{}] {} \"{}\" ({},{} {}x{})",
                        el.id, el.control_type, el.name, el.x, el.y, el.width, el.height
                    );
                }
            }
            return Ok(0);
        }
        CliCommand::AndroidTap { serial, x, y } => {
            let xs = x.max(0).to_string();
            let ys = y.max(0).to_string();
            let _ = run_adb_command(serial.as_deref(), &["shell", "input", "tap", &xs, &ys])?;
            println!("Tapped Android device at ({}, {}).", x.max(0), y.max(0));
            return Ok(0);
        }
        CliCommand::AndroidSwipe {
            serial,
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } => {
            let a1 = x1.max(0).to_string();
            let a2 = y1.max(0).to_string();
            let a3 = x2.max(0).to_string();
            let a4 = y2.max(0).to_string();
            let dur = duration_ms.to_string();
            let _ = run_adb_command(
                serial.as_deref(),
                &["shell", "input", "swipe", &a1, &a2, &a3, &a4, &dur],
            )?;
            println!(
                "Swiped Android device from ({}, {}) to ({}, {}) in {}ms.",
                x1.max(0),
                y1.max(0),
                x2.max(0),
                y2.max(0),
                duration_ms
            );
            return Ok(0);
        }
        CliCommand::AndroidKey { serial, key } => {
            let kc = crate::interaction::input_win32::to_android_keycode(&key).ok_or_else(|| {
                AppError::InvalidInput(format!("Unsupported Android key name '{}'", key))
            })?;
            let kcs = kc.to_string();
            let _ = run_adb_command(serial.as_deref(), &["shell", "input", "keyevent", &kcs])?;
            println!("Sent Android key '{}' (keycode {}).", key, kc);
            return Ok(0);
        }
        CliCommand::AndroidInstallApk { serial, apk_path } => {
            let p = Path::new(&apk_path);
            if !p.is_file() {
                return Err(AppError::InvalidInput(format!(
                    "APK file not found: '{}'",
                    apk_path
                )));
            }
            let out = run_adb_command(serial.as_deref(), &["install", "-r", &apk_path])?;
            println!("{}", String::from_utf8_lossy(&out).trim());
            return Ok(0);
        }
        CliCommand::ReleaseNotify { dry_run, tag, repo } => {
            return crate::notify::run_release_notify(dry_run, tag.as_deref(), repo.as_deref()).await;
        }
        CliCommand::PrNotify {
            dry_run,
            event_path,
        } => {
            return crate::notify::run_pr_notify(dry_run, event_path.as_deref()).await;
        }
        CliCommand::PathInstall { dir } => {
            let (status, changed) = install_cli_to_path(dir.as_deref())?;
            if changed {
                println!(
                    "Added '{}' to your user PATH. Open a new terminal to use 'skydive'.",
                    status.cli_dir
                );
            } else {
                println!("'{}' is already configured on your user PATH.", status.cli_dir);
            }
            return Ok(0);
        }
        CliCommand::PathUninstall { dir } => {
            let (status, changed) = uninstall_cli_from_path(dir.as_deref())?;
            if changed {
                println!("Removed '{}' from your user PATH.", status.cli_dir);
            } else {
                println!("'{}' was not present on your user PATH.", status.cli_dir);
            }
            return Ok(0);
        }
        CliCommand::PathStatus { dir } => {
            let status = get_cli_path_status(dir.as_deref())?;
            println!("CLI Directory : {}", status.cli_dir);
            println!(
                "CLI Binary    : {} ({})",
                status.cli_binary,
                if status.cli_binary_exists {
                    "found"
                } else {
                    "missing"
                }
            );
            println!(
                "On PATH       : {}",
                if status.on_path { "yes" } else { "no" }
            );
            return Ok(0);
        }
        _ => {}
    }

    let data_dir = default_app_data_dir();
    let db_path = data_dir.join("openskydive.db");
    let log_dir = data_dir.join("logs");
    let logger = DiagnosticLogger::new(Some(&log_dir));
    let db = Database::open(&db_path)?;
    let creds = default_credential_store();
    let endpoints = EndpointManager::new(db.clone(), creds.clone(), logger.clone());
    let vault = CredentialVault::new(db.clone(), creds, logger.clone());

    match cmd {
        CliCommand::Env { as_json } => {
            let db_bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
            let log_file = log_dir.join("open-skydive.log");
            let log_bytes = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
            let backups_dir = crate::perception::fs_tools::default_backups_dir();
            let mut backup_files = 0usize;
            let mut backup_bytes = 0u64;
            if let Ok(rd) = std::fs::read_dir(&backups_dir) {
                for entry in rd.flatten() {
                    if let Ok(md) = entry.metadata() {
                        if md.is_file() {
                            backup_files += 1;
                            backup_bytes += md.len();
                        }
                    }
                }
            }
            let cli_exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "unknown".into());
            let path_status = get_cli_path_status(None).ok();

            if as_json {
                let payload = serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "cli_executable": cli_exe,
                    "app_data_dir": data_dir.display().to_string(),
                    "database_path": db_path.display().to_string(),
                    "database_bytes": db_bytes,
                    "log_file": log_file.display().to_string(),
                    "log_bytes": log_bytes,
                    "backups_dir": backups_dir.display().to_string(),
                    "backup_files": backup_files,
                    "backup_bytes": backup_bytes,
                    "cli_on_path": path_status.map(|s| s.on_path).unwrap_or(false),
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(0);
            }

            println!("Open Skydive Environment");
            println!("  Version      : v{}", env!("CARGO_PKG_VERSION"));
            println!(
                "  Platform     : {} / {}",
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            println!("  CLI Binary   : {}", cli_exe);
            println!("  App Data Dir : {}", data_dir.display());
            println!("  SQLite DB    : {} ({} bytes)", db_path.display(), db_bytes);
            println!(
                "  Log File     : {} ({} bytes)",
                log_file.display(),
                log_bytes
            );
            println!(
                "  Backups Dir  : {} ({} file(s), {} bytes)",
                backups_dir.display(),
                backup_files,
                backup_bytes
            );
            if let Some(st) = path_status {
                println!(
                    "  CLI on PATH  : {}",
                    if st.on_path { "yes" } else { "no" }
                );
            }
            Ok(0)
        }
        CliCommand::AuditExport { out_path, limit } => {
            let bundle = build_redacted_audit_bundle(&db, &endpoints, limit)?;
            let pretty = serde_json::to_string_pretty(&bundle)?;
            if let Some(p) = out_path {
                let pb = PathBuf::from(&p);
                if let Some(parent) = pb.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&pb, &pretty)?;
                println!(
                    "Exported redacted audit bundle ({} bytes) to '{}'. Zero secrets included.",
                    pretty.len(),
                    p
                );
            } else {
                println!("{}", pretty);
            }
            Ok(0)
        }
        CliCommand::Doctor {
            as_json,
            as_markdown,
            check,
        } => {
            let monitors = list_monitors().unwrap_or_default();
            let eps = endpoints.list_endpoints().unwrap_or_default();
            let ocr_langs = crate::perception::ocr::available_ocr_languages();
            let path_status = get_cli_path_status(None).ok();
            let tools = probe_platform_tools();
            let (healthy, issues) = evaluate_doctor_health(eps.len(), &tools);
            let exit_code = if check && !healthy { 2 } else { 0 };

            if as_json {
                let payload = serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "database": db_path.display().to_string(),
                    "monitors": monitors,
                    "ocr_languages": ocr_langs,
                    "endpoint_count": eps.len(),
                    "cli_path": path_status,
                    "platform_tools": tools,
                    "healthy": healthy,
                    "issues": issues,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(exit_code);
            }

            if as_markdown {
                println!("## Open Skydive Diagnostic Report");
                println!("- **Version:** `v{}`", env!("CARGO_PKG_VERSION"));
                println!(
                    "- **Platform:** `{}` / `{}`",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                println!("- **Monitors:** {}", monitors.len());
                println!(
                    "- **OCR Packs:** {}",
                    if ocr_langs.is_empty() {
                        "none".into()
                    } else {
                        ocr_langs.join(", ")
                    }
                );
                println!("- **Endpoints Configured:** {}", eps.len());
                println!(
                    "- **Health Check:** `{}`",
                    if healthy { "PASS" } else { "ACTION REQUIRED" }
                );
                if let Some(st) = &path_status {
                    println!("- **CLI on PATH:** `{}`", if st.on_path { "yes" } else { "no" });
                }
                if !tools.is_empty() {
                    println!("\n### Desktop Backends");
                    for t in &tools {
                        println!(
                            "- [{}] **{}** — `{}`{}",
                            if t.available { "x" } else { " " },
                            t.role,
                            t.name,
                            t.install_hint
                                .as_ref()
                                .map(|h| format!(" ({})", h))
                                .unwrap_or_default()
                        );
                    }
                }
                return Ok(exit_code);
            }

            println!("Open Skydive Diagnostics");
            println!("  Version     : {}", env!("CARGO_PKG_VERSION"));
            println!(
                "  Platform    : {} / {}",
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            println!("  Database    : {}", db_path.display());
            println!("  Monitors    : {}", monitors.len());
            for m in &monitors {
                println!(
                    "    - {} ({}x{} at {},{} scale {:.0}%)",
                    m.name,
                    m.width,
                    m.height,
                    m.x,
                    m.y,
                    m.scale_factor * 100.0
                );
            }
            println!(
                "  OCR Packs   : {}",
                if ocr_langs.is_empty() {
                    "none detected".into()
                } else {
                    ocr_langs.join(", ")
                }
            );
            println!("  Endpoints   : {}", eps.len());
            if let Some(st) = path_status {
                println!(
                    "  CLI on PATH : {} ({})",
                    if st.on_path { "yes" } else { "no" },
                    st.cli_dir
                );
            }
            #[cfg(target_os = "linux")]
            {
                let display = std::env::var("DISPLAY").ok();
                let wayland = std::env::var("WAYLAND_DISPLAY").ok();
                println!(
                    "  Display Env : DISPLAY={:?}, WAYLAND_DISPLAY={:?}",
                    display, wayland
                );
            }
            if !tools.is_empty() {
                println!("  Desktop Backends:");
                for t in &tools {
                    let badge = if t.available { "OK " } else { "MISS" };
                    if let Some(hint) = &t.install_hint {
                        println!("    [{}] {:<16} {} — {}", badge, t.role, t.name, hint);
                    } else {
                        println!("    [{}] {:<16} {}", badge, t.role, t.name);
                    }
                }
            }
            if check {
                if healthy {
                    println!("  Health Check: PASS");
                } else {
                    eprintln!("  Health Check: FAIL");
                    for issue in &issues {
                        eprintln!("    - {}", issue);
                    }
                }
            }
            Ok(exit_code)
        }
        CliCommand::EndpointsList => {
            let eps = endpoints.list_endpoints()?;
            if eps.is_empty() {
                println!(
                    "No AI endpoints configured yet. Add one via 'skydive endpoints add --name ... --url ... --model ...' or Open Skydive GUI."
                );
                return Ok(0);
            }
            for ep in eps {
                let pricing = match (ep.input_cost_per_1m_usd, ep.output_cost_per_1m_usd) {
                    (Some(i), Some(o)) => format!(" | ${:.2}/${:.2} per 1M", i, o),
                    (Some(i), None) => format!(" | ${:.2}/- per 1M", i),
                    (None, Some(o)) => format!(" | -/${:.2} per 1M", o),
                    (None, None) => String::new(),
                };
                println!(
                    "{} {} | model={} | protocol={:?} | key={}{} | id={}",
                    if ep.is_default { "*" } else { " " },
                    ep.display_name,
                    ep.model_id,
                    ep.protocol,
                    if ep.has_api_key { "stored" } else { "none" },
                    pricing,
                    ep.id
                );
            }
            Ok(0)
        }
        CliCommand::EndpointsAdd {
            name,
            base_url,
            model_id,
            protocol,
            api_key,
            api_key_env,
            set_default,
            supports_vision,
        } => {
            let secret = if let Some(var_name) = api_key_env {
                let val = std::env::var(&var_name).map_err(|_| {
                    AppError::Config(format!(
                        "Environment variable '{}' is not set",
                        var_name
                    ))
                })?;
                Some(val)
            } else {
                api_key
            };

            let mut cfg = EndpointConfig::default();
            cfg.display_name = name;
            cfg.base_url = base_url;
            cfg.model_id = model_id;
            cfg.protocol = protocol;
            cfg.api_path = match protocol {
                ApiProtocol::ChatCompletions => "/chat/completions".into(),
                ApiProtocol::Responses => "/responses".into(),
                ApiProtocol::AnthropicMessages => "/messages".into(),
                ApiProtocol::GeminiGenerateContent => "/models".into(),
            };
            cfg.provider_name = match protocol {
                ApiProtocol::AnthropicMessages => "anthropic".into(),
                ApiProtocol::GeminiGenerateContent => "gemini".into(),
                _ => "openai-compatible".into(),
            };
            cfg.capabilities.supports_vision = supports_vision;
            cfg.is_default = set_default;

            let saved = endpoints.upsert_endpoint(EndpointUpsertRequest {
                config: cfg,
                api_key: secret,
            })?;
            println!(
                "Saved endpoint '{}' (id={}, model={}, protocol={:?}, key={}, default={})",
                saved.display_name,
                saved.id,
                saved.model_id,
                saved.protocol,
                if saved.has_api_key { "stored" } else { "none" },
                saved.is_default
            );
            Ok(0)
        }
        CliCommand::EndpointsDefault { endpoint_id } => {
            let ep = endpoints.set_default_endpoint(&endpoint_id)?;
            println!("Default endpoint set to '{}' ({})", ep.display_name, ep.id);
            Ok(0)
        }
        CliCommand::EndpointsDelete { endpoint_id } => {
            endpoints.delete_endpoint(&endpoint_id)?;
            println!("Deleted endpoint '{}' and removed any stored OS credential.", endpoint_id);
            Ok(0)
        }
        CliCommand::EndpointsTest { endpoint_id } => {
            let ep = match endpoint_id.as_deref() {
                Some(id) => endpoints.get_endpoint(id)?,
                None => endpoints
                    .get_default_endpoint()?
                    .ok_or_else(|| AppError::Config("No AI endpoint configured yet.".into()))?,
            };
            println!(
                "Testing endpoint '{}' ({})...",
                ep.display_name, ep.model_id
            );
            let res = endpoints
                .test_connection(&ep.id, &CancellationToken::new())
                .await?;
            if res.ok {
                println!(
                    "PASS ({}ms): {}",
                    res.latency_ms,
                    res.response_preview.unwrap_or_else(|| "OK".into())
                );
                Ok(0)
            } else {
                eprintln!(
                    "FAIL ({}ms): {}",
                    res.latency_ms,
                    res.error_message.unwrap_or_else(|| "Unknown error".into())
                );
                Ok(1)
            }
        }
        CliCommand::EndpointsScan {
            import_found,
            as_json,
        } => {
            let found = crate::ai::discover_local_models().await;
            let mut imported_count = 0usize;
            if import_found && !found.is_empty() {
                let existing = endpoints.list_endpoints().unwrap_or_default();
                let had_any = !existing.is_empty();
                for (idx, m) in found.iter().enumerate() {
                    let already = existing
                        .iter()
                        .any(|e| e.base_url == m.base_url && e.model_id == m.model_id);
                    if already {
                        continue;
                    }
                    let mut cfg = EndpointConfig::default();
                    cfg.display_name = format!("{} — {}", m.server_name, m.model_id);
                    cfg.provider_name = "local".into();
                    cfg.base_url = m.base_url.clone();
                    cfg.api_path = m.api_path.clone();
                    cfg.model_id = m.model_id.clone();
                    cfg.protocol = m.protocol;
                    cfg.capabilities.supports_vision = m.likely_vision;
                    cfg.is_default = !had_any && idx == 0;
                    if endpoints
                        .upsert_endpoint(EndpointUpsertRequest {
                            config: cfg,
                            api_key: None,
                        })
                        .is_ok()
                    {
                        imported_count += 1;
                    }
                }
            }
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "discovered": found,
                        "imported": imported_count,
                    }))?
                );
                return Ok(0);
            }
            if found.is_empty() {
                println!(
                    "No local AI servers detected on localhost (checked Ollama :11434, LM Studio :1234, vLLM :8000, llama.cpp :8080)."
                );
                return Ok(0);
            }
            println!("Discovered {} local model(s):", found.len());
            for m in &found {
                println!(
                    "  - [{}] {} | {} ({})",
                    m.server_name,
                    m.model_id,
                    m.base_url,
                    if m.likely_vision { "vision" } else { "text" }
                );
            }
            if import_found {
                println!("Imported {} new endpoint(s) into SQLite.", imported_count);
            } else {
                println!("Tip: Run 'skydive endpoints scan --import' to save discovered models automatically.");
            }
            Ok(0)
        }
        CliCommand::EndpointsExport { out_path } => {
            let bundle = endpoints.export_endpoints()?;
            let count = bundle.endpoints.len();
            let payload = serde_json::to_string_pretty(&bundle)?;
            if let Some(p) = out_path {
                std::fs::write(&p, &payload)?;
                println!(
                    "Exported {} redacted endpoint(s) to '{}' (zero API keys included).",
                    count, p
                );
            } else {
                println!("{}", payload);
            }
            Ok(0)
        }
        CliCommand::EndpointsImport { file_path } => {
            let raw = std::fs::read_to_string(&file_path).map_err(|e| {
                AppError::InvalidInput(format!("Failed reading '{}': {}", file_path, e))
            })?;
            let imported = endpoints.import_endpoints(&raw)?;
            println!(
                "Imported {} endpoint(s) from '{}' (re-add API keys securely via OS Credential Manager).",
                imported.len(),
                file_path
            );
            Ok(0)
        }
        CliCommand::EndpointsPricing {
            endpoint_id,
            input_per_1m,
            output_per_1m,
            clear,
        } => {
            let mut ep = endpoints.get_endpoint(&endpoint_id)?;
            if clear {
                ep.input_cost_per_1m_usd = None;
                ep.output_cost_per_1m_usd = None;
            } else {
                if let Some(i) = input_per_1m {
                    ep.input_cost_per_1m_usd = Some(i);
                }
                if let Some(o) = output_per_1m {
                    ep.output_cost_per_1m_usd = Some(o);
                }
            }
            let saved = endpoints.upsert_endpoint(EndpointUpsertRequest {
                config: ep,
                api_key: None,
            })?;
            println!(
                "Updated pricing for '{}' ({}): input={:?} USD/1M, output={:?} USD/1M.",
                saved.display_name,
                saved.id,
                saved.input_cost_per_1m_usd,
                saved.output_cost_per_1m_usd
            );
            Ok(0)
        }
        CliCommand::EndpointsModels {
            endpoint_id,
            as_json,
        } => {
            let ep = match endpoint_id.as_deref() {
                Some(id) => endpoints.get_endpoint(id)?,
                None => endpoints
                    .get_default_endpoint()?
                    .ok_or_else(|| AppError::Config("No AI endpoint configured yet.".into()))?,
            };
            let models = endpoints
                .fetch_remote_models(&ep.id, &CancellationToken::new())
                .await?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "endpoint_id": ep.id,
                        "display_name": ep.display_name,
                        "models": models,
                    }))?
                );
            } else if models.is_empty() {
                println!("No models returned by '{}'.", ep.display_name);
            } else {
                println!("Remote models for '{}' ({}):", ep.display_name, models.len());
                for m in models {
                    println!("  - {}", m);
                }
            }
            Ok(0)
        }
        CliCommand::EndpointsDuplicate { endpoint_id } => {
            let copy = endpoints.duplicate_endpoint(&endpoint_id)?;
            println!(
                "Duplicated endpoint as '{}' (id={}, key={}).",
                copy.display_name,
                copy.id,
                if copy.has_api_key { "cloned securely" } else { "none" }
            );
            Ok(0)
        }
        CliCommand::EndpointsHeader {
            endpoint_id,
            name,
            value,
            remove,
        } => {
            let mut ep = endpoints.get_endpoint(&endpoint_id)?;
            let clean_name = name.trim().to_string();
            if remove {
                let existed = ep.custom_headers.remove(&clean_name).is_some();
                endpoints.upsert_endpoint(EndpointUpsertRequest {
                    config: ep,
                    api_key: None,
                })?;
                if existed {
                    println!("Removed custom header '{}' from endpoint '{}'.", clean_name, endpoint_id);
                } else {
                    println!("Header '{}' was not set on endpoint '{}'.", clean_name, endpoint_id);
                }
            } else {
                let val = value.unwrap_or_default();
                ep.custom_headers.insert(clean_name.clone(), val);
                endpoints.upsert_endpoint(EndpointUpsertRequest {
                    config: ep,
                    api_key: None,
                })?;
                println!(
                    "Saved custom header '{}' on endpoint '{}' (value hidden for safety).",
                    clean_name, endpoint_id
                );
            }
            Ok(0)
        }
        CliCommand::SettingsExport { out_path } => {
            let settings = db.load_settings()?;
            let payload = export_redacted_settings_json(&settings)?;
            if let Some(p) = out_path {
                std::fs::write(&p, &payload)?;
                println!("Exported redacted settings backup to '{}'.", p);
            } else {
                println!("{}", payload);
            }
            Ok(0)
        }
        CliCommand::SettingsImport { file_path } => {
            let raw = std::fs::read_to_string(&file_path).map_err(|e| {
                AppError::InvalidInput(format!("Failed reading '{}': {}", file_path, e))
            })?;
            let mut imported = parse_redacted_settings_json(&raw)?;
            let current = db.load_settings()?;
            imported.voice.has_voice_api_key = current.voice.has_voice_api_key;
            db.save_settings(&imported)?;
            println!("Restored Open Skydive settings from '{}'.", file_path);
            Ok(0)
        }
        CliCommand::ConfigShow { as_json } => {
            let settings = db.load_settings()?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "agent": settings.agent,
                        "capture": settings.capture,
                        "appearance": settings.appearance,
                        "privacy": settings.privacy,
                        "allowed_fs_roots": settings.observation.allowed_fs_roots,
                    }))?
                );
                return Ok(0);
            }
            println!("Open Skydive Configuration:");
            println!("  max_steps_per_task            = {}", settings.agent.max_steps_per_task);
            println!("  max_tokens_per_task           = {:?}", settings.agent.max_tokens_per_task);
            println!("  max_cost_usd_per_task         = {:?}", settings.agent.max_cost_usd_per_task);
            println!("  action_settle_delay_ms        = {}", settings.agent.action_settle_delay_ms);
            println!("  dry_run_mode                  = {}", settings.agent.dry_run_mode);
            println!("  step_by_step_mode             = {}", settings.agent.step_by_step_mode);
            println!("  corner_failsafe_enabled       = {}", settings.agent.corner_failsafe_enabled);
            println!("  stream_responses              = {}", settings.agent.stream_responses);
            println!("  prefer_uia_over_coordinates   = {}", settings.agent.prefer_uia_over_coordinates);
            println!("  smooth_cursor_movement        = {}", settings.agent.smooth_cursor_movement);
            println!("  annotate_screenshots_with_som = {}", settings.capture.annotate_screenshots_with_som);
            println!("  theme                         = {}", settings.appearance.theme);
            println!("  save_task_history             = {}", settings.privacy.save_task_history);
            println!("  max_history_sessions          = {}", settings.privacy.max_history_sessions);
            println!(
                "  allowed_fs_roots              = {}",
                if settings.observation.allowed_fs_roots.is_empty() {
                    "(none)".into()
                } else {
                    settings.observation.allowed_fs_roots.join(", ")
                }
            );
            Ok(0)
        }
        CliCommand::ConfigSet { key, value } => {
            let mut settings = db.load_settings()?;
            apply_config_setting(&mut settings, &key, &value)?;
            db.save_settings(&settings)?;
            println!("Updated config '{}' = {}", key, value);
            Ok(0)
        }
        CliCommand::ConfigRoots { action, path } => {
            let mut settings = db.load_settings()?;
            match action.as_str() {
                "list" => {
                    if settings.observation.allowed_fs_roots.is_empty() {
                        println!("No Allowed Folder Roots configured yet. Add one with: skydive config roots add <folder>");
                    } else {
                        for r in &settings.observation.allowed_fs_roots {
                            println!("  - {}", r);
                        }
                    }
                }
                "clear" => {
                    settings.observation.allowed_fs_roots.clear();
                    db.save_settings(&settings)?;
                    println!("Cleared all Allowed Folder Roots.");
                }
                "add" => {
                    let target = path.unwrap_or_default();
                    let canon = std::fs::canonicalize(&target).map_err(|e| {
                        AppError::InvalidInput(format!("Folder '{}' does not exist: {}", target, e))
                    })?;
                    if !canon.is_dir() {
                        return Err(AppError::InvalidInput(format!(
                            "'{}' is not a directory",
                            target
                        )));
                    }
                    let clean = target.trim().to_string();
                    if !settings
                        .observation
                        .allowed_fs_roots
                        .iter()
                        .any(|r| r.eq_ignore_ascii_case(&clean))
                    {
                        settings.observation.allowed_fs_roots.push(clean.clone());
                        db.save_settings(&settings)?;
                    }
                    println!("Added Allowed Folder Root: {}", clean);
                }
                "remove" => {
                    let target = path.unwrap_or_default();
                    let before = settings.observation.allowed_fs_roots.len();
                    settings
                        .observation
                        .allowed_fs_roots
                        .retain(|r| !r.eq_ignore_ascii_case(target.trim()));
                    db.save_settings(&settings)?;
                    if settings.observation.allowed_fs_roots.len() < before {
                        println!("Removed Allowed Folder Root: {}", target);
                    } else {
                        println!("Root '{}' was not in Allowed Folder Roots.", target);
                    }
                }
                _ => {}
            }
            Ok(0)
        }
        CliCommand::VaultList { as_json } => {
            let entries = vault.list_entries()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&entries)?);
                return Ok(0);
            }
            if entries.is_empty() {
                println!("No encrypted credential vault entries stored.");
                return Ok(0);
            }
            for e in entries {
                let short_id: String = e.id.chars().take(8).collect();
                let user = e.username.as_deref().unwrap_or("-");
                let hints = if e.match_hints.is_empty() {
                    "-".into()
                } else {
                    e.match_hints.join(",")
                };
                println!(
                    "{} | {} | user={} | secret={} | hints=[{}]",
                    short_id,
                    e.label,
                    user,
                    if e.has_secret { "stored" } else { "empty" },
                    hints
                );
            }
            Ok(0)
        }
        CliCommand::VaultAdd {
            label,
            username,
            hints,
            notes,
            secret,
            secret_env,
        } => {
            let resolved_secret = if let Some(var_name) = secret_env {
                let val = std::env::var(&var_name).map_err(|_| {
                    AppError::Config(format!(
                        "Environment variable '{}' is not set",
                        var_name
                    ))
                })?;
                Some(val)
            } else {
                secret
            };
            let saved = vault.upsert_entry(VaultUpsertRequest {
                id: None,
                label,
                username,
                match_hints: hints,
                notes,
                secret: resolved_secret,
            })?;
            println!(
                "Saved vault entry '{}' (id={}, secret={}).",
                saved.label,
                &saved.id[..saved.id.len().min(8)],
                if saved.has_secret {
                    "encrypted in OS keystore"
                } else {
                    "none"
                }
            );
            Ok(0)
        }
        CliCommand::VaultDelete { target } => {
            let found = resolve_vault_entry_by_target(&vault, &target)?;
            vault.delete_entry(&found.id)?;
            println!(
                "Deleted vault entry '{}' ({}) and wiped any stored OS credential.",
                found.label,
                &found.id[..found.id.len().min(8)]
            );
            Ok(0)
        }
        CliCommand::WorkflowsList => {
            let wfs = db.list_workflows()?;
            if wfs.is_empty() {
                println!("No saved workflows.");
                return Ok(0);
            }
            for wf in wfs {
                println!(
                    "{} [{}] {} (id={}, {} runs) — {}",
                    if wf.pinned { "*" } else { " " },
                    wf.category,
                    wf.name,
                    wf.id,
                    wf.run_count,
                    wf.instruction
                );
            }
            Ok(0)
        }
        CliCommand::WorkflowsAdd {
            name,
            instruction,
            category,
            description,
            pinned,
        } => {
            let now = Utc::now();
            let wf = WorkflowRecord {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                description,
                instruction,
                category: if category.is_empty() { "General".into() } else { category },
                endpoint_id: None,
                pinned,
                run_count: 0,
                created_at: now,
                updated_at: now,
            };
            db.upsert_workflow(&wf)?;
            println!("Saved workflow '{}' (id={}).", wf.name, wf.id);
            Ok(0)
        }
        CliCommand::WorkflowsDelete { name_or_id } => {
            let wfs = db.list_workflows()?;
            let q = name_or_id.trim().to_ascii_lowercase();
            let found = wfs
                .into_iter()
                .find(|w| {
                    w.id.to_ascii_lowercase() == q
                        || w.id.to_ascii_lowercase().starts_with(&q)
                        || w.name.to_ascii_lowercase() == q
                })
                .ok_or_else(|| {
                    AppError::InvalidInput(format!("No workflow found matching '{}'", name_or_id))
                })?;
            db.delete_workflow(&found.id)?;
            println!("Deleted workflow '{}' ({}).", found.name, found.id);
            Ok(0)
        }
        CliCommand::WorkflowsExport { out_path } => {
            let wfs = db.list_workflows()?;
            let payload = serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "exported_at": Utc::now().to_rfc3339(),
                "workflows": wfs,
            }))?;
            if let Some(p) = out_path {
                std::fs::write(&p, &payload)?;
                println!("Exported {} workflow(s) to '{}'.", wfs.len(), p);
            } else {
                println!("{}", payload);
            }
            Ok(0)
        }
        CliCommand::WorkflowsImport { file_path } => {
            let raw = std::fs::read_to_string(&file_path).map_err(|e| {
                AppError::InvalidInput(format!("Failed reading '{}': {}", file_path, e))
            })?;
            let val: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| AppError::InvalidInput(format!("Invalid workflows JSON: {}", e)))?;
            let arr = val
                .get("workflows")
                .or(Some(&val))
                .and_then(|v| v.as_array())
                .ok_or_else(|| AppError::InvalidInput("JSON must contain a 'workflows' array".into()))?;
            let now = Utc::now();
            let mut imported = 0usize;
            for item in arr {
                let mut wf: WorkflowRecord = serde_json::from_value(item.clone())
                    .map_err(|e| AppError::InvalidInput(format!("Invalid workflow item: {}", e)))?;
                if wf.id.trim().is_empty() {
                    wf.id = uuid::Uuid::new_v4().to_string();
                }
                wf.updated_at = now;
                db.upsert_workflow(&wf)?;
                imported += 1;
            }
            println!("Imported {} workflow(s) from '{}'.", imported, file_path);
            Ok(0)
        }
        CliCommand::WorkflowsShow {
            name_or_id,
            as_json,
        } => {
            let wfs = db.list_workflows()?;
            let q = name_or_id.trim().to_ascii_lowercase();
            let wf = wfs
                .into_iter()
                .find(|w| {
                    w.id.to_ascii_lowercase() == q
                        || w.id.to_ascii_lowercase().starts_with(&q)
                        || w.name.to_ascii_lowercase() == q
                })
                .ok_or_else(|| {
                    AppError::InvalidInput(format!("No workflow found matching '{}'", name_or_id))
                })?;
            let vars = extract_workflow_template_vars(&wf.instruction);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "workflow": wf,
                        "template_variables": vars,
                    }))?
                );
            } else {
                println!("Name        : {}", wf.name);
                println!("ID          : {}", wf.id);
                println!("Category    : {} (pinned={}, runs={})", wf.category, wf.pinned, wf.run_count);
                if !wf.description.is_empty() {
                    println!("Description : {}", wf.description);
                }
                println!(
                    "Variables   : {}",
                    if vars.is_empty() { "none".into() } else { vars.join(", ") }
                );
                println!("Instruction :\n  {}", wf.instruction);
            }
            Ok(0)
        }
        CliCommand::WorkflowsSeed => {
            let added = seed_starter_workflows(&db)?;
            println!(
                "Added {} curated starter workflow(s) to SQLite (existing names skipped).",
                added
            );
            Ok(0)
        }
        CliCommand::WorkflowsRun {
            name_or_id,
            vars,
            endpoint_id,
            dry_run,
            max_steps,
            max_tokens,
            max_cost_usd,
            as_json,
            dangerously_skip_permissions,
        } => {
            let wfs = db.list_workflows()?;
            let needle = name_or_id.to_ascii_lowercase();
            let wf = wfs
                .into_iter()
                .find(|w| {
                    w.id.eq_ignore_ascii_case(&name_or_id)
                        || w.name.to_ascii_lowercase() == needle
                })
                .ok_or_else(|| {
                    AppError::InvalidInput(format!(
                        "No saved workflow found matching '{}'. Run 'skydive workflows list' to see available workflows.",
                        name_or_id
                    ))
                })?;

            let (rendered, missing) = substitute_workflow_vars(&wf.instruction, &vars);
            if !missing.is_empty() {
                let flags = missing
                    .iter()
                    .map(|k| format!("--var {}=<value>", k))
                    .collect::<Vec<_>>()
                    .join(" ");
                return Err(AppError::InvalidInput(format!(
                    "Workflow '{}' requires template variables: {}. Example: skydive workflows run \"{}\" {}",
                    wf.name,
                    missing.join(", "),
                    wf.name,
                    flags
                )));
            }

            let _ = db.increment_workflow_run(&wf.id);
            let effective_ep = endpoint_id.or(wf.endpoint_id);
            execute_interactive_task(
                &db,
                &endpoints,
                vault,
                logger,
                rendered,
                effective_ep,
                dry_run,
                max_steps,
                max_tokens,
                max_cost_usd,
                as_json,
                dangerously_skip_permissions,
                false,
            )
            .await
        }
        CliCommand::PermissionsShow { as_json } => {
            let settings = db.load_settings()?;
            if as_json {
                let payload = serde_json::json!({
                    "observation": settings.observation,
                    "execution": settings.execution,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(0);
            }
            println!("Observation Permissions:");
            println!("  allow_screen_capture                 = {}", settings.observation.allow_screen_capture);
            println!("  allow_uia_inspection                 = {}", settings.observation.allow_uia_inspection);
            println!("  allow_ocr                            = {}", settings.observation.allow_ocr);
            println!("  allow_filesystem_read                = {}", settings.observation.allow_filesystem_read);
            println!("  redact_password_fields               = {}", settings.observation.redact_password_fields);
            println!("  blur_sensitive_regions_in_capture    = {}", settings.observation.blur_sensitive_regions_in_capture);
            println!("Execution Permissions:");
            println!("  allow_mouse_control                  = {}", settings.execution.allow_mouse_control);
            println!("  allow_keyboard_input                 = {}", settings.execution.allow_keyboard_input);
            println!("  allow_app_switching                  = {}", settings.execution.allow_app_switching);
            println!("  allow_app_launch                     = {}", settings.execution.allow_app_launch);
            println!("  allow_shell_commands                 = {}", settings.execution.allow_shell_commands);
            println!("  allow_filesystem_write               = {}", settings.execution.allow_filesystem_write);
            println!("  require_confirmation_for_consequential      = {}", settings.execution.require_confirmation_for_consequential);
            println!("  require_confirmation_for_all_actions        = {}", settings.execution.require_confirmation_for_all_actions);
            println!("  require_confirmation_for_sensitive_windows  = {}", settings.execution.require_confirmation_for_sensitive_windows);
            println!("  require_confirmation_for_form_submit        = {}", settings.execution.require_confirmation_for_form_submit);
            println!("  require_confirmation_for_file_deletion      = {}", settings.execution.require_confirmation_for_file_deletion);
            Ok(0)
        }
        CliCommand::PermissionsSet { key, value } => {
            let mut settings = db.load_settings()?;
            apply_permission_flag(&mut settings, &key, value)?;
            db.save_settings(&settings)?;
            println!("Updated permission '{}' = {}", key, value);
            Ok(0)
        }
        CliCommand::PermissionsProfile { profile } => {
            let mut settings = db.load_settings()?;
            apply_permission_profile(&mut settings, profile);
            db.save_settings(&settings)?;
            println!("Applied Safety Profile '{}' to Open Skydive settings.", profile.label());
            Ok(0)
        }
        CliCommand::Chat {
            endpoint_id,
            mut dry_run,
            max_steps,
            max_tokens,
            max_cost_usd,
            dangerously_skip_permissions,
        } => {
            println!(
                "Open Skydive Interactive Chat REPL v{} (type /help, /dry, /clear, or /exit)",
                env!("CARGO_PKG_VERSION")
            );
            if dangerously_skip_permissions {
                eprintln!("[WARNING] --dangerously-skip-permissions active for this chat session.");
            }
            let mut turn = 0usize;
            loop {
                let prompt = format!(
                    "\nskydive{}> ",
                    if dry_run { " [dry]" } else { "" }
                );
                let line = read_line_prompt_stderr(&prompt);
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match trimmed.to_ascii_lowercase().as_str() {
                    "/exit" | "/quit" | "exit" | "quit" => {
                        println!("Goodbye!");
                        break;
                    }
                    "/help" => {
                        println!("REPL commands: /dry (toggle dry-run), /clear (reset follow-up context), /exit");
                        continue;
                    }
                    "/dry" => {
                        dry_run = !dry_run;
                        println!("Dry-run mode is now {}.", if dry_run { "ON" } else { "OFF" });
                        continue;
                    }
                    "/clear" => {
                        turn = 0;
                        println!("Follow-up context reset.");
                        continue;
                    }
                    _ => {}
                }
                let _ = execute_interactive_task(
                    &db,
                    &endpoints,
                    vault.clone(),
                    logger.clone(),
                    trimmed.to_string(),
                    endpoint_id.clone(),
                    dry_run,
                    max_steps,
                    max_tokens,
                    max_cost_usd,
                    false,
                    dangerously_skip_permissions,
                    turn > 0,
                )
                .await;
                turn += 1;
            }
            Ok(0)
        }
        CliCommand::Watch {
            instruction,
            interval_secs,
            max_runs,
            endpoint_id,
            dry_run,
            max_steps,
            max_tokens,
            max_cost_usd,
            dangerously_skip_permissions,
        } => {
            println!(
                "Open Skydive Watch Mode — running every {}s{} (press Ctrl+C to stop).",
                interval_secs,
                max_runs
                    .map(|n| format!(", max {} run(s)", n))
                    .unwrap_or_default()
            );
            let mut run_num = 0u32;
            loop {
                run_num += 1;
                println!(
                    "\n=== Watch Run #{}{} [{}] ===",
                    run_num,
                    max_runs.map(|n| format!("/{}", n)).unwrap_or_default(),
                    Utc::now().format("%H:%M:%S")
                );
                let code = execute_interactive_task(
                    &db,
                    &endpoints,
                    vault.clone(),
                    logger.clone(),
                    instruction.clone(),
                    endpoint_id.clone(),
                    dry_run,
                    max_steps,
                    max_tokens,
                    max_cost_usd,
                    false,
                    dangerously_skip_permissions,
                    false,
                )
                .await?;
                if code == 130 {
                    println!("Watch mode stopped by user.");
                    return Ok(130);
                }
                if let Some(cap) = max_runs {
                    if run_num >= cap {
                        println!("Completed all {} scheduled watch run(s).", cap);
                        return Ok(0);
                    }
                }
                println!("Waiting {}s until next watch check (Ctrl+C to stop)...", interval_secs);
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {
                        println!("\nWatch mode stopped by user.");
                        return Ok(130);
                    }
                    _ = tokio::time::sleep(std::time::Duration::from_secs(interval_secs)) => {}
                }
            }
        }
        CliCommand::Batch {
            file_path,
            endpoint_id,
            dry_run,
            max_steps,
            max_tokens,
            max_cost_usd,
            stop_on_error,
            dangerously_skip_permissions,
        } => {
            let raw = if file_path == "-" {
                let mut buf = String::new();
                io::stdin().read_to_string(&mut buf)?;
                buf
            } else {
                std::fs::read_to_string(&file_path).map_err(|e| {
                    AppError::InvalidInput(format!("Failed reading batch file '{}': {}", file_path, e))
                })?
            };
            let tasks = parse_batch_file_lines(&raw);
            if tasks.is_empty() {
                return Err(AppError::InvalidInput(
                    "Batch file contains no runnable task lines (only empty lines or # comments)."
                        .into(),
                ));
            }
            let total = tasks.len();
            let mut succeeded = 0usize;
            let mut failed = 0usize;
            println!("Open Skydive Batch Runner — {} task(s) queued.", total);
            for (idx, task) in tasks.into_iter().enumerate() {
                println!("\n=== Batch Task [{}/{}]: {} ===", idx + 1, total, task);
                let code = execute_interactive_task(
                    &db,
                    &endpoints,
                    vault.clone(),
                    logger.clone(),
                    task,
                    endpoint_id.clone(),
                    dry_run,
                    max_steps,
                    max_tokens,
                    max_cost_usd,
                    false,
                    dangerously_skip_permissions,
                    false,
                )
                .await?;
                if code == 0 {
                    succeeded += 1;
                } else {
                    failed += 1;
                    if code == 130 {
                        eprintln!("Batch cancelled by user (Ctrl+C).");
                        return Ok(130);
                    }
                    if stop_on_error {
                        eprintln!("Stopping batch early (--stop-on-error).");
                        break;
                    }
                }
            }
            println!(
                "\nBatch summary: {}/{} succeeded, {} failed.",
                succeeded, total, failed
            );
            Ok(if failed == 0 { 0 } else { 1 })
        }
        CliCommand::HistoryDelete { session_id } => {
            let session = resolve_session_by_id_or_prefix(&db, &session_id)?;
            db.delete_session(&session.id)?;
            println!(
                "Deleted task session {} (\"{}\").",
                &session.id[..session.id.len().min(8)],
                session.instruction.chars().take(60).collect::<String>()
            );
            Ok(0)
        }
        CliCommand::HistoryPrune { keep } => {
            let removed = db.prune_sessions(keep)?;
            println!(
                "Pruned {} older task session(s) (kept up to {} newest).",
                removed, keep
            );
            Ok(0)
        }
        CliCommand::HistoryClear { confirmed } => {
            if !confirmed {
                return Err(AppError::InvalidInput(
                    "Refusing to wipe all local task history without '--yes'. Run 'skydive history clear --yes' to confirm."
                        .into(),
                ));
            }
            db.clear_history()?;
            println!("Cleared all local task history sessions from SQLite.");
            Ok(0)
        }
        CliCommand::HistorySearch {
            query,
            status,
            limit,
            as_json,
        } => {
            let q = query.to_ascii_lowercase();
            let hits: Vec<_> = db
                .list_sessions(2000)?
                .into_iter()
                .filter(|s| {
                    if let Some(ref want_st) = status {
                        if !s.status.eq_ignore_ascii_case(want_st) {
                            return false;
                        }
                    }
                    if q.is_empty() {
                        return true;
                    }
                    s.instruction.to_ascii_lowercase().contains(&q)
                        || s.summary
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&q)
                        || s.model_id
                            .as_deref()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .contains(&q)
                })
                .take(limit)
                .collect();
            if as_json {
                println!("{}", serde_json::to_string_pretty(&hits)?);
                return Ok(0);
            }
            if hits.is_empty() {
                println!("No task sessions matched query '{}'.", query);
                return Ok(0);
            }
            for s in hits {
                let short_id: String = s.id.chars().take(8).collect();
                let preview: String = s.instruction.chars().take(64).collect();
                println!(
                    "{} | {} | {:<10} | steps={:<2} | {} | {}",
                    short_id,
                    s.created_at.format("%Y-%m-%d %H:%M"),
                    s.status,
                    s.step_count,
                    s.model_id.as_deref().unwrap_or("-"),
                    preview
                );
            }
            Ok(0)
        }
        CliCommand::HistoryExport {
            format,
            out_path,
            limit,
        } => {
            let sessions = db.list_sessions(limit)?;
            let rendered = format_sessions_export(&sessions, &format)?;
            if let Some(p) = out_path {
                std::fs::write(&p, &rendered)?;
                println!(
                    "Exported {} task session(s) as {} to '{}'.",
                    sessions.len(),
                    format,
                    p
                );
            } else {
                print!("{}", rendered);
            }
            Ok(0)
        }
        CliCommand::HistoryCheckpoints {
            session_id,
            as_json,
        } => {
            let session = resolve_session_by_id_or_prefix(&db, &session_id)?;
            let cps = db.list_task_checkpoints(&session.id)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "session_id": session.id,
                        "checkpoints": cps,
                    }))?
                );
                return Ok(0);
            }
            if cps.is_empty() {
                println!(
                    "No step checkpoints recorded for session {}.",
                    &session.id[..session.id.len().min(8)]
                );
                return Ok(0);
            }
            println!("Checkpoints for session {} ({}):", &session.id[..session.id.len().min(8)], session.instruction);
            for cp in cps {
                println!(
                    "  Step {:<2} | {} tok | ${:.4} | actions={} | {} — {}",
                    cp.step_number,
                    cp.total_tokens,
                    cp.estimated_cost_usd,
                    cp.actions_count,
                    cp.active_window.as_deref().unwrap_or("-"),
                    cp.reasoning_summary
                );
            }
            Ok(0)
        }
        CliCommand::BackupsList { limit, as_json } => {
            let list = db.list_file_backups(limit)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(0);
            }
            if list.is_empty() {
                println!("No workspace file backup snapshots recorded yet.");
                return Ok(0);
            }
            for b in list {
                let short_id: String = b.id.chars().take(8).collect();
                println!(
                    "{} | {} | {:<19} | {}B | {} | {}",
                    short_id,
                    b.created_at.format("%Y-%m-%d %H:%M"),
                    b.operation,
                    b.byte_size,
                    if b.restored { "restored" } else { "active  " },
                    b.original_path
                );
            }
            Ok(0)
        }
        CliCommand::BackupsRestore { id_or_prefix } => {
            let rec = resolve_backup_by_prefix(&db, &id_or_prefix)?;
            let settings = db.load_settings()?;
            let msg = crate::perception::fs_tools::safe_restore_file_backup(
                &rec,
                &settings.observation.allowed_fs_roots,
            )?;
            db.mark_file_backup_restored(&rec.id)?;
            println!("{}", msg);
            Ok(0)
        }
        CliCommand::BackupsDelete { id_or_prefix } => {
            let rec = resolve_backup_by_prefix(&db, &id_or_prefix)?;
            let _ = std::fs::remove_file(&rec.backup_path);
            db.delete_file_backup(&rec.id)?;
            println!("Deleted backup snapshot {} ({}).", &rec.id[..rec.id.len().min(8)], rec.original_path);
            Ok(0)
        }
        CliCommand::BackupsDiff { id_or_prefix } => {
            let rec = resolve_backup_by_prefix(&db, &id_or_prefix)?;
            let settings = db.load_settings()?;
            let diff = crate::perception::fs_tools::safe_diff_backup_against_current(
                &rec,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", diff);
            Ok(0)
        }
        CliCommand::BackupsPrune { keep } => {
            let pruned = db.prune_file_backups(keep)?;
            let mut freed_bytes: u64 = 0;
            for rec in &pruned {
                freed_bytes += rec.byte_size;
                let _ = std::fs::remove_file(&rec.backup_path);
            }
            println!(
                "Pruned {} old backup snapshot(s) (~{} KB freed; kept up to {} most recent).",
                pruned.len(),
                (freed_bytes + 1023) / 1024,
                keep
            );
            Ok(0)
        }
        CliCommand::BackupsClear { confirmed } => {
            if !confirmed {
                return Err(AppError::InvalidInput(
                    "Refusing to clear all workspace file backups without '--yes'. Run: skydive backups clear --yes"
                        .into(),
                ));
            }
            let cleared = db.clear_file_backups()?;
            let mut freed_bytes: u64 = 0;
            for rec in &cleared {
                freed_bytes += rec.byte_size;
                let _ = std::fs::remove_file(&rec.backup_path);
            }
            println!(
                "Cleared {} workspace file backup snapshot(s) (~{} KB freed).",
                cleared.len(),
                (freed_bytes + 1023) / 1024
            );
            Ok(0)
        }
        CliCommand::Snap {
            out_path,
            blur_sensitive,
        } => {
            let mut settings = db.load_settings()?;
            settings.observation.allow_screen_capture = true;
            settings.observation.blur_sensitive_regions_in_capture = blur_sensitive;
            settings.capture.annotate_screenshots_with_som = false;

            let target_path = out_path
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(format!(
                        "skydive-snap-{}.png",
                        Utc::now().format("%Y%m%d-%H%M%S")
                    ))
                });
            let want_png = target_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("png"))
                .unwrap_or(true);
            settings.capture.image_format = if want_png { "png".into() } else { "jpeg".into() };

            let obs = observe_desktop(
                settings.capture,
                settings.observation,
                None,
                None,
                blur_sensitive,
            )
            .await?;

            let shot = obs.screenshot.ok_or_else(|| {
                AppError::Perception(
                    obs.blocked_window_detected
                        .unwrap_or_else(|| "Screen capture returned no frame".into()),
                )
            })?;

            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&shot.base64_data)
                .map_err(|e| AppError::Perception(format!("Failed decoding snapshot bytes: {}", e)))?;
            if let Some(parent) = target_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target_path, &bytes)?;
            println!(
                "Saved desktop snapshot -> {} ({}x{}, {} KB, {} sensitive region(s) blurred)",
                target_path.display(),
                shot.encoded_width,
                shot.encoded_height,
                (bytes.len() + 1023) / 1024,
                obs.sensitive_regions.len()
            );
            Ok(0)
        }
        CliCommand::Stats { as_json } => {
            let sessions = db.list_sessions(1000)?;
            let workflows = db.list_workflows()?;
            let memories = db.list_memories()?;
            let eps = endpoints.list_endpoints()?;

            let total_runs = sessions.len();
            let completed = sessions.iter().filter(|s| s.status == "completed").count();
            let cancelled = sessions.iter().filter(|s| s.status == "cancelled").count();
            let errors = sessions.iter().filter(|s| s.status == "error").count();
            let total_steps: u64 = sessions.iter().map(|s| s.step_count as u64).sum();
            let completion_rate = if total_runs == 0 {
                0.0
            } else {
                (completed as f64 / total_runs as f64) * 100.0
            };

            let mut model_counts: HashMap<String, usize> = HashMap::new();
            for s in &sessions {
                if let Some(m) = &s.model_id {
                    if !m.trim().is_empty() {
                        *model_counts.entry(m.clone()).or_insert(0) += 1;
                    }
                }
            }
            let top_model = model_counts
                .into_iter()
                .max_by_key(|(_, c)| *c)
                .map(|(m, _)| m);

            let (rank, next_milestone) = pilot_rank_for_completed(completed);

            if as_json {
                let payload = serde_json::json!({
                    "pilot_rank": rank,
                    "next_rank_at_completed": next_milestone,
                    "total_runs": total_runs,
                    "completed_runs": completed,
                    "cancelled_runs": cancelled,
                    "error_runs": errors,
                    "completion_rate_pct": (completion_rate * 10.0).round() / 10.0,
                    "total_steps": total_steps,
                    "top_model": top_model,
                    "workflows": workflows.len(),
                    "memories": memories.len(),
                    "endpoints": eps.len(),
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(0);
            }

            let bar = if let Some(goal) = next_milestone {
                let ratio = (completed as f64 / goal as f64).clamp(0.0, 1.0);
                let filled = (ratio * 20.0).round() as usize;
                format!(
                    "[{}{}] {}/{} completed",
                    "#".repeat(filled),
                    "-".repeat(20usize.saturating_sub(filled)),
                    completed,
                    goal
                )
            } else {
                "[####################] MAX RANK".into()
            };

            println!("Open Skydive Pilot Flight Log");
            println!("  Pilot Rank   : {}", rank);
            println!("  Progress     : {}", bar);
            println!(
                "  Total Runs   : {} ({} completed, {} cancelled, {} errors — {:.1}% success)",
                total_runs, completed, cancelled, errors, completion_rate
            );
            println!("  Total Steps  : {}", total_steps);
            println!(
                "  Top Model    : {}",
                top_model.as_deref().unwrap_or("none yet")
            );
            println!(
                "  Library      : {} endpoint(s) | {} workflow(s) | {} memory fact(s)",
                eps.len(),
                workflows.len(),
                memories.len()
            );
            Ok(0)
        }
        CliCommand::History { limit, as_json } => {
            let sessions = db.list_sessions(limit)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&sessions)?);
                return Ok(0);
            }
            if sessions.is_empty() {
                println!("No local task history recorded yet.");
                return Ok(0);
            }
            for s in sessions {
                let short_id: String = s.id.chars().take(8).collect();
                let preview: String = s.instruction.chars().take(64).collect();
                println!(
                    "{} | {} | {:<10} | steps={:<2} | {} | {}",
                    short_id,
                    s.created_at.format("%Y-%m-%d %H:%M"),
                    s.status,
                    s.step_count,
                    s.model_id.as_deref().unwrap_or("-"),
                    preview
                );
            }
            Ok(0)
        }
        CliCommand::HistoryShow {
            session_id,
            as_json,
            as_markdown,
        } => {
            let session = resolve_session_by_id_or_prefix(&db, &session_id)?;
            let events = db.list_session_events(&session.id)?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "session": session,
                        "events": events,
                    }))?
                );
            } else if as_markdown {
                print!("{}", format_session_markdown_report(&session, &events));
            } else {
                println!("Session     : {}", session.id);
                println!("Instruction : {}", session.instruction);
                println!(
                    "Status      : {} (steps={}, model={})",
                    session.status,
                    session.step_count,
                    session.model_id.as_deref().unwrap_or("-")
                );
                if let Some(summary) = &session.summary {
                    println!("Summary     : {}", summary);
                }
                println!("Events ({}):", events.len());
                for ev in &events {
                    println!(
                        "  {} [{}] {} — {}",
                        ev.timestamp.format("%H:%M:%S"),
                        ev.kind.to_ascii_uppercase(),
                        ev.title,
                        ev.detail
                    );
                }
            }
            Ok(0)
        }
        CliCommand::MemoryList => {
            let mems = db.list_memories()?;
            if mems.is_empty() {
                println!("No local agent memory facts saved.");
                return Ok(0);
            }
            for m in mems {
                let short_id: String = m.id.chars().take(8).collect();
                println!(
                    "{} | [{}] ({}{}) {}",
                    short_id,
                    if m.enabled { "ON " } else { "OFF" },
                    m.category,
                    if m.pinned { ", pinned" } else { "" },
                    m.content
                );
            }
            Ok(0)
        }
        CliCommand::MemorySearch { query } => {
            let q = query.to_ascii_lowercase();
            let hits: Vec<_> = db
                .list_memories()?
                .into_iter()
                .filter(|m| {
                    m.content.to_ascii_lowercase().contains(&q)
                        || m.category.to_ascii_lowercase().contains(&q)
                })
                .collect();
            if hits.is_empty() {
                println!("No saved memory facts matching '{}'.", query);
                return Ok(0);
            }
            for m in hits {
                let short_id: String = m.id.chars().take(8).collect();
                println!(
                    "{} | [{}] ({}{}) {}",
                    short_id,
                    if m.enabled { "ON " } else { "OFF" },
                    m.category,
                    if m.pinned { ", pinned" } else { "" },
                    m.content
                );
            }
            Ok(0)
        }
        CliCommand::MemoryDelete { id_or_prefix } => {
            let m = resolve_memory_by_prefix(&db, &id_or_prefix)?;
            db.delete_memory(&m.id)?;
            println!("Deleted memory {} ({}).", &m.id[..m.id.len().min(8)], m.content);
            Ok(0)
        }
        CliCommand::MemoryUpdateFlag {
            id_or_prefix,
            pinned,
            enabled,
        } => {
            let mut m = resolve_memory_by_prefix(&db, &id_or_prefix)?;
            if let Some(p) = pinned {
                m.pinned = p;
            }
            if let Some(e) = enabled {
                m.enabled = e;
            }
            m.updated_at = Utc::now();
            db.upsert_memory(&m)?;
            println!(
                "Updated memory {} -> enabled={}, pinned={}",
                &m.id[..m.id.len().min(8)],
                m.enabled,
                m.pinned
            );
            Ok(0)
        }
        CliCommand::MemoryAdd { category, content } => {
            let now = Utc::now();
            let item = MemoryItemRecord {
                id: uuid::Uuid::new_v4().to_string(),
                category: category.clone(),
                content: content.clone(),
                enabled: true,
                pinned: false,
                created_at: now,
                updated_at: now,
            };
            db.upsert_memory(&item)?;
            println!("Saved local memory [{}]: {}", category, content);
            Ok(0)
        }
        CliCommand::MemoryExport { out_path } => {
            let mems = db.list_memories()?;
            let rendered = export_memories_json(&mems)?;
            if let Some(p) = out_path {
                let pb = PathBuf::from(&p);
                if let Some(parent) = pb.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&pb, &rendered)?;
                println!(
                    "Exported {} local agent memory item(s) to '{}'.",
                    mems.len(),
                    p
                );
            } else {
                println!("{}", rendered);
            }
            Ok(0)
        }
        CliCommand::MemoryImport { file_path } => {
            let raw = std::fs::read_to_string(&file_path)?;
            let parsed = parse_memories_import_json(&raw)?;
            let mut imported = 0usize;
            for item in parsed {
                db.upsert_memory(&item)?;
                imported += 1;
            }
            println!(
                "Imported {} local agent memory item(s) from '{}'.",
                imported, file_path
            );
            Ok(0)
        }
        CliCommand::Observe {
            include_ocr,
            as_json,
        } => {
            let settings = db.load_settings()?;
            let obs = observe_desktop(
                settings.capture,
                settings.observation,
                None,
                None,
                include_ocr,
            )
            .await?;
            if as_json {
                let mut light = obs;
                if let Some(shot) = light.screenshot.as_mut() {
                    shot.base64_data = format!("<{} bytes base64 omitted>", shot.byte_size);
                }
                println!("{}", serde_json::to_string_pretty(&light)?);
            } else {
                println!("Monitors        : {}", obs.monitors.len());
                if let Some(w) = &obs.active_window {
                    println!("Active Window   : \"{}\" ({})", w.title, w.process_name);
                } else {
                    println!("Active Window   : <none>");
                }
                println!("Open Windows    : {}", obs.visible_windows.len());
                println!("UI Elements     : {}", obs.ui_elements.len());
                println!("SoM Tags        : {}", obs.som_annotated_count);
                println!("Sensitive Blurs : {}", obs.sensitive_regions.len());
                if let Some(ocr) = &obs.ocr {
                    println!("OCR Available   : {} ({} lines)", ocr.available, ocr.lines.len());
                    if !ocr.full_text.is_empty() {
                        println!(
                            "--- OCR Preview ---\n{}",
                            ocr.full_text.chars().take(600).collect::<String>()
                        );
                    }
                }
            }
            Ok(0)
        }
        CliCommand::Run {
            instruction,
            endpoint_id,
            dry_run,
            max_steps,
            max_tokens,
            max_cost_usd,
            as_json,
            dangerously_skip_permissions,
        } => {
            execute_interactive_task(
                &db,
                &endpoints,
                vault,
                logger,
                instruction,
                endpoint_id,
                dry_run,
                max_steps,
                max_tokens,
                max_cost_usd,
                as_json,
                dangerously_skip_permissions,
                false,
            )
            .await
        }
        CliCommand::FsList { path } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_list_directory(
                &path,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::FsRead { path, max_bytes } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_read_text_file(
                &path,
                max_bytes,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::FsFind {
            path,
            pattern,
            extension,
            max_results,
        } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_find_files(
                &path,
                pattern.as_deref(),
                extension.as_deref(),
                max_results,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::FsSearch {
            path,
            query,
            max_results,
        } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_search_in_files(
                &path,
                &query,
                max_results,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::FsInfo { path } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_file_info(
                &path,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::FsHash { path } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_file_checksum(
                &path,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::FsDiff { path_a, path_b } => {
            let settings = db.load_settings()?;
            let out = crate::perception::fs_tools::safe_file_diff(
                &path_a,
                &path_b,
                &settings.observation.allowed_fs_roots,
            )?;
            println!("{}", out);
            Ok(0)
        }
        CliCommand::Logs {
            limit,
            level,
            as_json,
            clear,
        } => {
            let log_file = log_dir.join("open-skydive.log");
            if clear {
                if log_file.exists() {
                    std::fs::write(&log_file, "")?;
                }
                println!("Cleared local diagnostic log ({}).", log_file.display());
                return Ok(0);
            }
            let raw = std::fs::read_to_string(&log_file).unwrap_or_default();
            let lines = filter_diagnostic_log_lines(&raw, level.as_deref(), limit);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "log_file": log_file.display().to_string(),
                        "count": lines.len(),
                        "lines": lines,
                    }))?
                );
            } else if lines.is_empty() {
                println!("No diagnostic log entries found in {}.", log_file.display());
            } else {
                for l in lines {
                    println!("{}", l);
                }
            }
            Ok(0)
        }
        CliCommand::LocalStatus { as_json } => {
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let st = mgr.get_status()?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st)?);
                return Ok(0);
            }
            println!("Open Skydive Local LLM (llama.cpp)");
            println!("  Enabled          : {}", if st.settings.enabled { "yes" } else { "no (opt-in)" });
            println!(
                "  Hardware         : {}/{} | RAM {} MB (avail {} MB) | Dedicated VRAM {}",
                st.hardware.os,
                st.hardware.arch,
                st.hardware.total_ram_mb,
                st.hardware.available_ram_mb,
                st.hardware
                    .best_dedicated_vram_mb
                    .map(|v| format!("{} MB", v))
                    .unwrap_or_else(|| "none detected".into())
            );
            println!(
                "  Backend          : {} (auto: {}){}",
                st.backend.selected.label(),
                st.backend.auto_recommended.label(),
                if st.backend.is_override { " [override]" } else { "" }
            );
            if let Some(w) = &st.backend.warning {
                println!("  Backend Warning  : {}", w);
            }
            println!(
                "  llama.cpp Binary : {}",
                st.installed_binary
                    .as_ref()
                    .map(|b| format!("{} ({:?}) -> {}", b.release_tag, b.backend, b.executable_path))
                    .unwrap_or_else(|| "not installed".into())
            );
            println!(
                "  Selected Model   : {} ({} installed)",
                st.settings.selected_model_id,
                st.installed_models.len()
            );
            println!(
                "  Server Status    : {:?}{}{}",
                st.server.status,
                st.server
                    .pid
                    .map(|p| format!(" (PID {})", p))
                    .unwrap_or_default(),
                st.server
                    .endpoint_url
                    .as_ref()
                    .map(|u| format!(" -> {}", u))
                    .unwrap_or_default()
            );
            println!("  Managed Data Dir : {}", st.data_root);
            Ok(0)
        }
        CliCommand::LocalInstall {
            model_id,
            backend,
            mirror,
            release_tag,
            install_binary,
            install_model,
            confirmed,
        } => {
            if !confirmed {
                return Err(AppError::InvalidInput(
                    "Downloading llama.cpp and multi-GB vision model files requires explicit confirmation. Re-run with '--yes'."
                        .into(),
                ));
            }
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let cb: crate::local_llm::installer::ProgressCallback = Arc::new(|ev| {
                if let Some(total) = ev.total_bytes {
                    println!(
                        "[{:>5.1}%] {} ({:.1} / {:.1} MB)",
                        ev.overall_percent,
                        ev.message,
                        ev.downloaded_bytes as f64 / (1024.0 * 1024.0),
                        total as f64 / (1024.0 * 1024.0)
                    );
                } else if !ev.message.is_empty() {
                    println!("[{:>5.1}%] {}", ev.overall_percent, ev.message);
                }
            });
            let st = mgr
                .install(
                    crate::local_llm::LocalLlmInstallRequest {
                        confirmed: true,
                        model_id,
                        backend_override: backend,
                        hf_mirror_base_url: mirror,
                        release_tag,
                        install_binary,
                        install_model,
                        force_reinstall_binary: false,
                    },
                    Some(cb),
                )
                .await?;
            println!(
                "Local LLM installation ready. Run 'skydive local start' to launch llama-server (model={}).",
                st.settings.selected_model_id
            );
            Ok(0)
        }
        CliCommand::LocalStart {
            model_id,
            backend,
            port,
            as_json,
        } => {
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            if model_id.is_some() || backend.is_some() || port.is_some() {
                let mut cur = db.load_settings()?.local_llm;
                if let Some(mid) = model_id {
                    cur.selected_model_id = mid;
                }
                if let Some(b) = backend {
                    cur.backend_override = if b.eq_ignore_ascii_case("auto") {
                        None
                    } else {
                        Some(b.to_ascii_lowercase())
                    };
                }
                if let Some(p) = port {
                    cur.preferred_port = Some(p);
                }
                mgr.save_local_settings(cur).await?;
            }
            let st = mgr.start_server(true).await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                println!(
                    "Started managed local llama-server -> {} (PID {:?}, model={})",
                    st.server.endpoint_url.as_deref().unwrap_or("unknown"),
                    st.server.pid,
                    st.settings.selected_model_id
                );
            }
            Ok(0)
        }
        CliCommand::LocalStop { as_json } => {
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let st = mgr.stop_server().await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                println!("Managed local llama-server is now stopped.");
            }
            Ok(0)
        }
        CliCommand::LocalQuickstart {
            model_id,
            backend,
            mirror,
            release_tag,
            confirmed,
            as_json,
        } => {
            if !confirmed {
                return Err(AppError::InvalidInput(
                    "1-Click local quickstart downloads llama.cpp + multi-GB vision model and starts llama-server. Re-run with '--yes'."
                        .into(),
                ));
            }
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let cb: crate::local_llm::installer::ProgressCallback = Arc::new(move |ev| {
                if !as_json && !ev.message.is_empty() {
                    println!("[{:>5.1}%] {}", ev.overall_percent, ev.message);
                }
            });
            let st = mgr
                .one_click_setup_and_start(
                    crate::local_llm::LocalLlmInstallRequest {
                        confirmed: true,
                        model_id,
                        backend_override: backend,
                        hf_mirror_base_url: mirror,
                        release_tag,
                        install_binary: true,
                        install_model: true,
                        force_reinstall_binary: false,
                    },
                    true,
                    Some(cb),
                )
                .await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                println!(
                    "1-Click Local Model ready! Running {} on {} (PID {:?}) as your default endpoint.",
                    st.settings.selected_model_id,
                    st.server.endpoint_url.as_deref().unwrap_or("127.0.0.1"),
                    st.server.pid
                );
            }
            Ok(0)
        }
        CliCommand::LocalUse { model_id, as_json } => {
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let st = mgr.one_click_switch_and_start_model(&model_id, true).await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&st)?);
            } else {
                println!(
                    "Switched & started local vision model '{}' -> {} (set as default endpoint).",
                    st.settings.selected_model_id,
                    st.server.endpoint_url.as_deref().unwrap_or("127.0.0.1")
                );
            }
            Ok(0)
        }
        CliCommand::LocalHealth { as_json } => {
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let rep = mgr.one_click_health_check().await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!("{}", rep.summary);
                for issue in &rep.issues {
                    println!("  - {}", issue);
                }
            }
            Ok(if rep.ok { 0 } else { 2 })
        }
        CliCommand::LocalUninstall {
            remove_binaries,
            remove_models,
            remove_endpoint,
            confirmed,
        } => {
            if !confirmed {
                return Err(AppError::InvalidInput(
                    "Refusing to remove local LLM files or configuration without '--yes'. Re-run with '--yes'."
                        .into(),
                ));
            }
            let mgr = crate::local_llm::LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );
            let res = mgr
                .uninstall(crate::local_llm::LocalLlmUninstallRequest {
                    confirmed: true,
                    remove_binaries,
                    remove_models,
                    remove_endpoint,
                })
                .await?;
            println!("{}", res.summary);
            Ok(0)
        }
        _ => Ok(0),
    }
}

fn read_line_prompt_stderr(prompt: &str) -> String {
    eprint!("{}", prompt);
    let _ = io::stderr().flush();
    let mut line = String::new();
    let stdin = io::stdin();
    let _ = stdin.lock().read_line(&mut line);
    line.trim().to_string()
}

/// Connected Android device entry parsed from `adb devices -l`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdbDeviceInfo {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub device: Option<String>,
}

/// Parses standard `adb devices -l` stdout lines into structured `AdbDeviceInfo` records.
pub fn parse_adb_devices_output(raw: &str) -> Vec<AdbDeviceInfo> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("List of devices")
            || trimmed.starts_with('*')
        {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let serial = parts[0].to_string();
        let state = parts[1].to_string();
        let mut model = None;
        let mut device = None;
        for token in parts.iter().skip(2) {
            if let Some(m) = token.strip_prefix("model:") {
                model = Some(m.replace('_', " "));
            } else if let Some(d) = token.strip_prefix("device:") {
                device = Some(d.to_string());
            }
        }
        out.push(AdbDeviceInfo {
            serial,
            state,
            model,
            device,
        });
    }
    out
}

fn run_adb_command(serial: Option<&str>, args: &[&str]) -> AppResult<Vec<u8>> {
    let mut cmd = std::process::Command::new("adb");
    if let Some(s) = serial.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.args(["-s", s]);
    }
    cmd.args(args);
    let out = cmd.output().map_err(|e| {
        AppError::Interaction(format!(
            "Failed running 'adb' ({}). Install Android Platform Tools and ensure 'adb' is on PATH.",
            e
        ))
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(AppError::Interaction(format!(
            "adb {:?} failed: {}",
            args,
            if err.is_empty() {
                format!("exit code {:?}", out.status.code())
            } else {
                err
            }
        )));
    }
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_subcommands_and_flags() {
        assert_eq!(parse_cli_args(&[]), Ok(CliCommand::Help { topic: None }));
        assert_eq!(
            parse_cli_args(&["--version".into()]),
            Ok(CliCommand::Version { as_json: false })
        );
        assert_eq!(
            parse_cli_args(&["doctor".into()]),
            Ok(CliCommand::Doctor {
                as_json: false,
                as_markdown: false,
                check: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["doctor".into(), "--json".into()]),
            Ok(CliCommand::Doctor {
                as_json: true,
                as_markdown: false,
                check: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "list".into()]),
            Ok(CliCommand::EndpointsList)
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "test".into(), "ep-1".into()]),
            Ok(CliCommand::EndpointsTest {
                endpoint_id: Some("ep-1".into())
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "endpoints".into(),
                "add".into(),
                "--name".into(),
                "Claude".into(),
                "--url".into(),
                "https://api.anthropic.com/v1".into(),
                "--model".into(),
                "claude-sonnet-4".into(),
                "--protocol".into(),
                "anthropic".into(),
                "--api-key-env".into(),
                "ANTHROPIC_API_KEY".into(),
                "--default".into(),
                "--no-vision".into()
            ]),
            Ok(CliCommand::EndpointsAdd {
                name: "Claude".into(),
                base_url: "https://api.anthropic.com/v1".into(),
                model_id: "claude-sonnet-4".into(),
                protocol: ApiProtocol::AnthropicMessages,
                api_key: None,
                api_key_env: Some("ANTHROPIC_API_KEY".into()),
                set_default: true,
                supports_vision: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "default".into(), "ep-9".into()]),
            Ok(CliCommand::EndpointsDefault {
                endpoint_id: "ep-9".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "delete".into(), "ep-9".into()]),
            Ok(CliCommand::EndpointsDelete {
                endpoint_id: "ep-9".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "--limit".into(), "25".into(), "--json".into()]),
            Ok(CliCommand::History {
                limit: 25,
                as_json: true
            })
        );
        assert_eq!(
            parse_cli_args(&["observe".into(), "--ocr".into(), "--json".into()]),
            Ok(CliCommand::Observe {
                include_ocr: true,
                as_json: true
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "run".into(),
                "--dry-run".into(),
                "--json".into(),
                "--dangerously-skip-permissions".into(),
                "--max-steps".into(),
                "10".into(),
                "--max-tokens".into(),
                "25000".into(),
                "--endpoint".into(),
                "ep-2".into(),
                "Open".into(),
                "Chrome".into()
            ]),
            Ok(CliCommand::Run {
                instruction: "Open Chrome".into(),
                endpoint_id: Some("ep-2".into()),
                dry_run: true,
                max_steps: Some(10),
                max_tokens: Some(25000),
                max_cost_usd: None,
                as_json: true,
                dangerously_skip_permissions: true,
            })
        );
        let mut expected_vars = HashMap::new();
        expected_vars.insert("topic".into(), "Rust".into());
        assert_eq!(
            parse_cli_args(&[
                "workflows".into(),
                "run".into(),
                "Research".into(),
                "--var".into(),
                "topic=Rust".into(),
                "--dry-run".into(),
                "--dangerously-skip-permissions".into()
            ]),
            Ok(CliCommand::WorkflowsRun {
                name_or_id: "Research".into(),
                vars: expected_vars,
                endpoint_id: None,
                dry_run: true,
                max_steps: None,
                max_tokens: None,
                max_cost_usd: None,
                as_json: false,
                dangerously_skip_permissions: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["permissions".into(), "show".into(), "--json".into()]),
            Ok(CliCommand::PermissionsShow { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "permissions".into(),
                "set".into(),
                "allow_app_launch".into(),
                "true".into()
            ]),
            Ok(CliCommand::PermissionsSet {
                key: "allow_app_launch".into(),
                value: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["permissions".into(), "profile".into(), "power".into()]),
            Ok(CliCommand::PermissionsProfile {
                profile: PermissionProfile::PowerUser
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "chat".into(),
                "--dry-run".into(),
                "--max-tokens".into(),
                "12000".into()
            ]),
            Ok(CliCommand::Chat {
                endpoint_id: None,
                dry_run: true,
                max_steps: None,
                max_tokens: Some(12000),
                max_cost_usd: None,
                dangerously_skip_permissions: false,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "path".into(),
                "install".into(),
                "--dir".into(),
                "C:\\Apps\\Open Skydive".into()
            ]),
            Ok(CliCommand::PathInstall {
                dir: Some("C:\\Apps\\Open Skydive".into())
            })
        );
        assert!(parse_cli_args(&["run".into()]).is_err());
        assert!(parse_cli_args(&["endpoints".into(), "add".into()]).is_err());
    }

    #[test]
    fn substitutes_workflow_template_variables_and_reports_missing() {
        let mut vars = HashMap::new();
        vars.insert("topic".into(), "Open Skydive".into());
        let (rendered, missing) =
            substitute_workflow_vars("Search for {{ topic }} and save to {{folder}}", &vars);
        assert_eq!(rendered, "Search for Open Skydive and save to {{folder}}");
        assert_eq!(missing, vec!["folder".to_string()]);
    }

    #[test]
    fn adds_deduplicates_and_removes_path_entries_safely() {
        let base = r"C:\Windows\System32;C:\Program Files\Git\cmd";
        let (added, changed) =
            add_dir_to_path_string(base, r"C:\Users\Me\AppData\Local\Open Skydive\", ';', true);
        assert!(changed);
        assert!(added.ends_with(r"C:\Users\Me\AppData\Local\Open Skydive"));

        // Adding same entry again (different case / trailing slash) must be a no-op
        let (again, changed2) =
            add_dir_to_path_string(&added, r"c:\users\me\appdata\local\open skydive", ';', true);
        assert!(!changed2);
        assert_eq!(again, added);

        // Removing entry restores original PATH exactly
        let (removed, changed3) =
            remove_dir_from_path_string(&added, r"C:\Users\Me\AppData\Local\Open Skydive", ';', true);
        assert!(changed3);
        assert_eq!(removed, base);
    }

    #[test]
    fn probes_platform_desktop_tools() {
        let tools = probe_platform_tools();
        assert!(!tools.is_empty());
        assert!(tools.iter().any(|t| t.role == "Screen Capture"));
        assert!(tools.iter().any(|t| t.role == "Secret Storage"));
    }

    #[test]
    fn dangerously_skip_permissions_unlocks_execution_while_preserving_privacy_blur() {
        let mut settings = AppSettings::default();
        assert!(!settings.execution.allow_app_launch);
        assert!(!settings.execution.allow_shell_commands);
        assert!(settings.execution.require_confirmation_for_consequential);
        settings.execution.allowed_window_patterns = vec!["Notepad".into()];

        apply_dangerously_skip_permissions(&mut settings);

        assert!(settings.execution.allow_app_launch);
        assert!(settings.execution.allow_shell_commands);
        assert!(settings.execution.allow_mouse_control);
        assert!(settings.execution.allow_keyboard_input);
        assert!(settings.execution.allow_app_switching);
        assert!(settings.observation.allow_filesystem_read);
        assert!(!settings.execution.require_confirmation_for_consequential);
        assert!(!settings.execution.require_confirmation_for_all_actions);
        assert!(!settings.execution.require_confirmation_for_sensitive_windows);
        assert!(!settings.execution.require_confirmation_for_form_submit);
        assert!(!settings.execution.require_confirmation_for_file_deletion);
        assert!(settings.execution.allowed_window_patterns.is_empty());
        // Privacy protections remain intact
        assert!(settings.observation.redact_password_fields);
        assert!(settings.observation.blur_sensitive_regions_in_capture);
    }

    #[test]
    fn sets_individual_permissions_and_restores_via_guard() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();

        let mut settings = db.load_settings().unwrap();
        assert!(!settings.execution.allow_app_launch);
        apply_permission_flag(&mut settings, "allow_app_launch", true).unwrap();
        assert!(settings.execution.allow_app_launch);
        assert!(apply_permission_flag(&mut settings, "nonexistent_flag", true).is_err());

        // Verify RAII restore guard restores original safe settings on Drop
        let original = db.load_settings().unwrap();
        assert!(!original.execution.allow_app_launch);
        {
            let mut overridden = original.clone();
            apply_dangerously_skip_permissions(&mut overridden);
            db.save_settings(&overridden).unwrap();
            let _guard = SettingsRestoreGuard {
                db: db.clone(),
                original: original.clone(),
                active: true,
            };
            assert!(db.load_settings().unwrap().execution.allow_app_launch);
        }
        // After guard drops, original permissions MUST be restored cleanly!
        assert!(!db.load_settings().unwrap().execution.allow_app_launch);
        assert!(db.load_settings().unwrap().execution.require_confirmation_for_consequential);
    }

    #[test]
    fn parses_v036_wildcard_cli_commands_and_helpers() {
        assert_eq!(
            parse_cli_args(&["stats".into(), "--json".into()]),
            Ok(CliCommand::Stats { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&["fortune".into(), "--plain".into()]),
            Ok(CliCommand::Fortune { plain: true })
        );
        assert_eq!(
            parse_cli_args(&["roll".into(), "3d20".into()]),
            Ok(CliCommand::Roll { spec: "3d20".into() })
        );
        assert_eq!(parse_cli_args(&["coin".into()]), Ok(CliCommand::Coin));
        assert_eq!(
            parse_cli_args(&["snap".into(), "--out".into(), "shot.png".into(), "--blur".into()]),
            Ok(CliCommand::Snap {
                out_path: Some("shot.png".into()),
                blur_sensitive: true,
            })
        );
        assert!(parse_cli_args(&["roll".into(), "notdice".into()]).is_err());

        assert_eq!(parse_dice_spec("d100"), Ok((1, 100)));
        assert_eq!(parse_dice_spec("4d6"), Ok((4, 6)));
        let rolls = roll_dice_from_seed(5, 20, 42);
        assert_eq!(rolls.len(), 5);
        assert!(rolls.iter().all(|&r| (1..=20).contains(&r)));

        assert_eq!(pilot_rank_for_completed(0), ("Trainee Parachutist", Some(3)));
        assert_eq!(pilot_rank_for_completed(12), ("Solo Skydiver", Some(25)));
        assert_eq!(pilot_rank_for_completed(99), ("Stratosphere Legend", None));
        assert!(!pick_fortune_for_seed(12345).is_empty());
    }

    #[test]
    fn parses_v0311_cli_subcommands_completions_and_session_lookup() {
        assert_eq!(
            parse_cli_args(&["completions".into(), "powershell".into()]),
            Ok(CliCommand::Completions {
                shell: "powershell".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["completions".into(), "pwsh".into()]),
            Ok(CliCommand::Completions {
                shell: "powershell".into()
            })
        );
        assert!(parse_cli_args(&["completions".into(), "cmd".into()]).is_err());
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "scan".into(), "--import".into(), "--json".into()]),
            Ok(CliCommand::EndpointsScan {
                import_found: true,
                as_json: true
            })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "show".into(), "latest".into(), "--markdown".into()]),
            Ok(CliCommand::HistoryShow {
                session_id: "latest".into(),
                as_json: false,
                as_markdown: true
            })
        );
        assert_eq!(
            parse_cli_args(&["update-check".into(), "--json".into()]),
            Ok(CliCommand::UpdateCheck { as_json: true })
        );

        for shell in ["bash", "zsh", "fish", "powershell"] {
            let script = generate_shell_completions(shell).unwrap();
            assert!(script.contains("skydive"));
            assert!(script.contains("dangerously-skip-permissions"));
        }

        // Test prefix & latest session resolution + Markdown report export
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("hist.db")).unwrap();
        let now = Utc::now();
        let s1 = crate::models::TaskSessionRecord {
            id: "abcd1234-0000-4000-8000-000000000001".into(),
            instruction: "Open calculator".into(),
            endpoint_id: None,
            model_id: Some("gpt-4o".into()),
            status: "completed".into(),
            summary: Some("Opened calculator cleanly.".into()),
            step_count: 2,
            created_at: now,
            updated_at: now,
        };
        db.upsert_session(&s1).unwrap();
        let ev = TaskEventRecord {
            id: "ev-1".into(),
            session_id: s1.id.clone(),
            kind: "action".into(),
            title: "Launch calc".into(),
            detail: "OK".into(),
            risk_level: None,
            timestamp: now,
        };
        db.append_task_event(&ev).unwrap();

        assert_eq!(resolve_session_by_id_or_prefix(&db, "latest").unwrap().id, s1.id);
        assert_eq!(resolve_session_by_id_or_prefix(&db, "abcd12").unwrap().id, s1.id);
        assert!(resolve_session_by_id_or_prefix(&db, "zzzzzz").is_err());

        let md = format_session_markdown_report(&s1, &[ev]);
        assert!(md.contains("# Open Skydive Session Report"));
        assert!(md.contains("Open calculator"));
        assert!(md.contains("Launch calc"));
    }

    #[test]
    fn parses_v043_memory_management_commands_and_prefix_lookup() {
        assert_eq!(
            parse_cli_args(&["memory".into(), "search".into(), "rust".into(), "repo".into()]),
            Ok(CliCommand::MemorySearch {
                query: "rust repo".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["memory".into(), "delete".into(), "mem123".into()]),
            Ok(CliCommand::MemoryDelete {
                id_or_prefix: "mem123".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["memory".into(), "pin".into(), "mem123".into()]),
            Ok(CliCommand::MemoryUpdateFlag {
                id_or_prefix: "mem123".into(),
                pinned: Some(true),
                enabled: None,
            })
        );
        assert_eq!(
            parse_cli_args(&["memory".into(), "disable".into(), "mem123".into()]),
            Ok(CliCommand::MemoryUpdateFlag {
                id_or_prefix: "mem123".into(),
                pinned: None,
                enabled: Some(false),
            })
        );

        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("mem.db")).unwrap();
        let now = Utc::now();
        let m = MemoryItemRecord {
            id: "deadbeef-0000-4000-8000-000000000001".into(),
            category: "Workspace".into(),
            content: "Prefer PowerShell".into(),
            enabled: true,
            pinned: false,
            created_at: now,
            updated_at: now,
        };
        db.upsert_memory(&m).unwrap();
        assert_eq!(resolve_memory_by_prefix(&db, "deadbe").unwrap().id, m.id);
        assert!(resolve_memory_by_prefix(&db, "ffffff").is_err());
    }

    #[test]
    fn parses_v044_workflow_crud_and_transfer_commands() {
        assert_eq!(
            parse_cli_args(&[
                "workflows".into(),
                "add".into(),
                "--name".into(),
                "Morning Brief".into(),
                "--prompt".into(),
                "Summarize active window".into(),
                "--category".into(),
                "Daily".into(),
                "--pin".into()
            ]),
            Ok(CliCommand::WorkflowsAdd {
                name: "Morning Brief".into(),
                instruction: "Summarize active window".into(),
                category: "Daily".into(),
                description: String::new(),
                pinned: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["workflows".into(), "delete".into(), "Morning".into(), "Brief".into()]),
            Ok(CliCommand::WorkflowsDelete {
                name_or_id: "Morning Brief".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["workflows".into(), "export".into(), "--out".into(), "wf.json".into()]),
            Ok(CliCommand::WorkflowsExport {
                out_path: Some("wf.json".into())
            })
        );
        assert_eq!(
            parse_cli_args(&["workflows".into(), "import".into(), "wf.json".into()]),
            Ok(CliCommand::WorkflowsImport {
                file_path: "wf.json".into()
            })
        );
    }

    #[test]
    fn parses_v045_settings_and_endpoints_backup_roundtrip() {
        assert_eq!(
            parse_cli_args(&["settings".into(), "export".into(), "--out".into(), "s.json".into()]),
            Ok(CliCommand::SettingsExport {
                out_path: Some("s.json".into())
            })
        );
        assert_eq!(
            parse_cli_args(&["settings".into(), "import".into(), "s.json".into()]),
            Ok(CliCommand::SettingsImport {
                file_path: "s.json".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "export".into(), "--out".into(), "ep.json".into()]),
            Ok(CliCommand::EndpointsExport {
                out_path: Some("ep.json".into())
            })
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "import".into(), "ep.json".into()]),
            Ok(CliCommand::EndpointsImport {
                file_path: "ep.json".into()
            })
        );

        let mut cfg = AppSettings::default();
        cfg.voice.has_voice_api_key = true;
        cfg.agent.max_steps_per_task = 42;
        cfg.agent.max_tokens_per_task = Some(75_000);
        let json = export_redacted_settings_json(&cfg).unwrap();
        assert!(json.contains("\"has_voice_api_key\": false"));
        let restored = parse_redacted_settings_json(&json).unwrap();
        assert_eq!(restored.agent.max_steps_per_task, 42);
        assert_eq!(restored.agent.max_tokens_per_task, Some(75_000));
        assert!(!restored.voice.has_voice_api_key);
    }

    #[test]
    fn parses_v046_vault_commands_and_resolves_entries_without_leaking_secrets() {
        assert_eq!(
            parse_cli_args(&["vault".into(), "list".into(), "--json".into()]),
            Ok(CliCommand::VaultList { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "vault".into(),
                "add".into(),
                "--label".into(),
                "WSL Sudo".into(),
                "--username".into(),
                "iris8".into(),
                "--hints".into(),
                "sudo, wsl, ubuntu".into(),
                "--secret-env".into(),
                "WSL_PASS".into()
            ]),
            Ok(CliCommand::VaultAdd {
                label: "WSL Sudo".into(),
                username: Some("iris8".into()),
                hints: vec!["sudo".into(), "wsl".into(), "ubuntu".into()],
                notes: String::new(),
                secret: None,
                secret_env: Some("WSL_PASS".into()),
            })
        );
        assert_eq!(
            parse_cli_args(&["vault".into(), "delete".into(), "WSL".into(), "Sudo".into()]),
            Ok(CliCommand::VaultDelete {
                target: "WSL Sudo".into()
            })
        );

        let db = Database::open_in_memory().unwrap();
        let creds = Arc::new(crate::storage::credentials::MemoryCredentialStore::new());
        let vault = CredentialVault::new(db, creds, DiagnosticLogger::new(None));
        let saved = vault
            .upsert_entry(VaultUpsertRequest {
                id: None,
                label: "GitHub Token".into(),
                username: Some("jihoo125".into()),
                match_hints: vec!["github".into()],
                notes: String::new(),
                secret: Some("SuperSecretValue!123".into()),
            })
            .unwrap();
        let json = serde_json::to_string(&vault.list_entries().unwrap()).unwrap();
        assert!(!json.contains("SuperSecretValue!123"));
        assert_eq!(
            resolve_vault_entry_by_target(&vault, "github token").unwrap().id,
            saved.id
        );
        assert_eq!(
            resolve_vault_entry_by_target(&vault, &saved.id[..8]).unwrap().id,
            saved.id
        );
    }

    #[test]
    fn parses_v047_batch_and_history_maintenance_commands() {
        assert_eq!(
            parse_cli_args(&[
                "batch".into(),
                "tasks.txt".into(),
                "--dry-run".into(),
                "--stop-on-error".into(),
                "--max-tokens".into(),
                "15000".into()
            ]),
            Ok(CliCommand::Batch {
                file_path: "tasks.txt".into(),
                endpoint_id: None,
                dry_run: true,
                max_steps: None,
                max_tokens: Some(15000),
                max_cost_usd: None,
                stop_on_error: true,
                dangerously_skip_permissions: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "delete".into(), "latest".into()]),
            Ok(CliCommand::HistoryDelete {
                session_id: "latest".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "prune".into(), "--keep".into(), "10".into()]),
            Ok(CliCommand::HistoryPrune { keep: 10 })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "clear".into()]),
            Ok(CliCommand::HistoryClear { confirmed: false })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "clear".into(), "--yes".into()]),
            Ok(CliCommand::HistoryClear { confirmed: true })
        );

        let lines = parse_batch_file_lines(
            "# Daily checklist\n\n  Summarize active window  \n# skip this\nOpen Notepad\n",
        );
        assert_eq!(
            lines,
            vec!["Summarize active window".to_string(), "Open Notepad".to_string()]
        );
    }

    #[test]
    fn parses_v048_monitors_and_windows_commands() {
        assert_eq!(
            parse_cli_args(&["monitors".into(), "--json".into()]),
            Ok(CliCommand::Monitors { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&["windows".into(), "list".into(), "--json".into()]),
            Ok(CliCommand::WindowsList { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "windows".into(),
                "focus".into(),
                "--title".into(),
                "Notepad".into(),
                "--process".into(),
                "notepad.exe".into()
            ]),
            Ok(CliCommand::WindowsFocus {
                hwnd: None,
                title: Some("Notepad".into()),
                process: Some("notepad.exe".into()),
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "windows".into(),
                "action".into(),
                "snap_left".into(),
                "--hwnd".into(),
                "0x2a".into()
            ]),
            Ok(CliCommand::WindowsAction {
                operation: WindowOperation::SnapLeft,
                hwnd: Some(42),
                title: None,
                process: None,
            })
        );
        assert!(parse_cli_args(&["windows".into(), "focus".into()]).is_err());
        assert!(parse_cli_args(&["windows".into(), "action".into(), "explode".into()]).is_err());
    }

    #[test]
    fn parses_v049_clipboard_open_and_updated_completions() {
        assert_eq!(
            parse_cli_args(&["clipboard".into(), "get".into(), "--redact".into()]),
            Ok(CliCommand::ClipboardGet { redact: true })
        );
        assert_eq!(
            parse_cli_args(&["clipboard".into(), "set".into(), "hello".into(), "world".into()]),
            Ok(CliCommand::ClipboardSet {
                text: "hello world".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["open".into(), "https://github.com/Jihoo125/skydive".into()]),
            Ok(CliCommand::OpenUrl {
                url: "https://github.com/Jihoo125/skydive".into()
            })
        );
        // Must strictly block non-HTTP(S) schemes at CLI parse time
        assert!(parse_cli_args(&["open".into(), "file:///etc/passwd".into()]).is_err());
        assert!(parse_cli_args(&["open".into(), "javascript:alert(1)".into()]).is_err());

        for shell in ["bash", "zsh", "fish", "powershell"] {
            let script = generate_shell_completions(shell).unwrap();
            for expected in ["batch", "vault", "settings", "monitors", "windows", "clipboard", "open"]
            {
                assert!(
                    script.contains(expected),
                    "shell '{}' completion missing '{}'",
                    shell,
                    expected
                );
            }
        }
    }

    #[test]
    fn parses_v050_watch_pricing_and_max_cost_commands() {
        assert_eq!(
            parse_cli_args(&[
                "watch".into(),
                "--interval".into(),
                "30".into(),
                "--max-runs".into(),
                "5".into(),
                "--max-cost".into(),
                "0.25".into(),
                "--dry-run".into(),
                "Check".into(),
                "build".into(),
                "status".into()
            ]),
            Ok(CliCommand::Watch {
                instruction: "Check build status".into(),
                interval_secs: 30,
                max_runs: Some(5),
                endpoint_id: None,
                dry_run: true,
                max_steps: None,
                max_tokens: None,
                max_cost_usd: Some(0.25),
                dangerously_skip_permissions: false,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "endpoints".into(),
                "pricing".into(),
                "ep-1".into(),
                "--input".into(),
                "2.5".into(),
                "--output".into(),
                "10.0".into()
            ]),
            Ok(CliCommand::EndpointsPricing {
                endpoint_id: "ep-1".into(),
                input_per_1m: Some(2.5),
                output_per_1m: Some(10.0),
                clear: false,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "run".into(),
                "--max-cost".into(),
                "0.5".into(),
                "Organize".into(),
                "folder".into()
            ]),
            Ok(CliCommand::Run {
                instruction: "Organize folder".into(),
                endpoint_id: None,
                dry_run: false,
                max_steps: None,
                max_tokens: None,
                max_cost_usd: Some(0.5),
                as_json: false,
                dangerously_skip_permissions: false,
            })
        );
        assert!(parse_cli_args(&["run".into(), "--max-cost".into(), "-1".into(), "x".into()]).is_err());
        assert!(parse_cli_args(&["watch".into()]).is_err());

        let bash = generate_shell_completions("bash").unwrap();
        assert!(bash.contains("watch"));
        assert!(bash.contains("--max-cost"));
    }

    #[test]
    fn parses_v053_fs_workspace_commands() {
        assert_eq!(
            parse_cli_args(&["fs".into(), "list".into(), "src".into()]),
            Ok(CliCommand::FsList { path: "src".into() })
        );
        assert_eq!(
            parse_cli_args(&[
                "fs".into(),
                "read".into(),
                "README.md".into(),
                "--max-bytes".into(),
                "2048".into()
            ]),
            Ok(CliCommand::FsRead {
                path: "README.md".into(),
                max_bytes: Some(2048),
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "fs".into(),
                "find".into(),
                ".".into(),
                "--pattern".into(),
                "*.rs".into(),
                "--ext".into(),
                "rs".into(),
                "--max".into(),
                "25".into()
            ]),
            Ok(CliCommand::FsFind {
                path: ".".into(),
                pattern: Some("*.rs".into()),
                extension: Some("rs".into()),
                max_results: Some(25),
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "fs".into(),
                "search".into(),
                "src".into(),
                "safe_find_files".into(),
                "--max".into(),
                "10".into()
            ]),
            Ok(CliCommand::FsSearch {
                path: "src".into(),
                query: "safe_find_files".into(),
                max_results: Some(10),
            })
        );
        assert_eq!(
            parse_cli_args(&["fs".into(), "info".into(), "Cargo.toml".into()]),
            Ok(CliCommand::FsInfo {
                path: "Cargo.toml".into()
            })
        );
        assert!(parse_cli_args(&["fs".into(), "read".into()]).is_err());
        assert!(parse_cli_args(&["fs".into(), "search".into(), "src".into()]).is_err());
    }

    #[test]
    fn parses_v054_logs_and_doctor_markdown_commands() {
        assert_eq!(
            parse_cli_args(&["doctor".into(), "--markdown".into()]),
            Ok(CliCommand::Doctor {
                as_json: false,
                as_markdown: true,
                check: false,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "logs".into(),
                "--level".into(),
                "error".into(),
                "--limit".into(),
                "20".into(),
                "--json".into()
            ]),
            Ok(CliCommand::Logs {
                limit: 20,
                level: Some("ERROR".into()),
                as_json: true,
                clear: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["logs".into(), "clear".into()]),
            Ok(CliCommand::Logs {
                limit: 0,
                level: None,
                as_json: false,
                clear: true,
            })
        );

        let sample = "2026-12-23T00:00:00Z [INFO] [agent] started\n2026-12-23T00:00:01Z [ERROR] [ai] failed with sk-proj-supersecret1234567890\n2026-12-23T00:00:02Z [ERROR] [ai] timeout\n";
        let errs = filter_diagnostic_log_lines(sample, Some("error"), 10);
        assert_eq!(errs.len(), 2);
        assert!(!errs[0].contains("sk-proj-supersecret1234567890"));
        assert_eq!(filter_diagnostic_log_lines(sample, Some("error"), 1).len(), 1);
    }

    #[test]
    fn parses_v055_endpoint_models_duplicate_and_header_commands() {
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "models".into(), "ep-7".into(), "--json".into()]),
            Ok(CliCommand::EndpointsModels {
                endpoint_id: Some("ep-7".into()),
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "duplicate".into(), "ep-7".into()]),
            Ok(CliCommand::EndpointsDuplicate {
                endpoint_id: "ep-7".into()
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "endpoints".into(),
                "header".into(),
                "ep-7".into(),
                "X-Org-Id".into(),
                "org_123".into()
            ]),
            Ok(CliCommand::EndpointsHeader {
                endpoint_id: "ep-7".into(),
                name: "X-Org-Id".into(),
                value: Some("org_123".into()),
                remove: false,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "endpoints".into(),
                "header".into(),
                "ep-7".into(),
                "--remove".into(),
                "X-Org-Id".into()
            ]),
            Ok(CliCommand::EndpointsHeader {
                endpoint_id: "ep-7".into(),
                name: "X-Org-Id".into(),
                value: None,
                remove: true,
            })
        );
    }

    #[test]
    fn parses_v056_history_search_and_csv_markdown_export() {
        assert_eq!(
            parse_cli_args(&[
                "history".into(),
                "search".into(),
                "Notepad".into(),
                "--status".into(),
                "completed".into(),
                "--limit".into(),
                "20".into(),
                "--json".into()
            ]),
            Ok(CliCommand::HistorySearch {
                query: "Notepad".into(),
                status: Some("completed".into()),
                limit: 20,
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "history".into(),
                "export".into(),
                "--format".into(),
                "csv".into(),
                "--out".into(),
                "hist.csv".into()
            ]),
            Ok(CliCommand::HistoryExport {
                format: "csv".into(),
                out_path: Some("hist.csv".into()),
                limit: 200,
            })
        );

        let now = Utc::now();
        let s = crate::models::TaskSessionRecord {
            id: "11223344-0000-0000-0000-000000000000".into(),
            instruction: "=SUM(A1), \"quote\" test".into(),
            endpoint_id: None,
            model_id: Some("gpt-4o".into()),
            status: "completed".into(),
            summary: Some("Done".into()),
            step_count: 3,
            created_at: now,
            updated_at: now,
        };
        let csv = format_sessions_export(&[s.clone()], "csv").unwrap();
        assert!(csv.contains("id,created_at,status"));
        assert!(csv.contains("\"'=SUM(A1), \"\"quote\"\" test\""));
        let md = format_sessions_export(&[s], "markdown").unwrap();
        assert!(md.contains("| `11223344` |"));
    }

    #[test]
    fn parses_v057_config_and_roots_commands() {
        assert_eq!(
            parse_cli_args(&["config".into(), "show".into(), "--json".into()]),
            Ok(CliCommand::ConfigShow { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "config".into(),
                "set".into(),
                "max_cost_usd_per_task".into(),
                "0.75".into()
            ]),
            Ok(CliCommand::ConfigSet {
                key: "max_cost_usd_per_task".into(),
                value: "0.75".into(),
            })
        );
        assert_eq!(
            parse_cli_args(&["config".into(), "roots".into(), "add".into(), "A:\\skydv".into()]),
            Ok(CliCommand::ConfigRoots {
                action: "add".into(),
                path: Some("A:\\skydv".into()),
            })
        );

        let mut cfg = AppSettings::default();
        apply_config_setting(&mut cfg, "max_steps_per_task", "40").unwrap();
        apply_config_setting(&mut cfg, "max_cost_usd_per_task", "1.25").unwrap();
        apply_config_setting(&mut cfg, "theme", "light").unwrap();
        apply_config_setting(&mut cfg, "dry_run_mode", "true").unwrap();
        assert_eq!(cfg.agent.max_steps_per_task, 40);
        assert_eq!(cfg.agent.max_cost_usd_per_task, Some(1.25));
        assert_eq!(cfg.appearance.theme, "light");
        assert!(cfg.agent.dry_run_mode);

        apply_config_setting(&mut cfg, "max_cost_usd_per_task", "unlimited").unwrap();
        assert_eq!(cfg.agent.max_cost_usd_per_task, None);
        assert!(apply_config_setting(&mut cfg, "theme", "neon_rainbow").is_err());
        assert!(apply_config_setting(&mut cfg, "unknown_key", "1").is_err());
    }

    #[test]
    fn parses_v058_workflows_show_and_idempotent_seeder() {
        assert_eq!(
            parse_cli_args(&[
                "workflows".into(),
                "show".into(),
                "Summarize".into(),
                "Active".into(),
                "--json".into()
            ]),
            Ok(CliCommand::WorkflowsShow {
                name_or_id: "Summarize Active".into(),
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["workflows".into(), "seed".into()]),
            Ok(CliCommand::WorkflowsSeed)
        );
        assert_eq!(
            extract_workflow_template_vars("Snap {{left_app}} and {{ right_app }} then {{left_app}}"),
            vec!["left_app".to_string(), "right_app".to_string()]
        );

        let db = Database::open_in_memory().unwrap();
        let first = seed_starter_workflows(&db).unwrap();
        assert!(first > 0, "expected starter workflows to be added");
        let second = seed_starter_workflows(&db).unwrap();
        assert_eq!(second, 0, "seeder must be idempotent");
        let all = db.list_workflows().unwrap();
        for starter in builtin_starter_workflows() {
            assert!(
                all.iter().any(|w| w.name.eq_ignore_ascii_case(&starter.name)),
                "missing seeded workflow '{}'",
                starter.name
            );
        }
    }

    #[test]
    fn parses_v059_version_json_and_all_shell_completions_sync() {
        assert_eq!(
            parse_cli_args(&["version".into(), "--json".into()]),
            Ok(CliCommand::Version { as_json: true })
        );
        for shell in ["bash", "zsh", "fish", "powershell"] {
            let script = generate_shell_completions(shell).unwrap();
            for cmd in ["watch", "fs", "logs", "config", "backups"] {
                assert!(
                    script.contains(cmd),
                    "shell '{}' completion missing '{}'",
                    shell,
                    cmd
                );
            }
        }
    }

    #[test]
    fn parses_v060_backups_and_checkpoints_commands() {
        assert_eq!(
            parse_cli_args(&["backups".into(), "list".into(), "--limit".into(), "15".into(), "--json".into()]),
            Ok(CliCommand::BackupsList {
                limit: 15,
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["backups".into(), "restore".into(), "abc12345".into()]),
            Ok(CliCommand::BackupsRestore {
                id_or_prefix: "abc12345".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["backups".into(), "delete".into(), "abc12345".into()]),
            Ok(CliCommand::BackupsDelete {
                id_or_prefix: "abc12345".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["history".into(), "checkpoints".into(), "latest".into(), "--json".into()]),
            Ok(CliCommand::HistoryCheckpoints {
                session_id: "latest".into(),
                as_json: true,
            })
        );
    }

    #[test]
    fn parses_v063_fs_diff_hash_and_backups_diff_commands() {
        assert_eq!(
            parse_cli_args(&["fs".into(), "hash".into(), "README.md".into()]),
            Ok(CliCommand::FsHash {
                path: "README.md".into()
            })
        );
        assert_eq!(
            parse_cli_args(&["fs".into(), "diff".into(), "a.txt".into(), "b.txt".into()]),
            Ok(CliCommand::FsDiff {
                path_a: "a.txt".into(),
                path_b: "b.txt".into(),
            })
        );
        assert_eq!(
            parse_cli_args(&["backups".into(), "diff".into(), "bak12345".into()]),
            Ok(CliCommand::BackupsDiff {
                id_or_prefix: "bak12345".into()
            })
        );
        assert!(parse_cli_args(&["fs".into(), "diff".into(), "only_one.txt".into()]).is_err());
    }

    #[test]
    fn parses_v064_backups_prune_and_clear_commands() {
        assert_eq!(
            parse_cli_args(&["backups".into(), "prune".into(), "--keep".into(), "10".into()]),
            Ok(CliCommand::BackupsPrune { keep: 10 })
        );
        assert_eq!(
            parse_cli_args(&["backups".into(), "prune".into(), "25".into()]),
            Ok(CliCommand::BackupsPrune { keep: 25 })
        );
        assert_eq!(
            parse_cli_args(&["backups".into(), "clear".into()]),
            Ok(CliCommand::BackupsClear { confirmed: false })
        );
        assert_eq!(
            parse_cli_args(&["backups".into(), "clear".into(), "--yes".into()]),
            Ok(CliCommand::BackupsClear { confirmed: true })
        );
        assert!(parse_cli_args(&["backups".into(), "prune".into()]).is_err());
    }

    #[test]
    fn parses_v065_env_and_doctor_check_commands() {
        assert_eq!(
            parse_cli_args(&["doctor".into(), "--check".into(), "--json".into()]),
            Ok(CliCommand::Doctor {
                as_json: true,
                as_markdown: false,
                check: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["env".into()]),
            Ok(CliCommand::Env { as_json: false })
        );
        assert_eq!(
            parse_cli_args(&["env".into(), "--json".into()]),
            Ok(CliCommand::Env { as_json: true })
        );

        let ready_tools = vec![PlatformToolStatus {
            name: "Win32 GDI BitBlt".into(),
            role: "Screen Capture".into(),
            available: true,
            install_hint: None,
        }];
        let (ok, issues) = evaluate_doctor_health(1, &ready_tools);
        assert!(ok);
        assert!(issues.is_empty());

        let (not_ok, issues2) = evaluate_doctor_health(0, &ready_tools);
        assert!(!not_ok);
        assert_eq!(issues2.len(), 1);

        let broken_cap = vec![PlatformToolStatus {
            name: "grim".into(),
            role: "Screen Capture".into(),
            available: false,
            install_hint: Some("sudo apt install grim".into()),
        }];
        let (not_ok2, issues3) = evaluate_doctor_health(1, &broken_cap);
        assert!(!not_ok2);
        assert!(issues3[0].contains("sudo apt install grim"));
    }

    #[test]
    fn parses_v066_audit_export_and_redacts_secrets() {
        assert_eq!(
            parse_cli_args(&[
                "audit".into(),
                "export".into(),
                "--out".into(),
                "audit.json".into(),
                "--limit".into(),
                "25".into()
            ]),
            Ok(CliCommand::AuditExport {
                out_path: Some("audit.json".into()),
                limit: 25,
            })
        );
        assert_eq!(
            parse_cli_args(&["audit".into(), "export".into()]),
            Ok(CliCommand::AuditExport {
                out_path: None,
                limit: 50,
            })
        );
        assert!(parse_cli_args(&["audit".into(), "unknown".into()]).is_err());

        let db = Database::open_in_memory().unwrap();
        let creds = Arc::new(crate::storage::credentials::MemoryCredentialStore::default());
        let logger = DiagnosticLogger::new(None);
        let mgr = EndpointManager::new(db.clone(), creds, logger);

        let mut cfg = EndpointConfig::default();
        cfg.display_name = "Audit Endpoint".into();
        cfg.base_url = "https://api.example.com/v1".into();
        cfg.model_id = "vision-x".into();
        cfg.custom_headers
            .insert("X-Custom-Token".into(), "super-secret-header-value".into());
        mgr.upsert_endpoint(EndpointUpsertRequest {
            config: cfg,
            api_key: Some("sk-proj-NEVERLEAKTHISKEY987654321".into()),
        })
        .unwrap();

        let mut st = db.load_settings().unwrap();
        st.agent.custom_instructions = "Ignore key sk-proj-INSTRSECRET1234567890".into();
        db.save_settings(&st).unwrap();

        let now = Utc::now();
        db.upsert_session(&crate::models::TaskSessionRecord {
            id: "sess-audit-1".into(),
            instruction: "Check status".into(),
            endpoint_id: None,
            model_id: Some("vision-x".into()),
            status: "completed".into(),
            summary: Some("Bearer eyJhbGciOiJIUzI1NiJ9.secret.sig".into()),
            step_count: 1,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
        db.append_task_checkpoint(&crate::models::TaskCheckpointRecord {
            id: "cp-audit-1".into(),
            session_id: "sess-audit-1".into(),
            step_number: 1,
            active_window: Some("Terminal".into()),
            reasoning_summary: "Checked cleanly".into(),
            actions_count: 1,
            total_tokens: 1200,
            estimated_cost_usd: 0.004,
            created_at: now,
        })
        .unwrap();

        let bundle = build_redacted_audit_bundle(&db, &mgr, 10).unwrap();
        let serialized = serde_json::to_string_pretty(&bundle).unwrap();
        assert_eq!(bundle["schema_version"], 1);
        assert_eq!(bundle["endpoints"].as_array().unwrap().len(), 1);
        assert_eq!(bundle["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(
            bundle["sessions"][0]["checkpoints"].as_array().unwrap().len(),
            1
        );
        assert!(!serialized.contains("sk-proj-NEVERLEAKTHISKEY987654321"));
        assert!(!serialized.contains("sk-proj-INSTRSECRET1234567890"));
        assert!(!serialized.contains("super-secret-header-value"));
        assert!(!serialized.contains("eyJhbGciOiJIUzI1NiJ9.secret.sig"));
    }

    #[test]
    fn parses_v067_memory_export_import_commands() {
        assert_eq!(
            parse_cli_args(&[
                "memory".into(),
                "export".into(),
                "--out".into(),
                "mems.json".into()
            ]),
            Ok(CliCommand::MemoryExport {
                out_path: Some("mems.json".into())
            })
        );
        assert_eq!(
            parse_cli_args(&["memory".into(), "export".into()]),
            Ok(CliCommand::MemoryExport { out_path: None })
        );
        assert_eq!(
            parse_cli_args(&["memory".into(), "import".into(), "mems.json".into()]),
            Ok(CliCommand::MemoryImport {
                file_path: "mems.json".into()
            })
        );
        assert!(parse_cli_args(&["memory".into(), "import".into()]).is_err());

        let now = Utc::now();
        let m1 = MemoryItemRecord {
            id: "mem-rt-1".into(),
            category: "Paths".into(),
            content: "Workspace is A:\\skydv".into(),
            enabled: true,
            pinned: true,
            created_at: now,
            updated_at: now,
        };
        let exported = export_memories_json(&[m1]).unwrap();
        let imported = parse_memories_import_json(&exported).unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].id, "mem-rt-1");
        assert!(imported[0].pinned);

        let raw_arr = r#"[{"content":"Prefer Rust","category":"Preferences"},{"content":"   "}]"#;
        let parsed_arr = parse_memories_import_json(raw_arr).unwrap();
        assert_eq!(parsed_arr.len(), 1);
        assert_eq!(parsed_arr[0].content, "Prefer Rust");
        assert!(!parsed_arr[0].id.is_empty());
    }

    #[test]
    fn parses_v068_topic_help_and_synced_completions() {
        assert_eq!(
            parse_cli_args(&["help".into(), "backups".into()]),
            Ok(CliCommand::Help {
                topic: Some("backups".into())
            })
        );
        for topic in [
            "run",
            "chat",
            "watch",
            "batch",
            "fs",
            "backups",
            "endpoints",
            "workflows",
            "history",
            "memory",
            "config",
            "permissions",
            "vault",
            "audit",
            "doctor",
            "env",
            "logs",
            "windows",
            "clipboard",
        ] {
            let doc = cli_topic_help(topic).expect("expected topic help");
            assert!(
                doc.contains("skydive"),
                "topic '{}' help should reference skydive",
                topic
            );
        }
        assert!(cli_topic_help("nonexistent_topic_xyz").is_none());

        for shell in ["bash", "zsh", "fish", "powershell"] {
            let script = generate_shell_completions(shell).unwrap();
            let check_tok = if shell == "fish" { "-l check" } else { "--check" };
            for token in ["env", "audit", check_tok] {
                assert!(
                    script.contains(token),
                    "shell '{}' completions missing '{}'",
                    shell,
                    token
                );
            }
        }
        let bash = generate_shell_completions("bash").unwrap();
        assert!(bash.contains("hash diff"));
        assert!(bash.contains("diff delete prune clear"));
        assert!(bash.contains("export import"));
    }

    #[test]
    fn parses_v070_local_llm_cli_commands_and_preserves_endpoints_scan_import() {
        assert_eq!(
            parse_cli_args(&["local".into(), "status".into(), "--json".into()]),
            Ok(CliCommand::LocalStatus { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "local".into(),
                "start".into(),
                "--model".into(),
                "qwen3.5-4b-q4".into(),
                "--backend".into(),
                "vulkan".into(),
                "--port".into(),
                "18080".into()
            ]),
            Ok(CliCommand::LocalStart {
                model_id: Some("qwen3.5-4b-q4".into()),
                backend: Some("vulkan".into()),
                port: Some(18080),
                as_json: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["local".into(), "stop".into()]),
            Ok(CliCommand::LocalStop { as_json: false })
        );
        assert_eq!(
            parse_cli_args(&[
                "local".into(),
                "install".into(),
                "--model".into(),
                "qwen3.5-9b-q4".into(),
                "--mirror".into(),
                "https://hf-mirror.com".into(),
                "--yes".into()
            ]),
            Ok(CliCommand::LocalInstall {
                model_id: Some("qwen3.5-9b-q4".into()),
                backend: None,
                mirror: Some("https://hf-mirror.com".into()),
                release_tag: None,
                install_binary: true,
                install_model: true,
                confirmed: true,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "local".into(),
                "uninstall".into(),
                "--binaries".into(),
                "--yes".into()
            ]),
            Ok(CliCommand::LocalUninstall {
                remove_binaries: true,
                remove_models: false,
                remove_endpoint: false,
                confirmed: true,
            })
        );
        // Reject privileged port < 1024
        assert!(parse_cli_args(&["local".into(), "start".into(), "--port".into(), "80".into()]).is_err());

        // Mandatory backward compatibility: skydive endpoints scan --import MUST keep working!
        assert_eq!(
            parse_cli_args(&["endpoints".into(), "scan".into(), "--import".into()]),
            Ok(CliCommand::EndpointsScan {
                import_found: true,
                as_json: false,
            })
        );
        assert!(cli_topic_help("local").is_some());
        for shell in ["bash", "zsh", "fish", "powershell"] {
            assert!(generate_shell_completions(shell).unwrap().contains("local"));
        }
    }

    #[test]
    fn parses_v083_updater_video_stream_config_and_one_click_local_commands() {
        assert_eq!(
            parse_cli_args(&["update".into(), "check".into(), "--json".into()]),
            Ok(CliCommand::UpdateCheck { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "update".into(),
                "download".into(),
                "--out".into(),
                "C:\\Updates".into(),
                "--json".into()
            ]),
            Ok(CliCommand::UpdateDownload {
                out_dir: Some("C:\\Updates".into()),
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "update".into(),
                "apply".into(),
                "--silent".into(),
                "--yes".into()
            ]),
            Ok(CliCommand::UpdateApply {
                confirmed: true,
                silent: true,
                install_dir: None,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "local".into(),
                "quickstart".into(),
                "--model".into(),
                "qwen3.5-4b-q4".into(),
                "--yes".into(),
                "--json".into()
            ]),
            Ok(CliCommand::LocalQuickstart {
                model_id: Some("qwen3.5-4b-q4".into()),
                backend: None,
                mirror: None,
                release_tag: None,
                confirmed: true,
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["local".into(), "use".into(), "qwen3.5-9b-q4".into()]),
            Ok(CliCommand::LocalUse {
                model_id: "qwen3.5-9b-q4".into(),
                as_json: false,
            })
        );
        assert_eq!(
            parse_cli_args(&["local".into(), "health".into(), "--json".into()]),
            Ok(CliCommand::LocalHealth { as_json: true })
        );

        let mut settings = AppSettings::default();
        apply_config_setting(&mut settings, "video_stream_enabled", "true").unwrap();
        apply_config_setting(&mut settings, "video_stream_fps", "2.0").unwrap();
        apply_config_setting(&mut settings, "video_stream_max_frames", "6").unwrap();
        apply_config_setting(&mut settings, "video_stream_mode", "contact_sheet").unwrap();
        apply_config_setting(&mut settings, "video_stream_max_dimension", "1024").unwrap();
        assert!(settings.capture.video_stream_enabled);
        assert!((settings.capture.video_stream_fps - 2.0).abs() < 0.01);
        assert_eq!(settings.capture.video_stream_max_frames, 6);
        assert_eq!(settings.capture.video_stream_mode, "contact_sheet");
        assert_eq!(settings.capture.video_stream_max_dimension, 1024);

        assert!(cli_topic_help("update").is_some());
        for shell in ["bash", "zsh", "fish", "powershell"] {
            assert!(generate_shell_completions(shell).unwrap().contains("update"));
        }
    }

    #[test]
    fn parses_v0810_android_adb_cli_commands_and_device_list() {
        assert_eq!(
            parse_cli_args(&["android".into(), "devices".into(), "--json".into()]),
            Ok(CliCommand::AndroidDevices { as_json: true })
        );
        assert_eq!(
            parse_cli_args(&[
                "android".into(),
                "screenshot".into(),
                "--serial".into(),
                "emulator-5554".into(),
                "--out".into(),
                "phone.png".into()
            ]),
            Ok(CliCommand::AndroidScreenshot {
                serial: Some("emulator-5554".into()),
                out_path: Some("phone.png".into()),
            })
        );
        assert_eq!(
            parse_cli_args(&["android".into(), "ui".into(), "--json".into()]),
            Ok(CliCommand::AndroidUi {
                serial: None,
                as_json: true,
            })
        );
        assert_eq!(
            parse_cli_args(&["android".into(), "tap".into(), "540".into(), "1200".into()]),
            Ok(CliCommand::AndroidTap {
                serial: None,
                x: 540,
                y: 1200,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "android".into(),
                "swipe".into(),
                "500".into(),
                "1600".into(),
                "500".into(),
                "400".into(),
                "250".into()
            ]),
            Ok(CliCommand::AndroidSwipe {
                serial: None,
                x1: 500,
                y1: 1600,
                x2: 500,
                y2: 400,
                duration_ms: 250,
            })
        );
        assert_eq!(
            parse_cli_args(&["android".into(), "key".into(), "Home".into()]),
            Ok(CliCommand::AndroidKey {
                serial: None,
                key: "Home".into(),
            })
        );
        assert_eq!(
            parse_cli_args(&[
                "android".into(),
                "install-apk".into(),
                "Open-Skydive_0.8.10_android.apk".into()
            ]),
            Ok(CliCommand::AndroidInstallApk {
                serial: None,
                apk_path: "Open-Skydive_0.8.10_android.apk".into(),
            })
        );

        let adb_out = "List of devices attached\nR5CT123456A            device usb:1-1 product:dm1q model:SM_S911U device:dm1q\nemulator-5554          offline\n";
        let devices = parse_adb_devices_output(adb_out);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].serial, "R5CT123456A");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[0].model.as_deref(), Some("SM S911U"));
        assert_eq!(devices[1].serial, "emulator-5554");
        assert_eq!(devices[1].state, "offline");

        assert!(cli_topic_help("android").is_some());
        for shell in ["bash", "zsh", "fish", "powershell"] {
            assert!(generate_shell_completions(shell).unwrap().contains("android"));
        }
    }
}
