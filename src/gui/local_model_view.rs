use crate::gui::state::{AppCore, ToastKind, ToastNotice};
use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::local_llm::hardware::FitStatus;
use crate::local_llm::installer::ProgressCallback;
use crate::local_llm::{
    LocalLlmInstallRequest, LocalLlmStatusSnapshot, LocalLlmUninstallRequest, LocalServerState,
};
use eframe::egui;
use std::sync::Arc;

pub struct LocalModelViewState {
    pub status: Option<LocalLlmStatusSnapshot>,
    pub selected_model_id: String,
    pub backend_override: String,
    pub mirror_url: String,
    pub release_tag: String,
    pub context_size: u32,
    pub confirm_install_open: bool,
    pub confirm_auto_start: bool,
    pub remove_binaries: bool,
    pub remove_models: bool,
    pub remove_endpoint: bool,
    pub confirm_uninstall_open: bool,
    pub show_logs: bool,
    pub busy: bool,
}

impl Default for LocalModelViewState {
    fn default() -> Self {
        Self {
            status: None,
            selected_model_id: "qwen3.5-4b-q4".into(),
            backend_override: "auto".into(),
            mirror_url: "https://huggingface.co".into(),
            release_tag: "latest".into(),
            context_size: 8192,
            confirm_install_open: false,
            confirm_auto_start: true,
            remove_binaries: true,
            remove_models: true,
            remove_endpoint: true,
            confirm_uninstall_open: false,
            show_logs: false,
            busy: false,
        }
    }
}

impl LocalModelViewState {
    pub fn sync_from(&mut self, snap: LocalLlmStatusSnapshot) {
        self.selected_model_id = snap.settings.selected_model_id.clone();
        self.backend_override = snap
            .settings
            .backend_override
            .clone()
            .unwrap_or_else(|| "auto".into());
        self.mirror_url = snap.settings.hf_mirror_base_url.clone();
        self.release_tag = snap.settings.llama_cpp_release_tag.clone();
        self.context_size = snap.settings.context_size;
        self.status = Some(snap);
    }
}

pub fn format_bytes_gib(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{:.1} GB", gb)
    } else {
        format!("{} MB", (bytes / (1024 * 1024)).max(1))
    }
}

pub fn format_ram_mb(mb: u64) -> String {
    if mb == 0 {
        "Unknown".into()
    } else if mb >= 1024 {
        format!("{:.1} GB", mb as f64 / 1024.0)
    } else {
        format!("{} MB", mb)
    }
}

pub fn render_local_model_view(
    ui: &mut egui::Ui,
    p: FluentPalette,
    view: &mut LocalModelViewState,
    core: &AppCore,
) {
    // Lazily load status ONLY when the user actually opens the Local Model view (strictly opt-in!)
    let need_refresh = core
        .live
        .lock()
        .map(|mut g| std::mem::take(&mut g.needs_refresh_local_llm))
        .unwrap_or(false);
    if view.status.is_none() || need_refresh {
        if let Ok(snap) = core.local_llm.get_status() {
            view.sync_from(snap);
            view.busy = false;
        }
    }

    let (live_progress, live_health) = core
        .live
        .lock()
        .ok()
        .map(|g| (g.local_llm_progress.clone(), g.local_health.clone()))
        .unwrap_or((None, None));
    let is_downloading = live_progress.as_ref().map(|pr| pr.active).unwrap_or(false);

    let Some(snap) = view.status.clone() else {
        ui.label("Unable to load local LLM status.");
        return;
    };

    let binary_installed = snap.installed_binary.is_some();
    let selected_installed = snap
        .installed_models
        .iter()
        .any(|m| m.model_id == view.selected_model_id);
    let is_running = matches!(snap.server.status, LocalServerState::Running);

    egui::ScrollArea::vertical()
        .id_salt("local_llm_scroll")
        .max_height(500.0)
        .show(ui, |ui| {
            // 1. Header & Server Status Card
            card_frame(p).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Optional Local Vision LLM (Managed llama.cpp)")
                            .strong()
                            .size(14.5),
                    );
                    let (st_lbl, st_col) = match &snap.server.status {
                        LocalServerState::Running => ("Running", p.success),
                        LocalServerState::Starting => ("Starting…", p.accent),
                        LocalServerState::Stopping => ("Stopping…", p.warning),
                        LocalServerState::Crashed { .. } => ("Crashed", p.danger),
                        LocalServerState::Error { .. } => ("Error", p.danger),
                        LocalServerState::Stopped => ("Stopped", p.text_muted),
                    };
                    badge_ui(ui, st_lbl, st_col);

                    let mut enabled = snap.settings.enabled;
                    if ui.checkbox(&mut enabled, "Enable Local Inference").changed() {
                        let mut next = snap.settings.clone();
                        next.enabled = enabled;
                        let mgr = core.local_llm.clone();
                        let live = core.live.clone();
                        let sink = core.sink.clone();
                        core.runtime.spawn(async move {
                            match mgr.save_local_settings(next).await {
                                Ok(_) => {
                                    if let Ok(mut g) = live.lock() {
                                        g.needs_refresh_local_llm = true;
                                        g.pending_toast = Some(ToastNotice::new(
                                            if enabled {
                                                "Local inference enabled."
                                            } else {
                                                "Local inference disabled & server stopped (downloaded files preserved)."
                                            },
                                            ToastKind::Info,
                                        ));
                                    }
                                }
                                Err(e) => {
                                    if let Ok(mut g) = live.lock() {
                                        g.pending_toast = Some(ToastNotice::new(
                                            e.to_string(),
                                            ToastKind::Error,
                                        ));
                                    }
                                }
                            }
                            sink.wake_ui();
                        });
                    }
                });

                ui.label(
                    egui::RichText::new(
                        "Runs llama-server exclusively on 127.0.0.1 and registers through the existing OpenAI-compatible adapter. Nothing downloads until you explicitly confirm.",
                    )
                    .size(11.5)
                    .color(p.text_secondary),
                );

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Endpoint: {} | Binary: {}",
                            snap.server
                                .endpoint_url
                                .as_deref()
                                .unwrap_or("Not running (127.0.0.1)"),
                            snap.installed_binary
                                .as_ref()
                                .map(|b| format!("{} ({:?})", b.release_tag, b.backend))
                                .unwrap_or_else(|| "Not installed".into())
                        ))
                        .size(11.5),
                    );
                    if let Some(pid) = snap.server.pid {
                        badge_ui(ui, &format!("PID {}", pid), p.text_secondary);
                    }
                });

                if let LocalServerState::Crashed { message } | LocalServerState::Error { message } =
                    &snap.server.status
                {
                    ui.label(egui::RichText::new(message).color(p.danger).size(11.5));
                }

                ui.horizontal_wrapped(|ui| {
                    if !binary_installed || !selected_installed {
                        if ui
                            .add_enabled(
                                !view.busy && !is_downloading,
                                egui::Button::new(
                                    egui::RichText::new("⚡ 1-Click Setup & Start (Recommended)")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .clicked()
                        {
                            view.confirm_auto_start = true;
                            view.confirm_install_open = true;
                        }
                    } else if !is_running {
                        if ui
                            .add_enabled(
                                !view.busy && !is_downloading,
                                egui::Button::new(
                                    egui::RichText::new("▶ 1-Click Start & Use")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .clicked()
                        {
                            view.busy = true;
                            let mgr = core.local_llm.clone();
                            let live = core.live.clone();
                            let sink = core.sink.clone();
                            let target_model = view.selected_model_id.clone();
                            core.runtime.spawn(async move {
                                match mgr.one_click_switch_and_start_model(&target_model, false).await {
                                    Ok(_) => {
                                        if let Ok(mut g) = live.lock() {
                                            g.needs_refresh_local_llm = true;
                                            g.needs_refresh_endpoints = true;
                                            g.pending_toast = Some(ToastNotice::new(
                                                format!("Started '{}' on 127.0.0.1 and set as default endpoint.", target_model),
                                                ToastKind::Success,
                                            ));
                                        }
                                    }
                                    Err(e) => {
                                        if let Ok(mut g) = live.lock() {
                                            g.needs_refresh_local_llm = true;
                                            g.pending_toast =
                                                Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                                        }
                                    }
                                }
                                sink.wake_ui();
                            });
                        }
                    } else {
                        if ui
                            .add_enabled(
                                !view.busy,
                                egui::Button::new(
                                    egui::RichText::new("⏹ Stop Server")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(p.danger),
                            )
                            .clicked()
                        {
                            view.busy = true;
                            let mgr = core.local_llm.clone();
                            let live = core.live.clone();
                            let sink = core.sink.clone();
                            core.runtime.spawn(async move {
                                let _ = mgr.stop_server().await;
                                if let Ok(mut g) = live.lock() {
                                    g.needs_refresh_local_llm = true;
                                    g.pending_toast = Some(ToastNotice::new(
                                        "Managed local llama-server stopped.",
                                        ToastKind::Info,
                                    ));
                                }
                                sink.wake_ui();
                            });
                        }
                        if ui
                            .add_enabled(!view.busy, egui::Button::new("🔄 Restart"))
                            .clicked()
                        {
                            view.busy = true;
                            let mgr = core.local_llm.clone();
                            let live = core.live.clone();
                            let sink = core.sink.clone();
                            let target_model = view.selected_model_id.clone();
                            core.runtime.spawn(async move {
                                match mgr.one_click_switch_and_start_model(&target_model, false).await {
                                    Ok(_) => {
                                        if let Ok(mut g) = live.lock() {
                                            g.needs_refresh_local_llm = true;
                                            g.needs_refresh_endpoints = true;
                                            g.pending_toast = Some(ToastNotice::new(
                                                format!("Restarted local server ({}).", target_model),
                                                ToastKind::Success,
                                            ));
                                        }
                                    }
                                    Err(e) => {
                                        if let Ok(mut g) = live.lock() {
                                            g.needs_refresh_local_llm = true;
                                            g.pending_toast =
                                                Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                                        }
                                    }
                                }
                                sink.wake_ui();
                            });
                        }
                    }

                    if ui.add_enabled(!view.busy, egui::Button::new("🩺 Health Check")).clicked() {
                        let mgr = core.local_llm.clone();
                        let live = core.live.clone();
                        let sink = core.sink.clone();
                        core.runtime.spawn(async move {
                            match mgr.one_click_health_check().await {
                                Ok(rep) => {
                                    let kind = if rep.ok { ToastKind::Success } else { ToastKind::Info };
                                    let msg = rep.summary.clone();
                                    if let Ok(mut g) = live.lock() {
                                        g.local_health = Some(rep);
                                        g.pending_toast = Some(ToastNotice::new(msg, kind));
                                    }
                                }
                                Err(e) => {
                                    if let Ok(mut g) = live.lock() {
                                        g.pending_toast = Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                                    }
                                }
                            }
                            sink.wake_ui();
                        });
                    }

                    if ui
                        .button(if view.show_logs {
                            "Hide Logs"
                        } else {
                            "Server Logs"
                        })
                        .clicked()
                    {
                        view.show_logs = !view.show_logs;
                    }
                });

                if let Some(health) = &live_health {
                    ui.horizontal_wrapped(|ui| {
                        badge_ui(
                            ui,
                            if health.ok { "HEALTH OK" } else { "CHECK ISSUES" },
                            if health.ok { p.success } else { p.warning },
                        );
                        ui.label(
                            egui::RichText::new(&health.summary)
                                .size(11.0)
                                .color(if health.ok { p.success } else { p.warning }),
                        );
                    });
                }

                if view.show_logs {
                    ui.code(if snap.server.logs.is_empty() {
                        "No llama-server logs captured yet.".to_string()
                    } else {
                        snap.server.logs.join("\n")
                    });
                }
            });

            ui.add_space(6.0);

            // 2. Hardware Detection & Backend Override Card
            card_frame(p).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Hardware & Backend").strong().size(13.0));
                    if ui.small_button("Re-scan Hardware").clicked() {
                        let _ = core.local_llm.get_or_detect_hardware(true);
                        if let Ok(fresh) = core.local_llm.get_status() {
                            view.sync_from(fresh);
                        }
                    }
                });
                ui.label(
                    egui::RichText::new(format!(
                        "{}/{} • RAM: {} total ({} free) • Dedicated VRAM: {}",
                        snap.hardware.os,
                        snap.hardware.arch,
                        format_ram_mb(snap.hardware.total_ram_mb),
                        format_ram_mb(snap.hardware.available_ram_mb),
                        snap.hardware
                            .best_dedicated_vram_mb
                            .map(format_ram_mb)
                            .unwrap_or_else(|| "None detected".into())
                    ))
                    .size(11.5)
                    .color(p.text_secondary),
                );
                if !snap.hardware.gpus.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for g in &snap.hardware.gpus {
                            badge_ui(
                                ui,
                                &format!(
                                    "{}: {}{}",
                                    g.vendor,
                                    g.name,
                                    if g.is_integrated_or_unified {
                                        " (Shared)"
                                    } else {
                                        ""
                                    }
                                ),
                                p.text_secondary,
                            );
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Backend:");
                    let mut changed_cfg = false;
                    egui::ComboBox::from_id_salt("local_backend_combo")
                        .selected_text(if view.backend_override == "auto" {
                            format!("Auto ({})", snap.backend.auto_recommended.label())
                        } else {
                            view.backend_override.to_uppercase()
                        })
                        .show_ui(ui, |ui| {
                            for (val, lbl) in [
                                ("auto", "Auto"),
                                ("cuda", "NVIDIA CUDA"),
                                ("vulkan", "Vulkan GPU"),
                                ("cpu", "CPU Only"),
                            ] {
                                if ui
                                    .selectable_value(&mut view.backend_override, val.into(), lbl)
                                    .changed()
                                {
                                    changed_cfg = true;
                                }
                            }
                        });
                    ui.label("Ctx:");
                    if ui
                        .add(egui::DragValue::new(&mut view.context_size).range(2048..=65536).speed(512))
                        .changed()
                    {
                        changed_cfg = true;
                    }
                    if changed_cfg {
                        let mut next = snap.settings.clone();
                        next.backend_override = if view.backend_override == "auto" {
                            None
                        } else {
                            Some(view.backend_override.clone())
                        };
                        next.context_size = view.context_size;
                        let mgr = core.local_llm.clone();
                        let live = core.live.clone();
                        let sink = core.sink.clone();
                        core.runtime.spawn(async move {
                            let _ = mgr.save_local_settings(next).await;
                            if let Ok(mut g) = live.lock() {
                                g.needs_refresh_local_llm = true;
                            }
                            sink.wake_ui();
                        });
                    }
                });
                if let Some(w) = &snap.backend.warning {
                    ui.label(egui::RichText::new(format!("Warning: {}", w)).color(p.warning).size(11.5));
                }
            });

            ui.add_space(6.0);

            // 3. Vision Model Selection, Mirror & Confirmed On-Demand Download
            card_frame(p).show(ui, |ui| {
                ui.label(egui::RichText::new("Vision Models (GGUF + matching --mmproj)").strong().size(13.0));
                for rec in &snap.recommendations {
                    let is_sel = rec.model.id == view.selected_model_id;
                    let is_dl = snap
                        .installed_models
                        .iter()
                        .any(|m| m.model_id == rec.model.id);
                    egui::Frame::none()
                        .fill(if is_sel { p.bg_input } else { p.bg_card })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if is_sel { p.accent } else { p.border },
                        ))
                        .rounding(egui::Rounding::same(7.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .radio(is_sel, &rec.model.display_name)
                                    .clicked()
                                {
                                    view.selected_model_id = rec.model.id.clone();
                                    let mut next = snap.settings.clone();
                                    next.selected_model_id = rec.model.id.clone();
                                    let mgr = core.local_llm.clone();
                                    let live = core.live.clone();
                                    let sink = core.sink.clone();
                                    core.runtime.spawn(async move {
                                        let _ = mgr.save_local_settings(next).await;
                                        if let Ok(mut g) = live.lock() {
                                            g.needs_refresh_local_llm = true;
                                        }
                                        sink.wake_ui();
                                    });
                                }
                                if rec.is_top_pick {
                                    badge_ui(ui, "Recommended", p.accent);
                                }
                                if is_dl {
                                    badge_ui(ui, "Installed", p.success);
                                }
                                match rec.fit {
                                    FitStatus::CompatibleWithWarning => {
                                        badge_ui(ui, "Tight Memory", p.warning);
                                    }
                                    FitStatus::ExceedsMemory => {
                                        badge_ui(ui, "Exceeds Memory", p.danger);
                                    }
                                    FitStatus::Recommended => {}
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "~{} download • ~{} runtime",
                                        format_bytes_gib(rec.model.estimated_total_download_bytes()),
                                        format_ram_mb(rec.estimated_runtime_memory_mb)
                                    ))
                                    .size(11.0)
                                    .color(p.text_muted),
                                );

                                // Per-model 1-Click Switch / Download & Start action button
                                let is_active_running = is_running
                                    && snap.server.model_id.as_deref() == Some(rec.model.id.as_str());
                                if is_active_running {
                                    badge_ui(ui, "Active Now", p.success);
                                } else if is_dl && binary_installed {
                                    if ui
                                        .add_enabled(
                                            !view.busy && !is_downloading,
                                            egui::Button::new("⚡ 1-Click Switch & Start").small(),
                                        )
                                        .clicked()
                                    {
                                        view.busy = true;
                                        view.selected_model_id = rec.model.id.clone();
                                        let mgr = core.local_llm.clone();
                                        let live = core.live.clone();
                                        let sink = core.sink.clone();
                                        let mid = rec.model.id.clone();
                                        core.runtime.spawn(async move {
                                            match mgr.one_click_switch_and_start_model(&mid, false).await {
                                                Ok(_) => {
                                                    if let Ok(mut g) = live.lock() {
                                                        g.needs_refresh_local_llm = true;
                                                        g.needs_refresh_endpoints = true;
                                                        g.pending_toast = Some(ToastNotice::new(
                                                            format!("Switched & started local model '{}'.", mid),
                                                            ToastKind::Success,
                                                        ));
                                                    }
                                                }
                                                Err(e) => {
                                                    if let Ok(mut g) = live.lock() {
                                                        g.needs_refresh_local_llm = true;
                                                        g.pending_toast = Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                                                    }
                                                }
                                            }
                                            sink.wake_ui();
                                        });
                                    }
                                } else if ui
                                    .add_enabled(
                                        !view.busy && !is_downloading,
                                        egui::Button::new("⬇ Download & Start").small(),
                                    )
                                    .clicked()
                                {
                                    view.selected_model_id = rec.model.id.clone();
                                    view.confirm_auto_start = true;
                                    view.confirm_install_open = true;
                                }
                            });
                            ui.label(
                                egui::RichText::new(format!("{} — {}", rec.model.tier_label, rec.rationale))
                                    .size(11.0)
                                    .color(p.text_secondary),
                            );
                            for w in &rec.warnings {
                                ui.label(
                                    egui::RichText::new(format!("⚠ {}", w))
                                        .size(11.0)
                                        .color(if rec.fit == FitStatus::ExceedsMemory {
                                            p.danger
                                        } else {
                                            p.warning
                                        }),
                                );
                            }
                        });
                    ui.add_space(3.0);
                }

                ui.horizontal(|ui| {
                    ui.label("HF Mirror:");
                    ui.add(
                        egui::TextEdit::singleline(&mut view.mirror_url)
                            .desired_width(240.0),
                    );
                    if ui.small_button("Official").clicked() {
                        view.mirror_url = "https://huggingface.co".into();
                    }
                    if ui.small_button("HF-Mirror").clicked() {
                        view.mirror_url = "https://hf-mirror.com".into();
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    if !is_downloading {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Install llama.cpp & Download Selected Model")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .clicked()
                        {
                            view.confirm_install_open = true;
                        }
                    } else if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Cancel Download")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(p.danger),
                        )
                        .clicked()
                    {
                        core.local_llm.cancel_download();
                        core.notify("Download cancelled and partial files removed.", ToastKind::Info);
                    }
                });

                if view.confirm_install_open && !is_downloading {
                    let est = snap
                        .recommendations
                        .iter()
                        .find(|r| r.model.id == view.selected_model_id)
                        .map(|r| r.model.estimated_total_download_bytes())
                        .unwrap_or(3_400_000_000);
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .stroke(egui::Stroke::new(1.0_f32, p.warning))
                        .rounding(egui::Rounding::same(7.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Confirm download (~{}) into {} from {}?",
                                    format_bytes_gib(est),
                                    snap.data_root,
                                    view.mirror_url
                                ))
                                .strong()
                                .color(p.warning),
                            );
                            ui.checkbox(
                                &mut view.confirm_auto_start,
                                "Automatically start llama-server & set as default endpoint when finished",
                            );
                            ui.horizontal(|ui| {
                                let btn_txt = if view.confirm_auto_start {
                                    "Confirm, Download & Start"
                                } else {
                                    "Confirm & Download Only"
                                };
                                if ui.button(btn_txt).clicked() {
                                    view.confirm_install_open = false;
                                    let auto_start = view.confirm_auto_start;
                                    let req = LocalLlmInstallRequest {
                                        confirmed: true,
                                        model_id: Some(view.selected_model_id.clone()),
                                        backend_override: Some(view.backend_override.clone()),
                                        hf_mirror_base_url: Some(view.mirror_url.trim().to_string()),
                                        release_tag: Some(view.release_tag.trim().to_string()),
                                        install_binary: true,
                                        install_model: true,
                                        force_reinstall_binary: false,
                                    };
                                    let mgr = core.local_llm.clone();
                                    let live = core.live.clone();
                                    let sink = core.sink.clone();
                                    let live_p = live.clone();
                                    let sink_p = sink.clone();
                                    let cb: ProgressCallback = Arc::new(move |ev| {
                                        if let Ok(mut g) = live_p.lock() {
                                            g.local_llm_progress = Some(ev);
                                        }
                                        sink_p.wake_ui();
                                    });
                                    core.runtime.spawn(async move {
                                        let outcome = if auto_start {
                                            mgr.one_click_setup_and_start(req, false, Some(cb)).await
                                        } else {
                                            mgr.install(req, Some(cb)).await
                                        };
                                        match outcome {
                                            Ok(_) => {
                                                if let Ok(mut g) = live.lock() {
                                                    g.needs_refresh_local_llm = true;
                                                    g.needs_refresh_endpoints = true;
                                                    g.pending_toast = Some(ToastNotice::new(
                                                        if auto_start {
                                                            "1-Click Local Model ready! llama-server started and selected as default."
                                                        } else {
                                                            "Downloaded llama.cpp & vision model + mmproj."
                                                        },
                                                        ToastKind::Success,
                                                    ));
                                                }
                                            }
                                            Err(e) => {
                                                if let Ok(mut g) = live.lock() {
                                                    g.needs_refresh_local_llm = true;
                                                    g.pending_toast = Some(ToastNotice::new(
                                                        e.to_string(),
                                                        ToastKind::Error,
                                                    ));
                                                }
                                            }
                                        }
                                        sink.wake_ui();
                                    });
                                }
                                if ui.button("Cancel").clicked() {
                                    view.confirm_install_open = false;
                                }
                            });
                        });
                }

                if let Some(pr) = &live_progress {
                    if pr.active || pr.stage == "completed" || pr.stage == "cancelled" || pr.stage == "error" {
                        ui.add(
                            egui::ProgressBar::new((pr.overall_percent / 100.0).clamp(0.0, 1.0))
                                .text(format!("{} ({:.0}%)", pr.message, pr.overall_percent)),
                        );
                    }
                }
            });

            ui.add_space(6.0);

            // 4. Granular Confirmed Uninstall
            card_frame(p).show(ui, |ui| {
                ui.label(egui::RichText::new("Uninstall Managed Local LLM Components").strong().size(13.0));
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut view.remove_binaries, "Remove llama.cpp binaries");
                    ui.checkbox(&mut view.remove_models, "Remove downloaded model & projector files");
                    ui.checkbox(&mut view.remove_endpoint, "Remove local endpoint configuration");
                });
                let any_sel = view.remove_binaries || view.remove_models || view.remove_endpoint;
                if !view.confirm_uninstall_open {
                    if ui
                        .add_enabled(any_sel, egui::Button::new("Uninstall Selected…"))
                        .clicked()
                    {
                        view.confirm_uninstall_open = true;
                    }
                } else {
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Confirm Permanent Removal")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(p.danger),
                            )
                            .clicked()
                        {
                            view.confirm_uninstall_open = false;
                            let req = LocalLlmUninstallRequest {
                                confirmed: true,
                                remove_binaries: view.remove_binaries,
                                remove_models: view.remove_models,
                                remove_endpoint: view.remove_endpoint,
                            };
                            let mgr = core.local_llm.clone();
                            let live = core.live.clone();
                            let sink = core.sink.clone();
                            core.runtime.spawn(async move {
                                match mgr.uninstall(req).await {
                                    Ok(res) => {
                                        if let Ok(mut g) = live.lock() {
                                            g.needs_refresh_local_llm = true;
                                            g.needs_refresh_endpoints = true;
                                            g.pending_toast = Some(ToastNotice::new(
                                                res.summary,
                                                ToastKind::Success,
                                            ));
                                        }
                                    }
                                    Err(e) => {
                                        if let Ok(mut g) = live.lock() {
                                            g.pending_toast = Some(ToastNotice::new(
                                                e.to_string(),
                                                ToastKind::Error,
                                            ));
                                        }
                                    }
                                }
                                sink.wake_ui();
                            });
                        }
                        if ui.button("Cancel").clicked() {
                            view.confirm_uninstall_open = false;
                        }
                    });
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_download_sizes_and_memory_units_cleanly() {
        assert_eq!(format_bytes_gib(3_370_000_000), "3.1 GB");
        assert_eq!(format_bytes_gib(520_000_000), "495 MB");
        assert_eq!(format_ram_mb(16_384), "16.0 GB");
        assert_eq!(format_ram_mb(0), "Unknown");
    }
}
