use crate::error::AppResult;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrLineResult {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OcrOutput {
    pub available: bool,
    pub language: Option<String>,
    pub full_text: String,
    pub lines: Vec<OcrLineResult>,
    pub note: Option<String>,
}

/// Runs native Windows 10/11 WinRT OCR (`Windows.Media.Ocr`) on a BGRA8 image buffer
/// and maps bounding boxes back to virtual desktop coordinates.
#[cfg(windows)]
pub fn recognize_bgra_image(
    bgra: &[u8],
    img_width: u32,
    img_height: u32,
    origin_x: i32,
    origin_y: i32,
    physical_width: u32,
    physical_height: u32,
    preferred_language: Option<&str>,
) -> AppResult<OcrOutput> {
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    if bgra.is_empty() || img_width == 0 || img_height == 0 {
        return Ok(OcrOutput {
            available: false,
            note: Some("Empty image buffer supplied to OCR".into()),
            ..Default::default()
        });
    }

    let engine = if let Some(lang_tag) = preferred_language.filter(|s| !s.trim().is_empty()) {
        let lang = Language::CreateLanguage(&HSTRING::from(lang_tag));
        match lang.and_then(|l| OcrEngine::TryCreateFromLanguage(&l)) {
            Ok(e) => e,
            Err(_) => match OcrEngine::TryCreateFromUserProfileLanguages() {
                Ok(e) => e,
                Err(err) => {
                    return Ok(OcrOutput {
                        available: false,
                        note: Some(format!(
                            "Windows OCR language pack unavailable: {}",
                            err.message()
                        )),
                        ..Default::default()
                    });
                }
            },
        }
    } else {
        match OcrEngine::TryCreateFromUserProfileLanguages() {
            Ok(e) => e,
            Err(err) => {
                return Ok(OcrOutput {
                    available: false,
                    note: Some(format!(
                        "Windows OCR engine unavailable (install a Windows OCR language pack): {}",
                        err.message()
                    )),
                    ..Default::default()
                });
            }
        }
    };

    let lang_tag = engine
        .RecognizerLanguage()
        .ok()
        .and_then(|l| l.LanguageTag().ok())
        .map(|s| s.to_string());

    let writer = match DataWriter::new() {
        Ok(w) => w,
        Err(e) => {
            return Ok(OcrOutput {
                available: false,
                language: lang_tag,
                note: Some(format!("Failed to create WinRT DataWriter: {}", e.message())),
                ..Default::default()
            });
        }
    };

    if let Err(e) = writer.WriteBytes(bgra) {
        return Ok(OcrOutput {
            available: false,
            language: lang_tag,
            note: Some(format!("Failed writing OCR pixel buffer: {}", e.message())),
            ..Default::default()
        });
    }

    let buffer = match writer.DetachBuffer() {
        Ok(b) => b,
        Err(e) => {
            return Ok(OcrOutput {
                available: false,
                language: lang_tag,
                note: Some(format!("Failed detaching OCR buffer: {}", e.message())),
                ..Default::default()
            });
        }
    };

    let bitmap = match SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        img_width as i32,
        img_height as i32,
    ) {
        Ok(b) => b,
        Err(e) => {
            return Ok(OcrOutput {
                available: false,
                language: lang_tag,
                note: Some(format!(
                    "Failed constructing SoftwareBitmap for OCR: {}",
                    e.message()
                )),
                ..Default::default()
            });
        }
    };

    let ocr_result = match engine.RecognizeAsync(&bitmap).and_then(|op| op.get()) {
        Ok(res) => res,
        Err(e) => {
            return Ok(OcrOutput {
                available: false,
                language: lang_tag,
                note: Some(format!("Windows OCR recognition error: {}", e.message())),
                ..Default::default()
            });
        }
    };

    let scale_x = physical_width as f64 / img_width as f64;
    let scale_y = physical_height as f64 / img_height as f64;

    let mut lines_out = Vec::new();
    let mut full_lines = Vec::new();

    if let Ok(lines) = ocr_result.Lines() {
        if let Ok(count) = lines.Size() {
            for i in 0..count {
                if let Ok(line) = lines.GetAt(i) {
                    let text = line.Text().map(|t| t.to_string()).unwrap_or_default();
                    if text.trim().is_empty() {
                        continue;
                    }
                    let mut min_x = f32::MAX;
                    let mut min_y = f32::MAX;
                    let mut max_x = f32::MIN;
                    let mut max_y = f32::MIN;

                    if let Ok(words) = line.Words() {
                        if let Ok(wcount) = words.Size() {
                            for j in 0..wcount {
                                if let Ok(word) = words.GetAt(j) {
                                    if let Ok(r) = word.BoundingRect() {
                                        min_x = min_x.min(r.X);
                                        min_y = min_y.min(r.Y);
                                        max_x = max_x.max(r.X + r.Width);
                                        max_y = max_y.max(r.Y + r.Height);
                                    }
                                }
                            }
                        }
                    }

                    let (dx, dy, dw, dh) = if min_x < max_x && min_y < max_y {
                        (
                            origin_x + (min_x as f64 * scale_x).round() as i32,
                            origin_y + (min_y as f64 * scale_y).round() as i32,
                            ((max_x - min_x) as f64 * scale_x).round().max(1.0) as i32,
                            ((max_y - min_y) as f64 * scale_y).round().max(1.0) as i32,
                        )
                    } else {
                        (origin_x, origin_y, 0, 0)
                    };

                    full_lines.push(text.clone());
                    lines_out.push(OcrLineResult {
                        text,
                        x: dx,
                        y: dy,
                        width: dw,
                        height: dh,
                    });
                }
            }
        }
    }

    Ok(OcrOutput {
        available: true,
        language: lang_tag,
        full_text: full_lines.join("\n"),
        lines: lines_out,
        note: None,
    })
}

/// Parses Tesseract TSV output into grouped OCR lines with physical desktop coordinates.
pub fn parse_tesseract_tsv(
    tsv: &str,
    origin_x: i32,
    origin_y: i32,
    scale_x: f64,
    scale_y: f64,
) -> (String, Vec<OcrLineResult>) {
    use std::collections::BTreeMap;

    // Group words by (block_num, par_num, line_num)
    let mut groups: BTreeMap<(i32, i32, i32), (Vec<String>, i32, i32, i32, i32)> = BTreeMap::new();
    for (idx, line) in tsv.lines().enumerate() {
        if idx == 0 {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let text = cols[11].trim();
        if text.is_empty() {
            continue;
        }
        let block: i32 = cols[2].parse().unwrap_or(0);
        let par: i32 = cols[3].parse().unwrap_or(0);
        let lnum: i32 = cols[4].parse().unwrap_or(0);
        let left: i32 = cols[6].parse().unwrap_or(0);
        let top: i32 = cols[7].parse().unwrap_or(0);
        let width: i32 = cols[8].parse().unwrap_or(0);
        let height: i32 = cols[9].parse().unwrap_or(0);
        let entry = groups
            .entry((block, par, lnum))
            .or_insert_with(|| (Vec::new(), i32::MAX, i32::MAX, i32::MIN, i32::MIN));
        entry.0.push(text.to_string());
        entry.1 = entry.1.min(left);
        entry.2 = entry.2.min(top);
        entry.3 = entry.3.max(left + width);
        entry.4 = entry.4.max(top + height);
    }

    let mut lines_out = Vec::new();
    let mut full_lines = Vec::new();
    for (_key, (words, min_x, min_y, max_x, max_y)) in groups {
        let joined = words.join(" ");
        full_lines.push(joined.clone());
        lines_out.push(OcrLineResult {
            text: joined,
            x: origin_x + (min_x as f64 * scale_x).round() as i32,
            y: origin_y + (min_y as f64 * scale_y).round() as i32,
            width: ((max_x - min_x).max(1) as f64 * scale_x).round().max(1.0) as i32,
            height: ((max_y - min_y).max(1) as f64 * scale_y).round().max(1.0) as i32,
        });
    }
    (full_lines.join("\n"), lines_out)
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
pub fn recognize_bgra_image(
    bgra: &[u8],
    img_width: u32,
    img_height: u32,
    origin_x: i32,
    origin_y: i32,
    physical_width: u32,
    physical_height: u32,
    preferred_language: Option<&str>,
) -> AppResult<OcrOutput> {
    if bgra.is_empty() || img_width == 0 || img_height == 0 {
        return Ok(OcrOutput {
            available: false,
            note: Some("Empty image buffer supplied to OCR".into()),
            ..Default::default()
        });
    }

    let mut rgba = bgra.to_vec();
    for chunk in rgba.chunks_exact_mut(4) {
        chunk.swap(0, 2);
    }
    let Some(img_buf) =
        image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(img_width, img_height, rgba)
    else {
        return Ok(OcrOutput {
            available: false,
            note: Some("Invalid BGRA buffer size for Linux OCR".into()),
            ..Default::default()
        });
    };

    let tmp_path = match crate::perception::capture::private_linux_temp_file("ocr", "png") {
        Ok(p) => p,
        Err(e) => {
            return Ok(OcrOutput {
                available: false,
                note: Some(format!("Failed preparing private temp dir for OCR: {}", e)),
                ..Default::default()
            });
        }
    };
    if let Err(e) = img_buf.save(&tmp_path) {
        return Ok(OcrOutput {
            available: false,
            note: Some(format!("Failed writing temp PNG for Tesseract OCR: {}", e)),
            ..Default::default()
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
    }

    let lang = preferred_language
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.split('-').next().unwrap_or("eng"))
        .map(|s| if s.eq_ignore_ascii_case("en") { "eng" } else { s })
        .unwrap_or("eng");

    let out = std::process::Command::new("tesseract")
        .arg(&tmp_path)
        .arg("stdout")
        .args(["-l", lang, "tsv"])
        .output();
    let _ = std::fs::remove_file(&tmp_path);

    let output = match out {
        Ok(o) if o.status.success() => o,
        _ => {
            let hint = if cfg!(target_os = "macos") {
                "macOS local OCR uses optional Tesseract. Install with: brew install tesseract"
            } else {
                "Linux OCR uses Tesseract. Install with: sudo apt install tesseract-ocr"
            };
            return Ok(OcrOutput {
                available: false,
                note: Some(hint.into()),
                ..Default::default()
            });
        }
    };

    let scale_x = physical_width as f64 / img_width as f64;
    let scale_y = physical_height as f64 / img_height as f64;
    let (full_text, lines) = parse_tesseract_tsv(
        &String::from_utf8_lossy(&output.stdout),
        origin_x,
        origin_y,
        scale_x,
        scale_y,
    );

    Ok(OcrOutput {
        available: true,
        language: Some(lang.to_string()),
        full_text,
        lines,
        note: None,
    })
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn recognize_bgra_image(
    _bgra: &[u8],
    _img_width: u32,
    _img_height: u32,
    _origin_x: i32,
    _origin_y: i32,
    _physical_width: u32,
    _physical_height: u32,
    _preferred_language: Option<&str>,
) -> AppResult<OcrOutput> {
    Ok(OcrOutput {
        available: false,
        note: Some("Local OCR is not available on this platform".into()),
        ..Default::default()
    })
}

/// Lists installed Windows OCR language tags.
#[cfg(windows)]
pub fn available_ocr_languages() -> Vec<String> {
    use windows::Media::Ocr::OcrEngine;
    let mut tags = Vec::new();
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        if let Ok(count) = langs.Size() {
            for i in 0..count {
                if let Ok(lang) = langs.GetAt(i) {
                    if let Ok(tag) = lang.LanguageTag() {
                        tags.push(tag.to_string());
                    }
                }
            }
        }
    }
    tags
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
pub fn available_ocr_languages() -> Vec<String> {
    let Ok(out) = std::process::Command::new("tesseract")
        .arg("--list-langs")
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1)
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn available_ocr_languages() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_tesseract_tsv_lines() {
        let tsv = "\
level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext
5\t1\t1\t1\t1\t1\t10\t20\t40\t15\t95\tHello
5\t1\t1\t1\t1\t2\t55\t20\t50\t15\t94\tLinux
5\t1\t1\t1\t2\t1\t10\t50\t60\t15\t92\tSkydive
";
        let (full, lines) = parse_tesseract_tsv(tsv, 0, 0, 2.0, 2.0);
        assert_eq!(full, "Hello Linux\nSkydive");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello Linux");
        assert_eq!((lines[0].x, lines[0].y, lines[0].width), (20, 40, 190));
    }
}
