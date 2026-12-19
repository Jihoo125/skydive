# Troubleshooting Guide

## AI Endpoint Connection Issues

### HTTP 401 Unauthorized / Invalid API Key
- Verify the API key in **Settings → AI Endpoints** and click **Save Endpoint**.
- Check **Auth Header** and **Auth Prefix**. Standard OpenAI endpoints use `Authorization` and `Bearer ` (including the trailing space). Azure-style endpoints often require `api-key` with an empty prefix.

### HTTP 404 Not Found or 400 Bad Request on Responses API
- Not every OpenAI-compatible provider implements the `/responses` protocol.
- Switch **API Protocol** to **OpenAI Chat Completions API** and set **API Path** to `/chat/completions`, then click **Save Endpoint** and **Test Connection**.

### Model Rejects `temperature` or `response_format`
- Reasoning models (e.g., o-series) may reject `temperature`. Uncheck the **Temperature** checkbox in the endpoint editor so the field is omitted from requests.
- Some local or OpenAI-compatible servers reject `response_format: {"type": "json_object"}`. Uncheck **Structured JSON Mode** in Model Capabilities — Open Skydive's parser still extracts structured JSON plans reliably.

### Vision Test Fails on Local or Text-Only Model
- Uncheck **Vision / Image Input** in the endpoint's Model Capabilities. Open Skydive will stop sending screenshot image payloads and rely on Windows UI Automation + native Windows OCR text instead.

## Windows Desktop Perception & Interaction

### Cannot Click or Type Into an Elevated (Administrator) Window
- Windows User Interface Privilege Isolation (UIPI) blocks non-elevated processes from sending `SendInput` events to Administrator windows (such as Task Manager or elevated PowerShell).
- This is a standard Windows security boundary. Interact with elevated windows manually or only run elevated when explicitly intended.

### Windows OCR Shows "No OCR language pack detected"
- Open Skydive uses native Windows 10/11 `Windows.Media.Ocr`.
- Install a language pack with Optical Character Recognition in **Windows Settings → Time & Language → Language & Region**, or disable OCR in **Settings → Permissions & Safety** to rely on Vision + UI Automation.

### Global Stop Shortcut Did Not Register
- Windows permanently reserves certain shortcuts (such as `Ctrl+Shift+Esc` for Task Manager and `Win+L` for Lock Screen).
- Choose an unreserved shortcut in **Settings → Shortcuts** (default: `Ctrl+Shift+X`). You can also always press `Esc` while Open Skydive is focused or click the red **Stop** button.

## Voice Interaction

### Browser Speech Recognition Unavailable
- Some Windows WebView2 configurations restrict browser-hosted Web Speech recognition.
- Switch **STT Provider** in **Settings → Voice** to **Custom OpenAI-Compatible Endpoint** and point it to a local Whisper server (such as `whisper.cpp` or `faster-whisper-server`) or cloud transcription API.

## Build Troubleshooting

### `error: linker 'link.exe' not found` or `LNK1104: cannot open 'ucrt.lib'`
- Run Cargo and Tauri commands through `.\scripts\with-msvc.ps1`, which loads MSVC `vcvars64.bat` and appends the Windows SDK UCRT library paths automatically.
- Ensure the *Desktop development with C++* workload and a Windows 10/11 SDK are installed in Visual Studio Installer.
