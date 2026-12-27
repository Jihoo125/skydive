pub mod activity_panel;
pub mod command_bar;
pub mod endpoints_view;
pub mod hotkeys;
pub mod local_model_view;
pub mod modals;
pub mod settings_view;
pub mod state;
pub mod theme;
pub mod visualizer;

use crate::agent::AgentEventSink;
use crate::cli::{format_session_markdown_report, pilot_rank_for_completed};
use crate::error::AppResult;
use crate::gui::activity_panel::{
    render_activity_panel, ActivityPanelEvent, ActivityPanelState,
};
use crate::gui::command_bar::{
    parse_slash_command, pick_next_surprise_prompt, render_command_bar, CommandBarEvent,
    CommandBarState, SlashAction,
};
use crate::gui::endpoints_view::{render_endpoints_view, EndpointsViewState};
use crate::gui::hotkeys::{poll_in_app_shortcuts, GlobalStopHotkeyGuard, ShortcutTrigger};
use crate::gui::local_model_view::{render_local_model_view, LocalModelViewState};
use crate::gui::modals::{
    render_command_palette, render_workflows_modal, CommandPaletteState, ModalAction,
    WorkflowsModalState,
};
use crate::gui::settings_view::{render_settings_section, SettingsViewState};
use crate::gui::state::{AppCore, SettingsSection, ToastKind, ToastNotice};
use crate::gui::theme::{apply_fluent_theme, badge_ui, card_frame, FluentPalette};
use crate::gui::visualizer::{render_desktop_visualizer, VisualizerEvent, VisualizerState};
use crate::interaction::input_win32::write_clipboard_text;
use crate::local_llm::LOCAL_MANAGED_PROVIDER_NAME;
use crate::models::{
    apply_permission_profile, AppSettings, EndpointConfig, MemoryItemRecord, TaskSessionRecord,
    WorkflowRecord,
};
use crate::perception::capture::{list_monitors, MonitorInfo};
use crate::perception::observe_desktop;
use chrono::Utc;
use eframe::egui;

pub struct SkydiveNativeApp {
    core: AppCore,
    settings: AppSettings,
    endpoints: Vec<EndpointConfig>,
    active_endpoint_id: String,
    workflows: Vec<WorkflowRecord>,
    sessions: Vec<TaskSessionRecord>,
    monitors: Vec<MonitorInfo>,
    command_bar: CommandBarState,
    activity_panel: ActivityPanelState,
    visualizer: VisualizerState,
    endpoints_view: EndpointsViewState,
    local_model_view: LocalModelViewState,
    settings_view: SettingsViewState,
    workflows_modal: WorkflowsModalState,
    palette: CommandPaletteState,
    _hotkey_guard: GlobalStopHotkeyGuard,
    settings_open: bool,
    settings_section: SettingsSection,
    quick_start_dismissed: bool,
    mini_mode: bool,
    last_applied_mini_mode: bool,
    toast: Option<ToastNotice>,
}

impl SkydiveNativeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, core: AppCore) -> Self {
        core.sink.attach_egui_ctx(cc.egui_ctx.clone());
        let settings = core.db.load_settings().unwrap_or_default();
        let endpoints = core.endpoints.list_endpoints().unwrap_or_default();
        let active_endpoint_id = endpoints
            .iter()
            .find(|e| e.is_default)
            .or_else(|| endpoints.first())
            .map(|e| e.id.clone())
            .unwrap_or_default();
        let workflows = core.db.list_workflows().unwrap_or_default();
        let sessions = core.db.list_sessions(40).unwrap_or_default();
        let monitors = list_monitors().unwrap_or_default();

        apply_fluent_theme(
            &cc.egui_ctx,
            &settings.appearance.theme,
            settings.appearance.compact_mode,
        );

        let orch_hk = core.orchestrator.clone();
        let voice_hk = core.voice.clone();
        let live_hk = core.live.clone();
        let sink_hk = core.sink.clone();
        let hotkey_guard = GlobalStopHotkeyGuard::start(
            &settings.shortcuts.global_stop_shortcut,
            std::sync::Arc::new(move || {
                orch_hk.cancel_current_task();
                voice_hk.interrupt();
                if let Ok(mut g) = live_hk.lock() {
                    g.pending_toast = Some(ToastNotice::new(
                        "Emergency Stop hotkey triggered!",
                        ToastKind::Error,
                    ));
                }
                sink_hk.wake_ui();
            }),
        );

        Self {
            core,
            settings,
            endpoints,
            active_endpoint_id,
            workflows,
            sessions,
            monitors,
            command_bar: CommandBarState::default(),
            activity_panel: ActivityPanelState::default(),
            visualizer: VisualizerState::default(),
            endpoints_view: EndpointsViewState::default(),
            local_model_view: LocalModelViewState::default(),
            settings_view: SettingsViewState::default(),
            workflows_modal: WorkflowsModalState::default(),
            palette: CommandPaletteState::default(),
            _hotkey_guard: hotkey_guard,
            settings_open: false,
            settings_section: SettingsSection::Endpoints,
            quick_start_dismissed: false,
            mini_mode: false,
            last_applied_mini_mode: false,
            toast: None,
        }
    }

    fn notify(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toast = Some(ToastNotice::new(msg, kind));
    }

    fn reload_endpoints(&mut self) {
        if let Ok(list) = self.core.endpoints.list_endpoints() {
            let keep = list.iter().any(|e| e.id == self.active_endpoint_id);
            if !keep {
                self.active_endpoint_id = list
                    .iter()
                    .find(|e| e.is_default)
                    .or_else(|| list.first())
                    .map(|e| e.id.clone())
                    .unwrap_or_default();
            }
            self.endpoints = list;
        }
    }

    fn reload_sessions(&mut self) {
        if let Ok(list) = self.core.db.list_sessions(40) {
            self.sessions = list;
        }
    }

    fn reload_workflows(&mut self) {
        if let Ok(list) = self.core.db.list_workflows() {
            self.workflows = list;
        }
    }

    fn apply_modal_action(&mut self, action: ModalAction) {
        match action {
            ModalAction::RunInstruction(instr) => self.handle_submit_instruction(instr),
            ModalAction::SwitchEndpoint(ep_id) => {
                self.active_endpoint_id = ep_id;
                self.notify("Switched active AI endpoint.", ToastKind::Success);
            }
            ModalAction::ApplySafetyProfile(prof) => {
                apply_permission_profile(&mut self.settings, prof);
                self.save_settings();
                self.notify(
                    format!("Applied Safety Profile: {}.", prof.label()),
                    ToastKind::Success,
                );
            }
            ModalAction::SetCostCap(cap) => {
                self.settings.agent.max_cost_usd_per_task = cap;
                self.settings_view.numeric_bufs_synced = false;
                self.save_settings();
                let msg = cap
                    .map(|v| format!("Set per-task USD spend cap to ${:.2}.", v))
                    .unwrap_or_else(|| "Cleared per-task USD spend cap (Unlimited).".into());
                self.notify(msg, ToastKind::Success);
            }
            ModalAction::OpenSettings(sec) => {
                self.settings_section = sec;
                self.settings_open = true;
            }
            ModalAction::OpenWorkflows => {
                self.reload_workflows();
                self.workflows_modal.open = true;
            }
            ModalAction::ToggleTheme => {
                self.settings.appearance.theme =
                    if self.settings.appearance.theme.eq_ignore_ascii_case("light") {
                        "dark".into()
                    } else {
                        "light".into()
                    };
                self.save_settings();
            }
            ModalAction::TogglePrivacyBlur => {
                self.settings.privacy.privacy_blur_mode = !self.settings.privacy.privacy_blur_mode;
                self.save_settings();
            }
            ModalAction::ToggleMiniMode => {
                self.mini_mode = !self.mini_mode;
            }
            ModalAction::ToggleDryRun => {
                self.settings.agent.dry_run_mode = !self.settings.agent.dry_run_mode;
                self.save_settings();
            }
            ModalAction::ToggleStepByStep => {
                self.settings.agent.step_by_step_mode = !self.settings.agent.step_by_step_mode;
                self.save_settings();
            }
            ModalAction::ToggleVideoStream => {
                self.settings.capture.video_stream_enabled =
                    !self.settings.capture.video_stream_enabled;
                self.save_settings();
                self.notify(
                    if self.settings.capture.video_stream_enabled {
                        format!(
                            "Video Streaming Model mode ON ({:.1} fps, up to {} frames/turn).",
                            self.settings.capture.video_stream_fps,
                            self.settings.capture.video_stream_max_frames
                        )
                    } else {
                        "Video Streaming Model mode OFF (single screenshot per turn).".into()
                    },
                    ToastKind::Info,
                );
            }
            ModalAction::CheckForUpdates => {
                self.trigger_update_check();
                self.settings_section = SettingsSection::Diagnostics;
                self.settings_open = true;
            }
            ModalAction::LocalOneClickHealthCheck => {
                let mgr = self.core.local_llm.clone();
                let live = self.core.live.clone();
                let sink = self.core.sink.clone();
                self.core.runtime.spawn(async move {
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
            ModalAction::StartLocalServer => {
                let mgr = self.core.local_llm.clone();
                let live = self.core.live.clone();
                let sink = self.core.sink.clone();
                self.core.runtime.spawn(async move {
                    let res = mgr.start_server(false).await;
                    if let Ok(mut g) = live.lock() {
                        match res {
                            Ok(st) => {
                                g.needs_refresh_endpoints = true;
                                g.pending_toast = Some(ToastNotice::new(
                                    format!(
                                        "Local llama-server started ({}).",
                                        st.server.endpoint_url.unwrap_or_default()
                                    ),
                                    ToastKind::Success,
                                ));
                            }
                            Err(e) => {
                                g.pending_toast = Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                            }
                        }
                    }
                    sink.wake_ui();
                });
            }
            ModalAction::StopLocalServer => {
                let mgr = self.core.local_llm.clone();
                let live = self.core.live.clone();
                let sink = self.core.sink.clone();
                self.core.runtime.spawn(async move {
                    let res = mgr.stop_server().await;
                    if let Ok(mut g) = live.lock() {
                        match res {
                            Ok(_) => {
                                g.pending_toast = Some(ToastNotice::new(
                                    "Stopped local llama-server.",
                                    ToastKind::Info,
                                ));
                            }
                            Err(e) => {
                                g.pending_toast = Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                            }
                        }
                    }
                    sink.wake_ui();
                });
            }
            ModalAction::WorkflowsChanged => self.reload_workflows(),
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.core.db.save_settings(&self.settings) {
            self.notify(format!("Failed to save settings: {}", e), ToastKind::Error);
        }
    }

    fn trigger_update_check(&self) {
        let logger = self.core.logger.clone();
        let live = self.core.live.clone();
        let sink = self.core.sink.clone();
        self.core.runtime.spawn(async move {
            match crate::update::check_github_latest_release(&logger).await {
                Ok(res) => {
                    let msg = if res.update_available {
                        format!(
                            "Update v{} available! Open Settings -> Diagnostics to download & verify.",
                            res.latest_version
                        )
                    } else {
                        format!("Open Skydive v{} is up to date.", res.current_version)
                    };
                    if let Ok(mut g) = live.lock() {
                        g.update_check = Some(res);
                        g.pending_toast = Some(ToastNotice::new(msg, ToastKind::Success));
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

    fn selected_endpoint_opt(&self) -> Option<String> {
        if self.active_endpoint_id.is_empty() {
            None
        } else {
            Some(self.active_endpoint_id.clone())
        }
    }

    fn handle_submit_instruction(&mut self, raw: String) {
        if let Some(parsed) = parse_slash_command(&raw) {
            match parsed {
                Ok(SlashAction::ToggleDryRun) => {
                    self.settings.agent.dry_run_mode = !self.settings.agent.dry_run_mode;
                    self.save_settings();
                    self.notify(
                        format!(
                            "Dry-Run Mode {}",
                            if self.settings.agent.dry_run_mode { "enabled" } else { "disabled" }
                        ),
                        ToastKind::Info,
                    );
                }
                Ok(SlashAction::ToggleStepByStep) => {
                    self.settings.agent.step_by_step_mode = !self.settings.agent.step_by_step_mode;
                    self.save_settings();
                    self.notify(
                        format!(
                            "Step-by-Step Mode {}",
                            if self.settings.agent.step_by_step_mode {
                                "enabled"
                            } else {
                                "disabled"
                            }
                        ),
                        ToastKind::Info,
                    );
                }
                Ok(SlashAction::TogglePrivacyBlur) => {
                    self.settings.privacy.privacy_blur_mode =
                        !self.settings.privacy.privacy_blur_mode;
                    self.save_settings();
                }
                Ok(SlashAction::ToggleMiniMode) => {
                    self.mini_mode = !self.mini_mode;
                }
                Ok(SlashAction::ToggleVideoStream) => {
                    self.apply_modal_action(ModalAction::ToggleVideoStream);
                }
                Ok(SlashAction::CheckUpdates) => {
                    self.apply_modal_action(ModalAction::CheckForUpdates);
                }
                Ok(SlashAction::EnqueueTask(task)) => {
                    let _g = self.core.runtime.enter();
                    match self.core.orchestrator.enqueue_task(
                        task,
                        self.selected_endpoint_opt(),
                        self.command_bar.continue_context,
                    ) {
                        Ok(_) => self.notify("Added task to sequential queue.", ToastKind::Success),
                        Err(e) => self.notify(e.to_string(), ToastKind::Error),
                    }
                }
                Ok(SlashAction::ClearQueue) => {
                    self.core.orchestrator.clear_task_queue();
                    self.notify("Cleared task queue.", ToastKind::Info);
                }
                Ok(SlashAction::SaveMemory(fact)) => {
                    let now = Utc::now();
                    let item = MemoryItemRecord {
                        id: uuid::Uuid::new_v4().to_string(),
                        category: "Preferences".into(),
                        content: fact,
                        enabled: true,
                        pinned: false,
                        created_at: now,
                        updated_at: now,
                    };
                    match self.core.db.upsert_memory(&item) {
                        Ok(()) => self.notify("Saved local agent memory fact.", ToastKind::Success),
                        Err(e) => self.notify(e.to_string(), ToastKind::Error),
                    }
                }
                Ok(SlashAction::ApplyProfile(prof)) => {
                    apply_permission_profile(&mut self.settings, prof);
                    self.save_settings();
                    self.notify(
                        format!("Applied Safety Profile: {}.", prof.label()),
                        ToastKind::Success,
                    );
                }
                Ok(SlashAction::ShowCost) => {
                    let st = self.core.orchestrator.current_state();
                    self.notify(
                        format!(
                            "Session spend: ${:.4} ({} tokens){}",
                            st.metrics.estimated_cost_usd,
                            st.metrics.total_tokens,
                            self.settings
                                .agent
                                .max_cost_usd_per_task
                                .map(|c| format!(" | Cap: ${:.2}", c))
                                .unwrap_or_default()
                        ),
                        ToastKind::Info,
                    );
                }
                Ok(SlashAction::ShowStats) => {
                    let done = self.sessions.iter().filter(|s| s.status == "completed").count();
                    let (rank, _) = pilot_rank_for_completed(done);
                    self.notify(
                        format!(
                            "Pilot Rank: {} ({} completed / {} total runs)",
                            rank,
                            done,
                            self.sessions.len()
                        ),
                        ToastKind::Info,
                    );
                }
                Ok(SlashAction::ClearTimeline) => {
                    if let Ok(mut g) = self.core.live.lock() {
                        g.events.clear();
                        g.stream_buffer.clear();
                    }
                    self.notify("Cleared live timeline.", ToastKind::Info);
                }
                Ok(SlashAction::ShowHelp) => {
                    self.notify(
                        "Slash commands: /dry /step /blur /mini /stream /update /queue <task> /clearqueue /memory <fact> /profile <strict|balanced|power> /cost /stats /clear",
                        ToastKind::Info,
                    );
                }
                Err(msg) => self.notify(msg, ToastKind::Error),
            }
            return;
        }

        let ep = self.selected_endpoint_opt();
        let _guard = self.core.runtime.enter();
        match self.core.orchestrator.start_task_with_options(
            raw,
            ep,
            self.command_bar.continue_context,
        ) {
            Ok(_) => self.notify("Started desktop agent task.", ToastKind::Info),
            Err(err) => self.notify(err.to_string(), ToastKind::Error),
        }
    }

    fn render_top_header(&mut self, ctx: &egui::Context, p: FluentPalette) {
        egui::TopBottomPanel::top("skydive_top_header")
            .frame(
                egui::Frame::none()
                    .fill(p.bg_panel)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Open Skydive")
                            .size(16.0)
                            .strong()
                            .color(p.text_primary),
                    );
                    badge_ui(ui, &format!("v{} Pure Rust", env!("CARGO_PKG_VERSION")), p.accent);

                    ui.separator();

                    let selected_label = self
                        .endpoints
                        .iter()
                        .find(|e| e.id == self.active_endpoint_id)
                        .map(|e| {
                            if e.provider_name == LOCAL_MANAGED_PROVIDER_NAME {
                                format!("[Local] {} ({})", e.display_name, e.model_id)
                            } else {
                                format!("{} ({})", e.display_name, e.model_id)
                            }
                        })
                        .unwrap_or_else(|| "No AI Endpoint Configured".into());

                    egui::ComboBox::from_id_salt("header_endpoint_select")
                        .selected_text(selected_label)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for ep in &self.endpoints {
                                let lbl = if ep.provider_name == LOCAL_MANAGED_PROVIDER_NAME {
                                    format!("[Local] {} — {}", ep.display_name, ep.model_id)
                                } else {
                                    format!("{} — {}", ep.display_name, ep.model_id)
                                };
                                ui.selectable_value(&mut self.active_endpoint_id, ep.id.clone(), lbl);
                            }
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Settings").clicked() {
                            self.settings_open = !self.settings_open;
                        }
                        if ui.button("Workflows").clicked() {
                            self.reload_workflows();
                            self.workflows_modal.open = !self.workflows_modal.open;
                        }
                        if ui.button("Palette (Ctrl+P)").clicked() {
                            self.palette.open = !self.palette.open;
                            self.palette.just_opened = self.palette.open;
                        }

                        // Built-in Updater header pill
                        let avail_ver = self
                            .core
                            .live
                            .lock()
                            .ok()
                            .and_then(|g| {
                                g.update_check
                                    .as_ref()
                                    .filter(|u| u.update_available)
                                    .map(|u| u.latest_version.clone())
                            });
                        if let Some(ver) = avail_ver {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(format!("Update v{}", ver))
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(p.success),
                                )
                                .clicked()
                            {
                                self.settings_section = SettingsSection::Diagnostics;
                                self.settings_open = true;
                            }
                        } else if ui.button("Updates").clicked() {
                            self.trigger_update_check();
                            self.settings_section = SettingsSection::Diagnostics;
                            self.settings_open = true;
                        }

                        // 1-Click Local Model header shortcut
                        if ui.button("Local AI").clicked() {
                            self.settings_section = SettingsSection::LocalModel;
                            self.settings_open = true;
                        }

                        // Video Streaming Model live toggle pill
                        let stream_on = self.settings.capture.video_stream_enabled;
                        let stream_btn = if stream_on {
                            egui::Button::new(
                                egui::RichText::new(format!(
                                    "Stream: {:.1}fps",
                                    self.settings.capture.video_stream_fps
                                ))
                                .strong()
                                .color(egui::Color32::WHITE),
                            )
                            .fill(p.accent)
                        } else {
                            egui::Button::new("Video Stream")
                        };
                        if ui.add(stream_btn).clicked() {
                            self.apply_modal_action(ModalAction::ToggleVideoStream);
                        }

                        let next_theme = if self.settings.appearance.theme.eq_ignore_ascii_case("light") {
                            "dark"
                        } else {
                            "light"
                        };
                        let theme_btn = if p.is_dark { "Light" } else { "Dark" };
                        if ui.button(theme_btn).clicked() {
                            self.settings.appearance.theme = next_theme.into();
                            self.save_settings();
                        }

                        let blur_label = if self.settings.privacy.privacy_blur_mode {
                            "Blur: ON"
                        } else {
                            "Privacy Blur"
                        };
                        if ui.button(blur_label).clicked() {
                            self.settings.privacy.privacy_blur_mode =
                                !self.settings.privacy.privacy_blur_mode;
                            self.save_settings();
                        }

                        let mini_label = if self.mini_mode { "Expand" } else { "Mini" };
                        if ui.button(mini_label).clicked() {
                            self.mini_mode = !self.mini_mode;
                        }
                    });
                });
            });
    }

    fn render_quick_start_banner(&mut self, ui: &mut egui::Ui, p: FluentPalette) {
        if !self.endpoints.is_empty() || self.quick_start_dismissed {
            return;
        }
        card_frame(p).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Connect your AI endpoint to begin.")
                            .strong()
                            .size(13.5)
                            .color(p.text_primary),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Connect OpenAI, Anthropic, Gemini, Ollama/LM Studio, or optionally install a 100% local vision model via llama.cpp (nothing downloads until you confirm).",
                        )
                        .size(12.0)
                        .color(p.text_secondary),
                    );
                });
                ui.add_space(8.0);
                if ui.button("Configure AI Endpoint").clicked() {
                    self.settings_section = SettingsSection::Endpoints;
                    self.settings_open = true;
                }
                if ui.button("Use Local Model (auto-install llama.cpp)").clicked() {
                    self.settings_section = SettingsSection::LocalModel;
                    self.settings_open = true;
                }
                if ui.button("Skip").clicked() {
                    self.quick_start_dismissed = true;
                }
            });
        });
        ui.add_space(8.0);
    }
}

impl eframe::App for SkydiveNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = apply_fluent_theme(
            ctx,
            &self.settings.appearance.theme,
            self.settings.appearance.compact_mode,
        );

        // Apply native Mini Command Bar viewport resize + Always-on-Top window level on transition.
        if self.mini_mode != self.last_applied_mini_mode {
            self.last_applied_mini_mode = self.mini_mode;
            if self.mini_mode {
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(640.0, 200.0)));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::Normal,
                ));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1240.0, 800.0)));
            }
        }

        // Poll in-app keyboard shortcuts (Ctrl+P, Ctrl+Shift+M, Ctrl+Shift+B, Ctrl+,, Ctrl+Shift+W, Esc)
        for trig in poll_in_app_shortcuts(ctx) {
            match trig {
                ShortcutTrigger::ToggleCommandPalette => {
                    self.palette.open = !self.palette.open;
                    self.palette.just_opened = self.palette.open;
                }
                ShortcutTrigger::ToggleMiniMode => self.mini_mode = !self.mini_mode,
                ShortcutTrigger::TogglePrivacyBlur => {
                    self.settings.privacy.privacy_blur_mode = !self.settings.privacy.privacy_blur_mode;
                    self.save_settings();
                }
                ShortcutTrigger::ToggleSettings => self.settings_open = !self.settings_open,
                ShortcutTrigger::ToggleWorkflows => {
                    self.reload_workflows();
                    self.workflows_modal.open = !self.workflows_modal.open;
                }
                ShortcutTrigger::EmergencyStopOrClose => {
                    let st = self.core.orchestrator.current_state();
                    let is_active = !matches!(
                        st.status,
                        crate::agent::AgentStatus::Idle
                            | crate::agent::AgentStatus::Completed
                            | crate::agent::AgentStatus::Cancelled
                            | crate::agent::AgentStatus::Error
                    );
                    if is_active {
                        self.core.orchestrator.cancel_current_task();
                        self.core.voice.interrupt();
                        self.notify("Emergency Stop triggered.", ToastKind::Error);
                    } else if self.palette.open {
                        self.palette.open = false;
                    } else if self.workflows_modal.open {
                        self.workflows_modal.open = false;
                    } else if self.settings_open {
                        self.settings_open = false;
                    }
                }
            }
        }

        let (
            refresh_eps,
            refresh_sess,
            incoming_toast,
            snapshot,
            events_copy,
            stream_copy,
            latest_obs,
            obs_history,
            overlay_copy,
        ) = {
            let mut g = self.core.live.lock().expect("live gui mutex poisoned");
            let re = std::mem::take(&mut g.needs_refresh_endpoints);
            let rs = std::mem::take(&mut g.needs_refresh_sessions);
            let t = g.pending_toast.take();
            (
                re,
                rs,
                t,
                g.agent_state.clone(),
                g.events.clone(),
                g.stream_buffer.clone(),
                g.latest_observation.clone(),
                g.observation_history.clone(),
                g.overlay.clone(),
            )
        };
        if refresh_eps {
            self.reload_endpoints();
        }
        if refresh_sess {
            self.reload_sessions();
        }
        if let Some(t) = incoming_toast {
            self.toast = Some(t);
        }
        if self.toast.as_ref().map(|t| t.is_expired()).unwrap_or(false) {
            self.toast = None;
        }

        self.render_top_header(ctx, p);

        if let Some(toast) = &self.toast {
            let col = match toast.kind {
                ToastKind::Success => p.success,
                ToastKind::Error => p.danger,
                ToastKind::Info => p.accent,
            };
            egui::TopBottomPanel::bottom("skydive_toast_bar")
                .frame(
                    egui::Frame::none()
                        .fill(p.bg_card)
                        .stroke(egui::Stroke::new(1.0_f32, col))
                        .inner_margin(egui::Margin::symmetric(12.0, 6.0)),
                )
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new(&toast.message).color(col).size(12.5));
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.bg_window)
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show(ctx, |ui| {
                self.render_quick_start_banner(ui, p);

                let recent_prompts: Vec<String> = self
                    .sessions
                    .iter()
                    .map(|s| s.instruction.clone())
                    .take(20)
                    .collect();

                let bar_events = render_command_bar(
                    ui,
                    p,
                    &mut self.command_bar,
                    &snapshot,
                    &self.settings,
                    !self.endpoints.is_empty(),
                    &recent_prompts,
                );

                for ev in bar_events {
                    match ev {
                        CommandBarEvent::Submit(txt) => self.handle_submit_instruction(txt),
                        CommandBarEvent::InjectGuidance(msg) => {
                            match self.core.orchestrator.inject_user_guidance(msg) {
                                Ok(()) => self.notify("Guidance queued for next step.", ToastKind::Success),
                                Err(e) => self.notify(e.to_string(), ToastKind::Error),
                            }
                        }
                        CommandBarEvent::Enqueue(task) => {
                            let _g = self.core.runtime.enter();
                            match self.core.orchestrator.enqueue_task(
                                task,
                                self.selected_endpoint_opt(),
                                self.command_bar.continue_context,
                            ) {
                                Ok(_) => self.notify("Task added to queue.", ToastKind::Success),
                                Err(e) => self.notify(e.to_string(), ToastKind::Error),
                            }
                        }
                        CommandBarEvent::RemoveQueued(qid) => {
                            let _ = self.core.orchestrator.remove_queued_task(&qid);
                        }
                        CommandBarEvent::ClearQueue => self.core.orchestrator.clear_task_queue(),
                        CommandBarEvent::Pause => {
                            if let Err(e) = self.core.orchestrator.pause() {
                                self.notify(e.to_string(), ToastKind::Error);
                            }
                        }
                        CommandBarEvent::Resume => {
                            if let Err(e) = self.core.orchestrator.resume() {
                                self.notify(e.to_string(), ToastKind::Error);
                            }
                        }
                        CommandBarEvent::StepOnce => {
                            if let Err(e) = self.core.orchestrator.step_once() {
                                self.notify(e.to_string(), ToastKind::Error);
                            }
                        }
                        CommandBarEvent::Stop => self.core.orchestrator.cancel_current_task(),
                        CommandBarEvent::ToggleDryRun(v) => {
                            self.settings.agent.dry_run_mode = v;
                            self.save_settings();
                        }
                        CommandBarEvent::ToggleStepByStep(v) => {
                            self.settings.agent.step_by_step_mode = v;
                            self.save_settings();
                        }
                        CommandBarEvent::SurpriseMe => {
                            self.command_bar.surprise_counter += 1;
                            self.command_bar.instruction = pick_next_surprise_prompt(
                                &self.command_bar.instruction,
                                self.command_bar.surprise_counter,
                            )
                            .to_string();
                        }
                    }
                }

                if !self.mini_mode {
                    ui.add_space(8.0);
                    let mut act_events = Vec::new();
                    let mut vis_events = Vec::new();
                    ui.columns(2, |cols| {
                        act_events = render_activity_panel(
                            &mut cols[0],
                            p,
                            &mut self.activity_panel,
                            &snapshot,
                            &events_copy,
                            &stream_copy,
                            &self.sessions,
                            self.settings.privacy.privacy_blur_mode,
                        );
                        vis_events = render_desktop_visualizer(
                            &mut cols[1],
                            ctx,
                            p,
                            &mut self.visualizer,
                            latest_obs.as_ref(),
                            &obs_history,
                            overlay_copy.as_ref(),
                            &self.monitors,
                            &self.settings,
                        );
                    });

                    for vev in vis_events {
                        match vev {
                            VisualizerEvent::CaptureNow { include_ocr } => {
                                self.visualizer.capturing = true;
                                let cap_cfg = self.settings.capture.clone();
                                let obs_cfg = self.settings.observation.clone();
                                let sink = self.core.sink.clone();
                                let live = self.core.live.clone();
                                self.core.runtime.spawn(async move {
                                    match observe_desktop(cap_cfg, obs_cfg, None, None, include_ocr).await {
                                        Ok(obs) => {
                                            sink.emit_observation(&obs);
                                        }
                                        Err(err) => {
                                            if let Ok(mut g) = live.lock() {
                                                g.pending_toast = Some(ToastNotice::new(
                                                    format!("Capture failed: {}", err),
                                                    ToastKind::Error,
                                                ));
                                            }
                                            sink.wake_ui();
                                        }
                                    }
                                });
                                self.visualizer.capturing = false;
                            }
                            VisualizerEvent::SelectMonitor(mon_id, all) => {
                                self.settings.capture.capture_all_monitors = all;
                                self.settings.capture.target_monitor_id = mon_id;
                                self.save_settings();
                            }
                            VisualizerEvent::InsertPromptSnippet(snippet) => {
                                if self.command_bar.instruction.trim().is_empty() {
                                    self.command_bar.instruction = snippet;
                                } else {
                                    self.command_bar.instruction.push(' ');
                                    self.command_bar.instruction.push_str(&snippet);
                                }
                            }
                            VisualizerEvent::CopyOcrText(txt) => match write_clipboard_text(&txt) {
                                Ok(()) => self.notify("Copied OCR text to clipboard.", ToastKind::Success),
                                Err(e) => self.notify(e.to_string(), ToastKind::Error),
                            },
                            VisualizerEvent::ToggleHighlightUi(v) => {
                                self.settings.appearance.highlight_ui_elements = v;
                                self.save_settings();
                            }
                        }
                    }
                    for aev in act_events {
                        match aev {
                            ActivityPanelEvent::ResolveApproval { id, decision } => {
                                if let Err(e) = self.core.orchestrator.submit_approval(&id, decision) {
                                    self.notify(e.to_string(), ToastKind::Error);
                                }
                            }
                            ActivityPanelEvent::ReplyQuestion { text, is_sensitive } => {
                                if let Err(e) = self.core.orchestrator.submit_user_reply(text, is_sensitive) {
                                    self.notify(e.to_string(), ToastKind::Error);
                                }
                            }
                            ActivityPanelEvent::ReplyWithVault(entry_id) => {
                                match self.core.vault.resolve_secret(&entry_id) {
                                    Ok(secret) => {
                                        if let Err(e) = self.core.orchestrator.submit_user_reply(secret, true) {
                                            self.notify(e.to_string(), ToastKind::Error);
                                        }
                                    }
                                    Err(e) => self.notify(e.to_string(), ToastKind::Error),
                                }
                            }
                            ActivityPanelEvent::RetryTask(instr) => {
                                self.handle_submit_instruction(instr);
                            }
                            ActivityPanelEvent::CopyVisibleTimeline(txt) => {
                                match write_clipboard_text(&txt) {
                                    Ok(()) => self.notify("Copied visible timeline to clipboard.", ToastKind::Success),
                                    Err(e) => self.notify(e.to_string(), ToastKind::Error),
                                }
                            }
                            ActivityPanelEvent::SelectHistorySession(sid) => {
                                self.activity_panel.history_events =
                                    self.core.db.list_session_events(&sid).unwrap_or_default();
                                self.activity_panel.history_checkpoints =
                                    self.core.db.list_task_checkpoints(&sid).unwrap_or_default();
                                self.activity_panel.selected_history_id = Some(sid);
                            }
                            ActivityPanelEvent::RerunSession(instr) => {
                                self.command_bar.instruction = instr;
                            }
                            ActivityPanelEvent::DeleteSession(sid) => {
                                if self.core.db.delete_session(&sid).is_ok() {
                                    if self.activity_panel.selected_history_id.as_deref()
                                        == Some(sid.as_str())
                                    {
                                        self.activity_panel.selected_history_id = None;
                                    }
                                    self.reload_sessions();
                                    self.notify("Deleted task session.", ToastKind::Info);
                                }
                            }
                            ActivityPanelEvent::ExportSessionMarkdown(sid) => {
                                if let Some(sess) = self.sessions.iter().find(|s| s.id == sid) {
                                    let evs = self.core.db.list_session_events(&sid).unwrap_or_default();
                                    let md = format_session_markdown_report(sess, &evs);
                                    match write_clipboard_text(&md) {
                                        Ok(()) => self.notify(
                                            "Copied Markdown session report to clipboard.",
                                            ToastKind::Success,
                                        ),
                                        Err(e) => self.notify(e.to_string(), ToastKind::Error),
                                    }
                                }
                            }
                        }
                    }
                }
            });

        // Settings Window (all 9 sections pure-Rust egui)
        if self.settings_open {
            let mut open = self.settings_open;
            let mut reload_eps = false;
            let mut settings_dirty = false;
            egui::Window::new("Open Skydive Settings")
                .open(&mut open)
                .default_size([920.0, 580.0])
                .resizable(true)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(160.0);
                            for (sec, lbl) in [
                                (SettingsSection::Endpoints, "AI Endpoints"),
                                (SettingsSection::LocalModel, "Local Model (llama.cpp)"),
                                (SettingsSection::Memory, "Agent Memory"),
                                (SettingsSection::Vault, "Credential Vault"),
                                (SettingsSection::Permissions, "Permissions & Safety"),
                                (SettingsSection::General, "General & Agent"),
                                (SettingsSection::Capture, "Capture & OCR"),
                                (SettingsSection::PrivacyBackups, "Privacy & Backups"),
                                (SettingsSection::Diagnostics, "Logs & Diagnostics"),
                            ] {
                                ui.selectable_value(&mut self.settings_section, sec, lbl);
                            }
                        });
                        ui.separator();
                        ui.vertical(|ui| match self.settings_section {
                            SettingsSection::Endpoints => {
                                if render_endpoints_view(
                                    ui,
                                    p,
                                    &mut self.endpoints_view,
                                    &self.endpoints,
                                    &self.core,
                                ) {
                                    reload_eps = true;
                                }
                            }
                            SettingsSection::LocalModel => {
                                render_local_model_view(
                                    ui,
                                    p,
                                    &mut self.local_model_view,
                                    &self.core,
                                );
                            }
                            sec => {
                                if render_settings_section(
                                    ui,
                                    p,
                                    sec,
                                    &mut self.settings_view,
                                    &mut self.settings,
                                    &self.endpoints,
                                    &self.core,
                                ) {
                                    settings_dirty = true;
                                }
                            }
                        });
                    });
                });
            self.settings_open = open;
            if reload_eps {
                self.reload_endpoints();
            }
            if settings_dirty {
                self.save_settings();
            }
        }

        // Saved Workflows & Template Variables Modal
        let wf_actions = render_workflows_modal(
            ctx,
            p,
            &mut self.workflows_modal,
            &self.workflows,
            &self.core,
        );
        for act in wf_actions {
            self.apply_modal_action(act);
        }

        // Command Palette (Ctrl+P)
        if let Some(act) = render_command_palette(
            ctx,
            p,
            &mut self.palette,
            &self.workflows,
            &self.endpoints,
        ) {
            self.apply_modal_action(act);
        }
    }
}

/// Launches the 100% pure-Rust `eframe`/`egui` native desktop application (zero WebView/Node).
pub fn run_native_gui() -> AppResult<()> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let core = AppCore::initialize(None)?;
    let viewport = egui::ViewportBuilder::default()
        .with_title("Open Skydive")
        .with_inner_size([1240.0, 800.0])
        .with_min_inner_size([720.0, 480.0]);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Open Skydive",
        options,
        Box::new(move |cc| Ok(Box::new(SkydiveNativeApp::new(cc, core)))),
    )
    .map_err(|e| crate::error::AppError::Internal(format!("Native GUI runtime error: {}", e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentEventSink, AgentStatus, StreamDeltaPayload};
    use crate::gui::state::{LiveGuiState, NativeEventSink};
    use crate::models::TaskEventRecord;
    use chrono::Utc;
    use std::sync::{Arc, Mutex};

    #[test]
    fn fluent_palette_distinguishes_dark_and_light_themes() {
        let dark = FluentPalette::for_theme("dark");
        let light = FluentPalette::for_theme("light");
        assert!(dark.is_dark);
        assert!(!light.is_dark);
        assert_ne!(dark.bg_window, light.bg_window);
        assert_ne!(dark.text_primary, light.text_primary);
    }

    #[test]
    fn native_event_sink_updates_state_events_and_stream_deltas() {
        let live = Arc::new(Mutex::new(LiveGuiState::default()));
        let sink = NativeEventSink::new(live.clone());

        let mut snap = crate::agent::AgentStateSnapshot::default();
        snap.status = AgentStatus::Thinking;
        snap.step_number = 2;
        sink.emit_state(&snap);

        sink.emit_stream(&StreamDeltaPayload {
            session_id: "s1".into(),
            step_number: 2,
            delta: "Planning ".into(),
            reset: true,
        });
        sink.emit_stream(&StreamDeltaPayload {
            session_id: "s1".into(),
            step_number: 2,
            delta: "step 2".into(),
            reset: false,
        });
        sink.emit_event(&TaskEventRecord {
            id: "ev-1".into(),
            session_id: "s1".into(),
            kind: "action".into(),
            title: "Click OK".into(),
            detail: "Clicked".into(),
            risk_level: Some("low".into()),
            timestamp: Utc::now(),
        });

        let g = live.lock().unwrap();
        assert_eq!(g.agent_state.status, AgentStatus::Thinking);
        assert_eq!(g.agent_state.step_number, 2);
        assert_eq!(g.stream_buffer, "Planning step 2");
        assert_eq!(g.events.len(), 1);
        assert_eq!(g.events[0].title, "Click OK");
    }

    #[test]
    fn app_core_initializes_cleanly_in_isolated_temp_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let core = AppCore::initialize(Some(tmp.path().to_path_buf())).unwrap();
        assert!(tmp.path().join("openskydive.db").is_file());
        assert_eq!(core.endpoints.list_endpoints().unwrap().len(), 0);
        assert!(!core.db.load_settings().unwrap().local_llm.enabled);
    }
}
