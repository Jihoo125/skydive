pub mod anthropic;
pub mod chat_completions;
pub mod client;
pub mod gemini;
pub mod parser;
pub mod prompts;
pub mod responses_api;

use crate::ai::anthropic::AnthropicMessagesAdapter;
use crate::ai::chat_completions::ChatCompletionsAdapter;
use crate::ai::client::{
    build_endpoint_url, build_headers, extract_error_message, is_sensitive_header_name,
};
use crate::ai::gemini::GeminiAdapter;
use crate::ai::responses_api::ResponsesApiAdapter;
use crate::error::{AppError, AppResult};
use crate::logging::{redact_secrets, DiagnosticLogger};
use crate::models::{
    ApiProtocol, DiscoveredLocalModel, EndpointConfig, EndpointExportBundle, EndpointTestResult,
    EndpointUpsertRequest,
};
use crate::storage::credentials::CredentialStore;
use crate::storage::Database;
use async_trait::async_trait;
use base64::Engine;
use chrono::Utc;
use image::{ImageBuffer, Rgba};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone)]
pub struct AiImage {
    pub mime_type: String,
    pub base64_data: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AiMessage {
    pub role: AiRole,
    pub text: String,
    pub images: Vec<AiImage>,
}

impl AiMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: AiRole::System,
            text: text.into(),
            images: Vec::new(),
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: AiRole::User,
            text: text.into(),
            images: Vec::new(),
        }
    }

    pub fn user_with_image(text: impl Into<String>, image: AiImage) -> Self {
        Self {
            role: AiRole::User,
            text: text.into(),
            images: vec![image],
        }
    }

    pub fn user_with_images(text: impl Into<String>, images: Vec<AiImage>) -> Self {
        Self {
            role: AiRole::User,
            text: text.into(),
            images,
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: AiRole::Assistant,
            text: text.into(),
            images: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AiRequest {
    pub messages: Vec<AiMessage>,
    pub require_json: bool,
    pub stream: bool,
    pub max_output_tokens: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone)]
pub struct AiUsage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct AiResponse {
    pub text: String,
    pub model: Option<String>,
    pub finish_reason: Option<String>,
    pub usage: Option<AiUsage>,
    pub tool_calls: Vec<AiToolCall>,
}

pub type DeltaCallback = Arc<dyn Fn(String) + Send + Sync>;

/// Extensible provider protocol adapter interface.
#[async_trait]
pub trait AiProviderAdapter: Send + Sync {
    fn protocol(&self) -> ApiProtocol;
    async fn complete(
        &self,
        endpoint: &EndpointConfig,
        api_key: Option<&str>,
        request: &AiRequest,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse>;
}

/// Manages configured custom AI endpoints, secure API keys, protocol dispatch,
/// connection/vision diagnostics, and redacted import/export.
#[derive(Clone)]
pub struct EndpointManager {
    db: Database,
    credentials: Arc<dyn CredentialStore>,
    http_client: reqwest::Client,
    adapters: Arc<HashMap<ApiProtocol, Arc<dyn AiProviderAdapter>>>,
    logger: DiagnosticLogger,
}

impl EndpointManager {
    pub fn new(
        db: Database,
        credentials: Arc<dyn CredentialStore>,
        logger: DiagnosticLogger,
    ) -> Self {
        let http_client = reqwest::Client::builder()
            .user_agent(concat!("OpenSkydive/", env!("CARGO_PKG_VERSION")))
            .redirect(client::same_origin_redirect_policy())
            .pool_idle_timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("failed to build reqwest client");

        let mut adapters: HashMap<ApiProtocol, Arc<dyn AiProviderAdapter>> = HashMap::new();
        adapters.insert(
            ApiProtocol::ChatCompletions,
            Arc::new(ChatCompletionsAdapter::new(http_client.clone())),
        );
        adapters.insert(
            ApiProtocol::Responses,
            Arc::new(ResponsesApiAdapter::new(http_client.clone())),
        );
        adapters.insert(
            ApiProtocol::AnthropicMessages,
            Arc::new(AnthropicMessagesAdapter::new(http_client.clone())),
        );
        adapters.insert(
            ApiProtocol::GeminiGenerateContent,
            Arc::new(GeminiAdapter::new(http_client.clone())),
        );

        Self {
            db,
            credentials,
            http_client,
            adapters: Arc::new(adapters),
            logger,
        }
    }

    fn cred_key(endpoint_id: &str) -> String {
        format!("endpoint:{}", endpoint_id)
    }

    pub fn validate_endpoint(config: &EndpointConfig) -> AppResult<()> {
        if config.display_name.trim().is_empty() {
            return Err(AppError::Config("Display name is required".into()));
        }
        if config.model_id.trim().is_empty() {
            return Err(AppError::Config("Model ID is required".into()));
        }
        build_endpoint_url(&config.base_url, &config.api_path)?;
        if config.timeout_seconds == 0 || config.timeout_seconds > 600 {
            return Err(AppError::Config(
                "Request timeout must be between 1 and 600 seconds".into(),
            ));
        }
        if config.max_retries > 5 {
            return Err(AppError::Config("Max retries must be between 0 and 5".into()));
        }
        if let Some(temp) = config.temperature {
            if !(0.0..=2.0).contains(&temp) {
                return Err(AppError::Config(
                    "Temperature must be between 0.0 and 2.0".into(),
                ));
            }
        }
        for (label, rate) in [
            ("Input cost per 1M tokens", config.input_cost_per_1m_usd),
            ("Output cost per 1M tokens", config.output_cost_per_1m_usd),
        ] {
            if let Some(val) = rate {
                if !val.is_finite() || val < 0.0 || val > 10_000.0 {
                    return Err(AppError::Config(format!(
                        "{} must be between 0.0 and 10000.0 USD",
                        label
                    )));
                }
            }
        }
        Ok(())
    }

    fn hydrate_key_flag(&self, mut ep: EndpointConfig) -> EndpointConfig {
        ep.has_api_key = self.credentials.has_secret(&Self::cred_key(&ep.id));
        ep
    }

    pub fn list_endpoints(&self) -> AppResult<Vec<EndpointConfig>> {
        let list = self.db.list_endpoints()?;
        Ok(list.into_iter().map(|e| self.hydrate_key_flag(e)).collect())
    }

    pub fn get_endpoint(&self, id: &str) -> AppResult<EndpointConfig> {
        let ep = self
            .db
            .get_endpoint(id)?
            .ok_or_else(|| AppError::EndpointNotFound(id.to_string()))?;
        Ok(self.hydrate_key_flag(ep))
    }

    pub fn get_default_endpoint(&self) -> AppResult<Option<EndpointConfig>> {
        let list = self.list_endpoints()?;
        Ok(list
            .iter()
            .find(|e| e.is_default)
            .cloned()
            .or_else(|| list.into_iter().next()))
    }

    pub fn upsert_endpoint(&self, req: EndpointUpsertRequest) -> AppResult<EndpointConfig> {
        let mut config = req.config;
        if config.id.trim().is_empty() {
            config.id = uuid::Uuid::new_v4().to_string();
        }
        Self::validate_endpoint(&config)?;

        let existing = self.db.get_endpoint(&config.id)?;
        let now = Utc::now();
        if let Some(prev) = existing {
            config.created_at = prev.created_at;
        } else {
            config.created_at = now;
            // Make the very first configured endpoint the default automatically.
            if self.db.list_endpoints()?.is_empty() {
                config.is_default = true;
            }
        }
        config.updated_at = now;

        self.db.upsert_endpoint(&config)?;

        if let Some(secret) = req.api_key {
            let key = Self::cred_key(&config.id);
            if secret.trim().is_empty() {
                self.credentials.delete_secret(&key)?;
            } else {
                self.credentials.set_secret(&key, secret.trim())?;
            }
        }

        self.logger.info(
            "endpoints",
            format!(
                "Saved endpoint '{}' (protocol={:?}, model={})",
                config.display_name, config.protocol, config.model_id
            ),
        );

        Ok(self.hydrate_key_flag(config))
    }

    pub fn duplicate_endpoint(&self, id: &str) -> AppResult<EndpointConfig> {
        let source = self.get_endpoint(id)?;
        let mut copy = source.clone();
        copy.id = uuid::Uuid::new_v4().to_string();
        copy.display_name = format!("{} (Copy)", source.display_name);
        copy.is_default = false;
        copy.created_at = Utc::now();
        copy.updated_at = Utc::now();

        self.db.upsert_endpoint(&copy)?;

        // Copy stored secret securely inside CredentialStore without exposing it.
        if let Some(secret) = self.credentials.get_secret(&Self::cred_key(&source.id))? {
            self.credentials
                .set_secret(&Self::cred_key(&copy.id), &secret)?;
        }

        self.logger.info(
            "endpoints",
            format!("Duplicated endpoint '{}' -> '{}'", source.display_name, copy.display_name),
        );

        Ok(self.hydrate_key_flag(copy))
    }

    pub fn delete_endpoint(&self, id: &str) -> AppResult<()> {
        let _ = self.credentials.delete_secret(&Self::cred_key(id));
        let deleted = self.db.delete_endpoint(id)?;
        if !deleted {
            return Err(AppError::EndpointNotFound(id.to_string()));
        }
        // Promote another endpoint to default if none is default.
        let remaining = self.db.list_endpoints()?;
        if !remaining.is_empty() && !remaining.iter().any(|e| e.is_default) {
            let _ = self.db.set_default_endpoint(&remaining[0].id);
        }
        self.logger
            .info("endpoints", format!("Deleted endpoint {}", id));
        Ok(())
    }

    pub fn set_default_endpoint(&self, id: &str) -> AppResult<EndpointConfig> {
        self.db.set_default_endpoint(id)?;
        let ep = self.get_endpoint(id)?;
        self.logger.info(
            "endpoints",
            format!("Set default endpoint to '{}'", ep.display_name),
        );
        Ok(ep)
    }

    /// Exports all endpoint configurations with ALL secrets and sensitive headers stripped.
    pub fn export_endpoints(&self) -> AppResult<EndpointExportBundle> {
        let mut endpoints = self.db.list_endpoints()?;
        for ep in &mut endpoints {
            ep.has_api_key = false;
            ep.custom_headers
                .retain(|k, _| !is_sensitive_header_name(k));
        }
        Ok(EndpointExportBundle {
            schema_version: 1,
            exported_at: Utc::now(),
            note: "API keys and sensitive authentication headers are intentionally excluded from exports for security.".into(),
            endpoints,
        })
    }

    /// Imports endpoints from a previously exported JSON bundle.
    pub fn import_endpoints(&self, json_str: &str) -> AppResult<Vec<EndpointConfig>> {
        let bundle: EndpointExportBundle = serde_json::from_str(json_str).map_err(|e| {
            AppError::Config(format!("Invalid endpoint export JSON: {}", e))
        })?;

        let mut imported = Vec::new();
        for mut ep in bundle.endpoints {
            ep.has_api_key = false;
            ep.custom_headers
                .retain(|k, _| !is_sensitive_header_name(k));
            // Assign fresh ID on collision with existing endpoint to avoid silently overwriting secrets
            if self.db.get_endpoint(&ep.id)?.is_some() {
                ep.id = uuid::Uuid::new_v4().to_string();
                ep.is_default = false;
            }
            Self::validate_endpoint(&ep)?;
            self.db.upsert_endpoint(&ep)?;
            imported.push(self.hydrate_key_flag(ep));
        }

        self.logger.info(
            "endpoints",
            format!("Imported {} endpoint configuration(s)", imported.len()),
        );
        Ok(imported)
    }

    pub async fn complete(
        &self,
        endpoint_id: Option<&str>,
        request: &AiRequest,
        on_delta: Option<DeltaCallback>,
        cancel: &CancellationToken,
    ) -> AppResult<AiResponse> {
        let endpoint = match endpoint_id {
            Some(id) => self.get_endpoint(id)?,
            None => self.get_default_endpoint()?.ok_or_else(|| {
                AppError::Config(
                    "No AI endpoint is configured yet. Add an endpoint in Settings > Endpoints."
                        .into(),
                )
            })?,
        };

        let api_key = self
            .credentials
            .get_secret(&Self::cred_key(&endpoint.id))?;
        let adapter = self
            .adapters
            .get(&endpoint.protocol)
            .ok_or_else(|| AppError::Config(format!("No adapter for {:?}", endpoint.protocol)))?;

        adapter
            .complete(&endpoint, api_key.as_deref(), request, on_delta, cancel)
            .await
    }

    /// Queries the endpoint's `/models` discovery route (OpenAI, OpenAI-compatible, Anthropic, Gemini)
    /// and returns a sorted, deduplicated list of available model IDs.
    pub async fn fetch_remote_models(
        &self,
        endpoint_id: &str,
        cancel: &CancellationToken,
    ) -> AppResult<Vec<String>> {
        let endpoint = self.get_endpoint(endpoint_id)?;
        let api_key = self
            .credentials
            .get_secret(&Self::cred_key(&endpoint.id))?;
        let url = build_endpoint_url(&endpoint.base_url, "/models")?;
        let headers = build_headers(&endpoint, api_key.as_deref())?;

        let mut req_builder = self
            .http_client
            .get(&url)
            .headers(headers)
            .timeout(std::time::Duration::from_secs(15));
        if endpoint.protocol == ApiProtocol::AnthropicMessages {
            req_builder = req_builder.header("anthropic-version", "2023-06-01");
        }

        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            res = req_builder.send() => res.map_err(|e| AppError::AiProvider {
                status: None,
                message: redact_secrets(&format!("Failed to fetch models from {}: {}", url, e)),
            })?,
        };

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AppError::AiProvider {
                status: Some(status.as_u16()),
                message: format!(
                    "Models list unavailable ({}): {}",
                    status.as_u16(),
                    extract_error_message(status.as_u16(), &body)
                ),
            });
        }

        let val: serde_json::Value = serde_json::from_str(&body).map_err(|e| AppError::AiProvider {
            status: Some(status.as_u16()),
            message: format!("Invalid /models JSON response: {}", e),
        })?;

        let mut ids: Vec<String> = Vec::new();
        if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                    if !id.trim().is_empty() {
                        ids.push(id.trim().to_string());
                    }
                }
            }
        }
        if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(name) = item
                    .get("name")
                    .or_else(|| item.get("id"))
                    .and_then(|v| v.as_str())
                {
                    let cleaned = name.trim().trim_start_matches("models/").to_string();
                    if !cleaned.is_empty() {
                        ids.push(cleaned);
                    }
                }
            }
        }

        ids.sort();
        ids.dedup();
        self.logger.info(
            "endpoints",
            format!(
                "Fetched {} model(s) from '{}'",
                ids.len(),
                endpoint.display_name
            ),
        );
        Ok(ids)
    }

    /// Tests connectivity, authentication, and response schema validity for an endpoint.
    pub async fn test_connection(
        &self,
        endpoint_id: &str,
        cancel: &CancellationToken,
    ) -> AppResult<EndpointTestResult> {
        let endpoint = self.get_endpoint(endpoint_id)?;
        let start = Instant::now();
        let req = AiRequest {
            messages: vec![
                AiMessage::system("Reply briefly with the single word OK."),
                AiMessage::user("Connection check. Reply OK."),
            ],
            require_json: false,
            stream: false,
            max_output_tokens: Some(32),
        };

        match self.complete(Some(endpoint_id), &req, None, cancel).await {
            Ok(resp) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                self.logger.info(
                    "endpoints",
                    format!(
                        "Connection test succeeded for '{}' ({}ms)",
                        endpoint.display_name, latency_ms
                    ),
                );
                Ok(EndpointTestResult {
                    ok: true,
                    test_type: "connection".into(),
                    endpoint_id: endpoint.id,
                    protocol: endpoint.protocol,
                    http_status: Some(200),
                    latency_ms,
                    model_reported: resp.model,
                    response_preview: Some(resp.text.chars().take(200).collect()),
                    error_message: None,
                    detected_capabilities: Some(endpoint.capabilities),
                })
            }
            Err(err) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let status = match &err {
                    AppError::AiProvider { status, .. } => *status,
                    _ => None,
                };
                let safe_err = redact_secrets(&err.to_string());
                self.logger.warn(
                    "endpoints",
                    format!(
                        "Connection test failed for '{}': {}",
                        endpoint.display_name, safe_err
                    ),
                );
                Ok(EndpointTestResult {
                    ok: false,
                    test_type: "connection".into(),
                    endpoint_id: endpoint.id,
                    protocol: endpoint.protocol,
                    http_status: status,
                    latency_ms,
                    model_reported: None,
                    response_preview: None,
                    error_message: Some(safe_err),
                    detected_capabilities: None,
                })
            }
        }
    }

    /// Tests vision/image input capability by sending a synthetic 64x64 PNG probe image.
    pub async fn test_vision(
        &self,
        endpoint_id: &str,
        cancel: &CancellationToken,
    ) -> AppResult<EndpointTestResult> {
        let mut endpoint = self.get_endpoint(endpoint_id)?;
        let api_key = self
            .credentials
            .get_secret(&Self::cred_key(&endpoint.id))?;
        let adapter = self
            .adapters
            .get(&endpoint.protocol)
            .ok_or_else(|| AppError::Config(format!("No adapter for {:?}", endpoint.protocol)))?;

        // Force vision enabled for the probe so users can discover support even if currently unchecked.
        endpoint.capabilities.supports_vision = true;

        let probe_b64 = generate_vision_probe_png_base64()?;
        let start = Instant::now();
        let req = AiRequest {
            messages: vec![
                AiMessage::system("You are validating image input. Name the dominant background color in one short phrase."),
                AiMessage::user_with_image(
                    "What color is the background of this test image?",
                    AiImage {
                        mime_type: "image/png".into(),
                        base64_data: probe_b64,
                        detail: Some("low".into()),
                    },
                ),
            ],
            require_json: false,
            stream: false,
            max_output_tokens: Some(48),
        };

        match adapter
            .complete(&endpoint, api_key.as_deref(), &req, None, cancel)
            .await
        {
            Ok(resp) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let mut detected = endpoint.capabilities.clone();
                detected.supports_vision = true;
                self.logger.info(
                    "endpoints",
                    format!(
                        "Vision test succeeded for '{}' ({}ms)",
                        endpoint.display_name, latency_ms
                    ),
                );
                Ok(EndpointTestResult {
                    ok: true,
                    test_type: "vision".into(),
                    endpoint_id: endpoint.id,
                    protocol: endpoint.protocol,
                    http_status: Some(200),
                    latency_ms,
                    model_reported: resp.model,
                    response_preview: Some(resp.text.chars().take(200).collect()),
                    error_message: None,
                    detected_capabilities: Some(detected),
                })
            }
            Err(err) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let status = match &err {
                    AppError::AiProvider { status, .. } => *status,
                    _ => None,
                };
                let mut detected = endpoint.capabilities.clone();
                detected.supports_vision = false;
                let safe_err = redact_secrets(&err.to_string());
                self.logger.warn(
                    "endpoints",
                    format!(
                        "Vision test failed for '{}': {}",
                        endpoint.display_name, safe_err
                    ),
                );
                Ok(EndpointTestResult {
                    ok: false,
                    test_type: "vision".into(),
                    endpoint_id: endpoint.id,
                    protocol: endpoint.protocol,
                    http_status: status,
                    latency_ms,
                    model_reported: None,
                    response_preview: None,
                    error_message: Some(safe_err),
                    detected_capabilities: Some(detected),
                })
            }
        }
    }
}

/// Generates a compact 64x64 PNG probe image (deep blue background with bright white square)
/// encoded in base64 for vision capability testing.
pub fn generate_vision_probe_png_base64() -> AppResult<String> {
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_fn(64, 64, |x, y| {
        if (20..44).contains(&x) && (20..44).contains(&y) {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([24, 114, 242, 255])
        }
    });
    let mut bytes = Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|e| AppError::Internal(format!("Failed to encode probe PNG: {}", e)))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()))
}

fn is_likely_vision_model(model_id: &str) -> bool {
    let lower = model_id.to_ascii_lowercase();
    lower.contains("vl")
        || lower.contains("vision")
        || lower.contains("llava")
        || lower.contains("minicpm-v")
        || lower.contains("pixtral")
        || lower.contains("moondream")
        || lower.contains("gemma3")
        || lower.contains("gpt-4o")
        || lower.contains("claude")
        || lower.contains("gemini")
}

/// Scans standard local inference servers (Ollama, LM Studio, vLLM/llama.cpp) on localhost
/// concurrently and returns discovered models ready for 1-click endpoint creation.
pub async fn discover_local_models() -> Vec<DiscoveredLocalModel> {
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(900))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    let ollama_fut = async {
        let mut out = Vec::new();
        if let Ok(resp) = client.get("http://127.0.0.1:11434/api/tags").send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    if let Some(models) = val.get("models").and_then(|m| m.as_array()) {
                        for m in models {
                            if let Some(name) = m.get("name").and_then(|n| n.as_str()) {
                                out.push(DiscoveredLocalModel {
                                    server_name: "Ollama (Local)".into(),
                                    base_url: "http://localhost:11434/v1".into(),
                                    api_path: "/chat/completions".into(),
                                    model_id: name.to_string(),
                                    protocol: ApiProtocol::ChatCompletions,
                                    likely_vision: is_likely_vision_model(name),
                                });
                            }
                        }
                    }
                }
            }
        }
        out
    };

    let probe_openai = |label: &'static str, base: &'static str| {
        let c = client.clone();
        async move {
            let mut out = Vec::new();
            let url = format!("{}/models", base);
            if let Ok(resp) = c.get(&url).send().await {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(data) = val.get("data").and_then(|d| d.as_array()) {
                            for item in data {
                                if let Some(id) = item.get("id").and_then(|i| i.as_str()) {
                                    out.push(DiscoveredLocalModel {
                                        server_name: label.into(),
                                        base_url: base.replace("127.0.0.1", "localhost"),
                                        api_path: "/chat/completions".into(),
                                        model_id: id.to_string(),
                                        protocol: ApiProtocol::ChatCompletions,
                                        likely_vision: is_likely_vision_model(id),
                                    });
                                }
                            }
                        }
                    }
                }
            }
            out
        }
    };

    let (ollama, lm_studio, vllm, llama_cpp) = tokio::join!(
        ollama_fut,
        probe_openai("LM Studio (Local)", "http://127.0.0.1:1234/v1"),
        probe_openai("vLLM / Local Server (:8000)", "http://127.0.0.1:8000/v1"),
        probe_openai("llama.cpp Server (:8080)", "http://127.0.0.1:8080/v1"),
    );

    let mut discovered = Vec::with_capacity(ollama.len() + lm_studio.len() + vllm.len() + llama_cpp.len());
    discovered.extend(ollama);
    discovered.extend(lm_studio);
    discovered.extend(vllm);
    discovered.extend(llama_cpp);
    discovered
}
