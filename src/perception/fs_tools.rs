use crate::error::{AppError, AppResult};
use crate::logging::redact_secrets;
use crate::models::FileBackupRecord;
use chrono::Utc;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_DIR_ENTRIES: usize = 150;
const MAX_READ_BYTES: usize = 8192;
const MAX_SEARCH_FILE_BYTES: usize = 256 * 1024;
const MAX_WRITE_BYTES: usize = 256 * 1024;
const MAX_COPY_BYTES: u64 = 25 * 1024 * 1024;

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

/// Canonicalizes configured allowed roots.
/// Returns `None` if no roots were configured, or `Some(canonical_roots)` when containment must be enforced.
fn resolve_canonical_roots(allowed_roots: &[String]) -> Option<Vec<PathBuf>> {
    let clean_roots: Vec<String> = allowed_roots
        .iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect();
    if clean_roots.is_empty() {
        return None;
    }
    let resolved = clean_roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .collect();
    Some(resolved)
}

fn is_within_canonical_roots(canonical: &Path, canonical_roots: &[PathBuf]) -> bool {
    canonical_roots
        .iter()
        .any(|root| canonical.starts_with(root))
}

/// Inspects a discovered directory entry without following symlinks, then canonicalizes it
/// and verifies it is non-sensitive and remains inside `canonical_roots` (if configured).
fn verify_discovered_entry(
    entry_path: &Path,
    canonical_roots: Option<&[PathBuf]>,
) -> Option<(PathBuf, std::fs::Metadata)> {
    // Reject symlinks without dereferencing them
    let sym_meta = std::fs::symlink_metadata(entry_path).ok()?;
    if sym_meta.file_type().is_symlink() {
        return None;
    }
    if is_sensitive_fs_path(entry_path).is_some() {
        return None;
    }

    // Canonicalize every discovered entry (also catches Windows NTFS junctions / reparse points)
    let canonical = std::fs::canonicalize(entry_path).ok()?;
    if is_sensitive_fs_path(&canonical).is_some() {
        return None;
    }
    if let Some(roots) = canonical_roots {
        if !is_within_canonical_roots(&canonical, roots) {
            return None;
        }
    }

    let meta = std::fs::metadata(&canonical).ok()?;
    Some((canonical, meta))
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

    if let Some(canon_roots) = resolve_canonical_roots(allowed_roots) {
        if !is_within_canonical_roots(&canonical, &canon_roots) {
            return Err(AppError::PermissionDenied(format!(
                "Path '{}' is outside your configured Allowed Folder Roots.",
                canonical.display()
            )));
        }
    }

    Ok(canonical)
}

/// Lists entries in a directory (read-only, capped at 150 items, sorted folders first).
/// Skips symlinks and canonicalizes every discovered entry to enforce root containment.
pub fn safe_list_directory(raw_path: &str, allowed_roots: &[String]) -> AppResult<String> {
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    if !canonical.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a directory",
            canonical.display()
        )));
    }

    let effective_roots: Vec<PathBuf> = resolve_canonical_roots(allowed_roots)
        .unwrap_or_else(|| vec![canonical.clone()]);

    let read_dir = std::fs::read_dir(&canonical).map_err(|e| {
        AppError::Perception(format!("Failed to list directory '{}': {}", canonical.display(), e))
    })?;

    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut total = 0usize;

    for entry in read_dir.flatten() {
        let p = entry.path();
        let Some((_canon_entry, meta)) = verify_discovered_entry(&p, Some(&effective_roots)) else {
            continue;
        };
        total += 1;
        if dirs.len() + files.len() >= MAX_DIR_ENTRIES {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if meta.is_dir() {
            dirs.push(format!("[DIR]  {}/", name));
        } else {
            files.push(format!("[FILE] {} ({} B)", name, meta.len()));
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

/// Reads at most `limit + 1` bytes from `path` using a bounded stream so large files never
/// exhaust memory. Returns `(bytes_capped_to_limit, was_truncated, optional_file_size)`.
fn read_file_bounded(path: &Path, limit: usize) -> AppResult<(Vec<u8>, bool, Option<u64>)> {
    let file = std::fs::File::open(path).map_err(|e| {
        AppError::Perception(format!("Failed to open '{}': {}", path.display(), e))
    })?;
    let total_len = file.metadata().ok().map(|m| m.len());
    let mut buf = Vec::with_capacity(limit.min(MAX_SEARCH_FILE_BYTES).saturating_add(1));
    file.take((limit as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| AppError::Perception(format!("Failed to read '{}': {}", path.display(), e)))?;
    let truncated = buf.len() > limit;
    if truncated {
        buf.truncate(limit);
    }
    Ok((buf, truncated, total_len))
}

/// Reads a UTF-8 text file safely using a bounded read (read-only, capped at 8 KB,
/// binary-rejected, secret-redacted) without loading the entire file into memory.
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
    let (data, truncated, total_len) = read_file_bounded(&canonical, cap)?;

    if data.contains(&0u8) {
        return Err(AppError::InvalidInput(format!(
            "'{}' appears to be a binary file; read_text_file only reads plain text files.",
            canonical.display()
        )));
    }

    let text = String::from_utf8_lossy(&data);
    let redacted = redact_secrets(&text);
    if truncated {
        if let Some(full_size) = total_len {
            Ok(format!(
                "File: {} (showing first {} of {} bytes)\n{}",
                canonical.display(),
                data.len(),
                full_size,
                redacted
            ))
        } else {
            Ok(format!(
                "File: {} (truncated at {} bytes)\n{}",
                canonical.display(),
                data.len(),
                redacted
            ))
        }
    } else {
        Ok(format!("File: {}\n{}", canonical.display(), redacted))
    }
}

/// Safely creates or updates a UTF-8 plain-text file strictly inside configured `allowed_roots`.
/// Requires non-empty `allowed_roots`, rejects symlinks & sensitive filenames, caps payload at 256 KiB,
/// verifies canonical parent containment, respects `overwrite`, and writes atomically.
pub fn safe_write_text_file(
    raw_path: &str,
    content: &str,
    overwrite: bool,
    allowed_roots: &[String],
) -> AppResult<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("Target file path cannot be empty".into()));
    }
    if content.len() > MAX_WRITE_BYTES {
        return Err(AppError::InvalidInput(format!(
            "File write exceeds maximum allowed size ({} > {} bytes)",
            content.len(),
            MAX_WRITE_BYTES
        )));
    }
    if content.as_bytes().contains(&0u8) {
        return Err(AppError::InvalidInput(
            "write_text_file only writes plain UTF-8 text (NUL bytes rejected)".into(),
        ));
    }

    let Some(canon_roots) = resolve_canonical_roots(allowed_roots) else {
        return Err(AppError::PermissionDenied(
            "Workspace file writing requires at least one configured Allowed Folder Root in Settings > Permissions & Safety.".into(),
        ));
    };
    if canon_roots.is_empty() {
        return Err(AppError::PermissionDenied(
            "None of your configured Allowed Folder Roots exist on disk.".into(),
        ));
    }

    let target = PathBuf::from(trimmed);
    if target.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(AppError::PermissionDenied(
            "Parent directory traversal ('..') is not allowed in write_text_file paths.".into(),
        ));
    }
    if let Some(reason) = is_sensitive_fs_path(&target) {
        return Err(AppError::PermissionDenied(reason));
    }

    let file_name = target.file_name().ok_or_else(|| {
        AppError::InvalidInput(format!("Path '{}' has no valid file name", trimmed))
    })?;
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).ok_or_else(|| {
        AppError::InvalidInput(format!(
            "Path '{}' must include a parent directory inside an Allowed Folder Root",
            trimmed
        ))
    })?;

    // Walk up to nearest existing ancestor, rejecting symlinks along the way, and verify it lives inside allowed_roots
    let mut missing_segments: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = parent.to_path_buf();
    while !probe.exists() {
        let Some(seg) = probe.file_name() else {
            return Err(AppError::PermissionDenied(format!(
                "Parent directory '{}' does not reside inside any Allowed Folder Root.",
                parent.display()
            )));
        };
        missing_segments.push(seg.to_os_string());
        let Some(next_p) = probe.parent() else {
            return Err(AppError::PermissionDenied(format!(
                "Parent directory '{}' does not reside inside any Allowed Folder Root.",
                parent.display()
            )));
        };
        probe = next_p.to_path_buf();
    }

    if let Ok(meta) = std::fs::symlink_metadata(&probe) {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Writing through a symlinked directory is blocked.".into(),
            ));
        }
    }
    let mut canon_parent = std::fs::canonicalize(&probe).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve parent '{}': {}", probe.display(), e))
    })?;
    if !is_within_canonical_roots(&canon_parent, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Target directory '{}' is outside your configured Allowed Folder Roots.",
            canon_parent.display()
        )));
    }

    // Create missing nested subdirectories strictly under verified canonical root
    for seg in missing_segments.into_iter().rev() {
        canon_parent = canon_parent.join(&seg);
        if let Some(reason) = is_sensitive_fs_path(&canon_parent) {
            return Err(AppError::PermissionDenied(reason));
        }
        std::fs::create_dir_all(&canon_parent)?;
        canon_parent = std::fs::canonicalize(&canon_parent)?;
        if !is_within_canonical_roots(&canon_parent, &canon_roots) {
            return Err(AppError::PermissionDenied(
                "Resolved target subdirectory escaped Allowed Folder Roots.".into(),
            ));
        }
    }

    let final_path = canon_parent.join(file_name);
    if let Some(reason) = is_sensitive_fs_path(&final_path) {
        return Err(AppError::PermissionDenied(reason));
    }

    if let Ok(meta) = std::fs::symlink_metadata(&final_path) {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Overwriting a symlink target is blocked.".into(),
            ));
        }
        if meta.is_dir() {
            return Err(AppError::InvalidInput(format!(
                "'{}' is an existing directory, not a file",
                final_path.display()
            )));
        }
        if !overwrite {
            return Err(AppError::InvalidInput(format!(
                "File '{}' already exists and overwrite=false. Set overwrite=true to replace it.",
                final_path.display()
            )));
        }
    }

    let tmp_name = format!(
        ".{}.skydive-tmp-{}",
        file_name.to_string_lossy(),
        uuid::Uuid::new_v4()
    );
    let tmp_path = canon_parent.join(tmp_name);
    std::fs::write(&tmp_path, content.as_bytes()).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        AppError::Perception(format!("Failed writing temp file '{}': {}", tmp_path.display(), e))
    })?;
    std::fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        AppError::Perception(format!(
            "Failed committing '{}' atomically: {}",
            final_path.display(),
            e
        ))
    })?;

    Ok(format!(
        "Wrote {} bytes to {} (overwrite={})",
        content.len(),
        final_path.display(),
        overwrite
    ))
}

/// Safely creates a directory (and missing nested parents) strictly inside configured `allowed_roots`.
/// Rejects empty roots, `..` traversal, symlinks, and sensitive path segments.
pub fn safe_create_directory(raw_path: &str, allowed_roots: &[String]) -> AppResult<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("Directory path cannot be empty".into()));
    }

    let Some(canon_roots) = resolve_canonical_roots(allowed_roots) else {
        return Err(AppError::PermissionDenied(
            "Workspace directory creation requires at least one configured Allowed Folder Root."
                .into(),
        ));
    };
    if canon_roots.is_empty() {
        return Err(AppError::PermissionDenied(
            "None of your configured Allowed Folder Roots exist on disk.".into(),
        ));
    }

    let target = PathBuf::from(trimmed);
    if target
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::PermissionDenied(
            "Parent directory traversal ('..') is not allowed in create_directory paths.".into(),
        ));
    }
    if let Some(reason) = is_sensitive_fs_path(&target) {
        return Err(AppError::PermissionDenied(reason));
    }

    let mut missing_segments: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = target.clone();
    while !probe.exists() {
        let Some(seg) = probe.file_name() else {
            return Err(AppError::PermissionDenied(format!(
                "Directory '{}' does not reside inside any Allowed Folder Root.",
                target.display()
            )));
        };
        missing_segments.push(seg.to_os_string());
        let Some(next_p) = probe.parent() else {
            return Err(AppError::PermissionDenied(format!(
                "Directory '{}' does not reside inside any Allowed Folder Root.",
                target.display()
            )));
        };
        probe = next_p.to_path_buf();
    }

    if let Ok(meta) = std::fs::symlink_metadata(&probe) {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Creating directories through a symlink is blocked.".into(),
            ));
        }
    }
    let mut canon_cur = std::fs::canonicalize(&probe).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve ancestor '{}': {}", probe.display(), e))
    })?;
    if !is_within_canonical_roots(&canon_cur, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Target directory '{}' is outside your configured Allowed Folder Roots.",
            canon_cur.display()
        )));
    }

    for seg in missing_segments.into_iter().rev() {
        canon_cur = canon_cur.join(&seg);
        if let Some(reason) = is_sensitive_fs_path(&canon_cur) {
            return Err(AppError::PermissionDenied(reason));
        }
        std::fs::create_dir_all(&canon_cur)?;
        canon_cur = std::fs::canonicalize(&canon_cur)?;
        if !is_within_canonical_roots(&canon_cur, &canon_roots) {
            return Err(AppError::PermissionDenied(
                "Resolved directory escaped Allowed Folder Roots.".into(),
            ));
        }
    }

    Ok(format!("Ensured directory exists: {}", canon_cur.display()))
}

/// Safely appends UTF-8 text to a file strictly inside configured `allowed_roots`.
/// Enforces 256 KiB total file cap, rejects symlinks, NUL bytes, and sensitive filenames.
pub fn safe_append_text_file(
    raw_path: &str,
    content: &str,
    allowed_roots: &[String],
) -> AppResult<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("Target file path cannot be empty".into()));
    }
    if content.as_bytes().contains(&0u8) {
        return Err(AppError::InvalidInput(
            "append_text_file only appends plain UTF-8 text (NUL bytes rejected)".into(),
        ));
    }
    if content.len() > MAX_WRITE_BYTES {
        return Err(AppError::InvalidInput(format!(
            "Append payload exceeds maximum allowed size ({} > {} bytes)",
            content.len(),
            MAX_WRITE_BYTES
        )));
    }

    let target = PathBuf::from(trimmed);
    if !target.exists() {
        return safe_write_text_file(raw_path, content, false, allowed_roots);
    }

    let Some(canon_roots) = resolve_canonical_roots(allowed_roots) else {
        return Err(AppError::PermissionDenied(
            "Workspace file appending requires at least one configured Allowed Folder Root.".into(),
        ));
    };
    if let Ok(sym_meta) = std::fs::symlink_metadata(&target) {
        if sym_meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Appending to a symlink target is blocked.".into(),
            ));
        }
    }

    let canonical = std::fs::canonicalize(&target).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve '{}': {}", trimmed, e))
    })?;
    if let Some(reason) = is_sensitive_fs_path(&canonical) {
        return Err(AppError::PermissionDenied(reason));
    }
    if !is_within_canonical_roots(&canonical, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Target file '{}' is outside your configured Allowed Folder Roots.",
            canonical.display()
        )));
    }
    let meta = std::fs::metadata(&canonical)?;
    if !meta.is_file() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a regular file",
            canonical.display()
        )));
    }
    let new_total = (meta.len() as usize).saturating_add(content.len());
    if new_total > MAX_WRITE_BYTES {
        return Err(AppError::InvalidInput(format!(
            "Appending {} bytes would exceed the {} byte file limit for '{}'",
            content.len(),
            MAX_WRITE_BYTES,
            canonical.display()
        )));
    }

    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&canonical)
        .map_err(|e| AppError::Perception(format!("Failed opening '{}' for append: {}", canonical.display(), e)))?;
    f.write_all(content.as_bytes())
        .map_err(|e| AppError::Perception(format!("Failed appending to '{}': {}", canonical.display(), e)))?;

    Ok(format!(
        "Appended {} bytes to {} (total {} bytes)",
        content.len(),
        canonical.display(),
        new_total
    ))
}

const SKIP_SEARCH_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
    ".venv",
    "venv",
    ".next",
];

/// Performs a read-only recursive case-insensitive text search across plain-text workspace files.
/// Strictly avoids following symlinks, canonicalizes every discovered entry, verifies containment
/// inside allowed roots, enforces sensitive-path blocks, rejects binaries, and redacts secrets.
pub fn safe_search_in_files(
    raw_path: &str,
    query: &str,
    max_results: Option<usize>,
    allowed_roots: &[String],
) -> AppResult<String> {
    let q = query.trim();
    if q.is_empty() {
        return Err(AppError::InvalidInput("Search query cannot be empty".into()));
    }
    let q_lower = q.to_ascii_lowercase();
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    let effective_roots: Vec<PathBuf> = resolve_canonical_roots(allowed_roots)
        .unwrap_or_else(|| vec![canonical.clone()]);
    let cap = max_results.unwrap_or(40).clamp(1, 60);

    let mut stack: Vec<(PathBuf, usize)> = vec![(canonical.clone(), 0)];
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut visited_files = 0usize;
    let mut matches: Vec<String> = Vec::new();

    while let Some((curr, depth)) = stack.pop() {
        if matches.len() >= cap || visited_files >= 500 {
            break;
        }
        if is_sensitive_fs_path(&curr).is_some() || !is_within_canonical_roots(&curr, &effective_roots) {
            continue;
        }

        let Ok(curr_meta) = std::fs::symlink_metadata(&curr) else {
            continue;
        };
        if curr_meta.file_type().is_symlink() {
            continue;
        }

        if curr_meta.is_file() {
            visited_files += 1;
            if curr_meta.len() > MAX_SEARCH_FILE_BYTES as u64 {
                continue;
            }
            let Ok((bytes, exceeded, _)) = read_file_bounded(&curr, MAX_SEARCH_FILE_BYTES) else {
                continue;
            };
            if exceeded || bytes.contains(&0u8) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let rel = curr
                .strip_prefix(&canonical)
                .ok()
                .and_then(|p| {
                    let s = p.to_string_lossy().to_string();
                    if s.is_empty() { None } else { Some(s) }
                })
                .unwrap_or_else(|| {
                    curr.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| curr.display().to_string())
                });

            for (idx, line) in text.lines().enumerate() {
                if line.to_ascii_lowercase().contains(&q_lower) {
                    let safe_line: String = redact_secrets(line.trim()).chars().take(180).collect();
                    matches.push(format!("{}:{}: {}", rel, idx + 1, safe_line));
                    if matches.len() >= cap {
                        break;
                    }
                }
            }
        } else if curr_meta.is_dir() && depth < 6 {
            if !visited_dirs.insert(curr.clone()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&curr) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                let name_l = entry.file_name().to_string_lossy().to_ascii_lowercase();
                let Some((canon_entry, entry_meta)) =
                    verify_discovered_entry(&p, Some(&effective_roots))
                else {
                    continue;
                };
                if entry_meta.is_dir() && SKIP_SEARCH_DIRS.contains(&name_l.as_str()) {
                    continue;
                }
                stack.push((canon_entry, depth + 1));
            }
        }
    }

    if matches.is_empty() {
        Ok(format!(
            "No matches for \"{}\" in {} ({} file(s) scanned)",
            q,
            canonical.display(),
            visited_files
        ))
    } else {
        Ok(format!(
            "Found {} match(es) for \"{}\" in {}:\n{}",
            matches.len(),
            q,
            canonical.display(),
            matches.join("\n")
        ))
    }
}

/// Case-insensitive glob matcher supporting `*` and `?` wildcards (falls back to substring if no wildcard).
pub fn matches_filename_pattern(filename: &str, pattern: &str) -> bool {
    let f = filename.to_ascii_lowercase();
    let p = pattern.trim().to_ascii_lowercase();
    if p.is_empty() {
        return true;
    }
    if !p.contains('*') && !p.contains('?') {
        return f.contains(&p);
    }
    let fb: Vec<char> = f.chars().collect();
    let pb: Vec<char> = p.chars().collect();
    let (mut fi, mut pi) = (0usize, 0usize);
    let (mut star_pi, mut match_fi) = (None, 0usize);
    while fi < fb.len() {
        if pi < pb.len() && (pb[pi] == '?' || pb[pi] == fb[fi]) {
            fi += 1;
            pi += 1;
        } else if pi < pb.len() && pb[pi] == '*' {
            star_pi = Some(pi);
            match_fi = fi;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            match_fi += 1;
            fi = match_fi;
        } else {
            return false;
        }
    }
    while pi < pb.len() && pb[pi] == '*' {
        pi += 1;
    }
    pi == pb.len()
}

/// Read-only recursive file discovery inside a workspace folder, filtering by optional filename pattern
/// (`*.pdf`, `report*`, substring) and/or extension (`png`, `.md`). Symlink-safe & root-contained.
pub fn safe_find_files(
    raw_path: &str,
    pattern: Option<&str>,
    extension: Option<&str>,
    max_results: Option<usize>,
    allowed_roots: &[String],
) -> AppResult<String> {
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    let effective_roots: Vec<PathBuf> =
        resolve_canonical_roots(allowed_roots).unwrap_or_else(|| vec![canonical.clone()]);
    let cap = max_results.unwrap_or(80).clamp(1, 150);
    let norm_ext = extension
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty());
    let norm_pat = pattern.map(str::trim).filter(|p| !p.is_empty());

    let mut stack: Vec<(PathBuf, usize)> = vec![(canonical.clone(), 0)];
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut visited_entries = 0usize;
    let mut hits: Vec<String> = Vec::new();

    while let Some((curr, depth)) = stack.pop() {
        if hits.len() >= cap || visited_entries >= 2000 {
            break;
        }
        if is_sensitive_fs_path(&curr).is_some()
            || !is_within_canonical_roots(&curr, &effective_roots)
        {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&curr) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            visited_entries += 1;
            let fname = curr
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if let Some(ref want_ext) = norm_ext {
                let got = curr
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if &got != want_ext {
                    continue;
                }
            }
            if let Some(pat) = norm_pat {
                if !matches_filename_pattern(&fname, pat) {
                    continue;
                }
            }
            let rel = curr
                .strip_prefix(&canonical)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| fname.clone());
            hits.push(format!("[FILE] {} ({} bytes)", rel, meta.len()));
        } else if meta.is_dir() && depth < 6 {
            if !visited_dirs.insert(curr.clone()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&curr) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                let name_l = entry.file_name().to_string_lossy().to_ascii_lowercase();
                let Some((canon_entry, entry_meta)) =
                    verify_discovered_entry(&p, Some(&effective_roots))
                else {
                    continue;
                };
                if entry_meta.is_dir() && SKIP_SEARCH_DIRS.contains(&name_l.as_str()) {
                    continue;
                }
                stack.push((canon_entry, depth + 1));
            }
        }
    }

    hits.sort();
    if hits.is_empty() {
        Ok(format!(
            "No matching files found in {} ({} file(s) scanned)",
            canonical.display(),
            visited_entries
        ))
    } else {
        Ok(format!(
            "Found {} file(s) in {}:\n{}",
            hits.len(),
            canonical.display(),
            hits.join("\n")
        ))
    }
}

/// Completes a move/rename into `final_dst`, replacing an existing destination file (already
/// validated by the caller: regular file, non-symlink, `overwrite=true`) transactionally.
///
/// The previous destination is first staged to a unique sibling backup path, never deleted up
/// front. Only after the real rename succeeds is the backup removed; if the rename fails (for
/// example EXDEV when moving across filesystems/volumes) the backup is renamed back so the
/// existing destination survives the failure. `rename_fn` is injected so tests can simulate a
/// failing move deterministically.
fn replace_destination_with_backup<F>(
    canon_src: &Path,
    final_dst: &Path,
    rename_fn: F,
) -> AppResult<String>
where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    let mut backup_path: Option<PathBuf> = None;
    if std::fs::symlink_metadata(final_dst).is_ok() {
        let parent = final_dst.parent().ok_or_else(|| {
            AppError::InvalidInput(format!(
                "Destination '{}' has no parent directory for overwrite staging",
                final_dst.display()
            ))
        })?;
        let base_name: String = final_dst
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "target".into())
            .chars()
            .take(64)
            .collect();
        let backup = parent.join(format!(
            ".{}.skydive-move-backup-{}",
            base_name,
            uuid::Uuid::new_v4()
        ));
        std::fs::rename(final_dst, &backup).map_err(|e| {
            AppError::Perception(format!(
                "Failed to stage existing destination '{}' before overwrite (original left untouched): {}",
                final_dst.display(),
                e
            ))
        })?;
        backup_path = Some(backup);
    }

    match rename_fn(canon_src, final_dst) {
        Ok(()) => {
            if let Some(backup) = backup_path {
                if let Err(e) = std::fs::remove_file(&backup) {
                    return Ok(format!(
                        "Moved {} -> {} (warning: could not remove overwrite backup '{}': {})",
                        canon_src.display(),
                        final_dst.display(),
                        backup.display(),
                        e
                    ));
                }
            }
            Ok(format!(
                "Moved {} -> {}",
                canon_src.display(),
                final_dst.display()
            ))
        }
        Err(move_err) => {
            let move_msg = format!(
                "Failed moving '{}' to '{}': {}",
                canon_src.display(),
                final_dst.display(),
                move_err
            );
            match backup_path {
                Some(backup) => match std::fs::rename(&backup, final_dst) {
                    Ok(()) => Err(AppError::Perception(format!(
                        "{}; previous destination was restored from backup",
                        move_msg
                    ))),
                    Err(rollback_err) => Err(AppError::Perception(format!(
                        "{}; rollback also failed ({}): previous destination is preserved at backup path '{}'",
                        move_msg,
                        rollback_err,
                        backup.display()
                    ))),
                },
                None => Err(AppError::Perception(move_msg)),
            }
        }
    }
}

/// Safely moves or renames a file or directory strictly within configured `allowed_roots`.
/// Rejects symlinks, `..` traversal, sensitive paths, moving an allowed root itself, and overwrites unless requested.
pub fn safe_move_or_rename_path(
    raw_from: &str,
    raw_to: &str,
    overwrite: bool,
    allowed_roots: &[String],
) -> AppResult<String> {
    let from_s = raw_from.trim();
    let to_s = raw_to.trim();
    if from_s.is_empty() || to_s.is_empty() {
        return Err(AppError::InvalidInput(
            "move_or_rename_path requires non-empty source and destination paths".into(),
        ));
    }

    let Some(canon_roots) = resolve_canonical_roots(allowed_roots) else {
        return Err(AppError::PermissionDenied(
            "Workspace move/rename requires at least one configured Allowed Folder Root.".into(),
        ));
    };
    if canon_roots.is_empty() {
        return Err(AppError::PermissionDenied(
            "None of your configured Allowed Folder Roots exist on disk.".into(),
        ));
    }

    let src = PathBuf::from(from_s);
    let dst = PathBuf::from(to_s);
    for p in [&src, &dst] {
        if p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(AppError::PermissionDenied(
                "Parent directory traversal ('..') is not allowed in move_or_rename_path.".into(),
            ));
        }
        if let Some(reason) = is_sensitive_fs_path(p) {
            return Err(AppError::PermissionDenied(reason));
        }
    }

    let src_sym = std::fs::symlink_metadata(&src).map_err(|e| {
        AppError::InvalidInput(format!("Source path '{}' not found: {}", from_s, e))
    })?;
    if src_sym.file_type().is_symlink() {
        return Err(AppError::PermissionDenied(
            "Moving or renaming a symlink source is blocked.".into(),
        ));
    }

    let canon_src = std::fs::canonicalize(&src).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve source '{}': {}", from_s, e))
    })?;
    if let Some(reason) = is_sensitive_fs_path(&canon_src) {
        return Err(AppError::PermissionDenied(reason));
    }
    if !is_within_canonical_roots(&canon_src, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Source '{}' is outside your configured Allowed Folder Roots.",
            canon_src.display()
        )));
    }
    if canon_roots.iter().any(|r| r == &canon_src) {
        return Err(AppError::PermissionDenied(
            "Refusing to move or rename a configured Allowed Folder Root itself.".into(),
        ));
    }

    let dst_name = dst.file_name().ok_or_else(|| {
        AppError::InvalidInput(format!("Destination '{}' has no file or folder name", to_s))
    })?;
    let dst_parent = dst.parent().ok_or_else(|| {
        AppError::InvalidInput(format!(
            "Destination '{}' must include a parent directory inside Allowed Folder Roots",
            to_s
        ))
    })?;

    let mut missing_segments: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = dst_parent.to_path_buf();
    while !probe.exists() {
        let Some(seg) = probe.file_name() else {
            return Err(AppError::PermissionDenied(format!(
                "Destination parent '{}' does not reside inside any Allowed Folder Root.",
                dst_parent.display()
            )));
        };
        missing_segments.push(seg.to_os_string());
        let Some(next_p) = probe.parent() else {
            return Err(AppError::PermissionDenied(format!(
                "Destination parent '{}' does not reside inside any Allowed Folder Root.",
                dst_parent.display()
            )));
        };
        probe = next_p.to_path_buf();
    }

    if let Ok(meta) = std::fs::symlink_metadata(&probe) {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Moving into a symlinked directory is blocked.".into(),
            ));
        }
    }
    let mut canon_dst_parent = std::fs::canonicalize(&probe).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve destination parent '{}': {}", probe.display(), e))
    })?;
    if !is_within_canonical_roots(&canon_dst_parent, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Destination directory '{}' is outside your configured Allowed Folder Roots.",
            canon_dst_parent.display()
        )));
    }

    for seg in missing_segments.into_iter().rev() {
        canon_dst_parent = canon_dst_parent.join(&seg);
        if let Some(reason) = is_sensitive_fs_path(&canon_dst_parent) {
            return Err(AppError::PermissionDenied(reason));
        }
        std::fs::create_dir_all(&canon_dst_parent)?;
        canon_dst_parent = std::fs::canonicalize(&canon_dst_parent)?;
        if !is_within_canonical_roots(&canon_dst_parent, &canon_roots) {
            return Err(AppError::PermissionDenied(
                "Resolved destination subdirectory escaped Allowed Folder Roots.".into(),
            ));
        }
    }

    let final_dst = canon_dst_parent.join(dst_name);
    if let Some(reason) = is_sensitive_fs_path(&final_dst) {
        return Err(AppError::PermissionDenied(reason));
    }

    let dst_meta = std::fs::symlink_metadata(&final_dst).ok();
    if let Some(meta) = &dst_meta {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Overwriting a symlink destination is blocked.".into(),
            ));
        }
    }

    // Same-path guard (matching `safe_copy_file`): resolving an existing destination catches
    // direct self-moves as well as alternative spellings and case-insensitive filesystems,
    // where the destination canonicalizes to the source. Must run before any overwrite/delete
    // logic so the source can never be removed out from under itself.
    let destination_is_source = final_dst == canon_src
        || dst_meta.as_ref().is_some_and(|meta| {
            !meta.is_dir()
                && std::fs::canonicalize(&final_dst)
                    .map(|canon_dst| canon_dst == canon_src)
                    .unwrap_or(false)
        });
    if destination_is_source {
        return Err(AppError::InvalidInput(
            "Source and destination refer to the exact same file".into(),
        ));
    }

    if let Some(meta) = &dst_meta {
        if !overwrite {
            return Err(AppError::InvalidInput(format!(
                "Destination '{}' already exists and overwrite=false.",
                final_dst.display()
            )));
        }
        if meta.is_dir() {
            return Err(AppError::InvalidInput(format!(
                "Refusing to overwrite existing directory '{}'.",
                final_dst.display()
            )));
        }
    }

    replace_destination_with_backup(&canon_src, &final_dst, |from, to| {
        std::fs::rename(from, to)
    })
}

/// Returns read-only metadata for a file or directory (type, size, modified UTC timestamp,
/// read-only flag, and line count for small plain-text files). Enforces allowed roots & sensitive blocks.
pub fn safe_file_info(raw_path: &str, allowed_roots: &[String]) -> AppResult<String> {
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    let meta = std::fs::metadata(&canonical)?;
    let kind = if meta.is_dir() {
        "directory"
    } else if meta.is_file() {
        "file"
    } else {
        "other"
    };
    let modified = meta
        .modified()
        .ok()
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
        .unwrap_or_else(|| "unknown".into());
    let readonly = meta.permissions().readonly();

    let mut lines = vec![
        format!("Path      : {}", canonical.display()),
        format!("Type      : {}", kind),
        format!("Size      : {} bytes", meta.len()),
        format!("Modified  : {}", modified),
        format!("Read-Only : {}", readonly),
    ];

    if meta.is_file() && meta.len() <= MAX_SEARCH_FILE_BYTES as u64 {
        if let Ok((bytes, exceeded, _)) = read_file_bounded(&canonical, MAX_SEARCH_FILE_BYTES) {
            if !exceeded && !bytes.contains(&0u8) {
                let text = String::from_utf8_lossy(&bytes);
                lines.push(format!("Lines     : {}", text.lines().count()));
            }
        }
    } else if meta.is_dir() {
        if let Ok(rd) = std::fs::read_dir(&canonical) {
            let count = rd.flatten().take(MAX_DIR_ENTRIES + 1).count();
            let count_str = if count > MAX_DIR_ENTRIES {
                format!("{}+", MAX_DIR_ENTRIES)
            } else {
                count.to_string()
            };
            lines.push(format!("Entries   : {}", count_str));
        }
    }

    Ok(lines.join("\n"))
}

/// Safely copies a regular file strictly inside configured `allowed_roots` (up to 25 MiB).
/// Rejects symlinks, `..` traversal, directories, sensitive paths, and accidental overwrites.
pub fn safe_copy_file(
    raw_from: &str,
    raw_to: &str,
    overwrite: bool,
    allowed_roots: &[String],
) -> AppResult<String> {
    let from_s = raw_from.trim();
    let to_s = raw_to.trim();
    if from_s.is_empty() || to_s.is_empty() {
        return Err(AppError::InvalidInput(
            "copy_file requires non-empty source and destination paths".into(),
        ));
    }

    let Some(canon_roots) = resolve_canonical_roots(allowed_roots) else {
        return Err(AppError::PermissionDenied(
            "Workspace file copying requires at least one configured Allowed Folder Root.".into(),
        ));
    };
    if canon_roots.is_empty() {
        return Err(AppError::PermissionDenied(
            "None of your configured Allowed Folder Roots exist on disk.".into(),
        ));
    }

    let src = PathBuf::from(from_s);
    let dst = PathBuf::from(to_s);
    for p in [&src, &dst] {
        if p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(AppError::PermissionDenied(
                "Parent directory traversal ('..') is not allowed in copy_file paths.".into(),
            ));
        }
        if let Some(reason) = is_sensitive_fs_path(p) {
            return Err(AppError::PermissionDenied(reason));
        }
    }

    let src_sym = std::fs::symlink_metadata(&src).map_err(|e| {
        AppError::InvalidInput(format!("Source file '{}' not found: {}", from_s, e))
    })?;
    if src_sym.file_type().is_symlink() {
        return Err(AppError::PermissionDenied(
            "Copying a symlink source is blocked.".into(),
        ));
    }
    if !src_sym.is_file() {
        return Err(AppError::InvalidInput(format!(
            "Source '{}' is not a regular file (copy_file supports regular files only).",
            from_s
        )));
    }
    if src_sym.len() > MAX_COPY_BYTES {
        return Err(AppError::InvalidInput(format!(
            "Source file '{}' exceeds the {} MiB copy limit.",
            from_s,
            MAX_COPY_BYTES / (1024 * 1024)
        )));
    }

    let canon_src = std::fs::canonicalize(&src).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve source '{}': {}", from_s, e))
    })?;
    if let Some(reason) = is_sensitive_fs_path(&canon_src) {
        return Err(AppError::PermissionDenied(reason));
    }
    if !is_within_canonical_roots(&canon_src, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Source '{}' is outside your configured Allowed Folder Roots.",
            canon_src.display()
        )));
    }

    let dst_name = dst.file_name().ok_or_else(|| {
        AppError::InvalidInput(format!("Destination '{}' has no filename", to_s))
    })?;
    let dst_parent = dst.parent().ok_or_else(|| {
        AppError::InvalidInput(format!(
            "Destination '{}' must include a parent directory inside Allowed Folder Roots",
            to_s
        ))
    })?;

    let mut missing_segments: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = dst_parent.to_path_buf();
    while !probe.exists() {
        let Some(seg) = probe.file_name() else {
            return Err(AppError::PermissionDenied(format!(
                "Destination parent '{}' does not reside inside any Allowed Folder Root.",
                dst_parent.display()
            )));
        };
        missing_segments.push(seg.to_os_string());
        let Some(next_p) = probe.parent() else {
            return Err(AppError::PermissionDenied(format!(
                "Destination parent '{}' does not reside inside any Allowed Folder Root.",
                dst_parent.display()
            )));
        };
        probe = next_p.to_path_buf();
    }

    if let Ok(meta) = std::fs::symlink_metadata(&probe) {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Copying into a symlinked directory is blocked.".into(),
            ));
        }
    }
    let mut canon_dst_parent = std::fs::canonicalize(&probe).map_err(|e| {
        AppError::InvalidInput(format!("Cannot resolve destination parent '{}': {}", probe.display(), e))
    })?;
    if !is_within_canonical_roots(&canon_dst_parent, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Destination directory '{}' is outside your configured Allowed Folder Roots.",
            canon_dst_parent.display()
        )));
    }

    for seg in missing_segments.into_iter().rev() {
        canon_dst_parent = canon_dst_parent.join(&seg);
        if let Some(reason) = is_sensitive_fs_path(&canon_dst_parent) {
            return Err(AppError::PermissionDenied(reason));
        }
        std::fs::create_dir_all(&canon_dst_parent)?;
        canon_dst_parent = std::fs::canonicalize(&canon_dst_parent)?;
        if !is_within_canonical_roots(&canon_dst_parent, &canon_roots) {
            return Err(AppError::PermissionDenied(
                "Resolved destination subdirectory escaped Allowed Folder Roots.".into(),
            ));
        }
    }

    let final_dst = canon_dst_parent.join(dst_name);
    if let Some(reason) = is_sensitive_fs_path(&final_dst) {
        return Err(AppError::PermissionDenied(reason));
    }
    if final_dst == canon_src {
        return Err(AppError::InvalidInput(
            "Source and destination refer to the exact same file".into(),
        ));
    }
    if let Ok(meta) = std::fs::symlink_metadata(&final_dst) {
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Overwriting a symlink destination is blocked.".into(),
            ));
        }
        if meta.is_dir() {
            return Err(AppError::InvalidInput(format!(
                "Destination '{}' is an existing directory, not a file.",
                final_dst.display()
            )));
        }
        if !overwrite {
            return Err(AppError::InvalidInput(format!(
                "Destination '{}' already exists and overwrite=false.",
                final_dst.display()
            )));
        }
    }

    let copied = std::fs::copy(&canon_src, &final_dst).map_err(|e| {
        AppError::Perception(format!(
            "Failed copying '{}' to '{}': {}",
            canon_src.display(),
            final_dst.display(),
            e
        ))
    })?;

    Ok(format!(
        "Copied {} bytes: {} -> {}",
        copied,
        canon_src.display(),
        final_dst.display()
    ))
}

/// Returns the default local directory for automatic pre-mutation workspace file backups.
pub fn default_backups_dir() -> PathBuf {
    crate::cli::default_app_data_dir().join("backups")
}

/// Creates a local recoverable snapshot of an existing regular file (<= 25 MiB, non-symlink)
/// inside `backup_dir` before an agent mutation or archive-delete.
pub fn create_file_backup_snapshot(
    original_path: &Path,
    backup_dir: &Path,
    operation: &str,
    session_id: Option<&str>,
) -> AppResult<FileBackupRecord> {
    let sym_meta = std::fs::symlink_metadata(original_path).map_err(|e| {
        AppError::InvalidInput(format!(
            "Cannot snapshot '{}': {}",
            original_path.display(),
            e
        ))
    })?;
    if sym_meta.file_type().is_symlink() {
        return Err(AppError::PermissionDenied(
            "Snapshotting a symlink target is blocked.".into(),
        ));
    }
    if !sym_meta.is_file() {
        return Err(AppError::InvalidInput(format!(
            "Backup snapshot requires a regular file ('{}').",
            original_path.display()
        )));
    }
    if sym_meta.len() > MAX_COPY_BYTES {
        return Err(AppError::InvalidInput(format!(
            "File '{}' exceeds the {} MiB backup snapshot cap.",
            original_path.display(),
            MAX_COPY_BYTES / (1024 * 1024)
        )));
    }
    let canon_orig = std::fs::canonicalize(original_path)?;
    if let Some(reason) = is_sensitive_fs_path(&canon_orig) {
        return Err(AppError::PermissionDenied(reason));
    }

    std::fs::create_dir_all(backup_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(backup_dir, std::fs::Permissions::from_mode(0o700));
    }

    let id = uuid::Uuid::new_v4().to_string();
    let safe_name: String = canon_orig
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    let backup_path = backup_dir.join(format!("{}-{}.bak", id, safe_name));
    let copied = std::fs::copy(&canon_orig, &backup_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&backup_path, std::fs::Permissions::from_mode(0o600));
    }

    Ok(FileBackupRecord {
        id,
        session_id: session_id.map(String::from),
        operation: operation.to_string(),
        original_path: canon_orig.display().to_string(),
        backup_path: backup_path.display().to_string(),
        byte_size: copied,
        restored: false,
        created_at: Utc::now(),
    })
}

/// Restores a previously captured `FileBackupRecord` atomically back to its original path.
/// Enforces sensitive-path blocks, symlink checks, and allowed-root containment when configured.
pub fn safe_restore_file_backup(
    record: &FileBackupRecord,
    allowed_roots: &[String],
) -> AppResult<String> {
    let bak = PathBuf::from(&record.backup_path);
    let bak_meta = std::fs::symlink_metadata(&bak).map_err(|e| {
        AppError::InvalidInput(format!(
            "Backup snapshot file '{}' is missing: {}",
            bak.display(),
            e
        ))
    })?;
    if bak_meta.file_type().is_symlink() || !bak_meta.is_file() {
        return Err(AppError::PermissionDenied(
            "Invalid backup snapshot source.".into(),
        ));
    }

    let orig = PathBuf::from(&record.original_path);
    if orig
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::PermissionDenied(
            "Parent directory traversal ('..') is blocked in restore target.".into(),
        ));
    }
    if let Some(reason) = is_sensitive_fs_path(&orig) {
        return Err(AppError::PermissionDenied(reason));
    }

    let parent = orig.parent().ok_or_else(|| {
        AppError::InvalidInput("Backup record has no parent directory".into())
    })?;
    std::fs::create_dir_all(parent)?;
    let canon_parent = std::fs::canonicalize(parent)?;
    if let Some(canon_roots) = resolve_canonical_roots(allowed_roots) {
        if !canon_roots.is_empty() && !is_within_canonical_roots(&canon_parent, &canon_roots) {
            return Err(AppError::PermissionDenied(format!(
                "Restore target directory '{}' is outside your configured Allowed Folder Roots.",
                canon_parent.display()
            )));
        }
    }

    let fname = orig
        .file_name()
        .ok_or_else(|| AppError::InvalidInput("Backup record has no filename".into()))?;
    let final_target = canon_parent.join(fname);
    if let Ok(m) = std::fs::symlink_metadata(&final_target) {
        if m.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(
                "Restoring over a symlink target is blocked.".into(),
            ));
        }
        if m.is_dir() {
            return Err(AppError::InvalidInput(format!(
                "Cannot restore file over existing directory '{}'.",
                final_target.display()
            )));
        }
    }

    let tmp = canon_parent.join(format!(
        ".{}.skydive-restore-{}",
        fname.to_string_lossy(),
        uuid::Uuid::new_v4()
    ));
    let bytes = std::fs::copy(&bak, &tmp)?;
    std::fs::rename(&tmp, &final_target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        AppError::Perception(format!(
            "Failed committing restored file '{}': {}",
            final_target.display(),
            e
        ))
    })?;

    Ok(format!(
        "Restored {} bytes -> {}",
        bytes,
        final_target.display()
    ))
}

/// Safely removes a workspace file ONLY AFTER storing a recoverable backup snapshot in `backup_dir`.
/// Strictly enforces configured Allowed Folder Roots, rejects symlinks, directories, `..`, and sensitive files.
pub fn safe_archive_delete_file(
    raw_path: &str,
    allowed_roots: &[String],
    backup_dir: &Path,
    session_id: Option<&str>,
) -> AppResult<(String, FileBackupRecord)> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "archive_delete_file requires a non-empty file path".into(),
        ));
    }

    let Some(canon_roots) = resolve_canonical_roots(allowed_roots) else {
        return Err(AppError::PermissionDenied(
            "Workspace file deletion requires at least one configured Allowed Folder Root.".into(),
        ));
    };
    if canon_roots.is_empty() {
        return Err(AppError::PermissionDenied(
            "None of your configured Allowed Folder Roots exist on disk.".into(),
        ));
    }

    let target = PathBuf::from(trimmed);
    if target
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::PermissionDenied(
            "Parent directory traversal ('..') is not allowed in archive_delete_file.".into(),
        ));
    }
    if let Some(reason) = is_sensitive_fs_path(&target) {
        return Err(AppError::PermissionDenied(reason));
    }

    let sym = std::fs::symlink_metadata(&target).map_err(|e| {
        AppError::InvalidInput(format!("Target file '{}' not found: {}", trimmed, e))
    })?;
    if sym.file_type().is_symlink() {
        return Err(AppError::PermissionDenied(
            "Deleting a symlink target is blocked.".into(),
        ));
    }
    if !sym.is_file() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a regular file (directories cannot be deleted with archive_delete_file).",
            trimmed
        )));
    }

    let canon = std::fs::canonicalize(&target)?;
    if let Some(reason) = is_sensitive_fs_path(&canon) {
        return Err(AppError::PermissionDenied(reason));
    }
    if !is_within_canonical_roots(&canon, &canon_roots) {
        return Err(AppError::PermissionDenied(format!(
            "Target '{}' is outside your configured Allowed Folder Roots.",
            canon.display()
        )));
    }

    // Snapshot FIRST — never unlink without a committed recoverable backup
    let record = create_file_backup_snapshot(&canon, backup_dir, "archive_delete_file", session_id)?;
    std::fs::remove_file(&canon)?;

    Ok((
        format!(
            "Archived & removed {} (recoverable backup id={})",
            canon.display(),
            &record.id[..8]
        ),
        record,
    ))
}

/// Pure-Rust FIPS 180-4 SHA-256 incremental hasher (zero external crate overhead).
struct Sha256State {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256State {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in self.h.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    fn update(&mut self, data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        let mut idx = 0usize;
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            idx += take;
            if self.buf_len == 64 {
                let blk = self.buf;
                self.compress(&blk);
                self.buf_len = 0;
            }
        }
        while idx + 64 <= data.len() {
            let mut blk = [0u8; 64];
            blk.copy_from_slice(&data[idx..idx + 64]);
            self.compress(&blk);
            idx += 64;
        }
        if idx < data.len() {
            let rem = data.len() - idx;
            self.buf[..rem].copy_from_slice(&data[idx..]);
            self.buf_len = rem;
        }
    }

    fn finalize_hex(mut self) -> String {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let blk = self.buf;
            self.compress(&blk);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&self.total_bits.to_be_bytes());
        let blk = self.buf;
        self.compress(&blk);
        let mut hex = String::with_capacity(64);
        for word in self.h {
            hex.push_str(&format!("{:08x}", word));
        }
        hex
    }
}

pub fn sha256_hex_bytes(data: &[u8]) -> String {
    let mut st = Sha256State::new();
    st.update(data);
    st.finalize_hex()
}

/// Computes a streaming SHA-256 hex digest of a regular workspace file (up to 50 MiB).
/// Strictly enforces symlink safety, allowed roots, and sensitive-path blocks.
pub fn safe_file_checksum(raw_path: &str, allowed_roots: &[String]) -> AppResult<String> {
    let canonical = validate_safe_read_path(raw_path, allowed_roots)?;
    let meta = std::fs::metadata(&canonical)?;
    if !meta.is_file() {
        return Err(AppError::InvalidInput(format!(
            "'{}' is not a regular file",
            canonical.display()
        )));
    }
    const MAX_HASH_BYTES: u64 = 50 * 1024 * 1024;
    if meta.len() > MAX_HASH_BYTES {
        return Err(AppError::InvalidInput(format!(
            "File '{}' exceeds the 50 MiB checksum cap ({} bytes)",
            canonical.display(),
            meta.len()
        )));
    }
    let mut file = std::fs::File::open(&canonical)?;
    let mut st = Sha256State::new();
    let mut chunk = [0u8; 16_384];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        st.update(&chunk[..n]);
    }
    Ok(format!(
        "SHA-256: {}  ({} bytes)  {}",
        st.finalize_hex(),
        meta.len(),
        canonical.display()
    ))
}

/// Produces a concise secret-redacted line diff between two plain-text strings.
pub fn build_redacted_line_diff(label_a: &str, text_a: &str, label_b: &str, text_b: &str) -> String {
    let lines_a: Vec<&str> = text_a.lines().collect();
    let lines_b: Vec<&str> = text_b.lines().collect();
    let max_len = lines_a.len().max(lines_b.len());
    let mut out = vec![format!("--- {}", label_a), format!("+++ {}", label_b)];
    let mut changes = 0usize;
    const MAX_DIFF_LINES: usize = 160;
    for i in 0..max_len {
        let a = lines_a.get(i).copied();
        let b = lines_b.get(i).copied();
        if a == b {
            continue;
        }
        changes += 1;
        if out.len() >= MAX_DIFF_LINES {
            continue;
        }
        if let Some(la) = a {
            out.push(format!("-L{}: {}", i + 1, redact_secrets(la)));
        }
        if let Some(lb) = b {
            out.push(format!("+L{}: {}", i + 1, redact_secrets(lb)));
        }
    }
    if changes == 0 {
        format!("No line differences between {} and {}.", label_a, label_b)
    } else {
        if out.len() >= MAX_DIFF_LINES {
            out.push(format!("... ({} total differing line position(s), truncated)", changes));
        }
        out.join("\n")
    }
}

/// Compares two workspace plain-text files with bounded streaming reads and automatic secret redaction.
pub fn safe_file_diff(
    raw_a: &str,
    raw_b: &str,
    allowed_roots: &[String],
) -> AppResult<String> {
    let canon_a = validate_safe_read_path(raw_a, allowed_roots)?;
    let canon_b = validate_safe_read_path(raw_b, allowed_roots)?;
    let (bytes_a, exc_a, _) = read_file_bounded(&canon_a, MAX_SEARCH_FILE_BYTES)?;
    let (bytes_b, exc_b, _) = read_file_bounded(&canon_b, MAX_SEARCH_FILE_BYTES)?;
    if exc_a || exc_b {
        return Err(AppError::InvalidInput(format!(
            "file_diff only compares plain-text files up to {} KiB",
            MAX_SEARCH_FILE_BYTES / 1024
        )));
    }
    if bytes_a.contains(&0u8) || bytes_b.contains(&0u8) {
        return Err(AppError::InvalidInput(
            "file_diff only compares plain UTF-8 text files (binary NUL bytes detected)".into(),
        ));
    }
    let text_a = String::from_utf8_lossy(&bytes_a);
    let text_b = String::from_utf8_lossy(&bytes_b);
    Ok(build_redacted_line_diff(
        &canon_a.display().to_string(),
        &text_a,
        &canon_b.display().to_string(),
        &text_b,
    ))
}

/// Compares a `FileBackupRecord` snapshot against the current live file on disk (secret-redacted).
pub fn safe_diff_backup_against_current(
    record: &FileBackupRecord,
    allowed_roots: &[String],
) -> AppResult<String> {
    let bak = PathBuf::from(&record.backup_path);
    let (bak_bytes, exc_bak, _) = read_file_bounded(&bak, MAX_SEARCH_FILE_BYTES)?;
    if exc_bak || bak_bytes.contains(&0u8) {
        return Err(AppError::InvalidInput(
            "Backup file is binary or exceeds 256 KiB diff limit.".into(),
        ));
    }
    let bak_text = String::from_utf8_lossy(&bak_bytes);
    let orig = PathBuf::from(&record.original_path);
    if !orig.exists() {
        return Ok(build_redacted_line_diff(
            &format!("backup:{}", &record.id[..record.id.len().min(8)]),
            &bak_text,
            &format!("current (deleted): {}", record.original_path),
            "",
        ));
    }
    let canon_orig = validate_safe_read_path(&record.original_path, allowed_roots)?;
    let (cur_bytes, exc_cur, _) = read_file_bounded(&canon_orig, MAX_SEARCH_FILE_BYTES)?;
    if exc_cur || cur_bytes.contains(&0u8) {
        return Err(AppError::InvalidInput(
            "Current file is binary or exceeds 256 KiB diff limit.".into(),
        ));
    }
    let cur_text = String::from_utf8_lossy(&cur_bytes);
    Ok(build_redacted_line_diff(
        &format!("backup:{}", &record.id[..record.id.len().min(8)]),
        &bak_text,
        &record.original_path,
        &cur_text,
    ))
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

    #[test]
    fn searches_workspace_files_recursively_skips_git_and_redacts_secrets() {
        let dir = tempdir().unwrap();
        let root_str = dir.path().to_string_lossy().to_string();

        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();

        std::fs::write(
            dir.path().join("src").join("main.rs"),
            "fn handleSubmit() {\n  // token=sk-live-1234567890abcdef1234\n}\n",
        )
        .unwrap();
        std::fs::write(dir.path().join(".git").join("config"), "handleSubmit inside git").unwrap();
        std::fs::write(dir.path().join(".env"), "handleSubmit=sk-live-secret999999999").unwrap();

        let hits = safe_search_in_files(&root_str, "handlesubmit", Some(20), &[root_str.clone()])
            .unwrap();
        assert!(hits.contains("main.rs:1:"));
        assert!(!hits.contains(".git"));
        assert!(!hits.contains(".env"));

        let secret_hits = safe_search_in_files(
            &root_str,
            "token=",
            Some(20),
            std::slice::from_ref(&root_str),
        )
        .unwrap();
        assert!(secret_hits.contains("[REDACTED"));
        assert!(!secret_hits.contains("sk-live-1234567890abcdef1234"));
    }

    #[test]
    fn canonicalizes_discovered_entries_and_blocks_symlink_or_junction_root_escapes() {
        let allowed_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();

        let inside_file = allowed_dir.path().join("inside.txt");
        std::fs::write(&inside_file, "SAFE_NEEDLE_INSIDE").unwrap();

        let outside_file = outside_dir.path().join("escaped.txt");
        std::fs::write(&outside_file, "ESCAPED_NEEDLE_OUTSIDE").unwrap();

        // Direct containment verification rejects outside canonical target
        let canon_roots = resolve_canonical_roots(std::slice::from_ref(&allowed_str)).unwrap();
        assert!(verify_discovered_entry(&inside_file, Some(&canon_roots)).is_some());
        assert!(verify_discovered_entry(&outside_file, Some(&canon_roots)).is_none());

        // Create a real directory link inside allowed_dir pointing to outside_dir
        let link_dir = allowed_dir.path().join("escape_link");
        #[cfg(unix)]
        let link_created = std::os::unix::fs::symlink(outside_dir.path(), &link_dir).is_ok();
        #[cfg(windows)]
        let link_created = std::os::windows::fs::symlink_dir(outside_dir.path(), &link_dir).is_ok()
            || std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link_dir.to_string_lossy(),
                    &outside_dir.path().to_string_lossy(),
                ])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);

        assert!(link_created, "expected symlink or NTFS junction to be created for escape test");

        // safe_list_directory MUST omit the link escaping allowed_roots
        let listed = safe_list_directory(&allowed_str, std::slice::from_ref(&allowed_str)).unwrap();
        assert!(listed.contains("inside.txt"));
        assert!(!listed.contains("escape_link"));

        // safe_search_in_files MUST NOT follow the symlink/junction into outside_dir
        let hits = safe_search_in_files(
            &allowed_str,
            "NEEDLE",
            Some(20),
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert!(hits.contains("SAFE_NEEDLE_INSIDE"));
        assert!(!hits.contains("ESCAPED_NEEDLE_OUTSIDE"));

        // Also test file symlink on Unix (and Windows if Developer Mode allows)
        let file_link = allowed_dir.path().join("sneaky.txt");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_file, &file_link).unwrap();
            assert!(verify_discovered_entry(&file_link, Some(&canon_roots)).is_none());
            let hits2 = safe_search_in_files(
                &allowed_str,
                "ESCAPED_NEEDLE",
                Some(20),
                std::slice::from_ref(&allowed_str),
            )
            .unwrap();
            assert!(!hits2.contains("ESCAPED_NEEDLE_OUTSIDE"));
        }
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_file(&outside_file, &file_link).is_ok() {
                assert!(verify_discovered_entry(&file_link, Some(&canon_roots)).is_none());
            }
        }
    }

    #[test]
    fn bounded_read_caps_memory_on_large_files() {
        let dir = tempdir().unwrap();
        let root_str = dir.path().to_string_lossy().to_string();

        // Create a 2 MiB plain-text file
        let big_file = dir.path().join("huge.log");
        let payload = "A".repeat(2 * 1024 * 1024);
        std::fs::write(&big_file, &payload).unwrap();

        let (chunk, truncated, total) = read_file_bounded(&big_file, 512).unwrap();
        assert_eq!(chunk.len(), 512);
        assert!(truncated);
        assert_eq!(total, Some(2 * 1024 * 1024));

        let res = safe_read_text_file(
            &big_file.to_string_lossy(),
            Some(512),
            std::slice::from_ref(&root_str),
        )
        .unwrap();
        assert!(res.contains("showing first 512 of 2097152 bytes"));
        assert!(res.len() < 1024);

        // Large binary file is rejected cleanly via bounded read
        let big_bin = dir.path().join("huge.bin");
        let mut bin_bytes = vec![0u8; 64 * 1024];
        bin_bytes[0] = b'X';
        bin_bytes[10] = 0;
        std::fs::write(&big_bin, &bin_bytes).unwrap();
        assert!(safe_read_text_file(
            &big_bin.to_string_lossy(),
            Some(512),
            std::slice::from_ref(&root_str)
        )
        .is_err());
    }

    #[test]
    fn safe_write_text_file_enforces_roots_overwrite_sensitivity_and_atomic_write() {
        let allowed_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();

        let target = allowed_dir.path().join("nested").join("hello.py");

        // Refuses writing when no allowed_roots are configured
        assert!(safe_write_text_file(&target.to_string_lossy(), "print('hi')\n", false, &[]).is_err());

        // Refuses writing outside allowed_roots
        let outside_target = outside_dir.path().join("evil.txt");
        assert!(safe_write_text_file(
            &outside_target.to_string_lossy(),
            "nope",
            false,
            std::slice::from_ref(&allowed_str)
        )
        .is_err());

        // Refuses sensitive filenames (.env, .pem) and parent traversal (..)
        let env_target = allowed_dir.path().join(".env");
        assert!(safe_write_text_file(
            &env_target.to_string_lossy(),
            "SECRET=1",
            false,
            std::slice::from_ref(&allowed_str)
        )
        .is_err());
        let traversal = format!("{}\\..\\escape.txt", allowed_str);
        assert!(safe_write_text_file(
            &traversal,
            "nope",
            false,
            std::slice::from_ref(&allowed_str)
        )
        .is_err());

        // Writes nested UTF-8 file cleanly inside allowed root
        let ok = safe_write_text_file(
            &target.to_string_lossy(),
            "print('hello v0.4.0')\n",
            false,
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert!(ok.contains("Wrote"));
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "print('hello v0.4.0')\n"
        );

        // Refuses overwrite when overwrite=false; succeeds when overwrite=true
        assert!(safe_write_text_file(
            &target.to_string_lossy(),
            "updated",
            false,
            std::slice::from_ref(&allowed_str)
        )
        .is_err());
        safe_write_text_file(
            &target.to_string_lossy(),
            "updated",
            true,
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "updated");

        // Rejects oversized payloads (> 256 KiB)
        let huge = "X".repeat(300 * 1024);
        assert!(safe_write_text_file(
            &target.to_string_lossy(),
            &huge,
            true,
            std::slice::from_ref(&allowed_str)
        )
        .is_err());
    }

    #[test]
    fn safe_create_directory_and_append_text_file_enforce_roots_and_size_caps() {
        let allowed_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();

        // Create nested directory inside allowed root
        let nested = allowed_dir.path().join("a").join("b").join("c");
        let created =
            safe_create_directory(&nested.to_string_lossy(), std::slice::from_ref(&allowed_str))
                .unwrap();
        assert!(created.contains("Ensured directory exists"));
        assert!(nested.is_dir());

        // Reject directory outside roots or sensitive (.ssh)
        assert!(safe_create_directory(
            &outside_dir.path().join("nope").to_string_lossy(),
            std::slice::from_ref(&allowed_str)
        )
        .is_err());
        assert!(safe_create_directory(
            &allowed_dir.path().join(".ssh").to_string_lossy(),
            std::slice::from_ref(&allowed_str)
        )
        .is_err());

        // Append creates new file if absent, then appends cleanly
        let log_file = nested.join("log.txt");
        safe_append_text_file(
            &log_file.to_string_lossy(),
            "line1\n",
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        safe_append_text_file(
            &log_file.to_string_lossy(),
            "line2\n",
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&log_file).unwrap(), "line1\nline2\n");

        // Rejects exceeding total 256 KiB cap
        let over_cap = "Z".repeat(260 * 1024);
        assert!(safe_append_text_file(
            &log_file.to_string_lossy(),
            &over_cap,
            std::slice::from_ref(&allowed_str)
        )
        .is_err());
    }

    #[test]
    fn safe_find_files_and_move_or_rename_enforce_globs_roots_and_safety() {
        let allowed_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();

        std::fs::write(allowed_dir.path().join("report_2026.pdf"), "pdf-bytes").unwrap();
        std::fs::write(allowed_dir.path().join("notes.md"), "# Notes").unwrap();
        std::fs::write(allowed_dir.path().join(".env"), "SECRET=123").unwrap();
        std::fs::create_dir_all(allowed_dir.path().join("sub")).unwrap();
        std::fs::write(allowed_dir.path().join("sub").join("draft_2026.pdf"), "pdf2").unwrap();

        // Glob + extension discovery hides .env and finds nested PDFs
        let pdfs = safe_find_files(
            &allowed_str,
            Some("*2026*"),
            Some(".pdf"),
            Some(20),
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert!(pdfs.contains("report_2026.pdf"));
        assert!(pdfs.contains("draft_2026.pdf"));
        assert!(!pdfs.contains("notes.md"));
        assert!(!pdfs.contains(".env"));

        // Safe move into auto-created subfolder inside allowed root
        let src_pdf = allowed_dir.path().join("report_2026.pdf");
        let dst_pdf = allowed_dir.path().join("PDFs").join("report_2026.pdf");
        let moved = safe_move_or_rename_path(
            &src_pdf.to_string_lossy(),
            &dst_pdf.to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert!(moved.contains("Moved"));
        assert!(!src_pdf.exists());
        assert!(dst_pdf.is_file());

        // Refuses moving file outside allowed root, moving sensitive .env, or moving root itself
        assert!(safe_move_or_rename_path(
            &dst_pdf.to_string_lossy(),
            &outside_dir.path().join("escaped.pdf").to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());
        assert!(safe_move_or_rename_path(
            &allowed_dir.path().join(".env").to_string_lossy(),
            &allowed_dir.path().join("env.txt").to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());
        assert!(safe_move_or_rename_path(
            &allowed_str,
            &allowed_dir.path().join("renamed_root").to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());

        // Overwrite protection check
        let another = allowed_dir.path().join("notes.md");
        assert!(safe_move_or_rename_path(
            &another.to_string_lossy(),
            &dst_pdf.to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());
        safe_move_or_rename_path(
            &another.to_string_lossy(),
            &dst_pdf.to_string_lossy(),
            true,
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&dst_pdf).unwrap(), "# Notes");
    }

    #[test]
    fn move_or_rename_same_path_preserves_source_even_with_overwrite() {
        let allowed_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();
        let roots = std::slice::from_ref(&allowed_str);

        let report = allowed_dir.path().join("report.txt");
        std::fs::write(&report, "precious original content").unwrap();
        let report_s = report.to_string_lossy().to_string();

        // Self-move with overwrite=true used to delete the source before rename failed.
        for overwrite in [true, false] {
            let err = safe_move_or_rename_path(&report_s, &report_s, overwrite, roots)
                .expect_err("moving a file onto itself must be rejected");
            assert!(
                format!("{err}").contains("exact same file"),
                "unexpected error: {err}"
            );
            assert!(report.is_file(), "source file must still exist");
            assert_eq!(
                std::fs::read_to_string(&report).unwrap(),
                "precious original content"
            );
        }

        // Alternative spelling of the same path (./report.txt) must be caught too.
        let alt = allowed_dir.path().join(".").join("report.txt");
        assert!(safe_move_or_rename_path(
            &alt.to_string_lossy(),
            &report_s,
            true,
            roots
        )
        .is_err());
        assert_eq!(
            std::fs::read_to_string(&report).unwrap(),
            "precious original content"
        );

        // A directory moved onto itself is likewise refused and left intact.
        let folder = allowed_dir.path().join("folder");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("inside.txt"), "inside").unwrap();
        let folder_s = folder.to_string_lossy().to_string();
        assert!(safe_move_or_rename_path(&folder_s, &folder_s, true, roots).is_err());
        assert_eq!(
            std::fs::read_to_string(folder.join("inside.txt")).unwrap(),
            "inside"
        );

        // No stray staging backups were created by the rejected attempts.
        let leftovers: Vec<String> = std::fs::read_dir(allowed_dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains("skydive-move-backup"))
            .collect();
        assert!(leftovers.is_empty(), "unexpected backup files: {:?}", leftovers);
    }

    #[test]
    fn failed_overwrite_move_restores_existing_destination() {
        let allowed_dir = tempdir().unwrap();
        let src = allowed_dir.path().join("new.txt");
        let dst = allowed_dir.path().join("keep.txt");
        std::fs::write(&src, "fresh content").unwrap();
        std::fs::write(&dst, "important existing content").unwrap();

        // Simulate a rename failure such as EXDEV on a cross-device/cross-volume move.
        let err = replace_destination_with_backup(&src, &dst, |_from, _to| {
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "simulated cross-device rename failure",
            ))
        })
        .expect_err("a failed rename must surface as an error");
        let msg = format!("{err}");
        assert!(msg.contains("simulated cross-device rename failure"), "{msg}");
        assert!(msg.contains("restored"), "{msg}");

        // Existing destination is intact, source untouched, and backup was rolled back.
        assert_eq!(
            std::fs::read_to_string(&dst).unwrap(),
            "important existing content"
        );
        assert_eq!(std::fs::read_to_string(&src).unwrap(), "fresh content");
        let leftovers: Vec<String> = std::fs::read_dir(allowed_dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains("skydive-move-backup"))
            .collect();
        assert!(leftovers.is_empty(), "backup should be renamed back: {:?}", leftovers);
    }

    #[test]
    fn successful_overwrite_move_replaces_destination_and_cleans_backup() {
        let allowed_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();
        let roots = std::slice::from_ref(&allowed_str);
        let src = allowed_dir.path().join("source.txt");
        let dst = allowed_dir.path().join("destination.txt");
        std::fs::write(&src, "new body").unwrap();
        std::fs::write(&dst, "old body").unwrap();

        let moved = safe_move_or_rename_path(
            &src.to_string_lossy(),
            &dst.to_string_lossy(),
            true,
            roots,
        )
        .unwrap();
        assert!(moved.contains("Moved"), "{moved}");
        assert!(!src.exists(), "source must be gone after a successful move");
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "new body");

        let mut names: Vec<String> = std::fs::read_dir(allowed_dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["destination.txt".to_string()]);
    }

    #[test]
    fn safe_file_info_and_copy_file_enforce_roots_overwrite_and_sensitivity() {
        let allowed_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();

        let src = allowed_dir.path().join("hello.txt");
        std::fs::write(&src, "alpha\nbeta\ngamma\n").unwrap();

        let info = safe_file_info(&src.to_string_lossy(), std::slice::from_ref(&allowed_str)).unwrap();
        assert!(info.contains("Type      : file"));
        assert!(info.contains("Lines     : 3"));

        let dst = allowed_dir.path().join("copies").join("hello_copy.txt");
        let msg = safe_copy_file(
            &src.to_string_lossy(),
            &dst.to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .unwrap();
        assert!(msg.contains("Copied"));
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "alpha\nbeta\ngamma\n");
        assert!(src.exists());

        // Rejects overwrite=false, escape outside roots, and copying into .env
        assert!(safe_copy_file(
            &src.to_string_lossy(),
            &dst.to_string_lossy(),
            false,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());
        assert!(safe_copy_file(
            &src.to_string_lossy(),
            &outside_dir.path().join("leak.txt").to_string_lossy(),
            true,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());
        assert!(safe_copy_file(
            &src.to_string_lossy(),
            &allowed_dir.path().join(".env").to_string_lossy(),
            true,
            std::slice::from_ref(&allowed_str),
        )
        .is_err());
    }

    #[test]
    fn safe_archive_delete_and_restore_backup_roundtrip() {
        let allowed_dir = tempdir().unwrap();
        let backup_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let allowed_str = allowed_dir.path().to_string_lossy().to_string();

        let target = allowed_dir.path().join("obsolete.txt");
        std::fs::write(&target, "important previous content").unwrap();

        let (msg, rec) = safe_archive_delete_file(
            &target.to_string_lossy(),
            std::slice::from_ref(&allowed_str),
            backup_dir.path(),
            Some("sess-99"),
        )
        .unwrap();
        assert!(msg.contains("Archived & removed"));
        assert!(!target.exists());
        assert!(Path::new(&rec.backup_path).is_file());

        // 1-click rollback restores original file contents identically
        let restored = safe_restore_file_backup(&rec, std::slice::from_ref(&allowed_str)).unwrap();
        assert!(restored.contains("Restored"));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "important previous content");

        // Refuses deleting files outside allowed roots or sensitive .env
        let outside = outside_dir.path().join("keep.txt");
        std::fs::write(&outside, "stay").unwrap();
        assert!(safe_archive_delete_file(
            &outside.to_string_lossy(),
            std::slice::from_ref(&allowed_str),
            backup_dir.path(),
            None,
        )
        .is_err());
        let env_f = allowed_dir.path().join(".env");
        std::fs::write(&env_f, "KEY=1").unwrap();
        assert!(safe_archive_delete_file(
            &env_f.to_string_lossy(),
            std::slice::from_ref(&allowed_str),
            backup_dir.path(),
            None,
        )
        .is_err());
    }

    #[test]
    fn sha256_vectors_and_redacted_file_diff_work_accurately() {
        // Official NIST FIPS 180-4 SHA-256 test vectors
        assert_eq!(
            sha256_hex_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let dir = tempdir().unwrap();
        let root_str = dir.path().to_string_lossy().to_string();
        let f1 = dir.path().join("a.txt");
        let f2 = dir.path().join("b.txt");
        std::fs::write(&f1, "line1\nsecret=sk-proj-abc1234567890secret\n").unwrap();
        std::fs::write(&f2, "line1\nline2-updated\n").unwrap();

        let hash_out = safe_file_checksum(&f2.to_string_lossy(), std::slice::from_ref(&root_str)).unwrap();
        assert!(hash_out.starts_with("SHA-256: "));

        let diff = safe_file_diff(
            &f1.to_string_lossy(),
            &f2.to_string_lossy(),
            std::slice::from_ref(&root_str),
        )
        .unwrap();
        assert!(diff.contains("-L2:"));
        assert!(diff.contains("+L2: line2-updated"));
        assert!(!diff.contains("sk-proj-abc1234567890secret"));
    }
}
