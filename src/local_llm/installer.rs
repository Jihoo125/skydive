use crate::error::{AppError, AppResult};
use crate::local_llm::hardware::{
    parse_llama_build_number, verify_model_vision_compatibility, LocalBackend,
    LocalVisionModelSpec, PlatformTarget,
};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

/// Default official `llama.cpp` GitHub Releases API base (configurable for updates & tests).
pub const DEFAULT_LLAMA_RELEASES_API_BASE: &str =
    "https://api.github.com/repos/ggml-org/llama.cpp/releases";
/// Default Hugging Face Hub base URL (user-configurable mirror in Settings).
pub const DEFAULT_HF_BASE_URL: &str = "https://huggingface.co";

/// Hard cap on extracted binary archive size to defend against zip/tar bombs (4 GiB).
const MAX_ARCHIVE_EXTRACT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Hard cap on number of files extracted from a single release archive.
const MAX_ARCHIVE_ENTRIES: usize = 512;

/// Dedicated application-managed directory layout under `<app_data_dir>/local_llm/`.
/// Never writes to system directories or modifies global environment variables.
#[derive(Debug, Clone)]
pub struct LocalLlmPaths {
    pub root: PathBuf,
    pub bin_root: PathBuf,
    pub models_root: PathBuf,
    pub tmp_root: PathBuf,
    pub runtime_file: PathBuf,
}

impl LocalLlmPaths {
    pub fn from_app_data_dir(app_data_dir: &Path) -> Self {
        let root = app_data_dir.join("local_llm");
        Self {
            bin_root: root.join("bin"),
            models_root: root.join("models"),
            tmp_root: root.join("tmp"),
            runtime_file: root.join("runtime.json"),
            root,
        }
    }

    pub fn ensure_dirs(&self) -> AppResult<()> {
        std::fs::create_dir_all(&self.bin_root)?;
        std::fs::create_dir_all(&self.models_root)?;
        std::fs::create_dir_all(&self.tmp_root)?;
        Ok(())
    }

    pub fn binary_manifest_path(&self) -> PathBuf {
        self.bin_root.join("current.json")
    }

    pub fn model_dir(&self, model_id: &str) -> AppResult<PathBuf> {
        let safe_id = validate_safe_filename(model_id)?;
        Ok(self.models_root.join(safe_id))
    }

    pub fn model_manifest_path(&self, model_id: &str) -> AppResult<PathBuf> {
        Ok(self.model_dir(model_id)?.join("model.json"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledBinaryManifest {
    pub release_tag: String,
    pub build_number: Option<u32>,
    pub backend: LocalBackend,
    pub platform: String,
    pub executable_path: String,
    pub bin_dir: String,
    pub archive_name: String,
    pub archive_sha256: Option<String>,
    pub installed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledModelManifest {
    pub model_id: String,
    pub display_name: String,
    pub architecture: String,
    pub supports_vision: bool,
    pub repo_id: String,
    pub revision: String,
    pub gguf_filename: String,
    pub mmproj_filename: String,
    pub gguf_path: String,
    pub mmproj_path: String,
    pub gguf_bytes: u64,
    pub mmproj_bytes: u64,
    pub gguf_sha256: String,
    pub mmproj_sha256: String,
    pub installed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalLlmProgressEvent {
    pub active: bool,
    pub stage: String, // "binary" | "model" | "mmproj" | "extracting" | "verifying" | "completed" | "cancelled" | "error"
    pub file_name: String,
    pub file_index: usize,
    pub total_files: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub overall_percent: f32,
    pub message: String,
}

pub type ProgressCallback = Arc<dyn Fn(LocalLlmProgressEvent) + Send + Sync>;

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseMetadata {
    pub tag_name: String,
    #[serde(default)]
    pub assets: Vec<ReleaseAssetInfo>,
}

/// Validates a single path segment / filename from remote metadata against path traversal & unsafe chars.
pub fn validate_safe_filename(name: &str) -> AppResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('\0')
        || trimmed.contains("..")
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(AppError::InvalidInput(format!(
            "Rejected unsafe filename or path segment '{}'",
            name
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates an archive entry relative path against zip-slip / tar-slip path traversal.
pub fn validate_safe_relative_archive_path(raw: &Path) -> AppResult<PathBuf> {
    let mut clean = PathBuf::new();
    let mut count = 0usize;
    for comp in raw.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty()
                    || s == "."
                    || s == ".."
                    || s.contains('\0')
                    || s.contains(':')
                    || s.chars().any(|c| c.is_control())
                {
                    return Err(AppError::InvalidInput(format!(
                        "Unsafe archive path component '{}'",
                        s
                    )));
                }
                clean.push(seg);
                count += 1;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(AppError::InvalidInput(format!(
                    "Archive entry attempts path traversal: '{}'",
                    raw.display()
                )));
            }
        }
    }
    if count == 0 {
        return Err(AppError::InvalidInput("Empty archive entry path".into()));
    }
    Ok(clean)
}

/// Validates a user-configured mirror or API base URL.
/// Permits `https://` everywhere and `http://localhost` / `http://127.0.0.1` for local mirrors & tests.
pub fn validate_mirror_base_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("Base URL cannot be empty".into()));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|e| AppError::InvalidInput(format!("Invalid mirror/API URL '{}': {}", raw, e)))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::InvalidInput(
            "Embedded credentials in mirror URL are not permitted.".into(),
        ));
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    match parsed.scheme() {
        "https" => Ok(trimmed.to_string()),
        "http" if host == "127.0.0.1" || host == "localhost" || host == "[::1]" => {
            Ok(trimmed.to_string())
        }
        other => Err(AppError::InvalidInput(format!(
            "Unsupported URL scheme '{}' for '{}'. Only https:// (or localhost http://) is allowed.",
            other, raw
        ))),
    }
}

/// Computes lowercase hex SHA-256 digest of a file using streaming 64 KiB reads.
pub fn compute_file_sha256(path: &Path) -> AppResult<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Extracts a 64-character hex SHA-256 digest from strings like `"sha256:abcd..."` or `"\"abcd...\""`.
pub fn parse_sha256_hex(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_matches('"')
        .trim_start_matches("sha256:")
        .trim_start_matches("SHA256:")
        .trim();
    if cleaned.len() == 64 && cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(cleaned.to_ascii_lowercase())
    } else {
        None
    }
}

/// Extracts Hugging Face's `x-linked-etag` header as the real LFS file SHA-256.
///
/// The generic `etag` header is deliberately ignored: Hugging Face's Xet CDN returns
/// its Xet reconstruction hash (`xetHash`) as `etag`, which is not the SHA-256 of the
/// downloaded file bytes and must never be used to verify (or reject) a download.
pub fn extract_linked_etag_sha256(headers: &reqwest::header::HeaderMap) -> Option<String> {
    headers
        .get("x-linked-etag")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_sha256_hex)
}

/// Probes the original `url` with a non-redirecting HEAD request to read the
/// `x-linked-etag` (LFS SHA-256) from Hugging Face's initial `302` response before it
/// redirects to the Xet CDN. Returns `None` on any error or when the header is absent,
/// so verification falls back to the explicit digest (if any) without ever trusting the
/// redirected CDN `etag`.
async fn probe_linked_etag_sha256(url: &str, cancel: &CancellationToken) -> Option<String> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("OpenSkydive/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .ok()?;
    let resp = tokio::select! {
        _ = cancel.cancelled() => return None,
        r = client.head(url).send() => r.ok()?,
    };
    extract_linked_etag_sha256(resp.headers())
}

/// Chooses the best matching official `llama.cpp` prebuilt binary asset for `(target, backend)`.
pub fn select_llama_release_asset(
    assets: &[ReleaseAssetInfo],
    target: &PlatformTarget,
    backend: LocalBackend,
) -> Option<ReleaseAssetInfo> {
    let is_archive = |name: &str, allow_macos: bool, allow_arm64: bool, allow_android: bool| {
        let l = name.to_ascii_lowercase();
        (l.ends_with(".zip") || l.ends_with(".tar.gz") || l.ends_with(".tgz"))
            && !l.contains("cudart-")
            && !l.contains("xcframework")
            && (allow_android || !l.contains("android"))
            && (allow_macos || !l.contains("macos"))
            && (allow_arm64 || (!l.contains("arm64") && !l.contains("aarch64")))
    };

    match target {
        PlatformTarget::WindowsX64 => {
            let win_candidates: Vec<&ReleaseAssetInfo> = assets
                .iter()
                .filter(|a| {
                    let l = a.name.to_ascii_lowercase();
                    is_archive(&l, false, false, false) && l.contains("win") && l.contains("x64")
                })
                .collect();

            let match_backend = |pred: &dyn Fn(&str) -> bool| {
                win_candidates
                    .iter()
                    .find(|a| pred(&a.name.to_ascii_lowercase()))
                    .cloned()
                    .cloned()
            };

            match backend {
                LocalBackend::Cuda => match_backend(&|l| l.contains("cuda-12") || l.contains("cuda-cu12"))
                    .or_else(|| match_backend(&|l| l.contains("cuda"))),
                LocalBackend::Vulkan => match_backend(&|l| l.contains("vulkan")),
                LocalBackend::Cpu => match_backend(&|l| l.contains("cpu") || l.contains("avx2"))
                    .or_else(|| {
                        match_backend(&|l| {
                            !l.contains("cuda") && !l.contains("vulkan") && !l.contains("sycl") && !l.contains("hip")
                        })
                    }),
            }
        }
        PlatformTarget::LinuxX64 => {
            let linux_candidates: Vec<&ReleaseAssetInfo> = assets
                .iter()
                .filter(|a| {
                    let l = a.name.to_ascii_lowercase();
                    is_archive(&l, false, false, false) && (l.contains("ubuntu") || l.contains("linux")) && l.contains("x64")
                })
                .collect();

            let match_backend = |pred: &dyn Fn(&str) -> bool| {
                linux_candidates
                    .iter()
                    .find(|a| pred(&a.name.to_ascii_lowercase()))
                    .cloned()
                    .cloned()
            };

            match backend {
                LocalBackend::Cuda => match_backend(&|l| l.contains("cuda")),
                LocalBackend::Vulkan => match_backend(&|l| l.contains("vulkan")),
                LocalBackend::Cpu => match_backend(&|l| l.contains("cpu"))
                    .or_else(|| {
                        match_backend(&|l| {
                            !l.contains("cuda") && !l.contains("vulkan") && !l.contains("rocm") && !l.contains("sycl")
                        })
                    }),
            }
        }
        PlatformTarget::MacosArm64 => {
            assets
                .iter()
                .find(|a| {
                    let l = a.name.to_ascii_lowercase();
                    is_archive(&l, true, true, false)
                        && (l.contains("macos") || l.contains("darwin"))
                        && (l.contains("arm64") || l.contains("aarch64"))
                })
                .cloned()
        }
        PlatformTarget::MacosX64 => {
            assets
                .iter()
                .find(|a| {
                    let l = a.name.to_ascii_lowercase();
                    is_archive(&l, true, false, false)
                        && (l.contains("macos") || l.contains("darwin"))
                        && (l.contains("x64") || l.contains("x86_64"))
                })
                .cloned()
        }
        PlatformTarget::AndroidArm64 => {
            let candidates: Vec<&ReleaseAssetInfo> = assets
                .iter()
                .filter(|a| {
                    let l = a.name.to_ascii_lowercase();
                    is_archive(&l, false, true, true)
                        && l.contains("android")
                        && (l.contains("arm64") || l.contains("aarch64"))
                })
                .collect();
            let match_backend = |pred: &dyn Fn(&str) -> bool| {
                candidates
                    .iter()
                    .find(|a| pred(&a.name.to_ascii_lowercase()))
                    .cloned()
                    .cloned()
            };
            match backend {
                LocalBackend::Vulkan => match_backend(&|l| l.contains("vulkan"))
                    .or_else(|| candidates.first().cloned().cloned()),
                _ => match_backend(&|l| !l.contains("vulkan"))
                    .or_else(|| candidates.first().cloned().cloned()),
            }
        }
        PlatformTarget::AndroidX64 => {
            let candidates: Vec<&ReleaseAssetInfo> = assets
                .iter()
                .filter(|a| {
                    let l = a.name.to_ascii_lowercase();
                    is_archive(&l, false, false, true)
                        && l.contains("android")
                        && (l.contains("x64") || l.contains("x86_64"))
                })
                .collect();
            let match_backend = |pred: &dyn Fn(&str) -> bool| {
                candidates
                    .iter()
                    .find(|a| pred(&a.name.to_ascii_lowercase()))
                    .cloned()
                    .cloned()
            };
            match backend {
                LocalBackend::Vulkan => match_backend(&|l| l.contains("vulkan"))
                    .or_else(|| candidates.first().cloned().cloned()),
                _ => match_backend(&|l| !l.contains("vulkan"))
                    .or_else(|| candidates.first().cloned().cloned()),
            }
        }
        PlatformTarget::Unsupported { .. } => None,
    }
}

/// Safely extracts a `.zip` archive into `dest_dir`, blocking zip-slip traversal, symlinks, and zip bombs.
pub fn extract_zip_safely(archive_path: &Path, dest_dir: &Path) -> AppResult<Vec<PathBuf>> {
    std::fs::create_dir_all(dest_dir)?;
    let canonical_dest = std::fs::canonicalize(dest_dir)?;
    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::InvalidInput(format!("Invalid ZIP archive: {}", e)))?;

    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(AppError::InvalidInput(format!(
            "Archive contains too many entries ({} > {})",
            archive.len(),
            MAX_ARCHIVE_ENTRIES
        )));
    }

    let mut extracted = Vec::new();
    let mut total_bytes: u64 = 0;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| AppError::InvalidInput(format!("Corrupt ZIP entry: {}", e)))?;

        let entry_name = entry
            .name()
            .map_err(|e| AppError::InvalidInput(format!("Invalid ZIP entry name: {}", e)))?
            .into_owned();

        // Reject Unix symlinks stored inside zip
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(AppError::InvalidInput(format!(
                    "Refusing to extract symlink entry '{}' from archive",
                    entry_name
                )));
            }
        }

        let rel = validate_safe_relative_archive_path(Path::new(&entry_name))?;
        let target = canonical_dest.join(&rel);

        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }

        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
            let canon_parent = std::fs::canonicalize(parent)?;
            if !canon_parent.starts_with(&canonical_dest) {
                return Err(AppError::InvalidInput(
                    "Archive extraction escaped destination directory".into(),
                ));
            }
        }

        let mut out = File::create(&target)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > MAX_ARCHIVE_EXTRACT_BYTES {
                let _ = std::fs::remove_file(&target);
                return Err(AppError::InvalidInput(
                    "Archive extraction exceeded maximum allowed size".into(),
                ));
            }
            out.write_all(&buf[..n])?;
        }

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let safe_mode = mode & 0o755;
            if safe_mode != 0 {
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(safe_mode));
            }
        }

        extracted.push(target);
    }

    Ok(extracted)
}

/// Safely extracts a `.tar.gz` archive into `dest_dir`, blocking tar-slip traversal, symlinks, and bombs.
pub fn extract_tar_gz_safely(archive_path: &Path, dest_dir: &Path) -> AppResult<Vec<PathBuf>> {
    std::fs::create_dir_all(dest_dir)?;
    let canonical_dest = std::fs::canonicalize(dest_dir)?;
    let file = File::open(archive_path)?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);

    let mut extracted = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut count: usize = 0;

    for item in archive
        .entries()
        .map_err(|e| AppError::InvalidInput(format!("Invalid tar.gz archive: {}", e)))?
    {
        let mut entry =
            item.map_err(|e| AppError::InvalidInput(format!("Corrupt tar.gz entry: {}", e)))?;
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(AppError::InvalidInput(
                "tar.gz archive contains too many entries".into(),
            ));
        }

        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() || etype.is_fifo() || etype.is_block_special() || etype.is_character_special() {
            continue; // Safely skip symlinks/special entries rather than creating unsafe links
        }

        let raw_path = entry
            .path()
            .map_err(|e| AppError::InvalidInput(format!("Invalid tar path: {}", e)))?
            .into_owned();
        let rel = validate_safe_relative_archive_path(&raw_path)?;
        let target = canonical_dest.join(&rel);

        if etype.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if !etype.is_file() {
            continue;
        }

        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
            let canon_parent = std::fs::canonicalize(parent)?;
            if !canon_parent.starts_with(&canonical_dest) {
                return Err(AppError::InvalidInput(
                    "tar.gz extraction escaped destination directory".into(),
                ));
            }
        }

        let mut out = File::create(&target)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > MAX_ARCHIVE_EXTRACT_BYTES {
                let _ = std::fs::remove_file(&target);
                return Err(AppError::InvalidInput(
                    "tar.gz extraction exceeded maximum allowed size".into(),
                ));
            }
            out.write_all(&buf[..n])?;
        }

        #[cfg(unix)]
        if let Ok(mode) = entry.header().mode() {
            use std::os::unix::fs::PermissionsExt;
            let safe_mode = mode & 0o755;
            if safe_mode != 0 {
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(safe_mode));
            }
        }

        extracted.push(target);
    }

    Ok(extracted)
}

/// Locates `llama-server` / `llama-server.exe` inside an extracted directory tree.
fn find_extracted_server_binary(root: &Path, exe_name: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.eq_ignore_ascii_case(exe_name) {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// Builds a hardened HTTP client for downloads (validates redirects stay on HTTPS or localhost).
pub fn build_download_client() -> AppResult<reqwest::Client> {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 6 {
            return attempt.error("Too many redirects while downloading local LLM artifact");
        }
        let next = attempt.url();
        let host = next.host_str().unwrap_or("").to_ascii_lowercase();
        let safe = next.scheme() == "https"
            || (next.scheme() == "http" && (host == "127.0.0.1" || host == "localhost"));
        if safe {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect to insecure non-HTTPS remote URL")
        }
    });

    reqwest::Client::builder()
        .user_agent(concat!("OpenSkydive/", env!("CARGO_PKG_VERSION")))
        .redirect(policy)
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| AppError::Internal(format!("Failed to initialize download HTTP client: {}", e)))
}

/// Downloads a URL into `dest_path` using a temporary `.part` file in `tmp_dir` with:
/// - Resumable HTTP Range requests (`206 Partial Content`)
/// - Streaming progress notifications
/// - Instant cancellation + `.part` cleanup
/// - Automatic SHA-256 verification against explicit or server-supplied (HF `x-linked-etag`) digests
pub async fn download_file_resumable_verified(
    client: &reqwest::Client,
    url: &str,
    tmp_dir: &Path,
    dest_path: &Path,
    stage: &str,
    file_name: &str,
    file_index: usize,
    total_files: usize,
    expected_sha256: Option<&str>,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> AppResult<(u64, String)> {
    validate_mirror_base_url(url)?;
    std::fs::create_dir_all(tmp_dir)?;
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let safe_part_name = format!(
        "{}.part",
        validate_safe_filename(file_name).unwrap_or_else(|_| "download.bin".into())
    );
    let part_path = tmp_dir.join(&safe_part_name);

    let max_attempts = 3usize;
    let explicit_sha256 = expected_sha256.and_then(parse_sha256_hex);
    // Hugging Face's `/resolve/` origin returns the real file SHA-256 in `x-linked-etag`
    // on its `302` before redirecting to the Xet CDN. Ask before the download so the
    // redirected CDN response's generic `etag` (a Xet hash) can never masquerade as it.
    let mut server_linked_etag_sha256: Option<String> = if explicit_sha256.is_none() {
        probe_linked_etag_sha256(url, cancel).await
    } else {
        None
    };

    for attempt in 1..=max_attempts {
        if cancel.is_cancelled() {
            let _ = std::fs::remove_file(&part_path);
            return Err(AppError::Cancelled);
        }

        let existing_len = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        let mut req = client.get(url);
        if existing_len > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={}-", existing_len));
        }

        let resp_res = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = std::fs::remove_file(&part_path);
                return Err(AppError::Cancelled);
            }
            r = req.send() => r,
        };

        let resp = match resp_res {
            Ok(r) => r,
            Err(e) if attempt < max_attempts => {
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
                let _ = e;
                continue;
            }
            Err(e) => {
                return Err(AppError::AiProvider {
                    status: None,
                    message: format!("Download failed for '{}': {}", file_name, e),
                });
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            let _ = std::fs::remove_file(&part_path);
            continue;
        }
        if !status.is_success() {
            let _ = std::fs::remove_file(&part_path);
            return Err(AppError::AiProvider {
                status: Some(status.as_u16()),
                message: format!(
                    "Download server returned HTTP {} for '{}'",
                    status.as_u16(),
                    file_name
                ),
            });
        }

        // Only trust `x-linked-etag` from a response that was NOT redirected (direct mirror,
        // or a server without redirect support). A redirected CDN's `etag` is a Xet hash,
        // never the file SHA-256, so it is ignored here.
        if server_linked_etag_sha256.is_none() && resp.url().as_str() == url {
            server_linked_etag_sha256 = extract_linked_etag_sha256(resp.headers());
        }

        let is_resumed = status == reqwest::StatusCode::PARTIAL_CONTENT && existing_len > 0;
        let content_len = resp.content_length();
        let total_bytes = if is_resumed {
            content_len.map(|cl| cl + existing_len)
        } else {
            content_len
        };

        let mut file = if is_resumed {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&part_path)
                .await?
        } else {
            tokio::fs::File::create(&part_path).await?
        };

        let mut downloaded = if is_resumed { existing_len } else { 0u64 };
        let mut stream = resp.bytes_stream();
        let mut last_emit = std::time::Instant::now();
        let mut stream_err: Option<String> = None;

        loop {
            let next_chunk = tokio::select! {
                _ = cancel.cancelled() => {
                    drop(file);
                    let _ = std::fs::remove_file(&part_path);
                    return Err(AppError::Cancelled);
                }
                chunk = stream.next() => chunk,
            };

            match next_chunk {
                Some(Ok(bytes)) => {
                    file.write_all(&bytes).await?;
                    downloaded = downloaded.saturating_add(bytes.len() as u64);
                    if let Some(cb) = on_progress {
                        if last_emit.elapsed().as_millis() >= 120 || total_bytes == Some(downloaded) {
                            last_emit = std::time::Instant::now();
                            let file_pct = total_bytes
                                .filter(|&t| t > 0)
                                .map(|t| (downloaded as f32 / t as f32).clamp(0.0, 1.0))
                                .unwrap_or(0.0);
                            let overall = (((file_index.saturating_sub(1)) as f32 + file_pct)
                                / (total_files.max(1) as f32))
                                * 100.0;
                            cb(LocalLlmProgressEvent {
                                active: true,
                                stage: stage.to_string(),
                                file_name: file_name.to_string(),
                                file_index,
                                total_files,
                                downloaded_bytes: downloaded,
                                total_bytes,
                                overall_percent: overall.clamp(0.0, 100.0),
                                message: format!("Downloading {}...", file_name),
                            });
                        }
                    }
                }
                Some(Err(e)) => {
                    stream_err = Some(e.to_string());
                    break;
                }
                None => break,
            }
        }

        file.flush().await?;
        drop(file);

        if let Some(err_msg) = stream_err {
            if attempt < max_attempts {
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempt as u64)).await;
                continue;
            }
            let _ = std::fs::remove_file(&part_path);
            return Err(AppError::AiProvider {
                status: None,
                message: format!("Stream interrupted while downloading '{}': {}", file_name, err_msg),
            });
        }

        // Verify SHA-256 integrity
        if let Some(cb) = on_progress {
            cb(LocalLlmProgressEvent {
                active: true,
                stage: "verifying".into(),
                file_name: file_name.to_string(),
                file_index,
                total_files,
                downloaded_bytes: downloaded,
                total_bytes,
                overall_percent: ((file_index as f32 / total_files.max(1) as f32) * 100.0).min(99.0),
                message: format!("Verifying SHA-256 integrity of {}...", file_name),
            });
        }

        let actual_sha256 = compute_file_sha256(&part_path)?;
        let expected_opt = explicit_sha256
            .clone()
            .or_else(|| server_linked_etag_sha256.clone());

        if let Some(expected) = expected_opt {
            if !actual_sha256.eq_ignore_ascii_case(&expected) {
                let _ = std::fs::remove_file(&part_path);
                return Err(AppError::InvalidInput(format!(
                    "SHA-256 checksum mismatch for '{}' (expected {}, got {}). Partial file removed.",
                    file_name, expected, actual_sha256
                )));
            }
        }

        // Atomic move into final destination
        if dest_path.exists() {
            let _ = std::fs::remove_file(dest_path);
        }
        if std::fs::rename(&part_path, dest_path).is_err() {
            std::fs::copy(&part_path, dest_path)?;
            let _ = std::fs::remove_file(&part_path);
        }

        return Ok((downloaded, actual_sha256));
    }

    let _ = std::fs::remove_file(&part_path);
    Err(AppError::AiProvider {
        status: None,
        message: format!("Failed to download '{}' after {} attempts", file_name, max_attempts),
    })
}

/// Fetches official `llama.cpp` release metadata from GitHub Releases (or a configured test mirror),
/// downloads the matching archive, verifies SHA-256 when provided, safely extracts it into
/// `app_data_dir/local_llm/bin/<tag>/<backend>/`, and validates the executable without running it.
pub async fn install_llama_cpp_binary(
    paths: &LocalLlmPaths,
    target: &PlatformTarget,
    backend: LocalBackend,
    release_tag: &str,
    releases_api_base: Option<&str>,
    force_reinstall: bool,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> AppResult<InstalledBinaryManifest> {
    if !target.is_supported() {
        return Err(AppError::InvalidInput(format!(
            "Prebuilt llama.cpp binaries are only supported on Windows x64 and Linux x64 (detected {:?}).",
            target
        )));
    }
    paths.ensure_dirs()?;

    // Do not silently replace an existing working installation
    if !force_reinstall {
        if let Some(existing) = load_installed_binary_manifest(paths) {
            if existing.backend == backend && Path::new(&existing.executable_path).is_file() {
                if release_tag == "latest" || existing.release_tag == release_tag {
                    return Ok(existing);
                }
            }
        }
    }

    let api_base = validate_mirror_base_url(
        releases_api_base.unwrap_or(DEFAULT_LLAMA_RELEASES_API_BASE),
    )?;
    let release_url = if release_tag.trim().is_empty() || release_tag.eq_ignore_ascii_case("latest")
    {
        format!("{}/latest", api_base)
    } else {
        let safe_tag = validate_safe_filename(release_tag)?;
        format!("{}/tags/{}", api_base, safe_tag)
    };

    let client = build_download_client()?;
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.get(&release_url).header("Accept", "application/vnd.github+json").send() => r,
    }
    .map_err(|e| AppError::AiProvider {
        status: None,
        message: format!("Failed querying llama.cpp releases at {}: {}", release_url, e),
    })?;

    if !resp.status().is_success() {
        return Err(AppError::AiProvider {
            status: Some(resp.status().as_u16()),
            message: format!(
                "llama.cpp releases API returned HTTP {} for '{}'",
                resp.status().as_u16(),
                release_url
            ),
        });
    }

    let release: ReleaseMetadata = resp.json().await.map_err(|e| AppError::AiProvider {
        status: None,
        message: format!("Malformed llama.cpp release metadata: {}", e),
    })?;

    let asset = select_llama_release_asset(&release.assets, target, backend).ok_or_else(|| {
        AppError::InvalidInput(format!(
            "No compatible prebuilt llama.cpp archive found in release '{}' for {:?} ({}). Try switching backend (e.g. Vulkan or CPU).",
            release.tag_name, target, backend.label()
        ))
    })?;

    let safe_tag = validate_safe_filename(&release.tag_name)?;
    let safe_asset_name = validate_safe_filename(&asset.name)?;
    let archive_dest = paths.tmp_root.join(&safe_asset_name);

    let expected_sha = asset.digest.as_deref().and_then(parse_sha256_hex);

    let (_, actual_sha) = download_file_resumable_verified(
        &client,
        &asset.browser_download_url,
        &paths.tmp_root,
        &archive_dest,
        "binary",
        &safe_asset_name,
        1,
        1,
        expected_sha.as_deref(),
        cancel,
        on_progress,
    )
    .await?;

    if let Some(cb) = on_progress {
        cb(LocalLlmProgressEvent {
            active: true,
            stage: "extracting".into(),
            file_name: safe_asset_name.clone(),
            file_index: 1,
            total_files: 1,
            downloaded_bytes: 0,
            total_bytes: None,
            overall_percent: 92.0,
            message: format!("Extracting {}...", safe_asset_name),
        });
    }

    let install_dir = paths.bin_root.join(&safe_tag).join(backend.as_str());
    let staging_dir = paths
        .tmp_root
        .join(format!("stage-{}-{}", safe_tag, uuid::Uuid::new_v4()));
    let extract_res = if safe_asset_name.to_ascii_lowercase().ends_with(".zip") {
        extract_zip_safely(&archive_dest, &staging_dir)
    } else {
        extract_tar_gz_safely(&archive_dest, &staging_dir)
    };
    let _ = std::fs::remove_file(&archive_dest);
    if let Err(e) = extract_res {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(e);
    }

    let exe_name = target.executable_name();
    let staged_exe = find_extracted_server_binary(&staging_dir, exe_name).ok_or_else(|| {
        let _ = std::fs::remove_dir_all(&staging_dir);
        AppError::InvalidInput(format!(
            "Downloaded archive '{}' did not contain expected '{}' executable.",
            safe_asset_name, exe_name
        ))
    })?;

    // Swap staging dir cleanly into install_dir
    if install_dir.exists() {
        let _ = std::fs::remove_dir_all(&install_dir);
    }
    if let Some(parent) = install_dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(&staging_dir, &install_dir).is_err() {
        copy_dir_recursive(&staging_dir, &install_dir)?;
        let _ = std::fs::remove_dir_all(&staging_dir);
    }

    let rel_exe = staged_exe
        .strip_prefix(&staging_dir)
        .unwrap_or_else(|_| Path::new(exe_name));
    let final_exe = install_dir.join(rel_exe);
    if !final_exe.is_file() {
        return Err(AppError::Internal(format!(
            "Validated llama-server executable missing after installation at '{}'",
            final_exe.display()
        )));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&final_exe, std::fs::Permissions::from_mode(0o755));
    }

    let manifest = InstalledBinaryManifest {
        release_tag: release.tag_name.clone(),
        build_number: parse_llama_build_number(&release.tag_name),
        backend,
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        executable_path: final_exe.to_string_lossy().to_string(),
        bin_dir: final_exe
            .parent()
            .unwrap_or(&install_dir)
            .to_string_lossy()
            .to_string(),
        archive_name: safe_asset_name,
        archive_sha256: Some(actual_sha),
        installed_at: Utc::now(),
    };

    std::fs::write(
        paths.binary_manifest_path(),
        serde_json::to_string_pretty(&manifest)?,
    )?;

    Ok(manifest)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> AppResult<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Downloads a vision model's GGUF weights and its matching `--mmproj` vision projector from
/// Hugging Face Hub (or user-configured mirror), keeping both files bound to the same revision.
pub async fn download_vision_model_pair(
    paths: &LocalLlmPaths,
    spec: &LocalVisionModelSpec,
    hf_mirror_base_url: &str,
    installed_llama_build: Option<u32>,
    cancel: &CancellationToken,
    on_progress: Option<&ProgressCallback>,
) -> AppResult<InstalledModelManifest> {
    verify_model_vision_compatibility(spec, installed_llama_build)
        .map_err(AppError::InvalidInput)?;

    let mirror = validate_mirror_base_url(hf_mirror_base_url)?;
    paths.ensure_dirs()?;

    // Validate filenames from model metadata against path traversal
    let safe_gguf = validate_safe_filename(&spec.gguf_filename)?;
    let safe_mmproj = validate_safe_filename(&spec.mmproj_filename)?;
    let safe_rev = validate_safe_filename(&spec.revision)?;
    let model_dir = paths.model_dir(&spec.id)?;
    std::fs::create_dir_all(&model_dir)?;

    let gguf_dest = model_dir.join(&safe_gguf);
    let mmproj_dest = model_dir.join(&safe_mmproj);

    // Validate repo_id has clean "owner/repo" segments only
    let repo_parts: Vec<&str> = spec.repo_id.split('/').collect();
    if repo_parts.len() != 2
        || validate_safe_filename(repo_parts[0]).is_err()
        || validate_safe_filename(repo_parts[1]).is_err()
    {
        return Err(AppError::InvalidInput(format!(
            "Invalid Hugging Face repository ID '{}'",
            spec.repo_id
        )));
    }

    let gguf_url = format!("{}/{}/resolve/{}/{}", mirror, spec.repo_id, safe_rev, safe_gguf);
    let mmproj_url = format!(
        "{}/{}/resolve/{}/{}",
        mirror, spec.repo_id, safe_rev, safe_mmproj
    );

    let client = build_download_client()?;

    // 1. Download GGUF weights
    let (gguf_bytes, gguf_sha) = download_file_resumable_verified(
        &client,
        &gguf_url,
        &paths.tmp_root,
        &gguf_dest,
        "model",
        &safe_gguf,
        1,
        2,
        None,
        cancel,
        on_progress,
    )
    .await?;

    // 2. Download matching vision projector (--mmproj)
    let (mmproj_bytes, mmproj_sha) = download_file_resumable_verified(
        &client,
        &mmproj_url,
        &paths.tmp_root,
        &mmproj_dest,
        "mmproj",
        &safe_mmproj,
        2,
        2,
        None,
        cancel,
        on_progress,
    )
    .await?;

    let manifest = InstalledModelManifest {
        model_id: spec.id.clone(),
        display_name: spec.display_name.clone(),
        architecture: spec.architecture.clone(),
        supports_vision: true,
        repo_id: spec.repo_id.clone(),
        revision: safe_rev,
        gguf_filename: safe_gguf,
        mmproj_filename: safe_mmproj,
        gguf_path: gguf_dest.to_string_lossy().to_string(),
        mmproj_path: mmproj_dest.to_string_lossy().to_string(),
        gguf_bytes,
        mmproj_bytes,
        gguf_sha256: gguf_sha,
        mmproj_sha256: mmproj_sha,
        installed_at: Utc::now(),
    };

    std::fs::write(
        paths.model_manifest_path(&spec.id)?,
        serde_json::to_string_pretty(&manifest)?,
    )?;

    Ok(manifest)
}

/// Loads the currently installed `llama.cpp` binary manifest, verifying its executable still exists
/// inside `paths.bin_root` (no symlinks / external escapes).
pub fn load_installed_binary_manifest(paths: &LocalLlmPaths) -> Option<InstalledBinaryManifest> {
    let raw = std::fs::read_to_string(paths.binary_manifest_path()).ok()?;
    let manifest: InstalledBinaryManifest = serde_json::from_str(&raw).ok()?;
    let exe = Path::new(&manifest.executable_path);
    let meta = std::fs::symlink_metadata(exe).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return None;
    }
    let canon_root = std::fs::canonicalize(&paths.bin_root).ok()?;
    let canon_exe = std::fs::canonicalize(exe).ok()?;
    if !canon_exe.starts_with(&canon_root) {
        return None;
    }
    Some(manifest)
}

/// Loads and validates a single installed model manifest, ensuring both GGUF and matching mmproj exist
/// strictly inside `paths.models_root`.
pub fn load_installed_model_manifest(
    paths: &LocalLlmPaths,
    model_id: &str,
) -> Option<InstalledModelManifest> {
    let manifest_path = paths.model_manifest_path(model_id).ok()?;
    let raw = std::fs::read_to_string(&manifest_path).ok()?;
    let manifest: InstalledModelManifest = serde_json::from_str(&raw).ok()?;
    validate_installed_model_files(paths, &manifest).ok()?;
    Some(manifest)
}

pub fn validate_installed_model_files(
    paths: &LocalLlmPaths,
    manifest: &InstalledModelManifest,
) -> AppResult<()> {
    if !manifest.supports_vision {
        return Err(AppError::InvalidInput(format!(
            "Installed model '{}' does not support vision.",
            manifest.model_id
        )));
    }
    let canon_root = std::fs::canonicalize(&paths.models_root).map_err(|_| {
        AppError::InvalidInput("Local LLM models directory does not exist.".into())
    })?;

    for (label, p_str) in [
        ("GGUF weights", &manifest.gguf_path),
        ("vision projector (--mmproj)", &manifest.mmproj_path),
    ] {
        let p = Path::new(p_str);
        let sym = std::fs::symlink_metadata(p).map_err(|_| {
            AppError::InvalidInput(format!("Missing {} file at '{}'", label, p_str))
        })?;
        if !sym.is_file() || sym.file_type().is_symlink() || sym.len() == 0 {
            return Err(AppError::InvalidInput(format!(
                "Invalid or empty {} file at '{}'",
                label, p_str
            )));
        }
        let canon = std::fs::canonicalize(p)?;
        if !canon.starts_with(&canon_root) {
            return Err(AppError::InvalidInput(format!(
                "Security check failed: {} path '{}' escapes local_llm/models directory.",
                label, p_str
            )));
        }
    }
    Ok(())
}

/// Lists all valid installed models under `app_data_dir/local_llm/models/`.
pub fn list_installed_models(paths: &LocalLlmPaths) -> Vec<InstalledModelManifest> {
    let Ok(rd) = std::fs::read_dir(&paths.models_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            if let Some(m) = load_installed_model_manifest(paths, name) {
                out.push(m);
            }
        }
    }
    out.sort_by(|a, b| a.model_id.cmp(&b.model_id));
    out
}

/// Cleans up any leftover `.part` temporary files inside `local_llm/tmp/`.
pub fn cleanup_partial_downloads(paths: &LocalLlmPaths) -> usize {
    let Ok(rd) = std::fs::read_dir(&paths.tmp_root) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            if std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        } else if p.is_dir() {
            if std::fs::remove_dir_all(&p).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn resolves_local_llm_paths_strictly_under_app_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalLlmPaths::from_app_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        assert!(paths.bin_root.starts_with(tmp.path()));
        assert!(paths.models_root.starts_with(tmp.path()));
        assert!(paths.tmp_root.starts_with(tmp.path()));
        assert!(paths.bin_root.is_dir());
        assert!(paths.models_root.is_dir());
    }

    #[test]
    fn prevents_path_traversal_in_filenames_and_archives() {
        assert!(validate_safe_filename("../evil.gguf").is_err());
        assert!(validate_safe_filename("sub/file.gguf").is_err());
        assert!(validate_safe_filename("sub\\file.gguf").is_err());
        assert!(validate_safe_filename("C:evil.exe").is_err());
        assert!(validate_safe_filename(".hidden").is_err());
        assert!(validate_safe_filename("Qwen3.5-4B-Q4_K_M.gguf").is_ok());

        assert!(validate_safe_relative_archive_path(Path::new("../../etc/passwd")).is_err());
        assert!(validate_safe_relative_archive_path(Path::new("/abs/bin")).is_err());
        assert!(validate_safe_relative_archive_path(Path::new("bin/llama-server.exe")).is_ok());

        // Malicious zip-slip archive must be rejected
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("evil.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../escaped.txt", opts).unwrap();
            zw.write_all(b"pwned").unwrap();
            zw.finish().unwrap();
        }
        let dest = tmp.path().join("extract");
        assert!(extract_zip_safely(&zip_path, &dest).is_err());
        assert!(!tmp.path().join("escaped.txt").exists());
    }

    #[test]
    fn validates_mirror_urls_and_selects_platform_backend_assets() {
        assert!(validate_mirror_base_url("https://huggingface.co").is_ok());
        assert!(validate_mirror_base_url("http://127.0.0.1:9999").is_ok());
        assert!(validate_mirror_base_url("http://evil.example.com").is_err());
        assert!(validate_mirror_base_url("file:///etc/passwd").is_err());
        assert!(validate_mirror_base_url("https://user:pass@huggingface.co").is_err());

        let assets = vec![
            ReleaseAssetInfo {
                name: "cudart-llama-bin-win-cuda-12.4-x64.zip".into(),
                browser_download_url: "https://example.com/cudart.zip".into(),
                size: Some(100),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-win-cuda-12.4-x64.zip".into(),
                browser_download_url: "https://example.com/win-cuda.zip".into(),
                size: Some(200),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-win-vulkan-x64.zip".into(),
                browser_download_url: "https://example.com/win-vk.zip".into(),
                size: Some(150),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-win-cpu-x64.zip".into(),
                browser_download_url: "https://example.com/win-cpu.zip".into(),
                size: Some(90),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-ubuntu-vulkan-x64.tar.gz".into(),
                browser_download_url: "https://example.com/linux-vk.tar.gz".into(),
                size: Some(140),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-ubuntu-x64.tar.gz".into(),
                browser_download_url: "https://example.com/linux-cpu.tar.gz".into(),
                size: Some(80),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-macos-arm64.zip".into(),
                browser_download_url: "https://example.com/macos-arm64.zip".into(),
                size: Some(110),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-macos-x64.zip".into(),
                browser_download_url: "https://example.com/macos-x64.zip".into(),
                size: Some(115),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-android-arm64.tar.gz".into(),
                browser_download_url: "https://example.com/android-arm64.tar.gz".into(),
                size: Some(95),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-android-vulkan-arm64.tar.gz".into(),
                browser_download_url: "https://example.com/android-vk-arm64.tar.gz".into(),
                size: Some(105),
                digest: None,
            },
            ReleaseAssetInfo {
                name: "llama-b5120-bin-android-x64.tar.gz".into(),
                browser_download_url: "https://example.com/android-x64.tar.gz".into(),
                size: Some(98),
                digest: None,
            },
        ];

        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::WindowsX64, LocalBackend::Cuda)
                .unwrap()
                .name,
            "llama-b5120-bin-win-cuda-12.4-x64.zip"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::WindowsX64, LocalBackend::Vulkan)
                .unwrap()
                .name,
            "llama-b5120-bin-win-vulkan-x64.zip"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::WindowsX64, LocalBackend::Cpu)
                .unwrap()
                .name,
            "llama-b5120-bin-win-cpu-x64.zip"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::LinuxX64, LocalBackend::Vulkan)
                .unwrap()
                .name,
            "llama-b5120-bin-ubuntu-vulkan-x64.tar.gz"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::LinuxX64, LocalBackend::Cpu)
                .unwrap()
                .name,
            "llama-b5120-bin-ubuntu-x64.tar.gz"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::MacosArm64, LocalBackend::Cpu)
                .unwrap()
                .name,
            "llama-b5120-bin-macos-arm64.zip"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::MacosX64, LocalBackend::Cpu)
                .unwrap()
                .name,
            "llama-b5120-bin-macos-x64.zip"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::AndroidArm64, LocalBackend::Vulkan)
                .unwrap()
                .name,
            "llama-b5120-bin-android-vulkan-arm64.tar.gz"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::AndroidArm64, LocalBackend::Cpu)
                .unwrap()
                .name,
            "llama-b5120-bin-android-arm64.tar.gz"
        );
        assert_eq!(
            select_llama_release_asset(&assets, &PlatformTarget::AndroidX64, LocalBackend::Cpu)
                .unwrap()
                .name,
            "llama-b5120-bin-android-x64.tar.gz"
        );
    }

    #[test]
    fn extract_linked_etag_ignores_generic_etag_xet_hash() {
        let expected = "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4";
        let xet_hash = "1d203c2196991da08bc5b191ab4727516f476f3167e3276f75a0c5257493aadb";

        // Xet CDN response: only `etag` (= xetHash) is present, which is NOT a file SHA-256.
        let mut cdn_headers = reqwest::header::HeaderMap::new();
        cdn_headers.insert("etag", format!("\"{}\"", xet_hash).parse().unwrap());
        cdn_headers.insert("x-xet-hash", xet_hash.parse().unwrap());
        assert_eq!(extract_linked_etag_sha256(&cdn_headers), None);

        // HF origin response: `x-linked-etag` wins even when a generic `etag` is also present.
        let mut origin_headers = reqwest::header::HeaderMap::new();
        origin_headers.insert("etag", format!("\"{}\"", xet_hash).parse().unwrap());
        origin_headers.insert(
            "x-linked-etag",
            format!("\"{}\"", expected).parse().unwrap(),
        );
        assert_eq!(
            extract_linked_etag_sha256(&origin_headers).as_deref(),
            Some(expected)
        );
    }

    #[tokio::test]
    async fn xet_redirect_verifies_with_linked_etag_not_cdn_etag() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt as _};
        use tokio::net::TcpListener;

        const PAYLOAD: &[u8] = b"GGUF_XET_REDIRECT_PAYLOAD_0123456789";
        let real_sha = format!("{:x}", Sha256::digest(PAYLOAD));
        let xet_hash = "1d203c2196991da08bc5b191ab4727516f476f3167e3276f75a0c5257493aadb";

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{}", addr);
        let base_srv = base.clone();
        let real_sha_srv = real_sha.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let base = base_srv.clone();
                let real_sha = real_sha_srv.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let Ok(n) = sock.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let first = req.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("/");

                    if path == "/resolve/good.gguf" || path == "/resolve/bad.gguf" {
                        // HF `/resolve/` origin: 302 with the real LFS SHA-256 in x-linked-etag
                        let linked = if path.ends_with("good.gguf") {
                            real_sha
                        } else {
                            "0".repeat(64)
                        };
                        let resp = format!(
                            "HTTP/1.1 302 Found\r\nLocation: {}/xet-cdn/good.gguf\r\nx-linked-etag: \"{}\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            base, linked
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if path == "/xet-cdn/good.gguf" {
                        // Xet CDN: only `etag` = xetHash (not the file SHA-256)
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\netag: \"{}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            xet_hash,
                            PAYLOAD.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(PAYLOAD).await;
                    } else {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    }
                });
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalLlmPaths::from_app_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        let client = build_download_client().unwrap();

        // 1. Valid download: the 302's x-linked-etag matches the file → must succeed and
        //    must NOT be rejected because the CDN etag is a Xet hash.
        let (bytes, sha) = download_file_resumable_verified(
            &client,
            &format!("{}/resolve/good.gguf", base),
            &paths.tmp_root,
            &paths.models_root.join("good.gguf"),
            "model",
            "good.gguf",
            1,
            1,
            None,
            &CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(bytes, PAYLOAD.len() as u64);
        assert_eq!(sha, real_sha);
        assert_eq!(
            std::fs::read(paths.models_root.join("good.gguf")).unwrap(),
            PAYLOAD
        );

        // 2. Mismatching x-linked-etag is still rejected and the partial file removed.
        let bad = download_file_resumable_verified(
            &client,
            &format!("{}/resolve/bad.gguf", base),
            &paths.tmp_root,
            &paths.models_root.join("bad.gguf"),
            "model",
            "bad.gguf",
            1,
            1,
            None,
            &CancellationToken::new(),
            None,
        )
        .await;
        assert!(bad.is_err());
        assert!(!paths.models_root.join("bad.gguf").exists());
        assert!(!paths.tmp_root.join("bad.gguf.part").exists());
    }

    #[test]
    fn extracts_valid_tar_gz_and_cleans_partial_downloads() {
        let tmp = tempfile::tempdir().unwrap();
        let tgz_path = tmp.path().join("llama.tar.gz");
        {
            let f = File::create(&tgz_path).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            let mut tar_builder = tar::Builder::new(enc);
            let data = b"#!/bin/sh\necho ok\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar_builder
                .append_data(&mut header, "build/bin/llama-server", &data[..])
                .unwrap();
            tar_builder.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        let files = extract_tar_gz_safely(&tgz_path, &dest).unwrap();
        assert_eq!(files.len(), 1);
        assert!(find_extracted_server_binary(&dest, "llama-server").is_some());

        let paths = LocalLlmPaths::from_app_data_dir(tmp.path());
        paths.ensure_dirs().unwrap();
        std::fs::write(paths.tmp_root.join("half.gguf.part"), b"partial").unwrap();
        assert_eq!(cleanup_partial_downloads(&paths), 1);
        assert!(!paths.tmp_root.join("half.gguf.part").exists());
    }
}
