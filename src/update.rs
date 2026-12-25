use crate::error::{AppError, AppResult};
use crate::logging::DiagnosticLogger;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes: String,
}

/// Parses a `vX.Y.Z` or `X.Y.Z` version string into `(major, minor, patch)` for semver comparison.
pub fn parse_semver_tuple(v: &str) -> (u64, u64, u64) {
    let cleaned = v.trim().trim_start_matches('v').trim_start_matches('V');
    let main_part = cleaned.split('-').next().unwrap_or(cleaned);
    let mut nums = main_part.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    (
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
    )
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    parse_semver_tuple(latest) > parse_semver_tuple(current)
}

/// Queries GitHub Releases API to check whether a newer Open Skydive release is available.
pub async fn check_github_latest_release(logger: &DiagnosticLogger) -> AppResult<UpdateCheckResult> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let client = reqwest::Client::builder()
        .user_agent(format!("OpenSkydive/{}", current))
        .redirect(crate::ai::client::same_origin_redirect_policy())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let resp = client
        .get("https://api.github.com/repos/Jihoo125/skydive/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| AppError::AiProvider {
            status: None,
            message: format!("Update check failed: {}", e),
        })?;

    if !resp.status().is_success() {
        return Err(AppError::AiProvider {
            status: Some(resp.status().as_u16()),
            message: format!("GitHub Releases returned HTTP {}", resp.status().as_u16()),
        });
    }

    let val: serde_json::Value = resp.json().await.map_err(|e| AppError::AiProvider {
        status: None,
        message: format!("Invalid GitHub release payload: {}", e),
    })?;

    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or(&current);
    let latest_clean = tag.trim_start_matches('v').trim_start_matches('V').to_string();
    let release_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/Jihoo125/skydive/releases")
        .to_string();
    let release_notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(400)
        .collect::<String>();

    let update_available = is_newer_version(&current, &latest_clean);
    logger.info(
        "updates",
        format!(
            "Checked for updates: current=v{}, latest=v{}, available={}",
            current, latest_clean, update_available
        ),
    );

    Ok(UpdateCheckResult {
        current_version: current,
        latest_version: latest_clean,
        update_available,
        release_url,
        release_notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tuples_accurately() {
        assert_eq!(parse_semver_tuple("v0.7.7"), (0, 7, 7));
        assert_eq!(parse_semver_tuple("1.2.3-rc1"), (1, 2, 3));
        assert!(is_newer_version("0.7.6", "v0.7.7"));
        assert!(!is_newer_version("0.7.7", "0.7.7"));
        assert!(!is_newer_version("0.7.7", "0.7.6"));
    }
}
