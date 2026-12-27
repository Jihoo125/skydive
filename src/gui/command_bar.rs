use crate::agent::{AgentStateSnapshot, AgentStatus};
use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::models::{AppSettings, PermissionProfile};
use eframe::egui;

const SURPRISE_PROMPTS: &[&str] = &[
    "Observe the active window and summarize key items into concise bullet points.",
    "Inspect my open windows and snap the two most useful ones side by side.",
    "Check my active workspace folder for TODO or FIXME notes and list them by file.",
    "Open the browser and look up Rust egui layout best practices.",
    "Read the visible table or list in the current window and convert it to Markdown.",
    "List the files in my configured workspace root and suggest a clean folder layout.",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashAction {
    ToggleDryRun,
    ToggleStepByStep,
    TogglePrivacyBlur,
    ToggleMiniMode,
    ToggleVideoStream,
    CheckUpdates,
    EnqueueTask(String),
    ClearQueue,
    SaveMemory(String),
    ApplyProfile(PermissionProfile),
    ShowCost,
    ShowStats,
    ClearTimeline,
    ShowHelp,
}

/// Parses inline `/slash` commands entered directly in the pure-Rust Command Bar.
pub fn parse_slash_command(raw: &str) -> Option<Result<SlashAction, String>> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest = parts.next().unwrap_or("").trim();

    match cmd.as_str() {
        "/dry" | "/dryrun" => Some(Ok(SlashAction::ToggleDryRun)),
        "/step" => Some(Ok(SlashAction::ToggleStepByStep)),
        "/blur" => Some(Ok(SlashAction::TogglePrivacyBlur)),
        "/mini" => Some(Ok(SlashAction::ToggleMiniMode)),
        "/stream" | "/video" => Some(Ok(SlashAction::ToggleVideoStream)),
        "/update" | "/updates" => Some(Ok(SlashAction::CheckUpdates)),
        "/clearqueue" => Some(Ok(SlashAction::ClearQueue)),
        "/cost" => Some(Ok(SlashAction::ShowCost)),
        "/stats" => Some(Ok(SlashAction::ShowStats)),
        "/clear" => Some(Ok(SlashAction::ClearTimeline)),
        "/help" => Some(Ok(SlashAction::ShowHelp)),
        "/queue" => {
            if rest.is_empty() {
                Some(Err("Usage: /queue <task instruction>".into()))
            } else {
                Some(Ok(SlashAction::EnqueueTask(rest.to_string())))
            }
        }
        "/memory" | "/remember" => {
            if rest.is_empty() {
                Some(Err("Usage: /memory <fact to remember locally>".into()))
            } else {
                Some(Ok(SlashAction::SaveMemory(rest.to_string())))
            }
        }
        "/profile" => match PermissionProfile::parse_loose(rest) {
            Some(prof) => Some(Ok(SlashAction::ApplyProfile(prof))),
            None => Some(Err("Usage: /profile <strict|balanced|power>".into())),
        },
        other => Some(Err(format!(
            "Unknown slash command '{}'. Try /dry, /step, /blur, /mini, /stream, /update, /queue, /clearqueue, /memory, /profile, /cost, /stats, /clear, /help.",
            other
        ))),
    }
}

/// Computes `(label, severity_level)` (`0 = normal`, `1 = warning >=80%`, `2 = danger >=100%`)
/// for token or USD spend budget pills.
pub fn budget_pill_severity(used: f64, limit: Option<f64>) -> u8 {
    let Some(cap) = limit.filter(|&v| v > 0.0) else {
        return 0;
    };
    let ratio = used / cap;
    if ratio >= 1.0 {
        2
    } else if ratio >= 0.8 {
        1
    } else {
        0
    }
}

pub fn pick_next_surprise_prompt(current: &str, seed_idx: usize) -> &'static str {
    let idx = seed_idx % SURPRISE_PROMPTS.len();
    let candidate = SURPRISE_PROMPTS[idx];
    if candidate == current {
        SURPRISE_PROMPTS[(idx + 1) % SURPRISE_PROMPTS.len()]
    } else {
        candidate
    }
}

pub enum CommandBarEvent {
    Submit(String),
    InjectGuidance(String),
    Enqueue(String),
    RemoveQueued(String),
    ClearQueue,
    Pause,
    Resume,
    StepOnce,
    Stop,
    ToggleDryRun(bool),
    ToggleStepByStep(bool),
    SurpriseMe,
}

pub struct CommandBarState {
    pub instruction: String,
    pub continue_context: bool,
    pub history_recall_idx: Option<usize>,
    pub surprise_counter: usize,
}

impl Default for CommandBarState {
    fn default() -> Self {
        Self {
            instruction: String::new(),
            continue_context: false,
            history_recall_idx: None,
            surprise_counter: 0,
        }
    }
}

pub fn is_agent_busy(status: AgentStatus) -> bool {
    matches!(
        status,
        AgentStatus::Observing
            | AgentStatus::Thinking
            | AgentStatus::Executing
            | AgentStatus::Paused
            | AgentStatus::AwaitingApproval
            | AgentStatus::AwaitingUserInput
    )
}

pub fn render_command_bar(
    ui: &mut egui::Ui,
    p: FluentPalette,
    bar: &mut CommandBarState,
    snapshot: &AgentStateSnapshot,
    settings: &AppSettings,
    has_endpoint: bool,
    recent_instructions: &[String],
) -> Vec<CommandBarEvent> {
    let mut actions = Vec::new();
    let busy = is_agent_busy(snapshot.status);

    card_frame(p).show(ui, |ui| {
        // Row 1: Primary instruction input + action buttons
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 320.0).max(180.0);
            let hint = if busy {
                "Send live guidance to the running agent, or /queue another task…"
            } else {
                "Describe a Windows/Linux desktop task, or type /help for slash commands…"
            };
            let resp = ui.add_sized(
                egui::vec2(input_w, 30.0),
                egui::TextEdit::singleline(&mut bar.instruction).hint_text(hint),
            );

            // Alt+Up / Alt+Down prompt recall
            if resp.has_focus() && !recent_instructions.is_empty() {
                let alt_up = ui.input(|i| i.modifiers.alt && i.key_pressed(egui::Key::ArrowUp));
                let alt_down = ui.input(|i| i.modifiers.alt && i.key_pressed(egui::Key::ArrowDown));
                if alt_up {
                    let next = match bar.history_recall_idx {
                        None => 0,
                        Some(idx) => (idx + 1).min(recent_instructions.len() - 1),
                    };
                    bar.history_recall_idx = Some(next);
                    bar.instruction = recent_instructions[next].clone();
                } else if alt_down {
                    match bar.history_recall_idx {
                        Some(0) | None => {
                            bar.history_recall_idx = None;
                            bar.instruction.clear();
                        }
                        Some(idx) => {
                            let next = idx - 1;
                            bar.history_recall_idx = Some(next);
                            bar.instruction = recent_instructions[next].clone();
                        }
                    }
                }
            }

            let enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if busy {
                let send_guide = enter_pressed
                    || ui
                        .add_enabled(!bar.instruction.trim().is_empty(), egui::Button::new("Guide"))
                        .clicked();
                if send_guide && !bar.instruction.trim().is_empty() {
                    let txt = bar.instruction.trim().to_string();
                    if txt.starts_with('/') {
                        actions.push(CommandBarEvent::Submit(txt));
                    } else {
                        actions.push(CommandBarEvent::InjectGuidance(txt));
                    }
                    bar.instruction.clear();
                }
            } else {
                let can_run = !bar.instruction.trim().is_empty()
                    && (has_endpoint || bar.instruction.trim().starts_with('/'));
                let run_clicked = (enter_pressed && can_run)
                    || ui
                        .add_enabled(
                            can_run,
                            egui::Button::new(egui::RichText::new("Run").strong().color(egui::Color32::WHITE))
                                .fill(p.accent),
                        )
                        .clicked();
                if run_clicked {
                    let txt = bar.instruction.trim().to_string();
                    bar.instruction.clear();
                    bar.history_recall_idx = None;
                    actions.push(CommandBarEvent::Submit(txt));
                }
            }

            if ui
                .add_enabled(
                    !bar.instruction.trim().is_empty() && !bar.instruction.trim().starts_with('/'),
                    egui::Button::new("+ Queue"),
                )
                .on_hover_text("Add task to sequential Multi-Task Queue")
                .clicked()
            {
                let txt = bar.instruction.trim().to_string();
                bar.instruction.clear();
                actions.push(CommandBarEvent::Enqueue(txt));
            }

            if busy {
                if snapshot.paused {
                    if ui.button("Resume").clicked() {
                        actions.push(CommandBarEvent::Resume);
                    }
                    if ui.button("Step Once").clicked() {
                        actions.push(CommandBarEvent::StepOnce);
                    }
                } else if ui.button("Pause").clicked() {
                    actions.push(CommandBarEvent::Pause);
                }

                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Stop").strong().color(egui::Color32::WHITE))
                            .fill(p.danger),
                    )
                    .clicked()
                {
                    actions.push(CommandBarEvent::Stop);
                }
            } else if ui
                .button("Surprise")
                .on_hover_text("Roll a random desktop automation prompt idea")
                .clicked()
            {
                actions.push(CommandBarEvent::SurpriseMe);
            }
        });

        ui.add_space(4.0);

        // Row 2: Status pill, Mode toggles, Live Token & USD Spend Budget Meter
        ui.horizontal_wrapped(|ui| {
            let status_color = match snapshot.status {
                AgentStatus::Completed => p.success,
                AgentStatus::Error | AgentStatus::Cancelled => p.danger,
                AgentStatus::Paused | AgentStatus::AwaitingApproval | AgentStatus::AwaitingUserInput => p.warning,
                AgentStatus::Idle => p.text_muted,
                _ => p.accent,
            };
            badge_ui(ui, &format!("{:?}", snapshot.status), status_color);

            if snapshot.step_number > 0 {
                badge_ui(
                    ui,
                    &format!("Step {}/{}", snapshot.step_number, snapshot.max_steps),
                    p.text_secondary,
                );
            }

            // Token budget meter
            let tok_used = snapshot.metrics.total_tokens;
            let tok_cap = settings.agent.max_tokens_per_task;
            if tok_used > 0 || tok_cap.is_some() {
                let sev = budget_pill_severity(tok_used as f64, tok_cap.map(|c| c as f64));
                let col = match sev {
                    2 => p.danger,
                    1 => p.warning,
                    _ => p.text_secondary,
                };
                let label = if let Some(cap) = tok_cap {
                    let pct = ((tok_used as f64 / cap.max(1) as f64) * 100.0).round() as u64;
                    format!("{} / {} tok ({}%)", tok_used, cap, pct)
                } else {
                    format!("{} tok", tok_used)
                };
                badge_ui(ui, &label, col);
            }

            // USD spend budget meter
            let cost_used = snapshot.metrics.estimated_cost_usd;
            let cost_cap = settings.agent.max_cost_usd_per_task;
            if cost_used > 0.0 || cost_cap.is_some() {
                let sev = budget_pill_severity(cost_used, cost_cap);
                let col = match sev {
                    2 => p.danger,
                    1 => p.warning,
                    _ => p.success,
                };
                let label = if let Some(cap) = cost_cap {
                    format!("${:.4} / ${:.2}", cost_used, cap)
                } else {
                    format!("Est. ${:.4}", cost_used)
                };
                badge_ui(ui, &label, col);
            }

            ui.separator();

            let mut dry = settings.agent.dry_run_mode;
            if ui.checkbox(&mut dry, "Dry-Run").changed() {
                actions.push(CommandBarEvent::ToggleDryRun(dry));
            }
            let mut step = settings.agent.step_by_step_mode;
            if ui.checkbox(&mut step, "Step-by-Step").changed() {
                actions.push(CommandBarEvent::ToggleStepByStep(step));
            }
            ui.checkbox(&mut bar.continue_context, "Follow-up");
        });

        // Row 3: Active Multi-Task Queue chips
        if !snapshot.queued_tasks.is_empty() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                badge_ui(
                    ui,
                    &format!("Queue ({})", snapshot.queued_tasks.len()),
                    p.purple,
                );
                for q in &snapshot.queued_tasks {
                    let preview: String = q.instruction.chars().take(36).collect();
                    if ui
                        .small_button(format!("{} ×", preview))
                        .on_hover_text("Click to remove queued task")
                        .clicked()
                    {
                        actions.push(CommandBarEvent::RemoveQueued(q.id.clone()));
                    }
                }
                if ui.small_button("Clear Queue").clicked() {
                    actions.push(CommandBarEvent::ClearQueue);
                }
            });
        }
    });

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inline_slash_commands_accurately() {
        assert_eq!(parse_slash_command("open notepad"), None);
        assert_eq!(parse_slash_command("/dry"), Some(Ok(SlashAction::ToggleDryRun)));
        assert_eq!(parse_slash_command("/step"), Some(Ok(SlashAction::ToggleStepByStep)));
        assert_eq!(
            parse_slash_command("/queue Organize Downloads"),
            Some(Ok(SlashAction::EnqueueTask("Organize Downloads".into())))
        );
        assert!(parse_slash_command("/queue").unwrap().is_err());
        assert_eq!(
            parse_slash_command("/memory Prefer VS Code"),
            Some(Ok(SlashAction::SaveMemory("Prefer VS Code".into())))
        );
        assert_eq!(
            parse_slash_command("/profile power"),
            Some(Ok(SlashAction::ApplyProfile(PermissionProfile::PowerUser)))
        );
        assert!(parse_slash_command("/unknown_xyz").unwrap().is_err());
    }

    #[test]
    fn computes_budget_severity_thresholds() {
        assert_eq!(budget_pill_severity(500.0, None), 0);
        assert_eq!(budget_pill_severity(790.0, Some(1000.0)), 0);
        assert_eq!(budget_pill_severity(800.0, Some(1000.0)), 1);
        assert_eq!(budget_pill_severity(1000.0, Some(1000.0)), 2);
    }
}
