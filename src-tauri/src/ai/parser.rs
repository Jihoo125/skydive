use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    InProgress,
    Completed,
    NeedsUser,
    Blocked,
}

impl Default for GoalStatus {
    fn default() -> Self {
        Self::InProgress
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProposedAction {
    MouseMove {
        x: i32,
        y: i32,
        #[serde(default)]
        description: String,
    },
    Click {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(default = "default_left_button")]
        button: String,
        #[serde(default)]
        double_click: bool,
        #[serde(default)]
        click_count: Option<u8>,
        #[serde(default)]
        element_id: Option<String>,
        #[serde(default)]
        description: String,
    },
    Drag {
        from_x: i32,
        from_y: i32,
        to_x: i32,
        to_y: i32,
        #[serde(default = "default_left_button")]
        button: String,
        #[serde(default)]
        description: String,
    },
    Scroll {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(default)]
        delta_x: i32,
        #[serde(default)]
        delta_y: i32,
        #[serde(default)]
        description: String,
    },
    TypeText {
        text: String,
        #[serde(default)]
        press_enter: bool,
        #[serde(default)]
        element_id: Option<String>,
        #[serde(default)]
        description: String,
    },
    ClipboardWrite {
        text: String,
        #[serde(default = "default_true")]
        paste_immediately: bool,
        #[serde(default)]
        description: String,
    },
    ClipboardRead {
        #[serde(default)]
        description: String,
    },
    ListDirectory {
        path: String,
        #[serde(default)]
        description: String,
    },
    ReadTextFile {
        path: String,
        #[serde(default)]
        max_bytes: Option<usize>,
        #[serde(default)]
        description: String,
    },
    SearchInFiles {
        path: String,
        query: String,
        #[serde(default)]
        max_results: Option<usize>,
        #[serde(default)]
        description: String,
    },
    FindFiles {
        path: String,
        #[serde(default)]
        pattern: Option<String>,
        #[serde(default)]
        extension: Option<String>,
        #[serde(default)]
        max_results: Option<usize>,
        #[serde(default)]
        description: String,
    },
    FileInfo {
        path: String,
        #[serde(default)]
        description: String,
    },
    FileChecksum {
        path: String,
        #[serde(default)]
        description: String,
    },
    FileDiff {
        path_a: String,
        path_b: String,
        #[serde(default)]
        description: String,
    },
    WriteTextFile {
        path: String,
        content: String,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        description: String,
    },
    AppendTextFile {
        path: String,
        content: String,
        #[serde(default)]
        description: String,
    },
    CreateDirectory {
        path: String,
        #[serde(default)]
        description: String,
    },
    MoveOrRenamePath {
        from_path: String,
        to_path: String,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        description: String,
    },
    CopyFile {
        from_path: String,
        to_path: String,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        description: String,
    },
    ArchiveDeleteFile {
        path: String,
        #[serde(default)]
        description: String,
    },
    KeyPress {
        key: String,
        #[serde(default)]
        description: String,
    },
    Hotkey {
        keys: Vec<String>,
        #[serde(default)]
        description: String,
    },
    FocusWindow {
        #[serde(default)]
        hwnd: Option<isize>,
        #[serde(default)]
        title_contains: Option<String>,
        #[serde(default)]
        process_name: Option<String>,
        #[serde(default)]
        description: String,
    },
    WindowAction {
        operation: String,
        #[serde(default)]
        hwnd: Option<isize>,
        #[serde(default)]
        title_contains: Option<String>,
        #[serde(default)]
        process_name: Option<String>,
        #[serde(default)]
        description: String,
    },
    OpenUrl {
        url: String,
        #[serde(default)]
        description: String,
    },
    LaunchApp {
        executable: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        description: String,
    },
    Wait {
        #[serde(default = "default_wait_ms")]
        duration_ms: u64,
        #[serde(default)]
        description: String,
    },
    WaitForChange {
        #[serde(default = "default_wait_change_timeout_ms")]
        timeout_ms: u64,
        #[serde(default = "default_wait_change_poll_ms")]
        poll_interval_ms: u64,
        #[serde(default)]
        description: String,
    },
    AskUser {
        question: String,
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        description: String,
    },
}

fn default_left_button() -> String {
    "left".to_string()
}

fn default_wait_ms() -> u64 {
    800
}

fn default_wait_change_timeout_ms() -> u64 {
    5000
}

fn default_wait_change_poll_ms() -> u64 {
    400
}

fn default_true() -> bool {
    true
}

impl ProposedAction {
    pub fn short_label(&self) -> String {
        match self {
            ProposedAction::MouseMove { x, y, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Move cursor to ({}, {})", x, y)
                }
            }
            ProposedAction::Click {
                x,
                y,
                button,
                double_click,
                click_count,
                element_id,
                description,
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    let count = click_count
                        .unwrap_or(if *double_click { 2 } else { 1 })
                        .clamp(1, 3);
                    let kind = match count {
                        3 => "Triple-click",
                        2 => "Double-click",
                        _ => "Click",
                    };
                    match (element_id, x, y) {
                        (Some(id), _, _) => format!("{} {} on element {}", kind, button, id),
                        (None, Some(cx), Some(cy)) => format!("{} {} at ({}, {})", kind, button, cx, cy),
                        _ => format!("{} {}", kind, button),
                    }
                }
            }
            ProposedAction::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Drag ({}, {}) -> ({}, {})", from_x, from_y, to_x, to_y)
                }
            }
            ProposedAction::Scroll {
                delta_y,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else if *delta_y < 0 {
                    "Scroll down".into()
                } else {
                    "Scroll up".into()
                }
            }
            ProposedAction::TypeText {
                text, description, ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    let preview: String = text.chars().take(40).collect();
                    format!("Type \"{}\"", preview)
                }
            }
            ProposedAction::ClipboardWrite {
                paste_immediately,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else if *paste_immediately {
                    "Copy to clipboard and paste".into()
                } else {
                    "Copy text to clipboard".into()
                }
            }
            ProposedAction::ClipboardRead { description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    "Read text from clipboard".into()
                }
            }
            ProposedAction::ListDirectory { path, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("List folder '{}'", path)
                }
            }
            ProposedAction::ReadTextFile { path, description, .. } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Read text file '{}'", path)
                }
            }
            ProposedAction::SearchInFiles {
                path,
                query,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Search '{}' in '{}'", query, path)
                }
            }
            ProposedAction::WriteTextFile {
                path,
                content,
                overwrite,
                description,
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!(
                        "{} text file '{}' ({} bytes)",
                        if *overwrite { "Overwrite" } else { "Write" },
                        path,
                        content.len()
                    )
                }
            }
            ProposedAction::AppendTextFile {
                path,
                content,
                description,
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Append {} bytes to '{}'", content.len(), path)
                }
            }
            ProposedAction::CreateDirectory { path, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Create directory '{}'", path)
                }
            }
            ProposedAction::FindFiles {
                path,
                pattern,
                extension,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!(
                        "Find files ({}) in '{}'",
                        pattern
                            .as_deref()
                            .or(extension.as_deref())
                            .unwrap_or("*"),
                        path
                    )
                }
            }
            ProposedAction::MoveOrRenamePath {
                from_path,
                to_path,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Move '{}' -> '{}'", from_path, to_path)
                }
            }
            ProposedAction::FileInfo { path, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Inspect metadata for '{}'", path)
                }
            }
            ProposedAction::FileChecksum { path, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Compute SHA-256 for '{}'", path)
                }
            }
            ProposedAction::FileDiff {
                path_a,
                path_b,
                description,
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Diff '{}' vs '{}'", path_a, path_b)
                }
            }
            ProposedAction::CopyFile {
                from_path,
                to_path,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Copy '{}' -> '{}'", from_path, to_path)
                }
            }
            ProposedAction::ArchiveDeleteFile { path, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Archive & remove '{}'", path)
                }
            }
            ProposedAction::KeyPress { key, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Press {}", key)
                }
            }
            ProposedAction::Hotkey { keys, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Hotkey {}", keys.join("+"))
                }
            }
            ProposedAction::FocusWindow {
                title_contains,
                process_name,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!(
                        "Switch to window {}",
                        title_contains
                            .as_deref()
                            .or(process_name.as_deref())
                            .unwrap_or("target")
                    )
                }
            }
            ProposedAction::WindowAction {
                operation,
                title_contains,
                process_name,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!(
                        "Window {} ({})",
                        operation,
                        title_contains
                            .as_deref()
                            .or(process_name.as_deref())
                            .unwrap_or("active window")
                    )
                }
            }
            ProposedAction::OpenUrl { url, description } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Open URL {}", url)
                }
            }
            ProposedAction::LaunchApp {
                executable,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Launch {}", executable)
                }
            }
            ProposedAction::Wait {
                duration_ms,
                description,
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Wait {}ms", duration_ms)
                }
            }
            ProposedAction::WaitForChange {
                timeout_ms,
                description,
                ..
            } => {
                if !description.is_empty() {
                    description.clone()
                } else {
                    format!("Wait up to {}ms for screen update", timeout_ms)
                }
            }
            ProposedAction::AskUser { question, .. } => format!("Ask user: {}", question),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentPlanResponse {
    pub reasoning_summary: String,
    pub plan_steps: Vec<String>,
    pub goal_status: GoalStatus,
    pub user_message: Option<String>,
    pub actions: Vec<ProposedAction>,
}

/// Parses an AI text output into a structured `AgentPlanResponse`, tolerating markdown code fences
/// or surrounding commentary from smaller / open-source models.
pub fn parse_agent_plan(raw: &str) -> AppResult<AgentPlanResponse> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::AiProvider {
            status: None,
            message: "Model returned an empty response".into(),
        });
    }

    if let Ok(plan) = serde_json::from_str::<AgentPlanResponse>(trimmed) {
        return Ok(plan);
    }

    // Try extracting ```json ... ``` block
    if let Some(fenced) = extract_fenced_json(trimmed) {
        if let Ok(plan) = serde_json::from_str::<AgentPlanResponse>(fenced) {
            return Ok(plan);
        }
    }

    // Try extracting outermost balanced JSON object `{ ... }`
    if let Some(obj) = extract_first_json_object(trimmed) {
        if let Ok(plan) = serde_json::from_str::<AgentPlanResponse>(obj) {
            return Ok(plan);
        }
    }

    Err(AppError::AiProvider {
        status: None,
        message: format!(
            "Model response was not valid structured JSON plan. Preview: {}",
            trimmed.chars().take(240).collect::<String>()
        ),
    })
}

fn extract_fenced_json(input: &str) -> Option<&str> {
    let start_fence = input.find("```")?;
    let after_fence = &input[start_fence + 3..];
    let body_start = after_fence.find('\n')? + 1;
    let body = &after_fence[body_start..];
    let end_fence = body.find("```")?;
    Some(body[..end_fence].trim())
}

fn extract_first_json_object(input: &str) -> Option<&str> {
    let start = input.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in input[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&input[start..start + idx + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clean_and_fenced_json_plans() {
        let fenced = "Here is the plan:\n```json\n{\"reasoning_summary\":\"Found search bar\",\"plan_steps\":[\"Click\",\"Type\"],\"goal_status\":\"in_progress\",\"actions\":[{\"type\":\"click\",\"x\":100,\"y\":200,\"element_id\":\"e4\"}]}\n```";
        let plan = parse_agent_plan(fenced).unwrap();
        assert_eq!(plan.goal_status, GoalStatus::InProgress);
        assert_eq!(plan.actions.len(), 1);
        match &plan.actions[0] {
            ProposedAction::Click { x, y, element_id, .. } => {
                assert_eq!(*x, Some(100));
                assert_eq!(*y, Some(200));
                assert_eq!(element_id.as_deref(), Some("e4"));
            }
            other => panic!("unexpected action: {:?}", other),
        }
    }
}
