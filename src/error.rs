use serde::Serialize;
use thiserror::Error;

/// Unified application error type.
/// Implementations must never embed raw API keys or sensitive credentials.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Storage error: {0}")]
    Storage(String),

    #[error("Credential storage error: {0}")]
    Credential(String),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Endpoint not found: {0}")]
    EndpointNotFound(String),

    #[error("AI provider error ({status:?}): {message}")]
    AiProvider {
        status: Option<u16>,
        message: String,
    },

    #[error("Network timeout after {0}s")]
    Timeout(u64),

    #[error("Perception error: {0}")]
    Perception(String),

    #[error("Interaction error: {0}")]
    Interaction(String),

    #[error("Permission denied: {0}")]
    PermissionDenied(String),

    #[error("Action cancelled by user")]
    Cancelled,

    #[error("Action denied by user: {0}")]
    DeniedByUser(String),

    #[error("Voice error: {0}")]
    Voice(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Storage(err.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::Config(err.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::Internal(err.to_string())
    }
}

/// Serializable error payload returned across Tauri IPC.
#[derive(Debug, Serialize)]
pub struct SerializableError {
    pub code: &'static str,
    pub message: String,
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let code = match self {
            AppError::Storage(_) => "STORAGE_ERROR",
            AppError::Credential(_) => "CREDENTIAL_ERROR",
            AppError::Config(_) => "CONFIG_ERROR",
            AppError::EndpointNotFound(_) => "ENDPOINT_NOT_FOUND",
            AppError::AiProvider { .. } => "AI_PROVIDER_ERROR",
            AppError::Timeout(_) => "TIMEOUT",
            AppError::Perception(_) => "PERCEPTION_ERROR",
            AppError::Interaction(_) => "INTERACTION_ERROR",
            AppError::PermissionDenied(_) => "PERMISSION_DENIED",
            AppError::Cancelled => "CANCELLED",
            AppError::DeniedByUser(_) => "DENIED_BY_USER",
            AppError::Voice(_) => "VOICE_ERROR",
            AppError::InvalidInput(_) => "INVALID_INPUT",
            AppError::Internal(_) => "INTERNAL_ERROR",
        };
        let payload = SerializableError {
            code,
            message: self.to_string(),
        };
        payload.serialize(serializer)
    }
}

pub type AppResult<T> = Result<T, AppError>;
