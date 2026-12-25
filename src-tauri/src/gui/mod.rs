pub mod state;
pub mod theme;

use crate::error::AppResult;
use crate::gui::state::{AppCore, SettingsSection, ToastKind, ToastNotice};
use crate::gui::theme::{apply_fluent_theme, badge_ui, card_frame, FluentPalette};
use crate::local_llm::LOCAL_MANAGED_PROVIDER_NAME;
use crate::models::{AppSettings, EndpointConfig, WorkflowRecord};
use eframe::egui;

pub struct SkydiveNativeApp {
    core: AppCore,
    settings: AppSettings,
    endpoints: Vec<EndpointConfig>,
    active_endpoint_id: String,
    workflows: Vec<WorkflowRecord>,
    instruction: String,
    settings_open: bool,
    settings_section: SettingsSection,
    quick_start_dismissed: bool,
    mini_mode: bool,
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

        apply_fluent_theme(
            &cc.egui_ctx,
            &settings.appearance.theme,
            settings.appearance.compact_mode,
        );

        Self {
            core,
            settings,
            endpoints,
            active_endpoint_id,
            workflows,
            instruction: String::new(),
            settings_open: false,
            settings_section: SettingsSection::Endpoints,
            quick_start_dismissed: false,
            mini_mode: false,
            toast: None,
        }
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

    fn save_settings(&mut self) {
        if let Err(e) = self.core.db.save_settings(&self.settings) {
            self.toast = Some(ToastNotice::new(
                format!("Failed to save settings: {}", e),
                ToastKind::Error,
            ));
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

                    // Endpoint switcher dropdown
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

        // Drain async notifications & refresh flags
        let (refresh_eps, incoming_toast, snapshot) = {
            let mut g = self.core.live.lock().expect("live gui mutex poisoned");
            let re = std::mem::take(&mut g.needs_refresh_endpoints);
            let t = g.pending_toast.take();
            let s = g.agent_state.clone();
            (re, t, s)
        };
        if refresh_eps {
            self.reload_endpoints();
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

                // Core Command Input Strip (expanded with full controls in v0.7.2)
                card_frame(p).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let resp = ui.add_sized(
                            egui::vec2((ui.available_width() - 180.0).max(160.0), 30.0),
                            egui::TextEdit::singleline(&mut self.instruction)
                                .hint_text("Tell Open Skydive what to do on your desktop…"),
                        );
                        let submit = (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || ui.button("Run Task").clicked();
                        if submit && !self.instruction.trim().is_empty() {
                            let instr = self.instruction.trim().to_string();
                            let ep = if self.active_endpoint_id.is_empty() {
                                None
                            } else {
                                Some(self.active_endpoint_id.clone())
                            };
                            let orch = self.core.orchestrator.clone();
                            let _guard = self.core.runtime.enter();
                            match orch.start_task(instr, ep) {
                                Ok(_) => {
                                    self.instruction.clear();
                                    self.toast = Some(ToastNotice::new("Task started.", ToastKind::Info));
                                }
                                Err(err) => {
                                    self.toast = Some(ToastNotice::new(err.to_string(), ToastKind::Error));
                                }
                            }
                        }
                        if ui.button("Stop").clicked() {
                            self.core.orchestrator.cancel_current_task();
                        }
                    });
                });

                ui.add_space(8.0);

                // Status & Workflow overview shell
                card_frame(p).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Status: {:?}", snapshot.status))
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Steps: {}/{} | Endpoints: {} | Workflows: {}",
                                snapshot.step_number,
                                snapshot.max_steps,
                                self.endpoints.len(),
                                self.workflows.len()
                            ))
                            .color(p.text_secondary),
                        );
                    });
                    if !snapshot.reasoning_summary.is_empty() {
                        ui.add_space(4.0);
                        ui.label(&snapshot.reasoning_summary);
                    }
                    if let Some(msg) = &snapshot.final_message {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(msg).color(p.success));
                    }
                    if let Some(err) = &snapshot.error_message {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(err).color(p.danger));
                    }
                });
            });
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
