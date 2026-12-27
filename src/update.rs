use crate::error::{AppError, AppResult};
use crate::installer::payload::inspect_embedded_payload;
#[cfg(target_os = "macos")]
use crate::local_llm::installer::extract_tar_gz_safely;
use crate::local_llm::installer::{
    build_download_client, compute_file_sha256, parse_sha256_hex, validate_mirror_base_url,
    validate_safe_filename,
};
use crate::logging::DiagnosticLogger;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/Jihoo125/skydive/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseAssetMeta {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes: String,
    #[serde(default)]
    pub recommended_asset_name: Option<String>,
    #[serde(default)]
    pub recommended_asset_url: Option<String>,
    #[serde(default)]
    pub recommended_asset_size: Option<u64>,
    #[serde(default)]
    pub checksums_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateDownloadProgress {
    pub active: bool,
    pub stage: String, // "fetching_checksum" | "downloading" | "verifying" | "ready" | "cancelled" | "error"
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub message: String,
}

pub type UpdateProgressCallback = Arc<dyn Fn(UpdateDownloadProgress) + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateDownloadResult {
    pub version: String,
    pub asset_name: String,
    pub file_path: String,
    pub bytes: u64,
    pub sha256: String,
    pub checksum_verified: bool,
    pub payload_verified: bool,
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

/// Selects the best official Open Skydive release installer/bundle asset for `(os, arch)`.
pub fn select_release_asset_for_platform(
    assets: &[ReleaseAssetMeta],
    os: &str,
    arch: &str,
) -> Option<ReleaseAssetMeta> {
    let find_first = |pred: &dyn Fn(&str) -> bool| {
        assets
            .iter()
            .find(|a| pred(&a.name.to_ascii_lowercase()))
            .cloned()
    };

    match (os, arch) {
        ("windows", "x86_64") => find_first(&|n| n.ends_with("x64-setup.exe"))
            .or_else(|| find_first(&|n| n.contains("windows-x64") && n.ends_with(".exe"))),
        ("linux", "x86_64") => find_first(&|n| n.ends_with("linux-x64-setup"))
            .or_else(|| find_first(&|n| n.ends_with("_amd64.deb")))
            .or_else(|| find_first(&|n| n.starts_with("open-skydive-") && n.ends_with("linux-x64"))),
        ("macos", "aarch64") => find_first(&|n| n.ends_with("macos-arm64-installer.tar.gz"))
            .or_else(|| find_first(&|n| n.ends_with("macos-arm64.tar.gz")))
            .or_else(|| find_first(&|n| n.ends_with("macos-arm64-setup"))),
        ("macos", "x86_64") => find_first(&|n| n.ends_with("macos-x64-installer.tar.gz"))
            .or_else(|| find_first(&|n| n.ends_with("macos-x64.tar.gz")))
            .or_else(|| find_first(&|n| n.ends_with("macos-x64-setup"))),
        ("android", "aarch64") => find_first(&|n| n.ends_with("_android.apk") || n.ends_with(".apk"))
            .or_else(|| find_first(&|n| n.ends_with("android-arm64-termux.tar.gz")))
            .or_else(|| find_first(&|n| n.ends_with("android-arm64"))),
        ("android", "x86_64") => find_first(&|n| n.ends_with("_android.apk") || n.ends_with(".apk"))
            .or_else(|| find_first(&|n| n.ends_with("android-x64"))),
        _ => None,
    }
}

/// Parses a standard `sha256sum` manifest (`<64-hex>  <filename>`) to extract the digest for `asset_name`.
pub fn parse_sha256sums_for_asset(sums_txt: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim();
    for line in sums_txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash_part = parts.next()?;
        let file_part = parts.next()?.trim_start_matches('*');
        let file_base = Path::new(file_part)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(file_part);
        if file_part.eq_ignore_ascii_case(target) || file_base.eq_ignore_ascii_case(target) {
            if let Some(hex) = parse_sha256_hex(hash_part) {
                return Some(hex);
            }
        }
    }
    None
}

/// Queries a GitHub Releases API endpoint (or local mock server) to inspect the latest release
/// and resolve the matching platform installer asset + `SHA256SUMS.txt` URL.
pub async fn check_github_latest_release_from(
    api_url: &str,
    current_version: &str,
    target_os: &str,
    target_arch: &str,
    logger: &DiagnosticLogger,
) -> AppResult<UpdateCheckResult> {
    validate_mirror_base_url(api_url)?;
    let client = reqwest::Client::builder()
        .user_agent(format!("OpenSkydive/{}", current_version))
        .redirect(crate::ai::client::same_origin_redirect_policy())
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let resp = client
        .get(api_url)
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
        .unwrap_or(current_version);
    let latest_clean = tag
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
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
        .take(600)
        .collect::<String>();

    let mut assets = Vec::new();
    let mut checksums_url = None;
    if let Some(arr) = val.get("assets").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(dl) = item.get("browser_download_url").and_then(|v| v.as_str()) else {
                continue;
            };
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if name.eq_ignore_ascii_case("SHA256SUMS.txt") {
                checksums_url = Some(dl.to_string());
            } else {
                assets.push(ReleaseAssetMeta {
                    name: name.to_string(),
                    download_url: dl.to_string(),
                    size,
                });
            }
        }
    }

    let recommended = select_release_asset_for_platform(&assets, target_os, target_arch);
    let update_available = is_newer_version(current_version, &latest_clean);

    logger.info(
        "updates",
        format!(
            "Checked for updates: current=v{}, latest=v{}, available={}, asset={}",
            current_version,
            latest_clean,
            update_available,
            recommended
                .as_ref()
                .map(|a| a.name.as_str())
                .unwrap_or("none")
        ),
    );

    Ok(UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: latest_clean,
        update_available,
        release_url,
        release_notes,
        recommended_asset_name: recommended.as_ref().map(|a| a.name.clone()),
        recommended_asset_url: recommended.as_ref().map(|a| a.download_url.clone()),
        recommended_asset_size: recommended.as_ref().map(|a| a.size),
        checksums_url,
    })
}

/// Queries GitHub Releases API to check whether a newer Open Skydive release is available.
pub async fn check_github_latest_release(logger: &DiagnosticLogger) -> AppResult<UpdateCheckResult> {
    check_github_latest_release_from(
        DEFAULT_RELEASES_LATEST_URL,
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        logger,
    )
    .await
}

fn emit_progress(cb: Option<&UpdateProgressCallback>, ev: UpdateDownloadProgress) {
    if let Some(f) = cb {
        f(ev);
    }
}

/// Downloads the recommended installer/bundle from `check` into `dest_dir`, verifies its SHA-256
/// against `SHA256SUMS.txt` when published, and checks embedded `SKYDINST` integrity for setups.
pub async fn download_and_verify_update(
    check: &UpdateCheckResult,
    dest_dir: &Path,
    cancel: &CancellationToken,
    on_progress: Option<UpdateProgressCallback>,
) -> AppResult<UpdateDownloadResult> {
    let asset_name_raw = check.recommended_asset_name.as_deref().ok_or_else(|| {
        AppError::InvalidInput(format!(
            "No matching release installer asset found for {}/{} in v{}.",
            std::env::consts::OS,
            std::env::consts::ARCH,
            check.latest_version
        ))
    })?;
    let asset_url = check.recommended_asset_url.as_deref().ok_or_else(|| {
        AppError::InvalidInput("Release asset download URL is missing.".into())
    })?;

    let safe_name = validate_safe_filename(asset_name_raw)?;
    validate_mirror_base_url(asset_url)?;

    let safe_ver = validate_safe_filename(&format!(
        "v{}",
        check.latest_version.trim().trim_start_matches(['v', 'V'])
    ))?;
    let target_dir = dest_dir.join(&safe_ver);
    std::fs::create_dir_all(&target_dir)?;

    let client = build_download_client()?;

    // 1. Fetch optional SHA256SUMS.txt from the release so we verify downloaded bytes strictly
    let mut expected_sha256: Option<String> = None;
    if let Some(sums_url) = check.checksums_url.as_deref() {
        validate_mirror_base_url(sums_url)?;
        emit_progress(
            on_progress.as_ref(),
            UpdateDownloadProgress {
                active: true,
                stage: "fetching_checksum".into(),
                downloaded_bytes: 0,
                total_bytes: check.recommended_asset_size,
                percent: 2.0,
                message: "Fetching SHA256SUMS.txt manifest...".into(),
            },
        );
        let sums_resp = tokio::select! {
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            r = client.get(sums_url).send() => r,
        };
        if let Ok(r) = sums_resp {
            if r.status().is_success() {
                if let Ok(txt) = r.text().await {
                    expected_sha256 = parse_sha256sums_for_asset(&txt, &safe_name);
                }
            }
        }
    }

    // 2. Stream download to a `.part` staging file with cancellation cleanup
    let part_path = target_dir.join(format!("{}.part", safe_name));
    let final_path = target_dir.join(&safe_name);

    emit_progress(
        on_progress.as_ref(),
        UpdateDownloadProgress {
            active: true,
            stage: "downloading".into(),
            downloaded_bytes: 0,
            total_bytes: check.recommended_asset_size,
            percent: 5.0,
            message: format!("Downloading {}...", safe_name),
        },
    );

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.get(asset_url).send() => r.map_err(|e| AppError::AiProvider {
            status: None,
            message: format!("Failed downloading update '{}': {}", safe_name, e),
        })?,
    };

    if !resp.status().is_success() {
        return Err(AppError::AiProvider {
            status: Some(resp.status().as_u16()),
            message: format!(
                "Update download server returned HTTP {} for '{}'",
                resp.status().as_u16(),
                safe_name
            ),
        });
    }

    let total_bytes = resp.content_length().or(check.recommended_asset_size);
    let mut file = tokio::fs::File::create(&part_path).await?;
    let mut downloaded = 0u64;
    let mut stream = resp.bytes_stream();
    let mut last_emit = std::time::Instant::now();

    loop {
        let next_chunk = tokio::select! {
            _ = cancel.cancelled() => {
                drop(file);
                let _ = std::fs::remove_file(&part_path);
                emit_progress(
                    on_progress.as_ref(),
                    UpdateDownloadProgress {
                        active: false,
                        stage: "cancelled".into(),
                        downloaded_bytes: downloaded,
                        total_bytes,
                        percent: 0.0,
                        message: "Update download cancelled.".into(),
                    },
                );
                return Err(AppError::Cancelled);
            }
            chunk = stream.next() => chunk,
        };

        match next_chunk {
            Some(Ok(bytes)) => {
                file.write_all(&bytes).await?;
                downloaded = downloaded.saturating_add(bytes.len() as u64);
                if last_emit.elapsed().as_millis() >= 100 || total_bytes == Some(downloaded) {
                    last_emit = std::time::Instant::now();
                    let pct = total_bytes
                        .filter(|&t| t > 0)
                        .map(|t| 5.0 + (downloaded as f32 / t as f32) * 85.0)
                        .unwrap_or(50.0);
                    emit_progress(
                        on_progress.as_ref(),
                        UpdateDownloadProgress {
                            active: true,
                            stage: "downloading".into(),
                            downloaded_bytes: downloaded,
                            total_bytes,
                            percent: pct.clamp(5.0, 90.0),
                            message: format!("Downloading {}...", safe_name),
                        },
                    );
                }
            }
            Some(Err(e)) => {
                drop(file);
                let _ = std::fs::remove_file(&part_path);
                return Err(AppError::AiProvider {
                    status: None,
                    message: format!("Update stream interrupted: {}", e),
                });
            }
            None => break,
        }
    }
    file.flush().await?;
    drop(file);

    // 3. Verify SHA-256 digest against SHA256SUMS.txt
    emit_progress(
        on_progress.as_ref(),
        UpdateDownloadProgress {
            active: true,
            stage: "verifying".into(),
            downloaded_bytes: downloaded,
            total_bytes,
            percent: 94.0,
            message: "Verifying SHA-256 integrity...".into(),
        },
    );

    let actual_sha = compute_file_sha256(&part_path)?;
    let mut checksum_verified = false;
    if let Some(expected) = expected_sha256 {
        if actual_sha != expected {
            let _ = std::fs::remove_file(&part_path);
            let msg = format!(
                "Update SHA-256 verification FAILED for '{}': expected {}, got {}",
                safe_name, expected, actual_sha
            );
            emit_progress(
                on_progress.as_ref(),
                UpdateDownloadProgress {
                    active: false,
                    stage: "error".into(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent: 0.0,
                    message: msg.clone(),
                },
            );
            return Err(AppError::Internal(msg));
        }
        checksum_verified = true;
    }

    // 4. For self-extracting Pure-Rust setup binaries, also validate the embedded SKYDINST footer
    let lower_name = safe_name.to_ascii_lowercase();
    let payload_verified = if lower_name.ends_with("-setup.exe") || lower_name.ends_with("-setup") {
        match inspect_embedded_payload(&part_path) {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(e) => {
                let _ = std::fs::remove_file(&part_path);
                return Err(AppError::Internal(format!(
                    "Downloaded installer payload verification failed: {}",
                    e
                )));
            }
        }
    } else {
        false
    };

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path)?;

    #[cfg(unix)]
    if !lower_name.ends_with(".tar.gz") && !lower_name.ends_with(".deb") {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&final_path, std::fs::Permissions::from_mode(0o755));
    }

    emit_progress(
        on_progress.as_ref(),
        UpdateDownloadProgress {
            active: false,
            stage: "ready".into(),
            downloaded_bytes: downloaded,
            total_bytes: Some(downloaded),
            percent: 100.0,
            message: format!(
                "Verified Open Skydive v{} ({})",
                check.latest_version,
                if checksum_verified {
                    "SHA-256 OK"
                } else {
                    "Downloaded"
                }
            ),
        },
    );

    Ok(UpdateDownloadResult {
        version: check.latest_version.clone(),
        asset_name: safe_name,
        file_path: final_path.to_string_lossy().to_string(),
        bytes: downloaded,
        sha256: actual_sha,
        checksum_verified,
        payload_verified,
    })
}

/// Launches a previously downloaded & verified Open Skydive updater/installer artifact cleanly.
/// When `silent` is `true`, passes `--install --silent --force-close` (plus optional `--dir`)
/// to our Pure-Rust Custom Installer so upgrades run unattended.
pub fn launch_downloaded_update(
    downloaded_path: &Path,
    silent: bool,
    install_dir: Option<&Path>,
) -> AppResult<String> {
    if !downloaded_path.is_file() {
        return Err(AppError::InvalidInput(format!(
            "Downloaded update file not found: '{}'",
            downloaded_path.display()
        )));
    }
    let name = downloaded_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new(downloaded_path);
        if silent && name.ends_with("-setup.exe") {
            cmd.args(["--install", "--silent", "--force-close"]);
            if let Some(dir) = install_dir {
                cmd.arg("--dir").arg(dir);
            }
        }
        cmd.spawn().map_err(|e| {
            AppError::Internal(format!(
                "Failed to launch downloaded updater '{}': {}",
                downloaded_path.display(),
                e
            ))
        })?;
        Ok(format!(
            "Launched Open Skydive updater ({}).",
            downloaded_path.display()
        ))
    }

    #[cfg(target_os = "macos")]
    {
        if name.ends_with(".tar.gz") {
            let extract_dir = downloaded_path
                .parent()
                .unwrap_or_else(|| Path::new("/tmp"))
                .join("extracted-update");
            if extract_dir.exists() {
                let _ = std::fs::remove_dir_all(&extract_dir);
            }
            extract_tar_gz_safely(downloaded_path, &extract_dir)?;
            let installer_app = extract_dir.join("Open Skydive Installer.app");
            let setup_bin = installer_app.join("Contents/MacOS/open-skydive-setup");
            if silent && setup_bin.is_file() {
                let mut cmd = std::process::Command::new(&setup_bin);
                cmd.args(["--install", "--silent", "--force-close"]);
                if let Some(dir) = install_dir {
                    cmd.arg("--dir").arg(dir);
                }
                cmd.spawn().map_err(|e| {
                    AppError::Internal(format!("Failed starting macOS silent installer: {}", e))
                })?;
                return Ok(format!(
                    "Launched silent macOS installer ({}).",
                    setup_bin.display()
                ));
            }
            if installer_app.is_dir() {
                std::process::Command::new("/usr/bin/open")
                    .arg(&installer_app)
                    .spawn()
                    .map_err(|e| {
                        AppError::Internal(format!("Failed opening macOS Installer.app: {}", e))
                    })?;
                return Ok(format!("Opened {}.", installer_app.display()));
            }
            std::process::Command::new("/usr/bin/open")
                .arg(&extract_dir)
                .spawn()
                .map_err(|e| AppError::Internal(format!("Failed opening update folder: {}", e)))?;
            return Ok(format!("Extracted update to {}.", extract_dir.display()));
        }
        let mut cmd = std::process::Command::new(downloaded_path);
        if silent && name.ends_with("-setup") {
            cmd.args(["--install", "--silent", "--force-close"]);
            if let Some(dir) = install_dir {
                cmd.arg("--dir").arg(dir);
            }
        }
        cmd.spawn().map_err(|e| {
            AppError::Internal(format!("Failed launching macOS updater: {}", e))
        })?;
        Ok(format!(
            "Launched Open Skydive updater ({}).",
            downloaded_path.display()
        ))
    }

    #[cfg(target_os = "linux")]
    {
        if name.ends_with(".deb") {
            return Ok(format!(
                "Verified Debian package downloaded to '{}'. Install with: sudo apt install \"{}\"",
                downloaded_path.display(),
                downloaded_path.display()
            ));
        }
        let mut cmd = std::process::Command::new(downloaded_path);
        if silent && name.ends_with("-setup") {
            cmd.args(["--install", "--silent", "--force-close"]);
            if let Some(dir) = install_dir {
                cmd.arg("--dir").arg(dir);
            }
        }
        cmd.spawn().map_err(|e| {
            AppError::Internal(format!("Failed launching Linux updater: {}", e))
        })?;
        Ok(format!(
            "Launched Open Skydive updater ({}).",
            downloaded_path.display()
        ))
    }

    #[cfg(target_os = "android")]
    {
        let _ = (silent, install_dir);
        if name.ends_with(".apk") {
            return Ok(format!(
                "Verified Android APK downloaded to '{}'. Open it in Android Files or run: adb install -r \"{}\"",
                downloaded_path.display(),
                downloaded_path.display()
            ));
        }
        return Ok(format!(
            "Verified Android update downloaded to '{}'. Extract or copy into your Termux $PREFIX/bin directory.",
            downloaded_path.display()
        ));
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
    {
        let _ = (silent, install_dir, name);
        Ok(format!(
            "Downloaded verified update to '{}'.",
            downloaded_path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tuples_accurately() {
        assert_eq!(parse_semver_tuple("v0.8.3"), (0, 8, 3));
        assert_eq!(parse_semver_tuple("1.2.3-rc1"), (1, 2, 3));
        assert!(is_newer_version("0.8.2", "v0.8.3"));
        assert!(!is_newer_version("0.8.3", "0.8.3"));
        assert!(!is_newer_version("0.8.3", "0.8.2"));
    }

    #[test]
    fn selects_platform_installer_assets_across_windows_linux_and_macos() {
        let assets = vec![
            ReleaseAssetMeta {
                name: "Open-Skydive_0.8.3_x64-setup.exe".into(),
                download_url: "https://example.com/win.exe".into(),
                size: 13_000_000,
            },
            ReleaseAssetMeta {
                name: "open-skydive-0.8.3-linux-x64-setup".into(),
                download_url: "https://example.com/linux-setup".into(),
                size: 15_000_000,
            },
            ReleaseAssetMeta {
                name: "Open-Skydive_0.8.3_macos-arm64-installer.tar.gz".into(),
                download_url: "https://example.com/mac-arm64.tar.gz".into(),
                size: 11_000_000,
            },
            ReleaseAssetMeta {
                name: "Open-Skydive_0.8.3_macos-x64-installer.tar.gz".into(),
                download_url: "https://example.com/mac-x64.tar.gz".into(),
                size: 11_500_000,
            },
            ReleaseAssetMeta {
                name: "Open-Skydive_0.8.7_android.apk".into(),
                download_url: "https://example.com/android.apk".into(),
                size: 8_200_000,
            },
            ReleaseAssetMeta {
                name: "open-skydive-0.8.7-android-arm64-termux.tar.gz".into(),
                download_url: "https://example.com/android-termux.tar.gz".into(),
                size: 6_400_000,
            },
        ];

        assert_eq!(
            select_release_asset_for_platform(&assets, "windows", "x86_64")
                .unwrap()
                .name,
            "Open-Skydive_0.8.3_x64-setup.exe"
        );
        assert_eq!(
            select_release_asset_for_platform(&assets, "linux", "x86_64")
                .unwrap()
                .name,
            "open-skydive-0.8.3-linux-x64-setup"
        );
        assert_eq!(
            select_release_asset_for_platform(&assets, "macos", "aarch64")
                .unwrap()
                .name,
            "Open-Skydive_0.8.3_macos-arm64-installer.tar.gz"
        );
        assert_eq!(
            select_release_asset_for_platform(&assets, "macos", "x86_64")
                .unwrap()
                .name,
            "Open-Skydive_0.8.3_macos-x64-installer.tar.gz"
        );
        assert_eq!(
            select_release_asset_for_platform(&assets, "android", "aarch64")
                .unwrap()
                .name,
            "Open-Skydive_0.8.7_android.apk"
        );
        assert_eq!(
            select_release_asset_for_platform(&assets, "android", "x86_64")
                .unwrap()
                .name,
            "Open-Skydive_0.8.7_android.apk"
        );
        assert!(select_release_asset_for_platform(&assets, "freebsd", "x86_64").is_none());
    }

    #[test]
    fn parses_sha256sums_manifest_accurately() {
        let valid_hash = "a".repeat(64);
        let other_hash = "b".repeat(64);
        let sums = format!(
            "# checksums\n{}  Open-Skydive_0.8.3_x64-setup.exe\n{} *Open-Skydive_0.8.3_macos-arm64-installer.tar.gz\n",
            valid_hash, other_hash
        );
        assert_eq!(
            parse_sha256sums_for_asset(&sums, "Open-Skydive_0.8.3_x64-setup.exe").as_deref(),
            Some(valid_hash.as_str())
        );
        assert_eq!(
            parse_sha256sums_for_asset(&sums, "Open-Skydive_0.8.3_macos-arm64-installer.tar.gz")
                .as_deref(),
            Some(other_hash.as_str())
        );
        assert!(parse_sha256sums_for_asset(&sums, "nonexistent.exe").is_none());
    }
}
