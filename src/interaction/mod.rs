pub mod input_win32;

use crate::ai::parser::ProposedAction;
use crate::error::{AppError, AppResult};
use crate::perception::capture::map_image_to_desktop;
use crate::perception::uia::{try_uia_invoke_at_point, try_uia_set_value_at_point, UiElementNode};
use crate::perception::windows_info::{focus_window, perform_window_action, WindowOperation};
use crate::perception::DesktopObservation;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl MouseButton {
    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "right" => Self::Right,
            "middle" => Self::Middle,
            _ => Self::Left,
        }
    }
}

fn default_click_count() -> u8 {
    1
}

/// Validated desktop action with resolved physical desktop coordinates and optional UIA target metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResolvedAction {
    MouseMove {
        x: i32,
        y: i32,
        label: String,
    },
    Click {
        x: i32,
        y: i32,
        button: MouseButton,
        double_click: bool,
        #[serde(default = "default_click_count")]
        click_count: u8,
        target_element: Option<UiElementNode>,
        label: String,
    },
    Drag {
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
        button: MouseButton,
        label: String,
    },
    Scroll {
        x: Option<i32>,
        y: Option<i32>,
        delta_x: i32,
        delta_y: i32,
        label: String,
    },
    TypeText {
        text: String,
        press_enter: bool,
        target_element: Option<UiElementNode>,
        label: String,
    },
    ClipboardWrite {
        text: String,
        paste_immediately: bool,
        label: String,
    },
    ClipboardRead {
        label: String,
    },
    ListDirectory {
        path: String,
        label: String,
    },
    ReadTextFile {
        path: String,
        max_bytes: Option<usize>,
        label: String,
    },
    SearchInFiles {
        path: String,
        query: String,
        max_results: Option<usize>,
        label: String,
    },
    FindFiles {
        path: String,
        pattern: Option<String>,
        extension: Option<String>,
        max_results: Option<usize>,
        label: String,
    },
    FileInfo {
        path: String,
        label: String,
    },
    FileChecksum {
        path: String,
        label: String,
    },
    FileDiff {
        path_a: String,
        path_b: String,
        label: String,
    },
    WriteTextFile {
        path: String,
        content: String,
        overwrite: bool,
        label: String,
    },
    AppendTextFile {
        path: String,
        content: String,
        label: String,
    },
    CreateDirectory {
        path: String,
        label: String,
    },
    MoveOrRenamePath {
        from_path: String,
        to_path: String,
        overwrite: bool,
        label: String,
    },
    CopyFile {
        from_path: String,
        to_path: String,
        overwrite: bool,
        label: String,
    },
    ArchiveDeleteFile {
        path: String,
        label: String,
    },
    KeyPress {
        key: String,
        label: String,
    },
    Hotkey {
        keys: Vec<String>,
        label: String,
    },
    FocusWindow {
        hwnd: Option<isize>,
        title_contains: Option<String>,
        process_name: Option<String>,
        label: String,
    },
    WindowAction {
        operation: WindowOperation,
        hwnd: Option<isize>,
        title_contains: Option<String>,
        process_name: Option<String>,
        label: String,
    },
    OpenUrl {
        url: String,
        label: String,
    },
    LaunchApp {
        executable: String,
        args: Vec<String>,
        label: String,
    },
    Wait {
        duration_ms: u64,
        label: String,
    },
    WaitForChange {
        timeout_ms: u64,
        poll_interval_ms: u64,
        label: String,
    },
    AskUser {
        question: String,
        options: Vec<String>,
        label: String,
    },
}

impl ResolvedAction {
    pub fn label(&self) -> &str {
        match self {
            ResolvedAction::MouseMove { label, .. }
            | ResolvedAction::Click { label, .. }
            | ResolvedAction::Drag { label, .. }
            | ResolvedAction::Scroll { label, .. }
            | ResolvedAction::TypeText { label, .. }
            | ResolvedAction::ClipboardWrite { label, .. }
            | ResolvedAction::ClipboardRead { label, .. }
            | ResolvedAction::ListDirectory { label, .. }
            | ResolvedAction::ReadTextFile { label, .. }
            | ResolvedAction::SearchInFiles { label, .. }
            | ResolvedAction::FindFiles { label, .. }
            | ResolvedAction::FileInfo { label, .. }
            | ResolvedAction::FileChecksum { label, .. }
            | ResolvedAction::FileDiff { label, .. }
            | ResolvedAction::WriteTextFile { label, .. }
            | ResolvedAction::AppendTextFile { label, .. }
            | ResolvedAction::CreateDirectory { label, .. }
            | ResolvedAction::MoveOrRenamePath { label, .. }
            | ResolvedAction::CopyFile { label, .. }
            | ResolvedAction::ArchiveDeleteFile { label, .. }
            | ResolvedAction::KeyPress { label, .. }
            | ResolvedAction::Hotkey { label, .. }
            | ResolvedAction::FocusWindow { label, .. }
            | ResolvedAction::WindowAction { label, .. }
            | ResolvedAction::OpenUrl { label, .. }
            | ResolvedAction::LaunchApp { label, .. }
            | ResolvedAction::Wait { label, .. }
            | ResolvedAction::WaitForChange { label, .. }
            | ResolvedAction::AskUser { label, .. } => label,
        }
    }

    pub fn target_point(&self) -> Option<(i32, i32)> {
        match self {
            ResolvedAction::MouseMove { x, y, .. } => Some((*x, *y)),
            ResolvedAction::Click { x, y, .. } => Some((*x, *y)),
            ResolvedAction::Drag { to_x, to_y, .. } => Some((*to_x, *to_y)),
            ResolvedAction::Scroll {
                x: Some(x),
                y: Some(y),
                ..
            } => Some((*x, *y)),
            ResolvedAction::TypeText {
                target_element: Some(el),
                ..
            } => Some((el.center_x, el.center_y)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionExecutionReport {
    pub method: String,
    pub detail: String,
    pub target_point: Option<(i32, i32)>,
}

/// Resolves a model-proposed action into physical desktop coordinates using UIA elements first,
/// falling back to coordinate mapping from the screenshot frame.
pub fn resolve_proposed_action(
    proposed: &ProposedAction,
    obs: &DesktopObservation,
    using_vision_coords: bool,
) -> AppResult<ResolvedAction> {
    let map_xy = |x: i32, y: i32| -> (i32, i32) {
        if using_vision_coords {
            if let Some(shot) = &obs.screenshot {
                return map_image_to_desktop(shot, x, y);
            }
        }
        (x, y)
    };

    let find_element = |id: Option<&str>| -> Option<UiElementNode> {
        let id = id?.trim();
        obs.ui_elements.iter().find(|e| e.id == id).cloned()
    };

    let label = proposed.short_label();

    match proposed {
        ProposedAction::MouseMove { x, y, .. } => {
            let (dx, dy) = map_xy(*x, *y);
            Ok(ResolvedAction::MouseMove { x: dx, y: dy, label })
        }
        ProposedAction::Click {
            x,
            y,
            button,
            double_click,
            click_count,
            element_id,
            ..
        } => {
            let el = find_element(element_id.as_deref());
            let (dx, dy) = if let Some(node) = &el {
                (node.center_x, node.center_y)
            } else if let (Some(px), Some(py)) = (x, y) {
                map_xy(*px, *py)
            } else {
                return Err(AppError::InvalidInput(
                    "Click action requires either a valid element_id or (x, y) coordinates".into(),
                ));
            };
            let count = click_count
                .unwrap_or(if *double_click { 2 } else { 1 })
                .clamp(1, 3);
            Ok(ResolvedAction::Click {
                x: dx,
                y: dy,
                button: MouseButton::from_str_loose(button),
                double_click: count == 2,
                click_count: count,
                target_element: el,
                label,
            })
        }
        ProposedAction::Drag {
            from_x,
            from_y,
            to_x,
            to_y,
            button,
            ..
        } => {
            let (fx, fy) = map_xy(*from_x, *from_y);
            let (tx, ty) = map_xy(*to_x, *to_y);
            Ok(ResolvedAction::Drag {
                from_x: fx,
                from_y: fy,
                to_x: tx,
                to_y: ty,
                button: MouseButton::from_str_loose(button),
                label,
            })
        }
        ProposedAction::Scroll {
            x,
            y,
            delta_x,
            delta_y,
            ..
        } => {
            let mapped = match (x, y) {
                (Some(px), Some(py)) => {
                    let (dx, dy) = map_xy(*px, *py);
                    (Some(dx), Some(dy))
                }
                _ => (None, None),
            };
            Ok(ResolvedAction::Scroll {
                x: mapped.0,
                y: mapped.1,
                delta_x: *delta_x,
                delta_y: *delta_y,
                label,
            })
        }
        ProposedAction::TypeText {
            text,
            press_enter,
            element_id,
            ..
        } => {
            let el = find_element(element_id.as_deref());
            Ok(ResolvedAction::TypeText {
                text: text.clone(),
                press_enter: *press_enter,
                target_element: el,
                label,
            })
        }
        ProposedAction::ClipboardWrite {
            text,
            paste_immediately,
            ..
        } => Ok(ResolvedAction::ClipboardWrite {
            text: text.clone(),
            paste_immediately: *paste_immediately,
            label,
        }),
        ProposedAction::ClipboardRead { .. } => Ok(ResolvedAction::ClipboardRead { label }),
        ProposedAction::ListDirectory { path, .. } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "list_directory requires a non-empty folder path".into(),
                ));
            }
            Ok(ResolvedAction::ListDirectory {
                path: path.trim().to_string(),
                label,
            })
        }
        ProposedAction::ReadTextFile {
            path, max_bytes, ..
        } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "read_text_file requires a non-empty file path".into(),
                ));
            }
            Ok(ResolvedAction::ReadTextFile {
                path: path.trim().to_string(),
                max_bytes: *max_bytes,
                label,
            })
        }
        ProposedAction::SearchInFiles {
            path,
            query,
            max_results,
            ..
        } => {
            if path.trim().is_empty() || query.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "search_in_files requires both path and query".into(),
                ));
            }
            Ok(ResolvedAction::SearchInFiles {
                path: path.trim().to_string(),
                query: query.trim().to_string(),
                max_results: *max_results,
                label,
            })
        }
        ProposedAction::FindFiles {
            path,
            pattern,
            extension,
            max_results,
            ..
        } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "find_files requires a non-empty folder path".into(),
                ));
            }
            Ok(ResolvedAction::FindFiles {
                path: path.trim().to_string(),
                pattern: pattern.clone(),
                extension: extension.clone(),
                max_results: *max_results,
                label,
            })
        }
        ProposedAction::WriteTextFile {
            path,
            content,
            overwrite,
            ..
        } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "write_text_file requires a non-empty path".into(),
                ));
            }
            Ok(ResolvedAction::WriteTextFile {
                path: path.trim().to_string(),
                content: content.clone(),
                overwrite: *overwrite,
                label,
            })
        }
        ProposedAction::AppendTextFile { path, content, .. } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "append_text_file requires a non-empty path".into(),
                ));
            }
            Ok(ResolvedAction::AppendTextFile {
                path: path.trim().to_string(),
                content: content.clone(),
                label,
            })
        }
        ProposedAction::CreateDirectory { path, .. } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "create_directory requires a non-empty path".into(),
                ));
            }
            Ok(ResolvedAction::CreateDirectory {
                path: path.trim().to_string(),
                label,
            })
        }
        ProposedAction::MoveOrRenamePath {
            from_path,
            to_path,
            overwrite,
            ..
        } => {
            if from_path.trim().is_empty() || to_path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "move_or_rename_path requires non-empty from_path and to_path".into(),
                ));
            }
            Ok(ResolvedAction::MoveOrRenamePath {
                from_path: from_path.trim().to_string(),
                to_path: to_path.trim().to_string(),
                overwrite: *overwrite,
                label,
            })
        }
        ProposedAction::FileInfo { path, .. } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "file_info requires a non-empty path".into(),
                ));
            }
            Ok(ResolvedAction::FileInfo {
                path: path.trim().to_string(),
                label,
            })
        }
        ProposedAction::FileChecksum { path, .. } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "file_checksum requires a non-empty path".into(),
                ));
            }
            Ok(ResolvedAction::FileChecksum {
                path: path.trim().to_string(),
                label,
            })
        }
        ProposedAction::FileDiff { path_a, path_b, .. } => {
            if path_a.trim().is_empty() || path_b.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "file_diff requires non-empty path_a and path_b".into(),
                ));
            }
            Ok(ResolvedAction::FileDiff {
                path_a: path_a.trim().to_string(),
                path_b: path_b.trim().to_string(),
                label,
            })
        }
        ProposedAction::CopyFile {
            from_path,
            to_path,
            overwrite,
            ..
        } => {
            if from_path.trim().is_empty() || to_path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "copy_file requires non-empty from_path and to_path".into(),
                ));
            }
            Ok(ResolvedAction::CopyFile {
                from_path: from_path.trim().to_string(),
                to_path: to_path.trim().to_string(),
                overwrite: *overwrite,
                label,
            })
        }
        ProposedAction::ArchiveDeleteFile { path, .. } => {
            if path.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "archive_delete_file requires a non-empty file path".into(),
                ));
            }
            Ok(ResolvedAction::ArchiveDeleteFile {
                path: path.trim().to_string(),
                label,
            })
        }
        ProposedAction::KeyPress { key, .. } => {
            if input_win32::parse_virtual_key(key).is_none()
                && !(cfg!(target_os = "android") && input_win32::to_android_keycode(key).is_some())
            {
                return Err(AppError::InvalidInput(format!("Unsupported key '{}'", key)));
            }
            Ok(ResolvedAction::KeyPress {
                key: key.clone(),
                label,
            })
        }
        ProposedAction::Hotkey { keys, .. } => {
            if keys.is_empty() {
                return Err(AppError::InvalidInput("Hotkey cannot be empty".into()));
            }
            for k in keys {
                if input_win32::parse_virtual_key(k).is_none()
                    && !(cfg!(target_os = "android") && input_win32::to_android_keycode(k).is_some())
                {
                    return Err(AppError::InvalidInput(format!(
                        "Unsupported hotkey key '{}'",
                        k
                    )));
                }
            }
            Ok(ResolvedAction::Hotkey {
                keys: keys.clone(),
                label,
            })
        }
        ProposedAction::FocusWindow {
            hwnd,
            title_contains,
            process_name,
            ..
        } => Ok(ResolvedAction::FocusWindow {
            hwnd: *hwnd,
            title_contains: title_contains.clone(),
            process_name: process_name.clone(),
            label,
        }),
        ProposedAction::WindowAction {
            operation,
            hwnd,
            title_contains,
            process_name,
            ..
        } => {
            let parsed_op = WindowOperation::parse_strict(operation).ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "Unsupported window_action operation '{}'. Use maximize, minimize, restore, snap_left, snap_right, or close.",
                    operation
                ))
            })?;
            Ok(ResolvedAction::WindowAction {
                operation: parsed_op,
                hwnd: *hwnd,
                title_contains: title_contains.clone(),
                process_name: process_name.clone(),
                label,
            })
        }
        ProposedAction::OpenUrl { url, .. } => {
            let safe_url = input_win32::validate_safe_url(url)?;
            Ok(ResolvedAction::OpenUrl {
                url: safe_url,
                label,
            })
        }
        ProposedAction::LaunchApp {
            executable, args, ..
        } => {
            if executable.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "LaunchApp executable cannot be empty".into(),
                ));
            }
            Ok(ResolvedAction::LaunchApp {
                executable: executable.trim().to_string(),
                args: args.clone(),
                label,
            })
        }
        ProposedAction::Wait { duration_ms, .. } => Ok(ResolvedAction::Wait {
            duration_ms: (*duration_ms).clamp(50, 15_000),
            label,
        }),
        ProposedAction::WaitForChange {
            timeout_ms,
            poll_interval_ms,
            ..
        } => Ok(ResolvedAction::WaitForChange {
            timeout_ms: (*timeout_ms).clamp(300, 15_000),
            poll_interval_ms: (*poll_interval_ms).clamp(150, 2_000),
            label,
        }),
        ProposedAction::AskUser {
            question, options, ..
        } => Ok(ResolvedAction::AskUser {
            question: question.clone(),
            options: options.clone(),
            label,
        }),
    }
}

/// Abstract Windows interaction backend so automated tests can exercise execution safely without hijacking real OS input.
#[async_trait]
pub trait InteractionBackend: Send + Sync {
    async fn execute(
        &self,
        action: &ResolvedAction,
        smooth: bool,
        prefer_uia: bool,
        cancel: &CancellationToken,
    ) -> AppResult<ActionExecutionReport>;

    /// Returns true if the emergency corner failsafe (cursor slammed to top-left corner) is triggered.
    fn is_failsafe_triggered(&self) -> bool {
        false
    }
}

/// Real Windows desktop interaction backend preferring UI Automation patterns when safe/available
/// and falling back to Win32 `SendInput`.
pub struct Win32InteractionBackend;

#[async_trait]
impl InteractionBackend for Win32InteractionBackend {
    fn is_failsafe_triggered(&self) -> bool {
        input_win32::is_corner_failsafe_active()
    }

    async fn execute(
        &self,
        action: &ResolvedAction,
        smooth: bool,
        prefer_uia: bool,
        cancel: &CancellationToken,
    ) -> AppResult<ActionExecutionReport> {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }

        match action {
            ResolvedAction::MouseMove { x, y, .. } => {
                input_win32::move_mouse(*x, *y, smooth, cancel).await?;
                Ok(ActionExecutionReport {
                    method: "win32_sendinput".into(),
                    detail: format!("Moved cursor to ({}, {})", x, y),
                    target_point: Some((*x, *y)),
                })
            }
            ResolvedAction::Click {
                x,
                y,
                button,
                double_click,
                click_count,
                target_element,
                ..
            } => {
                let effective_count = if *click_count >= 1 {
                    (*click_count).clamp(1, 3)
                } else if *double_click {
                    2
                } else {
                    1
                };
                // Prefer semantic UIA Invoke for single left-clicks on Buttons/MenuItems/Hyperlinks
                if prefer_uia
                    && *button == MouseButton::Left
                    && effective_count == 1
                    && target_element
                        .as_ref()
                        .map(|e| {
                            matches!(
                                e.control_type.as_str(),
                                "Button" | "MenuItem" | "Hyperlink" | "CheckBox" | "RadioButton"
                            )
                        })
                        .unwrap_or(false)
                {
                    let (px, py) = (*x, *y);
                    // Glide cursor visibly even when invoking semantically so user can follow
                    let _ = input_win32::move_mouse(px, py, smooth, cancel).await;
                    let invoked = tokio::task::spawn_blocking(move || try_uia_invoke_at_point(px, py))
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or(false);
                    if invoked {
                        return Ok(ActionExecutionReport {
                            method: "uia_invoke".into(),
                            detail: format!("Invoked UIA element at ({}, {})", px, py),
                            target_point: Some((px, py)),
                        });
                    }
                }

                input_win32::click_mouse(*x, *y, *button, effective_count, smooth, cancel).await?;
                let verb = match effective_count {
                    3 => "Triple-clicked",
                    2 => "Double-clicked",
                    _ => "Clicked",
                };
                Ok(ActionExecutionReport {
                    method: "win32_sendinput".into(),
                    detail: format!("{} {:?} at ({}, {})", verb, button, x, y),
                    target_point: Some((*x, *y)),
                })
            }
            ResolvedAction::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
                button,
                ..
            } => {
                input_win32::drag_mouse(*from_x, *from_y, *to_x, *to_y, *button, smooth, cancel)
                    .await?;
                Ok(ActionExecutionReport {
                    method: "win32_sendinput".into(),
                    detail: format!("Dragged from ({}, {}) to ({}, {})", from_x, from_y, to_x, to_y),
                    target_point: Some((*to_x, *to_y)),
                })
            }
            ResolvedAction::Scroll {
                x,
                y,
                delta_x,
                delta_y,
                ..
            } => {
                input_win32::scroll_mouse(*x, *y, *delta_x, *delta_y, smooth, cancel).await?;
                Ok(ActionExecutionReport {
                    method: "win32_sendinput".into(),
                    detail: format!("Scrolled dx={}, dy={}", delta_x, delta_y),
                    target_point: x.zip(*y),
                })
            }
            ResolvedAction::TypeText {
                text,
                press_enter,
                target_element,
                ..
            } => {
                if let Some(el) = target_element {
                    if prefer_uia && el.control_type == "Edit" {
                        let (px, py) = (el.center_x, el.center_y);
                        let value_text = text.clone();
                        let set_ok = tokio::task::spawn_blocking(move || {
                            try_uia_set_value_at_point(px, py, &value_text)
                        })
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or(false);
                        if set_ok {
                            if *press_enter {
                                input_win32::press_key("Enter", cancel).await?;
                            }
                            return Ok(ActionExecutionReport {
                                method: "uia_value_pattern".into(),
                                detail: format!("Set text via UIA on '{}'", el.name),
                                target_point: Some((px, py)),
                            });
                        }
                    }
                    // Otherwise focus the target control by clicking it first
                    input_win32::click_mouse(
                        el.center_x,
                        el.center_y,
                        MouseButton::Left,
                        1,
                        smooth,
                        cancel,
                    )
                    .await?;
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(AppError::Cancelled),
                        _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                    }
                }

                input_win32::type_text(text, *press_enter, cancel).await?;
                Ok(ActionExecutionReport {
                    method: "win32_unicode_input".into(),
                    detail: format!("Typed {} character(s)", text.chars().count()),
                    target_point: target_element.as_ref().map(|e| (e.center_x, e.center_y)),
                })
            }
            ResolvedAction::ClipboardWrite {
                text,
                paste_immediately,
                ..
            } => {
                let payload = text.clone();
                tokio::task::spawn_blocking(move || input_win32::write_clipboard_text(&payload))
                    .await
                    .map_err(|e| AppError::Interaction(e.to_string()))??;
                if *paste_immediately {
                    let mod_key = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
                    let keys = vec![mod_key.to_string(), "V".to_string()];
                    input_win32::send_hotkey(&keys, cancel).await?;
                }
                Ok(ActionExecutionReport {
                    method: "win32_clipboard".into(),
                    detail: if *paste_immediately {
                        format!("Copied and pasted {} character(s)", text.chars().count())
                    } else {
                        format!("Copied {} character(s) to clipboard", text.chars().count())
                    },
                    target_point: None,
                })
            }
            ResolvedAction::ClipboardRead { .. } => {
                let text = tokio::task::spawn_blocking(input_win32::read_clipboard_text)
                    .await
                    .map_err(|e| AppError::Interaction(e.to_string()))??;
                let safe_preview: String = crate::logging::redact_secrets(&text)
                    .chars()
                    .take(1500)
                    .collect();
                Ok(ActionExecutionReport {
                    method: "win32_clipboard_read".into(),
                    detail: if safe_preview.is_empty() {
                        "Clipboard is empty".into()
                    } else {
                        format!("Clipboard text: {}", safe_preview)
                    },
                    target_point: None,
                })
            }
            ResolvedAction::ListDirectory { path, .. } => {
                let target = path.clone();
                let listing = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_list_directory(&target, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: listing,
                    target_point: None,
                })
            }
            ResolvedAction::ReadTextFile {
                path, max_bytes, ..
            } => {
                let target = path.clone();
                let cap = *max_bytes;
                let content = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_read_text_file(&target, cap, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: content,
                    target_point: None,
                })
            }
            ResolvedAction::SearchInFiles {
                path,
                query,
                max_results,
                ..
            } => {
                let target = path.clone();
                let q = query.clone();
                let cap = *max_results;
                let hits = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_search_in_files(&target, &q, cap, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: hits,
                    target_point: None,
                })
            }
            ResolvedAction::WriteTextFile {
                path,
                content,
                overwrite,
                ..
            } => {
                let target = path.clone();
                let body = content.clone();
                let ov = *overwrite;
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_write_text_file(&target, &body, ov, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_write".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::AppendTextFile { path, content, .. } => {
                let target = path.clone();
                let body = content.clone();
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_append_text_file(&target, &body, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_write".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::CreateDirectory { path, .. } => {
                let target = path.clone();
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_create_directory(&target, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_write".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::FindFiles {
                path,
                pattern,
                extension,
                max_results,
                ..
            } => {
                let target = path.clone();
                let pat = pattern.clone();
                let ext = extension.clone();
                let cap = *max_results;
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_find_files(
                        &target,
                        pat.as_deref(),
                        ext.as_deref(),
                        cap,
                        &[],
                    )
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::MoveOrRenamePath {
                from_path,
                to_path,
                overwrite,
                ..
            } => {
                let f = from_path.clone();
                let t = to_path.clone();
                let ov = *overwrite;
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_move_or_rename_path(&f, &t, ov, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_write".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::FileInfo { path, .. } => {
                let target = path.clone();
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_file_info(&target, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::FileChecksum { path, .. } => {
                let target = path.clone();
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_file_checksum(&target, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::FileDiff { path_a, path_b, .. } => {
                let a = path_a.clone();
                let b = path_b.clone();
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_file_diff(&a, &b, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_read_only".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::CopyFile {
                from_path,
                to_path,
                overwrite,
                ..
            } => {
                let f = from_path.clone();
                let t = to_path.clone();
                let ov = *overwrite;
                let msg = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_copy_file(&f, &t, ov, &[])
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_write".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::ArchiveDeleteFile { path, .. } => {
                let target = path.clone();
                let bdir = crate::perception::fs_tools::default_backups_dir();
                let (msg, _) = tokio::task::spawn_blocking(move || {
                    crate::perception::fs_tools::safe_archive_delete_file(&target, &[], &bdir, None)
                })
                .await
                .map_err(|e| AppError::Perception(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "fs_write".into(),
                    detail: msg,
                    target_point: None,
                })
            }
            ResolvedAction::KeyPress { key, .. } => {
                input_win32::press_key(key, cancel).await?;
                Ok(ActionExecutionReport {
                    method: "win32_sendinput".into(),
                    detail: format!("Pressed key '{}'", key),
                    target_point: None,
                })
            }
            ResolvedAction::Hotkey { keys, .. } => {
                input_win32::send_hotkey(keys, cancel).await?;
                Ok(ActionExecutionReport {
                    method: "win32_sendinput".into(),
                    detail: format!("Sent hotkey {}", keys.join("+")),
                    target_point: None,
                })
            }
            ResolvedAction::FocusWindow {
                hwnd,
                title_contains,
                process_name,
                ..
            } => {
                let h = *hwnd;
                let t = title_contains.clone();
                let p = process_name.clone();
                let win = tokio::task::spawn_blocking(move || {
                    focus_window(h, t.as_deref(), p.as_deref())
                })
                .await
                .map_err(|e| AppError::Interaction(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "win32_focus_window".into(),
                    detail: format!("Focused window '{}' ({})", win.title, win.process_name),
                    target_point: Some((win.x + win.width / 2, win.y + win.height / 2)),
                })
            }
            ResolvedAction::WindowAction {
                operation,
                hwnd,
                title_contains,
                process_name,
                ..
            } => {
                let op = *operation;
                let h = *hwnd;
                let t = title_contains.clone();
                let p = process_name.clone();
                let win = tokio::task::spawn_blocking(move || {
                    perform_window_action(op, h, t.as_deref(), p.as_deref())
                })
                .await
                .map_err(|e| AppError::Interaction(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "win32_window_action".into(),
                    detail: format!("Performed {:?} on window '{}' ({})", op, win.title, win.process_name),
                    target_point: Some((win.x + win.width / 2, win.y + win.height / 2)),
                })
            }
            ResolvedAction::OpenUrl { url, .. } => {
                let target = url.clone();
                let opened = tokio::task::spawn_blocking(move || {
                    input_win32::open_url_in_browser(&target)
                })
                .await
                .map_err(|e| AppError::Interaction(e.to_string()))??;
                Ok(ActionExecutionReport {
                    method: "win32_shell_open_url".into(),
                    detail: format!("Opened URL '{}' in default browser", opened),
                    target_point: None,
                })
            }
            ResolvedAction::LaunchApp {
                executable, args, ..
            } => {
                let exe = executable.clone();
                let a = args.clone();
                tokio::task::spawn_blocking(move || {
                    #[cfg(target_os = "macos")]
                    {
                        if Command::new(&exe).args(&a).spawn().is_ok() {
                            return Ok(());
                        }
                        let mut cmd = Command::new("/usr/bin/open");
                        cmd.args(["-a", &exe]);
                        if !a.is_empty() {
                            cmd.arg("--args").args(&a);
                        }
                        cmd.spawn().map(|_| ()).map_err(|e| {
                            AppError::Interaction(format!("Failed to launch '{}': {}", exe, e))
                        })
                    }
                    #[cfg(target_os = "android")]
                    {
                        let trimmed = exe.trim();
                        // Component format e.g. `com.android.settings/.Settings`
                        if trimmed.contains('/') && !trimmed.contains(' ') {
                            if Command::new("/system/bin/am")
                                .args(["start", "-n", trimmed])
                                .status()
                                .map(|s| s.success())
                                .unwrap_or(false)
                            {
                                return Ok(());
                            }
                        }
                        // Package name format e.g. `com.android.chrome`
                        if trimmed.contains('.') && !trimmed.contains('/') && !trimmed.contains(' ') {
                            if Command::new("/system/bin/monkey")
                                .args(["-p", trimmed, "-c", "android.intent.category.LAUNCHER", "1"])
                                .status()
                                .map(|s| s.success())
                                .unwrap_or(false)
                            {
                                return Ok(());
                            }
                        }
                        Command::new(&exe).args(&a).spawn().map(|_| ()).map_err(|e| {
                            AppError::Interaction(format!("Failed to launch Android app '{}': {}", exe, e))
                        })
                    }
                    #[cfg(not(any(target_os = "macos", target_os = "android")))]
                    {
                        Command::new(&exe).args(&a).spawn().map(|_| ()).map_err(|e| {
                            AppError::Interaction(format!("Failed to launch '{}': {}", exe, e))
                        })
                    }
                })
                .await
                .map_err(|e| AppError::Interaction(e.to_string()))??;

                Ok(ActionExecutionReport {
                    method: "process_spawn".into(),
                    detail: format!("Launched '{}'", executable),
                    target_point: None,
                })
            }
            ResolvedAction::Wait { duration_ms, .. } => {
                tokio::select! {
                    _ = cancel.cancelled() => return Err(AppError::Cancelled),
                    _ = tokio::time::sleep(Duration::from_millis(*duration_ms)) => {}
                }
                Ok(ActionExecutionReport {
                    method: "wait".into(),
                    detail: format!("Waited {}ms", duration_ms),
                    target_point: None,
                })
            }
            ResolvedAction::WaitForChange { timeout_ms, .. } => Ok(ActionExecutionReport {
                method: "wait_for_change".into(),
                detail: format!("Waited for screen update (timeout {}ms)", timeout_ms),
                target_point: None,
            }),
            ResolvedAction::AskUser { question, .. } => Ok(ActionExecutionReport {
                method: "ask_user".into(),
                detail: question.clone(),
                target_point: None,
            }),
        }
    }
}

/// Recording mock interaction backend for safe, deterministic automated testing.
#[derive(Clone, Default)]
pub struct MockInteractionBackend {
    pub executed: Arc<Mutex<Vec<ResolvedAction>>>,
    pub failsafe_triggered: Arc<AtomicBool>,
}

impl MockInteractionBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take_executed(&self) -> Vec<ResolvedAction> {
        self.executed.lock().unwrap().clone()
    }

    pub fn set_failsafe_triggered(&self, active: bool) {
        self.failsafe_triggered.store(active, Ordering::SeqCst);
    }
}

#[async_trait]
impl InteractionBackend for MockInteractionBackend {
    fn is_failsafe_triggered(&self) -> bool {
        self.failsafe_triggered.load(Ordering::SeqCst)
    }

    async fn execute(
        &self,
        action: &ResolvedAction,
        _smooth: bool,
        _prefer_uia: bool,
        cancel: &CancellationToken,
    ) -> AppResult<ActionExecutionReport> {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        if let ResolvedAction::Wait { duration_ms, .. } = action {
            tokio::select! {
                _ = cancel.cancelled() => return Err(AppError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis((*duration_ms).min(50))) => {}
            }
        }
        self.executed.lock().unwrap().push(action.clone());
        Ok(ActionExecutionReport {
            method: "mock".into(),
            detail: format!("Mock executed: {}", action.label()),
            target_point: action.target_point(),
        })
    }
}
