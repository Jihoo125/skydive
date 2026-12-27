use crate::error::{AppError, AppResult};
use crate::models::CaptureSettings;
use base64::Engine;
use chrono::{DateTime, Utc};
use image::{DynamicImage, ImageBuffer, ImageFormat, Rgba};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: u32,
    pub work_height: u32,
    pub scale_factor: f64,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedFrame {
    pub monitor_id: String,
    pub origin_x: i32,
    pub origin_y: i32,
    pub physical_width: u32,
    pub physical_height: u32,
    pub encoded_width: u32,
    pub encoded_height: u32,
    pub mime_type: String,
    pub base64_data: String,
    pub byte_size: usize,
    pub perceptual_hash: String,
    pub captured_at: DateTime<Utc>,
}

/// Transient capture holding encoded frame plus resized RGBA/BGRA pixels for OCR and sensitive-region blur.
pub struct CapturedFrameBundle {
    pub frame: CapturedFrame,
    pub resized_rgba: Vec<u8>,
    pub ocr_bgra: Vec<u8>,
    pub ocr_width: u32,
    pub ocr_height: u32,
}

/// Maps coordinates in the encoded screenshot back to physical virtual desktop coordinates.
pub fn map_image_to_desktop(frame: &CapturedFrame, img_x: i32, img_y: i32) -> (i32, i32) {
    if frame.encoded_width == 0 || frame.encoded_height == 0 {
        return (frame.origin_x + img_x, frame.origin_y + img_y);
    }
    let scale_x = frame.physical_width as f64 / frame.encoded_width as f64;
    let scale_y = frame.physical_height as f64 / frame.encoded_height as f64;
    let dx = frame.origin_x + (img_x as f64 * scale_x).round() as i32;
    let dy = frame.origin_y + (img_y as f64 * scale_y).round() as i32;
    (dx, dy)
}

/// Computes a 64-bit difference hash (dHash) over a 9x8 grayscale thumbnail for fast change detection.
pub fn compute_dhash(img: &DynamicImage) -> String {
    let gray = img
        .resize_exact(9, 8, image::imageops::FilterType::Triangle)
        .to_luma8();
    let mut bits: u64 = 0;
    let mut bit_idx = 0;
    for y in 0..8 {
        for x in 0..8 {
            let left = gray.get_pixel(x, y)[0];
            let right = gray.get_pixel(x + 1, y)[0];
            if left > right {
                bits |= 1u64 << bit_idx;
            }
            bit_idx += 1;
        }
    }
    format!("{:016x}", bits)
}

/// Returns the Hamming distance (0..=64) between two hex dHash values.
pub fn dhash_distance(a: &str, b: &str) -> u32 {
    let Ok(va) = u64::from_str_radix(a, 16) else {
        return 64;
    };
    let Ok(vb) = u64::from_str_radix(b, 16) else {
        return 64;
    };
    (va ^ vb).count_ones()
}

/// Encodes an RGBA image buffer with configurable max dimension and JPEG/PNG compression.
pub fn encode_rgba_capture(
    rgba_pixels: Vec<u8>,
    physical_width: u32,
    physical_height: u32,
    origin_x: i32,
    origin_y: i32,
    monitor_id: String,
    settings: &CaptureSettings,
    max_dim_override: Option<u32>,
) -> AppResult<CapturedFrameBundle> {
    let img_buf: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(physical_width, physical_height, rgba_pixels).ok_or_else(|| {
            AppError::Perception("Invalid RGBA buffer size for captured frame".into())
        })?;

    let dynamic = DynamicImage::ImageRgba8(img_buf);
    let max_dim = max_dim_override
        .map(|m| m.min(settings.max_image_dimension.max(320)))
        .unwrap_or_else(|| settings.max_image_dimension.max(320));

    let resized = if physical_width > max_dim || physical_height > max_dim {
        dynamic.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        dynamic
    };

    let encoded_width = resized.width();
    let encoded_height = resized.height();
    let perceptual_hash = compute_dhash(&resized);

    // Prepare BGRA bytes at the resized resolution for fast native OCR
    let resized_rgba = resized.to_rgba8();
    let mut ocr_bgra = Vec::with_capacity((encoded_width * encoded_height * 4) as usize);
    for px in resized_rgba.pixels() {
        ocr_bgra.push(px[2]); // B
        ocr_bgra.push(px[1]); // G
        ocr_bgra.push(px[0]); // R
        ocr_bgra.push(px[3]); // A
    }

    let use_png = settings.image_format.eq_ignore_ascii_case("png");
    let mut encoded_bytes = Cursor::new(Vec::new());
    let mime_type = if use_png {
        resized
            .write_to(&mut encoded_bytes, ImageFormat::Png)
            .map_err(|e| AppError::Perception(format!("PNG encoding failed: {}", e)))?;
        "image/png".to_string()
    } else {
        let rgb = resized.to_rgb8();
        let quality = settings.jpeg_quality.clamp(35, 98);
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded_bytes, quality);
        encoder
            .encode_image(&rgb)
            .map_err(|e| AppError::Perception(format!("JPEG encoding failed: {}", e)))?;
        "image/jpeg".to_string()
    };

    let raw = encoded_bytes.into_inner();
    let byte_size = raw.len();
    let base64_data = base64::engine::general_purpose::STANDARD.encode(&raw);

    Ok(CapturedFrameBundle {
        frame: CapturedFrame {
            monitor_id,
            origin_x,
            origin_y,
            physical_width,
            physical_height,
            encoded_width,
            encoded_height,
            mime_type,
            base64_data,
            byte_size,
            perceptual_hash,
            captured_at: Utc::now(),
        },
        resized_rgba: resized_rgba.into_raw(),
        ocr_bgra,
        ocr_width: encoded_width,
        ocr_height: encoded_height,
    })
}

/// Re-encodes an already-resized RGBA buffer (e.g., after applying sensitive-region pixel blur).
pub fn reencode_blurred_frame(
    bundle: &mut CapturedFrameBundle,
    settings: &CaptureSettings,
) -> AppResult<()> {
    let img_buf: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(
        bundle.frame.encoded_width,
        bundle.frame.encoded_height,
        bundle.resized_rgba.clone(),
    )
    .ok_or_else(|| AppError::Perception("Invalid resized RGBA buffer during blur re-encode".into()))?;
    let dynamic = DynamicImage::ImageRgba8(img_buf);

    let use_png = settings.image_format.eq_ignore_ascii_case("png");
    let mut encoded_bytes = Cursor::new(Vec::new());
    if use_png {
        dynamic
            .write_to(&mut encoded_bytes, ImageFormat::Png)
            .map_err(|e| AppError::Perception(format!("PNG re-encoding failed: {}", e)))?;
    } else {
        let rgb = dynamic.to_rgb8();
        let quality = settings.jpeg_quality.clamp(35, 98);
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded_bytes, quality);
        encoder
            .encode_image(&rgb)
            .map_err(|e| AppError::Perception(format!("JPEG re-encoding failed: {}", e)))?;
    }

    let raw = encoded_bytes.into_inner();
    bundle.frame.byte_size = raw.len();
    bundle.frame.base64_data = base64::engine::general_purpose::STANDARD.encode(&raw);
    Ok(())
}

#[cfg(windows)]
pub fn list_monitors() -> AppResult<Vec<MonitorInfo>> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let monitors = &mut *(data.0 as *mut Vec<MonitorInfo>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut _ as *mut _).as_bool() {
            let mut dpi_x: u32 = 96;
            let mut dpi_y: u32 = 96;
            let _ = GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            let scale_factor = (dpi_x as f64 / 96.0).max(0.5);

            let rc = info.monitorInfo.rcMonitor;
            let work = info.monitorInfo.rcWork;
            let is_primary = (info.monitorInfo.dwFlags & 1) != 0;

            let name_len = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let device_name = String::from_utf16_lossy(&info.szDevice[..name_len]);
            let idx = monitors.len() + 1;

            monitors.push(MonitorInfo {
                id: format!("monitor-{}", idx),
                name: if is_primary {
                    format!("Display {} (Primary) [{}]", idx, device_name)
                } else {
                    format!("Display {} [{}]", idx, device_name)
                },
                x: rc.left,
                y: rc.top,
                width: (rc.right - rc.left).max(0) as u32,
                height: (rc.bottom - rc.top).max(0) as u32,
                work_x: work.left,
                work_y: work.top,
                work_width: (work.right - work.left).max(0) as u32,
                work_height: (work.bottom - work.top).max(0) as u32,
                scale_factor,
                is_primary,
            });
        }
        BOOL(1)
    }

    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let ok = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_proc),
            LPARAM(&mut monitors as *mut _ as isize),
        );
        if !ok.as_bool() && monitors.is_empty() {
            return Err(AppError::Perception("EnumDisplayMonitors failed".into()));
        }
    }
    Ok(monitors)
}

/// Parses `xrandr --query` connected display lines into `MonitorInfo` entries.
pub fn parse_xrandr_monitors(output: &str) -> Vec<MonitorInfo> {
    let re = regex::Regex::new(r"^(\S+)\s+connected\s+(?:(primary)\s+)?(\d+)x(\d+)\+(-?\d+)\+(-?\d+)")
        .expect("valid xrandr regex");
    let mut monitors = Vec::new();
    for line in output.lines() {
        if let Some(cap) = re.captures(line.trim()) {
            let dev = cap.get(1).map(|m| m.as_str()).unwrap_or("Display");
            let is_primary = cap.get(2).is_some();
            let width: u32 = cap.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(1920);
            let height: u32 = cap.get(4).and_then(|m| m.as_str().parse().ok()).unwrap_or(1080);
            let x: i32 = cap.get(5).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            let y: i32 = cap.get(6).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            let idx = monitors.len() + 1;
            monitors.push(MonitorInfo {
                id: format!("monitor-{}", idx),
                name: if is_primary {
                    format!("Display {} (Primary) [{}]", idx, dev)
                } else {
                    format!("Display {} [{}]", idx, dev)
                },
                x,
                y,
                width,
                height,
                work_x: x,
                work_y: y,
                work_width: width,
                work_height: height,
                scale_factor: 1.0,
                is_primary,
            });
        }
    }
    if !monitors.is_empty() && !monitors.iter().any(|m| m.is_primary) {
        monitors[0].is_primary = true;
    }
    monitors
}

/// Parses `wlr-randr` Wayland output text into `MonitorInfo` entries.
pub fn parse_wlr_randr_monitors(output: &str) -> Vec<MonitorInfo> {
    let mut monitors = Vec::new();
    let mode_re =
        regex::Regex::new(r"(\d+)x(\d+)\s+px.*\([^)]*\bcurrent\b[^)]*\)").expect("valid wlr mode regex");
    let pos_re = regex::Regex::new(r"Position:\s*(-?\d+),(-?\d+)").expect("valid wlr pos regex");
    let scale_re = regex::Regex::new(r"Scale:\s*([0-9]+(?:\.[0-9]+)?)").expect("valid wlr scale regex");

    let mut cur_name: Option<String> = None;
    let mut cur_enabled = true;
    let mut cur_w: u32 = 0;
    let mut cur_h: u32 = 0;
    let mut cur_x: i32 = 0;
    let mut cur_y: i32 = 0;
    let mut cur_scale: f64 = 1.0;

    let flush = |monitors: &mut Vec<MonitorInfo>,
                 name: &mut Option<String>,
                 enabled: bool,
                 w: u32,
                 h: u32,
                 x: i32,
                 y: i32,
                 scale: f64| {
        if let Some(dev) = name.take() {
            if enabled && w > 0 && h > 0 {
                let idx = monitors.len() + 1;
                let is_primary = idx == 1;
                monitors.push(MonitorInfo {
                    id: format!("monitor-{}", idx),
                    name: if is_primary {
                        format!("Display {} (Primary) [{}]", idx, dev)
                    } else {
                        format!("Display {} [{}]", idx, dev)
                    },
                    x,
                    y,
                    width: w,
                    height: h,
                    work_x: x,
                    work_y: y,
                    work_width: w,
                    work_height: h,
                    scale_factor: scale.max(0.5),
                    is_primary,
                });
            }
        }
    };

    for raw in output.lines() {
        if !raw.starts_with(' ') && !raw.starts_with('\t') && !raw.trim().is_empty() {
            flush(
                &mut monitors,
                &mut cur_name,
                cur_enabled,
                cur_w,
                cur_h,
                cur_x,
                cur_y,
                cur_scale,
            );
            let dev = raw.split_whitespace().next().unwrap_or("Display").to_string();
            cur_name = Some(dev);
            cur_enabled = true;
            cur_w = 0;
            cur_h = 0;
            cur_x = 0;
            cur_y = 0;
            cur_scale = 1.0;
            continue;
        }
        let line = raw.trim();
        if line.starts_with("Enabled:") && line.contains("no") {
            cur_enabled = false;
        } else if let Some(cap) = mode_re.captures(line) {
            cur_w = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            cur_h = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        } else if let Some(cap) = pos_re.captures(line) {
            cur_x = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            cur_y = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        } else if let Some(cap) = scale_re.captures(line) {
            cur_scale = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(1.0);
        }
    }

    flush(
        &mut monitors,
        &mut cur_name,
        cur_enabled,
        cur_w,
        cur_h,
        cur_x,
        cur_y,
        cur_scale,
    );
    monitors
}

#[cfg(target_os = "linux")]
pub fn list_monitors() -> AppResult<Vec<MonitorInfo>> {
    if let Ok(out) = std::process::Command::new("xrandr").arg("--query").output() {
        if out.status.success() {
            let parsed = parse_xrandr_monitors(&String::from_utf8_lossy(&out.stdout));
            if !parsed.is_empty() {
                return Ok(parsed);
            }
        }
    }
    if let Ok(out) = std::process::Command::new("wlr-randr").output() {
        if out.status.success() {
            let parsed = parse_wlr_randr_monitors(&String::from_utf8_lossy(&out.stdout));
            if !parsed.is_empty() {
                return Ok(parsed);
            }
        }
    }
    Ok(vec![MonitorInfo {
        id: "monitor-1".into(),
        name: "Primary Display [Linux]".into(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        work_x: 0,
        work_y: 0,
        work_width: 1920,
        work_height: 1040,
        scale_factor: 1.0,
        is_primary: true,
    }])
}

/// Parses `system_profiler SPDisplaysDataType -json` output into `MonitorInfo` entries on macOS.
pub fn parse_macos_displays_json(raw_json: &str) -> Vec<MonitorInfo> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };
    let Some(gpus) = val.get("SPDisplaysDataType").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let dim_re = regex::Regex::new(r"(\d+)\s*x\s*(\d+)").expect("valid macos dim regex");
    let mut monitors = Vec::new();
    let mut cursor_x = 0i32;

    for gpu in gpus {
        let Some(ndrvs) = gpu.get("spdisplays_ndrvs").and_then(|v| v.as_array()) else {
            continue;
        };
        for disp in ndrvs {
            let name_raw = disp
                .get("_name")
                .and_then(|v| v.as_str())
                .unwrap_or("Display");
            let is_primary = disp
                .get("spdisplays_main")
                .and_then(|v| v.as_str())
                .map(|s| s.eq_ignore_ascii_case("spdisplays_yes"))
                .unwrap_or(false);
            let pixels_str = disp
                .get("_spdisplays_pixels")
                .or_else(|| disp.get("spdisplays_resolution"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let res_str = disp
                .get("_spdisplays_resolution")
                .or_else(|| disp.get("spdisplays_resolution"))
                .and_then(|v| v.as_str())
                .unwrap_or(pixels_str);

            let (phys_w, phys_h) = dim_re
                .captures(pixels_str)
                .map(|c| {
                    (
                        c[1].parse::<u32>().unwrap_or(1440),
                        c[2].parse::<u32>().unwrap_or(900),
                    )
                })
                .unwrap_or((1440, 900));
            let (log_w, log_h) = dim_re
                .captures(res_str)
                .map(|c| {
                    (
                        c[1].parse::<u32>().unwrap_or(phys_w),
                        c[2].parse::<u32>().unwrap_or(phys_h),
                    )
                })
                .unwrap_or((phys_w, phys_h));

            let is_retina = res_str.to_ascii_lowercase().contains("retina")
                || pixels_str.to_ascii_lowercase().contains("retina");
            let (w, h, scale) = if phys_w > log_w && log_w > 0 {
                (log_w, log_h, (phys_w as f64 / log_w as f64).clamp(1.0, 3.0))
            } else if is_retina && phys_w >= 2048 {
                (phys_w / 2, phys_h / 2, 2.0)
            } else {
                (phys_w.max(320), phys_h.max(240), 1.0)
            };

            let idx = monitors.len() + 1;
            let x = if is_primary { 0 } else { cursor_x };
            monitors.push(MonitorInfo {
                id: format!("monitor-{}", idx),
                name: if is_primary {
                    format!("Display {} (Primary) [{}]", idx, name_raw)
                } else {
                    format!("Display {} [{}]", idx, name_raw)
                },
                x,
                y: 0,
                width: w,
                height: h,
                work_x: x,
                work_y: 25,
                work_width: w,
                work_height: h.saturating_sub(25).max(200),
                scale_factor: scale,
                is_primary,
            });
            cursor_x = cursor_x.saturating_add(w as i32);
        }
    }
    if !monitors.is_empty() && !monitors.iter().any(|m| m.is_primary) {
        monitors[0].is_primary = true;
    }
    monitors
}

#[cfg(target_os = "macos")]
pub fn list_monitors() -> AppResult<Vec<MonitorInfo>> {
    if let Ok(out) = std::process::Command::new("/usr/sbin/system_profiler")
        .args(["SPDisplaysDataType", "-json"])
        .output()
    {
        if out.status.success() {
            let parsed = parse_macos_displays_json(&String::from_utf8_lossy(&out.stdout));
            if !parsed.is_empty() {
                return Ok(parsed);
            }
        }
    }
    Ok(vec![MonitorInfo {
        id: "monitor-1".into(),
        name: "Primary Display [macOS]".into(),
        x: 0,
        y: 0,
        width: 1440,
        height: 900,
        work_x: 0,
        work_y: 25,
        work_width: 1440,
        work_height: 875,
        scale_factor: 1.0,
        is_primary: true,
    }])
}

/// Parses Android `wm size` and `wm density` output into a high-DPI `MonitorInfo`.
pub fn parse_android_wm_display(size_out: &str, density_out: &str) -> MonitorInfo {
    let dim_re = regex::Regex::new(r"(\d+)\s*x\s*(\d+)").expect("valid android wm size regex");
    let num_re = regex::Regex::new(r"(\d+)").expect("valid android wm density regex");

    // Prefer Override size over Physical size when both are printed
    let mut dims: Option<(u32, u32)> = None;
    for line in size_out.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(c) = dim_re.captures(line) {
            let pair = (
                c[1].parse::<u32>().unwrap_or(1080).max(240),
                c[2].parse::<u32>().unwrap_or(2400).max(240),
            );
            if lower.contains("override") || dims.is_none() {
                dims = Some(pair);
            }
        }
    }
    let (w, h) = dims.unwrap_or((1080, 2400));

    let mut dpi: Option<u32> = None;
    for line in density_out.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(c) = num_re.captures(line) {
            let val = c[1].parse::<u32>().unwrap_or(420).clamp(120, 640);
            if lower.contains("override") || dpi.is_none() {
                dpi = Some(val);
            }
        }
    }
    let scale = (dpi.unwrap_or(420) as f64 / 160.0).clamp(0.75, 4.0);

    MonitorInfo {
        id: "android-display-0".into(),
        name: format!("Android Display ({}x{} @ {}dpi)", w, h, dpi.unwrap_or(420)),
        x: 0,
        y: 0,
        width: w,
        height: h,
        work_x: 0,
        work_y: 0,
        work_width: w,
        work_height: h,
        scale_factor: scale,
        is_primary: true,
    }
}

#[cfg(target_os = "android")]
pub fn list_monitors() -> AppResult<Vec<MonitorInfo>> {
    let size_out = std::process::Command::new("/system/bin/wm")
        .arg("size")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let density_out = std::process::Command::new("/system/bin/wm")
        .arg("density")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    Ok(vec![parse_android_wm_display(&size_out, &density_out)])
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn list_monitors() -> AppResult<Vec<MonitorInfo>> {
    Ok(vec![MonitorInfo {
        id: "monitor-1".into(),
        name: "Primary Display".into(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        work_x: 0,
        work_y: 0,
        work_width: 1920,
        work_height: 1040,
        scale_factor: 1.0,
        is_primary: true,
    }])
}

#[cfg(windows)]
pub fn capture_desktop_region_rgba(x: i32, y: i32, width: u32, height: u32) -> AppResult<Vec<u8>> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
        DIB_RGB_COLORS, SRCCOPY,
    };

    if width == 0 || height == 0 {
        return Err(AppError::Perception(
            "Capture region width and height must be > 0".into(),
        ));
    }

    unsafe {
        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return Err(AppError::Perception("GetDC(desktop) failed".into()));
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            ReleaseDC(HWND::default(), screen_dc);
            return Err(AppError::Perception("CreateCompatibleDC failed".into()));
        }

        let bitmap = CreateCompatibleBitmap(screen_dc, width as i32, height as i32);
        if bitmap.is_invalid() {
            let _ = DeleteDC(mem_dc);
            ReleaseDC(HWND::default(), screen_dc);
            return Err(AppError::Perception("CreateCompatibleBitmap failed".into()));
        }

        let old_obj = SelectObject(mem_dc, bitmap);
        let blt_res = BitBlt(
            mem_dc,
            0,
            0,
            width as i32,
            height as i32,
            screen_dc,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default(); 1],
        };

        let mut bgra = vec![0u8; (width as usize) * (height as usize) * 4];
        let scanlines = if blt_res.is_ok() {
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                height,
                Some(bgra.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        // Always clean up GDI handles
        SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND::default(), screen_dc);

        if blt_res.is_err() || scanlines == 0 {
            return Err(AppError::Perception(
                "Win32 BitBlt/GetDIBits screen capture failed".into(),
            ));
        }

        // Convert BGRA -> RGBA (forcing opaque alpha 255 for captured desktop surface)
        for chunk in bgra.chunks_exact_mut(4) {
            chunk.swap(0, 2);
            chunk[3] = 255;
        }
        Ok(bgra)
    }
}

/// Creates a private (`0700`) per-user temporary file path on Unix (Linux & macOS) so transient
/// desktop screenshots and OCR buffers are never placed in world-readable `/tmp`.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
pub(crate) fn private_linux_temp_file(prefix: &str, ext: &str) -> AppResult<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let base_dir = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|d| std::path::PathBuf::from(d).join("open-skydive"))
        .unwrap_or_else(|| crate::cli::default_app_data_dir().join(".tmp"));

    std::fs::create_dir_all(&base_dir)?;
    let _ = std::fs::set_permissions(&base_dir, std::fs::Permissions::from_mode(0o700));
    Ok(base_dir.join(format!(
        "open-skydive-{}-{}.{}",
        prefix,
        uuid::Uuid::new_v4(),
        ext
    )))
}

#[cfg(target_os = "linux")]
pub fn capture_desktop_region_rgba(x: i32, y: i32, width: u32, height: u32) -> AppResult<Vec<u8>> {
    use std::process::Command;

    if width == 0 || height == 0 {
        return Err(AppError::Perception(
            "Capture region width and height must be > 0".into(),
        ));
    }

    let tmp_path = private_linux_temp_file("cap", "png")?;
    let tmp_str = tmp_path.to_string_lossy().to_string();
    let wayland = std::env::var("WAYLAND_DISPLAY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);

    let mut captured_full = false;
    let mut ok = false;

    if wayland {
        let geom = format!("{},{} {}x{}", x, y, width, height);
        if Command::new("grim")
            .args(["-g", &geom, &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
        } else if Command::new("grim")
            .arg(&tmp_str)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
            captured_full = true;
        }
    }

    if !ok {
        let maim_geom = format!("{}x{}+{}+{}", width, height, x, y);
        if Command::new("maim")
            .args(["-g", &maim_geom, &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
        } else if Command::new("scrot")
            .args(["-o", &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
            captured_full = true;
        } else if Command::new("import")
            .args(["-window", "root", &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
            captured_full = true;
        } else if Command::new("gnome-screenshot")
            .args(["-f", &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
            captured_full = true;
        } else if Command::new("spectacle")
            .args(["-b", "-n", "-o", &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.exists()
        {
            ok = true;
            captured_full = true;
        }
    }

    if !ok {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Perception(
            "Linux screen capture requires a screenshot tool: install 'scrot' or 'maim' (X11), or 'grim' (Wayland).".into(),
        ));
    }

    let img_res = image::open(&tmp_path);
    let _ = std::fs::remove_file(&tmp_path);
    let mut img = img_res.map_err(|e| {
        AppError::Perception(format!("Failed decoding Linux screenshot PNG: {}", e))
    })?;

    if captured_full {
        let cx = (x.max(0) as u32).min(img.width().saturating_sub(1));
        let cy = (y.max(0) as u32).min(img.height().saturating_sub(1));
        let cw = width.min(img.width().saturating_sub(cx)).max(1);
        let ch = height.min(img.height().saturating_sub(cy)).max(1);
        img = img.crop_imm(cx, cy, cw, ch);
    }

    if img.width() != width || img.height() != height {
        img = img.resize_exact(width, height, image::imageops::FilterType::Triangle);
    }
    Ok(img.to_rgba8().into_raw())
}

#[cfg(target_os = "macos")]
pub fn capture_desktop_region_rgba(x: i32, y: i32, width: u32, height: u32) -> AppResult<Vec<u8>> {
    use std::process::Command;

    if width == 0 || height == 0 {
        return Err(AppError::Perception(
            "Capture region width and height must be > 0".into(),
        ));
    }

    let tmp_path = private_linux_temp_file("cap", "png")?;
    let tmp_str = tmp_path.to_string_lossy().to_string();
    let rect_arg = format!("{},{},{},{}", x, y, width, height);

    let mut captured_full = false;
    let mut ok = Command::new("/usr/sbin/screencapture")
        .args(["-x", "-t", "png", "-R", &rect_arg, &tmp_str])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && tmp_path.is_file();

    if !ok {
        ok = Command::new("/usr/sbin/screencapture")
            .args(["-x", "-t", "png", &tmp_str])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && tmp_path.is_file();
        captured_full = ok;
    }

    if !ok {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::Perception(
            "macOS screen capture failed. Grant Screen Recording permission to Open Skydive in System Settings -> Privacy & Security -> Screen Recording.".into(),
        ));
    }

    let img_res = image::open(&tmp_path);
    let _ = std::fs::remove_file(&tmp_path);
    let mut img = img_res.map_err(|e| {
        AppError::Perception(format!("Failed decoding macOS screenshot PNG: {}", e))
    })?;

    if captured_full {
        let cx = (x.max(0) as u32).min(img.width().saturating_sub(1));
        let cy = (y.max(0) as u32).min(img.height().saturating_sub(1));
        let cw = width.min(img.width().saturating_sub(cx)).max(1);
        let ch = height.min(img.height().saturating_sub(cy)).max(1);
        img = img.crop_imm(cx, cy, cw, ch);
    }

    if img.width() != width || img.height() != height {
        img = img.resize_exact(width, height, image::imageops::FilterType::Triangle);
    }
    Ok(img.to_rgba8().into_raw())
}

#[cfg(target_os = "android")]
pub fn capture_desktop_region_rgba(x: i32, y: i32, width: u32, height: u32) -> AppResult<Vec<u8>> {
    use std::process::Command;

    if width == 0 || height == 0 {
        return Err(AppError::Perception(
            "Capture region width and height must be > 0".into(),
        ));
    }

    let out = Command::new("/system/bin/screencap")
        .arg("-p")
        .output()
        .or_else(|_| Command::new("screencap").arg("-p").output())
        .map_err(|e| {
            AppError::Perception(format!(
                "Android screencap failed (enable MediaProjection in Open Skydive APK or run via ADB/shell): {}",
                e
            ))
        })?;

    if !out.status.success() || out.stdout.is_empty() {
        return Err(AppError::Perception(
            "Android screencap returned no image data (permission denied — grant MediaProjection or ADB shell access).".into(),
        ));
    }

    let mut img = image::load_from_memory(&out.stdout).map_err(|e| {
        AppError::Perception(format!("Failed decoding Android screencap PNG: {}", e))
    })?;

    if x > 0 || y > 0 || img.width() != width || img.height() != height {
        let cx = (x.max(0) as u32).min(img.width().saturating_sub(1));
        let cy = (y.max(0) as u32).min(img.height().saturating_sub(1));
        let cw = width.min(img.width().saturating_sub(cx)).max(1);
        let ch = height.min(img.height().saturating_sub(cy)).max(1);
        img = img.crop_imm(cx, cy, cw, ch);
    }
    if img.width() != width || img.height() != height {
        img = img.resize_exact(width, height, image::imageops::FilterType::Triangle);
    }
    Ok(img.to_rgba8().into_raw())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
pub fn capture_desktop_region_rgba(_x: i32, _y: i32, width: u32, height: u32) -> AppResult<Vec<u8>> {
    Ok(vec![24u8; (width as usize) * (height as usize) * 4])
}

/// Captures the configured monitor (or entire virtual screen) and returns an encoded frame bundle.
pub fn capture_screen(
    settings: &CaptureSettings,
    max_dim_override: Option<u32>,
) -> AppResult<(CapturedFrameBundle, Vec<MonitorInfo>)> {
    let monitors = list_monitors()?;
    if monitors.is_empty() {
        return Err(AppError::Perception("No display monitors detected".into()));
    }

    let (monitor_id, x, y, width, height) = if settings.capture_all_monitors {
        let min_x = monitors.iter().map(|m| m.x).min().unwrap_or(0);
        let min_y = monitors.iter().map(|m| m.y).min().unwrap_or(0);
        let max_x = monitors
            .iter()
            .map(|m| m.x + m.width as i32)
            .max()
            .unwrap_or(1920);
        let max_y = monitors
            .iter()
            .map(|m| m.y + m.height as i32)
            .max()
            .unwrap_or(1080);
        (
            "virtual-desktop".to_string(),
            min_x,
            min_y,
            (max_x - min_x).max(1) as u32,
            (max_y - min_y).max(1) as u32,
        )
    } else {
        let chosen = settings
            .target_monitor_id
            .as_deref()
            .and_then(|id| monitors.iter().find(|m| m.id == id))
            .or_else(|| monitors.iter().find(|m| m.is_primary))
            .unwrap_or(&monitors[0]);
        (
            chosen.id.clone(),
            chosen.x,
            chosen.y,
            chosen.width,
            chosen.height,
        )
    };

    let rgba = capture_desktop_region_rgba(x, y, width, height)?;
    let bundle = encode_rgba_capture(
        rgba,
        width,
        height,
        x,
        y,
        monitor_id,
        settings,
        max_dim_override,
    )?;
    Ok((bundle, monitors))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_scaled_multi_monitor_coordinates() {
        let frame = CapturedFrame {
            monitor_id: "monitor-2".into(),
            origin_x: 1920,
            origin_y: 0,
            physical_width: 2560,
            physical_height: 1440,
            encoded_width: 1280,
            encoded_height: 720,
            mime_type: "image/jpeg".into(),
            base64_data: String::new(),
            byte_size: 0,
            perceptual_hash: "0000000000000000".into(),
            captured_at: Utc::now(),
        };
        let (dx, dy) = map_image_to_desktop(&frame, 640, 360);
        assert_eq!((dx, dy), (1920 + 1280, 720));
    }

    #[test]
    fn dhash_detects_identical_vs_changed_images() {
        let img_a = DynamicImage::ImageRgba8(ImageBuffer::from_fn(64, 64, |x, _| {
            if x < 32 {
                Rgba([20, 20, 20, 255])
            } else {
                Rgba([240, 240, 240, 255])
            }
        }));
        let img_b = DynamicImage::ImageRgba8(ImageBuffer::from_fn(64, 64, |x, _| {
            if x < 32 {
                Rgba([240, 240, 240, 255])
            } else {
                Rgba([20, 20, 20, 255])
            }
        }));
        let ha = compute_dhash(&img_a);
        let hb = compute_dhash(&img_b);
        assert_eq!(dhash_distance(&ha, &ha), 0);
        assert!(dhash_distance(&ha, &hb) > 4);
    }

    #[cfg(windows)]
    #[test]
    fn windows_screen_capture_returns_valid_frame() {
        let settings = CaptureSettings {
            max_image_dimension: 640,
            jpeg_quality: 70,
            ..CaptureSettings::default()
        };
        let (bundle, monitors) = capture_screen(&settings, None).unwrap();
        assert!(!monitors.is_empty());
        assert!(bundle.frame.physical_width > 0);
        assert!(bundle.frame.encoded_width <= 640);
        assert!(!bundle.frame.base64_data.is_empty());
    }

    #[test]
    fn parses_linux_xrandr_multi_monitor_output() {
        let sample = "\
Screen 0: minimum 8 x 8, current 4480 x 1440, maximum 32767 x 32767
DP-1 connected primary 2560x1440+0+0 (normal left inverted right x axis y axis) 597mm x 336mm
HDMI-1 connected 1920x1080+2560+180 (normal left inverted right x axis y axis) 527mm x 296mm
DP-2 disconnected (normal left inverted right x axis y axis)
";
        let mons = parse_xrandr_monitors(sample);
        assert_eq!(mons.len(), 2);
        assert!(mons[0].is_primary);
        assert_eq!((mons[0].width, mons[0].height, mons[0].x, mons[0].y), (2560, 1440, 0, 0));
        assert!(!mons[1].is_primary);
        assert_eq!((mons[1].width, mons[1].height, mons[1].x, mons[1].y), (1920, 1080, 2560, 180));
    }

    #[test]
    fn parses_linux_wlr_randr_wayland_monitors() {
        let sample = "\
DP-1 \"Dell Inc. DELL U2723QE\"
  Enabled: yes
  Modes:
    3840x2160 px, 60.000000 Hz (preferred, current)
  Position: 0,0
  Scale: 1.500000
HDMI-A-1 \"LG Electronics\"
  Enabled: yes
  Modes:
    1920x1080 px, 60.000000 Hz (current)
  Position: 2560,0
  Scale: 1.000000
";
        let mons = parse_wlr_randr_monitors(sample);
        assert_eq!(mons.len(), 2);
        assert!(mons[0].is_primary);
        assert_eq!((mons[0].width, mons[0].height, mons[0].x, mons[0].y), (3840, 2160, 0, 0));
        assert!((mons[0].scale_factor - 1.5).abs() < 0.01);
        assert!(!mons[1].is_primary);
        assert_eq!((mons[1].width, mons[1].height, mons[1].x, mons[1].y), (1920, 1080, 2560, 0));
    }

    #[test]
    fn parses_macos_system_profiler_displays_json() {
        let sample = r#"{
            "SPDisplaysDataType": [
                {
                    "_name": "AMD Radeon Pro 5500M",
                    "spdisplays_ndrvs": [
                        {
                            "_name": "Color LCD",
                            "spdisplays_main": "spdisplays_yes",
                            "_spdisplays_pixels": "3072 x 1920",
                            "_spdisplays_resolution": "1536 x 960 Retina"
                        },
                        {
                            "_name": "DELL U2720Q",
                            "spdisplays_resolution": "2560 x 1440"
                        }
                    ]
                }
            ]
        }"#;
        let mons = parse_macos_displays_json(sample);
        assert_eq!(mons.len(), 2);
        assert!(mons[0].is_primary);
        assert_eq!((mons[0].width, mons[0].height), (1536, 960));
        assert!((mons[0].scale_factor - 2.0).abs() < 0.05);
        assert_eq!((mons[1].x, mons[1].width, mons[1].height), (1536, 2560, 1440));
    }

    #[test]
    fn parses_android_wm_size_and_density_displays() {
        let mon = parse_android_wm_display(
            "Physical size: 1080x2400\nOverride size: 1440x3120\n",
            "Physical density: 420\nOverride density: 560\n",
        );
        assert_eq!(mon.id, "android-display-0");
        assert_eq!((mon.width, mon.height), (1440, 3120));
        assert!((mon.scale_factor - 3.5).abs() < 0.05);
        assert!(mon.is_primary);
    }
}
