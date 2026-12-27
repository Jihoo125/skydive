use crate::ai::discover_local_models;
use crate::gui::state::{AppCore, ToastKind};
use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::interaction::input_win32::{read_clipboard_text, write_clipboard_text};
use crate::local_llm::LOCAL_MANAGED_PROVIDER_NAME;
use crate::models::{
    ApiProtocol, DiscoveredLocalModel, EndpointConfig, EndpointTestResult, EndpointUpsertRequest,
};
use eframe::egui;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
pub struct PricingPreset {
    pub label: &'static str,
    pub input_per_1m: f64,
    pub output_per_1m: f64,
}

pub const PRICING_PRESETS: &[PricingPreset] = &[
    PricingPreset { label: "Local / Free", input_per_1m: 0.0, output_per_1m: 0.0 },
    PricingPreset { label: "GPT-4o", input_per_1m: 2.50, output_per_1m: 10.00 },
    PricingPreset { label: "GPT-4o-mini", input_per_1m: 0.15, output_per_1m: 0.60 },
    PricingPreset { label: "Claude Sonnet", input_per_1m: 3.00, output_per_1m: 15.00 },
    PricingPreset { label: "Gemini Flash", input_per_1m: 0.10, output_per_1m: 0.40 },
];

#[derive(Default)]
pub struct AsyncEndpointResults {
    pub discovered: Vec<DiscoveredLocalModel>,
    pub scanning: bool,
    pub remote_models: Vec<String>,
    pub fetching_models: bool,
    pub testing: bool,
    pub test_result: Option<EndpointTestResult>,
}

pub struct EndpointsViewState {
    pub selected_id: Option<String>,
    pub draft: EndpointConfig,
    pub api_key_input: String,
    pub clear_stored_key: bool,
    pub use_temperature: bool,
    pub temperature_val: f32,
    pub input_cost_str: String,
    pub output_cost_str: String,
    pub custom_headers: Vec<(String, String)>,
    pub custom_params_json: String,
    pub async_res: Arc<Mutex<AsyncEndpointResults>>,
}

impl Default for EndpointsViewState {
    fn default() -> Self {
        Self {
            selected_id: None,
            draft: EndpointConfig::default(),
            api_key_input: String::new(),
            clear_stored_key: false,
            use_temperature: true,
            temperature_val: 0.2,
            input_cost_str: String::new(),
            output_cost_str: String::new(),
            custom_headers: Vec::new(),
            custom_params_json: "{}".into(),
            async_res: Arc::new(Mutex::new(AsyncEndpointResults::default())),
        }
    }
}

impl EndpointsViewState {
    pub fn load_endpoint(&mut self, ep: &EndpointConfig) {
        self.selected_id = Some(ep.id.clone());
        self.draft = ep.clone();
        self.api_key_input.clear();
        self.clear_stored_key = false;
        self.use_temperature = ep.temperature.is_some();
        self.temperature_val = ep.temperature.unwrap_or(0.2);
        self.input_cost_str = ep
            .input_cost_per_1m_usd
            .map(|v| format!("{}", v))
            .unwrap_or_default();
        self.output_cost_str = ep
            .output_cost_per_1m_usd
            .map(|v| format!("{}", v))
            .unwrap_or_default();
        self.custom_headers = ep
            .custom_headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.custom_params_json =
            serde_json::to_string_pretty(&ep.custom_params).unwrap_or_else(|_| "{}".into());
        if let Ok(mut ar) = self.async_res.lock() {
            ar.remote_models.clear();
            ar.test_result = None;
        }
    }

    pub fn load_template(&mut self, name: &str) {
        let mut ep = EndpointConfig::default();
        ep.id.clear();
        match name {
            "openai_responses" => {
                ep.provider_name = "openai".into();
                ep.display_name = "OpenAI Responses".into();
                ep.base_url = "https://api.openai.com/v1".into();
                ep.api_path = "/responses".into();
                ep.protocol = ApiProtocol::Responses;
            }
            "anthropic" => {
                ep.provider_name = "anthropic".into();
                ep.display_name = "Anthropic Claude".into();
                ep.base_url = "https://api.anthropic.com/v1".into();
                ep.api_path = "/messages".into();
                ep.protocol = ApiProtocol::AnthropicMessages;
                ep.auth_header_name = "x-api-key".into();
                ep.auth_prefix = String::new();
            }
            "gemini" => {
                ep.provider_name = "google-gemini".into();
                ep.display_name = "Google Gemini".into();
                ep.base_url = "https://generativelanguage.googleapis.com/v1beta".into();
                ep.api_path = "/models/{model}:generateContent".into();
                ep.protocol = ApiProtocol::GeminiGenerateContent;
                ep.auth_header_name = "x-goog-api-key".into();
                ep.auth_prefix = String::new();
            }
            "ollama" => {
                ep.provider_name = "local-ollama".into();
                ep.display_name = "Local Ollama".into();
                ep.base_url = "http://localhost:11434/v1".into();
                ep.api_path = "/chat/completions".into();
                ep.protocol = ApiProtocol::ChatCompletions;
                ep.input_cost_per_1m_usd = Some(0.0);
                ep.output_cost_per_1m_usd = Some(0.0);
            }
            "lmstudio" => {
                ep.provider_name = "local-server".into();
                ep.display_name = "Local LM Studio / vLLM".into();
                ep.base_url = "http://localhost:1234/v1".into();
                ep.api_path = "/chat/completions".into();
                ep.protocol = ApiProtocol::ChatCompletions;
                ep.input_cost_per_1m_usd = Some(0.0);
                ep.output_cost_per_1m_usd = Some(0.0);
            }
            _ => {
                ep.provider_name = "openai-compatible".into();
                ep.display_name = "Custom OpenAI-Compatible".into();
                ep.base_url = "https://api.example.com/v1".into();
                ep.api_path = "/chat/completions".into();
                ep.protocol = ApiProtocol::ChatCompletions;
            }
        }
        self.load_endpoint(&ep);
        self.selected_id = None;
    }

    pub fn apply_pricing_preset(&mut self, preset: PricingPreset) {
        self.input_cost_str = format!("{:.2}", preset.input_per_1m);
        self.output_cost_str = format!("{:.2}", preset.output_per_1m);
    }
}

pub fn parse_optional_non_negative_f64(raw: &str) -> Result<Option<f64>, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let v: f64 = t
        .parse()
        .map_err(|_| format!("Invalid number '{}'", t))?;
    if !v.is_finite() || v < 0.0 {
        return Err("Price must be a non-negative number".into());
    }
    Ok(Some(v))
}

pub fn render_endpoints_view(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut EndpointsViewState,
    endpoints: &[EndpointConfig],
    core: &AppCore,
) -> bool {
    let mut changed_endpoints = false;

    // Auto-select first endpoint if none selected and draft is blank
    if state.selected_id.is_none() && state.draft.base_url.is_empty() {
        if let Some(first) = endpoints.first() {
            state.load_endpoint(first);
        }
    }

    // Header actions
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("AI Endpoints & Custom Providers").strong().size(14.5));
        let scanning = state.async_res.lock().map(|a| a.scanning).unwrap_or(false);
        if ui
            .add_enabled(!scanning, egui::Button::new("Scan Local Servers"))
            .clicked()
        {
            let ar = state.async_res.clone();
            let sink = core.sink.clone();
            if let Ok(mut g) = ar.lock() {
                g.scanning = true;
            }
            core.runtime.spawn(async move {
                let found = discover_local_models().await;
                if let Ok(mut g) = ar.lock() {
                    g.discovered = found;
                    g.scanning = false;
                }
                sink.wake_ui();
            });
        }
        if ui.button("Export JSON (Clipboard)").clicked() {
            match core.endpoints.export_endpoints() {
                Ok(bundle) => {
                    if let Ok(json) = serde_json::to_string_pretty(&bundle) {
                        match write_clipboard_text(&json) {
                            Ok(()) => core.notify(
                                "Copied redacted endpoints JSON to clipboard (zero API keys).",
                                ToastKind::Success,
                            ),
                            Err(e) => core.notify(e.to_string(), ToastKind::Error),
                        }
                    }
                }
                Err(e) => core.notify(e.to_string(), ToastKind::Error),
            }
        }
        if ui.button("Import JSON (Clipboard)").clicked() {
            match read_clipboard_text().and_then(|txt| core.endpoints.import_endpoints(&txt)) {
                Ok(imported) => {
                    changed_endpoints = true;
                    core.notify(
                        format!("Imported {} endpoint(s) from clipboard JSON.", imported.len()),
                        ToastKind::Success,
                    );
                }
                Err(e) => core.notify(format!("Import failed: {}", e), ToastKind::Error),
            }
        }
    });

    // Discovered local models chips
    let discovered_copy = state
        .async_res
        .lock()
        .map(|a| a.discovered.clone())
        .unwrap_or_default();
    if !discovered_copy.is_empty() {
        card_frame(p).show(ui, |ui| {
            ui.label(
                egui::RichText::new(format!("Discovered {} local model(s) — click to import:", discovered_copy.len()))
                    .strong()
                    .size(12.0),
            );
            ui.horizontal_wrapped(|ui| {
                for m in &discovered_copy {
                    if ui
                        .small_button(format!(
                            "+ {}: {} {}",
                            m.server_name,
                            m.model_id,
                            if m.likely_vision { "(Vision)" } else { "" }
                        ))
                        .clicked()
                    {
                        let mut cfg = EndpointConfig::default();
                        cfg.provider_name = "local-discovered".into();
                        cfg.display_name = format!("{} — {}", m.server_name, m.model_id);
                        cfg.base_url = m.base_url.clone();
                        cfg.api_path = m.api_path.clone();
                        cfg.model_id = m.model_id.clone();
                        cfg.protocol = m.protocol;
                        cfg.capabilities.supports_vision = m.likely_vision;
                        cfg.input_cost_per_1m_usd = Some(0.0);
                        cfg.output_cost_per_1m_usd = Some(0.0);
                        match core.endpoints.upsert_endpoint(EndpointUpsertRequest {
                            config: cfg,
                            api_key: None,
                        }) {
                            Ok(saved) => {
                                state.load_endpoint(&saved);
                                changed_endpoints = true;
                                core.notify(
                                    format!("Imported local endpoint '{}'.", saved.display_name),
                                    ToastKind::Success,
                                );
                            }
                            Err(e) => core.notify(e.to_string(), ToastKind::Error),
                        }
                    }
                }
            });
        });
    }

    // Templates strip
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("New from template:").size(11.5).color(p.text_muted));
        for (id, label) in [
            ("custom", "OpenAI-Compatible"),
            ("openai_responses", "OpenAI Responses"),
            ("anthropic", "Anthropic"),
            ("gemini", "Gemini"),
            ("ollama", "Ollama"),
            ("lmstudio", "LM Studio / vLLM"),
        ] {
            if ui.small_button(label).clicked() {
                state.load_template(id);
            }
        }
    });

    ui.separator();

    // Two-column layout: Saved endpoints list + Editor form
    ui.columns(2, |cols| {
        // Left: Saved endpoints list
        egui::ScrollArea::vertical()
            .id_salt("ep_list_scroll")
            .max_height(460.0)
            .show(&mut cols[0], |ui| {
                if endpoints.is_empty() {
                    ui.label(
                        egui::RichText::new("No endpoints saved yet. Pick a template above and click Save Endpoint.")
                            .color(p.text_muted)
                            .size(12.0),
                    );
                }
                for ep in endpoints {
                    let is_sel = state.selected_id.as_deref() == Some(ep.id.as_str());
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
                                if ui.selectable_label(is_sel, &ep.display_name).clicked() {
                                    state.load_endpoint(ep);
                                }
                                if ep.is_default {
                                    badge_ui(ui, "Default", p.accent);
                                }
                                if ep.provider_name == LOCAL_MANAGED_PROVIDER_NAME {
                                    badge_ui(ui, "Local Managed", p.success);
                                }
                                if ep.capabilities.supports_vision {
                                    badge_ui(ui, "Vision", p.purple);
                                }
                                if ep.capabilities.supports_vision && ep.capabilities.supports_video_stream {
                                    badge_ui(ui, "Video Stream", p.accent);
                                }
                            });
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} • {:?} • key={}",
                                    ep.model_id,
                                    ep.protocol,
                                    if ep.has_api_key { "stored" } else { "none" }
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            );
                        });
                    ui.add_space(4.0);
                }
            });

        // Right: Editor form
        egui::ScrollArea::vertical()
            .id_salt("ep_editor_scroll")
            .max_height(460.0)
            .show(&mut cols[1], |ui| {
                ui.label(egui::RichText::new("Display Name").size(11.5));
                ui.text_edit_singleline(&mut state.draft.display_name);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Protocol:").size(11.5));
                    egui::ComboBox::from_id_salt("ep_protocol_combo")
                        .selected_text(format!("{:?}", state.draft.protocol))
                        .show_ui(ui, |ui| {
                            for (proto, lbl) in [
                                (ApiProtocol::ChatCompletions, "OpenAI Chat Completions"),
                                (ApiProtocol::Responses, "OpenAI Responses"),
                                (ApiProtocol::AnthropicMessages, "Anthropic Messages"),
                                (ApiProtocol::GeminiGenerateContent, "Google Gemini"),
                            ] {
                                ui.selectable_value(&mut state.draft.protocol, proto, lbl);
                            }
                        });
                });

                ui.label(egui::RichText::new("Base URL").size(11.5));
                ui.text_edit_singleline(&mut state.draft.base_url);

                ui.label(egui::RichText::new("API Path").size(11.5));
                ui.text_edit_singleline(&mut state.draft.api_path);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Model ID").size(11.5));
                    let fetching = state
                        .async_res
                        .lock()
                        .map(|a| a.fetching_models)
                        .unwrap_or(false);
                    if !state.draft.id.is_empty()
                        && ui
                            .add_enabled(!fetching, egui::Button::new("Fetch /models"))
                            .clicked()
                    {
                        let ep_id = state.draft.id.clone();
                        let mgr = core.endpoints.clone();
                        let ar = state.async_res.clone();
                        let live = core.live.clone();
                        let sink = core.sink.clone();
                        if let Ok(mut g) = ar.lock() {
                            g.fetching_models = true;
                        }
                        core.runtime.spawn(async move {
                            let res = mgr
                                .fetch_remote_models(&ep_id, &CancellationToken::new())
                                .await;
                            if let Ok(mut g) = ar.lock() {
                                g.fetching_models = false;
                                match res {
                                    Ok(list) => g.remote_models = list,
                                    Err(e) => {
                                        if let Ok(mut lg) = live.lock() {
                                            lg.pending_toast = Some(
                                                crate::gui::state::ToastNotice::new(
                                                    e.to_string(),
                                                    ToastKind::Error,
                                                ),
                                            );
                                        }
                                    }
                                }
                            }
                            sink.wake_ui();
                        });
                    }
                });
                ui.text_edit_singleline(&mut state.draft.model_id);

                let remote_models = state
                    .async_res
                    .lock()
                    .map(|a| a.remote_models.clone())
                    .unwrap_or_default();
                if !remote_models.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for mid in remote_models.iter().take(12) {
                            if ui.small_button(mid).clicked() {
                                state.draft.model_id = mid.clone();
                            }
                        }
                    });
                }

                ui.label(
                    egui::RichText::new(if state.draft.has_api_key {
                        "API Key (Stored in OS Credential Store — enter new value to rotate)"
                    } else {
                        "API Key (Stored securely in OS Credential Store — optional for local models)"
                    })
                    .size(11.5),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.api_key_input)
                        .password(true)
                        .hint_text("sk-… (never logged or exported)"),
                );
                if state.draft.has_api_key {
                    ui.checkbox(&mut state.clear_stored_key, "Clear stored API key on save");
                }

                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut state.draft.capabilities.supports_vision, "Vision");
                    ui.checkbox(&mut state.draft.capabilities.supports_video_stream, "Video Stream");
                    ui.checkbox(&mut state.draft.capabilities.supports_streaming, "Streaming");
                    ui.checkbox(&mut state.draft.capabilities.supports_structured_json, "JSON");
                    ui.checkbox(&mut state.draft.capabilities.supports_tool_calling, "Tools");
                });
                if state.draft.capabilities.supports_vision && state.draft.capabilities.supports_video_stream {
                    let mut max_vf = state.draft.capabilities.max_video_frames_per_turn.unwrap_or(4);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Max video frames/turn:").size(11.5));
                        if ui.add(egui::DragValue::new(&mut max_vf).range(1..=8)).changed() {
                            state.draft.capabilities.max_video_frames_per_turn = Some(max_vf);
                        }
                    });
                }

                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.use_temperature, "Temperature:");
                    if state.use_temperature {
                        ui.add(egui::Slider::new(&mut state.temperature_val, 0.0..=2.0).step_by(0.05));
                    }
                });

                // Pricing presets + USD rates
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Pricing ($/1M):").size(11.5));
                    for preset in PRICING_PRESETS {
                        if ui.small_button(preset.label).clicked() {
                            state.apply_pricing_preset(*preset);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("In $:");
                    ui.add(egui::TextEdit::singleline(&mut state.input_cost_str).desired_width(60.0));
                    ui.label("Out $:");
                    ui.add(egui::TextEdit::singleline(&mut state.output_cost_str).desired_width(60.0));
                });

                // Custom HTTP headers
                egui::CollapsingHeader::new(format!("Custom Headers ({})", state.custom_headers.len()))
                    .default_open(false)
                    .show(ui, |ui| {
                        let mut remove_idx = None;
                        for (idx, (k, v)) in state.custom_headers.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(k).desired_width(110.0).hint_text("Header"));
                                ui.add(egui::TextEdit::singleline(v).desired_width(120.0).hint_text("Value"));
                                if ui.small_button("×").clicked() {
                                    remove_idx = Some(idx);
                                }
                            });
                        }
                        if let Some(i) = remove_idx {
                            state.custom_headers.remove(i);
                        }
                        if ui.small_button("+ Add Header").clicked() {
                            state.custom_headers.push((String::new(), String::new()));
                        }
                    });

                ui.add_space(6.0);

                // Save / Default / Duplicate / Delete / Test buttons
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Save Endpoint")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(p.accent),
                        )
                        .clicked()
                    {
                        let parsed_params: Result<serde_json::Value, _> =
                            serde_json::from_str(state.custom_params_json.trim());
                        let in_cost = parse_optional_non_negative_f64(&state.input_cost_str);
                        let out_cost = parse_optional_non_negative_f64(&state.output_cost_str);

                        match (parsed_params, in_cost, out_cost) {
                            (Ok(params), Ok(ic), Ok(oc)) => {
                                let mut cfg = state.draft.clone();
                                cfg.temperature = if state.use_temperature {
                                    Some(state.temperature_val)
                                } else {
                                    None
                                };
                                cfg.input_cost_per_1m_usd = ic;
                                cfg.output_cost_per_1m_usd = oc;
                                cfg.custom_params = params;
                                cfg.custom_headers = state
                                    .custom_headers
                                    .iter()
                                    .filter(|(k, _)| !k.trim().is_empty())
                                    .map(|(k, v)| (k.trim().to_string(), v.clone()))
                                    .collect::<HashMap<_, _>>();

                                let key_payload = if state.clear_stored_key {
                                    Some(String::new())
                                } else if !state.api_key_input.trim().is_empty() {
                                    Some(state.api_key_input.trim().to_string())
                                } else {
                                    None
                                };

                                match core.endpoints.upsert_endpoint(EndpointUpsertRequest {
                                    config: cfg,
                                    api_key: key_payload,
                                }) {
                                    Ok(saved) => {
                                        state.load_endpoint(&saved);
                                        changed_endpoints = true;
                                        core.notify(
                                            format!("Saved endpoint '{}'.", saved.display_name),
                                            ToastKind::Success,
                                        );
                                    }
                                    Err(e) => core.notify(e.to_string(), ToastKind::Error),
                                }
                            }
                            (Err(e), _, _) => {
                                core.notify(format!("Invalid custom JSON params: {}", e), ToastKind::Error)
                            }
                            (_, Err(e), _) | (_, _, Err(e)) => core.notify(e, ToastKind::Error),
                        }
                    }

                    let has_id = !state.draft.id.is_empty();
                    if has_id && ui.button("Set Default").clicked() {
                        match core.endpoints.set_default_endpoint(&state.draft.id) {
                            Ok(ep) => {
                                state.load_endpoint(&ep);
                                changed_endpoints = true;
                                core.notify(
                                    format!("'{}' is now the default endpoint.", ep.display_name),
                                    ToastKind::Success,
                                );
                            }
                            Err(e) => core.notify(e.to_string(), ToastKind::Error),
                        }
                    }
                    if has_id && ui.button("Duplicate").clicked() {
                        match core.endpoints.duplicate_endpoint(&state.draft.id) {
                            Ok(copy) => {
                                state.load_endpoint(&copy);
                                changed_endpoints = true;
                                core.notify(
                                    format!("Duplicated as '{}'.", copy.display_name),
                                    ToastKind::Success,
                                );
                            }
                            Err(e) => core.notify(e.to_string(), ToastKind::Error),
                        }
                    }
                    if has_id && ui.button("Delete").clicked() {
                        if let Err(e) = core.endpoints.delete_endpoint(&state.draft.id) {
                            core.notify(e.to_string(), ToastKind::Error);
                        } else {
                            state.selected_id = None;
                            state.draft = EndpointConfig::default();
                            state.draft.id.clear();
                            changed_endpoints = true;
                            core.notify("Deleted endpoint and removed OS credential.", ToastKind::Info);
                        }
                    }
                });

                let testing = state.async_res.lock().map(|a| a.testing).unwrap_or(false);
                if !state.draft.id.is_empty() {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!testing, egui::Button::new("Test Connection"))
                            .clicked()
                        {
                            let id = state.draft.id.clone();
                            let mgr = core.endpoints.clone();
                            let ar = state.async_res.clone();
                            let sink = core.sink.clone();
                            if let Ok(mut g) = ar.lock() {
                                g.testing = true;
                                g.test_result = None;
                            }
                            core.runtime.spawn(async move {
                                let res = mgr.test_connection(&id, &CancellationToken::new()).await;
                                if let Ok(mut g) = ar.lock() {
                                    g.testing = false;
                                    if let Ok(tr) = res {
                                        g.test_result = Some(tr);
                                    }
                                }
                                sink.wake_ui();
                            });
                        }
                        if ui
                            .add_enabled(!testing, egui::Button::new("Test Vision"))
                            .clicked()
                        {
                            let id = state.draft.id.clone();
                            let mgr = core.endpoints.clone();
                            let ar = state.async_res.clone();
                            let sink = core.sink.clone();
                            if let Ok(mut g) = ar.lock() {
                                g.testing = true;
                                g.test_result = None;
                            }
                            core.runtime.spawn(async move {
                                let res = mgr.test_vision(&id, &CancellationToken::new()).await;
                                if let Ok(mut g) = ar.lock() {
                                    g.testing = false;
                                    if let Ok(tr) = res {
                                        g.test_result = Some(tr);
                                    }
                                }
                                sink.wake_ui();
                            });
                        }
                    });
                }

                if let Some(tr) = state
                    .async_res
                    .lock()
                    .ok()
                    .and_then(|a| a.test_result.clone())
                {
                    let c = if tr.ok { p.success } else { p.danger };
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .stroke(egui::Stroke::new(1.0_f32, c))
                        .rounding(egui::Rounding::same(6.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} ({}ms){}",
                                    if tr.ok { "PASS" } else { "FAIL" },
                                    tr.latency_ms,
                                    tr.http_status
                                        .map(|s| format!(" • HTTP {}", s))
                                        .unwrap_or_default()
                                ))
                                .strong()
                                .color(c),
                            );
                            if let Some(prev) = &tr.response_preview {
                                ui.label(egui::RichText::new(prev).size(11.5));
                            }
                            if let Some(err) = &tr.error_message {
                                ui.label(egui::RichText::new(err).size(11.5).color(p.danger));
                            }
                        });
                }
            });
    });

    changed_endpoints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_pricing_presets_and_non_negative_numbers() {
        let mut st = EndpointsViewState::default();
        st.apply_pricing_preset(PRICING_PRESETS[1]);
        assert_eq!(parse_optional_non_negative_f64(&st.input_cost_str), Ok(Some(2.5)));
        assert_eq!(parse_optional_non_negative_f64(&st.output_cost_str), Ok(Some(10.0)));
        assert_eq!(parse_optional_non_negative_f64(""), Ok(None));
        assert!(parse_optional_non_negative_f64("-1.0").is_err());
        assert!(parse_optional_non_negative_f64("abc").is_err());
    }
}
