use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use crate::models::EndpointConfig;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use url::Url;

/// Builds and validates the full request URL from `base_url` and `api_path`.
pub fn build_endpoint_url(base_url: &str, api_path: &str) -> AppResult<String> {
    let trimmed_base = base_url.trim();
    if trimmed_base.is_empty() {
        return Err(AppError::Config("Base URL cannot be empty".into()));
    }

    let parsed = Url::parse(trimmed_base)
        .map_err(|e| AppError::Config(format!("Invalid Base URL '{}': {}", trimmed_base, e)))?;

    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(AppError::Config(format!(
                "Unsupported URL scheme '{}': only http and https are allowed",
                scheme
            )))
        }
    }

    let base_no_slash = trimmed_base.trim_end_matches('/');
    let trimmed_path = api_path.trim();
    if trimmed_path.is_empty() {
        return Ok(base_no_slash.to_string());
    }

    if trimmed_path.starts_with("http://") || trimmed_path.starts_with("https://") {
        return Err(AppError::Config(
            "API path must be a relative path (e.g. /chat/completions), not a full URL".into(),
        ));
    }

    let normalized_path = if trimmed_path.starts_with('/') {
        trimmed_path.to_string()
    } else {
        format!("/{}", trimmed_path)
    };

    Ok(format!("{}{}", base_no_slash, normalized_path))
}

/// Constructs HTTP headers for a request, applying authentication and custom headers.
pub fn build_headers(endpoint: &EndpointConfig, api_key: Option<&str>) -> AppResult<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json, text/event-stream"),
    );

    if let Some(secret) = api_key {
        if !secret.trim().is_empty() {
            let header_name_str = if endpoint.auth_header_name.trim().is_empty() {
                "Authorization"
            } else {
                endpoint.auth_header_name.trim()
            };
            let header_name = HeaderName::from_bytes(header_name_str.as_bytes()).map_err(|_| {
                AppError::Config(format!("Invalid auth header name: '{}'", header_name_str))
            })?;
            let value_str = format!("{}{}", endpoint.auth_prefix, secret.trim());
            let mut header_val = HeaderValue::from_str(&value_str)
                .map_err(|_| AppError::Config("API key contains invalid header characters".into()))?;
            header_val.set_sensitive(true);
            headers.insert(header_name, header_val);
        }
    }

    for (k, v) in &endpoint.custom_headers {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        let name = HeaderName::from_bytes(key.as_bytes())
            .map_err(|_| AppError::Config(format!("Invalid custom header name: '{}'", key)))?;
        let mut val = HeaderValue::from_str(v).map_err(|_| {
            AppError::Config(format!("Invalid value for custom header '{}'", key))
        })?;
        if is_sensitive_header_name(key) {
            val.set_sensitive(true);
        }
        headers.insert(name, val);
    }

    Ok(headers)
}

/// Checks whether an HTTP header name is sensitive and should be stripped on export.
pub fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "authorization"
        || lower == "proxy-authorization"
        || lower.contains("api-key")
        || lower.contains("apikey")
        || lower.contains("secret")
        || lower.contains("token")
}

/// Extracts a concise, user-friendly, secret-redacted error message from an HTTP error body.
pub fn extract_error_message(status: u16, body: &str) -> String {
    let parsed_msg = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| {
                    e.get("message")
                        .and_then(|m| m.as_str())
                        .or_else(|| e.as_str())
                })
                .or_else(|| v.get("message").and_then(|m| m.as_str()))
                .or_else(|| v.get("detail").and_then(|m| m.as_str()))
                .map(|s| s.to_string())
        });

    let raw = match parsed_msg {
        Some(m) if !m.trim().is_empty() => m,
        _ => {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                format!("HTTP {} with empty error body", status)
            } else {
                trimmed.chars().take(400).collect()
            }
        }
    };

    redact_secrets(&raw)
}

/// Returns true only when `to` preserves scheme, host, and effective port of `from`.
/// Blocks cross-host redirects and HTTPS-to-HTTP downgrades so custom API key headers never leak.
pub fn is_same_origin_redirect(from: &Url, to: &Url) -> bool {
    from.scheme().eq_ignore_ascii_case(to.scheme())
        && from.host_str().map(|h| h.to_ascii_lowercase())
            == to.host_str().map(|h| h.to_ascii_lowercase())
        && from.port_or_known_default() == to.port_or_known_default()
}

/// Builds a strict reqwest redirect policy permitting only same-origin redirects (max 5 hops).
pub fn same_origin_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many HTTP redirects (max 5)");
        }
        if let Some(prev) = attempt.previous().last() {
            if !is_same_origin_redirect(prev, attempt.url()) {
                return attempt.error(
                    "Blocked cross-origin HTTP redirect to protect API credentials",
                );
            }
        }
        attempt.follow()
    })
}

pub fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504)
}

/// Sends a JSON POST request with configured timeout, retry/backoff, and cancellation support.
pub async fn post_json_with_retry(
    client: &reqwest::Client,
    endpoint: &EndpointConfig,
    api_key: Option<&str>,
    body: &serde_json::Value,
    cancel: &CancellationToken,
) -> AppResult<reqwest::Response> {
    let url = build_endpoint_url(&endpoint.base_url, &endpoint.api_path)?;
    let headers = build_headers(endpoint, api_key)?;
    let timeout_secs = endpoint.timeout_seconds.max(1);
    let max_attempts = endpoint.max_retries.saturating_add(1).min(6);

    let mut last_err: Option<AppError> = None;

    for attempt in 0..max_attempts {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }

        let req_fut = client
            .post(&url)
            .headers(headers.clone())
            .json(body)
            .send();

        let outcome = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            res = tokio::time::timeout(Duration::from_secs(timeout_secs), req_fut) => res,
        };

        match outcome {
            Err(_) => {
                last_err = Some(AppError::Timeout(timeout_secs));
            }
            Ok(Err(err)) => {
                if err.is_timeout() {
                    last_err = Some(AppError::Timeout(timeout_secs));
                } else {
                    last_err = Some(AppError::AiProvider {
                        status: err.status().map(|s| s.as_u16()),
                        message: redact_secrets(&format!("Network request failed: {}", err)),
                    });
                }
            }
            Ok(Ok(response)) => {
                let status = response.status().as_u16();
                if response.status().is_success() {
                    return Ok(response);
                }

                let err_body = tokio::select! {
                    _ = cancel.cancelled() => return Err(AppError::Cancelled),
                    text = response.text() => text.unwrap_or_default(),
                };
                let message = extract_error_message(status, &err_body);
                let err = AppError::AiProvider {
                    status: Some(status),
                    message,
                };

                if !is_retryable_status(status) || attempt + 1 >= max_attempts {
                    return Err(err);
                }
                last_err = Some(err);
            }
        }

        if attempt + 1 < max_attempts {
            let backoff_ms = 250u64.saturating_mul(1u64 << attempt.min(4));
            tokio::select! {
                _ = cancel.cancelled() => return Err(AppError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
            }
        }
    }

    Err(last_err.unwrap_or_else(|| AppError::AiProvider {
        status: None,
        message: "Request failed after retries".into(),
    }))
}

/// Merges user-supplied custom JSON parameters into an outgoing request payload object.
pub fn merge_custom_params(payload: &mut serde_json::Value, custom_params: &serde_json::Value) {
    if let (Some(dst), Some(src)) = (payload.as_object_mut(), custom_params.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_clean_endpoint_urls() {
        assert_eq!(
            build_endpoint_url("https://api.example.com/v1/", "/chat/completions").unwrap(),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(
            build_endpoint_url("http://localhost:11434/v1", "responses").unwrap(),
            "http://localhost:11434/v1/responses"
        );
        assert!(build_endpoint_url("ftp://example.com", "/v1").is_err());
        assert!(build_endpoint_url("https://api.example.com", "https://evil.com/x").is_err());
    }

    #[test]
    fn builds_auth_and_custom_headers() {
        let mut ep = EndpointConfig::default();
        ep.custom_headers
            .insert("X-Custom-Tenant".into(), "acme-dev".into());
        ep.custom_headers
            .insert("X-API-Key".into(), "secret-custom-key".into());
        let headers = build_headers(&ep, Some("sk-test-123")).unwrap();
        assert_eq!(headers.get("Authorization").unwrap(), "Bearer sk-test-123");
        assert!(headers.get("Authorization").unwrap().is_sensitive());
        assert_eq!(headers.get("X-Custom-Tenant").unwrap(), "acme-dev");
        assert!(!headers.get("X-Custom-Tenant").unwrap().is_sensitive());
        assert!(headers.get("X-API-Key").unwrap().is_sensitive());
    }

    #[test]
    fn validates_same_origin_redirects_and_blocks_cross_origin_or_downgrade() {
        let base = Url::parse("https://api.example.com/v1/chat/completions").unwrap();
        let same = Url::parse("https://api.example.com:443/v2/chat/completions").unwrap();
        let other_host = Url::parse("https://evil.example.net/steal").unwrap();
        let downgrade = Url::parse("http://api.example.com/v1/chat/completions").unwrap();
        let other_port = Url::parse("https://api.example.com:8443/v1/chat").unwrap();

        assert!(is_same_origin_redirect(&base, &same));
        assert!(!is_same_origin_redirect(&base, &other_host));
        assert!(!is_same_origin_redirect(&base, &downgrade));
        assert!(!is_same_origin_redirect(&base, &other_port));
    }

    #[test]
    fn detects_sensitive_headers() {
        assert!(is_sensitive_header_name("Authorization"));
        assert!(is_sensitive_header_name("X-API-Key"));
        assert!(is_sensitive_header_name("X-Secret-Token"));
        assert!(!is_sensitive_header_name("X-Organization-Id"));
    }
}
