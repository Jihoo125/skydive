use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use std::path::{Path, PathBuf};

const MAX_DIR_ENTRIES: usize = 150;
const MAX_READ_BYTES: usize = 8192;

/// Path segments and filenames that are ALWAYS denied from agent filesystem reads for security.
const BLOCKED_PATH_SEGMENTS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".gpg",
    ".kube",
    ".docker",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "known_hosts",
    "authorized_keys",
    ".env",
    "credentials",
    "login data",
    "web data",
    "cookies",
    "ntds.dit",
    "sam",
    "security",
    "system32\\config",
    "syswow64\\config",
];

const BLOCKED_EXTENSIONS: &[&str] = &["pem", "key", "pfx", "p12", "kdbx", "ppk", "jks", "keystore"];

fn is_sensitive_fs_path(path: &Path) -> Option<String> {
    let full_lower = path.to_string_lossy().to_ascii_lowercase();
    for seg in BLOCKED_PATH_SEGMENTS {
        if seg.contains('\\') {
            if full_lower.contains(seg) {
                return Some(format!("Path matches blocked sensitive location '{}'", seg));
            }
        }
    }

    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy().to_ascii_lowercase();
        for seg in BLOCKED_PATH_SEGMENTS {
            if !seg.contains('\\')
                && (s == *seg || s.starts_with(".env.") || (seg == &".env" && s.ends_with(".env")))
            {
                return Some(format!("Path contains blocked sensitive entry '{}'", s));
            }
        }
    }

    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let ext_l = ext.to_ascii_lowercase();
        if BLOCKED_EXTENSIONS.contains(&ext_l.as_str()) {
            return Some(format!("Reading sensitive key/certificate file '.{}' is blocked", ext_l));
        }
    }

    None
}

/// Canonicalizes `raw_path`, rejects blocked secret locations, and enforces `allowed_roots` if configured.
pub fn validate_safe_read_path(raw_path: &str, allowed_roots: &[String]) -> AppResult<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("Path cannot be empty".into()));
    }
    let path = Path::new(trimmed);
    let canonical = std::fs::canonicalize(path).map_err(|e| {
        AppError::InvalidInput(format!("Cannot access path '{}': {}", trimmed, e))
    })?;

    if let Some(reason) = is_sensitive_fs_path(&canonical) {
        return Err(AppError::PermissionDenied(reason));
    }

    let clean_roots: Vec<String> = allowed_roots
        .iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect();

    if !clean_roots.is_empty() {
        let mut inside_root = false;
        for root in &clean_roots {
            if let Ok(canon_root) = std::fs::canonicalize(root) {
                if canonical.starts_with(&canon_root) {
                    inside_root = true;
                    break;
                }
            }
        }
        if !inside_root {
            return Err(AppError::PermissionDenied(format!(
                "Path '{}' is outside your configured Allowed Folder Roots.",
                canonical.display()
            )));
        }
    }

    Ok(canonical)
}

/// Lists entries in a directory (read-only, capped at 150 items, sorted folders first).
pub fn safe_list_directory(raw_path: &str, allowed_roots: &[String]) -> AppResult<String> {
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a directory",
            canonical.display()
        )));
    }

    let read_dir = std::fs::read_dir(&canonical).map_err(|e| {
        AppError::Perception(format!("Failed to list directory '{}': {}", canonical.display(), e))
    })?;

    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut total = 0usize;

    for entry in read_dir.flatten() {
        let p = entry.path();
        if is_sensitive_fs_path(&p).is_some() {
            continue;
        }
        total += 1;
        if dirs.len() + files.len() >= MAX_DIR_ENTRIES {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                dirs.push(format!("[DIR]  {}/", name));
            } else {
                files.push(format!("[FILE] {} ({} B)", name, meta.len()));
            }
        }
    }

    dirs.sort();
    files.sort();
    let mut lines = Vec::with_capacity(dirs.len() + files.len() + 2);
    lines.push(format!("Directory: {} ({} entries)", canonical.display(), total));
    lines.extend(dirs);
    lines.extend(files);
    if total > MAX_DIR_ENTRIES {
        lines.push(format!("... ({} more entries omitted)", total - MAX_DIR_ENTRIES));
    }
    Ok(lines.join("\n"))
}

/// Reads a UTF-8 text file safely (read-only, capped at 8 KB, binary-rejected, secret-redacted).
pub fn safe_read_text_file(
    raw_path: &str,
    max_bytes: Option<usize>,
    allowed_roots: &[String],
) -> AppResult<String> {
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    if !canonical.is_file() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a regular file",
            canonical.display()
        )));
    }

    let cap = max_bytes.unwrap_or(MAX_READ_BYTES).clamp(256, MAX_READ_BYTES);
    let data = std::fs::read(&canonical).map_err(|e| {
        AppError::Perception(format!("Failed to read '{}': {}", canonical.display(), e))
    })?;

    let truncated = data.len() > cap;
    let slice = &data[..data.len().min(cap)];
    if slice.contains(&0u8) {
        return Err(AppError::InvalidInput(format!(
            "'{}' appears to be a binary file; read_text_file only reads plain text files.",
            canonical.display()
        )));
    }

    let text = String::from_utf8_lossy(slice);
    let redacted = redact_secrets(&text);
    if truncated {
        Ok(format!(
            "File: {} (showing first {} of {} bytes)\n{}",
            canonical.display(),
            slice.len(),
            data.len(),
            redacted
        ))
    } else {
        Ok(format!("File: {}\n{}", canonical.display(), redacted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn reads_allowed_workspace_files_redacts_secrets_and_blocks_sensitive_paths() {
        let dir = tempdir().unwrap();
        let root_str = dir.path().to_string_lossy().to_string();

        let safe_file = dir.path().join("notes.txt");
        std::fs::write(
            &safe_file,
            "Hello project\nOPENAI_KEY=sk-proj-abc1234567890secretvalue\n",
        )
        .unwrap();

        let env_file = dir.path().join(".env");
        std::fs::write(&env_file, "SECRET=topsecret").unwrap();

        let pem_file = dir.path().join("server.pem");
        std::fs::write(&pem_file, "PRIVATE KEY").unwrap();

        let bin_file = dir.path().join("blob.bin");
        std::fs::write(&bin_file, &[0u8, 1, 2, 3]).unwrap();

        // Directory listing hides .env and .pem automatically
        let listed = safe_list_directory(&root_str, std::slice::from_ref(&root_str)).unwrap();
        assert!(listed.contains("notes.txt"));
        assert!(!listed.contains(".env"));
        assert!(!listed.contains("server.pem"));

        // Safe text file reads cleanly and redacts embedded API keys
        let content = safe_read_text_file(
            &safe_file.to_string_lossy(),
            None,
            std::slice::from_ref(&root_str),
        )
        .unwrap();
        assert!(content.contains("Hello project"));
        assert!(!content.contains("sk-proj-abc1234567890secretvalue"));
        assert!(content.contains("[REDACTED_KEY]"));

        // Blocked sensitive files & binary files rejected
        assert!(safe_read_text_file(&env_file.to_string_lossy(), None, &[]).is_err());
        assert!(safe_read_text_file(&pem_file.to_string_lossy(), None, &[]).is_err());
        assert!(safe_read_text_file(&bin_file.to_string_lossy(), None, &[]).is_err());

        // Outside allowed_roots rejected
        let other = tempdir().unwrap();
        let outside = other.path().join("outside.txt");
        std::fs::write(&outside, "outside").unwrap();
        assert!(safe_read_text_file(
            &outside.to_string_lossy(),
            None,
            std::slice::from_ref(&root_str)
        )
        .is_err());
    }
}
