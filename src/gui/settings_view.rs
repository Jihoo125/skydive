use crate::cli::{
    export_memories_json, export_redacted_settings_json, get_cli_path_status, install_cli_to_path,
    parse_memories_import_json, parse_redacted_settings_json, probe_platform_tools,
    uninstall_cli_from_path, CliPathStatus, PlatformToolStatus,
};
use crate::gui::state::{AppCore, SettingsSection, ToastKind, ToastNotice};
use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::interaction::input_win32::{read_clipboard_text, write_clipboard_text};
use crate::models::{
    apply_permission_profile, AppSettings, EndpointConfig, FileBackupRecord, MemoryItemRecord,
    PermissionProfile, VaultEntryMetadata, VaultUpsertRequest,
};
use crate::perception::fs_tools::{safe_diff_backup_against_current, safe_restore_file_backup};
use crate::update::{
    check_github_latest_release, download_and_verify_update, launch_downloaded_update,
    UpdateProgressCallback,
};
use chrono::Utc;
use eframe::egui;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct SettingsViewState {
    // Permissions list inputs
    pub new_blocked_window: String,
    pub new_allowed_window: String,
    pub new_allowed_root: String,

    // Memory tab
    pub memories: Vec<MemoryItemRecord>,
    pub memories_loaded: bool,
    pub memory_search: String,
    pub memory_category_filter: String,
    pub new_memory_category: String,
    pub new_memory_content: String,

    // Vault tab
    pub vault_entries: Vec<VaultEntryMetadata>,
    pub vault_loaded: bool,
    pub new_vault_label: String,
    pub new_vault_username: String,
    pub new_vault_hints: String,
    pub new_vault_notes: String,
    pub new_vault_secret: String,

    // General optional numeric string buffers
    pub max_tokens_buf: String,
    pub max_cost_buf: String,
    pub ocr_lang_buf: String,
    pub numeric_bufs_synced: bool,

    // Privacy & Backups
    pub backups: Vec<FileBackupRecord>,
    pub backups_loaded: bool,
    pub active_diff_backup_id: Option<String>,
    pub active_diff_text: String,
    pub confirm_clear_history: bool,

    // Diagnostics
    pub platform_tools: Vec<PlatformToolStatus>,
    pub cli_status: Option<CliPathStatus>,
    pub diag_loaded: bool,
    pub log_level_filter: String,
    pub log_search: String,
}

impl SettingsViewState {
    fn ensure_defaults(&mut self, settings: &AppSettings) {
        if self.new_memory_category.is_empty() {
            self.new_memory_category = "Preferences".into();
        }
        if self.memory_category_filter.is_empty() {
            self.memory_category_filter = "All".into();
        }
        if self.log_level_filter.is_empty() {
            self.log_level_filter = "ALL".into();
        }
        if !self.numeric_bufs_synced {
            self.max_tokens_buf = settings
                .agent
                .max_tokens_per_task
                .map(|v| v.to_string())
                .unwrap_or_default();
            self.max_cost_buf = settings
                .agent
                .max_cost_usd_per_task
                .map(|v| format!("{:.2}", v))
                .unwrap_or_default();
            self.ocr_lang_buf = settings.capture.ocr_language.clone().unwrap_or_default();
            self.numeric_bufs_synced = true;
        }
    }

    pub fn reload_memories(&mut self, core: &AppCore) {
        self.memories = core.db.list_memories().unwrap_or_default();
        self.memories_loaded = true;
    }

    pub fn reload_vault(&mut self, core: &AppCore) {
        self.vault_entries = core.vault.list_entries().unwrap_or_default();
        self.vault_loaded = true;
    }

    pub fn reload_backups(&mut self, core: &AppCore) {
        self.backups = core.db.list_file_backups(50).unwrap_or_default();
        self.backups_loaded = true;
    }

    pub fn reload_diagnostics(&mut self) {
        self.platform_tools = probe_platform_tools();
        self.cli_status = get_cli_path_status(None).ok();
        self.diag_loaded = true;
    }
}

/// Parses a comma-separated string of match hints into clean, deduplicated non-empty tokens.
pub fn parse_comma_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if !trimmed.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Parses an optional positive finite `f64` from user text input.
pub fn parse_optional_positive_f64(raw: &str) -> Result<Option<f64>, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(None);
    }
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => Ok(Some(v)),
        _ => Err("Enter a positive number or leave blank to disable.".into()),
    }
}

/// Renders whichever non-Endpoints / non-LocalModel settings section is active.
/// Returns `true` if `settings` was modified and should be persisted to SQLite.
pub fn render_settings_section(
    ui: &mut egui::Ui,
    p: FluentPalette,
    section: SettingsSection,
    state: &mut SettingsViewState,
    settings: &mut AppSettings,
    endpoints: &[EndpointConfig],
    core: &AppCore,
) -> bool {
    state.ensure_defaults(settings);
    let mut dirty = false;

    egui::ScrollArea::vertical()
        .id_salt(("settings_scroll", section as u8))
        .show(ui, |ui| match section {
            SettingsSection::Permissions => {
                dirty |= render_permissions_tab(ui, p, state, settings, core);
            }
            SettingsSection::Memory => {
                render_memory_tab(ui, p, state, core);
            }
            SettingsSection::Vault => {
                render_vault_tab(ui, p, state, core);
            }
            SettingsSection::General => {
                dirty |= render_general_tab(ui, p, state, settings, endpoints, core);
            }
            SettingsSection::Capture => {
                dirty |= render_capture_tab(ui, p, state, settings);
            }
            SettingsSection::PrivacyBackups => {
                dirty |= render_privacy_backups_tab(ui, p, state, settings, core);
            }
            SettingsSection::Diagnostics => {
                render_diagnostics_tab(ui, p, state, core);
            }
            SettingsSection::Endpoints | SettingsSection::LocalModel => {}
        });

    dirty
}

fn render_permissions_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    settings: &mut AppSettings,
    core: &AppCore,
) -> bool {
    let mut dirty = false;

    ui.label(
        egui::RichText::new("Permissions & Safety Guardrails")
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.label(
        egui::RichText::new(
            "Observation (read-only sensing) and Execution (mutating desktop actions) are strictly separated.",
        )
        .size(11.5)
        .color(p.text_secondary),
    );
    ui.add_space(6.0);

    // 1-click Safety Profiles
    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("1-Click Safety Profiles").strong().size(12.5));
        ui.horizontal_wrapped(|ui| {
            for (prof, desc) in [
                (PermissionProfile::Strict, "Strict (Confirm All)"),
                (PermissionProfile::Balanced, "Balanced (Default)"),
                (PermissionProfile::PowerUser, "Power User (Launch + Workspace R/W)"),
            ] {
                if ui.button(desc).clicked() {
                    apply_permission_profile(settings, prof);
                    dirty = true;
                    core.notify(
                        format!("Applied {} safety profile.", prof.label()),
                        ToastKind::Success,
                    );
                }
            }
        });
    });

    ui.add_space(6.0);

    // Observation Permissions
    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Observation Permissions (Read-Only)").strong().size(12.5));
        dirty |= ui
            .checkbox(&mut settings.observation.allow_screen_capture, "Allow screen capture")
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.observation.allow_uia_inspection,
                "Allow Windows UI Automation / semantic inspection",
            )
            .changed();
        dirty |= ui
            .checkbox(&mut settings.observation.allow_ocr, "Allow local OCR text extraction")
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.observation.redact_password_fields,
                "Redact password fields in UIA & OCR payloads",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.observation.blur_sensitive_regions_in_capture,
                "Auto-blur sensitive regions in screenshots before sending to AI",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.observation.blur_sensitive_in_overlay,
                "Blur sensitive regions in desktop preview overlay",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.observation.mask_sensitive_replies,
                "Mask sensitive user replies in timeline & history",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.observation.allow_filesystem_read,
                "Allow read-only workspace file inspection (scoped to Allowed Folder Roots)",
            )
            .changed();
    });

    ui.add_space(6.0);

    // Execution Permissions
    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Execution Permissions (Actions)").strong().size(12.5));
        dirty |= ui
            .checkbox(&mut settings.execution.allow_mouse_control, "Allow mouse movement, clicks & scrolling")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.execution.allow_keyboard_input, "Allow keyboard typing & shortcuts")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.execution.allow_app_switching, "Allow switching active application windows")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.execution.allow_app_launch, "Allow launching desktop applications")
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.execution.allow_filesystem_write,
                "Allow workspace file writes/moves/deletes (always requires confirmation + Allowed Folder Roots)",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.execution.allow_shell_commands,
                egui::RichText::new("Allow shell commands (ALWAYS requires explicit user approval)")
                    .color(p.warning),
            )
            .changed();

        ui.separator();
        ui.label(egui::RichText::new("Confirmation Gates").strong().size(12.0));
        dirty |= ui
            .checkbox(
                &mut settings.execution.require_confirmation_for_consequential,
                "Require confirmation before consequential actions",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.execution.require_confirmation_for_all_actions,
                "Require confirmation before EVERY action (maximum safety)",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.execution.require_confirmation_for_sensitive_windows,
                "Require confirmation inside sensitive windows (banking, auth, admin)",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.execution.require_confirmation_for_form_submit,
                "Require confirmation before sending messages or submitting forms",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.execution.require_confirmation_for_file_deletion,
                "Require confirmation before deleting files",
            )
            .changed();
    });

    ui.add_space(6.0);

    // String-list editors
    dirty |= render_string_list_card(
        ui,
        p,
        "Blocked Window Patterns",
        "Windows whose title/process matches any pattern here are hidden from observation & blocked.",
        &mut settings.observation.blocked_window_patterns,
        &mut state.new_blocked_window,
        "e.g. 1Password, KeePass, Bank",
    );

    ui.add_space(6.0);

    dirty |= render_string_list_card(
        ui,
        p,
        "Window Scope Allowlist (Optional)",
        "If non-empty, mutating actions are ONLY allowed inside windows matching one of these patterns.",
        &mut settings.execution.allowed_window_patterns,
        &mut state.new_allowed_window,
        "e.g. Notepad, Visual Studio Code",
    );

    ui.add_space(6.0);

    dirty |= render_string_list_card(
        ui,
        p,
        "Allowed Workspace Folder Roots",
        "Filesystem read/write tools are strictly canonicalized and confined inside these folders (symlink escapes blocked).",
        &mut settings.observation.allowed_fs_roots,
        &mut state.new_allowed_root,
        "e.g. C:\\Users\\you\\Projects or /home/you/workspace",
    );

    dirty
}

fn render_string_list_card(
    ui: &mut egui::Ui,
    p: FluentPalette,
    title: &str,
    help: &str,
    items: &mut Vec<String>,
    draft: &mut String,
    hint: &str,
) -> bool {
    let mut dirty = false;
    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new(title).strong().size(12.5));
        ui.label(egui::RichText::new(help).size(11.0).color(p.text_secondary));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(360.0)
                    .hint_text(hint),
            );
            if ui.button("Add").clicked() {
                let v = draft.trim().to_string();
                if !v.is_empty() && !items.iter().any(|x| x.eq_ignore_ascii_case(&v)) {
                    items.push(v);
                    draft.clear();
                    dirty = true;
                }
            }
        });
        let mut remove_idx = None;
        ui.horizontal_wrapped(|ui| {
            for (idx, item) in items.iter().enumerate() {
                ui.horizontal(|ui| {
                    badge_ui(ui, item, p.accent);
                    if ui.small_button("x").clicked() {
                        remove_idx = Some(idx);
                    }
                });
            }
        });
        if let Some(i) = remove_idx {
            items.remove(i);
            dirty = true;
        }
    });
    dirty
}

fn render_memory_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    core: &AppCore,
) {
    if !state.memories_loaded {
        state.reload_memories(core);
    }

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Local Persistent Agent Memory")
                .size(15.0)
                .strong()
                .color(p.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Import JSON (Clipboard)").clicked() {
                match read_clipboard_text().and_then(|raw| parse_memories_import_json(&raw)) {
                    Ok(items) => {
                        let mut count = 0usize;
                        for item in items {
                            if core.db.upsert_memory(&item).is_ok() {
                                count += 1;
                            }
                        }
                        state.reload_memories(core);
                        core.notify(format!("Imported {} memory item(s).", count), ToastKind::Success);
                    }
                    Err(e) => core.notify(format!("Memory import failed: {}", e), ToastKind::Error),
                }
            }
            if ui.button("Export JSON (Clipboard)").clicked() {
                match export_memories_json(&state.memories)
                    .and_then(|json| write_clipboard_text(&json))
                {
                    Ok(()) => core.notify(
                        format!("Copied {} memory item(s) as JSON.", state.memories.len()),
                        ToastKind::Success,
                    ),
                    Err(e) => core.notify(e.to_string(), ToastKind::Error),
                }
            }
        });
    });
    ui.label(
        egui::RichText::new(
            "Enabled facts are stored locally in SQLite (zero cloud sync) and injected into agent prompts.",
        )
        .size(11.5)
        .color(p.text_secondary),
    );
    ui.add_space(6.0);

    // Add memory card
    card_frame(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("new_mem_cat")
                .selected_text(&state.new_memory_category)
                .width(120.0)
                .show_ui(ui, |ui| {
                    for cat in ["Preferences", "Projects", "Workflows", "Shortcuts", "General"] {
                        ui.selectable_value(&mut state.new_memory_category, cat.into(), cat);
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut state.new_memory_content)
                    .desired_width(380.0)
                    .hint_text("e.g. Always save Python scripts in C:\\Users\\you\\Projects"),
            );
            if ui.button("Add Fact").clicked() {
                let text = state.new_memory_content.trim().to_string();
                if !text.is_empty() {
                    let now = Utc::now();
                    let rec = MemoryItemRecord {
                        id: uuid::Uuid::new_v4().to_string(),
                        category: state.new_memory_category.clone(),
                        content: text,
                        enabled: true,
                        pinned: false,
                        created_at: now,
                        updated_at: now,
                    };
                    match core.db.upsert_memory(&rec) {
                        Ok(()) => {
                            state.new_memory_content.clear();
                            state.reload_memories(core);
                            core.notify("Saved agent memory fact.", ToastKind::Success);
                        }
                        Err(e) => core.notify(e.to_string(), ToastKind::Error),
                    }
                }
            }
        });
    });

    ui.add_space(6.0);

    // Filter bar
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.memory_search)
                .desired_width(240.0)
                .hint_text("Filter memories..."),
        );
        for cat in ["All", "Preferences", "Projects", "Workflows", "Shortcuts", "General"] {
            ui.selectable_value(&mut state.memory_category_filter, cat.into(), cat);
        }
    });
    ui.add_space(4.0);

    let q = state.memory_search.trim().to_ascii_lowercase();
    let cat_filter = state.memory_category_filter.clone();
    let mut toggle_pin: Option<MemoryItemRecord> = None;
    let mut toggle_enable: Option<MemoryItemRecord> = None;
    let mut delete_id: Option<String> = None;

    for mem in &state.memories {
        if cat_filter != "All" && !mem.category.eq_ignore_ascii_case(&cat_filter) {
            continue;
        }
        if !q.is_empty()
            && !mem.content.to_ascii_lowercase().contains(&q)
            && !mem.category.to_ascii_lowercase().contains(&q)
        {
            continue;
        }

        card_frame(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_ui(ui, &mem.category, p.accent);
                if mem.pinned {
                    badge_ui(ui, "Pinned", p.warning);
                }
                if !mem.enabled {
                    badge_ui(ui, "Disabled", p.text_muted);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Delete").clicked() {
                        delete_id = Some(mem.id.clone());
                    }
                    let en_lbl = if mem.enabled { "Disable" } else { "Enable" };
                    if ui.small_button(en_lbl).clicked() {
                        let mut updated = mem.clone();
                        updated.enabled = !updated.enabled;
                        updated.updated_at = Utc::now();
                        toggle_enable = Some(updated);
                    }
                    let pin_lbl = if mem.pinned { "Unpin" } else { "Pin" };
                    if ui.small_button(pin_lbl).clicked() {
                        let mut updated = mem.clone();
                        updated.pinned = !updated.pinned;
                        updated.updated_at = Utc::now();
                        toggle_pin = Some(updated);
                    }
                });
            });
            ui.label(
                egui::RichText::new(&mem.content)
                    .size(12.5)
                    .color(if mem.enabled { p.text_primary } else { p.text_muted }),
            );
        });
        ui.add_space(3.0);
    }

    if state.memories.is_empty() {
        ui.label(
            egui::RichText::new("No memories saved yet. Add facts above or type `/memory <fact>` in the Command Bar.")
                .color(p.text_muted),
        );
    }

    if let Some(m) = toggle_pin.or(toggle_enable) {
        let _ = core.db.upsert_memory(&m);
        state.reload_memories(core);
    }
    if let Some(id) = delete_id {
        let _ = core.db.delete_memory(&id);
        state.reload_memories(core);
        core.notify("Deleted memory item.", ToastKind::Info);
    }
}

fn render_vault_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    core: &AppCore,
) {
    if !state.vault_loaded {
        state.reload_vault(core);
    }

    ui.label(
        egui::RichText::new("Encrypted Desktop Credential Vault")
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.label(
        egui::RichText::new(
            "Secrets are encrypted in native OS storage (Windows Credential Manager / Linux Secret Service). Values are NEVER written to SQLite or shown in the UI.",
        )
        .size(11.5)
        .color(p.text_secondary),
    );
    ui.add_space(6.0);

    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Add Encrypted Vault Entry").strong().size(12.5));
        egui::Grid::new("vault_add_grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Label:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_vault_label)
                        .desired_width(300.0)
                        .hint_text("e.g. Local Ubuntu sudo"),
                );
                ui.end_row();

                ui.label("Username (optional):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_vault_username)
                        .desired_width(300.0)
                        .hint_text("e.g. admin"),
                );
                ui.end_row();

                ui.label("Match Hints (comma-separated):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_vault_hints)
                        .desired_width(300.0)
                        .hint_text("e.g. sudo, wsl, ubuntu, ssh"),
                );
                ui.end_row();

                ui.label("Secret / Password:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_vault_secret)
                        .password(true)
                        .desired_width(300.0)
                        .hint_text("Stored encrypted in OS vault"),
                );
                ui.end_row();

                ui.label("Notes:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_vault_notes)
                        .desired_width(300.0)
                        .hint_text("Optional reminder"),
                );
                ui.end_row();
            });

        if ui.button("Save to OS Credential Vault").clicked() {
            let req = VaultUpsertRequest {
                id: None,
                label: state.new_vault_label.clone(),
                username: if state.new_vault_username.trim().is_empty() {
                    None
                } else {
                    Some(state.new_vault_username.clone())
                },
                match_hints: parse_comma_list(&state.new_vault_hints),
                notes: state.new_vault_notes.clone(),
                secret: Some(state.new_vault_secret.clone()),
            };
            match core.vault.upsert_entry(req) {
                Ok(_) => {
                    state.new_vault_label.clear();
                    state.new_vault_username.clear();
                    state.new_vault_hints.clear();
                    state.new_vault_notes.clear();
                    state.new_vault_secret.clear();
                    state.reload_vault(core);
                    core.notify("Saved encrypted credential to Vault.", ToastKind::Success);
                }
                Err(e) => core.notify(e.to_string(), ToastKind::Error),
            }
        }
    });

    ui.add_space(6.0);

    let mut delete_id = None;
    for entry in &state.vault_entries {
        card_frame(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&entry.label).strong().size(13.0));
                if let Some(u) = &entry.username {
                    badge_ui(ui, u, p.text_secondary);
                }
                if entry.has_secret {
                    badge_ui(ui, "Secret Stored", p.success);
                } else {
                    badge_ui(ui, "No Secret", p.warning);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Delete").clicked() {
                        delete_id = Some(entry.id.clone());
                    }
                });
            });
            if !entry.match_hints.is_empty() {
                ui.label(
                    egui::RichText::new(format!("Hints: {}", entry.match_hints.join(", ")))
                        .size(11.5)
                        .color(p.text_secondary),
                );
            }
            if !entry.notes.is_empty() {
                ui.label(
                    egui::RichText::new(&entry.notes)
                        .size(11.0)
                        .color(p.text_muted),
                );
            }
        });
        ui.add_space(3.0);
    }

    if state.vault_entries.is_empty() {
        ui.label(
            egui::RichText::new("Vault is empty. Add credentials above for 1-click autofill when the agent asks.")
                .color(p.text_muted),
        );
    }

    if let Some(id) = delete_id {
        match core.vault.delete_entry(&id) {
            Ok(()) => {
                state.reload_vault(core);
                core.notify("Deleted credential from Vault.", ToastKind::Info);
            }
            Err(e) => core.notify(e.to_string(), ToastKind::Error),
        }
    }
}

fn render_general_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    settings: &mut AppSettings,
    endpoints: &[EndpointConfig],
    core: &AppCore,
) -> bool {
    let mut dirty = false;

    ui.label(
        egui::RichText::new("General, Agent Orchestration & Appearance")
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(6.0);

    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Agent Execution Budgets & Failover").strong().size(12.5));
        egui::Grid::new("general_agent_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Max steps per task:");
                dirty |= ui
                    .add(egui::DragValue::new(&mut settings.agent.max_steps_per_task).range(1..=200))
                    .changed();
                ui.end_row();

                ui.label("Action settle delay (ms):");
                dirty |= ui
                    .add(
                        egui::DragValue::new(&mut settings.agent.action_settle_delay_ms)
                            .range(100..=5000)
                            .speed(25),
                    )
                    .changed();
                ui.end_row();

                ui.label("Max tokens per task (blank = unlimited):");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.max_tokens_buf)
                            .desired_width(110.0)
                            .hint_text("e.g. 50000"),
                    );
                    if ui.small_button("Apply").clicked() {
                        let t = state.max_tokens_buf.trim();
                        if t.is_empty() {
                            settings.agent.max_tokens_per_task = None;
                            dirty = true;
                        } else if let Ok(v) = t.parse::<u64>() {
                            settings.agent.max_tokens_per_task = Some(v.max(1000));
                            dirty = true;
                        } else {
                            core.notify("Enter a whole number for max tokens.", ToastKind::Error);
                        }
                    }
                });
                ui.end_row();

                ui.label("Max USD spend cap (blank = unlimited):");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.max_cost_buf)
                            .desired_width(80.0)
                            .hint_text("e.g. 0.50"),
                    );
                    if ui.small_button("Apply").clicked() {
                        match parse_optional_positive_f64(&state.max_cost_buf) {
                            Ok(v) => {
                                settings.agent.max_cost_usd_per_task = v;
                                dirty = true;
                            }
                            Err(msg) => core.notify(msg, ToastKind::Error),
                        }
                    }
                    for (lbl, val) in [("$0.25", Some(0.25)), ("$1.00", Some(1.0)), ("Unlimited", None)] {
                        if ui.small_button(lbl).clicked() {
                            settings.agent.max_cost_usd_per_task = val;
                            state.max_cost_buf = val.map(|v| format!("{:.2}", v)).unwrap_or_default();
                            dirty = true;
                        }
                    }
                });
                ui.end_row();

                ui.label("Fallback failover endpoint:");
                let cur_fb = settings
                    .agent
                    .fallback_endpoint_id
                    .as_deref()
                    .and_then(|id| endpoints.iter().find(|e| e.id == id))
                    .map(|e| format!("{} ({})", e.display_name, e.model_id))
                    .unwrap_or_else(|| "None (disabled)".into());
                egui::ComboBox::from_id_salt("fallback_ep_combo")
                    .selected_text(cur_fb)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(&mut settings.agent.fallback_endpoint_id, None, "None (disabled)")
                            .clicked()
                        {
                            dirty = true;
                        }
                        for ep in endpoints {
                            if ui
                                .selectable_value(
                                    &mut settings.agent.fallback_endpoint_id,
                                    Some(ep.id.clone()),
                                    format!("{} ({})", ep.display_name, ep.model_id),
                                )
                                .clicked()
                            {
                                dirty = true;
                            }
                        }
                    });
                ui.end_row();
            });

        ui.separator();
        dirty |= ui
            .checkbox(&mut settings.agent.prefer_uia_over_coordinates, "Prefer semantic UI Automation over raw coordinates")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.agent.stream_responses, "Stream AI reasoning updates live")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.agent.smooth_cursor_movement, "Smooth animated mouse cursor movement")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.agent.corner_failsafe_enabled, "Corner emergency failsafe (slam mouse to 0,0 to abort)")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.agent.dry_run_mode, "Dry-Run mode (simulate plan without clicking/typing)")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.agent.step_by_step_mode, "Step-by-Step mode (pause after each AI turn)")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.agent.auto_hide_window_during_capture, "Auto-hide window during desktop capture")
            .changed();

        ui.add_space(4.0);
        ui.label("Custom System Instructions (appended to every agent run):");
        dirty |= ui
            .add(
                egui::TextEdit::multiline(&mut settings.agent.custom_instructions)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("e.g. Prefer keyboard shortcuts over mouse clicks. Summarize briefly."),
            )
            .changed();
    });

    ui.add_space(6.0);

    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Appearance & Feedback").strong().size(12.5));
        ui.horizontal(|ui| {
            ui.label("Theme:");
            dirty |= ui
                .selectable_value(&mut settings.appearance.theme, "dark".into(), "Fluent Dark")
                .changed();
            dirty |= ui
                .selectable_value(&mut settings.appearance.theme, "light".into(), "Fluent Light")
                .changed();
        });
        dirty |= ui
            .checkbox(&mut settings.appearance.compact_mode, "Compact spacing mode")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.appearance.highlight_ui_elements, "Highlight detected UI elements in visualizer")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.appearance.show_cursor_annotations, "Show target crosshair annotations")
            .changed();
        dirty |= ui
            .checkbox(&mut settings.appearance.play_attention_chimes, "Play attention chimes on completion/approval")
            .changed();
    });

    dirty
}

fn render_capture_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    settings: &mut AppSettings,
) -> bool {
    let mut dirty = false;

    ui.label(
        egui::RichText::new("Screen Capture, Set-of-Mark & OCR Tuning")
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(6.0);

    card_frame(p).show(ui, |ui| {
        dirty |= ui
            .checkbox(
                &mut settings.capture.capture_all_monitors,
                "Capture entire virtual multi-monitor desktop",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.capture.annotate_screenshots_with_som,
                "Annotate screenshots with Set-of-Mark (#N) visual badges for vision accuracy",
            )
            .changed();

        egui::Grid::new("capture_tuning_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Max image dimension (px):");
                ui.horizontal(|ui| {
                    dirty |= ui
                        .add(
                            egui::DragValue::new(&mut settings.capture.max_image_dimension)
                                .range(640..=2560)
                                .speed(32),
                        )
                        .changed();
                    for px in [1024u32, 1280, 1536, 1920] {
                        if ui.small_button(format!("{}px", px)).clicked() {
                            settings.capture.max_image_dimension = px;
                            dirty = true;
                        }
                    }
                });
                ui.end_row();

                ui.label("JPEG quality (40-95):");
                dirty |= ui
                    .add(egui::Slider::new(&mut settings.capture.jpeg_quality, 40..=95))
                    .changed();
                ui.end_row();

                ui.label("Image format:");
                ui.horizontal(|ui| {
                    dirty |= ui
                        .selectable_value(&mut settings.capture.image_format, "jpeg".into(), "JPEG (smaller)")
                        .changed();
                    dirty |= ui
                        .selectable_value(&mut settings.capture.image_format, "png".into(), "PNG (lossless)")
                        .changed();
                });
                ui.end_row();

                ui.label("Min capture interval (ms):");
                dirty |= ui
                    .add(
                        egui::DragValue::new(&mut settings.capture.min_capture_interval_ms)
                            .range(100..=5000)
                            .speed(25),
                    )
                    .changed();
                ui.end_row();

                ui.label("Max UIA elements:");
                dirty |= ui
                    .add(egui::DragValue::new(&mut settings.capture.max_uia_elements).range(20..=600))
                    .changed();
                ui.end_row();

                ui.label("UIA tree max depth:");
                dirty |= ui
                    .add(egui::DragValue::new(&mut settings.capture.uia_max_depth).range(2..=24))
                    .changed();
                ui.end_row();

                ui.label("OCR language override (optional):");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.ocr_lang_buf)
                            .desired_width(120.0)
                            .hint_text("e.g. en-US"),
                    );
                    if ui.small_button("Apply").clicked() {
                        let t = state.ocr_lang_buf.trim();
                        settings.capture.ocr_language = if t.is_empty() {
                            None
                        } else {
                            Some(t.to_string())
                        };
                        dirty = true;
                    }
                });
                ui.end_row();
            });
    });

    ui.add_space(6.0);

    // Video Streaming Model (Temporal Multi-Frame / Contact Sheet Stream)
    card_frame(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Video Streaming Model (Temporal Desktop Stream)")
                    .strong()
                    .size(13.0),
            );
            badge_ui(
                ui,
                if settings.capture.video_stream_enabled {
                    "LIVE STREAM ON"
                } else {
                    "OFF (Single Frame)"
                },
                if settings.capture.video_stream_enabled {
                    p.accent
                } else {
                    p.text_muted
                },
            );
        });
        ui.label(
            egui::RichText::new(
                "Continuously buffers motion-filtered keyframes during tasks so video-capable models (OpenAI, Gemini, Anthropic, Qwen3.5-VL) see UI animations, loading transitions, and temporal context.",
            )
            .size(11.5)
            .color(p.text_secondary),
        );
        dirty |= ui
            .checkbox(
                &mut settings.capture.video_stream_enabled,
                "Enable Video Streaming Model mode (motion-filtered temporal frames)",
            )
            .changed();

        egui::Grid::new("video_stream_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Stream packaging mode:");
                ui.horizontal(|ui| {
                    dirty |= ui
                        .selectable_value(
                            &mut settings.capture.video_stream_mode,
                            "temporal_frames".into(),
                            "Temporal Multi-Frame (Best for video/VL models)",
                        )
                        .changed();
                    dirty |= ui
                        .selectable_value(
                            &mut settings.capture.video_stream_mode,
                            "contact_sheet".into(),
                            "Storyboard Grid (1 stitched image)",
                        )
                        .changed();
                });
                ui.end_row();

                ui.label("Background sample FPS (0.25–4.0):");
                dirty |= ui
                    .add(
                        egui::Slider::new(&mut settings.capture.video_stream_fps, 0.25..=4.0)
                            .step_by(0.25)
                            .suffix(" fps"),
                    )
                    .changed();
                ui.end_row();

                ui.label("Max frames per model turn (2–8):");
                dirty |= ui
                    .add(egui::Slider::new(&mut settings.capture.video_stream_max_frames, 2..=8))
                    .changed();
                ui.end_row();

                ui.label("Stream keyframe resolution:");
                ui.horizontal(|ui| {
                    dirty |= ui
                        .add(
                            egui::DragValue::new(&mut settings.capture.video_stream_max_dimension)
                                .range(384..=1280)
                                .speed(32),
                        )
                        .changed();
                    for px in [512u32, 768, 1024] {
                        if ui.small_button(format!("{}px", px)).clicked() {
                            settings.capture.video_stream_max_dimension = px;
                            dirty = true;
                        }
                    }
                });
                ui.end_row();

                ui.label("Motion threshold (dHash Δ, 0=all, 2=skip static):");
                dirty |= ui
                    .add(egui::Slider::new(
                        &mut settings.capture.video_stream_motion_threshold,
                        0..=10,
                    ))
                    .changed();
                ui.end_row();
            });
    });

    dirty
}

fn render_privacy_backups_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    settings: &mut AppSettings,
    core: &AppCore,
) -> bool {
    let mut dirty = false;
    if !state.backups_loaded {
        state.reload_backups(core);
    }

    ui.label(
        egui::RichText::new("Privacy, Settings Portability & Workspace File Backups")
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(6.0);

    // Privacy & History
    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Privacy & Retention").strong().size(12.5));
        dirty |= ui
            .checkbox(
                &mut settings.privacy.privacy_blur_mode,
                "Privacy Blur Mode (blur desktop preview & redact sensitive display)",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.privacy.save_task_history,
                "Save local task history in SQLite",
            )
            .changed();
        dirty |= ui
            .checkbox(
                &mut settings.privacy.store_screenshots_in_history,
                "Store screenshots in history",
            )
            .changed();
        ui.horizontal(|ui| {
            ui.label("Max retained history sessions:");
            dirty |= ui
                .add(
                    egui::DragValue::new(&mut settings.privacy.max_history_sessions)
                        .range(10..=2000),
                )
                .changed();
        });

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Export Redacted Settings JSON (Clipboard)").clicked() {
                match export_redacted_settings_json(settings)
                    .and_then(|json| write_clipboard_text(&json))
                {
                    Ok(()) => core.notify(
                        "Copied redacted Settings JSON to clipboard (zero API keys).",
                        ToastKind::Success,
                    ),
                    Err(e) => core.notify(e.to_string(), ToastKind::Error),
                }
            }
            if ui.button("Import Settings JSON (Clipboard)").clicked() {
                match read_clipboard_text().and_then(|raw| parse_redacted_settings_json(&raw)) {
                    Ok(imported) => {
                        *settings = imported;
                        state.numeric_bufs_synced = false;
                        dirty = true;
                        core.notify("Imported settings from clipboard JSON.", ToastKind::Success);
                    }
                    Err(e) => core.notify(format!("Settings import failed: {}", e), ToastKind::Error),
                }
            }
            if !state.confirm_clear_history {
                if ui.button("Clear All Task History").clicked() {
                    state.confirm_clear_history = true;
                }
            } else {
                if ui
                    .button(egui::RichText::new("Confirm Clear History").color(p.danger))
                    .clicked()
                {
                    state.confirm_clear_history = false;
                    match core.db.clear_history() {
                        Ok(()) => {
                            if let Ok(mut g) = core.live.lock() {
                                g.needs_refresh_sessions = true;
                            }
                            core.notify("Cleared all local task history.", ToastKind::Info);
                        }
                        Err(e) => core.notify(e.to_string(), ToastKind::Error),
                    }
                }
                if ui.button("Cancel").clicked() {
                    state.confirm_clear_history = false;
                }
            }
        });
    });

    ui.add_space(6.0);

    // Workspace File Backups Rollback Journal
    card_frame(p).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Workspace File Backups ({})", state.backups.len()))
                    .strong()
                    .size(12.5),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Prune (Keep 10)").clicked() {
                    match core.db.prune_file_backups(10) {
                        Ok(pruned) => {
                            for b in &pruned {
                                let _ = std::fs::remove_file(&b.backup_path);
                            }
                            state.reload_backups(core);
                            core.notify(
                                format!("Pruned {} old backup snapshot(s).", pruned.len()),
                                ToastKind::Info,
                            );
                        }
                        Err(e) => core.notify(e.to_string(), ToastKind::Error),
                    }
                }
                if ui.small_button("Refresh").clicked() {
                    state.reload_backups(core);
                }
            });
        });

        let mut restore_rec: Option<FileBackupRecord> = None;
        let mut diff_rec: Option<FileBackupRecord> = None;
        let mut delete_rec: Option<FileBackupRecord> = None;

        for bak in &state.backups {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                badge_ui(ui, &bak.operation, p.accent);
                if bak.restored {
                    badge_ui(ui, "Restored", p.success);
                }
                ui.label(
                    egui::RichText::new(&bak.original_path)
                        .size(11.5)
                        .color(p.text_primary),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{} bytes | {}",
                        bak.byte_size,
                        bak.created_at.format("%Y-%m-%d %H:%M")
                    ))
                    .size(11.0)
                    .color(p.text_muted),
                );
            });
            ui.horizontal(|ui| {
                let is_diff_open = state.active_diff_backup_id.as_deref() == Some(bak.id.as_str());
                if ui
                    .small_button(if is_diff_open { "Hide Diff" } else { "Diff" })
                    .clicked()
                {
                    if is_diff_open {
                        state.active_diff_backup_id = None;
                        state.active_diff_text.clear();
                    } else {
                        diff_rec = Some(bak.clone());
                    }
                }
                if ui.small_button("Restore").clicked() {
                    restore_rec = Some(bak.clone());
                }
                if ui.small_button("Delete").clicked() {
                    delete_rec = Some(bak.clone());
                }
            });
            if state.active_diff_backup_id.as_deref() == Some(bak.id.as_str()) {
                egui::Frame::none()
                    .fill(p.bg_input)
                    .rounding(4.0)
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&state.active_diff_text)
                                .monospace()
                                .size(11.0)
                                .color(p.text_secondary),
                        );
                    });
            }
        }

        if state.backups.is_empty() {
            ui.label(
                egui::RichText::new("No automatic pre-mutation file backups yet.")
                    .size(11.5)
                    .color(p.text_muted),
            );
        }

        if let Some(rec) = diff_rec {
            match safe_diff_backup_against_current(&rec, &settings.observation.allowed_fs_roots) {
                Ok(diff) => {
                    state.active_diff_backup_id = Some(rec.id);
                    state.active_diff_text = diff;
                }
                Err(e) => core.notify(e.to_string(), ToastKind::Error),
            }
        }
        if let Some(rec) = restore_rec {
            match safe_restore_file_backup(&rec, &settings.observation.allowed_fs_roots) {
                Ok(msg) => {
                    let _ = core.db.mark_file_backup_restored(&rec.id);
                    state.reload_backups(core);
                    core.notify(msg, ToastKind::Success);
                }
                Err(e) => core.notify(e.to_string(), ToastKind::Error),
            }
        }
        if let Some(rec) = delete_rec {
            let _ = std::fs::remove_file(&rec.backup_path);
            let _ = core.db.delete_file_backup(&rec.id);
            if state.active_diff_backup_id.as_deref() == Some(rec.id.as_str()) {
                state.active_diff_backup_id = None;
                state.active_diff_text.clear();
            }
            state.reload_backups(core);
            core.notify("Deleted backup snapshot.", ToastKind::Info);
        }
    });

    dirty
}

fn render_diagnostics_tab(
    ui: &mut egui::Ui,
    p: FluentPalette,
    state: &mut SettingsViewState,
    core: &AppCore,
) {
    if !state.diag_loaded {
        state.reload_diagnostics();
    }

    ui.label(
        egui::RichText::new("Software Updater, System Diagnostics, CLI PATH & Redacted Logs")
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(6.0);

    // Built-in SHA-256 Verified Software Updater card
    let (upd_check, upd_prog, upd_dl) = core
        .live
        .lock()
        .ok()
        .map(|g| {
            (
                g.update_check.clone(),
                g.update_progress.clone(),
                g.update_downloaded.clone(),
            )
        })
        .unwrap_or((None, None, None));
    let is_upd_downloading = upd_prog.as_ref().map(|pr| pr.active).unwrap_or(false);

    card_frame(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Open Skydive Built-in Updater (SHA-256 Verified)")
                    .strong()
                    .size(13.0),
            );
            badge_ui(ui, &format!("Installed v{}", env!("CARGO_PKG_VERSION")), p.accent);
            if let Some(chk) = &upd_check {
                if chk.update_available {
                    badge_ui(ui, &format!("Update Available: v{}", chk.latest_version), p.success);
                } else {
                    badge_ui(ui, "Up to Date", p.success);
                }
            }
        });

        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!is_upd_downloading, egui::Button::new("Check for Updates"))
                .clicked()
            {
                let logger = core.logger.clone();
                let live = core.live.clone();
                let sink = core.sink.clone();
                core.runtime.spawn(async move {
                    match check_github_latest_release(&logger).await {
                        Ok(res) => {
                            let msg = if res.update_available {
                                format!(
                                    "Update v{} is available (current v{}).",
                                    res.latest_version, res.current_version
                                )
                            } else {
                                format!("Open Skydive v{} is already up to date.", res.current_version)
                            };
                            if let Ok(mut g) = live.lock() {
                                g.update_check = Some(res);
                                g.pending_toast = Some(ToastNotice::new(msg, ToastKind::Success));
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = live.lock() {
                                g.pending_toast =
                                    Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                            }
                        }
                    }
                    sink.wake_ui();
                });
            }

            if let Some(chk) = &upd_check {
                if chk.recommended_asset_name.is_some() && !is_upd_downloading {
                    let dl_lbl = if chk.update_available {
                        format!("Download & Verify v{}", chk.latest_version)
                    } else {
                        format!("Re-download v{}", chk.latest_version)
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(dl_lbl)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(p.accent),
                        )
                        .clicked()
                    {
                        let cancel = CancellationToken::new();
                        if let Ok(mut g) = core.live.lock() {
                            g.update_cancel = Some(cancel.clone());
                            g.update_downloaded = None;
                        }
                        let chk_clone = chk.clone();
                        let updates_dir = core.data_dir.join("updates");
                        let live = core.live.clone();
                        let sink = core.sink.clone();
                        let live_p = live.clone();
                        let sink_p = sink.clone();
                        let cb: UpdateProgressCallback = Arc::new(move |ev| {
                            if let Ok(mut g) = live_p.lock() {
                                g.update_progress = Some(ev);
                            }
                            sink_p.wake_ui();
                        });
                        core.runtime.spawn(async move {
                            match download_and_verify_update(
                                &chk_clone,
                                &updates_dir,
                                &cancel,
                                Some(cb),
                            )
                            .await
                            {
                                Ok(res) => {
                                    let msg = format!(
                                        "Downloaded & verified {} (SHA-256: {}).",
                                        res.asset_name,
                                        if res.checksum_verified { "MATCH" } else { "computed" }
                                    );
                                    if let Ok(mut g) = live.lock() {
                                        g.update_cancel = None;
                                        g.update_downloaded = Some(res);
                                        g.pending_toast =
                                            Some(ToastNotice::new(msg, ToastKind::Success));
                                    }
                                }
                                Err(e) => {
                                    if let Ok(mut g) = live.lock() {
                                        g.update_cancel = None;
                                        g.pending_toast =
                                            Some(ToastNotice::new(e.to_string(), ToastKind::Error));
                                    }
                                }
                            }
                            sink.wake_ui();
                        });
                    }
                }
            }

            if is_upd_downloading && ui.button("Cancel Download").clicked() {
                if let Ok(mut g) = core.live.lock() {
                    if let Some(tok) = g.update_cancel.take() {
                        tok.cancel();
                    }
                }
            }

            if let Some(dl) = &upd_dl {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!("🚀 Launch Verified v{} Installer", dl.version))
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(p.success),
                    )
                    .clicked()
                {
                    match launch_downloaded_update(Path::new(&dl.file_path), false, None) {
                        Ok(msg) => core.notify(msg, ToastKind::Success),
                        Err(e) => core.notify(e.to_string(), ToastKind::Error),
                    }
                }
            }
        });

        if let Some(pr) = &upd_prog {
            if pr.active || pr.stage == "ready" || pr.stage == "error" {
                ui.add(
                    egui::ProgressBar::new((pr.percent / 100.0).clamp(0.0, 1.0))
                        .text(format!("{} ({:.0}%)", pr.message, pr.percent)),
                );
            }
        }
        if let Some(dl) = &upd_dl {
            ui.label(
                egui::RichText::new(format!(
                    "Verified file: {} ({:.1} MB, SHA-256 {}…, checksum={}, payload={})",
                    dl.file_path,
                    dl.bytes as f64 / (1024.0 * 1024.0),
                    &dl.sha256[..16.min(dl.sha256.len())],
                    if dl.checksum_verified { "OK" } else { "unlisted" },
                    if dl.payload_verified { "SKYDINST OK" } else { "archive" }
                ))
                .monospace()
                .size(10.5)
                .color(p.text_muted),
            );
        }
        if let Some(chk) = &upd_check {
            if let Some(asset) = &chk.recommended_asset_name {
                ui.label(
                    egui::RichText::new(format!("Platform package: {}", asset))
                        .size(11.0)
                        .color(p.text_secondary),
                );
            }
            if !chk.release_notes.trim().is_empty() {
                ui.label(
                    egui::RichText::new(chk.release_notes.trim())
                        .size(11.0)
                        .color(p.text_muted),
                );
            }
        }
    });

    ui.add_space(6.0);

    // System & CLI PATH card
    card_frame(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            badge_ui(ui, &format!("v{}", env!("CARGO_PKG_VERSION")), p.accent);
            badge_ui(ui, &format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH), p.text_secondary);
            ui.label(
                egui::RichText::new(format!("Data dir: {}", core.data_dir.display()))
                    .size(11.5)
                    .color(p.text_secondary),
            );
        });
        if let Some(log_path) = core.logger.log_file_path() {
            ui.label(
                egui::RichText::new(format!("Log file: {}", log_path))
                    .size(11.0)
                    .color(p.text_muted),
            );
        }

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("skydive CLI PATH:").strong().size(12.0));
            let on_path_opt = state.cli_status.as_ref().map(|s| s.on_path);
            if let Some(is_on_path) = on_path_opt {
                if is_on_path {
                    badge_ui(ui, "On User PATH", p.success);
                } else {
                    badge_ui(ui, "Not on PATH", p.warning);
                }
                if ui.small_button("Add skydive to PATH").clicked() {
                    match install_cli_to_path(None) {
                        Ok((updated, _)) => {
                            state.cli_status = Some(updated);
                            core.notify("Added Open Skydive CLI directory to user PATH.", ToastKind::Success);
                        }
                        Err(e) => core.notify(e.to_string(), ToastKind::Error),
                    }
                }
                if is_on_path && ui.small_button("Remove from PATH").clicked() {
                    match uninstall_cli_from_path(None) {
                        Ok((updated, _)) => {
                            state.cli_status = Some(updated);
                            core.notify("Removed Open Skydive CLI directory from user PATH.", ToastKind::Info);
                        }
                        Err(e) => core.notify(e.to_string(), ToastKind::Error),
                    }
                }
            }
            if ui.small_button("Re-Probe").clicked() {
                state.reload_diagnostics();
            }
        });
    });

    ui.add_space(6.0);

    // Desktop backend readiness matrix
    card_frame(p).show(ui, |ui| {
        ui.label(egui::RichText::new("Desktop Backend Readiness Matrix").strong().size(12.5));
        for tool in &state.platform_tools {
            ui.horizontal_wrapped(|ui| {
                badge_ui(
                    ui,
                    if tool.available { "READY" } else { "MISSING" },
                    if tool.available { p.success } else { p.warning },
                );
                ui.label(egui::RichText::new(&tool.role).strong().size(12.0));
                ui.label(
                    egui::RichText::new(&tool.name)
                        .size(11.5)
                        .color(p.text_secondary),
                );
                if let Some(hint) = &tool.install_hint {
                    ui.label(
                        egui::RichText::new(format!("— {}", hint))
                            .size(11.0)
                            .color(p.text_muted),
                    );
                }
            });
        }
    });

    ui.add_space(6.0);

    // Live Redacted Logs
    card_frame(p).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Redacted Diagnostic Logs").strong().size(12.5));
            for lvl in ["ALL", "ERROR", "WARN", "INFO", "DEBUG"] {
                ui.selectable_value(&mut state.log_level_filter, lvl.into(), lvl);
            }
            ui.add(
                egui::TextEdit::singleline(&mut state.log_search)
                    .desired_width(150.0)
                    .hint_text("Search logs..."),
            );
            if ui.small_button("Copy All").clicked() {
                match write_clipboard_text(&core.logger.export_text()) {
                    Ok(()) => core.notify("Copied redacted logs to clipboard.", ToastKind::Success),
                    Err(e) => core.notify(e.to_string(), ToastKind::Error),
                }
            }
            if ui.small_button("Clear").clicked() {
                core.logger.clear();
                core.notify("Cleared in-memory logs.", ToastKind::Info);
            }
        });

        let entries = core.logger.list(200, Some(&state.log_level_filter));
        let q = state.log_search.trim().to_ascii_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("diag_logs_scroll")
            .max_height(220.0)
            .show(ui, |ui| {
                for entry in entries {
                    if !q.is_empty()
                        && !entry.message.to_ascii_lowercase().contains(&q)
                        && !entry.module.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let col = match entry.level.as_str() {
                        "ERROR" => p.danger,
                        "WARN" => p.warning,
                        _ => p.text_secondary,
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "{} [{}] [{}] {}",
                            entry.timestamp.format("%H:%M:%S"),
                            entry.level,
                            entry.module,
                            entry.message
                        ))
                        .monospace()
                        .size(11.0)
                        .color(col),
                    );
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_comma_hints_and_optional_budget_caps_cleanly() {
        assert_eq!(
            parse_comma_list(" sudo, ubuntu , SUDO , , wsl "),
            vec!["sudo".to_string(), "ubuntu".to_string(), "wsl".to_string()]
        );
        assert_eq!(parse_optional_positive_f64("   ").unwrap(), None);
        assert_eq!(parse_optional_positive_f64("0.75").unwrap(), Some(0.75));
        assert!(parse_optional_positive_f64("-1.0").is_err());
        assert!(parse_optional_positive_f64("0").is_err());
        assert!(parse_optional_positive_f64("abc").is_err());
    }
}
