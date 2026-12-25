use crate::ai::client::{merge_custom_params, post_json_with_retry};
use crate::ai::{AiProviderAdapter, AiRequest, AiResponse, AiRole, AiToolCall, AiUsage, DeltaCallback};
use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use crate::models::{ApiProtocol, EndpointConfig};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// Native Anthropic Messages API (`/v1/messages`) adapter supporting multimodal vision,
/// custom headers, and SSE `content_block_delta` streaming.
pub struct AnthropicMessagesAdapter {
    client: reqwest::Client,
}

impl AnthropicMessagesAdapter {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    pub fn build_payload(&self, endpoint: &EndpointConfig, request: &AiRequest) -> Value {
        let mut system_parts = Vec::new();
        let mut messages = Vec::new();

        for msg in &request.messages {
            match msg.role {
                AiRole::System => {
                    if !msg.text.trim().is_empty() {
                        system_parts.push(msg.text.clone());
                    }
                }
                AiRole::User => {
                    let mut content = Vec::new();
                    if endpoint.capabilities.supports_vision {
                        for img in &msg.images {
                            content.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": img.mime_type,
                                    "data": img.base64_data
                                }
                            }));
                        }
                    }
                    if !msg.text.is_empty() {
                        content.push(json!({
                            "type": "text",
                            "text": msg.text
                        }));
                    }
                    messages.push(json!({
                        "role": "user",
                        "content": content
                    }));
                }
                AiRole::Assistant => {
                    messages.push(json!({
                        "role": "assistant",
                        "content": [{
                            "type": "text",
                            "text": msg.text
                        }]
                    }));
                }
            }
        }

        let max_tokens = request
            .max_output_tokens
            .or(endpoint.capabilities.max_output_tokens)
            .unwrap_or(2048);

        let mut payload = json!({
            "model": endpoint.model_id,
            "max_tokens": max_tokens,
            "messages": messages,
        });

        if !system_parts.is_empty() {
            payload["system"] = json!(system_parts.join("\n\n"));
        }

        if let Some(temp) = endpoint.temperature {
            payload["temperature"] = json!(temp);
        }

        if request.stream && endpoint.capabilities.supports_streaming {
            payload["stream"] = json!(true);
        }

        merge_custom_params(&mut payload, &endpoint.custom_params);
        payload
    }

    pub fn parse_json_response(&self, value: &Value) -> AppResult<AiResponse> {
        if value.get("type").and_then(|t| t.as_str()) == Some("error")
            || value.get("error").is_some()
        {
            let msg = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("Anthropic endpoint returned an error");
            return Err(AppError::AiProvider {
                status: None,
                message: redact_secrets(msg),
            });
        }

        let content = value
            .get("content")
            .and_then(|c| c.as_array())
            .ok_or_else(|| AppError::AiProvider {
                status: None,
                message: "Invalid Anthropic Messages response: missing 'content' array".into(),
            })?;

        let mut texts = Vec::new();
        let mut tool_calls = Vec::new();

        for block in content {
            match block.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "text" => {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        texts.push(t.to_string());
                    }
                }
                "tool_use" => {
                    tool_calls.push(AiToolCall {
                        id: block
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        name: block
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        arguments: block
                            .get("input")
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "{}".into()),
                    });
                }
                _ => {}
            }
        }

        let usage = value.get("usage").map(|u| {
            let inp = u.get("input_tokens").and_then(|v| v.as_u64());
            let out = u.get("output_tokens").and_then(|v| v.as_u64());
            AiUsage {
                prompt_tokens: inp,
                completion_tokens: out,
                total_tokens: inp.zip(out).map(|(a, b)| a + b),
            }
        });

        Ok(AiResponse {
            text: texts.join("\n"),
            model: value
                .get("model")
                .and_then(|m| m.as_str())
                .map(String::from),
            finish_reason: value
                .get("stop_reason")
                .and_then(|s| s.as_str())
                .map(String::from),
            usage,
            tool_calls,
        })
    }

    async fn read_sse_response(
        &self,
        response: reqwest::Response,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse> {
        let mut stream = response.bytes_stream();
        let mut buffer = String::new();
        let mut accumulated = String::new();
        let mut model: Option<String> = None;
        let mut finish_reason: Option<String> = None;
        let mut input_tokens: Option<u64> = None;
        let mut output_tokens: Option<u64> = None;

        while let Some(chunk_res) = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            next = stream.next() => next,
        } {
            let chunk = chunk_res.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Anthropic stream error: {}", e)),
            })?;
            buffer.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(pos) = buffer.find('\n') {
                let line = buffer[..pos].trim().to_string();
                buffer.drain(..=pos);
                if line.is_empty() || line.starts_with("event:") || line.starts_with(':') {
                    continue;
                }
                if let Some(data) = line.strip_prefix("data:") {
                    let payload = data.trim();
                    if let Ok(v) = serde_json::from_str::<Value>(payload) {
                        match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                            "message_start" => {
                                if let Some(m) = v.get("message") {
                                    model = m
                                        .get("model")
                                        .and_then(|x| x.as_str())
                                        .map(String::from);
                                    input_tokens = m
                                        .get("usage")
                                        .and_then(|u| u.get("input_tokens"))
                                        .and_then(|n| n.as_u64());
                                }
                            }
                            "content_block_delta" => {
                                if let Some(txt) = v
                                    .get("delta")
                                    .and_then(|d| d.get("text"))
                                    .and_then(|t| t.as_str())
                                {
                                    accumulated.push_str(txt);
                                    if let Some(cb) = &on_delta {
                                        cb(txt.to_string());
                                    }
                                }
                            }
                            "message_delta" => {
                                if let Some(sr) = v
                                    .get("delta")
                                    .and_then(|d| d.get("stop_reason"))
                                    .and_then(|s| s.as_str())
                                {
                                    finish_reason = Some(sr.to_string());
                                }
                                if let Some(ot) = v
                                    .get("usage")
                                    .and_then(|u| u.get("output_tokens"))
                                    .and_then(|n| n.as_u64())
                                {
                                    output_tokens = Some(ot);
                                }
                            }
                            "error" => {
                                let msg = v
                                    .get("error")
                                    .and_then(|e| e.get("message"))
                                    .and_then(|m| m.as_str())
                                    .unwrap_or("Anthropic SSE error");
                                return Err(AppError::AiProvider {
                                    status: None,
                                    message: redact_secrets(msg),
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        let usage = if input_tokens.is_some() || output_tokens.is_some() {
            Some(AiUsage {
                prompt_tokens: input_tokens,
                completion_tokens: output_tokens,
                total_tokens: Some(input_tokens.unwrap_or(0) + output_tokens.unwrap_or(0)),
            })
        } else {
            None
        };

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
impl AiProviderAdapter for AnthropicMessagesAdapter {
    fn protocol(&self) -> ApiProtocol {
        ApiProtocol::AnthropicMessages
    }

    async fn complete(
        &self,
        endpoint: &EndpointConfig,
        api_key: Option<&str>,
        request: &AiRequest,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse> {
        // Ensure standard Anthropic headers default cleanly if user didn't override them
        let mut effective = endpoint.clone();
        if effective.auth_header_name.eq_ignore_ascii_case("Authorization")
            && effective.auth_prefix == "Bearer "
        {
            effective.auth_header_name = "x-api-key".into();
            effective.auth_prefix = String::new();
        }
        if !effective
            .custom_headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("anthropic-version"))
        {
            effective
                .custom_headers
                .insert("anthropic-version".into(), "2023-06-01".into());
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

        if request.stream
            && effective.capabilities.supports_streaming
            && content_type.contains("text/event-stream")
        {
            return self.read_sse_response(response, on_delta, cancel).await;
        }

        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            txt = response.text() => txt.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Failed reading Anthropic body: {}", e)),
            })?,
        };

        let json_val: Value = serde_json::from_str(&body_text).map_err(|e| AppError::AiProvider {
            status: None,
            message: redact_secrets(&format!(
                "Anthropic endpoint returned non-JSON ({}): {}",
                e,
                body_text.chars().take(240).collect::<String>()
            )),
        })?;

        let parsed = self.parse_json_response(&json_val)?;
        if let Some(cb) = on_delta {
            if !parsed.text.is_empty() {
                cb(parsed.text.clone());
            }
        }
        Ok(parsed)
    }
}
