use crate::agent::{AgentStateSnapshot, AgentStatus};
use crate::cli::pilot_rank_for_completed;
use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::models::{TaskCheckpointRecord, TaskEventRecord, TaskSessionRecord};
use crate::safety::{ApprovalDecision, RiskLevel};
use eframe::egui;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityTab {
    Live,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineFilter {
    All,
    Actions,
    Reasoning,
    Errors,
}

pub enum ActivityPanelEvent {
    ResolveApproval { id: String, decision: ApprovalDecision },
    ReplyQuestion { text: String, is_sensitive: bool },
    ReplyWithVault(String),
    RetryTask(String),
    CopyVisibleTimeline(String),
    SelectHistorySession(String),
    RerunSession(String),
    DeleteSession(String),
    ExportSessionMarkdown(String),
}

pub struct ActivityPanelState {
    pub active_tab: ActivityTab,
    pub timeline_filter: TimelineFilter,
    pub timeline_search: String,
    pub show_approval_payload: bool,
    pub reply_input: String,
    pub history_search: String,
    pub selected_history_id: Option<String>,
    pub history_events: Vec<TaskEventRecord>,
    pub history_checkpoints: Vec<TaskCheckpointRecord>,
}

impl Default for ActivityPanelState {
    fn default() -> Self {
        Self {
            active_tab: ActivityTab::Live,
            timeline_filter: TimelineFilter::All,
            timeline_search: String::new(),
            show_approval_payload: false,
            reply_input: String::new(),
            history_search: String::new(),
            selected_history_id: None,
            history_events: Vec::new(),
            history_checkpoints: Vec::new(),
        }
    }
}

/// Pure filter predicate for live timeline events.
pub fn matches_timeline_filter(
    ev: &TaskEventRecord,
    filter: TimelineFilter,
    query: &str,
) -> bool {
    let kind_ok = match filter {
        TimelineFilter::All => true,
        TimelineFilter::Actions => ev.kind == "action" || ev.kind == "approval",
        TimelineFilter::Reasoning => ev.kind == "reasoning" || ev.kind == "plan",
        TimelineFilter::Errors => ev.kind == "error" || ev.kind == "warning",
    };
    if !kind_ok {
        return false;
    }
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    ev.title.to_ascii_lowercase().contains(&q)
        || ev.detail.to_ascii_lowercase().contains(&q)
        || ev.kind.to_ascii_lowercase().contains(&q)
}

pub fn render_activity_panel(
    ui: &mut egui::Ui,
    p: FluentPalette,
    panel: &mut ActivityPanelState,
    snapshot: &AgentStateSnapshot,
    events: &VecDeque<TaskEventRecord>,
    stream_buffer: &str,
    sessions: &[TaskSessionRecord],
    privacy_blur: bool,
) -> Vec<ActivityPanelEvent> {
    let mut actions = Vec::new();

    card_frame(p).show(ui, |ui| {
        // Tab header
        ui.horizontal(|ui| {
            ui.selectable_value(&mut panel.active_tab, ActivityTab::Live, "Live Activity");
            ui.selectable_value(
                &mut panel.active_tab,
                ActivityTab::History,
                format!("History ({})", sessions.len()),
            );
            if snapshot.metrics.estimated_cost_usd > 0.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    badge_ui(
                        ui,
                        &format!("Est. Spend ${:.4}", snapshot.metrics.estimated_cost_usd),
                        p.success,
                    );
                });
            }
        });
        ui.separator();

        match panel.active_tab {
            ActivityTab::Live => {
                // 1. Confirmation Gate Card (highest priority)
                if let Some(appr) = &snapshot.pending_approval {
                    let risk_color = match appr.risk_level {
                        RiskLevel::High | RiskLevel::Blocked => p.danger,
                        RiskLevel::Medium => p.warning,
                        _ => p.accent,
                    };
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .stroke(egui::Stroke::new(1.5_f32, risk_color))
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Confirmation Required")
                                        .strong()
                                        .color(risk_color),
                                );
                                badge_ui(ui, &format!("Risk: {:?}", appr.risk_level), risk_color);
                            });
                            ui.label(egui::RichText::new(&appr.action_label).strong());
                            for r in &appr.reasons {
                                ui.label(
                                    egui::RichText::new(format!("• {}", r))
                                        .size(11.5)
                                        .color(p.text_secondary),
                                );
                            }
                            if ui
                                .small_button(if panel.show_approval_payload {
                                    "Hide Action Payload"
                                } else {
                                    "Inspect Action Payload"
                                })
                                .clicked()
                            {
                                panel.show_approval_payload = !panel.show_approval_payload;
                            }
                            if panel.show_approval_payload {
                                ui.code(&appr.action_detail);
                            }
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Approve")
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        )
                                        .fill(p.accent),
                                    )
                                    .clicked()
                                {
                                    actions.push(ActivityPanelEvent::ResolveApproval {
                                        id: appr.id.clone(),
                                        decision: ApprovalDecision::Approve,
                                    });
                                }
                                if appr.can_trust_window_for_session
                                    && ui.button("Trust Window (Session)").clicked()
                                {
                                    actions.push(ActivityPanelEvent::ResolveApproval {
                                        id: appr.id.clone(),
                                        decision: ApprovalDecision::ApproveForSession,
                                    });
                                }
                                if ui.button("Approve & Pause").clicked() {
                                    actions.push(ActivityPanelEvent::ResolveApproval {
                                        id: appr.id.clone(),
                                        decision: ApprovalDecision::ApproveAndPause,
                                    });
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Deny")
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        )
                                        .fill(p.danger),
                                    )
                                    .clicked()
                                {
                                    actions.push(ActivityPanelEvent::ResolveApproval {
                                        id: appr.id.clone(),
                                        decision: ApprovalDecision::Deny {
                                            reason: Some("Denied by user".into()),
                                        },
                                    });
                                }
                            });
                        });
                    ui.add_space(6.0);
                }

                // 2. Agent Clarification / Vault Fill Card
                if let Some(q) = &snapshot.pending_question {
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .stroke(egui::Stroke::new(1.5_f32, p.purple))
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("Agent Needs Input")
                                    .strong()
                                    .color(p.purple),
                            );
                            ui.label(&q.question);
                            if !q.suggested_vault_entries.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    for v in &q.suggested_vault_entries {
                                        if ui
                                            .button(format!("Fill from Vault: {}", v.label))
                                            .clicked()
                                        {
                                            actions.push(ActivityPanelEvent::ReplyWithVault(
                                                v.id.clone(),
                                            ));
                                        }
                                    }
                                });
                            }
                            if !q.options.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    for opt in &q.options {
                                        if ui.small_button(opt).clicked() {
                                            actions.push(ActivityPanelEvent::ReplyQuestion {
                                                text: opt.clone(),
                                                is_sensitive: q.is_sensitive,
                                            });
                                        }
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                let edit = egui::TextEdit::singleline(&mut panel.reply_input)
                                    .password(q.is_sensitive)
                                    .hint_text(if q.is_sensitive {
                                        "Enter sensitive reply (masked & redacted)…"
                                    } else {
                                        "Type your reply…"
                                    });
                                let r = ui.add_sized(
                                    egui::vec2((ui.available_width() - 80.0).max(120.0), 26.0),
                                    edit,
                                );
                                let send = (r.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || ui.button("Reply").clicked();
                                if send && !panel.reply_input.trim().is_empty() {
                                    let ans = panel.reply_input.trim().to_string();
                                    panel.reply_input.clear();
                                    actions.push(ActivityPanelEvent::ReplyQuestion {
                                        text: ans,
                                        is_sensitive: q.is_sensitive,
                                    });
                                }
                            });
                        });
                    ui.add_space(6.0);
                }

                // 3. Final message or Error + Retry
                if let Some(msg) = &snapshot.final_message {
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .stroke(egui::Stroke::new(1.0_f32, p.success))
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("Result").strong().color(p.success));
                            ui.label(if privacy_blur {
                                "[Hidden while Privacy Blur Mode is active]"
                            } else {
                                msg.as_str()
                            });
                        });
                    ui.add_space(4.0);
                }

                if let Some(err) = &snapshot.error_message {
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .stroke(egui::Stroke::new(1.0_f32, p.danger))
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Error").strong().color(p.danger));
                                if snapshot.status == AgentStatus::Error {
                                    if let Some(instr) = &snapshot.instruction {
                                        if ui.small_button("Retry Task").clicked() {
                                            actions.push(ActivityPanelEvent::RetryTask(
                                                instr.clone(),
                                            ));
                                        }
                                    }
                                }
                            });
                            ui.label(err);
                        });
                    ui.add_space(4.0);
                }

                // 4. Plan steps & reasoning summary
                if !snapshot.reasoning_summary.is_empty() || !snapshot.plan_steps.is_empty() {
                    if !snapshot.reasoning_summary.is_empty() {
                        ui.label(
                            egui::RichText::new(if privacy_blur {
                                "Reasoning summary hidden (Privacy Blur active)"
                            } else {
                                snapshot.reasoning_summary.as_str()
                            })
                            .size(12.0)
                            .color(p.text_secondary),
                        );
                    }
                    for (i, step) in snapshot.plan_steps.iter().take(6).enumerate() {
                        ui.label(
                            egui::RichText::new(format!("{}. {}", i + 1, step))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                    }
                    ui.add_space(4.0);
                }

                // 5. Live Stream Output
                if !stream_buffer.is_empty() && !privacy_blur {
                    egui::CollapsingHeader::new("Live Model Stream")
                        .default_open(false)
                        .show(ui, |ui| {
                            let tail: String = stream_buffer
                                .chars()
                                .rev()
                                .take(500)
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect();
                            ui.code(tail);
                        });
                }

                // 6. Filterable & Searchable Timeline
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut panel.timeline_filter, TimelineFilter::All, "All");
                    ui.selectable_value(
                        &mut panel.timeline_filter,
                        TimelineFilter::Actions,
                        "Actions",
                    );
                    ui.selectable_value(
                        &mut panel.timeline_filter,
                        TimelineFilter::Reasoning,
                        "Reasoning",
                    );
                    ui.selectable_value(
                        &mut panel.timeline_filter,
                        TimelineFilter::Errors,
                        "Warnings & Errors",
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.timeline_search)
                            .desired_width(130.0)
                            .hint_text("Filter timeline…"),
                    );
                });

                let filtered: Vec<&TaskEventRecord> = events
                    .iter()
                    .filter(|ev| {
                        matches_timeline_filter(ev, panel.timeline_filter, &panel.timeline_search)
                    })
                    .collect();

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} event(s)", filtered.len()))
                            .size(11.0)
                            .color(p.text_muted),
                    );
                    if !filtered.is_empty() && ui.small_button("Copy Visible").clicked() {
                        let dump = filtered
                            .iter()
                            .map(|ev| {
                                format!(
                                    "[{}] [{}] {} — {}",
                                    ev.timestamp.format("%H:%M:%S"),
                                    ev.kind.to_ascii_uppercase(),
                                    ev.title,
                                    ev.detail
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        actions.push(ActivityPanelEvent::CopyVisibleTimeline(dump));
                    }
                });

                egui::ScrollArea::vertical()
                    .id_salt("live_events_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                egui::RichText::new("No live activity events yet.")
                                    .color(p.text_muted)
                                    .size(12.0),
                            );
                        } else {
                            for ev in filtered.iter().rev() {
                                let kcol = match ev.kind.as_str() {
                                    "error" => p.danger,
                                    "warning" | "approval" => p.warning,
                                    "completed" => p.success,
                                    "action" => p.accent,
                                    _ => p.text_secondary,
                                };
                                egui::Frame::none()
                                    .fill(p.bg_input)
                                    .rounding(egui::Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(ev.timestamp.format("%H:%M:%S").to_string())
                                                    .size(10.5)
                                                    .color(p.text_muted),
                                            );
                                            badge_ui(ui, &ev.kind.to_ascii_uppercase(), kcol);
                                            ui.label(egui::RichText::new(&ev.title).strong().size(12.0));
                                        });
                                        if !ev.detail.is_empty() {
                                            ui.label(
                                                egui::RichText::new(if privacy_blur {
                                                    "[redacted in Privacy Blur mode]"
                                                } else {
                                                    ev.detail.as_str()
                                                })
                                                .size(11.5)
                                                .color(p.text_secondary),
                                            );
                                        }
                                    });
                                ui.add_space(3.0);
                            }
                        }
                    });
            }
            ActivityTab::History => {
                // Pilot Rank analytics banner
                let completed = sessions.iter().filter(|s| s.status == "completed").count();
                let total_steps: u64 = sessions.iter().map(|s| s.step_count as u64).sum();
                let rate = if sessions.is_empty() {
                    0.0
                } else {
                    (completed as f64 / sessions.len() as f64) * 100.0
                };
                let (rank, next_at) = pilot_rank_for_completed(completed);

                egui::Frame::none()
                    .fill(p.bg_input)
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            badge_ui(ui, rank, p.purple);
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} runs • {:.0}% success • {} steps{}",
                                    sessions.len(),
                                    rate,
                                    total_steps,
                                    next_at
                                        .map(|g| format!(" • {}/{} to next rank", completed, g))
                                        .unwrap_or_else(|| " • MAX RANK".into())
                                ))
                                .size(11.5)
                                .color(p.text_secondary),
                            );
                        });
                    });

                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut panel.history_search)
                        .desired_width(ui.available_width())
                        .hint_text("Search task history…"),
                );
                ui.add_space(4.0);

                let q = panel.history_search.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("history_sessions_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for s in sessions.iter().filter(|s| {
                            q.is_empty()
                                || s.instruction.to_ascii_lowercase().contains(&q)
                                || s.model_id
                                    .as_deref()
                                    .unwrap_or("")
                                    .to_ascii_lowercase()
                                    .contains(&q)
                        }) {
                            let is_sel = panel.selected_history_id.as_deref() == Some(s.id.as_str());
                            let scol = match s.status.as_str() {
                                "completed" => p.success,
                                "error" => p.danger,
                                _ => p.warning,
                            };
                            egui::Frame::none()
                                .fill(p.bg_input)
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if is_sel { p.accent } else { p.border },
                                ))
                                .rounding(egui::Rounding::same(7.0))
                                .inner_margin(egui::Margin::same(8.0))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        badge_ui(ui, &s.status, scol);
                                        ui.label(egui::RichText::new(&s.instruction).strong().size(12.0));
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} • {} steps • {}",
                                                s.created_at.format("%Y-%m-%d %H:%M"),
                                                s.step_count,
                                                s.model_id.as_deref().unwrap_or("-")
                                            ))
                                            .size(11.0)
                                            .color(p.text_muted),
                                        );
                                        if ui.small_button(if is_sel { "Hide" } else { "Inspect" }).clicked() {
                                            if is_sel {
                                                panel.selected_history_id = None;
                                            } else {
                                                actions.push(ActivityPanelEvent::SelectHistorySession(
                                                    s.id.clone(),
                                                ));
                                            }
                                        }
                                        if ui.small_button("Re-run").clicked() {
                                            actions.push(ActivityPanelEvent::RerunSession(
                                                s.instruction.clone(),
                                            ));
                                        }
                                        if ui.small_button("Export MD").clicked() {
                                            actions.push(ActivityPanelEvent::ExportSessionMarkdown(
                                                s.id.clone(),
                                            ));
                                        }
                                        if ui.small_button("Delete").clicked() {
                                            actions.push(ActivityPanelEvent::DeleteSession(
                                                s.id.clone(),
                                            ));
                                        }
                                    });

                                    if is_sel {
                                        ui.separator();
                                        if !panel.history_checkpoints.is_empty() {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Step Checkpoints ({})",
                                                    panel.history_checkpoints.len()
                                                ))
                                                .strong()
                                                .size(11.5),
                                            );
                                            for cp in &panel.history_checkpoints {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "Step {} | {} tok | ${:.4} | {} — {}",
                                                        cp.step_number,
                                                        cp.total_tokens,
                                                        cp.estimated_cost_usd,
                                                        cp.active_window.as_deref().unwrap_or("-"),
                                                        cp.reasoning_summary
                                                    ))
                                                    .size(11.0)
                                                    .color(p.text_secondary),
                                                );
                                            }
                                        }
                                        for ev in panel.history_events.iter().take(25) {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} [{}] {} — {}",
                                                    ev.timestamp.format("%H:%M:%S"),
                                                    ev.kind.to_ascii_uppercase(),
                                                    ev.title,
                                                    ev.detail
                                                ))
                                                .size(11.0)
                                                .color(p.text_muted),
                                            );
                                        }
                                    }
                                });
                            ui.add_space(4.0);
                        }
                    });
            }
        }
    });

    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn filters_timeline_events_by_category_and_keyword() {
        let ev = TaskEventRecord {
            id: "1".into(),
            session_id: "s".into(),
            kind: "action".into(),
            title: "Click Notepad".into(),
            detail: "Invoked menu button".into(),
            risk_level: None,
            timestamp: Utc::now(),
        };
        assert!(matches_timeline_filter(&ev, TimelineFilter::All, ""));
        assert!(matches_timeline_filter(&ev, TimelineFilter::Actions, "notepad"));
        assert!(!matches_timeline_filter(&ev, TimelineFilter::Errors, ""));
        assert!(!matches_timeline_filter(&ev, TimelineFilter::Actions, "chrome"));
    }
}
