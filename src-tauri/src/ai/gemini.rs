use crate::ai::client::{merge_custom_params, post_json_with_retry};
use crate::ai::{AiProviderAdapter, AiRequest, AiResponse, AiRole, AiUsage, DeltaCallback};
use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use crate::models::{ApiProtocol, EndpointConfig};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// Native Google Gemini API (`generateContent` / `streamGenerateContent`) adapter
/// supporting `systemInstruction`, `inlineData` vision images, JSON MIME output, and SSE streaming.
pub struct GeminiAdapter {
    client: reqwest::Client,
}

impl GeminiAdapter {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    pub fn resolve_api_path(endpoint: &EndpointConfig, stream: bool) -> String {
        let raw = endpoint.api_path.trim();
        let method = if stream {
            "streamGenerateContent?alt=sse"
        } else {
            "generateContent"
        };
        if raw.is_empty() || raw == "/chat/completions" || raw == "/responses" {
            return format!("/models/{}:{}", endpoint.model_id.trim(), method);
        }
        let replaced = raw.replace("{model}", endpoint.model_id.trim());
        if stream && replaced.ends_with(":generateContent") {
            replaced.replace(":generateContent", ":streamGenerateContent?alt=sse")
        } else {
            replaced
        }
    }

    pub fn build_payload(&self, endpoint: &EndpointConfig, request: &AiRequest) -> Value {
        let mut system_parts = Vec::new();
        let mut contents = Vec::new();

        for msg in &request.messages {
            match msg.role {
                AiRole::System => {
                    if !msg.text.trim().is_empty() {
                        system_parts.push(msg.text.clone());
                    }
                }
                AiRole::User => {
                    let mut parts = Vec::new();
                    if !msg.text.is_empty() {
                        parts.push(json!({ "text": msg.text }));
                    }
                    if endpoint.capabilities.supports_vision {
                        for img in &msg.images {
                            parts.push(json!({
                                "inlineData": {
                                    "mimeType": img.mime_type,
                                    "data": img.base64_data
                                }
                            }));
                        }
                    }
                    contents.push(json!({
                        "role": "user",
                        "parts": parts
                    }));
                }
                AiRole::Assistant => {
                    contents.push(json!({
                        "role": "model",
                        "parts": [{ "text": msg.text }]
                    }));
                }
            }
        }

        let mut gen_config = serde_json::Map::new();
        if let Some(temp) = endpoint.temperature {
            gen_config.insert("temperature".into(), json!(temp));
        }
        if let Some(max_tok) = request
            .max_output_tokens
            .or(endpoint.capabilities.max_output_tokens)
        {
            gen_config.insert("maxOutputTokens".into(), json!(max_tok));
        }
        if request.require_json && endpoint.capabilities.supports_structured_json {
            gen_config.insert("responseMimeType".into(), json!("application/json"));
        }

        let mut payload = json!({
            "contents": contents,
        });

        if !system_parts.is_empty() {
            payload["systemInstruction"] = json!({
                "parts": [{ "text": system_parts.join("\n\n") }]
            });
        }

        if !gen_config.is_empty() {
            payload["generationConfig"] = Value::Object(gen_config);
        }

        merge_custom_params(&mut payload, &endpoint.custom_params);
        payload
    }

    pub fn parse_json_response(&self, value: &Value, model_hint: &str) -> AppResult<AiResponse> {
        if let Some(err) = value.get("error") {
            let msg = err
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Gemini endpoint returned an error");
            return Err(AppError::AiProvider {
                status: None,
                message: redact_secrets(msg),
            });
        }

        let candidates = value
            .get("candidates")
            .and_then(|c| c.as_array())
            .ok_or_else(|| AppError::AiProvider {
                status: None,
                message: "Invalid Gemini response: missing 'candidates' array".into(),
            })?;

        let first = candidates.first().ok_or_else(|| AppError::AiProvider {
            status: None,
            message: "Invalid Gemini response: empty 'candidates' array".into(),
        })?;

        let mut texts = Vec::new();
        if let Some(parts) = first
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array())
        {
            for p in parts {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    texts.push(t.to_string());
                }
            }
        }

        let usage = value.get("usageMetadata").map(|u| AiUsage {
            prompt_tokens: u.get("promptTokenCount").and_then(|v| v.as_u64()),
            completion_tokens: u.get("candidatesTokenCount").and_then(|v| v.as_u64()),
            total_tokens: u.get("totalTokenCount").and_then(|v| v.as_u64()),
        });

        Ok(AiResponse {
            text: texts.join(""),
            model: value
                .get("modelVersion")
                .and_then(|m| m.as_str())
                .map(String::from)
                .or_else(|| Some(model_hint.to_string())),
            finish_reason: first
                .get("finishReason")
                .and_then(|f| f.as_str())
                .map(String::from),
            usage,
            tool_calls: Vec::new(),
        })
    }

    async fn read_sse_response(
        &self,
        response: reqwest::Response,
        model_hint: &str,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse> {
        let mut stream = response.bytes_stream();
        let mut buffer = String::new();
        let mut accumulated = String::new();
        let mut model: Option<String> = Some(model_hint.to_string());
        let mut finish_reason: Option<String> = None;
        let mut usage: Option<AiUsage> = None;

        while let Some(chunk_res) = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            next = stream.next() => next,
        } {
            let chunk = chunk_res.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Gemini stream error: {}", e)),
            })?;
            buffer.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(pos) = buffer.find('\n') {
                let line = buffer[..pos].trim().to_string();
                buffer.drain(..=pos);
                if line.is_empty() || line.starts_with(':') {
                    continue;
                }
                if let Some(data) = line.strip_prefix("data:") {
                    let payload = data.trim();
                    if let Ok(v) = serde_json::from_str::<Value>(payload) {
                        if let Ok(chunk_resp) = self.parse_json_response(&v, model_hint) {
                            if !chunk_resp.text.is_empty() {
                                accumulated.push_str(&chunk_resp.text);
                                if let Some(cb) = &on_delta {
                                    cb(chunk_resp.text);
                                }
                            }
                            if chunk_resp.model.is_some() {
                                model = chunk_resp.model;
                            }
                            if chunk_resp.finish_reason.is_some() {
                                finish_reason = chunk_resp.finish_reason;
                            }
                            if chunk_resp.usage.is_some() {
                                usage = chunk_resp.usage;
                            }
                        }
                    }
                }
            }
        }

        Ok(AiResponse {
            text: accumulated,
            model,
            finish_reason,
            usage,
            tool_calls: Vec::new(),
        })
    }
}

#[async_trait]
impl AiProviderAdapter for GeminiAdapter {
    fn protocol(&self) -> ApiProtocol {
        ApiProtocol::GeminiGenerateContent
    }

    async fn complete(
        &self,
        endpoint: &EndpointConfig,
        api_key: Option<&str>,
        request: &AiRequest,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse> {
        let wants_stream = request.stream && endpoint.capabilities.supports_streaming;
        let mut effective = endpoint.clone();
        effective.api_path = Self::resolve_api_path(endpoint, wants_stream);

        // Default Gemini API key header to x-goog-api-key if user kept OpenAI default Bearer
        if effective.auth_header_name.eq_ignore_ascii_case("Authorization")
            && effective.auth_prefix == "Bearer "
        {
            effective.auth_header_name = "x-goog-api-key".into();
            effective.auth_prefix = String::new();
        }

        let payload = self.build_payload(&effective, request);
        let response =
            post_json_with_retry(&self.client, &effective, api_key, &payload, cancel).await?;

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if wants_stream && content_type.contains("text/event-stream") {
            return self
                .read_sse_response(response, &effective.model_id, on_delta, cancel)
                .await;
        }

        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            txt = response.text() => txt.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Failed reading Gemini body: {}", e)),
            })?,
        };

        let json_val: Value = serde_json::from_str(&body_text).map_err(|e| AppError::AiProvider {
            status: None,
            message: redact_secrets(&format!(
                "Gemini endpoint returned non-JSON ({}): {}",
                e,
                body_text.chars().take(240).collect::<String>()
            )),
        })?;

        let parsed = self.parse_json_response(&json_val, &effective.model_id)?;
        if let Some(cb) = on_delta {
            if !parsed.text.is_empty() {
                cb(parsed.text.clone());
            }
        }
        Ok(parsed)
    }
}
