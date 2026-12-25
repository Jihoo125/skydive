use crate::error::{AppError, AppResult};
use crate::installer::InstalledFileRecord;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Magic 8-byte signature at the very end of every packed Open Skydive self-extracting installer.
pub const FOOTER_MAGIC: [u8; 8] = *b"SKYDINST";
/// Magic 8-byte prefix for standalone `.skydinst` payload containers (used inside signed macOS `.app` bundles
/// so Apple Silicon Mach-O code signatures are never modified).
pub const STANDALONE_HEADER_MAGIC: [u8; 8] = *b"SKYDPAK1";
pub const BUNDLE_PAYLOAD_FILENAME: &str = "installer-payload.skydinst";
/// Layout of trailing footer:
/// `[u64 payload_offset_le][u64 payload_len_le][32-byte archive SHA-256][8-byte FOOTER_MAGIC]`
pub const FOOTER_SIZE: u64 = 8 + 8 + 32 + 8;
pub const MANIFEST_ENTRY_NAME: &str = "installer-manifest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadManifest {
    pub schema_version: u32,
    pub app_name: String,
    pub version: String,
    pub target_os: String,
    pub target_arch: String,
    pub total_uncompressed_bytes: u64,
    pub files: Vec<InstalledFileRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedPayloadInfo {
    pub stub_len: u64,
    pub payload_offset: u64,
    pub payload_len: u64,
    pub archive_sha256: String,
    pub manifest: PayloadManifest,
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

pub fn sha256_file_hex(path: &Path) -> AppResult<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Validates that an archive entry path is strictly relative with no `..`, root, or drive prefix.
pub fn validate_safe_rel_path(raw: &str) -> AppResult<PathBuf> {
    let normalized = raw.replace('\\', "/");
    if normalized.is_empty() || normalized.starts_with('/') || normalized.contains(':') {
        return Err(AppError::PermissionDenied(format!(
            "Unsafe absolute or drive-prefixed payload path rejected: '{}'",
            raw
        )));
    }
    let rel = PathBuf::from(&normalized);
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(AppError::PermissionDenied(format!(
                    "Unsafe path traversal component rejected in installer payload: '{}'",
                    raw
                )));
            }
        }
    }
    Ok(rel)
}

fn is_likely_executable(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    lower.ends_with(".exe")
        || lower == "open-skydive"
        || lower == "skydive"
        || lower.ends_with("/open-skydive")
        || lower.ends_with("/skydive")
}

/// Reads the executable stub length (stripping any previously appended `SKYDINST` payload).
pub fn read_stub_length(exe_path: &Path) -> AppResult<u64> {
    let mut f = File::open(exe_path)?;
    let total_len = f.metadata()?.len();
    if total_len < FOOTER_SIZE {
        return Ok(total_len);
    }
    f.seek(SeekFrom::End(-(FOOTER_SIZE as i64)))?;
    let mut footer = [0u8; FOOTER_SIZE as usize];
    f.read_exact(&mut footer)?;
    if footer[48..56] != FOOTER_MAGIC {
        return Ok(total_len);
    }
    let offset = u64::from_le_bytes(footer[0..8].try_into().unwrap());
    let len = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    if offset.checked_add(len) == Some(total_len - FOOTER_SIZE) && offset > 0 {
        Ok(offset)
    } else {
        Ok(total_len)
    }
}

fn collect_payload_files(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> AppResult<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            return Err(AppError::PermissionDenied(format!(
                "Refusing to pack symlink into installer payload: '{}'",
                path.display()
            )));
        }
        if meta.is_dir() {
            collect_payload_files(base, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            validate_safe_rel_path(&rel_str)?;
            if rel_str != MANIFEST_ENTRY_NAME {
                out.push((rel_str, path));
            }
        }
    }
    Ok(())
}

/// Packs a directory of Open Skydive release files into a single-file self-extracting Rust installer.
pub fn pack_self_extracting_installer(
    stub_exe: &Path,
    payload_dir: &Path,
    version: &str,
    out_exe: &Path,
) -> AppResult<EmbeddedPayloadInfo> {
    if !stub_exe.is_file() {
        return Err(AppError::InvalidInput(format!(
            "Installer stub binary not found: '{}'",
            stub_exe.display()
        )));
    }
    if !payload_dir.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Payload directory not found: '{}'",
            payload_dir.display()
        )));
    }

    let mut files = Vec::new();
    collect_payload_files(payload_dir, payload_dir, &mut files)?;
    if files.is_empty() {
        return Err(AppError::InvalidInput(format!(
            "Payload directory '{}' contains no files to pack",
            payload_dir.display()
        )));
    }

    // Build deflate-compressed ZIP archive in memory with SHA-256 manifest
    let mut zip_buf = Cursor::new(Vec::new());
    let mut manifest_files = Vec::with_capacity(files.len());
    let mut total_uncompressed = 0u64;

    {
        let mut zw = ZipWriter::new(&mut zip_buf);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        for (rel_path, abs_path) in &files {
            let bytes = fs::read(abs_path)?;
            let sha = sha256_bytes_hex(&bytes);
            let size = bytes.len() as u64;
            total_uncompressed = total_uncompressed.saturating_add(size);
            let exec = is_likely_executable(rel_path);
            manifest_files.push(InstalledFileRecord {
                rel_path: rel_path.clone(),
                sha256: sha,
                size_bytes: size,
                executable: exec,
            });

            let entry_opts = if exec { opts.unix_permissions(0o755) } else { opts.unix_permissions(0o644) };
            zw.start_file(rel_path, entry_opts)
                .map_err(|e| AppError::Internal(format!("Zip write failed for '{}': {}", rel_path, e)))?;
            zw.write_all(&bytes)?;
        }

        let manifest = PayloadManifest {
            schema_version: 1,
            app_name: "Open Skydive".to_string(),
            version: version.trim().trim_start_matches(['v', 'V']).to_string(),
            target_os: std::env::consts::OS.to_string(),
            target_arch: std::env::consts::ARCH.to_string(),
            total_uncompressed_bytes: total_uncompressed,
            files: manifest_files.clone(),
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        zw.start_file(MANIFEST_ENTRY_NAME, opts.unix_permissions(0o644))
            .map_err(|e| AppError::Internal(format!("Zip manifest write failed: {}", e)))?;
        zw.write_all(&manifest_bytes)?;
        zw.finish()
            .map_err(|e| AppError::Internal(format!("Zip finish failed: {}", e)))?;
    }

    let archive_bytes = zip_buf.into_inner();
    let mut hasher = Sha256::new();
    hasher.update(&archive_bytes);
    let digest: [u8; 32] = hasher.finalize().into();
    let archive_sha256 = hex_encode(&digest);

    // Strip any prior payload from stub_exe and write atomic output
    let stub_len = read_stub_length(stub_exe)?;
    if let Some(parent) = out_exe.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp_out = out_exe.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));

    {
        let mut src = File::open(stub_exe)?;
        let mut dst = File::create(&tmp_out)?;
        let mut remaining = stub_len;
        let mut chunk = [0u8; 64 * 1024];
        while remaining > 0 {
            let to_read = (remaining as usize).min(chunk.len());
            let n = src.read(&mut chunk[..to_read])?;
            if n == 0 {
                break;
            }
            dst.write_all(&chunk[..n])?;
            remaining -= n as u64;
        }
        dst.write_all(&archive_bytes)?;

        // Write 56-byte footer
        let payload_len = archive_bytes.len() as u64;
        dst.write_all(&stub_len.to_le_bytes())?;
        dst.write_all(&payload_len.to_le_bytes())?;
        dst.write_all(&digest)?;
        dst.write_all(&FOOTER_MAGIC)?;
        dst.flush()?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_out, fs::Permissions::from_mode(0o755));
    }

    if out_exe.exists() {
        let _ = fs::remove_file(out_exe);
    }
    fs::rename(&tmp_out, out_exe)?;

    let manifest = PayloadManifest {
        schema_version: 1,
        app_name: "Open Skydive".to_string(),
        version: version.trim().trim_start_matches(['v', 'V']).to_string(),
        target_os: std::env::consts::OS.to_string(),
        target_arch: std::env::consts::ARCH.to_string(),
        total_uncompressed_bytes: total_uncompressed,
        files: manifest_files,
    };

    Ok(EmbeddedPayloadInfo {
        stub_len,
        payload_offset: stub_len,
        payload_len: archive_bytes.len() as u64,
        archive_sha256,
        manifest,
    })
}

/// Packs a directory of Open Skydive release files into a standalone SHA-256-verified `.skydinst`
/// payload container (`SKYDPAK1` header + Deflate ZIP + 56-byte `SKYDINST` footer).
/// Used on Apple Silicon & Intel macOS inside signed `Open Skydive Installer.app/Contents/Resources/`
/// so Mach-O arm64 code signatures remain 100% pristine and AMFI-valid on macOS 14/15/26/27.
pub fn pack_standalone_payload_container(
    payload_dir: &Path,
    version: &str,
    out_file: &Path,
) -> AppResult<EmbeddedPayloadInfo> {
    if !payload_dir.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Payload directory not found: '{}'",
            payload_dir.display()
        )));
    }
    let tmp_header = out_file.with_extension(format!("hdr-{}", uuid::Uuid::new_v4()));
    if let Some(parent) = out_file.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(&tmp_header, STANDALONE_HEADER_MAGIC)?;
    let res = pack_self_extracting_installer(&tmp_header, payload_dir, version, out_file);
    let _ = fs::remove_file(&tmp_header);
    res
}

/// Resolves the active payload container for an installer executable:
/// 1. Trailing `SKYDINST` footer inside `exe_path` itself (Windows `.exe` & Linux ELF self-extracting setups)
/// 2. Companion macOS `.app` bundle resource `../Resources/installer-payload.skydinst`
/// 3. Adjacent sidecar `<exe_path>.skydinst`
pub fn resolve_installer_payload_path(exe_path: &Path) -> AppResult<Option<PathBuf>> {
    if inspect_embedded_payload(exe_path)?.is_some() {
        return Ok(Some(exe_path.to_path_buf()));
    }
    if let Some(parent) = exe_path.parent() {
        // Inside `Open Skydive Installer.app/Contents/MacOS/open-skydive-setup`
        if let Some(contents_dir) = parent.parent() {
            let bundle_res = contents_dir.join("Resources").join(BUNDLE_PAYLOAD_FILENAME);
            if bundle_res.is_file() {
                return Ok(Some(bundle_res));
            }
        }
        // Adjacent sidecar in the same folder
        let adjacent = parent.join(BUNDLE_PAYLOAD_FILENAME);
        if adjacent.is_file() {
            return Ok(Some(adjacent));
        }
    }
    let sidecar = PathBuf::from(format!("{}.skydinst", exe_path.display()));
    if sidecar.is_file() {
        return Ok(Some(sidecar));
    }
    Ok(None)
}

/// Inspects an executable for a valid, SHA-256-verified embedded `SKYDINST` payload.
/// Returns `Ok(None)` if the binary is an unpacked stub, or `Err` if tampered/corrupted.
pub fn inspect_embedded_payload(exe_path: &Path) -> AppResult<Option<EmbeddedPayloadInfo>> {
    let mut f = File::open(exe_path)?;
    let total_len = f.metadata()?.len();
    if total_len < FOOTER_SIZE {
        return Ok(None);
    }

    f.seek(SeekFrom::End(-(FOOTER_SIZE as i64)))?;
    let mut footer = [0u8; FOOTER_SIZE as usize];
    f.read_exact(&mut footer)?;
    if footer[48..56] != FOOTER_MAGIC {
        return Ok(None);
    }

    let payload_offset = u64::from_le_bytes(footer[0..8].try_into().unwrap());
    let payload_len = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    let expected_digest = &footer[16..48];

    if payload_offset == 0
        || payload_len == 0
        || payload_offset.checked_add(payload_len) != Some(total_len - FOOTER_SIZE)
    {
        return Err(AppError::Internal(
            "Corrupted installer footer offsets detected.".into(),
        ));
    }

    f.seek(SeekFrom::Start(payload_offset))?;
    let mut archive_bytes = vec![0u8; payload_len as usize];
    f.read_exact(&mut archive_bytes)?;

    let mut hasher = Sha256::new();
    hasher.update(&archive_bytes);
    let actual_digest: [u8; 32] = hasher.finalize().into();
    if actual_digest.as_slice() != expected_digest {
        return Err(AppError::Internal(
            "Installer payload SHA-256 integrity check FAILED! The installer file may be corrupted or tampered with."
                .into(),
        ));
    }

    let mut archive = ZipArchive::new(Cursor::new(archive_bytes))
        .map_err(|e| AppError::Internal(format!("Invalid embedded ZIP archive: {}", e)))?;
    let mut manifest_entry = archive
        .by_name(MANIFEST_ENTRY_NAME)
        .map_err(|e| AppError::Internal(format!("Missing installer manifest: {}", e)))?;
    let mut manifest_raw = String::new();
    manifest_entry.read_to_string(&mut manifest_raw)?;
    let manifest: PayloadManifest = serde_json::from_str(&manifest_raw)?;

    Ok(Some(EmbeddedPayloadInfo {
        stub_len: payload_offset,
        payload_offset,
        payload_len,
        archive_sha256: hex_encode(&actual_digest),
        manifest,
    }))
}

/// Extracts and per-file SHA-256 verifies an embedded self-extracting payload into `dest_dir`.
pub fn extract_verified_payload<F>(
    exe_path: &Path,
    dest_dir: &Path,
    mut on_file: F,
) -> AppResult<PayloadManifest>
where
    F: FnMut(usize, usize, &str),
{
    let info = inspect_embedded_payload(exe_path)?.ok_or_else(|| {
        AppError::InvalidInput(
            "No embedded payload attached to this binary (use --source-dir during development)."
                .into(),
        )
    })?;

    let mut f = File::open(exe_path)?;
    f.seek(SeekFrom::Start(info.payload_offset))?;
    let mut archive_bytes = vec![0u8; info.payload_len as usize];
    f.read_exact(&mut archive_bytes)?;

    let mut archive = ZipArchive::new(Cursor::new(archive_bytes))
        .map_err(|e| AppError::Internal(format!("Failed reading payload zip: {}", e)))?;

    fs::create_dir_all(dest_dir)?;
    let total = info.manifest.files.len();

    for (idx, rec) in info.manifest.files.iter().enumerate() {
        let rel = validate_safe_rel_path(&rec.rel_path)?;
        on_file(idx + 1, total, &rec.rel_path);

        let mut entry = archive.by_name(&rec.rel_path).map_err(|e| {
            AppError::Internal(format!(
                "Manifest file '{}' missing from payload archive: {}",
                rec.rel_path, e
            ))
        })?;

        let out_path = dest_dir.join(&rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut data = Vec::with_capacity(rec.size_bytes as usize);
        entry.read_to_end(&mut data)?;

        let actual_sha = sha256_bytes_hex(&data);
        if actual_sha != rec.sha256 {
            return Err(AppError::Internal(format!(
                "Per-file SHA-256 mismatch for '{}': expected {}, got {}",
                rec.rel_path, rec.sha256, actual_sha
            )));
        }

        fs::write(&out_path, &data)?;
        #[cfg(unix)]
        if rec.executable {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755));
        }
    }

    Ok(info.manifest)
}

/// Copies an unpacked source directory into `dest_dir` and returns a generated `PayloadManifest`
/// (development fallback when running an unpacked `open-skydive-setup` binary).
pub fn stage_from_source_dir<F>(
    source_dir: &Path,
    dest_dir: &Path,
    mut on_file: F,
) -> AppResult<PayloadManifest>
where
    F: FnMut(usize, usize, &str),
{
    if !source_dir.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Source directory not found: '{}'",
            source_dir.display()
        )));
    }
    let mut files = Vec::new();
    collect_payload_files(source_dir, source_dir, &mut files)?;
    if files.is_empty() {
        return Err(AppError::InvalidInput(format!(
            "Source directory '{}' is empty",
            source_dir.display()
        )));
    }
    fs::create_dir_all(dest_dir)?;
    let total = files.len();
    let mut recs = Vec::with_capacity(total);
    let mut total_bytes = 0u64;

    for (idx, (rel_str, abs_src)) in files.iter().enumerate() {
        let rel = validate_safe_rel_path(rel_str)?;
        on_file(idx + 1, total, rel_str);
        let bytes = fs::read(abs_src)?;
        let sha = sha256_bytes_hex(&bytes);
        let size = bytes.len() as u64;
        total_bytes = total_bytes.saturating_add(size);
        let exec = is_likely_executable(rel_str);

        let dst = dest_dir.join(&rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dst, &bytes)?;
        #[cfg(unix)]
        if exec {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
        }

        recs.push(InstalledFileRecord {
            rel_path: rel_str.clone(),
            sha256: sha,
            size_bytes: size,
            executable: exec,
        });
    }

    Ok(PayloadManifest {
        schema_version: 1,
        app_name: "Open Skydive".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        target_os: std::env::consts::OS.into(),
        target_arch: std::env::consts::ARCH.into(),
        total_uncompressed_bytes: total_bytes,
        files: recs,
    })
}

/// Copies ONLY the executable stub (without appended payload) to `dest_path`, keeping
/// installed `Uninstall.exe` lightweight (~5 MB instead of duplicating the compressed payload).
pub fn copy_unpacked_stub(exe_path: &Path, dest_path: &Path) -> AppResult<u64> {
    let stub_len = read_stub_length(exe_path)?;
    let mut src = File::open(exe_path)?;
    let mut dst = File::create(dest_path)?;
    let mut remaining = stub_len;
    let mut chunk = [0u8; 64 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(chunk.len());
        let n = src.read(&mut chunk[..to_read])?;
        if n == 0 {
            break;
        }
        dst.write_all(&chunk[..n])?;
        remaining -= n as u64;
    }
    dst.flush()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dest_path, fs::Permissions::from_mode(0o755));
    }
    Ok(stub_len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn packs_verifies_extracts_and_detects_tampering_in_self_extracting_installer() {
        let tmp = tempdir().unwrap();
        let stub = tmp.path().join("stub.exe");
        fs::write(&stub, b"MZ-FAKE-PE-STUB-HEADER-1234567890").unwrap();

        let payload_dir = tmp.path().join("payload");
        fs::create_dir_all(&payload_dir).unwrap();
        fs::write(payload_dir.join("open-skydive.exe"), b"GUI-BINARY-BYTES").unwrap();
        fs::write(payload_dir.join("skydive.exe"), b"CLI-BINARY-BYTES").unwrap();
        fs::write(payload_dir.join("LICENSE"), b"MIT License").unwrap();

        let packed = tmp.path().join("Open-Skydive_0.7.11_x64-setup.exe");
        let info = pack_self_extracting_installer(&stub, &payload_dir, "0.7.11", &packed).unwrap();
        assert_eq!(info.manifest.version, "0.7.11");
        assert_eq!(info.manifest.files.len(), 3);
        assert_eq!(info.stub_len, 33);

        // Unpacked stub returns None
        assert!(inspect_embedded_payload(&stub).unwrap().is_none());

        // Packed binary passes SHA-256 verification
        let inspected = inspect_embedded_payload(&packed).unwrap().unwrap();
        assert_eq!(inspected.archive_sha256, info.archive_sha256);

        // Extract and verify contents
        let out_dir = tmp.path().join("extracted");
        let mut seen = Vec::new();
        let manifest = extract_verified_payload(&packed, &out_dir, |_, _, name| {
            seen.push(name.to_string());
        })
        .unwrap();
        assert_eq!(manifest.files.len(), 3);
        assert_eq!(seen.len(), 3);
        assert_eq!(
            fs::read(out_dir.join("skydive.exe")).unwrap(),
            b"CLI-BINARY-BYTES"
        );

        // Copy unpacked stub strips the payload cleanly
        let uninst = tmp.path().join("Uninstall.exe");
        let copied = copy_unpacked_stub(&packed, &uninst).unwrap();
        assert_eq!(copied, 33);
        assert!(inspect_embedded_payload(&uninst).unwrap().is_none());

        // Flip 1 byte inside embedded archive -> SHA-256 verification MUST FAIL!
        let mut corrupted = fs::read(&packed).unwrap();
        corrupted[40] ^= 0xFF;
        let bad_exe = tmp.path().join("tampered.exe");
        fs::write(&bad_exe, &corrupted).unwrap();
        let err = inspect_embedded_payload(&bad_exe).unwrap_err();
        assert!(err.to_string().contains("SHA-256"));
    }

    #[test]
    fn rejects_path_traversal_and_absolute_payload_paths() {
        assert!(validate_safe_rel_path("../evil.exe").is_err());
        assert!(validate_safe_rel_path("a/../../evil.exe").is_err());
        assert!(validate_safe_rel_path("/etc/passwd").is_err());
        assert!(validate_safe_rel_path("C:\\Windows\\evil.exe").is_err());
        assert!(validate_safe_rel_path("").is_err());
        assert_eq!(
            validate_safe_rel_path("bin/skydive.exe").unwrap(),
            PathBuf::from("bin/skydive.exe")
        );
    }

    #[test]
    fn packs_verifies_and_resolves_standalone_macos_bundle_payload_container() {
        let tmp = tempdir().unwrap();
        let payload_dir = tmp.path().join("stage-macos");
        fs::create_dir_all(&payload_dir).unwrap();
        fs::write(payload_dir.join("open-skydive"), b"ARM64-MACHO-GUI").unwrap();
        fs::write(payload_dir.join("skydive"), b"ARM64-MACHO-CLI").unwrap();

        let app_bundle = tmp.path().join("Open Skydive Installer.app");
        let macos_dir = app_bundle.join("Contents/MacOS");
        let res_dir = app_bundle.join("Contents/Resources");
        fs::create_dir_all(&macos_dir).unwrap();
        fs::create_dir_all(&res_dir).unwrap();

        let pristine_setup = macos_dir.join("open-skydive-setup");
        fs::write(&pristine_setup, b"PRISTINE-SIGNED-ARM64-MACHO").unwrap();

        let container = res_dir.join(BUNDLE_PAYLOAD_FILENAME);
        let info = pack_standalone_payload_container(&payload_dir, "0.8.2", &container).unwrap();
        assert_eq!(info.stub_len, 8);
        assert_eq!(info.manifest.version, "0.8.2");
        assert_eq!(info.manifest.files.len(), 2);

        // Resolving from pristine signed binary finds ../Resources/installer-payload.skydinst
        let resolved = resolve_installer_payload_path(&pristine_setup).unwrap().unwrap();
        assert_eq!(resolved, container);

        // Extracts cleanly with SHA-256 verification
        let out_dir = tmp.path().join("extracted-mac");
        let manifest = extract_verified_payload(&resolved, &out_dir, |_, _, _| {}).unwrap();
        assert_eq!(manifest.version, "0.8.2");
        assert_eq!(fs::read(out_dir.join("skydive")).unwrap(), b"ARM64-MACHO-CLI");

        // Tampering with container triggers SHA-256 failure
        let mut bad = fs::read(&container).unwrap();
        bad[16] ^= 0xAA;
        let bad_path = tmp.path().join("bad.skydinst");
        fs::write(&bad_path, &bad).unwrap();
        assert!(inspect_embedded_payload(&bad_path).is_err());
    }
}
