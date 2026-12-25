use crate::perception::ocr::OcrOutput;
use crate::perception::uia::UiElementNode;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// A desktop region detected as containing sensitive information (password, API key, secret, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensitiveRegion {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub reason: String,
    pub source: String, // "uia" | "ocr"
}

const SENSITIVE_FIELD_KEYWORDS: &[&str] = &[
    "password",
    "passphrase",
    "passcode",
    "api key",
    "apikey",
    "api_key",
    "secret key",
    "client secret",
    "access token",
    "refresh token",
    "bearer token",
    "private key",
    "recovery key",
    "seed phrase",
    "credit card",
    "card number",
    "security code",
    "cvv",
    "cvc",
    "ssn",
    "social security",
    "one-time code",
    "verification code",
    "2fa",
    "pin code",
];

const SENSITIVE_QUESTION_KEYWORDS: &[&str] = &[
    "password",
    "passphrase",
    "passcode",
    "sudo",
    "api key",
    "apikey",
    "secret",
    "token",
    "credential",
    "private key",
    "recovery key",
    "pin",
    "otp",
    "2fa",
    "verification code",
    "credit card",
    "card number",
    "cvv",
    "cvc",
    "ssn",
];

/// Returns `true` if a model question is asking the user for a password, secret, or sensitive credential.
pub fn is_sensitive_question(question: &str) -> bool {
    let lower = question.to_ascii_lowercase();
    SENSITIVE_QUESTION_KEYWORDS
        .iter()
        .any(|kw| lower.contains(kw))
}

fn ocr_secret_patterns() -> &'static Vec<(Regex, &'static str)> {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            (
                Regex::new(r"\bsk-[A-Za-z0-9_\-]{12,}\b").expect("valid regex"),
                "API key pattern",
            ),
            (
                Regex::new(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b").expect("valid regex"),
                "GitHub token pattern",
            ),
            (
                Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{20,}\b").expect("valid regex"),
                "GitHub PAT pattern",
            ),
            (
                Regex::new(r"\bAKIA[0-9A-Z]{16}\b").expect("valid regex"),
                "AWS access key pattern",
            ),
            (
                Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9_\-\.=]{12,}\b").expect("valid regex"),
                "Bearer token",
            ),
            (
                Regex::new(r"(?i)(?:api[-_ ]?key|secret|token|password)\s*[:=]\s*\S{4,}")
                    .expect("valid regex"),
                "Secret assignment",
            ),
            (
                Regex::new(r"\b(?:\d{4}[ -]?){3}\d{4}\b").expect("valid regex"),
                "Card number pattern",
            ),
            (
                Regex::new(r"\b\d{3}-\d{2}-\d{4}\b").expect("valid regex"),
                "SSN pattern",
            ),
        ]
    })
}

/// Detects sensitive desktop regions from UI Automation elements and optional OCR lines.
pub fn detect_sensitive_regions(
    ui_elements: &[UiElementNode],
    ocr: Option<&OcrOutput>,
) -> Vec<SensitiveRegion> {
    let mut regions = Vec::new();

    for el in ui_elements {
        if el.width <= 2 || el.height <= 2 || el.is_offscreen {
            continue;
        }

        let is_redacted_pwd = el
            .value
            .as_deref()
            .map(|v| v == "[REDACTED_PASSWORD]")
            .unwrap_or(false);

        if is_redacted_pwd {
            regions.push(SensitiveRegion {
                x: el.x,
                y: el.y,
                width: el.width,
                height: el.height,
                reason: "Password field".into(),
                source: "uia".into(),
            });
            continue;
        }

        // Check Edit / Document / Text input fields whose name or automation_id indicates sensitive info
        if matches!(el.control_type.as_str(), "Edit" | "Document" | "ComboBox") {
            let hay = format!(
                "{} {}",
                el.name.to_ascii_lowercase(),
                el.automation_id.to_ascii_lowercase()
            );
            if let Some(kw) = SENSITIVE_FIELD_KEYWORDS.iter().find(|k| hay.contains(**k)) {
                regions.push(SensitiveRegion {
                    x: el.x,
                    y: el.y,
                    width: el.width,
                    height: el.height,
                    reason: format!("Sensitive input ({})", kw),
                    source: "uia".into(),
                });
                continue;
            }
        }

        // Check visible UIA text/value matching secret regexes (API keys, tokens, card numbers)
        let text_to_scan = format!("{} {}", el.name, el.value.as_deref().unwrap_or(""));
        for (re, label) in ocr_secret_patterns() {
            if re.is_match(&text_to_scan) {
                regions.push(SensitiveRegion {
                    x: el.x,
                    y: el.y,
                    width: el.width,
                    height: el.height,
                    reason: (*label).to_string(),
                    source: "uia".into(),
                });
                break;
            }
        }
    }

    if let Some(ocr_out) = ocr {
        if ocr_out.available {
            for line in &ocr_out.lines {
                if line.width <= 2 || line.height <= 2 {
                    continue;
                }
                for (re, label) in ocr_secret_patterns() {
                    if re.is_match(&line.text) {
                        // Add a small padding around OCR text box so glyphs are fully obscured
                        regions.push(SensitiveRegion {
                            x: line.x - 6,
                            y: line.y - 4,
                            width: line.width + 12,
                            height: line.height + 8,
                            reason: (*label).to_string(),
                            source: "ocr".into(),
                        });
                        break;
                    }
                }
            }
        }
    }

    regions
}

/// Applies strong pixelation + box blur in-place onto an RGBA8 image buffer for each sensitive region.
/// Regions are specified in physical virtual desktop coordinates and mapped automatically to image pixels.
pub fn blur_rgba_regions(
    rgba: &mut [u8],
    img_width: u32,
    img_height: u32,
    origin_x: i32,
    origin_y: i32,
    physical_width: u32,
    physical_height: u32,
    regions: &[SensitiveRegion],
) {
    if rgba.is_empty()
        || img_width == 0
        || img_height == 0
        || physical_width == 0
        || physical_height == 0
        || regions.is_empty()
    {
        return;
    }

    let scale_x = img_width as f64 / physical_width as f64;
    let scale_y = img_height as f64 / physical_height as f64;
    let w = img_width as usize;
    let h = img_height as usize;

    for r in regions {
        let rx0 = (((r.x - origin_x) as f64 * scale_x).floor() as i32).clamp(0, img_width as i32)
            as usize;
        let ry0 = (((r.y - origin_y) as f64 * scale_y).floor() as i32).clamp(0, img_height as i32)
            as usize;
        let rx1 = ((((r.x + r.width) - origin_x) as f64 * scale_x).ceil() as i32)
            .clamp(0, img_width as i32) as usize;
        let ry1 = ((((r.y + r.height) - origin_y) as f64 * scale_y).ceil() as i32)
            .clamp(0, img_height as i32) as usize;

        if rx1 <= rx0 || ry1 <= ry0 {
            continue;
        }

        // Step 1: Coarse pixelation (block average) so text glyphs cannot be reconstructed
        let block = 12usize;
        let mut by = ry0;
        while by < ry1 {
            let by_end = (by + block).min(ry1);
            let mut bx = rx0;
            while bx < rx1 {
                let bx_end = (bx + block).min(rx1);
                let mut sum_r: u64 = 0;
                let mut sum_g: u64 = 0;
                let mut sum_b: u64 = 0;
                let mut count: u64 = 0;

                for y in by..by_end {
                    let row = y * w * 4;
                    for x in bx..bx_end {
                        let idx = row + x * 4;
                        sum_r += rgba[idx] as u64;
                        sum_g += rgba[idx + 1] as u64;
                        sum_b += rgba[idx + 2] as u64;
                        count += 1;
                    }
                }

                if count > 0 {
                    let avg_r = (sum_r / count) as u8;
                    let avg_g = (sum_g / count) as u8;
                    let avg_b = (sum_b / count) as u8;
                    for y in by..by_end {
                        let row = y * w * 4;
                        for x in bx..bx_end {
                            let idx = row + x * 4;
                            rgba[idx] = avg_r;
                            rgba[idx + 1] = avg_g;
                            rgba[idx + 2] = avg_b;
                            rgba[idx + 3] = 255;
                        }
                    }
                }
                bx += block;
            }
            by += block;
        }

        // Step 2: Two-pass separable box blur over the pixelated region for a clean frosted look
        let rw = rx1 - rx0;
        let rh = ry1 - ry0;
        let mut temp = vec![0u8; rw * rh * 4];
        let radius = 5isize;

        // Horizontal pass
        for y in 0..rh {
            let src_row = (ry0 + y) * w * 4;
            let dst_row = y * rw * 4;
            for x in 0..rw {
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                let mut c = 0u32;
                for dx in -radius..=radius {
                    let sx = (rx0 as isize + x as isize + dx).clamp(rx0 as isize, (rx1 - 1) as isize)
                        as usize;
                    let idx = src_row + sx * 4;
                    sr += rgba[idx] as u32;
                    sg += rgba[idx + 1] as u32;
                    sb += rgba[idx + 2] as u32;
                    c += 1;
                }
                let out = dst_row + x * 4;
                temp[out] = (sr / c) as u8;
                temp[out + 1] = (sg / c) as u8;
                temp[out + 2] = (sb / c) as u8;
                temp[out + 3] = 255;
            }
        }

        // Vertical pass back into rgba
        for y in 0..rh {
            let dst_row = (ry0 + y) * w * 4;
            for x in 0..rw {
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                let mut c = 0u32;
                for dy in -radius..=radius {
                    let sy = (y as isize + dy).clamp(0, (rh - 1) as isize) as usize;
                    let idx = sy * rw * 4 + x * 4;
                    sr += temp[idx] as u32;
                    sg += temp[idx + 1] as u32;
                    sb += temp[idx + 2] as u32;
                    c += 1;
                }
                let out = dst_row + (rx0 + x) * 4;
                rgba[out] = (sr / c) as u8;
                rgba[out + 1] = (sg / c) as u8;
                rgba[out + 2] = (sb / c) as u8;
                rgba[out + 3] = 255;
            }
        }
    }
    let _ = h;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perception::ocr::OcrLineResult;

    fn sample_el(name: &str, ctrl: &str, value: Option<&str>) -> UiElementNode {
        UiElementNode {
            id: "e1".into(),
            name: name.into(),
            control_type: ctrl.into(),
            automation_id: String::new(),
            class_name: ctrl.into(),
            value: value.map(String::from),
            is_enabled: true,
            is_offscreen: false,
            is_keyboard_focusable: true,
            x: 100,
            y: 200,
            width: 200,
            height: 36,
            center_x: 200,
            center_y: 218,
        }
    }

    #[test]
    fn detects_password_uia_and_ocr_secrets() {
        let pwd = sample_el("Sign in", "Edit", Some("[REDACTED_PASSWORD]"));
        let api_field = sample_el("Enter API Key", "Edit", None);
        let safe_btn = sample_el("Submit", "Button", None);

        let ocr = OcrOutput {
            available: true,
            language: Some("en-US".into()),
            full_text: "Token: sk-proj-1234567890abcdef".into(),
            lines: vec![
                OcrLineResult {
                    text: "Hello world".into(),
                    x: 10,
                    y: 10,
                    width: 80,
                    height: 20,
                },
                OcrLineResult {
                    text: "sk-proj-1234567890abcdef".into(),
                    x: 400,
                    y: 300,
                    width: 240,
                    height: 24,
                },
            ],
            note: None,
        };

        let regions = detect_sensitive_regions(&[pwd, api_field, safe_btn], Some(&ocr));
        assert_eq!(regions.len(), 3);
        assert!(regions.iter().any(|r| r.reason == "Password field"));
        assert!(regions.iter().any(|r| r.reason.contains("api key")));
        assert!(regions.iter().any(|r| r.source == "ocr"));
    }

    #[test]
    fn detects_sensitive_agent_questions() {
        assert!(is_sensitive_question(
            "What is the sudo password for the 'iris8' account?"
        ));
        assert!(is_sensitive_question("Please enter your 2FA verification code."));
        assert!(!is_sensitive_question("Which folder should I save the report in?"));
    }

    #[test]
    fn blurs_target_region_pixels_while_preserving_outside_pixels() {
        // 64x64 image: alternating sharp black/white vertical stripes everywhere
        let w = 64u32;
        let h = 64u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                let v = if x % 2 == 0 { 0 } else { 255 };
                rgba[idx] = v;
                rgba[idx + 1] = v;
                rgba[idx + 2] = v;
                rgba[idx + 3] = 255;
            }
        }

        let region = SensitiveRegion {
            x: 16,
            y: 16,
            width: 32,
            height: 32,
            reason: "Password field".into(),
            source: "uia".into(),
        };

        blur_rgba_regions(&mut rgba, w, h, 0, 0, w, h, &[region]);

        // Inside region (32, 32) stripes should be averaged toward mid-gray (~127)
        let inside_idx = ((32 * w + 32) * 4) as usize;
        assert!((90..=165).contains(&rgba[inside_idx]));

        // Outside region (2, 2) and (3, 2) must remain crisp 0 and 255
        let out_even = ((2 * w + 2) * 4) as usize;
        let out_odd = ((2 * w + 3) * 4) as usize;
        assert_eq!(rgba[out_even], 0);
        assert_eq!(rgba[out_odd], 255);
    }
}
