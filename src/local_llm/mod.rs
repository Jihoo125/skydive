pub mod hardware;
pub mod installer;
pub mod process;

use crate::ai::EndpointManager;
use crate::error::{AppError, AppResult};
use crate::local_llm::hardware::{
    detect_hardware_profile, find_model_spec, recommend_models, select_best_backend,
    verify_model_vision_compatibility, BackendSelection, HardwareProfile, LocalBackend,
    ModelRecommendation, PlatformTarget,
};
use crate::local_llm::installer::{
    cleanup_partial_downloads, download_vision_model_pair, install_llama_cpp_binary,
    list_installed_models, load_installed_binary_manifest, load_installed_model_manifest,
    validate_installed_model_files, validate_mirror_base_url, InstalledBinaryManifest,
    InstalledModelManifest, LocalLlmPaths, LocalLlmProgressEvent, ProgressCallback,
};
use crate::local_llm::process::{
    allocate_localhost_port, is_managed_process_alive, probe_local_server_health,
    read_runtime_file, remove_runtime_file, spawn_detached_cli_server, terminate_verified_pid,
    write_runtime_file, LlamaProcessController, LlamaServerLaunchConfig, ProcessStatusView,
    LOCALHOST_BIND_ADDR,
};
pub use crate::local_llm::process::LocalServerState;
use crate::logging::DiagnosticLogger;
use crate::models::{
    ApiProtocol, EndpointConfig, EndpointUpsertRequest, LocalLlmSettings, ModelCapabilities,
};
use crate::storage::Database;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const LOCAL_MANAGED_PROVIDER_NAME: &str = "local-llama-cpp";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalLlmStatusSnapshot {
    pub settings: LocalLlmSettings,
    pub hardware: HardwareProfile,
    pub backend: BackendSelection,
    pub recommendations: Vec<ModelRecommendation>,
    pub installed_binary: Option<InstalledBinaryManifest>,
    pub installed_models: Vec<InstalledModelManifest>,
    pub server: ProcessStatusView,
    pub download_progress: Option<LocalLlmProgressEvent>,
    pub managed_endpoint_exists: bool,
    pub data_root: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalLlmInstallRequest {
    /// Explicit user confirmation before initiating downloads (required to be `true`).
    pub confirmed: bool,
    pub model_id: Option<String>,
    pub backend_override: Option<String>,
    pub hf_mirror_base_url: Option<String>,
    pub release_tag: Option<String>,
    #[serde(default)]
    pub install_binary: bool,
    #[serde(default)]
    pub install_model: bool,
    #[serde(default)]
    pub force_reinstall_binary: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalLlmUninstallRequest {
    /// Explicit user confirmation before deleting any managed local LLM files or config.
    pub confirmed: bool,
    pub remove_binaries: bool,
    pub remove_models: bool,
    pub remove_endpoint: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalHealthReport {
    pub ok: bool,
    pub binary_ok: bool,
    pub model_ok: bool,
    pub server_running: bool,
    pub endpoint_registered: bool,
    pub health_probe_ok: bool,
    pub active_model_id: String,
    pub endpoint_url: Option<String>,
    pub summary: String,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalLlmUninstallResult {
    pub stopped_server: bool,
    pub removed_binaries: bool,
    pub removed_models: bool,
    pub removed_endpoint: bool,
    pub summary: String,
}

struct DownloadControl {
    cancel: Option<CancellationToken>,
    progress: Option<LocalLlmProgressEvent>,
}

struct LocalLlmInner {
    db: Database,
    endpoints: EndpointManager,
    logger: DiagnosticLogger,
    paths: LocalLlmPaths,
    process: LlamaProcessController,
    hardware_cache: Mutex<Option<HardwareProfile>>,
    download: Mutex<DownloadControl>,
    /// Optional GitHub Releases API base override used in automated tests.
    releases_api_override: Mutex<Option<String>>,
}

impl Drop for LocalLlmInner {
    fn drop(&mut self) {
        self.process.stop_sync();
    }
}

/// Manages optional on-demand local LLM inference via `llama.cpp` (`llama-server`).
/// Strictly opt-in: no background probing, downloads, or processes start unless the user requests them.
#[derive(Clone)]
pub struct LocalLlmManager {
    inner: Arc<LocalLlmInner>,
}

impl LocalLlmManager {
    pub fn new(
        app_data_dir: &Path,
        db: Database,
        endpoints: EndpointManager,
        logger: DiagnosticLogger,
    ) -> Self {
        let paths = LocalLlmPaths::from_app_data_dir(app_data_dir);
        let process = LlamaProcessController::new(paths.clone(), logger.clone());
        Self {
            inner: Arc::new(LocalLlmInner {
                db,
                endpoints,
                logger,
                paths,
                process,
                hardware_cache: Mutex::new(None),
                download: Mutex::new(DownloadControl {
                    cancel: None,
                    progress: None,
                }),
                releases_api_override: Mutex::new(None),
            }),
        }
    }

    pub fn paths(&self) -> &LocalLlmPaths {
        &self.inner.paths
    }

    pub fn set_releases_api_base_override(&self, base_url: Option<String>) {
        if let Ok(mut g) = self.inner.releases_api_override.lock() {
            *g = base_url;
        }
    }

    pub fn set_hardware_profile_for_test(&self, hw: HardwareProfile) {
        if let Ok(mut g) = self.inner.hardware_cache.lock() {
            *g = Some(hw);
        }
    }

    pub fn get_or_detect_hardware(&self, force_refresh: bool) -> HardwareProfile {
        if !force_refresh {
            if let Ok(g) = self.inner.hardware_cache.lock() {
                if let Some(cached) = g.clone() {
                    return cached;
                }
            }
        }
        let detected = detect_hardware_profile();
        if let Ok(mut g) = self.inner.hardware_cache.lock() {
            *g = Some(detected.clone());
        }
        detected
    }

    pub fn get_status(&self) -> AppResult<LocalLlmStatusSnapshot> {
        let app_settings = self.inner.db.load_settings()?;
        let local = app_settings.local_llm;
        let hw = self.get_or_detect_hardware(false);
        let override_backend = local
            .backend_override
            .as_deref()
            .and_then(LocalBackend::parse_loose);
        let backend = select_best_backend(&hw, override_backend);
        let installed_binary = load_installed_binary_manifest(&self.inner.paths);
        let installed_models = list_installed_models(&self.inner.paths);
        let build_num = installed_binary.as_ref().and_then(|b| b.build_number);
        let recommendations = recommend_models(&hw, backend.selected, local.context_size, build_num);
        let server = self.inner.process.status_snapshot();
        let download_progress = self
            .inner
            .download
            .lock()
            .ok()
            .and_then(|d| d.progress.clone());

        let managed_endpoint_exists = local
            .managed_endpoint_id
            .as_deref()
            .and_then(|id| self.inner.endpoints.get_endpoint(id).ok())
            .is_some();

        Ok(LocalLlmStatusSnapshot {
            settings: local,
            hardware: hw,
            backend,
            recommendations,
            installed_binary,
            installed_models,
            server,
            download_progress,
            managed_endpoint_exists,
            data_root: self.inner.paths.root.to_string_lossy().to_string(),
        })
    }

    /// Saves updated `LocalLlmSettings`. Disabling local inference stops any running server
    /// cleanly without deleting downloaded binaries or model files.
    pub async fn save_local_settings(
        &self,
        mut next_local: LocalLlmSettings,
    ) -> AppResult<LocalLlmSettings> {
        next_local.hf_mirror_base_url = validate_mirror_base_url(&next_local.hf_mirror_base_url)?;
        next_local.context_size = next_local.context_size.clamp(2048, 65536);

        let mut full = self.inner.db.load_settings()?;
        let was_enabled = full.local_llm.enabled;
        full.local_llm = next_local.clone();
        self.inner.db.save_settings(&full)?;

        if was_enabled && !next_local.enabled {
            let _ = self.inner.process.stop().await;
            self.inner.logger.info(
                "local_llm",
                "Local inference disabled; managed llama-server stopped (downloaded files preserved).",
            );
        }
        Ok(next_local)
    }

    /// Cancels an active binary/model download and removes incomplete temporary `.part` files.
    pub fn cancel_download(&self) -> bool {
        let mut cancelled = false;
        if let Ok(mut d) = self.inner.download.lock() {
            if let Some(tok) = d.cancel.as_ref() {
                tok.cancel();
                cancelled = true;
            }
            if let Some(prev) = d.progress.as_mut() {
                prev.active = false;
                prev.stage = "cancelled".into();
                prev.message = "Download cancelled and temporary files cleaned up.".into();
            }
        }
        cleanup_partial_downloads(&self.inner.paths);
        cancelled
    }

    /// Performs explicit user-confirmed installation of `llama.cpp` binaries and/or vision model + `--mmproj`.
    pub async fn install(
        &self,
        req: LocalLlmInstallRequest,
        external_progress: Option<ProgressCallback>,
    ) -> AppResult<LocalLlmStatusSnapshot> {
        if !req.confirmed {
            return Err(AppError::InvalidInput(
                "Explicit user confirmation is required before downloading llama.cpp or model files."
                    .into(),
            ));
        }

        let mut full = self.inner.db.load_settings()?;
        if let Some(mid) = req.model_id.as_ref().filter(|s| !s.trim().is_empty()) {
            full.local_llm.selected_model_id = mid.trim().to_string();
        }
        if let Some(ov) = &req.backend_override {
            let trimmed = ov.trim();
            full.local_llm.backend_override = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                None
            } else {
                Some(trimmed.to_ascii_lowercase())
            };
        }
        if let Some(mirror) = req.hf_mirror_base_url.as_ref().filter(|s| !s.trim().is_empty()) {
            full.local_llm.hf_mirror_base_url = validate_mirror_base_url(mirror)?;
        }
        if let Some(tag) = req.release_tag.as_ref().filter(|s| !s.trim().is_empty()) {
            full.local_llm.llama_cpp_release_tag = tag.trim().to_string();
        }
        self.inner.db.save_settings(&full)?;

        let cancel = CancellationToken::new();
        {
            let mut d = self.inner.download.lock().expect("download mutex poisoned");
            if d.cancel.as_ref().map(|c| !c.is_cancelled()).unwrap_or(false) {
                return Err(AppError::InvalidInput(
                    "Another local LLM download is already in progress.".into(),
                ));
            }
            d.cancel = Some(cancel.clone());
            d.progress = Some(LocalLlmProgressEvent {
                active: true,
                stage: "preparing".into(),
                file_name: String::new(),
                file_index: 0,
                total_files: 1,
                downloaded_bytes: 0,
                total_bytes: None,
                overall_percent: 0.0,
                message: "Preparing local LLM installation...".into(),
            });
        }

        let inner_ref = self.inner.clone();
        let progress_cb: ProgressCallback = Arc::new(move |ev: LocalLlmProgressEvent| {
            if let Ok(mut d) = inner_ref.download.lock() {
                d.progress = Some(ev.clone());
            }
            if let Some(ext) = &external_progress {
                ext(ev);
            }
        });

        let hw = self.get_or_detect_hardware(false);
        let override_backend = full
            .local_llm
            .backend_override
            .as_deref()
            .and_then(LocalBackend::parse_loose);
        let backend_sel = select_best_backend(&hw, override_backend);
        let target = PlatformTarget::from_os_arch(&hw.os, &hw.arch);
        let releases_override = self
            .inner
            .releases_api_override
            .lock()
            .ok()
            .and_then(|g| g.clone());

        let want_binary = req.install_binary || (!req.install_binary && !req.install_model);
        let want_model = req.install_model || (!req.install_binary && !req.install_model);

        let result: AppResult<()> = async {
            let mut installed_build = load_installed_binary_manifest(&self.inner.paths)
                .and_then(|b| b.build_number);

            if want_binary {
                let bin_manifest = install_llama_cpp_binary(
                    &self.inner.paths,
                    &target,
                    backend_sel.selected,
                    &full.local_llm.llama_cpp_release_tag,
                    releases_override.as_deref(),
                    req.force_reinstall_binary,
                    &cancel,
                    Some(&progress_cb),
                )
                .await?;
                installed_build = bin_manifest.build_number;
                self.inner.logger.info(
                    "local_llm",
                    format!(
                        "Installed llama.cpp {} ({:?}) at {}",
                        bin_manifest.release_tag, bin_manifest.backend, bin_manifest.executable_path
                    ),
                );
            }

            if want_model {
                let spec = find_model_spec(&full.local_llm.selected_model_id).ok_or_else(|| {
                    AppError::InvalidInput(format!(
                        "Unknown local vision model '{}'",
                        full.local_llm.selected_model_id
                    ))
                })?;
                let model_manifest = download_vision_model_pair(
                    &self.inner.paths,
                    &spec,
                    &full.local_llm.hf_mirror_base_url,
                    installed_build,
                    &cancel,
                    Some(&progress_cb),
                )
                .await?;
                self.inner.logger.info(
                    "local_llm",
                    format!(
                        "Downloaded local vision model '{}' + mmproj ({} + {} bytes)",
                        model_manifest.model_id,
                        model_manifest.gguf_bytes,
                        model_manifest.mmproj_bytes
                    ),
                );
            }

            Ok(())
        }
        .await;

        let final_ev = match &result {
            Ok(()) => LocalLlmProgressEvent {
                active: false,
                stage: "completed".into(),
                file_name: String::new(),
                file_index: 1,
                total_files: 1,
                downloaded_bytes: 0,
                total_bytes: None,
                overall_percent: 100.0,
                message: "Local LLM installation completed.".into(),
            },
            Err(AppError::Cancelled) => {
                cleanup_partial_downloads(&self.inner.paths);
                LocalLlmProgressEvent {
                    active: false,
                    stage: "cancelled".into(),
                    file_name: String::new(),
                    file_index: 0,
                    total_files: 1,
                    downloaded_bytes: 0,
                    total_bytes: None,
                    overall_percent: 0.0,
                    message: "Download cancelled.".into(),
                }
            }
            Err(err) => LocalLlmProgressEvent {
                active: false,
                stage: "error".into(),
                file_name: String::new(),
                file_index: 0,
                total_files: 1,
                downloaded_bytes: 0,
                total_bytes: None,
                overall_percent: 0.0,
                message: err.to_string(),
            },
        };

        {
            let mut d = self.inner.download.lock().expect("download mutex poisoned");
            d.cancel = None;
            d.progress = Some(final_ev.clone());
        }
        // Emit final event AFTER releasing the download mutex to prevent re-entrant deadlock
        progress_cb(final_ev);

        result?;
        self.get_status()
    }

    /// Registers or updates the managed local `llama-server` inside Open Skydive's existing
    /// OpenAI-compatible `EndpointManager` (`http://127.0.0.1:<port>/v1`).
    pub fn register_or_update_local_endpoint(
        &self,
        port: u16,
        model_id: &str,
        display_name: &str,
        context_size: u32,
        make_default_if_none: bool,
    ) -> AppResult<EndpointConfig> {
        let mut full = self.inner.db.load_settings()?;
        let existing_list = self.inner.endpoints.list_endpoints()?;

        let existing_managed = full
            .local_llm
            .managed_endpoint_id
            .as_deref()
            .and_then(|id| existing_list.iter().find(|e| e.id == id))
            .or_else(|| {
                existing_list
                    .iter()
                    .find(|e| e.provider_name == LOCAL_MANAGED_PROVIDER_NAME)
            })
            .cloned();

        let has_other_default = existing_list
            .iter()
            .any(|e| e.is_default && existing_managed.as_ref().map(|m| m.id != e.id).unwrap_or(true));

        let mut cfg = existing_managed.unwrap_or_default();
        cfg.provider_name = LOCAL_MANAGED_PROVIDER_NAME.to_string();
        cfg.display_name = format!("Local llama.cpp — {}", display_name);
        cfg.base_url = format!("http://{}:{}/v1", LOCALHOST_BIND_ADDR, port);
        cfg.api_path = "/chat/completions".to_string();
        cfg.model_id = model_id.to_string();
        cfg.protocol = ApiProtocol::ChatCompletions;
        cfg.timeout_seconds = 120;
        cfg.max_retries = 1;
        cfg.input_cost_per_1m_usd = Some(0.0);
        cfg.output_cost_per_1m_usd = Some(0.0);
        cfg.capabilities = ModelCapabilities {
            supports_vision: true,
            supports_video_stream: true,
            max_video_frames_per_turn: Some(4),
            image_max_dimension: Some(1280),
            image_max_bytes: Some(2 * 1024 * 1024),
            supports_structured_json: true,
            supports_streaming: true,
            supports_tool_calling: false,
            context_window: Some(context_size),
            max_output_tokens: Some(2048),
        };
        if make_default_if_none && !has_other_default {
            cfg.is_default = true;
        }

        let saved = self.inner.endpoints.upsert_endpoint(EndpointUpsertRequest {
            config: cfg,
            api_key: None,
        })?;

        full.local_llm.managed_endpoint_id = Some(saved.id.clone());
        self.inner.db.save_settings(&full)?;
        Ok(saved)
    }

    /// Validates installed binary + vision model/mmproj, starts managed `llama-server` on `127.0.0.1`,
    /// waits for `/health`, and registers the OpenAI-compatible endpoint in SQLite.
    pub async fn start_server(&self, detached_for_cli: bool) -> AppResult<LocalLlmStatusSnapshot> {
        let mut full = self.inner.db.load_settings()?;
        let local = &full.local_llm;

        let binary = load_installed_binary_manifest(&self.inner.paths).ok_or_else(|| {
            AppError::InvalidInput(
                "llama.cpp is not installed yet. Install it first in Settings -> AI Endpoints -> Local Model (or 'skydive local install --yes')."
                    .into(),
            )
        })?;

        let model = load_installed_model_manifest(&self.inner.paths, &local.selected_model_id)
            .ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "Selected vision model '{}' (GGUF + mmproj) is not installed yet.",
                    local.selected_model_id
                ))
            })?;
        validate_installed_model_files(&self.inner.paths, &model)?;

        if let Some(spec) = find_model_spec(&model.model_id) {
            verify_model_vision_compatibility(&spec, binary.build_number)
                .map_err(AppError::InvalidInput)?;
        }

        let hw = self.get_or_detect_hardware(false);
        let backend_sel = select_best_backend(&hw, Some(binary.backend));
        let recs = recommend_models(
            &hw,
            backend_sel.selected,
            local.context_size,
            binary.build_number,
        );
        let auto_ngl = recs
            .iter()
            .find(|r| r.model.id == model.model_id)
            .map(|r| r.recommended_gpu_layers)
            .unwrap_or(if binary.backend == LocalBackend::Cpu {
                0
            } else {
                99
            });
        let gpu_layers = local.gpu_layers.unwrap_or(auto_ngl);
        let port = allocate_localhost_port(local.preferred_port)?;

        let launch_cfg = LlamaServerLaunchConfig {
            executable_path: PathBuf::from(&binary.executable_path),
            working_dir: PathBuf::from(&binary.bin_dir),
            gguf_path: PathBuf::from(&model.gguf_path),
            mmproj_path: PathBuf::from(&model.mmproj_path),
            model_id: model.model_id.clone(),
            port,
            context_size: local.context_size,
            gpu_layers,
            custom_args_override: None,
        };

        let cancel = CancellationToken::new();
        let mut rt = if detached_for_cli {
            spawn_detached_cli_server(&self.inner.paths, launch_cfg, Duration::from_secs(60), &cancel)
                .await?
        } else {
            self.inner
                .process
                .spawn_and_wait_ready(launch_cfg, true, Duration::from_secs(60), &cancel)
                .await?
        };

        let ep = self.register_or_update_local_endpoint(
            rt.port,
            &model.model_id,
            &model.display_name,
            local.context_size,
            true,
        )?;
        rt.endpoint_id = Some(ep.id.clone());
        let _ = write_runtime_file(&self.inner.paths, &rt);

        full = self.inner.db.load_settings()?;
        full.local_llm.enabled = true;
        full.local_llm.managed_endpoint_id = Some(ep.id);
        self.inner.db.save_settings(&full)?;

        self.inner.logger.info(
            "local_llm",
            format!(
                "Managed llama-server running at http://{}:{}/v1 (PID {}, model={})",
                LOCALHOST_BIND_ADDR, rt.port, rt.pid, model.model_id
            ),
        );
        self.get_status()
    }

    /// Gracefully stops the running managed `llama-server` (without deleting downloaded files).
    pub async fn stop_server(&self) -> AppResult<LocalLlmStatusSnapshot> {
        let stopped = self.inner.process.stop().await?;
        if !stopped {
            if let Some(rt) = read_runtime_file(&self.inner.paths) {
                let _ = terminate_verified_pid(rt.pid, &rt.executable_name)?;
                remove_runtime_file(&self.inner.paths);
            }
        }
        self.get_status()
    }

    pub fn stop_server_sync(&self) {
        self.inner.process.stop_sync();
    }

    /// 1-Click Local Model Setup & Start:
    /// Auto-selects the hardware top-recommended model (if none specified), installs `llama.cpp`
    /// + matching GGUF/mmproj vision pair when not yet installed, starts `llama-server` on
    /// `127.0.0.1`, registers it via the OpenAI-compatible adapter, and sets it as default endpoint.
    /// Still strictly requires explicit `req.confirmed == true` before downloading.
    pub async fn one_click_setup_and_start(
        &self,
        mut req: LocalLlmInstallRequest,
        detached_for_cli: bool,
        external_progress: Option<ProgressCallback>,
    ) -> AppResult<LocalLlmStatusSnapshot> {
        if !req.confirmed {
            return Err(AppError::InvalidInput(
                "Explicit confirmation is required before running 1-click local model setup."
                    .into(),
            ));
        }

        // Resolve hardware top-pick model automatically if caller didn't specify one
        let snap = self.get_status()?;
        let target_model_id = req
            .model_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                snap.recommendations
                    .iter()
                    .find(|r| r.is_top_pick)
                    .map(|r| r.model.id.clone())
            })
            .unwrap_or_else(|| snap.settings.selected_model_id.clone());

        let need_binary = snap.installed_binary.is_none() || req.force_reinstall_binary;
        let need_model = !snap
            .installed_models
            .iter()
            .any(|m| m.model_id == target_model_id);

        if need_binary || need_model {
            req.model_id = Some(target_model_id.clone());
            req.install_binary = need_binary;
            req.install_model = need_model;
            self.install(req, external_progress).await?;
        } else {
            let mut full = self.inner.db.load_settings()?;
            full.local_llm.selected_model_id = target_model_id.clone();
            self.inner.db.save_settings(&full)?;
        }

        // If another model is already running, restart cleanly onto target_model_id
        let cur = self.inner.process.status_snapshot();
        if matches!(cur.status, LocalServerState::Running | LocalServerState::Starting) {
            if cur.model_id.as_deref() != Some(target_model_id.as_str()) {
                let _ = self.stop_server().await;
            } else {
                // Already running the requested model: make sure endpoint is default and return!
                if let Some(ep_id) = self.inner.db.load_settings()?.local_llm.managed_endpoint_id {
                    let _ = self.inner.endpoints.set_default_endpoint(&ep_id);
                }
                return self.get_status();
            }
        }

        let started = self.start_server(detached_for_cli).await?;
        if let Some(ep_id) = &started.settings.managed_endpoint_id {
            let _ = self.inner.endpoints.set_default_endpoint(ep_id);
        }
        self.get_status()
    }

    /// 1-Click Switch & Start: switches to an already-installed local vision model,
    /// cleanly restarts `llama-server` on `127.0.0.1`, updates the registered endpoint, and makes it default.
    pub async fn one_click_switch_and_start_model(
        &self,
        model_id: &str,
        detached_for_cli: bool,
    ) -> AppResult<LocalLlmStatusSnapshot> {
        let target = model_id.trim();
        if target.is_empty() {
            return Err(AppError::InvalidInput("Model ID cannot be empty.".into()));
        }
        let manifest = load_installed_model_manifest(&self.inner.paths, target).ok_or_else(|| {
            AppError::InvalidInput(format!(
                "Model '{}' is not installed yet. Download it first before switching.",
                target
            ))
        })?;
        validate_installed_model_files(&self.inner.paths, &manifest)?;

        let cur = self.inner.process.status_snapshot();
        if matches!(cur.status, LocalServerState::Running | LocalServerState::Starting) {
            let _ = self.stop_server().await;
        }

        let mut full = self.inner.db.load_settings()?;
        full.local_llm.selected_model_id = target.to_string();
        full.local_llm.enabled = true;
        self.inner.db.save_settings(&full)?;

        let started = self.start_server(detached_for_cli).await?;
        if let Some(ep_id) = &started.settings.managed_endpoint_id {
            let _ = self.inner.endpoints.set_default_endpoint(ep_id);
        }
        self.get_status()
    }

    /// 1-Click Health Check: verifies installed binary, model + mmproj files on disk,
    /// live localhost `/health` responsiveness, and OpenAI-compatible endpoint registration.
    pub async fn one_click_health_check(&self) -> AppResult<LocalHealthReport> {
        let snap = self.get_status()?;
        let mut issues = Vec::new();

        let binary_ok = match &snap.installed_binary {
            Some(b) => {
                if Path::new(&b.executable_path).is_file() {
                    true
                } else {
                    issues.push(format!(
                        "Installed llama-server binary missing at '{}'.",
                        b.executable_path
                    ));
                    false
                }
            }
            None => {
                issues.push("llama.cpp binary is not installed yet.".into());
                false
            }
        };

        let active_model_id = snap.settings.selected_model_id.clone();
        let model_ok = match load_installed_model_manifest(&self.inner.paths, &active_model_id) {
            Some(m) => match validate_installed_model_files(&self.inner.paths, &m) {
                Ok(()) => true,
                Err(e) => {
                    issues.push(e.to_string());
                    false
                }
            },
            None => {
                issues.push(format!(
                    "Selected model '{}' (GGUF + mmproj) is not downloaded yet.",
                    active_model_id
                ));
                false
            }
        };

        let server_running = matches!(snap.server.status, LocalServerState::Running)
            && snap
                .server
                .pid
                .zip(snap.installed_binary.as_ref())
                .map(|(pid, b)| {
                    let exe = Path::new(&b.executable_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("llama-server");
                    is_managed_process_alive(pid, exe)
                })
                .unwrap_or(true);

        let health_probe_ok = if let Some(port) = snap.server.port {
            if server_running {
                let live_ok = probe_local_server_health(port).await;
                if !live_ok {
                    issues.push(format!(
                        "llama-server process is running on port {}, but http://127.0.0.1:{}/health did not respond.",
                        port, port
                    ));
                }
                live_ok
            } else {
                false
            }
        } else {
            false
        };

        let endpoint_registered = snap.managed_endpoint_exists;
        if server_running && !endpoint_registered {
            issues.push("Managed local endpoint is missing from SQLite endpoints list.".into());
        }

        let ok = binary_ok && model_ok && (!server_running || (health_probe_ok && endpoint_registered));
        let summary = if ok && server_running {
            format!(
                "Healthy: {} running & responding on {} (binary + GGUF + mmproj verified).",
                active_model_id,
                snap.server.endpoint_url.as_deref().unwrap_or("127.0.0.1")
            )
        } else if ok {
            format!(
                "Ready to start: {} binary & GGUF + mmproj files verified (server currently stopped).",
                active_model_id
            )
        } else {
            format!("Local LLM check found {} issue(s): {}", issues.len(), issues.join(" | "))
        };

        Ok(LocalHealthReport {
            ok,
            binary_ok,
            model_ok,
            server_running,
            endpoint_registered,
            health_probe_ok,
            active_model_id,
            endpoint_url: snap.server.endpoint_url,
            summary,
            issues,
        })
    }

    /// Selective, confirmation-gated uninstall strictly confined to `app_data_dir/local_llm/`.
    pub async fn uninstall(
        &self,
        req: LocalLlmUninstallRequest,
    ) -> AppResult<LocalLlmUninstallResult> {
        if !req.confirmed {
            return Err(AppError::InvalidInput(
                "Explicit confirmation is required before uninstalling local LLM files or configuration."
                    .into(),
            ));
        }

        // Stop any running managed server first before removing binaries/models
        let stopped_server = self.inner.process.stop().await?;
        if !stopped_server {
            if let Some(rt) = read_runtime_file(&self.inner.paths) {
                let _ = terminate_verified_pid(rt.pid, &rt.executable_name);
                remove_runtime_file(&self.inner.paths);
            }
        }

        let mut removed_binaries = false;
        let mut removed_models = false;
        let mut removed_endpoint = false;

        if req.remove_binaries && self.inner.paths.bin_root.exists() {
            std::fs::remove_dir_all(&self.inner.paths.bin_root)?;
            removed_binaries = true;
        }

        if req.remove_models {
            if self.inner.paths.models_root.exists() {
                std::fs::remove_dir_all(&self.inner.paths.models_root)?;
                removed_models = true;
            }
            cleanup_partial_downloads(&self.inner.paths);
        }

        if req.remove_endpoint {
            let mut full = self.inner.db.load_settings()?;
            if let Some(id) = full.local_llm.managed_endpoint_id.take() {
                let _ = self.inner.endpoints.delete_endpoint(&id);
                removed_endpoint = true;
            }
            for ep in self.inner.endpoints.list_endpoints().unwrap_or_default() {
                if ep.provider_name == LOCAL_MANAGED_PROVIDER_NAME {
                    let _ = self.inner.endpoints.delete_endpoint(&ep.id);
                    removed_endpoint = true;
                }
            }
            full.local_llm.enabled = false;
            self.inner.db.save_settings(&full)?;
        } else if removed_binaries || removed_models {
            let mut full = self.inner.db.load_settings()?;
            full.local_llm.enabled = false;
            self.inner.db.save_settings(&full)?;
        }

        let mut parts = Vec::new();
        if removed_binaries {
            parts.push("llama.cpp binaries");
        }
        if removed_models {
            parts.push("model & vision projector files");
        }
        if removed_endpoint {
            parts.push("local endpoint configuration");
        }
        let summary = if parts.is_empty() {
            "No local LLM artifacts needed removal.".into()
        } else {
            format!("Removed {}.", parts.join(", "))
        };
        self.inner.logger.info("local_llm", &summary);

        Ok(LocalLlmUninstallResult {
            stopped_server,
            removed_binaries,
            removed_models,
            removed_endpoint,
            summary,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::credentials::MemoryCredentialStore;

    #[tokio::test]
    async fn registers_updates_and_selectively_uninstalls_local_endpoint_and_files() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open_in_memory().unwrap();
        let creds = Arc::new(MemoryCredentialStore::default());
        let logger = DiagnosticLogger::new(None);
        let endpoints = EndpointManager::new(db.clone(), creds, logger.clone());
        let mgr = LocalLlmManager::new(tmp.path(), db.clone(), endpoints.clone(), logger);

        // Register managed endpoint through existing OpenAI-compatible adapter
        let ep = mgr
            .register_or_update_local_endpoint(18456, "qwen3.5-4b-q4", "Qwen3.5-4B Vision", 8192, true)
            .unwrap();
        assert_eq!(ep.base_url, "http://127.0.0.1:18456/v1");
        assert_eq!(ep.protocol, ApiProtocol::ChatCompletions);
        assert!(ep.capabilities.supports_vision);
        assert_eq!(ep.provider_name, LOCAL_MANAGED_PROVIDER_NAME);
        assert!(ep.is_default);

        // Create dummy files in managed bin/models dirs plus an unrelated sibling file outside local_llm
        mgr.paths().ensure_dirs().unwrap();
        std::fs::write(mgr.paths().bin_root.join("dummy.bin"), b"bin").unwrap();
        std::fs::write(mgr.paths().models_root.join("dummy.gguf"), b"gguf").unwrap();
        let outside_file = tmp.path().join("keep-user-file.txt");
        std::fs::write(&outside_file, b"important").unwrap();

        // Unconfirmed uninstall must be rejected
        assert!(mgr
            .uninstall(LocalLlmUninstallRequest {
                confirmed: false,
                remove_binaries: true,
                remove_models: true,
                remove_endpoint: true,
            })
            .await
            .is_err());

        // Selective uninstall: remove only binaries first (models & endpoint stay intact)
        let r1 = mgr
            .uninstall(LocalLlmUninstallRequest {
                confirmed: true,
                remove_binaries: true,
                remove_models: false,
                remove_endpoint: false,
            })
            .await
            .unwrap();
        assert!(r1.removed_binaries);
        assert!(!r1.removed_models);
        assert!(!r1.removed_endpoint);
        assert!(mgr.paths().models_root.join("dummy.gguf").exists());
        assert_eq!(endpoints.list_endpoints().unwrap().len(), 1);

        // Now remove models and endpoint
        let r2 = mgr
            .uninstall(LocalLlmUninstallRequest {
                confirmed: true,
                remove_binaries: false,
                remove_models: true,
                remove_endpoint: true,
            })
            .await
            .unwrap();
        assert!(r2.removed_models);
        assert!(r2.removed_endpoint);
        assert!(endpoints.list_endpoints().unwrap().is_empty());
        // Outside user file must NEVER be touched
        assert!(outside_file.exists());
    }

    #[tokio::test]
    async fn install_requires_explicit_user_confirmation() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open_in_memory().unwrap();
        let creds = Arc::new(MemoryCredentialStore::default());
        let logger = DiagnosticLogger::new(None);
        let endpoints = EndpointManager::new(db.clone(), creds, logger.clone());
        let mgr = LocalLlmManager::new(tmp.path(), db, endpoints, logger);

        let res = mgr
            .install(
                LocalLlmInstallRequest {
                    confirmed: false,
                    model_id: Some("qwen3.5-4b-q4".into()),
                    backend_override: None,
                    hf_mirror_base_url: None,
                    release_tag: None,
                    install_binary: true,
                    install_model: true,
                    force_reinstall_binary: false,
                },
                None,
            )
            .await;
        assert!(res.is_err());
    }
}
