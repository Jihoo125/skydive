use crate::cli::{default_app_data_dir, install_cli_to_path, uninstall_cli_from_path};
use crate::error::{AppError, AppResult};
use crate::installer::payload::{
    copy_unpacked_stub, extract_verified_payload, resolve_installer_payload_path, sha256_file_hex,
    stage_from_source_dir, validate_safe_rel_path,
};
use crate::installer::platform::{
    create_os_shortcuts, detect_running_app_processes, register_os_uninstaller,
    remove_os_shortcuts, schedule_windows_self_delete, terminate_running_app_processes,
    unregister_os_uninstaller,
};
use crate::installer::{
    InstallIntegrityReport, InstallOptions, InstallProgressEvent, InstallReceipt, InstallResult,
    InstallStage, InstalledFileRecord, UninstallOptions, UninstallResult,
};
use chrono::Utc;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const RECEIPT_FILENAME: &str = "install-receipt.json";

pub fn uninstaller_filename() -> &'static str {
    if cfg!(windows) {
        "Uninstall.exe"
    } else {
        "open-skydive-uninstall"
    }
}

/// Returns the default per-user installation directory (requires zero admin/UAC elevation).
pub fn default_install_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            if !local_app.trim().is_empty() {
                return PathBuf::from(local_app).join("Programs").join("Open Skydive");
            }
        }
        PathBuf::from("C:\\Program Files\\Open Skydive")
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join("Applications").join("Open Skydive");
            }
        }
        PathBuf::from("/Applications/Open Skydive")
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("open-skydive");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join(".local/share/open-skydive");
            }
        }
        PathBuf::from("/opt/open-skydive")
    }
}

/// Rejects dangerous install targets (empty paths, filesystem root, bare drive root, parent traversal).
pub fn validate_install_dir(dir: &Path) -> AppResult<()> {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Installation directory cannot be empty.".into(),
        ));
    }
    // Check traversal with BOTH '/' and '\' so validation behaves identically on Windows, Linux & macOS.
    let norm = trimmed.replace('\\', "/");
    if dir.components().any(|c| matches!(c, Component::ParentDir))
        || norm.split('/').any(|seg| seg == "..")
    {
        return Err(AppError::PermissionDenied(
            "Installation directory cannot contain '..' traversal segments.".into(),
        ));
    }
    // Reject bare Windows drive root like "C:", "C:/", "C:\" on all platforms
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = norm[2..].trim_matches('/');
        if rest.is_empty() {
            return Err(AppError::PermissionDenied(format!(
                "Refusing to install directly into drive root '{}'.",
                dir.display()
            )));
        }
    }
    let normal_count = dir
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if normal_count == 0 {
        return Err(AppError::PermissionDenied(format!(
            "Refusing to install directly into filesystem root '{}'.",
            dir.display()
        )));
    }
    Ok(())
}

pub fn read_existing_receipt(install_dir: &Path) -> Option<InstallReceipt> {
    let raw = fs::read_to_string(install_dir.join(RECEIPT_FILENAME)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Verifies every installed file recorded in `install-receipt.json` against its SHA-256 hash.
pub fn verify_installed_files(install_dir: &Path) -> AppResult<InstallIntegrityReport> {
    validate_install_dir(install_dir)?;
    let receipt = read_existing_receipt(install_dir).ok_or_else(|| {
        AppError::InvalidInput(format!(
            "No Open Skydive installation receipt found in '{}'.",
            install_dir.display()
        ))
    })?;

    let mut verified_ok = 0usize;
    let mut missing_files = Vec::new();
    let mut corrupted_files = Vec::new();

    for rec in &receipt.files {
        let Ok(rel) = validate_safe_rel_path(&rec.rel_path) else {
            corrupted_files.push(rec.rel_path.clone());
            continue;
        };
        let path = install_dir.join(&rel);
        if !path.is_file() {
            missing_files.push(rec.rel_path.clone());
            continue;
        }
        match sha256_file_hex(&path) {
            Ok(sha) if sha == rec.sha256 => verified_ok += 1,
            _ => corrupted_files.push(rec.rel_path.clone()),
        }
    }

    let intact = missing_files.is_empty() && corrupted_files.is_empty();
    Ok(InstallIntegrityReport {
        version: receipt.version,
        install_dir: install_dir.to_string_lossy().to_string(),
        total_files: receipt.files.len(),
        verified_ok,
        missing_files,
        corrupted_files,
        intact,
    })
}

/// Modifies post-install PATH and OS shortcut configuration in place and updates `install-receipt.json`.
pub fn apply_modify_options(
    install_dir: &Path,
    add_to_path: bool,
    start_menu_shortcut: bool,
    desktop_shortcut: bool,
) -> AppResult<InstallReceipt> {
    validate_install_dir(install_dir)?;
    let mut receipt = read_existing_receipt(install_dir).ok_or_else(|| {
        AppError::InvalidInput(format!(
            "No Open Skydive installation found in '{}'.",
            install_dir.display()
        ))
    })?;

    let dir_str = install_dir.to_string_lossy().to_string();
    if add_to_path {
        let _ = install_cli_to_path(Some(&dir_str));
    } else {
        let _ = uninstall_cli_from_path(Some(&dir_str));
    }

    remove_os_shortcuts();
    if start_menu_shortcut || desktop_shortcut {
        let _ = create_os_shortcuts(install_dir, start_menu_shortcut, desktop_shortcut);
    }

    receipt.added_to_path = add_to_path;
    receipt.start_menu_shortcut = start_menu_shortcut;
    receipt.desktop_shortcut = desktop_shortcut;
    fs::write(
        install_dir.join(RECEIPT_FILENAME),
        serde_json::to_string_pretty(&receipt)?,
    )?;
    Ok(receipt)
}

fn emit_step<F: FnMut(InstallProgressEvent)>(
    cb: &mut F,
    stage: InstallStage,
    fraction: f32,
    msg: impl Into<String>,
) {
    cb(InstallProgressEvent {
        stage,
        fraction: fraction.clamp(0.0, 1.0),
        message: msg.into(),
    });
}

/// Executes a transactional, verified installation into `opts.install_dir` with automatic rollback on failure.
pub fn execute_install<F>(opts: &InstallOptions, mut on_progress: F) -> AppResult<InstallResult>
where
    F: FnMut(InstallProgressEvent),
{
    emit_step(
        &mut on_progress,
        InstallStage::Validating,
        0.05,
        format!("Validating installation target '{}'...", opts.install_dir.display()),
    );
    validate_install_dir(&opts.install_dir)?;

    // Check for running Open Skydive instances that could lock binaries during upgrade
    if opts.register_os_uninstaller {
        let running = detect_running_app_processes();
        if !running.is_empty() {
            if opts.force_close_running {
                emit_step(
                    &mut on_progress,
                    InstallStage::Validating,
                    0.08,
                    format!("Closing {} running Open Skydive process(es)...", running.len()),
                );
                terminate_running_app_processes(&running);
            } else {
                let list = running
                    .iter()
                    .map(|p| format!("{} (PID {})", p.name, p.pid))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(AppError::InvalidInput(format!(
                    "Open Skydive is currently running ({}). Close it first or enable 'Close Running App & Retry' (--force-close).",
                    list
                )));
            }
        }
    }

    let previous_version = read_existing_receipt(&opts.install_dir).map(|r| r.version);
    if let Some(prev) = &previous_version {
        emit_step(
            &mut on_progress,
            InstallStage::Validating,
            0.10,
            format!("Detected existing Open Skydive v{} — preparing upgrade...", prev),
        );
    }

    fs::create_dir_all(&opts.install_dir)?;
    let stage_dir = opts
        .install_dir
        .join(format!(".skydive-stage-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&stage_dir)?;

    let self_exe = match &opts.self_exe_override {
        Some(p) => p.clone(),
        None => std::env::current_exe()?,
    };

    emit_step(
        &mut on_progress,
        InstallStage::VerifyingPayload,
        0.18,
        "Verifying installer payload SHA-256 integrity...",
    );

    let extract_res = if let Some(src) = &opts.source_dir {
        stage_from_source_dir(src, &stage_dir, |idx, total, name| {
            let frac = 0.20 + 0.45 * (idx as f32 / total.max(1) as f32);
            emit_step(
                &mut on_progress,
                InstallStage::Extracting,
                frac,
                format!("Staging ({}/{}) {}...", idx, total, name),
            );
        })
    } else {
        let payload_src = resolve_installer_payload_path(&self_exe)?
            .unwrap_or_else(|| self_exe.clone());
        extract_verified_payload(&payload_src, &stage_dir, |idx, total, name| {
            let frac = 0.20 + 0.45 * (idx as f32 / total.max(1) as f32);
            emit_step(
                &mut on_progress,
                InstallStage::Extracting,
                frac,
                format!("Extracting & verifying ({}/{}) {}...", idx, total, name),
            );
        })
    };

    let manifest = match extract_res {
        Ok(m) => m,
        Err(e) => {
            emit_step(
                &mut on_progress,
                InstallStage::RollingBack,
                0.0,
                "Payload verification/extraction failed — cleaning staging area...",
            );
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(e);
        }
    };

    emit_step(
        &mut on_progress,
        InstallStage::FinalizingFiles,
        0.70,
        "Installing verified binaries into target directory...",
    );

    let mut installed_records: Vec<InstalledFileRecord> = Vec::with_capacity(manifest.files.len() + 1);
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut newly_written: Vec<PathBuf> = Vec::new();

    let commit_result: AppResult<()> = (|| {
        for rec in &manifest.files {
            let rel = validate_safe_rel_path(&rec.rel_path)?;
            let staged_file = stage_dir.join(&rel);
            let final_file = opts.install_dir.join(&rel);
            if let Some(parent) = final_file.parent() {
                fs::create_dir_all(parent)?;
            }
            if final_file.exists() {
                let bak = final_file.with_extension(format!("prev-{}", uuid::Uuid::new_v4()));
                fs::rename(&final_file, &bak)?;
                backups.push((final_file.clone(), bak));
            }
            fs::rename(&staged_file, &final_file)?;
            newly_written.push(final_file);
            installed_records.push(rec.clone());
        }

        // Place lightweight unpacked uninstaller copy in install_dir (unless same path as self_exe)
        let uninst_name = uninstaller_filename();
        let uninst_path = opts.install_dir.join(uninst_name);
        let same_exe = fs::canonicalize(&self_exe)
            .ok()
            .zip(fs::canonicalize(&uninst_path).ok())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        if !same_exe && self_exe.is_file() {
            let tmp_uninst = stage_dir.join(uninst_name);
            let stub_bytes = copy_unpacked_stub(&self_exe, &tmp_uninst)?;
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("/usr/bin/codesign")
                    .args(["--force", "--sign", "-"])
                    .arg(&tmp_uninst)
                    .status();
            }
            let uninst_size = fs::metadata(&tmp_uninst).map(|m| m.len()).unwrap_or(stub_bytes);
            let uninst_sha = sha256_file_hex(&tmp_uninst)?;
            if uninst_path.exists() {
                let bak = uninst_path.with_extension(format!("prev-{}", uuid::Uuid::new_v4()));
                fs::rename(&uninst_path, &bak)?;
                backups.push((uninst_path.clone(), bak));
            }
            fs::rename(&tmp_uninst, &uninst_path)?;
            newly_written.push(uninst_path);
            installed_records.push(InstalledFileRecord {
                rel_path: uninst_name.to_string(),
                sha256: uninst_sha,
                size_bytes: uninst_size,
                executable: true,
            });
        }
        Ok(())
    })();

    if let Err(err) = commit_result {
        emit_step(
            &mut on_progress,
            InstallStage::RollingBack,
            0.0,
            format!("Install error ({}); rolling back previous state...", err),
        );
        for p in newly_written.iter().rev() {
            let _ = fs::remove_file(p);
        }
        for (orig, bak) in backups.into_iter().rev() {
            let _ = fs::rename(bak, orig);
        }
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(err);
    }

    // Commit succeeded — discard old backups and staging folder
    for (_, bak) in backups {
        let _ = fs::remove_file(bak);
    }
    let _ = fs::remove_dir_all(&stage_dir);

    emit_step(
        &mut on_progress,
        InstallStage::ConfiguringOs,
        0.85,
        "Configuring CLI PATH and OS integration...",
    );

    let mut path_added = false;
    let mut shortcuts_created = Vec::new();
    let total_bytes: u64 = installed_records.iter().map(|r| r.size_bytes).sum();

    if opts.register_os_uninstaller {
        if opts.add_to_path {
            let dir_str = opts.install_dir.to_string_lossy().to_string();
            if install_cli_to_path(Some(&dir_str)).is_ok() {
                path_added = true;
            }
        }
        if opts.create_start_menu_shortcut || opts.create_desktop_shortcut {
            if let Ok(sc) = create_os_shortcuts(
                &opts.install_dir,
                opts.create_start_menu_shortcut,
                opts.create_desktop_shortcut,
            ) {
                shortcuts_created = sc;
            }
        }
        let _ = register_os_uninstaller(&opts.install_dir, &manifest.version, total_bytes);
    }

    emit_step(
        &mut on_progress,
        InstallStage::WritingReceipt,
        0.95,
        "Writing installation receipt...",
    );

    let receipt = InstallReceipt {
        schema_version: 1,
        app_name: "Open Skydive".to_string(),
        version: manifest.version.clone(),
        target_os: manifest.target_os.clone(),
        target_arch: manifest.target_arch.clone(),
        install_dir: opts.install_dir.to_string_lossy().to_string(),
        installed_at: Utc::now(),
        added_to_path: path_added,
        start_menu_shortcut: opts.create_start_menu_shortcut,
        desktop_shortcut: opts.create_desktop_shortcut,
        files: installed_records.clone(),
    };
    fs::write(
        opts.install_dir.join(RECEIPT_FILENAME),
        serde_json::to_string_pretty(&receipt)?,
    )?;

    emit_step(
        &mut on_progress,
        InstallStage::Completed,
        1.0,
        format!("Open Skydive v{} installed cleanly!", manifest.version),
    );

    Ok(InstallResult {
        install_dir: opts.install_dir.to_string_lossy().to_string(),
        version: manifest.version,
        previous_version,
        files_installed: installed_records.len(),
        total_bytes,
        added_to_path: path_added,
        shortcuts_created,
    })
}

/// Safely uninstalls ONLY files recorded in `install-receipt.json` (never deletes unrelated user files).
pub fn execute_uninstall<F>(opts: &UninstallOptions, mut on_progress: F) -> AppResult<UninstallResult>
where
    F: FnMut(InstallProgressEvent),
{
    emit_step(
        &mut on_progress,
        InstallStage::Validating,
        0.10,
        format!("Inspecting installation at '{}'...", opts.install_dir.display()),
    );
    validate_install_dir(&opts.install_dir)?;

    let receipt = read_existing_receipt(&opts.install_dir);
    let mut path_removed = false;

    if opts.unregister_os {
        let running = detect_running_app_processes();
        if !running.is_empty() && opts.force_close_running {
            terminate_running_app_processes(&running);
        }
        emit_step(
            &mut on_progress,
            InstallStage::ConfiguringOs,
            0.30,
            "Removing shortcuts, Add/Remove Programs registration & PATH...",
        );
        remove_os_shortcuts();
        unregister_os_uninstaller();
        let dir_str = opts.install_dir.to_string_lossy().to_string();
        if let Ok((_, changed)) = uninstall_cli_from_path(Some(&dir_str)) {
            path_removed = changed;
        }
    }

    let current_exe_canon = std::env::current_exe()
        .ok()
        .and_then(|p| fs::canonicalize(p).ok());

    let rel_paths: Vec<String> = match &receipt {
        Some(r) => r.files.iter().map(|f| f.rel_path.clone()).collect(),
        None => vec![
            if cfg!(windows) { "open-skydive.exe" } else { "open-skydive" }.into(),
            if cfg!(windows) { "skydive.exe" } else { "skydive" }.into(),
            "icon.ico".into(),
            "LICENSE".into(),
            uninstaller_filename().into(),
        ],
    };

    let mut files_removed = 0usize;
    let mut deferred_self_delete = false;
    let total = rel_paths.len().max(1);

    for (idx, rel_str) in rel_paths.iter().enumerate() {
        let Ok(rel) = validate_safe_rel_path(rel_str) else {
            continue;
        };
        let target = opts.install_dir.join(&rel);
        if !target.exists() {
            continue;
        }
        emit_step(
            &mut on_progress,
            InstallStage::FinalizingFiles,
            0.40 + 0.45 * ((idx + 1) as f32 / total as f32),
            format!("Removing {}...", rel_str),
        );

        let is_self = current_exe_canon
            .as_ref()
            .zip(fs::canonicalize(&target).ok().as_ref())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        if is_self && cfg!(windows) {
            schedule_windows_self_delete(&target, &opts.install_dir);
            deferred_self_delete = true;
            continue;
        }

        if fs::remove_file(&target).is_ok() {
            files_removed += 1;
        }
    }

    let receipt_path = opts.install_dir.join(RECEIPT_FILENAME);
    if receipt_path.is_file() && fs::remove_file(&receipt_path).is_ok() {
        files_removed += 1;
    }

    // Attempt to remove install_dir ONLY if it is now empty (preserves any unrelated user files)
    let _ = fs::remove_dir(&opts.install_dir);

    let mut user_data_removed = false;
    if opts.remove_user_data {
        let data_dir = default_app_data_dir();
        if data_dir.is_dir() && fs::remove_dir_all(&data_dir).is_ok() {
            user_data_removed = true;
        }
    }

    emit_step(
        &mut on_progress,
        InstallStage::Completed,
        1.0,
        "Open Skydive uninstalled cleanly.",
    );

    Ok(UninstallResult {
        install_dir: opts.install_dir.to_string_lossy().to_string(),
        files_removed,
        path_removed,
        user_data_removed,
        deferred_self_delete,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::payload::pack_self_extracting_installer;
    use tempfile::tempdir;

    #[test]
    fn transactional_install_upgrade_and_receipt_bounded_uninstall_preserve_user_files() {
        let tmp = tempdir().unwrap();
        let stub = tmp.path().join("stub-setup.exe");
        fs::write(&stub, b"FAKE-SETUP-STUB-v1").unwrap();

        let payload_v1 = tmp.path().join("payload_v1");
        fs::create_dir_all(&payload_v1).unwrap();
        fs::write(payload_v1.join("open-skydive.exe"), b"GUI-v0.7.10").unwrap();
        fs::write(payload_v1.join("skydive.exe"), b"CLI-v0.7.10").unwrap();

        let installer_v1 = tmp.path().join("setup_v1.exe");
        pack_self_extracting_installer(&stub, &payload_v1, "0.7.10", &installer_v1).unwrap();

        let install_dir = tmp.path().join("InstallTarget");
        let opts_v1 = InstallOptions {
            install_dir: install_dir.clone(),
            source_dir: None,
            self_exe_override: Some(installer_v1),
            add_to_path: false,
            create_start_menu_shortcut: false,
            create_desktop_shortcut: false,
            register_os_uninstaller: false,
            force_close_running: false,
        };
        let r1 = execute_install(&opts_v1, |_| {}).unwrap();
        assert_eq!(r1.version, "0.7.10");
        assert_eq!(r1.previous_version, None);
        assert!(install_dir.join("open-skydive.exe").is_file());
        assert!(install_dir.join(uninstaller_filename()).is_file());
        assert!(install_dir.join(RECEIPT_FILENAME).is_file());

        // Drop an unrelated user note in the folder — uninstall MUST preserve it!
        fs::write(install_dir.join("my-custom-notes.txt"), b"keep me").unwrap();

        // Upgrade to v0.7.11
        let payload_v2 = tmp.path().join("payload_v2");
        fs::create_dir_all(&payload_v2).unwrap();
        fs::write(payload_v2.join("open-skydive.exe"), b"GUI-v0.7.11-NEW").unwrap();
        fs::write(payload_v2.join("skydive.exe"), b"CLI-v0.7.11-NEW").unwrap();
        let installer_v2 = tmp.path().join("setup_v2.exe");
        pack_self_extracting_installer(&stub, &payload_v2, "0.7.11", &installer_v2).unwrap();

        let opts_v2 = InstallOptions {
            self_exe_override: Some(installer_v2),
            ..opts_v1
        };
        let r2 = execute_install(&opts_v2, |_| {}).unwrap();
        assert_eq!(r2.version, "0.7.11");
        assert_eq!(r2.previous_version.as_deref(), Some("0.7.10"));
        assert_eq!(
            fs::read(install_dir.join("open-skydive.exe")).unwrap(),
            b"GUI-v0.7.11-NEW"
        );

        // Uninstall removes managed files + receipt, preserves my-custom-notes.txt
        let u = execute_uninstall(
            &UninstallOptions {
                install_dir: install_dir.clone(),
                remove_user_data: false,
                unregister_os: false,
                force_close_running: false,
            },
            |_| {},
        )
        .unwrap();
        assert!(u.files_removed >= 3);
        assert!(!install_dir.join("open-skydive.exe").exists());
        assert!(!install_dir.join(RECEIPT_FILENAME).exists());
        assert!(install_dir.join("my-custom-notes.txt").is_file());
    }

    #[test]
    fn validates_install_directory_safety() {
        assert!(validate_install_dir(Path::new("")).is_err());
        assert!(validate_install_dir(Path::new("/")).is_err());
        assert!(validate_install_dir(Path::new("C:\\")).is_err());
        assert!(validate_install_dir(Path::new("C:\\Users\\foo\\..\\bar")).is_err());
        assert!(validate_install_dir(Path::new("/Users/me/foo/../bar")).is_err());
        assert!(validate_install_dir(Path::new("C:\\Users\\iris8\\Programs\\Open Skydive")).is_ok());
        assert!(validate_install_dir(Path::new("/Users/me/Applications/Open Skydive")).is_ok());
    }

    #[test]
    fn integrity_checker_detects_intact_corrupted_and_missing_files() {
        let tmp = tempdir().unwrap();
        let stub = tmp.path().join("stub.exe");
        fs::write(&stub, b"STUB").unwrap();
        let payload = tmp.path().join("payload");
        fs::create_dir_all(&payload).unwrap();
        fs::write(payload.join("open-skydive.exe"), b"GOOD-GUI-BYTES").unwrap();
        fs::write(payload.join("skydive.exe"), b"GOOD-CLI-BYTES").unwrap();

        let packed = tmp.path().join("packed.exe");
        pack_self_extracting_installer(&stub, &payload, "0.7.14", &packed).unwrap();

        let dir = tmp.path().join("Installed");
        execute_install(
            &InstallOptions {
                install_dir: dir.clone(),
                source_dir: None,
                self_exe_override: Some(packed),
                add_to_path: false,
                create_start_menu_shortcut: false,
                create_desktop_shortcut: false,
                register_os_uninstaller: false,
                force_close_running: false,
            },
            |_| {},
        )
        .unwrap();

        // 1. Fresh install is 100% intact
        let r1 = verify_installed_files(&dir).unwrap();
        assert!(r1.intact);
        assert_eq!(r1.verified_ok, r1.total_files);

        // 2. Corrupt 1 binary + delete 1 binary -> both detected
        fs::write(dir.join("open-skydive.exe"), b"TAMPERED").unwrap();
        fs::remove_file(dir.join("skydive.exe")).unwrap();
        let r2 = verify_installed_files(&dir).unwrap();
        assert!(!r2.intact);
        assert_eq!(r2.corrupted_files, vec!["open-skydive.exe".to_string()]);
        assert_eq!(r2.missing_files, vec!["skydive.exe".to_string()]);
    }
}
