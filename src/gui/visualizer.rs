use crate::gui::theme::{badge_ui, card_frame, FluentPalette};
use crate::models::AppSettings;
use crate::overlay::OverlayUpdatePayload;
use crate::perception::capture::MonitorInfo;
use crate::perception::uia::UiElementNode;
use crate::perception::DesktopObservation;
use base64::Engine;
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, Stroke, TextureHandle, TextureOptions};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualizerTab {
    Preview,
    Elements,
    Ocr,
    Windows,
}

pub enum VisualizerEvent {
    CaptureNow { include_ocr: bool },
    SelectMonitor(Option<String>, bool),
    InsertPromptSnippet(String),
    CopyOcrText(String),
    ToggleHighlightUi(bool),
}

pub struct VisualizerState {
    pub active_tab: VisualizerTab,
    pub selected_frame_idx: Option<usize>, // None = Live
    pub element_filter: String,
    pub window_filter: String,
    pub capturing: bool,
    texture: Option<TextureHandle>,
    texture_key: String,
}

impl Default for VisualizerState {
    fn default() -> Self {
        Self {
            active_tab: VisualizerTab::Preview,
            selected_frame_idx: None,
            element_filter: String::new(),
            window_filter: String::new(),
            capturing: false,
            texture: None,
            texture_key: String::new(),
        }
    }
}

/// Decodes a base64 PNG/JPEG screenshot frame into an `egui::ColorImage` in pure Rust.
pub fn decode_frame_to_color_image(base64_data: &str) -> Result<ColorImage, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64_data)
        .map_err(|e| format!("Invalid screenshot base64: {}", e))?;
    let dyn_img = image::load_from_memory(&bytes)
        .map_err(|e| format!("Failed decoding screenshot image: {}", e))?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Maps a normalized `[0.0..1.0]` click inside the preview rectangle back to physical desktop coordinates.
pub fn preview_click_to_desktop_coords(
    norm_x: f32,
    norm_y: f32,
    origin_x: i32,
    origin_y: i32,
    physical_width: u32,
    physical_height: u32,
) -> (i32, i32) {
    let nx = norm_x.clamp(0.0, 1.0);
    let ny = norm_y.clamp(0.0, 1.0);
    let dx = origin_x + (nx * physical_width as f32).round() as i32;
    let dy = origin_y + (ny * physical_height as f32).round() as i32;
    (dx, dy)
}

pub fn filter_ui_elements<'a>(
    elements: &'a [UiElementNode],
    query: &str,
) -> Vec<&'a UiElementNode> {
    let q = query.trim().to_ascii_lowercase();
    elements
        .iter()
        .filter(|el| {
            q.is_empty()
                || el.name.to_ascii_lowercase().contains(&q)
                || el.control_type.to_ascii_lowercase().contains(&q)
                || el.id.to_ascii_lowercase().contains(&q)
                || el.automation_id.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

pub fn render_desktop_visualizer(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    p: FluentPalette,
    vis: &mut VisualizerState,
    latest_obs: Option<&DesktopObservation>,
    history: &VecDeque<DesktopObservation>,
    overlay: Option<&OverlayUpdatePayload>,
    monitors: &[MonitorInfo],
    settings: &AppSettings,
) -> Vec<VisualizerEvent> {
    let mut actions = Vec::new();
    let active_obs: Option<&DesktopObservation> = match vis.selected_frame_idx {
        Some(idx) => history.get(idx).or(latest_obs),
        None => latest_obs,
    };

    card_frame(p).show(ui, |ui| {
        // Header controls row
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Desktop Perception").strong().size(13.5));

            if ui
                .add_enabled(!vis.capturing, egui::Button::new("Capture"))
                .clicked()
            {
                actions.push(VisualizerEvent::CaptureNow { include_ocr: false });
            }
            if ui
                .add_enabled(!vis.capturing, egui::Button::new("Capture + OCR"))
                .clicked()
            {
                actions.push(VisualizerEvent::CaptureNow { include_ocr: true });
            }

            // Monitor selector
            let cur_mon_label = if settings.capture.capture_all_monitors {
                "All Monitors".to_string()
            } else if let Some(mid) = &settings.capture.target_monitor_id {
                monitors
                    .iter()
                    .find(|m| &m.id == mid)
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| "Selected Monitor".into())
            } else {
                "Primary Display".into()
            };

            egui::ComboBox::from_id_salt("vis_monitor_select")
                .selected_text(cur_mon_label)
                .width(135.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(
                            !settings.capture.capture_all_monitors
                                && settings.capture.target_monitor_id.is_none(),
                            "Primary Display",
                        )
                        .clicked()
                    {
                        actions.push(VisualizerEvent::SelectMonitor(None, false));
                    }
                    if ui
                        .selectable_label(settings.capture.capture_all_monitors, "All Monitors")
                        .clicked()
                    {
                        actions.push(VisualizerEvent::SelectMonitor(None, true));
                    }
                    for m in monitors {
                        let sel = !settings.capture.capture_all_monitors
                            && settings.capture.target_monitor_id.as_deref() == Some(m.id.as_str());
                        if ui
                            .selectable_label(sel, format!("{} ({}×{})", m.name, m.width, m.height))
                            .clicked()
                        {
                            actions.push(VisualizerEvent::SelectMonitor(Some(m.id.clone()), false));
                        }
                    }
                });

            let mut hl = settings.appearance.highlight_ui_elements;
            if ui.checkbox(&mut hl, "UIA Boxes").changed() {
                actions.push(VisualizerEvent::ToggleHighlightUi(hl));
            }
        });

        // Sub-tabs
        ui.horizontal_wrapped(|ui| {
            let elem_cnt = active_obs.map(|o| o.ui_elements.len()).unwrap_or(0);
            let win_cnt = active_obs.map(|o| o.visible_windows.len()).unwrap_or(0);
            ui.selectable_value(&mut vis.active_tab, VisualizerTab::Preview, "Preview");
            ui.selectable_value(
                &mut vis.active_tab,
                VisualizerTab::Elements,
                format!("UI Elements ({})", elem_cnt),
            );
            ui.selectable_value(&mut vis.active_tab, VisualizerTab::Ocr, "OCR Text");
            ui.selectable_value(
                &mut vis.active_tab,
                VisualizerTab::Windows,
                format!("Windows ({})", win_cnt),
            );

            if let Some(obs) = active_obs {
                if obs.som_annotated_count > 0 {
                    badge_ui(ui, &format!("SoM: {}", obs.som_annotated_count), p.purple);
                }
                if !obs.sensitive_regions.is_empty() {
                    badge_ui(
                        ui,
                        &format!("Blurred: {}", obs.sensitive_regions.len()),
                        p.warning,
                    );
                }
            }
        });

        // Step Frame Filmstrip Scrubber
        if !history.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Frames:").size(11.0).color(p.text_muted));
                if ui
                    .selectable_label(vis.selected_frame_idx.is_none(), "Live")
                    .clicked()
                {
                    vis.selected_frame_idx = None;
                }
                for idx in 0..history.len() {
                    if ui
                        .selectable_label(vis.selected_frame_idx == Some(idx), format!("#{}", idx + 1))
                        .clicked()
                    {
                        vis.selected_frame_idx = Some(idx);
                    }
                }
            });
        }

        ui.separator();

        match vis.active_tab {
            VisualizerTab::Preview => {
                if settings.privacy.privacy_blur_mode {
                    egui::Frame::none()
                        .fill(p.bg_input)
                        .rounding(egui::Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(24.0))
                        .show(ui, |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "Privacy Blur Mode is ON — desktop preview hidden for safe screen sharing.",
                                    )
                                    .color(p.warning)
                                    .strong(),
                                );
                            });
                        });
                } else if let Some(obs) = active_obs {
                    if let Some(blocked) = &obs.blocked_window_detected {
                        ui.label(
                            egui::RichText::new(format!(
                                "Capture withheld for sensitive blocked window: {}",
                                blocked
                            ))
                            .color(p.warning),
                        );
                    } else if let Some(shot) = &obs.screenshot {
                        let key = format!(
                            "{}-{}-{}",
                            shot.captured_at.timestamp_millis(),
                            shot.encoded_width,
                            shot.byte_size
                        );
                        if vis.texture_key != key {
                            if let Ok(color_img) = decode_frame_to_color_image(&shot.base64_data) {
                                vis.texture = Some(ctx.load_texture(
                                    "skydive_desktop_preview",
                                    color_img,
                                    TextureOptions::LINEAR,
                                ));
                                vis.texture_key = key;
                            }
                        }

                        if let Some(tex) = &vis.texture {
                            let avail = ui.available_size();
                            let tex_size = tex.size_vec2();
                            let aspect = if tex_size.y > 0.0 {
                                tex_size.x / tex_size.y
                            } else {
                                16.0 / 9.0
                            };
                            let max_w = avail.x.max(240.0);
                            let max_h = (avail.y - 26.0).max(200.0);
                            let mut draw_w = max_w;
                            let mut draw_h = draw_w / aspect;
                            if draw_h > max_h {
                                draw_h = max_h;
                                draw_w = draw_h * aspect;
                            }

                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(draw_w, draw_h),
                                egui::Sense::click(),
                            );
                            let painter = ui.painter_at(rect);
                            painter.image(
                                tex.id(),
                                rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );

                            // Paint UIA element boxes when enabled
                            if settings.appearance.highlight_ui_elements
                                && shot.physical_width > 0
                                && shot.physical_height > 0
                            {
                                let sx = rect.width() / shot.physical_width as f32;
                                let sy = rect.height() / shot.physical_height as f32;
                                let box_col = Color32::from_rgba_unmultiplied(59, 130, 246, 130);
                                for el in obs.ui_elements.iter().take(45) {
                                    let lx = rect.min.x + (el.x - shot.origin_x) as f32 * sx;
                                    let ly = rect.min.y + (el.y - shot.origin_y) as f32 * sy;
                                    let rw = (el.width as f32 * sx).max(2.0);
                                    let rh = (el.height as f32 * sy).max(2.0);
                                    let er = Rect::from_min_size(Pos2::new(lx, ly), egui::vec2(rw, rh));
                                    painter.rect_stroke(er, 2.0, Stroke::new(1.0_f32, box_col));
                                }

                                // Target crosshair overlay
                                if let Some(ov) = overlay.filter(|o| o.active) {
                                    if let (Some(tx), Some(ty)) = (ov.target_x, ov.target_y) {
                                        let px = rect.min.x + (tx - shot.origin_x) as f32 * sx;
                                        let py = rect.min.y + (ty - shot.origin_y) as f32 * sy;
                                        let center = Pos2::new(px, py);
                                        painter.circle_stroke(
                                            center,
                                            10.0,
                                            Stroke::new(2.0_f32, p.danger),
                                        );
                                        painter.line_segment(
                                            [Pos2::new(px - 14.0, py), Pos2::new(px + 14.0, py)],
                                            Stroke::new(1.5_f32, p.danger),
                                        );
                                        painter.line_segment(
                                            [Pos2::new(px, py - 14.0), Pos2::new(px, py + 14.0)],
                                            Stroke::new(1.5_f32, p.danger),
                                        );
                                    }
                                }
                            }

                            // Click-to-pick exact physical coordinates into Command Bar
                            if resp.clicked() {
                                if let Some(pos) = resp.interact_pointer_pos() {
                                    let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                                    let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                                    let (dx, dy) = preview_click_to_desktop_coords(
                                        nx,
                                        ny,
                                        shot.origin_x,
                                        shot.origin_y,
                                        shot.physical_width,
                                        shot.physical_height,
                                    );
                                    actions.push(VisualizerEvent::InsertPromptSnippet(format!(
                                        "at ({}, {})",
                                        dx, dy
                                    )));
                                }
                            }

                            ui.label(
                                egui::RichText::new(format!(
                                    "{}×{} • {} KB • Click anywhere on preview to insert coordinates",
                                    shot.physical_width,
                                    shot.physical_height,
                                    (shot.byte_size + 1023) / 1024
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            );
                        }
                    } else {
                        ui.label(
                            egui::RichText::new("No screenshot frame captured yet.")
                                .color(p.text_muted),
                        );
                    }
                } else {
                    ui.label(
                        egui::RichText::new(
                            "Click 'Capture' to inspect your desktop, detected UIA elements, and OCR text.",
                        )
                        .color(p.text_muted)
                        .size(12.0),
                    );
                }
            }
            VisualizerTab::Elements => {
                ui.add(
                    egui::TextEdit::singleline(&mut vis.element_filter)
                        .desired_width(ui.available_width())
                        .hint_text("Filter UI Automation elements by name, type, or ID…"),
                );
                egui::ScrollArea::vertical()
                    .id_salt("vis_elements_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(obs) = active_obs {
                            let matched = filter_ui_elements(&obs.ui_elements, &vis.element_filter);
                            for el in matched.into_iter().take(120) {
                                ui.horizontal_wrapped(|ui| {
                                    badge_ui(ui, &el.id, p.accent);
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "[{}] {}",
                                            el.control_type,
                                            if el.name.is_empty() {
                                                "(unnamed)"
                                            } else {
                                                el.name.as_str()
                                            }
                                        ))
                                        .size(11.5),
                                    );
                                    if ui.small_button("Insert").clicked() {
                                        actions.push(VisualizerEvent::InsertPromptSnippet(format!(
                                            "element {} (\"{}\")",
                                            el.id, el.name
                                        )));
                                    }
                                });
                            }
                        } else {
                            ui.label(egui::RichText::new("No observation yet.").color(p.text_muted));
                        }
                    });
            }
            VisualizerTab::Ocr => {
                if let Some(ocr) = active_obs.and_then(|o| o.ocr.as_ref()) {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "OCR lines: {} ({})",
                                ocr.lines.len(),
                                ocr.language.as_deref().unwrap_or("default")
                            ))
                            .size(11.5)
                            .color(p.text_secondary),
                        );
                        if !ocr.full_text.is_empty() && ui.small_button("Copy OCR Text").clicked() {
                            actions.push(VisualizerEvent::CopyOcrText(ocr.full_text.clone()));
                        }
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("vis_ocr_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label(if settings.privacy.privacy_blur_mode {
                                "[Hidden in Privacy Blur Mode]"
                            } else if ocr.full_text.is_empty() {
                                "(No OCR text detected — click 'Capture + OCR')"
                            } else {
                                ocr.full_text.as_str()
                            });
                        });
                } else {
                    ui.label(
                        egui::RichText::new("Click 'Capture + OCR' to extract on-screen text locally.")
                            .color(p.text_muted)
                            .size(12.0),
                    );
                }
            }
            VisualizerTab::Windows => {
                ui.add(
                    egui::TextEdit::singleline(&mut vis.window_filter)
                        .desired_width(ui.available_width())
                        .hint_text("Filter open windows by title or process…"),
                );
                let q = vis.window_filter.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("vis_windows_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(obs) = active_obs {
                            for w in obs.visible_windows.iter().filter(|w| {
                                q.is_empty()
                                    || w.title.to_ascii_lowercase().contains(&q)
                                    || w.process_name.to_ascii_lowercase().contains(&q)
                            }) {
                                ui.horizontal_wrapped(|ui| {
                                    if w.is_foreground {
                                        badge_ui(ui, "ACTIVE", p.success);
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} ({}) — {}×{} @({},{})",
                                            w.title, w.process_name, w.width, w.height, w.x, w.y
                                        ))
                                        .size(11.5),
                                    );
                                });
                            }
                        } else {
                            ui.label(egui::RichText::new("No observation yet.").color(p.text_muted));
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

    #[test]
    fn decodes_png_frame_and_projects_click_coordinates() {
        let png_b64 = crate::ai::generate_vision_probe_png_base64().unwrap();
        let img = decode_frame_to_color_image(&png_b64).unwrap();
        assert_eq!(img.size, [64, 64]);

        let (x, y) = preview_click_to_desktop_coords(0.5, 0.25, -1920, 0, 1920, 1080);
        assert_eq!(x, -960);
        assert_eq!(y, 270);
    }

    #[test]
    fn filters_uia_elements_by_name_and_control_type() {
        let els = vec![
            UiElementNode {
                id: "e1".into(),
                name: "Submit Form".into(),
                control_type: "Button".into(),
                automation_id: "btnSubmit".into(),
                class_name: "".into(),
                value: None,
                is_enabled: true,
                is_offscreen: false,
                is_keyboard_focusable: true,
                x: 0,
                y: 0,
                width: 80,
                height: 30,
                center_x: 40,
                center_y: 15,
            },
            UiElementNode {
                id: "e2".into(),
                name: "Search".into(),
                control_type: "Edit".into(),
                automation_id: "txtSearch".into(),
                class_name: "".into(),
                value: None,
                is_enabled: true,
                is_offscreen: false,
                is_keyboard_focusable: true,
                x: 0,
                y: 40,
                width: 200,
                height: 30,
                center_x: 100,
                center_y: 55,
            },
        ];
        assert_eq!(filter_ui_elements(&els, "button").len(), 1);
        assert_eq!(filter_ui_elements(&els, "txtsearch")[0].id, "e2");
    }
}
