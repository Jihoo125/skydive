use crate::ai::client::{build_endpoint_url, extract_error_message};
use crate::error::{AppError, AppResult};
use crate::logging::{redact_secrets, DiagnosticLogger};
use crate::models::VoiceSettings;
use crate::storage::credentials::CredentialStore;
use base64::Engine;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const VOICE_CRED_KEY: &str = "voice:api_key";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionResult {
    pub text: String,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechSynthesisResult {
    pub mime_type: String,
    pub audio_base64: String,
}

/// Modular voice service for OpenAI-compatible Speech-to-Text and Text-to-Speech endpoints,
/// with secure OS credential storage and instant cancellation.
#[derive(Clone)]
pub struct VoiceService {
    http: reqwest::Client,
    credentials: Arc<dyn CredentialStore>,
    active_cancel: Arc<Mutex<Option<CancellationToken>>>,
    logger: DiagnosticLogger,
}

impl VoiceService {
    pub fn new(credentials: Arc<dyn CredentialStore>, logger: DiagnosticLogger) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("OpenSkydive-Voice/", env!("CARGO_PKG_VERSION")))
            .redirect(crate::ai::client::same_origin_redirect_policy())
            .build()
            .expect("failed to build voice reqwest client");
        Self {
            http,
            credentials,
            active_cancel: Arc::new(Mutex::new(None)),
            logger,
        }
    }

    pub fn set_voice_api_key(&self, api_key: &str) -> AppResult<()> {
        if api_key.trim().is_empty() {
            self.credentials.delete_secret(VOICE_CRED_KEY)
        } else {
            self.credentials.set_secret(VOICE_CRED_KEY, api_key.trim())
        }
    }

    pub fn has_voice_api_key(&self) -> bool {
        self.credentials.has_secret(VOICE_CRED_KEY)
    }

    /// Cancels any active voice transcription or speech synthesis network request immediately.
    pub fn interrupt(&self) {
        if let Some(tok) = self.active_cancel.lock().unwrap().take() {
            tok.cancel();
            self.logger.info("voice", "Voice processing interrupted");
        }
    }

    fn begin_cancel_scope(&self) -> CancellationToken {
        let mut guard = self.active_cancel.lock().unwrap();
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
        let tok = CancellationToken::new();
        *guard = Some(tok.clone());
        tok
    }

    /// Sends recorded audio (WAV or WebM, base64 encoded) to a configured OpenAI-compatible
    /// `/audio/transcriptions` endpoint (OpenAI Whisper, local whisper.cpp, Faster-Whisper, etc.).
    pub async fn transcribe_audio(
        &self,
        settings: &VoiceSettings,
        audio_base64: &str,
        mime_type: &str,
    ) -> AppResult<TranscriptionResult> {
        let url = build_endpoint_url(&settings.stt_base_url, &settings.stt_api_path)?;
        if settings.stt_model.trim().is_empty() {
            return Err(AppError::Voice(
                "STT model ID is not configured in Settings > Voice.".into(),
            ));
        }

        let bytes = base64::engine::general_purpose::STANDARD
            .decode(audio_base64.trim())
            .map_err(|e| AppError::Voice(format!("Invalid base64 audio payload: {}", e)))?;

        let ext = if mime_type.contains("wav") {
            "wav"
        } else if mime_type.contains("mp3") || mime_type.contains("mpeg") {
            "mp3"
        } else {
            "webm"
        };

        let file_part = Part::bytes(bytes)
            .file_name(format!("recording.{}", ext))
            .mime_str(mime_type)
            .map_err(|e| AppError::Voice(format!("Invalid audio MIME type: {}", e)))?;

        let mut form = Form::new()
            .part("file", file_part)
            .text("model", settings.stt_model.clone());

        if !settings.stt_language.trim().is_empty() {
            let lang_short = settings
                .stt_language
                .split('-')
                .next()
                .unwrap_or(&settings.stt_language)
                .to_string();
            form = form.text("language", lang_short);
        }

        let mut req_builder = self.http.post(&url).multipart(form);
        if let Some(api_key) = self.credentials.get_secret(VOICE_CRED_KEY)? {
            if !api_key.is_empty() {
                req_builder = req_builder.bearer_auth(api_key);
            }
        }

        let cancel = self.begin_cancel_scope();
        let outcome = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            res = tokio::time::timeout(Duration::from_secs(45), req_builder.send()) => res,
        };

        let resp = match outcome {
            Err(_) => return Err(AppError::Timeout(45)),
            Ok(Err(e)) => {
                return Err(AppError::Voice(redact_secrets(&format!(
                    "STT network request failed: {}",
                    e
                ))))
            }
            Ok(Ok(r)) => r,
        };

        let status = resp.status().as_u16();
        let body = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            txt = resp.text() => txt.unwrap_or_default(),
        };

        if !(200..300).contains(&status) {
            return Err(AppError::Voice(format!(
                "STT endpoint returned HTTP {}: {}",
                status,
                extract_error_message(status, &body)
            )));
        }

        if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&body) {
            let text = json_val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let language = json_val
                .get("language")
                .and_then(|v| v.as_str())
                .map(String::from);
            return Ok(TranscriptionResult { text, language });
        }

        Ok(TranscriptionResult {
            text: body.trim().to_string(),
            language: None,
        })
    }

    /// Synthesizes text to audio via a configured OpenAI-compatible `/audio/speech` endpoint.
    pub async fn synthesize_speech(
        &self,
        settings: &VoiceSettings,
        text: &str,
    ) -> AppResult<SpeechSynthesisResult> {
        let url = build_endpoint_url(&settings.tts_base_url, &settings.tts_api_path)?;
        if settings.tts_model.trim().is_empty() {
            return Err(AppError::Voice(
                "TTS model ID is not configured in Settings > Voice.".into(),
            ));
        }

        let voice = if settings.tts_voice.trim().is_empty() {
            "alloy".to_string()
        } else {
            settings.tts_voice.trim().to_string()
        };

        let payload = serde_json::json!({
            "model": settings.tts_model,
            "input": text,
            "voice": voice,
            "speed": settings.tts_rate.clamp(0.5, 2.0),
            "response_format": "mp3"
        });

        let mut req_builder = self.http.post(&url).json(&payload);
        if let Some(api_key) = self.credentials.get_secret(VOICE_CRED_KEY)? {
            if !api_key.is_empty() {
                req_builder = req_builder.bearer_auth(api_key);
            }
        }

        let cancel = self.begin_cancel_scope();
        let outcome = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            res = tokio::time::timeout(Duration::from_secs(30), req_builder.send()) => res,
        };

        let resp = match outcome {
            Err(_) => return Err(AppError::Timeout(30)),
            Ok(Err(e)) => {
                return Err(AppError::Voice(redact_secrets(&format!(
                    "TTS request failed: {}",
                    e
                ))))
            }
            Ok(Ok(r)) => r,
        };

        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("audio/mpeg")
            .to_string();

        if !(200..300).contains(&status) {
            let err_body = resp.text().await.unwrap_or_default();
            return Err(AppError::Voice(format!(
                "TTS endpoint returned HTTP {}: {}",
                status,
                extract_error_message(status, &err_body)
            )));
        }

        let bytes = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            b = resp.bytes() => b.map_err(|e| AppError::Voice(e.to_string()))?,
        };

        Ok(SpeechSynthesisResult {
            mime_type: content_type,
            audio_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
        })
    }
}
