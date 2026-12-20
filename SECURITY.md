# Security Policy

Open Skydive interacts directly with your Windows desktop and user-configured AI endpoints. Security and user sovereignty are first-order design goals.

## Reporting a Vulnerability

If you discover a security vulnerability (such as secret leakage, permission bypass, prompt-injection escalation, or unsafe command execution):

1. **Do not** open a public issue with exploit details.
2. Report privately via GitHub Security Advisories on the project repository or email **jihoo.lee@jihoo125.it.kr**.
3. Include steps to reproduce, affected version, and potential impact.

We aim to acknowledge security reports within 72 hours and release a fix promptly.

## Security Architecture & Protections

### 1. Credential Protection
- API keys for AI endpoints and voice endpoints are stored in **Windows Credential Manager** (`CredWriteW`/`CredReadW`/`CredDeleteW`), with Windows DPAPI helpers (`CryptProtectData`/`CryptUnprotectData`) available for user-scoped local encryption.
- Credentials are **never** persisted in SQLite tables or JSON config files.
- All diagnostic logs and provider error messages pass through `logging::redact_secrets`, which strips Bearer tokens, `sk-*` keys, and authorization header values.
- Endpoint configuration exports explicitly omit API keys and strip sensitive custom headers (`Authorization`, `*api-key*`, `*secret*`, `*token*`).

### 2. Separation of Observation and Execution Permissions
- **Observation permissions** (screen capture, UI Automation, OCR, password redaction, sensitive window blocklist) are configured independently from **Execution permissions** (mouse, keyboard, window focus, app launch, shell commands).
- UI Automation automatically redacts fields marked `IsPassword = true` when password redaction is enabled.
- Detected sensitive UI fields (password boxes, API keys, tokens, card numbers via UIA & OCR) are pixel-blurred directly inside captured screenshots before preview or model upload, and masked with frosted privacy shields in the HUD overlay.
- Clarification prompts requesting passwords, `sudo`, PINs, tokens, or secrets automatically mask and blur the reply input and scrub the entered secret from Activity logs, HUD labels, and SQLite task history.
- A one-click **Privacy Blur Mode** in the app header blurs previews, OCR text, stream output, and activity details during demos or screen sharing.
- Windows matching configured sensitive patterns (e.g. `1Password`, `Bitwarden`, `KeePass`, `LastPass`) have screen capture and UIA withheld unless explicitly approved.

### 3. Consequential Action Confirmation & Shell Isolation
- Shell and script interpreters (`cmd.exe`, `powershell.exe`, `pwsh.exe`, `wsl.exe`, `regedit.exe`, etc.) are **blocked by default** and always require explicit per-action user confirmation even if enabled.
- High-risk desktop actions (clicking Send/Submit/Delete/Purchase/Uninstall, pressing Delete/Shift+Delete/Win+R/Alt+F4/Ctrl+Enter, or submitting text inside terminals/messaging/email/banking windows) pause execution via the `ApprovalGate` until the user clicks **Approve**.
- Applications are spawned directly via `Command::new(executable).args(args)` without shell command string interpolation.

### 4. Prompt Injection Defense
- All desktop observations (window titles, UIA text, OCR text) are wrapped inside `<untrusted_screen_observation>...</untrusted_screen_observation>` boundaries with explicit system instructions forbidding screen content from overriding user intent.
- `safety::detect_prompt_injection` scans screen text for common instruction-override phrases, surfaces a warning event in the Activity panel, and alerts the model.

### 5. Immediate User Interruptibility
- The configurable Global Stop shortcut (default `Ctrl+Shift+X`), in-app `Esc`, and the Stop button trigger a `CancellationToken` that aborts active HTTP requests, SSE streams, smooth mouse movement, approval waits, and voice processing immediately.
