#[cfg(windows)]
use crate::error::AppError;
use crate::error::AppResult;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::collections::VecDeque;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiElementNode {
    pub id: String,
    pub name: String,
    pub control_type: String,
    pub automation_id: String,
    pub class_name: String,
    pub value: Option<String>,
    pub is_enabled: bool,
    pub is_offscreen: bool,
    pub is_keyboard_focusable: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub center_x: i32,
    pub center_y: i32,
}

#[cfg(windows)]
fn control_type_name(id: i32) -> &'static str {
    match id {
        50000 => "Button",
        50001 => "Calendar",
        50002 => "CheckBox",
        50003 => "ComboBox",
        50004 => "Edit",
        50005 => "Hyperlink",
        50006 => "Image",
        50007 => "ListItem",
        50008 => "List",
        50009 => "Menu",
        50010 => "MenuBar",
        50011 => "MenuItem",
        50012 => "ProgressBar",
        50013 => "RadioButton",
        50014 => "ScrollBar",
        50015 => "Slider",
        50016 => "Spinner",
        50017 => "StatusBar",
        50018 => "Tab",
        50019 => "TabItem",
        50020 => "Text",
        50021 => "ToolBar",
        50022 => "ToolTip",
        50023 => "Tree",
        50024 => "TreeItem",
        50025 => "Custom",
        50026 => "Group",
        50027 => "Thumb",
        50028 => "DataGrid",
        50029 => "DataItem",
        50030 => "Document",
        50031 => "SplitButton",
        50032 => "Window",
        50033 => "Pane",
        50034 => "Header",
        50035 => "HeaderItem",
        50036 => "Table",
        50037 => "TitleBar",
        50038 => "Separator",
        _ => "Control",
    }
}

#[cfg(windows)]
fn is_meaningful_element(control_type: &str, name: &str, value: Option<&str>, focusable: bool) -> bool {
    if matches!(
        control_type,
        "Button"
            | "Edit"
            | "CheckBox"
            | "RadioButton"
            | "ComboBox"
            | "Hyperlink"
            | "MenuItem"
            | "TabItem"
            | "ListItem"
            | "TreeItem"
            | "SplitButton"
            | "Slider"
            | "DataItem"
    ) {
        return true;
    }
    if focusable && (!name.is_empty() || value.is_some()) {
        return true;
    }
    if control_type == "Text" && !name.trim().is_empty() {
        return true;
    }
    false
}

#[cfg(windows)]
struct ComGuard(bool);

#[cfg(windows)]
impl ComGuard {
    fn init() -> Self {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK (0) or S_FALSE (1) means we must balance with CoUninitialize; RPC_E_CHANGED_MODE means already initialized.
        Self(hr.is_ok())
    }
}

#[cfg(windows)]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

/// Inspects the active foreground window using Windows UI Automation (breadth-first traversal).
/// Password input values are automatically redacted when `redact_passwords` is true.
#[cfg(windows)]
pub fn inspect_foreground_uia(
    max_elements: usize,
    max_depth: usize,
    redact_passwords: bool,
) -> AppResult<Vec<UiElementNode>> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern,
        UIA_ValuePatternId,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let _com = ComGuard::init();
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return Ok(Vec::new());
    }

    let automation: IUIAutomation = unsafe {
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|e| {
            AppError::Perception(format!("Failed to initialize UI Automation: {}", e.message()))
        })?
    };

    let root = unsafe {
        automation.ElementFromHandle(fg).map_err(|e| {
            AppError::Perception(format!(
                "UI Automation ElementFromHandle failed: {}",
                e.message()
            ))
        })?
    };

    let walker = unsafe {
        automation.ControlViewWalker().map_err(|e| {
            AppError::Perception(format!("UI Automation ControlViewWalker failed: {}", e.message()))
        })?
    };

    let mut results = Vec::new();
    let mut queue: VecDeque<(IUIAutomationElement, usize)> = VecDeque::new();
    queue.push_back((root, 0));

    let visit_limit = (max_elements * 6).max(600);
    let mut visited = 0usize;

    while let Some((el, depth)) = queue.pop_front() {
        if results.len() >= max_elements || visited >= visit_limit {
            break;
        }
        visited += 1;

        let rect = unsafe { el.CurrentBoundingRectangle() }.ok();
        let is_offscreen = unsafe { el.CurrentIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        if let Some(rc) = rect {
            let width = rc.right - rc.left;
            let height = rc.bottom - rc.top;
            if width > 1 && height > 1 && !is_offscreen {
                let name = unsafe { el.CurrentName() }
                    .map(|s| s.to_string().trim().to_string())
                    .unwrap_or_default();
                let ctrl_id = unsafe { el.CurrentControlType() }.map(|c| c.0).unwrap_or(0);
                let control_type = control_type_name(ctrl_id).to_string();
                let automation_id = unsafe { el.CurrentAutomationId() }
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let class_name = unsafe { el.CurrentClassName() }
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let is_enabled = unsafe { el.CurrentIsEnabled() }
                    .map(|b| b.as_bool())
                    .unwrap_or(true);
                let is_focusable = unsafe { el.CurrentIsKeyboardFocusable() }
                    .map(|b| b.as_bool())
                    .unwrap_or(false);
                let is_password = unsafe { el.CurrentIsPassword() }
                    .map(|b| b.as_bool())
                    .unwrap_or(false);

                let value: Option<String> = if is_password && redact_passwords {
                    Some("[REDACTED_PASSWORD]".to_string())
                } else {
                    unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
                        .ok()
                        .and_then(|vp| unsafe { vp.CurrentValue() }.ok())
                        .map(|v| {
                            let s = v.to_string();
                            if s.len() > 160 {
                                format!("{}...", &s.chars().take(160).collect::<String>())
                            } else {
                                s
                            }
                        })
                        .filter(|s| !s.is_empty())
                };

                if is_meaningful_element(&control_type, &name, value.as_deref(), is_focusable) {
                    let idx = results.len() + 1;
                    results.push(UiElementNode {
                        id: format!("e{}", idx),
                        name: name.chars().take(140).collect(),
                        control_type,
                        automation_id: automation_id.chars().take(80).collect(),
                        class_name: class_name.chars().take(80).collect(),
                        value,
                        is_enabled,
                        is_offscreen,
                        is_keyboard_focusable: is_focusable,
                        x: rc.left,
                        y: rc.top,
                        width,
                        height,
                        center_x: rc.left + width / 2,
                        center_y: rc.top + height / 2,
                    });
                }
            }
        }

        if depth < max_depth {
            if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&el) } {
                let mut sibling_count = 0usize;
                loop {
                    queue.push_back((child.clone(), depth + 1));
                    sibling_count += 1;
                    if sibling_count >= 120 {
                        break;
                    }
                    match unsafe { walker.GetNextSiblingElement(&child) } {
                        Ok(next) => child = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    Ok(results)
}

/// Parses Android `uiautomator dump` XML hierarchy nodes into Open Skydive `UiElementNode`s
/// with automatic password-field redaction and bounding-box center calculation.
pub fn parse_android_uiautomator_xml(
    xml: &str,
    max_elements: usize,
    redact_passwords: bool,
) -> Vec<UiElementNode> {
    let node_re = regex::Regex::new(r"<node\b([^>]+)>").expect("valid android uia node regex");
    let attr_re =
        regex::Regex::new(r#"([a-zA-Z0-9_-]+)="([^"]*)""#).expect("valid android attr regex");
    let bounds_re = regex::Regex::new(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]")
        .expect("valid android bounds regex");

    let mut out = Vec::new();
    for cap in node_re.captures_iter(xml) {
        if out.len() >= max_elements {
            break;
        }
        let attrs_raw = &cap[1];
        let mut text = String::new();
        let mut content_desc = String::new();
        let mut res_id = String::new();
        let mut class_name = String::new();
        let mut bounds = String::new();
        let mut clickable = false;
        let mut enabled = true;
        let mut focusable = false;
        let mut password = false;

        for a in attr_re.captures_iter(attrs_raw) {
            let k = &a[1];
            let v = &a[2];
            match k {
                "text" => text = v.to_string(),
                "content-desc" => content_desc = v.to_string(),
                "resource-id" => res_id = v.to_string(),
                "class" => class_name = v.to_string(),
                "bounds" => bounds = v.to_string(),
                "clickable" => clickable = v.eq_ignore_ascii_case("true"),
                "enabled" => enabled = v.eq_ignore_ascii_case("true"),
                "focusable" => focusable = v.eq_ignore_ascii_case("true"),
                "password" => password = v.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }

        let Some(bc) = bounds_re.captures(&bounds) else {
            continue;
        };
        let x1: i32 = bc[1].parse().unwrap_or(0);
        let y1: i32 = bc[2].parse().unwrap_or(0);
        let x2: i32 = bc[3].parse().unwrap_or(0);
        let y2: i32 = bc[4].parse().unwrap_or(0);
        let width = x2 - x1;
        let height = y2 - y1;
        if width <= 2 || height <= 2 {
            continue;
        }

        let short_type = class_name
            .rsplit('.')
            .next()
            .unwrap_or("View")
            .to_string();
        let name = if !content_desc.trim().is_empty() {
            content_desc.clone()
        } else if !text.trim().is_empty() && !password {
            text.clone()
        } else if !res_id.trim().is_empty() {
            res_id.rsplit('/').next().unwrap_or(&res_id).to_string()
        } else {
            String::new()
        };

        let value = if password && redact_passwords {
            Some("[REDACTED_PASSWORD]".to_string())
        } else if !text.trim().is_empty() && text != name {
            Some(text.chars().take(160).collect())
        } else {
            None
        };

        if clickable || focusable || !name.is_empty() || value.is_some() {
            let idx = out.len() + 1;
            out.push(UiElementNode {
                id: format!("e{}", idx),
                name: name.chars().take(140).collect(),
                control_type: short_type,
                automation_id: res_id.chars().take(80).collect(),
                class_name: class_name.chars().take(80).collect(),
                value,
                is_enabled: enabled,
                is_offscreen: false,
                is_keyboard_focusable: focusable,
                x: x1,
                y: y1,
                width,
                height,
                center_x: x1 + width / 2,
                center_y: y1 + height / 2,
            });
        }
    }
    out
}

#[cfg(target_os = "android")]
pub fn inspect_foreground_uia(
    max_elements: usize,
    _max_depth: usize,
    redact_passwords: bool,
) -> AppResult<Vec<UiElementNode>> {
    if let Ok(out) = std::process::Command::new("/system/bin/uiautomator")
        .args(["dump", "/dev/stdout"])
        .output()
    {
        if out.status.success() {
            let xml = String::from_utf8_lossy(&out.stdout);
            let parsed = parse_android_uiautomator_xml(&xml, max_elements, redact_passwords);
            if !parsed.is_empty() {
                return Ok(parsed);
            }
        }
    }
    Ok(Vec::new())
}

#[cfg(not(any(windows, target_os = "android")))]
pub fn inspect_foreground_uia(
    _max_elements: usize,
    _max_depth: usize,
    _redact_passwords: bool,
) -> AppResult<Vec<UiElementNode>> {
    Ok(Vec::new())
}

/// Attempts semantic UI Automation Invoke at `(x, y)`. Returns `Ok(true)` if invoked via UIA.
#[cfg(windows)]
pub fn try_uia_invoke_at_point(x: i32, y: i32) -> AppResult<bool> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, UIA_InvokePatternId,
    };

    let _com = ComGuard::init();
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| AppError::Interaction(format!("UIA init failed: {}", e.message())))?;

    let Ok(element) = (unsafe { automation.ElementFromPoint(POINT { x, y }) }) else {
        return Ok(false);
    };
    if let Ok(invoke) =
        unsafe { element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }
    {
        if unsafe { invoke.Invoke() }.is_ok() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(not(windows))]
pub fn try_uia_invoke_at_point(_x: i32, _y: i32) -> AppResult<bool> {
    Ok(false)
}

/// Attempts semantic UI Automation ValuePattern SetValue at `(x, y)`.
/// Returns `Ok(true)` if the control accepted the value directly via UIA.
#[cfg(windows)]
pub fn try_uia_set_value_at_point(x: i32, y: i32, text: &str) -> AppResult<bool> {
    use windows::core::BSTR;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationValuePattern, UIA_ValuePatternId,
    };

    let _com = ComGuard::init();
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| AppError::Interaction(format!("UIA init failed: {}", e.message())))?;

    let Ok(element) = (unsafe { automation.ElementFromPoint(POINT { x, y }) }) else {
        return Ok(false);
    };
    if let Ok(vp) =
        unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
    {
        let is_readonly = unsafe { vp.CurrentIsReadOnly() }
            .map(|b| b.as_bool())
            .unwrap_or(true);
        if !is_readonly {
            let _ = unsafe { element.SetFocus() };
            let bstr = BSTR::from(text);
            if unsafe { vp.SetValue(&bstr) }.is_ok() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(not(windows))]
pub fn try_uia_set_value_at_point(_x: i32, _y: i32, _text: &str) -> AppResult<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_android_uiautomator_xml_and_redacts_passwords() {
        let xml = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node text="Search" resource-id="com.android.chrome:id/search_box" class="android.widget.EditText" content-desc="Search or type URL" clickable="true" enabled="true" focusable="true" password="false" bounds="[40,120][1040,220]" />
  <node text="SuperSecret123" resource-id="com.example:id/pw_field" class="android.widget.EditText" content-desc="Password" clickable="true" enabled="true" focusable="true" password="true" bounds="[40,300][1040,400]" />
  <node text="Sign In" resource-id="com.example:id/submit_btn" class="android.widget.Button" content-desc="" clickable="true" enabled="true" focusable="true" password="false" bounds="[40,450][540,550]" />
</hierarchy>"#;

        let nodes = parse_android_uiautomator_xml(xml, 50, true);
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].name, "Search or type URL");
        assert_eq!(nodes[0].control_type, "EditText");
        assert_eq!((nodes[0].center_x, nodes[0].center_y), (540, 170));

        assert_eq!(nodes[1].name, "Password");
        assert_eq!(nodes[1].value.as_deref(), Some("[REDACTED_PASSWORD]"));
        assert!(!format!("{:?}", nodes[1]).contains("SuperSecret123"));

        assert_eq!(nodes[2].name, "Sign In");
        assert_eq!(nodes[2].control_type, "Button");
        assert_eq!((nodes[2].center_x, nodes[2].center_y), (290, 500));
    }
}
