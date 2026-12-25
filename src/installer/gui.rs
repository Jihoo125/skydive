use crate::error::{AppError, AppResult};
use crate::gui::theme::{apply_fluent_theme, badge_ui, card_frame, FluentPalette};
use crate::installer::ops::{
    apply_modify_options, default_install_dir, execute_install, execute_uninstall,
    read_existing_receipt, validate_install_dir, verify_installed_files,
};
use crate::installer::payload::{
    inspect_embedded_payload, resolve_installer_payload_path, EmbeddedPayloadInfo,
};
use crate::installer::platform::detect_previous_install_dir;
use crate::installer::{
    InstallIntegrityReport, InstallOptions, InstallProgressEvent, InstallReceipt, InstallResult,
    InstallStage, UninstallOptions, UninstallResult,
};
use crate::interaction::input_win32::write_clipboard_text;
use crate::local_llm::hardware::{detect_hardware_profile, select_best_backend, HardwareProfile};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const LICENSE_TEXT: &str = include_str!("../../LICENSE");
const APP_ICON_PNG: &[u8] = include_bytes!("../../icons/128x128.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardStep {
    Welcome,
    License,
    Options,
    Installing,
    Finished,
    Maintenance,
    Uninstalling,
    Uninstalled,
}

impl WizardStep {
    pub fn index(self) -> usize {
        match self {
            Self::Welcome => 0,
            Self::License => 1,
            Self::Options => 2,
            Self::Installing => 3,
            Self::Finished => 4,
            Self::Maintenance => 0,
            Self::Uninstalling => 1,
            Self::Uninstalled => 2,
        }
    }

    pub fn is_maintenance_flow(self) -> bool {
        matches!(self, Self::Maintenance | Self::Uninstalling | Self::Uninstalled)
    }

    pub fn next(self) -> Option<Self> {
        match self {
            Self::Welcome => Some(Self::License),
            Self::License => Some(Self::Options),
            Self::Options => Some(Self::Installing),
            Self::Installing => Some(Self::Finished),
            Self::Finished | Self::Maintenance | Self::Uninstalling | Self::Uninstalled => None,
        }
    }

    pub fn prev(self) -> Option<Self> {
        match self {
            Self::Welcome => None,
            Self::License => Some(Self::Welcome),
            Self::Options => Some(Self::License),
            Self::Installing
            | Self::Finished
            | Self::Maintenance
            | Self::Uninstalling
            | Self::Uninstalled => None,
        }
    }
}

/// Formats a byte count cleanly for installer UI display (KB / MB / GB).
pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

/// Queries available free disk space (bytes) on the target drive/mount when supported.
pub fn query_available_disk_bytes(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

        let mut probe = path.to_path_buf();
        while !probe.exists() {
            if !probe.pop() {
                break;
            }
        }
        if probe.as_os_str().is_empty() {
            probe = PathBuf::from("C:\\");
        }
        let wide: Vec<u16> = probe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_avail = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free_avail), None, None).is_ok()
        };
        if ok {
            Some(free_avail)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

#[derive(Default)]
struct WorkerBridge {
    fraction: f32,
    stage_label: String,
    logs: Vec<String>,
    finished: Option<Result<InstallResult, String>>,
    uninstall_finished: Option<Result<UninstallResult, String>>,
}

pub struct InstallerWizardApp {
    step: WizardStep,
    dark_mode: bool,
    payload_info: Result<Option<EmbeddedPayloadInfo>, String>,
    source_dir: Option<PathBuf>,
    install_dir_input: String,
    existing_receipt: Option<InstallReceipt>,
    existing_version: Option<String>,
    integrity_report: Option<Result<InstallIntegrityReport, String>>,
    modify_notice: Option<String>,
    license_accepted: bool,
    add_to_path: bool,
    create_start_menu: bool,
    create_desktop_shortcut: bool,
    remove_user_data: bool,
    force_close_on_uninstall: bool,
    launch_after_finish: bool,
    validation_error: Option<String>,
    worker: Arc<Mutex<WorkerBridge>>,
    worker_started: bool,
    logo_texture: Option<egui::TextureHandle>,
    hardware_slot: Arc<Mutex<Option<HardwareProfile>>>,
    confirm_cancel: bool,
    status_notice: Option<String>,
}

impl InstallerWizardApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        uninstall_mode: bool,
        initial_dir: Option<PathBuf>,
        source_dir: Option<PathBuf>,
    ) -> Self {
        apply_fluent_theme(&cc.egui_ctx, "dark", false);
        let dir = initial_dir
            .or_else(detect_previous_install_dir)
            .unwrap_or_else(default_install_dir);
        let existing_receipt = read_existing_receipt(&dir);
        let existing_version = existing_receipt.as_ref().map(|r| r.version.clone());
        let payload_info = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|p| {
                let resolved = resolve_installer_payload_path(&p)
                    .map_err(|e| e.to_string())?
                    .unwrap_or(p);
                inspect_embedded_payload(&resolved).map_err(|e| e.to_string())
            });

        let logo_texture = image::load_from_memory(APP_ICON_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx
                .load_texture("skydive_setup_logo", color, egui::TextureOptions::LINEAR)
        });

        let add_to_path = existing_receipt
            .as_ref()
            .map(|r| r.added_to_path)
            .unwrap_or(true);
        let create_start_menu = existing_receipt
            .as_ref()
            .map(|r| r.start_menu_shortcut)
            .unwrap_or(true);
        let create_desktop_shortcut = existing_receipt
            .as_ref()
            .map(|r| r.desktop_shortcut)
            .unwrap_or(false);

        let hardware_slot = Arc::new(Mutex::new(None));
        {
            let hw_clone = hardware_slot.clone();
            let egui_ctx = cc.egui_ctx.clone();
            std::thread::Builder::new()
                .name("skydive-setup-hw-probe".into())
                .spawn(move || {
                    let profile = detect_hardware_profile();
                    if let Ok(mut g) = hw_clone.lock() {
                        *g = Some(profile);
                    }
                    egui_ctx.request_repaint();
                })
                .ok();
        }

        Self {
            step: if uninstall_mode {
                WizardStep::Maintenance
            } else {
                WizardStep::Welcome
            },
            dark_mode: true,
            payload_info,
            source_dir,
            install_dir_input: dir.to_string_lossy().to_string(),
            existing_receipt,
            existing_version,
            integrity_report: None,
            modify_notice: None,
            license_accepted: false,
            add_to_path,
            create_start_menu,
            create_desktop_shortcut,
            remove_user_data: false,
            force_close_on_uninstall: true,
            launch_after_finish: true,
            validation_error: None,
            worker: Arc::new(Mutex::new(WorkerBridge::default())),
            worker_started: false,
            logo_texture,
            hardware_slot,
            confirm_cancel: false,
            status_notice: None,
        }
    }

    fn installer_version(&self) -> String {
        if let Ok(Some(info)) = &self.payload_info {
            return info.manifest.version.clone();
        }
        env!("CARGO_PKG_VERSION").to_string()
    }

    fn required_bytes(&self) -> u64 {
        if let Ok(Some(info)) = &self.payload_info {
            return info.manifest.total_uncompressed_bytes.saturating_add(info.stub_len);
        }
        20 * 1024 * 1024
    }

    fn can_advance_from_current(&self) -> bool {
        match self.step {
            WizardStep::Welcome => self.payload_info.is_ok(),
            WizardStep::License => self.license_accepted,
            WizardStep::Options => validate_install_dir(Path::new(self.install_dir_input.trim())).is_ok(),
            WizardStep::Installing | WizardStep::Uninstalling => false,
            WizardStep::Finished | WizardStep::Maintenance | WizardStep::Uninstalled => true,
        }
    }

    fn start_uninstall_worker(&mut self, ctx: egui::Context) {
        if self.worker_started {
            return;
        }
        self.worker_started = true;
        let opts = UninstallOptions {
            install_dir: PathBuf::from(self.install_dir_input.trim()),
            remove_user_data: self.remove_user_data,
            unregister_os: true,
            force_close_running: self.force_close_on_uninstall,
        };
        let bridge = self.worker.clone();
        if let Ok(mut g) = bridge.lock() {
            g.fraction = 0.05;
            g.stage_label = "Preparing uninstall...".into();
            g.logs.clear();
            g.uninstall_finished = None;
        }
        std::thread::Builder::new()
            .name("skydive-uninstaller-worker".into())
            .spawn(move || {
                let res = execute_uninstall(&opts, |ev: InstallProgressEvent| {
                    if let Ok(mut g) = bridge.lock() {
                        g.fraction = ev.fraction;
                        g.stage_label = format!("{:?}", ev.stage);
                        g.logs.push(ev.message);
                    }
                    ctx.request_repaint();
                });
                if let Ok(mut g) = bridge.lock() {
                    match res {
                        Ok(r) => {
                            g.fraction = 1.0;
                            g.stage_label = "Completed".into();
                            g.uninstall_finished = Some(Ok(r));
                        }
                        Err(e) => {
                            g.logs.push(format!("ERROR: {}", e));
                            g.uninstall_finished = Some(Err(e.to_string()));
                        }
                    }
                }
                ctx.request_repaint();
            })
            .ok();
    }

    fn start_install_worker(&mut self, ctx: egui::Context, force_close: bool) {
        if self.worker_started {
            return;
        }
        self.worker_started = true;
        let opts = InstallOptions {
            install_dir: PathBuf::from(self.install_dir_input.trim()),
            source_dir: self.source_dir.clone(),
            self_exe_override: None,
            add_to_path: self.add_to_path,
            create_start_menu_shortcut: self.create_start_menu,
            create_desktop_shortcut: self.create_desktop_shortcut,
            register_os_uninstaller: true,
            force_close_running: force_close,
        };
        let bridge = self.worker.clone();
        if let Ok(mut g) = bridge.lock() {
            g.fraction = 0.02;
            g.stage_label = "Preparing installation...".into();
            g.logs.clear();
            g.finished = None;
        }

        std::thread::Builder::new()
            .name("skydive-installer-worker".into())
            .spawn(move || {
                let res = execute_install(&opts, |ev: InstallProgressEvent| {
                    if let Ok(mut g) = bridge.lock() {
                        g.fraction = ev.fraction;
                        g.stage_label = format!("{:?}", ev.stage);
                        g.logs.push(ev.message);
                    }
                    ctx.request_repaint();
                });
                if let Ok(mut g) = bridge.lock() {
                    match res {
                        Ok(r) => {
                            g.fraction = 1.0;
                            g.stage_label = format!("{:?}", InstallStage::Completed);
                            g.finished = Some(Ok(r));
                        }
                        Err(e) => {
                            g.logs.push(format!("ERROR: {}", e));
                            g.finished = Some(Err(e.to_string()));
                        }
                    }
                }
                ctx.request_repaint();
            })
            .ok();
    }

    fn launch_installed_app(&self) {
        let dir = PathBuf::from(self.install_dir_input.trim());
        let bin_name = if cfg!(windows) {
            "open-skydive.exe"
        } else {
            "open-skydive"
        };
        let target = dir.join(bin_name);
        if target.is_file() {
            let _ = std::process::Command::new(&target).spawn();
        }
    }

    fn open_install_folder(&self) {
        let dir = PathBuf::from(self.install_dir_input.trim());
        if !dir.is_dir() {
            return;
        }
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("/usr/bin/open").arg(&dir).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
    }

    fn render_stepper(&self, ui: &mut egui::Ui, p: FluentPalette) {
        let labels: &[&str] = if self.step.is_maintenance_flow() {
            &["1. Maintenance & Modify", "2. Uninstalling", "3. Complete"]
        } else {
            &["1. Welcome", "2. License", "3. Options", "4. Install", "5. Done"]
        };
        let active_idx = self.step.index();
        ui.horizontal_wrapped(|ui| {
            for (i, lbl) in labels.iter().enumerate() {
                let col = if i < active_idx {
                    p.success
                } else if i == active_idx {
                    p.accent
                } else {
                    p.text_muted
                };
                badge_ui(ui, lbl, col);
            }
        });
    }
}

impl eframe::App for InstallerWizardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let theme_name = if self.dark_mode { "dark" } else { "light" };
        let p = apply_fluent_theme(ctx, theme_name, false);

        // Auto-transition from Installing -> Finished and Uninstalling -> Uninstalled on success
        let (worker_done_ok, uninst_done_ok) = self
            .worker
            .lock()
            .ok()
            .map(|g| {
                (
                    g.finished.as_ref().map(|r| r.is_ok()).unwrap_or(false),
                    g.uninstall_finished.as_ref().map(|r| r.is_ok()).unwrap_or(false),
                )
            })
            .unwrap_or((false, false));
        if self.step == WizardStep::Installing && worker_done_ok {
            self.step = WizardStep::Finished;
        }
        if self.step == WizardStep::Uninstalling && uninst_done_ok {
            self.step = WizardStep::Uninstalled;
        }

        // Keyboard navigation: Enter advances on Welcome/License; Esc toggles cancel confirmation on non-active pages
        let (enter_pressed, esc_pressed) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if enter_pressed
            && !self.confirm_cancel
            && matches!(self.step, WizardStep::Welcome | WizardStep::License)
            && self.can_advance_from_current()
        {
            if let Some(next) = self.step.next() {
                self.step = next;
            }
        }
        if esc_pressed
            && !matches!(
                self.step,
                WizardStep::Installing | WizardStep::Uninstalling | WizardStep::Finished | WizardStep::Uninstalled
            )
        {
            self.confirm_cancel = !self.confirm_cancel;
        }

        // Top branded header
        egui::TopBottomPanel::top("setup_header")
            .frame(
                egui::Frame::none()
                    .fill(p.bg_panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(16.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo_texture {
                        ui.image((tex.id(), egui::vec2(34.0, 34.0)));
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Open Skydive Setup")
                                    .size(17.0)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            badge_ui(ui, &format!("v{}", self.installer_version()), p.accent);
                            badge_ui(ui, "Pure Rust", p.success);
                        });
                        ui.label(
                            egui::RichText::new(
                                "Independent Open-Source AI Desktop Agent (GUI + skydive CLI)",
                            )
                            .size(11.5)
                            .color(p.text_secondary),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(if self.dark_mode { "Light" } else { "Dark" }).clicked() {
                            self.dark_mode = !self.dark_mode;
                        }
                    });
                });
                ui.add_space(6.0);
                self.render_stepper(ui, p);
            });

        // Bottom navigation footer
        egui::TopBottomPanel::bottom("setup_footer")
            .frame(
                egui::Frame::none()
                    .fill(p.bg_panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if !matches!(
                        self.step,
                        WizardStep::Installing
                            | WizardStep::Uninstalling
                            | WizardStep::Finished
                            | WizardStep::Uninstalled
                    ) {
                        if self.confirm_cancel {
                            ui.label(
                                egui::RichText::new("Exit setup?")
                                    .color(p.warning)
                                    .size(12.0),
                            );
                            if ui
                                .button(egui::RichText::new("Yes, Exit").color(p.danger))
                                .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            if ui.button("Stay").clicked() {
                                self.confirm_cancel = false;
                            }
                        } else if ui.button("Cancel").clicked() {
                            self.confirm_cancel = true;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match self.step {
                            WizardStep::Welcome | WizardStep::License => {
                                let can_next = self.can_advance_from_current();
                                if ui
                                    .add_enabled(can_next, egui::Button::new("Next ->"))
                                    .clicked()
                                {
                                    if let Some(n) = self.step.next() {
                                        self.step = n;
                                    }
                                }
                            }
                            WizardStep::Options => {
                                let can_install = self.can_advance_from_current();
                                let btn_lbl = if self.existing_version.is_some() {
                                    "Upgrade Now"
                                } else {
                                    "Install Now"
                                };
                                if ui
                                    .add_enabled(can_install, egui::Button::new(btn_lbl))
                                    .clicked()
                                {
                                    self.validation_error = None;
                                    self.worker_started = false;
                                    self.step = WizardStep::Installing;
                                    self.start_install_worker(ctx.clone(), false);
                                }
                            }
                            WizardStep::Installing => {
                                let err_opt = self
                                    .worker
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.finished.as_ref().and_then(|r| r.as_ref().err().cloned()));
                                if let Some(err_str) = err_opt {
                                    if err_str.contains("currently running")
                                        && ui.button("Close Running App & Retry").clicked()
                                    {
                                        self.worker_started = false;
                                        self.start_install_worker(ctx.clone(), true);
                                    }
                                    if ui.button("Retry").clicked() {
                                        self.worker_started = false;
                                        self.start_install_worker(ctx.clone(), false);
                                    }
                                    if ui.button("<- Back").clicked() {
                                        self.worker_started = false;
                                        self.step = WizardStep::Options;
                                    }
                                }
                            }
                            WizardStep::Finished => {
                                if ui.button("Finish").clicked() {
                                    if self.launch_after_finish {
                                        self.launch_installed_app();
                                    }
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            WizardStep::Maintenance => {
                                if ui.button("Close").clicked() {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            WizardStep::Uninstalling => {
                                let failed = self
                                    .worker
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.uninstall_finished.as_ref().map(|r| r.is_err()))
                                    .unwrap_or(false);
                                if failed && ui.button("<- Back").clicked() {
                                    self.worker_started = false;
                                    self.step = WizardStep::Maintenance;
                                }
                            }
                            WizardStep::Uninstalled => {
                                if ui.button("Close").clicked() {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        }

                        if let Some(prev) = self.step.prev() {
                            if ui.button("<- Back").clicked() {
                                self.step = prev;
                            }
                        }
                    });
                });
            });

        // Main wizard page content
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.bg_window)
                    .inner_margin(egui::Margin::same(18.0)),
            )
            .show(ctx, |ui| match self.step {
                WizardStep::Welcome => self.render_welcome_step(ui, p),
                WizardStep::License => self.render_license_step(ui, p),
                WizardStep::Options => self.render_options_step(ui, p),
                WizardStep::Installing => self.render_installing_step(ui, p),
                WizardStep::Finished => self.render_finished_step(ui, p),
                WizardStep::Maintenance => self.render_maintenance_step(ui, ctx, p),
                WizardStep::Uninstalling => self.render_uninstalling_step(ui, p),
                WizardStep::Uninstalled => self.render_uninstalled_step(ui, p),
            });
    }
}

impl InstallerWizardApp {
    fn render_welcome_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        ui.label(
            egui::RichText::new("Welcome to Open Skydive")
                .size(18.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "This wizard installs the 100% Pure-Rust Open Skydive Desktop GUI and the `skydive` terminal CLI into your user directory — no administrator privileges, no WebView2, and no bundled multi-GB models.",
            )
            .size(13.0)
            .color(p.text_secondary),
        );
        ui.add_space(10.0);

        card_frame(p).show(ui, |ui| {
            ui.label(egui::RichText::new("Package Verification").strong().size(13.0));
            ui.add_space(4.0);
            match &self.payload_info {
                Ok(Some(info)) => {
                    ui.horizontal_wrapped(|ui| {
                        badge_ui(ui, "SHA-256 VERIFIED", p.success);
                        ui.label(format!(
                            "v{} ({}/{}) • {} files • {} uncompressed",
                            info.manifest.version,
                            info.manifest.target_os,
                            info.manifest.target_arch,
                            info.manifest.files.len(),
                            format_bytes_human(info.manifest.total_uncompressed_bytes)
                        ));
                    });
                    ui.label(
                        egui::RichText::new(format!("Archive SHA-256: {}", info.archive_sha256))
                            .monospace()
                            .size(10.5)
                            .color(p.text_muted),
                    );
                }
                Ok(None) => {
                    ui.horizontal_wrapped(|ui| {
                        badge_ui(ui, "UNPACKED DEV STUB", p.warning);
                        if let Some(src) = &self.source_dir {
                            ui.label(format!("Using --source-dir: {}", src.display()));
                        } else {
                            ui.label("No embedded payload attached (pass --source-dir or pack with --pack).");
                        }
                    });
                }
                Err(err) => {
                    ui.horizontal_wrapped(|ui| {
                        badge_ui(ui, "INTEGRITY ERROR", p.danger);
                        ui.label(egui::RichText::new(err).color(p.danger));
                    });
                }
            }
        });

        if let Some(prev) = self.existing_version.clone() {
            ui.add_space(8.0);
            card_frame(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let is_same = prev == self.installer_version();
                    badge_ui(
                        ui,
                        if is_same { "REPAIR / REINSTALL" } else { "UPGRADE DETECTED" },
                        p.accent,
                    );
                    ui.label(format!(
                        "Existing Open Skydive v{} found. Your SQLite database, endpoints, workflows, and OS credentials will be preserved.",
                        prev
                    ));
                    if ui.small_button("Manage / Uninstall Existing").clicked() {
                        self.step = WizardStep::Maintenance;
                    }
                });
            });
        }

        // Non-blocking hardware readiness preview (zero downloads during installation)
        ui.add_space(8.0);
        card_frame(p).show(ui, |ui| {
            ui.label(
                egui::RichText::new("System & Optional Local AI Readiness")
                    .strong()
                    .size(12.5),
            );
            let hw_opt = self.hardware_slot.lock().ok().and_then(|g| g.clone());
            if let Some(hw) = hw_opt {
                let backend = select_best_backend(&hw, None);
                ui.horizontal_wrapped(|ui| {
                    badge_ui(ui, backend.selected.label(), p.accent);
                    ui.label(format!(
                        "{}/{}  •  RAM {} GB  •  Dedicated VRAM {}",
                        hw.os,
                        hw.arch,
                        hw.total_ram_mb / 1024,
                        hw.best_dedicated_vram_mb
                            .map(|v| format!("{:.1} GB", v as f64 / 1024.0))
                            .unwrap_or_else(|| "None detected".into())
                    ));
                });
                ui.label(
                    egui::RichText::new(
                        "Lightweight install only — optional local llama.cpp vision models are never bundled or downloaded without your consent in Quick Start.",
                    )
                    .size(11.0)
                    .color(p.text_muted),
                );
            } else {
                ui.label(
                    egui::RichText::new("Inspecting system hardware...")
                        .size(11.5)
                        .color(p.text_muted),
                );
            }
        });
    }

    fn render_license_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        ui.label(
            egui::RichText::new("MIT Open-Source License")
                .size(16.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(6.0);

        card_frame(p).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(210.0)
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(LICENSE_TEXT)
                            .monospace()
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                });
        });

        ui.add_space(8.0);
        ui.checkbox(
            &mut self.license_accepted,
            "I accept the terms of the MIT License",
        );
    }

    fn render_options_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        ui.label(
            egui::RichText::new("Install Location & Components")
                .size(16.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(6.0);

        card_frame(p).show(ui, |ui| {
            ui.label(egui::RichText::new("Destination Folder").strong().size(12.5));
            ui.horizontal(|ui| {
                let changed = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.install_dir_input)
                            .desired_width(470.0),
                    )
                    .changed();
                if ui.button("Reset Default").clicked() {
                    self.install_dir_input = default_install_dir().to_string_lossy().to_string();
                    self.existing_version =
                        read_existing_receipt(Path::new(&self.install_dir_input))
                            .map(|r| r.version);
                }
                if changed {
                    self.existing_version =
                        read_existing_receipt(Path::new(self.install_dir_input.trim()))
                            .map(|r| r.version);
                }
            });

            let target_path = Path::new(self.install_dir_input.trim());
            if let Err(err) = validate_install_dir(target_path) {
                ui.label(egui::RichText::new(err.to_string()).color(p.danger).size(11.5));
            } else {
                let req = format_bytes_human(self.required_bytes());
                let avail = query_available_disk_bytes(target_path)
                    .map(format_bytes_human)
                    .unwrap_or_else(|| "Unknown".into());
                ui.label(
                    egui::RichText::new(format!(
                        "Estimated size: ~{}  |  Available disk space: {}",
                        req, avail
                    ))
                    .size(11.5)
                    .color(p.text_muted),
                );
            }
        });

        ui.add_space(8.0);

        card_frame(p).show(ui, |ui| {
            ui.label(egui::RichText::new("Components").strong().size(12.5));
            let mut core_locked = true;
            ui.add_enabled(
                false,
                egui::Checkbox::new(
                    &mut core_locked,
                    "Open Skydive Pure-Rust GUI & skydive CLI (Required)",
                ),
            );
            ui.checkbox(
                &mut self.add_to_path,
                "Add `skydive` CLI to User PATH (Recommended — run `skydive` from any terminal)",
            );
            ui.checkbox(
                &mut self.create_start_menu,
                "Create Start Menu / Application Launcher shortcut",
            );
            ui.checkbox(
                &mut self.create_desktop_shortcut,
                "Create Desktop shortcut",
            );
        });
    }

    fn render_installing_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        let (frac, stage, logs, err_msg) = {
            let g = self.worker.lock().unwrap();
            let err = g
                .finished
                .as_ref()
                .and_then(|r| r.as_ref().err().cloned());
            (g.fraction, g.stage_label.clone(), g.logs.clone(), err)
        };

        ui.label(
            egui::RichText::new(if err_msg.is_some() {
                "Installation Failed (Rolled Back)"
            } else {
                "Installing Open Skydive..."
            })
            .size(16.0)
            .strong()
            .color(if err_msg.is_some() {
                p.danger
            } else {
                p.text_primary
            }),
        );
        ui.add_space(8.0);

        ui.add(
            egui::ProgressBar::new(frac)
                .show_percentage()
                .animate(err_msg.is_none()),
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!("Stage: {}", stage))
                .size(12.0)
                .color(p.text_secondary),
        );

        ui.add_space(8.0);
        card_frame(p).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &logs {
                        let col = if line.starts_with("ERROR:") {
                            p.danger
                        } else {
                            p.text_secondary
                        };
                        ui.label(egui::RichText::new(line).monospace().size(11.0).color(col));
                    }
                });
        });

        if let Some(err) = err_msg {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&err).color(p.danger).size(12.0));
                if ui.small_button("Copy Error & Log").clicked() {
                    let report = format!("Error: {}\n\n{}", err, logs.join("\n"));
                    if write_clipboard_text(&report).is_ok() {
                        self.status_notice = Some("Copied installer log to clipboard.".into());
                    }
                }
            });
        }
        if let Some(note) = &self.status_notice {
            ui.label(egui::RichText::new(note).size(11.0).color(p.accent));
        }
    }

    fn render_finished_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        let result = self
            .worker
            .lock()
            .ok()
            .and_then(|g| g.finished.as_ref().and_then(|r| r.as_ref().ok().cloned()));

        ui.horizontal(|ui| {
            badge_ui(ui, "INSTALLED", p.success);
            ui.label(
                egui::RichText::new("Open Skydive is ready!")
                    .size(17.0)
                    .strong()
                    .color(p.text_primary),
            );
        });
        ui.add_space(8.0);

        if let Some(res) = result {
            card_frame(p).show(ui, |ui| {
                ui.label(format!("Version      : v{}", res.version));
                if let Some(prev) = res.previous_version {
                    ui.label(format!("Upgraded from: v{}", prev));
                }
                ui.label(format!("Location     : {}", res.install_dir));
                ui.label(format!(
                    "Installed    : {} file(s) ({})",
                    res.files_installed,
                    format_bytes_human(res.total_bytes)
                ));
                ui.label(format!(
                    "User PATH    : {}",
                    if res.added_to_path {
                        "Added (open a new terminal to run `skydive`)"
                    } else {
                        "Not modified"
                    }
                ));
            });
        }

        ui.add_space(10.0);
        ui.checkbox(&mut self.launch_after_finish, "Launch Open Skydive now");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Open Install Folder").clicked() {
                self.open_install_folder();
            }
            if ui.small_button("Copy `skydive doctor`").clicked() {
                if write_clipboard_text("skydive doctor").is_ok() {
                    self.status_notice = Some("Copied `skydive doctor` to clipboard.".into());
                }
            }
        });
        if let Some(note) = &self.status_notice {
            ui.label(egui::RichText::new(note).size(11.0).color(p.accent));
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Tip: Open a new terminal and run `skydive doctor` or configure a cloud/local AI endpoint inside Quick Start.",
            )
            .size(11.5)
            .color(p.text_muted),
        );
    }

    fn render_maintenance_step(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: FluentPalette,
    ) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(
                egui::RichText::new("Manage, Verify & Uninstall Open Skydive")
                    .size(16.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Installed folder:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.install_dir_input)
                            .desired_width(430.0),
                    )
                    .changed()
                {
                    self.existing_receipt =
                        read_existing_receipt(Path::new(self.install_dir_input.trim()));
                    self.existing_version =
                        self.existing_receipt.as_ref().map(|r| r.version.clone());
                }
            });
            ui.add_space(6.0);

            // Integrity Check & Repair Card
            card_frame(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Installation Integrity").strong().size(13.0));
                    if let Some(ver) = &self.existing_version {
                        badge_ui(ui, &format!("v{}", ver), p.accent);
                    }
                    if ui.small_button("Verify SHA-256 Now").clicked() {
                        self.integrity_report = Some(
                            verify_installed_files(Path::new(self.install_dir_input.trim()))
                                .map_err(|e| e.to_string()),
                        );
                    }
                    if matches!(self.payload_info, Ok(Some(_))) || self.source_dir.is_some() {
                        if ui.small_button("Repair / Reinstall Binaries").clicked() {
                            self.license_accepted = true;
                            self.step = WizardStep::Options;
                        }
                    }
                });
                if let Some(rep_res) = &self.integrity_report {
                    match rep_res {
                        Ok(rep) if rep.intact => {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Intact: {}/{} installed files match their SHA-256 receipt.",
                                    rep.verified_ok, rep.total_files
                                ))
                                .color(p.success)
                                .size(12.0),
                            );
                        }
                        Ok(rep) => {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Issues found: {} ok, {} missing, {} corrupted.",
                                    rep.verified_ok,
                                    rep.missing_files.len(),
                                    rep.corrupted_files.len()
                                ))
                                .color(p.danger)
                                .size(12.0),
                            );
                        }
                        Err(e) => {
                            ui.label(egui::RichText::new(e).color(p.danger).size(12.0));
                        }
                    }
                }
            });

            ui.add_space(6.0);

            // Modify PATH & Shortcuts Card
            card_frame(p).show(ui, |ui| {
                ui.label(egui::RichText::new("Modify PATH & Shortcuts").strong().size(13.0));
                ui.checkbox(&mut self.add_to_path, "Register `skydive` CLI on User PATH");
                ui.checkbox(
                    &mut self.create_start_menu,
                    "Keep Start Menu / Application Launcher shortcut",
                );
                ui.checkbox(&mut self.create_desktop_shortcut, "Keep Desktop shortcut");
                if ui.small_button("Apply Shortcut & PATH Changes").clicked() {
                    match apply_modify_options(
                        Path::new(self.install_dir_input.trim()),
                        self.add_to_path,
                        self.create_start_menu,
                        self.create_desktop_shortcut,
                    ) {
                        Ok(updated) => {
                            self.existing_receipt = Some(updated);
                            self.modify_notice =
                                Some("Updated PATH and shortcut configuration cleanly.".into());
                        }
                        Err(e) => {
                            self.modify_notice = Some(format!("Modify failed: {}", e));
                        }
                    }
                }
                if let Some(msg) = &self.modify_notice {
                    ui.label(egui::RichText::new(msg).size(11.5).color(p.accent));
                }
            });

            ui.add_space(6.0);

            // Uninstall Card
            card_frame(p).show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Uninstall Open Skydive")
                        .strong()
                        .size(13.0)
                        .color(p.danger),
                );
                let count = self
                    .existing_receipt
                    .as_ref()
                    .map(|r| r.files.len())
                    .unwrap_or(0);
                ui.label(
                    egui::RichText::new(format!(
                        "Removes {} managed binary/receipt file(s), shortcuts, registry entries, and PATH entry. Unrelated files are never touched.",
                        count
                    ))
                    .size(11.5)
                    .color(p.text_secondary),
                );
                ui.checkbox(
                    &mut self.force_close_on_uninstall,
                    "Close running Open Skydive processes automatically",
                );
                ui.checkbox(
                    &mut self.remove_user_data,
                    egui::RichText::new(
                        "Also permanently delete local user data, SQLite history & downloaded local models (unchecked = keep data)",
                    )
                    .color(p.warning),
                );
                ui.add_space(4.0);
                if ui
                    .button(egui::RichText::new("Uninstall Open Skydive").color(p.danger))
                    .clicked()
                {
                    self.worker_started = false;
                    self.step = WizardStep::Uninstalling;
                    self.start_uninstall_worker(ctx.clone());
                }
            });
        });
    }

    fn render_uninstalling_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        let (frac, stage, logs, err_msg) = {
            let g = self.worker.lock().unwrap();
            let err = g
                .uninstall_finished
                .as_ref()
                .and_then(|r| r.as_ref().err().cloned());
            (g.fraction, g.stage_label.clone(), g.logs.clone(), err)
        };
        ui.label(
            egui::RichText::new(if err_msg.is_some() {
                "Uninstall Error"
            } else {
                "Uninstalling Open Skydive..."
            })
            .size(16.0)
            .strong()
            .color(if err_msg.is_some() {
                p.danger
            } else {
                p.text_primary
            }),
        );
        ui.add_space(8.0);
        ui.add(
            egui::ProgressBar::new(frac)
                .show_percentage()
                .animate(err_msg.is_none()),
        );
        ui.label(
            egui::RichText::new(format!("Stage: {}", stage))
                .size(12.0)
                .color(p.text_secondary),
        );
        ui.add_space(6.0);
        card_frame(p).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &logs {
                        ui.label(egui::RichText::new(line).monospace().size(11.0));
                    }
                });
        });
    }

    fn render_uninstalled_step(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        let res = self
            .worker
            .lock()
            .ok()
            .and_then(|g| g.uninstall_finished.as_ref().and_then(|r| r.as_ref().ok().cloned()));

        ui.horizontal(|ui| {
            badge_ui(ui, "UNINSTALLED", p.success);
            ui.label(
                egui::RichText::new("Open Skydive has been removed.")
                    .size(17.0)
                    .strong()
                    .color(p.text_primary),
            );
        });
        ui.add_space(8.0);
        if let Some(u) = res {
            card_frame(p).show(ui, |ui| {
                ui.label(format!("Folder        : {}", u.install_dir));
                ui.label(format!("Files removed : {}", u.files_removed));
                ui.label(format!(
                    "User PATH     : {}",
                    if u.path_removed { "Removed" } else { "Unchanged" }
                ));
                ui.label(format!(
                    "User Data     : {}",
                    if u.user_data_removed {
                        "Removed"
                    } else {
                        "Preserved safely"
                    }
                ));
                if u.deferred_self_delete {
                    ui.label(
                        egui::RichText::new(
                            "Note: Uninstall.exe is scheduled for automatic Windows cleanup after exit.",
                        )
                        .size(11.5)
                        .color(p.text_muted),
                    );
                }
            });
        }
    }
}

/// Launches the Pure-Rust Fluent `eframe`/`egui` Installer & Maintenance Wizard GUI.
pub fn run_installer_gui(
    uninstall_mode: bool,
    initial_dir: Option<PathBuf>,
    source_dir: Option<PathBuf>,
) -> AppResult<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(if uninstall_mode {
            "Open Skydive — Maintenance & Uninstall"
        } else {
            "Open Skydive Setup"
        })
        .with_inner_size([680.0, 540.0])
        .with_min_inner_size([560.0, 460.0]);

    if let Ok(img) = image::load_from_memory(APP_ICON_PNG) {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        viewport = viewport.with_icon(Arc::new(egui::IconData {
            rgba: rgba.into_raw(),
            width: w,
            height: h,
        }));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Open Skydive Setup",
        options,
        Box::new(move |cc| {
            Ok(Box::new(InstallerWizardApp::new(
                cc,
                uninstall_mode,
                initial_dir,
                source_dir,
            )))
        }),
    )
    .map_err(|e| AppError::Internal(format!("Installer GUI runtime error: {}", e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_step_transitions_and_byte_formatting_work_cleanly() {
        assert_eq!(WizardStep::Welcome.next(), Some(WizardStep::License));
        assert_eq!(WizardStep::License.prev(), Some(WizardStep::Welcome));
        assert_eq!(WizardStep::Options.next(), Some(WizardStep::Installing));
        assert_eq!(WizardStep::Installing.prev(), None);
        assert_eq!(WizardStep::Finished.next(), None);

        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(2048), "2 KB");
        assert_eq!(format_bytes_human(15 * 1024 * 1024), "15.0 MB");
        assert_eq!(format_bytes_human(2 * 1024 * 1024 * 1024), "2.00 GB");
    }
}
