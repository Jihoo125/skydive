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

#[cfg(not(windows))]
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
        note: Some("Windows OCR is only available on Windows 10/11".into()),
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

#[cfg(not(windows))]
pub fn available_ocr_languages() -> Vec<String> {
    Vec::new()
}
