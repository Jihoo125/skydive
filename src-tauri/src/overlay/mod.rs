use crate::models::AppearanceSettings;
use crate::perception::capture::MonitorInfo;
use crate::perception::privacy_blur::SensitiveRegion;
use crate::perception::uia::UiElementNode;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlayElementBox {
    pub id: String,
    pub label: String,
    pub control_type: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_target: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OverlayUpdatePayload {
    pub active: bool,
    pub status_text: String,
    pub origin_x: i32,
    pub origin_y: i32,
    pub target_x: Option<i32>,
    pub target_y: Option<i32>,
    pub target_label: Option<String>,
    pub show_elements: bool,
    pub show_cursor_annotations: bool,
    pub blur_sensitive_regions: bool,
    pub sensitive_regions: Vec<SensitiveRegion>,
    pub elements: Vec<OverlayElementBox>,
    pub ripple_nonce: u64,
    #[serde(default)]
    pub step_number: u32,
    #[serde(default)]
    pub max_steps: u32,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub queued_count: usize,
}

/// Synchronizes the transparent click-through desktop overlay window and broadcasts visual state.
pub fn update_overlay(
    app: &AppHandle,
    appearance: &AppearanceSettings,
    monitor: Option<&MonitorInfo>,
    payload: OverlayUpdatePayload,
) {
    // Always broadcast to both main preview and overlay window
    let _ = app.emit("overlay://update", &payload);

    let show = appearance.show_desktop_overlay && payload.active;
    let mon = monitor.cloned();
    let app_handle = app.clone();

    let _ = app.run_on_main_thread(move || {
        let Some(win) = app_handle.get_webview_window("overlay") else {
            return;
        };
        if !show {
            let _ = win.hide();
            return;
        }
        if let Some(m) = mon {
            let _ = win.set_position(PhysicalPosition::new(m.x, m.y));
            let _ = win.set_size(PhysicalSize::new(m.width, m.height));
        }
        let _ = win.set_ignore_cursor_events(true);
        let _ = win.show();
    });
}

pub fn hide_overlay(app: &AppHandle) {
    let payload = OverlayUpdatePayload {
        active: false,
        ..Default::default()
    };
    let _ = app.emit("overlay://update", &payload);
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("overlay") {
            let _ = win.hide();
        }
    });
}

pub fn build_overlay_elements(
    nodes: &[UiElementNode],
    target_id: Option<&str>,
) -> Vec<OverlayElementBox> {
    nodes
        .iter()
        .take(60)
        .map(|n| OverlayElementBox {
            id: n.id.clone(),
            label: if n.name.is_empty() {
                n.control_type.clone()
            } else {
                n.name.clone()
            },
            control_type: n.control_type.clone(),
            x: n.x,
            y: n.y,
            width: n.width,
            height: n.height,
            is_target: target_id.map(|t| t == n.id).unwrap_or(false),
        })
        .collect()
}
