use crate::cli::{
    extract_workflow_template_vars, seed_starter_workflows, substitute_workflow_vars,
};
use crate::gui::state::{AppCore, SettingsSection, ToastKind};
use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::interaction::input_win32::{read_clipboard_text, write_clipboard_text};
use crate::models::{EndpointConfig, PermissionProfile, WorkflowRecord};
use chrono::Utc;
use eframe::egui;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum ModalAction {
    RunInstruction(String),
    SwitchEndpoint(String),
    ApplySafetyProfile(PermissionProfile),
    SetCostCap(Option<f64>),
    OpenSettings(SettingsSection),
    OpenWorkflows,
    ToggleTheme,
    TogglePrivacyBlur,
    ToggleMiniMode,
    ToggleDryRun,
    ToggleStepByStep,
    ToggleVideoStream,
    CheckForUpdates,
    StartLocalServer,
    StopLocalServer,
    LocalOneClickHealthCheck,
    WorkflowsChanged,
}

#[derive(Default)]
pub struct WorkflowsModalState {
    pub open: bool,
    pub search: String,
    pub category_filter: String,
    pub editing_id: Option<String>,
    pub draft_name: String,
    pub draft_category: String,
    pub draft_description: String,
    pub draft_instruction: String,
    pub draft_pinned: bool,

    // Parameterized {{var}} prompt state
    pub pending_template_wf: Option<WorkflowRecord>,
    pub template_var_values: HashMap<String, String>,
}

impl WorkflowsModalState {
    fn ensure_defaults(&mut self) {
        if self.category_filter.is_empty() {
            self.category_filter = "All".into();
        }
        if self.draft_category.is_empty() {
            self.draft_category = "Productivity".into();
        }
    }

    fn load_into_editor(&mut self, wf: &WorkflowRecord) {
        self.editing_id = Some(wf.id.clone());
        self.draft_name = wf.name.clone();
        self.draft_category = wf.category.clone();
        self.draft_description = wf.description.clone();
        self.draft_instruction = wf.instruction.clone();
        self.draft_pinned = wf.pinned;
    }

    fn clear_editor(&mut self) {
        self.editing_id = None;
        self.draft_name.clear();
        self.draft_category = "Productivity".into();
        self.draft_description.clear();
        self.draft_instruction.clear();
        self.draft_pinned = false;
    }

    fn begin_run_workflow(&mut self, wf: &WorkflowRecord, core: &AppCore) -> Option<String> {
        let vars = extract_workflow_template_vars(&wf.instruction);
        if vars.is_empty() {
            let _ = core.db.increment_workflow_run(&wf.id);
            return Some(wf.instruction.clone());
        }
        self.template_var_values.clear();
        for spec in &vars {
            if let Some((name, def)) = spec.split_once('=') {
                self.template_var_values
                    .insert(name.trim().to_string(), def.trim().to_string());
            } else {
                self.template_var_values.insert(spec.clone(), String::new());
            }
        }
        self.pending_template_wf = Some(wf.clone());
        None
    }
}

#[derive(Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub just_opened: bool,
    pub query: String,
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub group: &'static str,
    pub title: String,
    pub subtitle: String,
    pub action: ModalAction,
}

/// Builds and filters Command Palette entries across Workflows, Endpoints, Safety Profiles, Cost Caps, and Local LLM.
pub fn filter_palette_entries(
    query: &str,
    workflows: &[WorkflowRecord],
    endpoints: &[EndpointConfig],
) -> Vec<PaletteEntry> {
    let mut all = Vec::new();

    for wf in workflows {
        all.push(PaletteEntry {
            group: "Workflow",
            title: wf.name.clone(),
            subtitle: format!("{} — {}", wf.category, wf.description),
            action: ModalAction::RunInstruction(wf.instruction.clone()),
        });
    }

    for ep in endpoints {
        all.push(PaletteEntry {
            group: "Endpoint",
            title: format!("Switch to {}", ep.display_name),
            subtitle: format!("{} ({:?})", ep.model_id, ep.protocol),
            action: ModalAction::SwitchEndpoint(ep.id.clone()),
        });
    }

    for (prof, sub) in [
        (PermissionProfile::Strict, "Confirm every desktop action"),
        (PermissionProfile::Balanced, "Confirm consequential & sensitive actions"),
        (PermissionProfile::PowerUser, "Enable app launch + workspace read/write"),
    ] {
        all.push(PaletteEntry {
            group: "Safety",
            title: format!("Safety Profile: {}", prof.label()),
            subtitle: sub.into(),
            action: ModalAction::ApplySafetyProfile(prof),
        });
    }

    for (lbl, cap) in [
        ("Cost Budget Cap: $0.25", Some(0.25)),
        ("Cost Budget Cap: $1.00", Some(1.0)),
        ("Cost Budget Cap: Unlimited", None),
    ] {
        all.push(PaletteEntry {
            group: "Budget",
            title: lbl.into(),
            subtitle: "Per-task estimated USD spend guard".into(),
            action: ModalAction::SetCostCap(cap),
        });
    }

    all.extend([
        PaletteEntry {
            group: "Local LLM",
            title: "Local Model: Open Setup (llama.cpp)".into(),
            subtitle: "Hardware detection, GGUF + vision projector installer".into(),
            action: ModalAction::OpenSettings(SettingsSection::LocalModel),
        },
        PaletteEntry {
            group: "Local LLM",
            title: "Local Model: Start Managed Server".into(),
            subtitle: "Launch localhost-only llama-server on 127.0.0.1".into(),
            action: ModalAction::StartLocalServer,
        },
        PaletteEntry {
            group: "Local LLM",
            title: "Local Model: Stop Managed Server".into(),
            subtitle: "Gracefully stop managed llama-server process".into(),
            action: ModalAction::StopLocalServer,
        },
        PaletteEntry {
            group: "Local LLM",
            title: "Local Model: 1-Click Health Check".into(),
            subtitle: "Verify binary, GGUF + mmproj files, and localhost /health".into(),
            action: ModalAction::LocalOneClickHealthCheck,
        },
        PaletteEntry {
            group: "Action",
            title: "Toggle Video Streaming Model Mode".into(),
            subtitle: "Stream chronological motion-filtered keyframes to vision models".into(),
            action: ModalAction::ToggleVideoStream,
        },
        PaletteEntry {
            group: "Action",
            title: "Check for Open Skydive Updates".into(),
            subtitle: "Query GitHub Releases & download SHA-256 verified updates".into(),
            action: ModalAction::CheckForUpdates,
        },
        PaletteEntry {
            group: "Action",
            title: "Open Workflows Library".into(),
            subtitle: "Create, edit, seed, or run saved macro templates".into(),
            action: ModalAction::OpenWorkflows,
        },
        PaletteEntry {
            group: "Action",
            title: "Toggle Dark / Light Theme".into(),
            subtitle: "Switch between Fluent Dark and Fluent Light".into(),
            action: ModalAction::ToggleTheme,
        },
        PaletteEntry {
            group: "Action",
            title: "Toggle Privacy Blur Mode".into(),
            subtitle: "Blur desktop preview and sensitive fields".into(),
            action: ModalAction::TogglePrivacyBlur,
        },
        PaletteEntry {
            group: "Action",
            title: "Toggle Mini Command Bar".into(),
            subtitle: "Collapse to always-on-top floating command pill".into(),
            action: ModalAction::ToggleMiniMode,
        },
        PaletteEntry {
            group: "Action",
            title: "Toggle Dry-Run Mode".into(),
            subtitle: "Plan actions without sending OS input".into(),
            action: ModalAction::ToggleDryRun,
        },
        PaletteEntry {
            group: "Action",
            title: "Toggle Step-by-Step Mode".into(),
            subtitle: "Pause after every agent turn for inspection".into(),
            action: ModalAction::ToggleStepByStep,
        },
        PaletteEntry {
            group: "Settings",
            title: "Settings: AI Endpoints".into(),
            subtitle: "Manage OpenAI, Anthropic, Gemini & custom endpoints".into(),
            action: ModalAction::OpenSettings(SettingsSection::Endpoints),
        },
        PaletteEntry {
            group: "Settings",
            title: "Settings: Permissions & Safety".into(),
            subtitle: "Observation/Execution toggles & Allowed Folder Roots".into(),
            action: ModalAction::OpenSettings(SettingsSection::Permissions),
        },
        PaletteEntry {
            group: "Settings",
            title: "Settings: Agent Memory".into(),
            subtitle: "Manage persistent local SQLite facts".into(),
            action: ModalAction::OpenSettings(SettingsSection::Memory),
        },
        PaletteEntry {
            group: "Settings",
            title: "Settings: Credential Vault".into(),
            subtitle: "Manage OS-encrypted desktop credentials".into(),
            action: ModalAction::OpenSettings(SettingsSection::Vault),
        },
        PaletteEntry {
            group: "Settings",
            title: "Settings: Privacy & Workspace Backups".into(),
            subtitle: "Diff, restore, or prune automatic pre-mutation file backups".into(),
            action: ModalAction::OpenSettings(SettingsSection::PrivacyBackups),
        },
        PaletteEntry {
            group: "Settings",
            title: "Settings: Logs & Diagnostics".into(),
            subtitle: "CLI PATH toggle, desktop readiness & redacted logs".into(),
            action: ModalAction::OpenSettings(SettingsSection::Diagnostics),
        },
    ]);

    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return all;
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    all.into_iter()
        .filter(|e| {
            let hay = format!(
                "{} {} {}",
                e.group.to_ascii_lowercase(),
                e.title.to_ascii_lowercase(),
                e.subtitle.to_ascii_lowercase()
            );
            tokens.iter().all(|tok| hay.contains(tok))
        })
        .collect()
}

pub fn render_workflows_modal(
    ctx: &egui::Context,
    p: FluentPalette,
    state: &mut WorkflowsModalState,
    workflows: &[WorkflowRecord],
    core: &AppCore,
) -> Vec<ModalAction> {
    let mut actions = Vec::new();
    if !state.open {
        return actions;
    }
    state.ensure_defaults();

    let mut open = state.open;
    egui::Window::new("Saved Workflows & Macro Templates")
        .open(&mut open)
        .default_size([860.0, 520.0])
        .resizable(true)
        .show(ctx, |ui| {
            // Toolbar
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.search)
                        .desired_width(220.0)
                        .hint_text("Search workflows..."),
                );
                for cat in ["All", "Productivity", "Research", "Coding", "Files", "System"] {
                    ui.selectable_value(&mut state.category_filter, cat.into(), cat);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Import JSON").clicked() {
                        match read_clipboard_text()
                            .and_then(|raw| serde_json::from_str::<Vec<WorkflowRecord>>(&raw).map_err(|e| crate::error::AppError::InvalidInput(e.to_string())))
                        {
                            Ok(list) => {
                                let mut n = 0usize;
                                for mut wf in list {
                                    if wf.id.trim().is_empty() {
                                        wf.id = uuid::Uuid::new_v4().to_string();
                                    }
                                    if core.db.upsert_workflow(&wf).is_ok() {
                                        n += 1;
                                    }
                                }
                                actions.push(ModalAction::WorkflowsChanged);
                                core.notify(format!("Imported {} workflow(s).", n), ToastKind::Success);
                            }
                            Err(e) => core.notify(format!("Workflow import failed: {}", e), ToastKind::Error),
                        }
                    }
                    if ui.small_button("Export JSON").clicked() {
                        match serde_json::to_string_pretty(workflows)
                            .map_err(|e| crate::error::AppError::Internal(e.to_string()))
                            .and_then(|json| write_clipboard_text(&json))
                        {
                            Ok(()) => core.notify(
                                format!("Copied {} workflow(s) as JSON.", workflows.len()),
                                ToastKind::Success,
                            ),
                            Err(e) => core.notify(e.to_string(), ToastKind::Error),
                        }
                    }
                    if ui.small_button("Seed Starters").clicked() {
                        match seed_starter_workflows(&core.db) {
                            Ok(added) => {
                                actions.push(ModalAction::WorkflowsChanged);
                                core.notify(
                                    format!("Seeded {} starter workflow(s).", added),
                                    ToastKind::Success,
                                );
                            }
                            Err(e) => core.notify(e.to_string(), ToastKind::Error),
                        }
                    }
                });
            });

            ui.separator();

            // Template variable fill banner if triggered
            if let Some(tpl_wf) = state.pending_template_wf.clone() {
                card_frame(p).show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("Fill Template Variables: {}", tpl_wf.name))
                            .strong()
                            .color(p.accent),
                    );
                    let vars = extract_workflow_template_vars(&tpl_wf.instruction);
                    egui::Grid::new("wf_tpl_grid")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            for spec in &vars {
                                let key = spec
                                    .split_once('=')
                                    .map(|(k, _)| k.trim().to_string())
                                    .unwrap_or_else(|| spec.clone());
                                ui.label(format!("{}:", key));
                                let entry = state.template_var_values.entry(key).or_default();
                                ui.add(egui::TextEdit::singleline(entry).desired_width(280.0));
                                ui.end_row();
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui.button("Launch Workflow").clicked() {
                            let (final_instr, missing) = substitute_workflow_vars(
                                &tpl_wf.instruction,
                                &state.template_var_values,
                            );
                            if missing.is_empty() {
                                let _ = core.db.increment_workflow_run(&tpl_wf.id);
                                state.pending_template_wf = None;
                                state.open = false;
                                actions.push(ModalAction::WorkflowsChanged);
                                actions.push(ModalAction::RunInstruction(final_instr));
                            } else {
                                core.notify(
                                    format!("Missing template variable(s): {}", missing.join(", ")),
                                    ToastKind::Error,
                                );
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            state.pending_template_wf = None;
                        }
                    });
                });
                ui.add_space(6.0);
            }

            ui.columns(2, |cols| {
                // Left: workflow cards
                egui::ScrollArea::vertical()
                    .id_salt("wf_list_scroll")
                    .show(&mut cols[0], |ui| {
                        let q = state.search.trim().to_ascii_lowercase();
                        for wf in workflows {
                            if state.category_filter != "All"
                                && !wf.category.eq_ignore_ascii_case(&state.category_filter)
                            {
                                continue;
                            }
                            if !q.is_empty()
                                && !wf.name.to_ascii_lowercase().contains(&q)
                                && !wf.instruction.to_ascii_lowercase().contains(&q)
                                && !wf.description.to_ascii_lowercase().contains(&q)
                            {
                                continue;
                            }

                            card_frame(p).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new(&wf.name).strong().size(13.0));
                                    badge_ui(ui, &wf.category, p.accent);
                                    if wf.pinned {
                                        badge_ui(ui, "Pinned", p.warning);
                                    }
                                    if wf.run_count > 0 {
                                        badge_ui(
                                            ui,
                                            &format!("{}x", wf.run_count),
                                            p.text_secondary,
                                        );
                                    }
                                });
                                if !wf.description.is_empty() {
                                    ui.label(
                                        egui::RichText::new(&wf.description)
                                            .size(11.5)
                                            .color(p.text_secondary),
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(&wf.instruction)
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                ui.horizontal(|ui| {
                                    if ui.small_button("Run").clicked() {
                                        if let Some(instr) = state.begin_run_workflow(wf, core) {
                                            actions.push(ModalAction::WorkflowsChanged);
                                            actions.push(ModalAction::RunInstruction(instr));
                                        }
                                    }
                                    if ui.small_button("Edit").clicked() {
                                        state.load_into_editor(wf);
                                    }
                                    let pin_lbl = if wf.pinned { "Unpin" } else { "Pin" };
                                    if ui.small_button(pin_lbl).clicked() {
                                        let mut updated = wf.clone();
                                        updated.pinned = !updated.pinned;
                                        updated.updated_at = Utc::now();
                                        let _ = core.db.upsert_workflow(&updated);
                                        actions.push(ModalAction::WorkflowsChanged);
                                    }
                                    if ui.small_button("Delete").clicked() {
                                        let _ = core.db.delete_workflow(&wf.id);
                                        actions.push(ModalAction::WorkflowsChanged);
                                        core.notify("Deleted workflow.", ToastKind::Info);
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });

                // Right: workflow editor
                card_frame(p).show(&mut cols[1], |ui| {
                    let heading = if state.editing_id.is_some() {
                        "Edit Workflow"
                    } else {
                        "New Workflow"
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(heading).strong().size(13.5));
                        if state.editing_id.is_some() && ui.small_button("+ New").clicked() {
                            state.clear_editor();
                        }
                    });
                    ui.add_space(4.0);

                    ui.label("Name:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.draft_name)
                            .desired_width(f32::INFINITY)
                            .hint_text("e.g. Daily Standup Summary"),
                    );
                    ui.label("Category:");
                    egui::ComboBox::from_id_salt("wf_cat_edit")
                        .selected_text(&state.draft_category)
                        .show_ui(ui, |ui| {
                            for cat in ["Productivity", "Research", "Coding", "Files", "System"] {
                                ui.selectable_value(&mut state.draft_category, cat.into(), cat);
                            }
                        });
                    ui.label("Description:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.draft_description)
                            .desired_width(f32::INFINITY)
                            .hint_text("Short summary shown in list"),
                    );
                    ui.label("Instruction (supports {{var}} and {{var=default}}):");
                    ui.add(
                        egui::TextEdit::multiline(&mut state.draft_instruction)
                            .desired_rows(5)
                            .desired_width(f32::INFINITY)
                            .hint_text("e.g. Open {{browser=Chrome}} and search for {{topic}}"),
                    );
                    ui.checkbox(&mut state.draft_pinned, "Pin to top");

                    if ui.button("Save Workflow").clicked() {
                        let name = state.draft_name.trim().to_string();
                        let instr = state.draft_instruction.trim().to_string();
                        if name.is_empty() || instr.is_empty() {
                            core.notify("Workflow name and instruction are required.", ToastKind::Error);
                        } else {
                            let now = Utc::now();
                            let id = state
                                .editing_id
                                .clone()
                                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                            let existing_runs = workflows
                                .iter()
                                .find(|w| w.id == id)
                                .map(|w| w.run_count)
                                .unwrap_or(0);
                            let rec = WorkflowRecord {
                                id,
                                name,
                                description: state.draft_description.trim().to_string(),
                                instruction: instr,
                                category: state.draft_category.clone(),
                                endpoint_id: None,
                                pinned: state.draft_pinned,
                                run_count: existing_runs,
                                created_at: now,
                                updated_at: now,
                            };
                            match core.db.upsert_workflow(&rec) {
                                Ok(()) => {
                                    state.clear_editor();
                                    actions.push(ModalAction::WorkflowsChanged);
                                    core.notify("Saved workflow.", ToastKind::Success);
                                }
                                Err(e) => core.notify(e.to_string(), ToastKind::Error),
                            }
                        }
                    }
                });
            });
        });

    if !open {
        state.open = false;
    }
    actions
}

pub fn render_command_palette(
    ctx: &egui::Context,
    p: FluentPalette,
    state: &mut CommandPaletteState,
    workflows: &[WorkflowRecord],
    endpoints: &[EndpointConfig],
) -> Option<ModalAction> {
    if !state.open {
        return None;
    }

    let mut chosen: Option<ModalAction> = None;
    let mut open = state.open;

    egui::Window::new("Command Palette (Ctrl+P)")
        .open(&mut open)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 72.0])
        .default_size([560.0, 380.0])
        .collapsible(false)
        .resizable(true)
        .show(ctx, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Type to search workflows, endpoints, safety profiles, cost caps, local model..."),
            );
            if state.just_opened {
                resp.request_focus();
                state.just_opened = false;
            }

            let matches = filter_palette_entries(&state.query, workflows, endpoints);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(first) = matches.first() {
                    chosen = Some(first.action.clone());
                }
            }

            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("palette_scroll")
                .max_height(310.0)
                .show(ui, |ui| {
                    for item in &matches {
                        let clicked = ui
                            .horizontal(|ui| {
                                badge_ui(ui, item.group, p.accent);
                                ui.vertical(|ui| {
                                    ui.label(
                                        egui::RichText::new(&item.title)
                                            .strong()
                                            .size(12.5)
                                            .color(p.text_primary),
                                    );
                                    ui.label(
                                        egui::RichText::new(&item.subtitle)
                                            .size(11.0)
                                            .color(p.text_muted),
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click())
                            .clicked();

                        if clicked {
                            chosen = Some(item.action.clone());
                        }
                        ui.separator();
                    }
                    if matches.is_empty() {
                        ui.label(
                            egui::RichText::new("No matching commands.")
                                .color(p.text_muted),
                        );
                    }
                });
        });

    if !open || chosen.is_some() {
        state.open = false;
        state.query.clear();
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_palette_filters_across_workflows_endpoints_safety_and_local_llm() {
        let now = Utc::now();
        let wfs = vec![WorkflowRecord {
            id: "w1".into(),
            name: "Organize Downloads".into(),
            description: "Sort downloads by extension".into(),
            instruction: "Organize downloads folder".into(),
            category: "Files".into(),
            endpoint_id: None,
            pinned: true,
            run_count: 2,
            created_at: now,
            updated_at: now,
        }];
        let eps = vec![EndpointConfig {
            display_name: "Local Qwen Vision".into(),
            model_id: "qwen3.5-4b".into(),
            ..Default::default()
        }];

        let wf_hits = filter_palette_entries("downloads", &wfs, &eps);
        assert_eq!(wf_hits.len(), 1);
        assert_eq!(wf_hits[0].group, "Workflow");

        let safety_hits = filter_palette_entries("strict", &wfs, &eps);
        assert!(safety_hits.iter().any(|e| e.group == "Safety"));

        let local_hits = filter_palette_entries("llama", &wfs, &eps);
        assert!(local_hits.iter().any(|e| e.group == "Local LLM"));

        let ep_hits = filter_palette_entries("qwen3.5", &wfs, &eps);
        assert!(ep_hits.iter().any(|e| e.group == "Endpoint"));
    }
}
