use crate::models::DiagnosticLogEntry;
use chrono::Utc;
use regex::Regex;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

const MAX_IN_MEMORY_LOGS: usize = 1000;

/// Redacts common API key formats, Bearer tokens, and authorization header values.
pub fn redact_secrets(input: &str) -> String {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        vec![
            (
                Regex::new(r"(?i)(authorization\s*[:=]\s*(?:bearer\s+|basic\s+|token\s+)?)([^\s,;'\x22\}]+)")
                    .expect("valid regex"),
                "${1}[REDACTED]",
            ),
            (
                Regex::new(r"(?i)((?:api[-_]?key|x-api-key|secret|token)\s*[:=]\s*['\x22]?)([A-Za-z0-9_\-\.]{8,})")
                    .expect("valid regex"),
                "${1}[REDACTED]",
            ),
            (
                Regex::new(r"\bsk-[A-Za-z0-9_\-]{12,}\b").expect("valid regex"),
                "[REDACTED_KEY]",
            ),
            (
                Regex::new(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b").expect("valid regex"),
                "[REDACTED_KEY]",
            ),
            (
                Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{20,}\b").expect("valid regex"),
                "[REDACTED_KEY]",
            ),
            (
                Regex::new(r"\bAKIA[0-9A-Z]{16}\b").expect("valid regex"),
                "[REDACTED_KEY]",
            ),
            (
                Regex::new(r"\bAIza[0-9A-Za-z_\-]{20,}\b").expect("valid regex"),
                "[REDACTED_KEY]",
            ),
            (
                Regex::new(r"\bBearer\s+[A-Za-z0-9_\-\.=]{12,}\b").expect("valid regex"),
                "Bearer [REDACTED]",
            ),
        ]
    });

    let mut result = input.to_string();
    for (regex, replacement) in patterns {
        result = regex.replace_all(&result, *replacement).into_owned();
    }
    result
}

/// Thread-safe, secret-redacting diagnostic log store with optional file persistence.
#[derive(Clone)]
pub struct DiagnosticLogger {
    entries: Arc<RwLock<VecDeque<DiagnosticLogEntry>>>,
    log_file: Option<PathBuf>,
}

impl DiagnosticLogger {
    pub fn new(log_dir: Option<&Path>) -> Self {
        let log_file = log_dir.and_then(|dir| {
            fs::create_dir_all(dir).ok()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            }
            Some(dir.join("open-skydive.log"))
        });

        Self {
            entries: Arc::new(RwLock::new(VecDeque::with_capacity(MAX_IN_MEMORY_LOGS))),
            log_file,
        }
    }

    pub fn log(&self, level: &str, module: &str, message: impl AsRef<str>) {
        let safe_msg = redact_secrets(message.as_ref());
        let entry = DiagnosticLogEntry {
            timestamp: Utc::now(),
            level: level.to_uppercase(),
            module: module.to_string(),
            message: safe_msg,
        };

        match level.to_lowercase().as_str() {
            "error" => tracing::error!(target: "open_skydive", module = %entry.module, "{}", entry.message),
            "warn" => tracing::warn!(target: "open_skydive", module = %entry.module, "{}", entry.message),
            "debug" => tracing::debug!(target: "open_skydive", module = %entry.module, "{}", entry.message),
            _ => tracing::info!(target: "open_skydive", module = %entry.module, "{}", entry.message),
        }

        if let Ok(mut guard) = self.entries.write() {
            if guard.len() >= MAX_IN_MEMORY_LOGS {
                guard.pop_front();
            }
            guard.push_back(entry.clone());
        }

        if let Some(path) = &self.log_file {
            let mut opts = OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            if let Ok(mut file) = opts.open(path) {
                let _ = writeln!(
                    file,
                    "{} [{}] [{}] {}",
                    entry.timestamp.to_rfc3339(),
                    entry.level,
                    entry.module,
                    entry.message
                );
            }
        }
    }

    pub fn info(&self, module: &str, message: impl AsRef<str>) {
        self.log("INFO", module, message);
    }

    pub fn warn(&self, module: &str, message: impl AsRef<str>) {
        self.log("WARN", module, message);
    }

    pub fn error(&self, module: &str, message: impl AsRef<str>) {
        self.log("ERROR", module, message);
    }

    pub fn debug(&self, module: &str, message: impl AsRef<str>) {
        self.log("DEBUG", module, message);
    }

    pub fn list(&self, limit: usize, level_filter: Option<&str>) -> Vec<DiagnosticLogEntry> {
        let Ok(guard) = self.entries.read() else {
            return Vec::new();
        };
        guard
            .iter()
            .rev()
            .filter(|e| {
                level_filter
                    .map(|f| f.eq_ignore_ascii_case("ALL") || e.level.eq_ignore_ascii_case(f))
                    .unwrap_or(true)
            })
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.entries.write() {
            guard.clear();
        }
    }

    pub fn export_text(&self) -> String {
        let Ok(guard) = self.entries.read() else {
            return String::new();
        };
        guard
            .iter()
            .map(|e| {
                format!(
                    "{} [{}] [{}] {}",
                    e.timestamp.to_rfc3339(),
                    e.level,
                    e.module,
                    redact_secrets(&e.message)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn log_file_path(&self) -> Option<String> {
        self.log_file.as_ref().map(|p| p.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_bearer_and_api_keys() {
        let raw = "Request failed Authorization: Bearer sk-proj-supersecret1234567890 api_key=mysecretvalue123";
        let safe = redact_secrets(raw);
        assert!(!safe.contains("sk-proj-supersecret"));
        assert!(!safe.contains("mysecretvalue123"));
        assert!(safe.contains("[REDACTED]"));

        let cloud = "ghp_1234567890abcdef1234567890abcd AKIAIOSFODNN7EXAMPLE AIzaSyD-ExampleKey1234567890abcde sk-ant-api03-abcdefghijklmnop";
        let safe_cloud = redact_secrets(cloud);
        assert!(!safe_cloud.contains("ghp_123456"));
        assert!(!safe_cloud.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(!safe_cloud.contains("AIzaSyD"));
        assert!(!safe_cloud.contains("sk-ant-api03"));
    }

    #[test]
    fn logger_never_stores_unredacted_secrets() {
        let logger = DiagnosticLogger::new(None);
        logger.error("ai", "Auth error with sk-1234567890abcdef1234");
        let logs = logger.list(10, None);
        assert_eq!(logs.len(), 1);
        assert!(!logs[0].message.contains("sk-1234567890"));
        assert!(logs[0].message.contains("[REDACTED_KEY]"));
    }
}
