use crate::ai::client::same_origin_redirect_policy;
use crate::error::{AppError, AppResult};
use chrono::Utc;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

/// Validates that a Discord webhook URL strictly uses HTTPS on `discord.com` or `discordapp.com`
/// with a non-empty `/api/webhooks/<id>` path.
pub fn is_valid_discord_webhook_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host != "discord.com" && host != "discordapp.com" {
        return false;
    }
    let path = parsed.path();
    path.starts_with("/api/webhooks/") && path.len() > "/api/webhooks/".len()
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let prefix: String = text.chars().take(max_chars.saturating_sub(20)).collect();
    format!("{}\n… *(truncated)*", prefix.trim_end())
}

fn truncate_inline(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let prefix: String = text.chars().take(max_chars).collect();
    format!("{}…", prefix.trim_end_matches('\n'))
}

fn run_git(args: &[&str]) -> String {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

pub fn resolve_release_tag(explicit: Option<&str>) -> String {
    if let Some(t) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return t.to_string();
    }
    if let Ok(t) = std::env::var("RELEASE_TAG") {
        if !t.trim().is_empty() {
            return t.trim().to_string();
        }
    }
    if let Ok(r) = std::env::var("GITHUB_REF_NAME") {
        let rt = r.trim();
        if rt.starts_with('v') {
            return rt.to_string();
        }
    }
    let exact = run_git(&["describe", "--tags", "--exact-match"]);
    if !exact.is_empty() {
        return exact;
    }
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

pub fn find_previous_tag(current_tag: &str) -> String {
    let raw = run_git(&["tag", "--list", "v*", "--sort=-v:refname"]);
    let tags: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if let Some(idx) = tags.iter().position(|t| *t == current_tag) {
        if idx + 1 < tags.len() {
            return tags[idx + 1].to_string();
        }
    }
    tags.into_iter()
        .find(|t| *t != current_tag)
        .unwrap_or("")
        .to_string()
}

/// Extracts the release highlight bullet block for `(vX.Y.Z)` from `README.md`.
pub fn extract_readme_highlights(readme_content: &str, tag: &str) -> String {
    let needle = format!("({})", tag);
    let lines: Vec<&str> = readme_content.lines().collect();
    let Some(start_idx) = lines.iter().position(|l| l.contains(&needle)) else {
        return String::new();
    };
    let base_indent = lines[start_idx]
        .chars()
        .take_while(|c| c.is_whitespace())
        .count();
    let mut collected = vec![lines[start_idx].trim().to_string()];
    for line in lines.iter().skip(start_idx + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("##") {
            break;
        }
        let indent = line.chars().take_while(|c| c.is_whitespace()).count();
        if indent <= base_indent && trimmed.starts_with('-') {
            break;
        }
        collected.push(trimmed.to_string());
    }
    collected.join("\n")
}

fn collect_commit_changelog(current_tag: &str, prev_tag: &str) -> String {
    let out = if !prev_tag.is_empty() {
        let range = format!("{}..{}", prev_tag, current_tag);
        run_git(&["log", &range, "--no-merges", "--pretty=format:- %s (`%h`)"])
    } else {
        run_git(&[
            "log",
            "-n",
            "10",
            current_tag,
            "--no-merges",
            "--pretty=format:- %s (`%h`)",
        ])
    };
    if !out.is_empty() {
        return out;
    }
    run_git(&["log", "-n", "5", "--no-merges", "--pretty=format:- %s (`%h`)"])
}

/// Builds the Discord webhook JSON payload announcing a new Open Skydive release (`@everyone` + downloads).
pub fn build_discord_release_payload(
    tag: &str,
    repo: &str,
    readme_content: &str,
    prev_tag: &str,
    commits: &str,
) -> Value {
    let ver = tag.trim_start_matches(['v', 'V']);
    let highlights = extract_readme_highlights(readme_content, tag);
    let release_url = format!("https://github.com/{}/releases/tag/{}", repo, tag);
    let dl_base = format!("https://github.com/{}/releases/download/{}", repo, tag);

    let mut sections = Vec::new();
    if !highlights.is_empty() {
        sections.push(format!("**Highlights**\n{}", highlights));
    }
    if !commits.trim().is_empty() {
        let header = if !prev_tag.is_empty() {
            format!("**Commits since `{}`**", prev_tag)
        } else {
            "**Changes**".to_string()
        };
        sections.push(format!("{}\n{}", header, commits.trim()));
    }
    if sections.is_empty() {
        sections.push(format!(
            "Open Skydive **{}** has been published with pure-Rust Windows x64 and Linux x64 builds.",
            tag
        ));
    }

    let description = truncate_text(&sections.join("\n\n"), 3600);
    let win_links = [
        format!("• [Pure-Rust Custom Installer (.exe)]({}/Open-Skydive_{}_x64-setup.exe)", dl_base, ver),
        format!("• [Portable GUI (.exe)]({}/open-skydive-{}-windows-x64.exe)", dl_base, ver),
        format!("• [Standalone CLI (.exe)]({}/skydive-{}-windows-x64.exe)", dl_base, ver),
    ]
    .join("\n");

    let linux_links = [
        format!("• [Pure-Rust Custom Installer]({}/open-skydive-{}-linux-x64-setup)", dl_base, ver),
        format!("• [Debian / Ubuntu (.deb)]({}/open-skydive_{}_amd64.deb)", dl_base, ver),
        format!("• [Standalone GUI]({}/open-skydive-{}-linux-x64) • [CLI]({}/skydive-{}-linux-x64)", dl_base, ver, dl_base, ver),
    ]
    .join("\n");

    let macos_links = [
        format!("• [Apple Silicon .app (.tar.gz)]({}/Open-Skydive_{}_macos-arm64.tar.gz) • [Installer.app]({}/Open-Skydive_{}_macos-arm64-installer.tar.gz)", dl_base, ver, dl_base, ver),
        format!("• [Intel x64 .app (.tar.gz)]({}/Open-Skydive_{}_macos-x64.tar.gz) • [Installer.app]({}/Open-Skydive_{}_macos-x64-installer.tar.gz)", dl_base, ver, dl_base, ver),
        format!("• [CLI arm64]({}/skydive-{}-macos-arm64) • [CLI x64]({}/skydive-{}-macos-x64)", dl_base, ver, dl_base, ver),
    ]
    .join("\n");

    let android_links = [
        format!("• [Universal Signed APK (ARM64 + x86_64)]({}/Open-Skydive_{}_android.apk)", dl_base, ver),
        format!("• [Termux ARM64 Bundle (.tar.gz)]({}/open-skydive-{}-android-arm64-termux.tar.gz)", dl_base, ver),
        format!("• [CLI arm64]({}/skydive-{}-android-arm64) • [CLI x64]({}/skydive-{}-android-x64)", dl_base, ver, dl_base, ver),
    ]
    .join("\n");

    json!({
        "username": "Open Skydive Releases",
        "content": format!("@everyone 🚀 **Open Skydive {} is now available!**", tag),
        "allowed_mentions": { "parse": ["everyone"] },
        "embeds": [{
            "title": format!("Open Skydive {} — Pure-Rust Release Notes & Downloads", tag),
            "url": release_url,
            "color": 0x38bdf8_u32,
            "description": description,
            "fields": [
                { "name": "🪟 Windows x64 (GUI + skydive CLI)", "value": win_links, "inline": true },
                { "name": "🐧 Linux x64 (GUI + skydive CLI)", "value": linux_links, "inline": true },
                { "name": "🍎 macOS 14–27 (Apple Silicon & Intel)", "value": macos_links, "inline": true },
                { "name": "🤖 Android (ARM64 & x86_64 APK + CLI)", "value": android_links, "inline": true },
                {
                    "name": "🔗 Release & Verification",
                    "value": format!("[Full GitHub Release Page]({}) • [SHA256SUMS.txt]({}/SHA256SUMS.txt)", release_url, dl_base),
                    "inline": false
                }
            ],
            "footer": { "text": "Open Skydive • Independent Open-Source Pure-Rust AI Desktop Agent (MIT)" },
            "timestamp": Utc::now().to_rfc3339()
        }]
    })
}

/// Builds the Discord webhook JSON payload announcing a GitHub Pull Request lifecycle event.
pub fn build_discord_pr_payload(action: &str, pr: &Value) -> Value {
    let norm = action.trim();
    let merged = pr.get("merged").and_then(Value::as_bool).unwrap_or(false);
    let status = match norm {
        "opened" => "Opened",
        "reopened" => "Reopened",
        "ready_for_review" => "Ready for Review",
        "closed" => {
            if merged {
                "Merged"
            } else {
                "Closed"
            }
        }
        other if !other.is_empty() => other,
        _ => "Opened",
    };

    let color: u32 = match status {
        "Merged" => 9_133_302,
        "Closed" => 15_680_580,
        "Ready for Review" => 2_278_750,
        "Reopened" => 16_096_779,
        _ => 3_718_648,
    };

    let raw_body = pr.get("body").and_then(Value::as_str).unwrap_or("");
    let normalized_body = raw_body
        .replace("\r\n", "\n")
        .split('\n')
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed_body = normalized_body.trim();
    let body = if trimmed_body.is_empty() {
        "No description provided.".to_string()
    } else {
        truncate_inline(trimmed_body, 300)
    };

    let draft_suffix = if pr.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        " (Draft)"
    } else {
        ""
    };

    let is_fork = pr
        .pointer("/head/repo/fork")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let head_ref = if is_fork {
        pr.pointer("/head/label")
            .or_else(|| pr.pointer("/head/ref"))
            .and_then(Value::as_str)
            .unwrap_or("fork")
    } else {
        pr.pointer("/head/ref")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
    };
    let base_ref = pr
        .pointer("/base/ref")
        .and_then(Value::as_str)
        .unwrap_or("main");
    let branch = truncate_inline(&format!("{} → {}", head_ref, base_ref), 300);

    let number = pr.get("number").and_then(Value::as_u64).unwrap_or(0);
    let raw_title = pr
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Untitled Pull Request")
        .replace(['\r', '\n'], " ");
    let title = format!("#{} {}", number, truncate_inline(raw_title.trim(), 220));
    let html_url = pr
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("https://github.com/Jihoo125/skydive/pulls");
    let author = pr
        .pointer("/user/login")
        .and_then(Value::as_str)
        .unwrap_or("unknown");

    json!({
        "username": "Open Skydive PRs",
        "allowed_mentions": { "parse": [] },
        "embeds": [{
            "title": title,
            "url": html_url,
            "color": color,
            "description": body,
            "fields": [
                { "name": "📌 Status", "value": format!("{}{}", status, draft_suffix), "inline": true },
                { "name": "👤 Author", "value": format!("[{}](https://github.com/{})", author, author), "inline": true },
                { "name": "🌿 Branch", "value": branch, "inline": true },
                { "name": "🔗 Pull Request", "value": format!("[#{}]({})", number, html_url), "inline": false }
            ],
            "footer": { "text": "Open Skydive • Independent Open-Source Pure-Rust AI Desktop Agent (MIT)" },
            "timestamp": Utc::now().to_rfc3339()
        }]
    })
}

async fn post_discord_webhook(webhook_url: &str, payload: &Value) -> AppResult<u16> {
    if !is_valid_discord_webhook_url(webhook_url) {
        return Err(AppError::InvalidInput(
            "Discord webhook URL must be a valid https://discord.com/api/webhooks/... URL".into(),
        ));
    }
    let client = reqwest::Client::builder()
        .redirect(same_origin_redirect_policy())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let resp = client
        .post(webhook_url.trim())
        .json(payload)
        .send()
        .await
        .map_err(|e| AppError::AiProvider {
            status: None,
            message: format!("Discord webhook request failed: {}", e),
        })?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(300).collect();
        return Err(AppError::AiProvider {
            status: Some(status.as_u16()),
            message: format!(
                "Discord webhook returned HTTP {}: {}",
                status.as_u16(),
                snippet
            ),
        });
    }
    Ok(status.as_u16())
}

pub async fn run_release_notify(
    dry_run: bool,
    explicit_tag: Option<&str>,
    explicit_repo: Option<&str>,
) -> AppResult<i32> {
    let tag = resolve_release_tag(explicit_tag);
    let repo = explicit_repo
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| std::env::var("GITHUB_REPOSITORY").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Jihoo125/skydive".to_string());

    let readme = std::fs::read_to_string(Path::new("README.md")).unwrap_or_default();
    let prev_tag = find_previous_tag(&tag);
    let commits = collect_commit_changelog(&tag, &prev_tag);
    let payload = build_discord_release_payload(&tag, &repo, &readme, &prev_tag, &commits);

    if dry_run {
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(0);
    }

    let webhook = std::env::var("DISCORD_WEBHOOK_URL").unwrap_or_default();
    if webhook.trim().is_empty() {
        println!("[discord-notify] DISCORD_WEBHOOK_URL secret is not configured; skipping notification.");
        return Ok(0);
    }

    let code = post_discord_webhook(&webhook, &payload).await?;
    println!(
        "[discord-notify] Announced Open Skydive {} to Discord successfully (HTTP {}).",
        tag, code
    );
    Ok(0)
}

pub async fn run_pr_notify(dry_run: bool, event_path_override: Option<&str>) -> AppResult<i32> {
    let event_path = event_path_override
        .map(String::from)
        .or_else(|| std::env::var("GITHUB_EVENT_PATH").ok())
        .unwrap_or_default();
    let env_action = std::env::var("GITHUB_EVENT_ACTION").unwrap_or_else(|_| "opened".to_string());

    let event_data: Value = if !event_path.trim().is_empty() && Path::new(&event_path).is_file() {
        let raw = std::fs::read_to_string(&event_path)?;
        serde_json::from_str(&raw)?
    } else if dry_run {
        json!({
            "action": env_action,
            "pull_request": {
                "number": 42,
                "title": "Pure-Rust Discord PR Notification Dry-Run",
                "body": "Preview of the pure-Rust Discord PR embed.",
                "html_url": "https://github.com/Jihoo125/skydive/pull/42",
                "draft": false,
                "merged": false,
                "user": { "login": "Jihoo125" },
                "head": { "ref": "pure-rust-ci", "repo": { "fork": false } },
                "base": { "ref": "main" }
            }
        })
    } else {
        return Err(AppError::InvalidInput(
            "GITHUB_EVENT_PATH is missing or unreadable.".into(),
        ));
    };

    let Some(pr) = event_data.get("pull_request") else {
        println!("[discord-pr-notify] Event payload has no pull_request object; skipping.");
        return Ok(0);
    };
    let action = event_data
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or(&env_action);
    let payload = build_discord_pr_payload(action, pr);

    if dry_run {
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(0);
    }

    let webhook = std::env::var("DISCORD_PR_WEBHOOK_URL").unwrap_or_default();
    if webhook.trim().is_empty() {
        println!(
            "[discord-pr-notify] DISCORD_PR_WEBHOOK_URL secret is not configured; skipping notification."
        );
        return Ok(0);
    }

    let code = post_discord_webhook(&webhook, &payload).await?;
    let num = pr.get("number").and_then(Value::as_u64).unwrap_or(0);
    println!(
        "[discord-pr-notify] Sent notification for PR #{} ({}, HTTP {}).",
        num, action, code
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_discord_webhook_urls_strictly() {
        assert!(is_valid_discord_webhook_url(
            "https://discord.com/api/webhooks/123456789/abcdef_token"
        ));
        assert!(is_valid_discord_webhook_url(
            "https://discordapp.com/api/webhooks/123/xyz"
        ));
        assert!(!is_valid_discord_webhook_url(
            "http://discord.com/api/webhooks/123/xyz"
        ));
        assert!(!is_valid_discord_webhook_url(
            "https://evil.example.com/api/webhooks/123/xyz"
        ));
        assert!(!is_valid_discord_webhook_url(
            "https://discord.com/api/webhooks/"
        ));
        assert!(!is_valid_discord_webhook_url(""));
    }

    #[test]
    fn builds_release_payload_with_everyone_ping_and_changelog_highlights() {
        let readme = r#"
  - **Pure-Rust Root Promotion (v0.7.8)**: Promoted Cargo crate to repo root and removed Node/React.
  - **Older Feature (v0.7.7)**: Dropped Tauri.
"#;
        let payload = build_discord_release_payload(
            "v0.7.8",
            "Jihoo125/skydive",
            readme,
            "v0.7.7",
            "- Promote crate (`abc1234`)",
        );

        let content = payload["content"].as_str().unwrap();
        assert!(content.contains("@everyone"));
        assert!(content.contains("v0.7.8"));
        assert_eq!(payload["allowed_mentions"]["parse"][0], "everyone");

        let desc = payload["embeds"][0]["description"].as_str().unwrap();
        assert!(desc.contains("Pure-Rust Root Promotion (v0.7.8)"));
        assert!(desc.contains("Commits since `v0.7.7`"));
        assert!(!desc.contains("Older Feature (v0.7.7)"));

        let win = payload["embeds"][0]["fields"][0]["value"].as_str().unwrap();
        let linux = payload["embeds"][0]["fields"][1]["value"].as_str().unwrap();
        let macos = payload["embeds"][0]["fields"][2]["value"].as_str().unwrap();
        let android = payload["embeds"][0]["fields"][3]["value"].as_str().unwrap();
        assert!(win.contains("Open-Skydive_0.7.8_x64-setup.exe"));
        assert!(win.contains("skydive-0.7.8-windows-x64.exe"));
        assert!(linux.contains("open-skydive-0.7.8-linux-x64-setup"));
        assert!(linux.contains("open-skydive_0.7.8_amd64.deb"));
        assert!(linux.contains("skydive-0.7.8-linux-x64"));
        assert!(macos.contains("Open-Skydive_0.7.8_macos-arm64.tar.gz"));
        assert!(macos.contains("Open-Skydive_0.7.8_macos-arm64-installer.tar.gz"));
        assert!(macos.contains("Open-Skydive_0.7.8_macos-x64.tar.gz"));
        assert!(macos.contains("Open-Skydive_0.7.8_macos-x64-installer.tar.gz"));
        assert!(macos.contains("skydive-0.7.8-macos-arm64"));
        assert!(macos.contains("skydive-0.7.8-macos-x64"));
        assert!(android.contains("Open-Skydive_0.7.8_android.apk"));
        assert!(android.contains("open-skydive-0.7.8-android-arm64-termux.tar.gz"));
        assert!(android.contains("skydive-0.7.8-android-arm64"));
        assert!(android.contains("skydive-0.7.8-android-x64"));
    }

    #[test]
    fn builds_pr_payload_for_opened_draft_and_merged_without_everyone_ping() {
        let pr_opened = json!({
            "number": 7,
            "title": "Add pure-Rust CI pipeline",
            "body": "Removes Node.js and WebKitGTK.",
            "html_url": "https://github.com/Jihoo125/skydive/pull/7",
            "draft": true,
            "merged": false,
            "user": { "login": "contributor" },
            "head": { "ref": "pure-rust", "label": "contributor:pure-rust", "repo": { "fork": true } },
            "base": { "ref": "main" }
        });
        let p1 = build_discord_pr_payload("opened", &pr_opened);
        assert_eq!(p1["allowed_mentions"]["parse"], json!([]));
        assert_eq!(p1["embeds"][0]["fields"][0]["value"], "Opened (Draft)");
        assert_eq!(
            p1["embeds"][0]["fields"][2]["value"],
            "contributor:pure-rust → main"
        );

        let mut pr_merged = pr_opened.clone();
        pr_merged["merged"] = json!(true);
        pr_merged["draft"] = json!(false);
        let p2 = build_discord_pr_payload("closed", &pr_merged);
        assert_eq!(p2["embeds"][0]["fields"][0]["value"], "Merged");
        assert_eq!(p2["embeds"][0]["color"], 9_133_302);
    }

    #[test]
    fn notify_source_contains_zero_hardcoded_discord_webhooks() {
        let src = include_str!("notify.rs");
        let re = regex::Regex::new(
            r"https://(?:discord|discordapp)\.com/api/webhooks/[0-9]{17,20}/[A-Za-z0-9_-]{30,}",
        )
        .unwrap();
        assert!(
            !re.is_match(src),
            "notify.rs must never contain a live hardcoded Discord webhook URL"
        );
    }
}
