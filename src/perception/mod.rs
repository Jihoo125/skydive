pub mod capture;
pub mod fs_tools;
pub mod ocr;
pub mod privacy_blur;
pub mod som;
pub mod uia;
pub mod video_stream;
pub mod windows_info;

use crate::error::AppResult;
use crate::models::{CaptureSettings, ObservationPermissions};
use crate::perception::capture::{
    capture_screen, dhash_distance, reencode_blurred_frame, CapturedFrame, MonitorInfo,
};
use crate::perception::ocr::{recognize_bgra_image, OcrOutput};
use crate::perception::privacy_blur::{
    blur_rgba_regions, detect_sensitive_regions, SensitiveRegion,
};
use crate::perception::som::annotate_som_on_rgba;
use crate::perception::uia::{inspect_foreground_uia, UiElementNode};
use crate::perception::windows_info::{get_foreground_window, list_visible_windows, WindowInfo};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Complete multi-modal snapshot of the Windows desktop state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopObservation {
    pub captured_at: DateTime<Utc>,
    pub monitors: Vec<MonitorInfo>,
    pub active_window: Option<WindowInfo>,
    pub visible_windows: Vec<WindowInfo>,
    pub screenshot: Option<CapturedFrame>,
    pub ui_elements: Vec<UiElementNode>,
    pub ocr: Option<OcrOutput>,
    #[serde(default)]
    pub sensitive_regions: Vec<SensitiveRegion>,
    #[serde(default)]
    pub som_annotated_count: usize,
    pub blocked_window_detected: Option<String>,
    pub changed_since_previous: bool,
}

/// Checks if a window title or process matches any configured sensitive/blocked pattern.
pub fn find_blocked_window_match(
    window: &WindowInfo,
    patterns: &[String],
) -> Option<String> {
    let title_l = window.title.to_ascii_lowercase();
    let proc_l = window.process_name.to_ascii_lowercase();
    for pat in patterns {
        let trimmed = pat.trim();
        if trimmed.is_empty() {
            continue;
        }
        let pat_l = trimmed.to_ascii_lowercase();
        if title_l.contains(&pat_l) || proc_l.contains(&pat_l) {
            return Some(format!("{} (matched sensitive rule '{}')", window.title, trimmed));
        }
    }
    None
}

/// Captures a complete desktop observation on a blocking worker thread so the async runtime stays responsive.
pub async fn observe_desktop(
    capture_settings: CaptureSettings,
    obs_perms: ObservationPermissions,
    max_dim_override: Option<u32>,
    previous_hash: Option<String>,
    include_ocr: bool,
) -> AppResult<DesktopObservation> {
    tokio::task::spawn_blocking(move || {
        let captured_at = Utc::now();
        let active_window = get_foreground_window();
        let visible_windows = list_visible_windows().unwrap_or_default();

        // Privacy shield: check if active window matches blocked sensitive patterns
        let blocked_match = active_window
            .as_ref()
            .and_then(|w| find_blocked_window_match(w, &obs_perms.blocked_window_patterns));

        if let Some(blocked_reason) = blocked_match {
            let monitors = capture::list_monitors().unwrap_or_default();
            return Ok(DesktopObservation {
                captured_at,
                monitors,
                active_window,
                visible_windows,
                screenshot: None,
                ui_elements: Vec::new(),
                ocr: None,
                sensitive_regions: Vec::new(),
                som_annotated_count: 0,
                blocked_window_detected: Some(blocked_reason),
                changed_since_previous: true,
            });
        }

        let (mut screenshot_bundle, monitors) = if obs_perms.allow_screen_capture {
            let (bundle, mons) = capture_screen(&capture_settings, max_dim_override)?;
            (Some(bundle), mons)
        } else {
            (None, capture::list_monitors().unwrap_or_default())
        };

        let ui_elements = if obs_perms.allow_uia_inspection {
            inspect_foreground_uia(
                capture_settings.max_uia_elements,
                capture_settings.uia_max_depth,
                obs_perms.redact_password_fields,
            )
            .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut ocr = if obs_perms.allow_ocr && include_ocr {
            if let Some(bundle) = &screenshot_bundle {
                recognize_bgra_image(
                    &bundle.ocr_bgra,
                    bundle.ocr_width,
                    bundle.ocr_height,
                    bundle.frame.origin_x,
                    bundle.frame.origin_y,
                    bundle.frame.physical_width,
                    bundle.frame.physical_height,
                    capture_settings.ocr_language.as_deref(),
                )
                .ok()
            } else {
                None
            }
        } else {
            None
        };

        let sensitive_regions = detect_sensitive_regions(&ui_elements, ocr.as_ref());

        let mut needs_reencode = false;

        // Pixel-blur detected sensitive regions directly in the captured screenshot before encoding/sending
        if obs_perms.blur_sensitive_regions_in_capture && !sensitive_regions.is_empty() {
            if let Some(bundle) = screenshot_bundle.as_mut() {
                blur_rgba_regions(
                    &mut bundle.resized_rgba,
                    bundle.frame.encoded_width,
                    bundle.frame.encoded_height,
                    bundle.frame.origin_x,
                    bundle.frame.origin_y,
                    bundle.frame.physical_width,
                    bundle.frame.physical_height,
                    &sensitive_regions,
                );
                needs_reencode = true;
            }
            // Also redact any sensitive text lines from OCR output
            if let Some(ocr_out) = ocr.as_mut() {
                for line in &mut ocr_out.lines {
                    let hits_sensitive = sensitive_regions.iter().any(|r| {
                        r.source == "ocr"
                            && line.x + line.width >= r.x
                            && line.x <= r.x + r.width
                            && line.y + line.height >= r.y
                            && line.y <= r.y + r.height
                    });
                    if hits_sensitive {
                        line.text = "[REDACTED_SENSITIVE]".into();
                    }
                }
                ocr_out.full_text = ocr_out
                    .lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }

        // Paint Set-of-Mark (SoM) visual element tags onto the frame AFTER sensitive pixel blur
        // (strictly skipping any element overlapping a sensitive region).
        let mut som_annotated_count = 0usize;
        if capture_settings.annotate_screenshots_with_som && !ui_elements.is_empty() {
            if let Some(bundle) = screenshot_bundle.as_mut() {
                som_annotated_count = annotate_som_on_rgba(
                    &mut bundle.resized_rgba,
                    bundle.frame.encoded_width,
                    bundle.frame.encoded_height,
                    bundle.frame.origin_x,
                    bundle.frame.origin_y,
                    bundle.frame.physical_width,
                    bundle.frame.physical_height,
                    &ui_elements,
                    &sensitive_regions,
                );
                if som_annotated_count > 0 {
                    needs_reencode = true;
                }
            }
        }

        if needs_reencode {
            if let Some(bundle) = screenshot_bundle.as_mut() {
                let _ = reencode_blurred_frame(bundle, &capture_settings);
            }
        }

        let screenshot = screenshot_bundle.map(|b| b.frame);
        let changed_since_previous = match (&previous_hash, &screenshot) {
            (Some(prev), Some(curr)) => dhash_distance(prev, &curr.perceptual_hash) >= 2,
            _ => true,
        };

        Ok(DesktopObservation {
            captured_at,
            monitors,
            active_window,
            visible_windows,
            screenshot,
            ui_elements,
            ocr,
            sensitive_regions,
            som_annotated_count,
            blocked_window_detected: None,
            changed_since_previous,
        })
    })
    .await
    .map_err(|e| crate::error::AppError::Perception(format!("Observation task join error: {}", e)))?
}

/// Formats desktop observation metadata, UIA elements, and OCR text for the AI model.
/// Returns `(observation_text, coordinate_space_note)`.
pub fn format_observation_for_model(
    obs: &DesktopObservation,
    using_vision: bool,
) -> (String, String) {
    let mut out = String::new();

    if let Some(win) = &obs.active_window {
        out.push_str(&format!(
            "ACTIVE WINDOW: \"{}\" (process={}, rect=[{}, {}, {}x{}])\n",
            win.title, win.process_name, win.x, win.y, win.width, win.height
        ));
    } else {
        out.push_str("ACTIVE WINDOW: <none>\n");
    }

    if !obs.visible_windows.is_empty() {
        out.push_str("OPEN WINDOWS:\n");
        for w in obs.visible_windows.iter().take(15) {
            let fg_mark = if w.is_foreground { "*" } else { " " };
            out.push_str(&format!(
                "  {} \"{}\" ({})\n",
                fg_mark, w.title, w.process_name
            ));
        }
    }

    let coord_note = if let Some(shot) = &obs.screenshot {
        if using_vision {
            out.push_str(&format!(
                "SCREENSHOT: {}x{} image representing desktop region origin=({}, {}) physical={}x{}\n",
                shot.encoded_width,
                shot.encoded_height,
                shot.origin_x,
                shot.origin_y,
                shot.physical_width,
                shot.physical_height
            ));
            format!(
                "Image pixels (0..{}, 0..{}) matching the attached screenshot. Prefer element_id when available.",
                shot.encoded_width, shot.encoded_height
            )
        } else {
            format!(
                "Physical desktop coordinates origin=({}, {}), size={}x{}. Prefer element_id when available.",
                shot.origin_x, shot.origin_y, shot.physical_width, shot.physical_height
            )
        }
    } else {
        "Physical desktop coordinates. Prefer element_id when available.".to_string()
    };

    if !obs.ui_elements.is_empty() {
        out.push_str(&format!(
            "\nUI AUTOMATION ELEMENTS ({} detected in foreground window):\n",
            obs.ui_elements.len()
        ));
        for el in obs.ui_elements.iter().take(140) {
            // Map element center into the model's coordinate space so coordinates are consistent!
            let (cx, cy) = if let Some(shot) = &obs.screenshot {
                if using_vision && shot.physical_width > 0 && shot.physical_height > 0 {
                    let sx = shot.encoded_width as f64 / shot.physical_width as f64;
                    let sy = shot.encoded_height as f64 / shot.physical_height as f64;
                    (
                        ((el.center_x - shot.origin_x) as f64 * sx).round() as i32,
                        ((el.center_y - shot.origin_y) as f64 * sy).round() as i32,
                    )
                } else {
                    (el.center_x, el.center_y)
                }
            } else {
                (el.center_x, el.center_y)
            };

            let val_part = el
                .value
                .as_deref()
                .map(|v| format!(" value=\"{}\"", v))
                .unwrap_or_default();
            let state_part = if !el.is_enabled { " [disabled]" } else { "" };
            out.push_str(&format!(
                "  [{}] {} \"{}\"{}{} @({},{})\n",
                el.id, el.control_type, el.name, val_part, state_part, cx, cy
            ));
        }
    } else {
        out.push_str("\nUI AUTOMATION ELEMENTS: <none available>\n");
    }

    if let Some(ocr) = &obs.ocr {
        if ocr.available && !ocr.lines.is_empty() {
            out.push_str("\nOCR VISIBLE TEXT:\n");
            for line in ocr.lines.iter().take(80) {
                let (cx, cy) = if let Some(shot) = &obs.screenshot {
                    if using_vision && shot.physical_width > 0 && shot.physical_height > 0 {
                        let sx = shot.encoded_width as f64 / shot.physical_width as f64;
                        let sy = shot.encoded_height as f64 / shot.physical_height as f64;
                        (
                            ((line.x + line.width / 2 - shot.origin_x) as f64 * sx).round() as i32,
                            ((line.y + line.height / 2 - shot.origin_y) as f64 * sy).round() as i32,
                        )
                    } else {
                        (line.x + line.width / 2, line.y + line.height / 2)
                    }
                } else {
                    (line.x + line.width / 2, line.y + line.height / 2)
                };
                out.push_str(&format!("  \"{}\" @({},{})\n", line.text, cx, cy));
            }
        }
    }

    (out, coord_note)
}
