# AI Providers & Custom Endpoint Guide

Open Skydive is completely provider-independent. You can connect cloud APIs, enterprise gateways, or local inference servers directly from **Settings → AI Endpoints** without touching source code.

## Supported Wire Protocols

Open Skydive never assumes an endpoint supports both OpenAI protocols. Select the protocol explicitly per endpoint:

1. **OpenAI Chat Completions API** (`chat_completions`)
   - Default path: `/chat/completions`
   - Sends `messages` array (multimodal `image_url` parts when **Vision / Image Input** is enabled; pure text string when disabled).
   - Supports non-streaming JSON and SSE streaming (`choices[].delta.content`, `[DONE]`).
2. **OpenAI Responses API** (`responses`)
   - Default path: `/responses`
   - Sends `instructions` + `input` array (`input_text` and `input_image` parts when Vision is enabled).
   - Supports non-streaming `output_text` / `output[].content[]` and SSE streaming (`response.output_text.delta`, `response.completed`).
3. **Anthropic Messages API** (`anthropic_messages`)
   - Default base URL: `https://api.anthropic.com/v1`, path: `/messages`
   - Uses `x-api-key` + `anthropic-version: 2023-06-01`, native base64 `image` content blocks, and SSE `content_block_delta` streaming.
4. **Google Gemini API** (`gemini_generate_content`)
   - Default base URL: `https://generativelanguage.googleapis.com/v1beta`, path: `/models/{model}:generateContent`
   - Uses `x-goog-api-key`, `systemInstruction`, `inlineData` vision images, `responseMimeType: "application/json"`, and `streamGenerateContent?alt=sse` streaming.

> **Local Model Discovery:** Click **Scan Local Servers** in **Settings → AI Endpoints** to automatically probe Ollama (`:11434`), LM Studio (`:1234`), vLLM (`:8000`), and llama.cpp (`:8080`) on localhost and import discovered models in 1 click.

## Example Configurations

### 1. OpenAI-Compatible Cloud Gateway
- **Provider Name:** `openai-compatible`
- **Base URL:** `https://api.example.com/v1`
- **API Path:** `/chat/completions`
- **Model ID:** `my-vision-model`
- **Protocol:** OpenAI Chat Completions API
- **API Key:** Your provider secret (stored in Windows Credential Manager)
- **Capabilities:** Enable Vision, Streaming, and Structured JSON only if supported by your gateway.

### 2. OpenAI Responses API
- **Provider Name:** `openai`
- **Base URL:** `https://api.openai.com/v1`
- **API Path:** `/responses`
- **Model ID:** *(your chosen OpenAI model ID)*
- **Protocol:** OpenAI Responses API
- **Temperature:** Uncheck **Temperature** if using a reasoning model that does not accept the `temperature` parameter.

### 3. Local Ollama Server
- **Provider Name:** `local-ollama`
- **Base URL:** `http://localhost:11434/v1`
- **API Path:** `/chat/completions`
- **Model ID:** e.g. `qwen2.5vl:7b` (vision) or `llama3.2:latest` (text-only with UIA+OCR)
- **Protocol:** OpenAI Chat Completions API
- **API Key:** Leave blank (optional for local Ollama).

### 4. Local LM Studio / vLLM / llama.cpp Server
- **Provider Name:** `local-server`
- **Base URL:** `http://localhost:1234/v1` (LM Studio) or `http://localhost:8000/v1` (vLLM)
- **API Path:** `/chat/completions`
- **Model ID:** Exact model identifier exposed by your local server
- **Capabilities:** Uncheck **Vision / Image Input** for text-only local models — Open Skydive automatically switches to rich Windows UI Automation + native OCR descriptions!

### 5. Custom Authentication Headers & Parameters
- **Custom Auth Header:** Set **Auth Header** to `api-key` and clear **Auth Prefix** (empty string) for Azure-style or custom gateways.
- **Custom HTTP Headers:** Use **Add Header** for headers like `HTTP-Referer`, `X-Title`, or `X-Organization-Id`.
- **Custom Model Parameters:** Enter any JSON object (e.g. `{"seed": 42, "top_p": 0.9}`) to merge directly into every outgoing request body.

## Testing, Model Discovery & Failover

- **Fetch Models:** Click **Fetch Models** on any saved endpoint to query its `/models` route (supports OpenAI, OpenAI-compatible, Anthropic, and Gemini schemas) and pick a Model ID directly from the dropdown.
- **Test Connection:** Sends a tiny minimal request using the configured protocol, verifies HTTP status & JSON response schema, and reports round-trip latency.
- **Test Vision Support:** Generates a compact 64×64 PNG probe image in memory and sends a multimodal request using your configured protocol to verify whether the endpoint accepts image inputs.
- **Automatic Fallback Endpoint Failover:** Configure a backup endpoint in **Settings → General & Agent** so Open Skydive automatically switches over if your primary provider returns an error or rate-limit mid-task.

## Exporting & Importing Endpoints Safely

- Clicking **Export JSON** saves a versioned JSON file containing your endpoint metadata and capabilities.
- **API keys are never exported.** Any custom HTTP headers whose names match `Authorization`, `*api-key*`, `*secret*`, or `*token*` are also stripped automatically.
- Clicking **Import JSON** validates and imports endpoints safely; re-enter API keys in Windows Credential Manager afterward.

## Optional On-Demand Local Vision LLM (`llama.cpp`)

Starting in **v0.7.0**, Open Skydive offers an optional, strictly opt-in managed `llama.cpp` (`llama-server`) integration accessible from Quick Start (**Use Local Model (auto-install llama.cpp)**), **Settings → AI Endpoints → Local Model**, or CLI (`skydive local`):

- **Lightweight Default Install:** No `llama.cpp` binaries, GGUF weights, or `--mmproj` projectors are bundled with Open Skydive installers. Nothing downloads until you explicitly confirm.
- **Hardware-Aware Recommendations:** Automatically inspects OS/arch (`Windows x64` / `Linux x64`), system RAM, and discrete GPU VRAM (never treating integrated/shared memory as dedicated VRAM), prioritizes `CUDA → Vulkan → CPU` with manual override, and warns whenever a model tier (`Qwen3.5-4B`, `Qwen3.5-9B Q4`, `Qwen3.5-27B Q4`, `Qwen4-35B-A3B`) may exceed available memory after KV cache, projector, and OS headroom.
- **Verified Storage & Localhost-Only Binding:** Stores binaries under `<app_data_dir>/local_llm/bin/` and paired GGUF + `--mmproj` vision projectors under `<app_data_dir>/local_llm/models/` (with configurable Hugging Face mirror base URL, resumable HTTP Range downloads, SHA-256 verification, and cancellation cleanup). Launches `llama-server` strictly bound to `127.0.0.1:<port>` and registers `http://127.0.0.1:<port>/v1` through Open Skydive's standard OpenAI-compatible Chat Completions adapter.
- **CLI Commands:**
  ```bash
  skydive local status [--json]
  skydive local install [--model qwen3.5-4b-q4] [--mirror https://huggingface.co] --yes
  skydive local start [--model qwen3.5-4b-q4] [--port 18080]
  skydive local stop
  skydive local uninstall [--binaries] [--models] [--endpoint] [--all] --yes
  ```
  Existing `skydive endpoints scan --import` discovery remains completely unaffected.
