use crate::ai::client::{merge_custom_params, post_json_with_retry};
use crate::ai::{AiProviderAdapter, AiRequest, AiResponse, AiRole, AiToolCall, AiUsage, DeltaCallback};
use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use crate::models::{ApiProtocol, EndpointConfig};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// OpenAI Chat Completions & OpenAI-compatible `/chat/completions` adapter.
pub struct ChatCompletionsAdapter {
    client: reqwest::Client,
}

impl ChatCompletionsAdapter {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    pub fn build_payload(&self, endpoint: &EndpointConfig, request: &AiRequest) -> Value {
        let messages: Vec<Value> = request
            .messages
            .iter()
            .map(|msg| {
                let role = match msg.role {
                    AiRole::System => "system",
                    AiRole::User => "user",
                    AiRole::Assistant => "assistant",
                };

                if !msg.images.is_empty() && endpoint.capabilities.supports_vision {
                    let mut parts = Vec::new();
                    if !msg.text.is_empty() {
                        parts.push(json!({
                            "type": "text",
                            "text": msg.text,
                        }));
                    }
                    for img in &msg.images {
                        let data_url = format!("data:{};base64,{}", img.mime_type, img.base64_data);
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": {
                                "url": data_url,
                                "detail": img.detail.as_deref().unwrap_or("auto")
                            }
                        }));
                    }
                    json!({
                        "role": role,
                        "content": parts
                    })
                } else {
                    json!({
                        "role": role,
                        "content": msg.text
                    })
                }
            })
            .collect();

        let mut payload = json!({
            "model": endpoint.model_id,
            "messages": messages,
        });

        if let Some(temp) = endpoint.temperature {
            payload["temperature"] = json!(temp);
        }

        let max_tokens = request
            .max_output_tokens
            .or(endpoint.capabilities.max_output_tokens);
        if let Some(max_tok) = max_tokens {
            payload["max_tokens"] = json!(max_tok);
        }

        if request.require_json && endpoint.capabilities.supports_structured_json {
            payload["response_format"] = json!({ "type": "json_object" });
        }

        let use_stream = request.stream && endpoint.capabilities.supports_streaming;
        if use_stream {
            payload["stream"] = json!(true);
        }

        merge_custom_params(&mut payload, &endpoint.custom_params);
        payload
    }

    pub fn parse_json_response(&self, value: &Value) -> AppResult<AiResponse> {
        if let Some(err_obj) = value.get("error") {
            let msg = err_obj
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Provider returned an error object");
            return Err(AppError::AiProvider {
                status: None,
                message: redact_secrets(msg),
            });
        }

        let choices = value
            .get("choices")
            .and_then(|c| c.as_array())
            .ok_or_else(|| AppError::AiProvider {
                status: None,
                message: "Invalid Chat Completions response: missing 'choices' array".into(),
            })?;

        let first = choices.first().ok_or_else(|| AppError::AiProvider {
            status: None,
            message: "Invalid Chat Completions response: 'choices' array is empty".into(),
        })?;

        let message = first.get("message").ok_or_else(|| AppError::AiProvider {
            status: None,
            message: "Invalid Chat Completions response: missing 'message' object".into(),
        })?;

        let content = extract_message_text(message.get("content"));
        let mut tool_calls = Vec::new();
        if let Some(calls) = message.get("tool_calls").and_then(|t| t.as_array()) {
            for call in calls {
                if let Some(func) = call.get("function") {
                    tool_calls.push(AiToolCall {
                        id: call
                            .get("id")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        name: func
                            .get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        arguments: func
                            .get("arguments")
                            .and_then(|s| s.as_str())
                            .unwrap_or("{}")
                            .to_string(),
                    });
                }
            }
        }

        let usage = value.get("usage").map(|u| AiUsage {
            prompt_tokens: u.get("prompt_tokens").and_then(|v| v.as_u64()),
            completion_tokens: u.get("completion_tokens").and_then(|v| v.as_u64()),
            total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()),
        });

        Ok(AiResponse {
            text: content,
            model: value
                .get("model")
                .and_then(|m| m.as_str())
                .map(|s| s.to_string()),
            finish_reason: first
                .get("finish_reason")
                .and_then(|f| f.as_str())
                .map(|s| s.to_string()),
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
        let mut usage: Option<AiUsage> = None;

        while let Some(chunk_res) = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            next = stream.next() => next,
        } {
            let chunk = chunk_res.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Stream read error: {}", e)),
            })?;

            buffer.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(newline_pos) = buffer.find('\n') {
                let line = buffer[..newline_pos].trim().to_string();
                buffer.drain(..=newline_pos);

                if line.is_empty() || line.starts_with(':') {
                    continue;
                }
                if let Some(data) = line.strip_prefix("data:") {
                    let payload = data.trim();
                    if payload == "[DONE]" {
                        return Ok(AiResponse {
                            text: accumulated,
                            model,
                            finish_reason,
                            usage,
                            tool_calls: Vec::new(),
                        });
                    }
                    if let Ok(json_val) = serde_json::from_str::<Value>(payload) {
                        if let Some(err_msg) = json_val
                            .get("error")
                            .and_then(|e| e.get("message"))
                            .and_then(|m| m.as_str())
                        {
                            return Err(AppError::AiProvider {
                                status: None,
                                message: redact_secrets(err_msg),
                            });
                        }
                        if model.is_none() {
                            model = json_val
                                .get("model")
                                .and_then(|m| m.as_str())
                                .map(|s| s.to_string());
                        }
                        if let Some(u) = json_val.get("usage") {
                            usage = Some(AiUsage {
                                prompt_tokens: u.get("prompt_tokens").and_then(|v| v.as_u64()),
                                completion_tokens: u
                                    .get("completion_tokens")
                                    .and_then(|v| v.as_u64()),
                                total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()),
                            });
                        }
                        if let Some(choice) = json_val
                            .get("choices")
                            .and_then(|c| c.as_array())
                            .and_then(|a| a.first())
                        {
                            if let Some(fr) = choice.get("finish_reason").and_then(|v| v.as_str()) {
                                finish_reason = Some(fr.to_string());
                            }
                            if let Some(delta_text) = choice
                                .get("delta")
                                .and_then(|d| d.get("content"))
                                .and_then(|c| c.as_str())
                            {
                                if !delta_text.is_empty() {
                                    accumulated.push_str(delta_text);
                                    if let Some(cb) = &on_delta {
                                        cb(delta_text.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Handle non-SSE JSON fallback if buffer still holds a JSON body.
        if accumulated.is_empty() && !buffer.trim().is_empty() {
            if let Ok(json_val) = serde_json::from_str::<Value>(buffer.trim()) {
                return self.parse_json_response(&json_val);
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

fn extract_message_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| {
                p.get("text")
                    .and_then(|t| t.as_str())
                    .or_else(|| p.as_str())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

#[async_trait]
impl AiProviderAdapter for ChatCompletionsAdapter {
    fn protocol(&self) -> ApiProtocol {
        ApiProtocol::ChatCompletions
    }

    async fn complete(
        &self,
        endpoint: &EndpointConfig,
        api_key: Option<&str>,
        request: &AiRequest,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse> {
        let payload = self.build_payload(endpoint, request);
        let response =
            post_json_with_retry(&self.client, endpoint, api_key, &payload, cancel).await?;

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        let wants_stream = request.stream && endpoint.capabilities.supports_streaming;
        if wants_stream && content_type.contains("text/event-stream") {
            return self.read_sse_response(response, on_delta, cancel).await;
        }

        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            txt = response.text() => txt.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Failed reading response body: {}", e)),
            })?,
        };

        // Some OpenAI-compatible servers emit SSE lines even with text/plain or missing content-type.
        if wants_stream && body_text.trim_start().starts_with("data:") {
            let mut accumulated = String::new();
            let mut model = None;
            let mut finish_reason = None;
            for line in body_text.lines() {
                let line = line.trim();
                if let Some(data) = line.strip_prefix("data:") {
                    let payload = data.trim();
                    if payload == "[DONE]" {
                        break;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(payload) {
                        if model.is_none() {
                            model = v.get("model").and_then(|m| m.as_str()).map(String::from);
                        }
                        if let Some(choice) = v
                            .get("choices")
                            .and_then(|c| c.as_array())
                            .and_then(|a| a.first())
                        {
                            if let Some(fr) = choice.get("finish_reason").and_then(|x| x.as_str()) {
                                finish_reason = Some(fr.to_string());
                            }
                            if let Some(delta) = choice
                                .get("delta")
                                .and_then(|d| d.get("content"))
                                .and_then(|c| c.as_str())
                            {
                                accumulated.push_str(delta);
                                if let Some(cb) = &on_delta {
                                    cb(delta.to_string());
                                }
                            }
                        }
                    }
                }
            }
            return Ok(AiResponse {
                text: accumulated,
                model,
                finish_reason,
                usage: None,
                tool_calls: Vec::new(),
            });
        }

        let json_val: Value = serde_json::from_str(&body_text).map_err(|e| AppError::AiProvider {
            status: None,
            message: redact_secrets(&format!(
                "Endpoint returned non-JSON body ({}): {}",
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
