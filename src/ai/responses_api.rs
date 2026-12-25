use crate::ai::client::{merge_custom_params, post_json_with_retry};
use crate::ai::{AiProviderAdapter, AiRequest, AiResponse, AiRole, AiToolCall, AiUsage, DeltaCallback};
use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use crate::models::{ApiProtocol, EndpointConfig};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// OpenAI Responses API (`/responses`) adapter supporting multimodal input,
/// structured JSON text format, function calls, and SSE delta streaming.
pub struct ResponsesApiAdapter {
    client: reqwest::Client,
}

impl ResponsesApiAdapter {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }

    pub fn build_payload(&self, endpoint: &EndpointConfig, request: &AiRequest) -> Value {
        let mut system_parts = Vec::new();
        let mut input_items = Vec::new();

        for msg in &request.messages {
            match msg.role {
                AiRole::System => {
                    if !msg.text.trim().is_empty() {
                        system_parts.push(msg.text.clone());
                    }
                }
                AiRole::User => {
                    let mut content = Vec::new();
                    if !msg.text.is_empty() {
                        content.push(json!({
                            "type": "input_text",
                            "text": msg.text
                        }));
                    }
                    if endpoint.capabilities.supports_vision {
                        for img in &msg.images {
                            let data_url =
                                format!("data:{};base64,{}", img.mime_type, img.base64_data);
                            content.push(json!({
                                "type": "input_image",
                                "image_url": data_url,
                                "detail": img.detail.as_deref().unwrap_or("auto")
                            }));
                        }
                    }
                    input_items.push(json!({
                        "role": "user",
                        "content": content
                    }));
                }
                AiRole::Assistant => {
                    input_items.push(json!({
                        "role": "assistant",
                        "content": [{
                            "type": "output_text",
                            "text": msg.text
                        }]
                    }));
                }
            }
        }

        let mut payload = json!({
            "model": endpoint.model_id,
            "input": input_items,
        });

        if !system_parts.is_empty() {
            payload["instructions"] = json!(system_parts.join("\n\n"));
        }

        if let Some(temp) = endpoint.temperature {
            payload["temperature"] = json!(temp);
        }

        let max_tokens = request
            .max_output_tokens
            .or(endpoint.capabilities.max_output_tokens);
        if let Some(max_tok) = max_tokens {
            payload["max_output_tokens"] = json!(max_tok);
        }

        if request.require_json && endpoint.capabilities.supports_structured_json {
            payload["text"] = json!({
                "format": { "type": "json_object" }
            });
        }

        let use_stream = request.stream && endpoint.capabilities.supports_streaming;
        if use_stream {
            payload["stream"] = json!(true);
        }

        merge_custom_params(&mut payload, &endpoint.custom_params);
        payload
    }

    pub fn parse_json_response(&self, value: &Value) -> AppResult<AiResponse> {
        if let Some(err_obj) = value.get("error").filter(|v| !v.is_null()) {
            let msg = err_obj
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Responses API returned an error object");
            return Err(AppError::AiProvider {
                status: None,
                message: redact_secrets(msg),
            });
        }

        let mut texts = Vec::new();
        let mut tool_calls = Vec::new();

        if let Some(top_text) = value.get("output_text").and_then(|v| v.as_str()) {
            if !top_text.is_empty() {
                texts.push(top_text.to_string());
            }
        }

        if let Some(outputs) = value.get("output").and_then(|v| v.as_array()) {
            for item in outputs {
                let item_type = item.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if item_type == "message" && texts.is_empty() {
                    if let Some(contents) = item.get("content").and_then(|c| c.as_array()) {
                        for part in contents {
                            if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                                texts.push(t.to_string());
                            }
                        }
                    }
                } else if item_type == "function_call" {
                    tool_calls.push(AiToolCall {
                        id: item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        name: item
                            .get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        arguments: item
                            .get("arguments")
                            .and_then(|s| s.as_str())
                            .unwrap_or("{}")
                            .to_string(),
                    });
                }
            }
        }

        if texts.is_empty() && tool_calls.is_empty() && value.get("output").is_none() {
            return Err(AppError::AiProvider {
                status: None,
                message: "Invalid Responses API payload: missing 'output' or 'output_text'".into(),
            });
        }

        let usage = value.get("usage").map(|u| AiUsage {
            prompt_tokens: u.get("input_tokens").and_then(|v| v.as_u64()),
            completion_tokens: u.get("output_tokens").and_then(|v| v.as_u64()),
            total_tokens: u.get("total_tokens").and_then(|v| v.as_u64()),
        });

        Ok(AiResponse {
            text: texts.join("\n"),
            model: value
                .get("model")
                .and_then(|m| m.as_str())
                .map(|s| s.to_string()),
            finish_reason: value
                .get("status")
                .and_then(|s| s.as_str())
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
                message: redact_secrets(&format!("Responses stream read error: {}", e)),
            })?;

            buffer.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(newline_pos) = buffer.find('\n') {
                let line = buffer[..newline_pos].trim().to_string();
                buffer.drain(..=newline_pos);

                if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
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
                        let event_type = json_val
                            .get("type")
                            .and_then(|t| t.as_str())
                            .unwrap_or("");

                        match event_type {
                            "response.output_text.delta" => {
                                if let Some(delta) = json_val.get("delta").and_then(|d| d.as_str())
                                {
                                    accumulated.push_str(delta);
                                    if let Some(cb) = &on_delta {
                                        cb(delta.to_string());
                                    }
                                }
                            }
                            "response.completed" => {
                                if let Some(resp) = json_val.get("response") {
                                    if model.is_none() {
                                        model = resp
                                            .get("model")
                                            .and_then(|m| m.as_str())
                                            .map(String::from);
                                    }
                                    finish_reason = resp
                                        .get("status")
                                        .and_then(|s| s.as_str())
                                        .map(String::from);
                                    if let Some(u) = resp.get("usage") {
                                        usage = Some(AiUsage {
                                            prompt_tokens: u
                                                .get("input_tokens")
                                                .and_then(|v| v.as_u64()),
                                            completion_tokens: u
                                                .get("output_tokens")
                                                .and_then(|v| v.as_u64()),
                                            total_tokens: u
                                                .get("total_tokens")
                                                .and_then(|v| v.as_u64()),
                                        });
                                    }
                                    if accumulated.is_empty() {
                                        if let Ok(parsed) = self.parse_json_response(resp) {
                                            accumulated = parsed.text;
                                        }
                                    }
                                }
                            }
                            "error" | "response.failed" => {
                                let msg = json_val
                                    .get("error")
                                    .and_then(|e| e.get("message"))
                                    .and_then(|m| m.as_str())
                                    .or_else(|| json_val.get("message").and_then(|m| m.as_str()))
                                    .unwrap_or("Responses API stream error");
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

#[async_trait]
impl AiProviderAdapter for ResponsesApiAdapter {
    fn protocol(&self) -> ApiProtocol {
        ApiProtocol::Responses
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
                message: redact_secrets(&format!("Failed reading Responses body: {}", e)),
            })?,
        };

        let json_val: Value = serde_json::from_str(&body_text).map_err(|e| AppError::AiProvider {
            status: None,
            message: redact_secrets(&format!(
                "Responses endpoint returned non-JSON body ({}): {}",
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
