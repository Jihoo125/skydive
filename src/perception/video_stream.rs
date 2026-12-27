use crate::ai::AiImage;
use crate::models::{CaptureSettings, ObservationPermissions};
use crate::perception::capture::{capture_screen, dhash_distance, CapturedFrame};
use crate::perception::find_blocked_window_match;
use crate::perception::windows_info::get_foreground_window;
use base64::Engine;
use chrono::{DateTime, Utc};
use image::{DynamicImage, GenericImageView, ImageBuffer, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How chronological video-stream frames are packaged for the configured AI model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoStreamMode {
    /// Sends ordered motion-filtered keyframes (`[t-Ns, ..., CURRENT]`) as multi-image parts
    /// (works across OpenAI Chat Completions, Responses, Anthropic, Gemini & local Qwen-VL).
    TemporalFrames,
    /// Stitches chronological keyframes into a single labeled storyboard contact sheet
    /// (ideal for endpoints or models limited to 1 image per turn).
    ContactSheet,
}

impl Default for VideoStreamMode {
    fn default() -> Self {
        Self::TemporalFrames
    }
}

impl VideoStreamMode {
    pub fn parse_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "contact_sheet" | "storyboard" | "grid" | "strip" => Self::ContactSheet,
            _ => Self::TemporalFrames,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TemporalFrames => "temporal_frames",
            Self::ContactSheet => "contact_sheet",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::TemporalFrames => "Temporal Multi-Frame Stream",
            Self::ContactSheet => "Storyboard Contact Sheet (1 Image)",
        }
    }
}

/// A single timestamped, motion-scored frame in the desktop video stream ring buffer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoFrame {
    pub seq: u64,
    pub captured_at: DateTime<Utc>,
    pub width: u32,
    pub height: u32,
    pub mime_type: String,
    pub base64_data: String,
    pub perceptual_hash: String,
    pub motion_delta: u32,
}

impl VideoFrame {
    pub fn from_captured(frame: &CapturedFrame, seq: u64, motion_delta: u32) -> Self {
        Self {
            seq,
            captured_at: Utc::now(),
            width: frame.encoded_width,
            height: frame.encoded_height,
            mime_type: frame.mime_type.clone(),
            base64_data: frame.base64_data.clone(),
            perceptual_hash: frame.perceptual_hash.clone(),
            motion_delta,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoStreamTelemetry {
    pub active: bool,
    pub mode: VideoStreamMode,
    pub target_fps: f32,
    pub frames_captured: u64,
    pub frames_skipped_static: u64,
    pub buffered_frames: usize,
    pub last_motion_delta: u32,
}

struct BufferInner {
    capacity: usize,
    min_motion_delta: u32,
    frames: VecDeque<VideoFrame>,
    seq_counter: u64,
    frames_skipped_static: u64,
    last_motion_delta: u32,
    active: bool,
    mode: VideoStreamMode,
    target_fps: f32,
}

/// Thread-safe, motion-filtered temporal frame ring buffer for video-streaming vision models.
#[derive(Clone)]
pub struct VideoStreamBuffer {
    inner: Arc<Mutex<BufferInner>>,
}

impl VideoStreamBuffer {
    pub fn new(capacity: usize, min_motion_delta: u32, mode: VideoStreamMode, target_fps: f32) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BufferInner {
                capacity: capacity.clamp(2, 16),
                min_motion_delta,
                frames: VecDeque::with_capacity(capacity.clamp(2, 16)),
                seq_counter: 0,
                frames_skipped_static: 0,
                last_motion_delta: 0,
                active: false,
                mode,
                target_fps: target_fps.clamp(0.25, 5.0),
            })),
        }
    }

    pub fn set_active(&self, active: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.active = active;
        }
    }

    pub fn telemetry(&self) -> VideoStreamTelemetry {
        let g = self.inner.lock().expect("video stream buffer mutex poisoned");
        VideoStreamTelemetry {
            active: g.active,
            mode: g.mode,
            target_fps: g.target_fps,
            frames_captured: g.seq_counter,
            frames_skipped_static: g.frames_skipped_static,
            buffered_frames: g.frames.len(),
            last_motion_delta: g.last_motion_delta,
        }
    }

    /// Pushes a frame only if the buffer is empty or visual motion (`dhash_distance`) meets
    /// `min_motion_delta`, preventing static desktop seconds from consuming model vision tokens.
    pub fn push_if_changed(&self, captured: &CapturedFrame) -> bool {
        let mut g = self.inner.lock().expect("video stream buffer mutex poisoned");
        let delta = g
            .frames
            .back()
            .map(|prev| dhash_distance(&prev.perceptual_hash, &captured.perceptual_hash))
            .unwrap_or(64);

        if !g.frames.is_empty() && delta < g.min_motion_delta {
            g.frames_skipped_static += 1;
            return false;
        }

        g.seq_counter += 1;
        g.last_motion_delta = delta;
        let vf = VideoFrame::from_captured(captured, g.seq_counter, delta);
        if g.frames.len() >= g.capacity {
            g.frames.pop_front();
        }
        g.frames.push_back(vf);
        true
    }

    /// Pushes a pre-built `VideoFrame` (useful for deterministic unit tests and custom pipelines).
    pub fn push_video_frame_if_changed(&self, mut frame: VideoFrame) -> bool {
        let mut g = self.inner.lock().expect("video stream buffer mutex poisoned");
        let delta = g
            .frames
            .back()
            .map(|prev| dhash_distance(&prev.perceptual_hash, &frame.perceptual_hash))
            .unwrap_or(64);
        if !g.frames.is_empty() && delta < g.min_motion_delta {
            g.frames_skipped_static += 1;
            return false;
        }
        g.seq_counter += 1;
        frame.seq = g.seq_counter;
        frame.motion_delta = delta;
        g.last_motion_delta = delta;
        if g.frames.len() >= g.capacity {
            g.frames.pop_front();
        }
        g.frames.push_back(frame);
        true
    }

    /// Packages up to `max_frames` chronological frames (recent motion history + `current_frame`)
    /// into model-ready `AiImage` attachments and an explanatory temporal context header.
    pub fn build_model_attachments(
        &self,
        current_frame: &CapturedFrame,
        max_frames: usize,
        mode: VideoStreamMode,
    ) -> (Vec<AiImage>, String) {
        let limit = max_frames.clamp(1, 8);
        let now = Utc::now();

        // Collect recent distinct historical keyframes whose hash differs from current_frame
        let history: Vec<VideoFrame> = {
            let g = self.inner.lock().expect("video stream buffer mutex poisoned");
            let want_hist = limit.saturating_sub(1);
            let mut distinct: Vec<VideoFrame> = g
                .frames
                .iter()
                .filter(|f| dhash_distance(&f.perceptual_hash, &current_frame.perceptual_hash) >= 1)
                .cloned()
                .collect();
            if distinct.len() > want_hist {
                let start = distinct.len() - want_hist;
                distinct.drain(0..start);
            }
            distinct
        };

        let mut sequence: Vec<VideoFrame> = history;
        sequence.push(VideoFrame::from_captured(current_frame, 0, 0));

        if sequence.len() == 1 {
            let cur = &sequence[0];
            return (
                vec![AiImage {
                    mime_type: cur.mime_type.clone(),
                    base64_data: cur.base64_data.clone(),
                    detail: Some("auto".into()),
                }],
                "VIDEO STREAM ACTIVE: Initial frame captured (1/1 — CURRENT desktop state).".into(),
            );
        }

        let mut legend_parts = Vec::with_capacity(sequence.len());
        let total = sequence.len();
        for (i, f) in sequence.iter().enumerate() {
            if i + 1 == total {
                legend_parts.push(format!("Frame {} [CURRENT t=0.0s]", i + 1));
            } else {
                let age_s = (now - f.captured_at).num_milliseconds().max(0) as f64 / 1000.0;
                legend_parts.push(format!("Frame {} [t-{:.1}s, Δ={}]", i + 1, age_s, f.motion_delta));
            }
        }

        match mode {
            VideoStreamMode::TemporalFrames => {
                let images: Vec<AiImage> = sequence
                    .iter()
                    .enumerate()
                    .map(|(i, f)| AiImage {
                        mime_type: f.mime_type.clone(),
                        base64_data: f.base64_data.clone(),
                        detail: Some(if i + 1 == total { "high" } else { "low" }.into()),
                    })
                    .collect();
                let header = format!(
                    "VIDEO STREAM CONTEXT (Temporal Multi-Frame, {} chronological frames): {}. Observe UI motion, animations, loading transitions, and progress across frames; ALWAYS use the FINAL frame (Frame {} CURRENT) for exact x,y click coordinates.",
                    total,
                    legend_parts.join(" -> "),
                    total
                );
                (images, header)
            }
            VideoStreamMode::ContactSheet => {
                if let Some((sheet_img, cols, rows)) = stitch_contact_sheet(&sequence) {
                    let header = format!(
                        "VIDEO STREAM CONTEXT (Storyboard Contact Sheet {}x{} grid, {} chronological frames left-to-right, top-to-bottom): {}. Tile {} (bottom-right) is the CURRENT desktop state.",
                        cols,
                        rows,
                        total,
                        legend_parts.join(" -> "),
                        total
                    );
                    (vec![sheet_img], header)
                } else {
                    // Graceful fallback to final crisp frame if decoding failed
                    let cur = sequence.last().unwrap();
                    (
                        vec![AiImage {
                            mime_type: cur.mime_type.clone(),
                            base64_data: cur.base64_data.clone(),
                            detail: Some("auto".into()),
                        }],
                        "VIDEO STREAM FALLBACK: Sent current desktop frame.".into(),
                    )
                }
            }
        }
    }
}

/// Stitches chronological `VideoFrame` entries into a single JPEG contact sheet image
/// with crisp separator gutters so single-image vision models can see temporal motion.
pub fn stitch_contact_sheet(frames: &[VideoFrame]) -> Option<(AiImage, u32, u32)> {
    if frames.is_empty() {
        return None;
    }
    let decoded: Vec<DynamicImage> = frames
        .iter()
        .filter_map(|f| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&f.base64_data)
                .ok()?;
            image::load_from_memory(&bytes).ok()
        })
        .collect();
    if decoded.is_empty() {
        return None;
    }

    let count = decoded.len() as u32;
    let cols: u32 = if count <= 1 {
        1
    } else if count <= 4 {
        2
    } else {
        3
    };
    let rows: u32 = (count + cols - 1) / cols;

    let (src_w, src_h) = decoded.last()?.dimensions();
    let tile_w = src_w.clamp(240, 640);
    let tile_h = ((src_h as f64 / src_w.max(1) as f64) * tile_w as f64)
        .round()
        .clamp(135.0, 480.0) as u32;
    let gutter: u32 = 4;

    let canvas_w = cols * tile_w + (cols + 1) * gutter;
    let canvas_h = rows * tile_h + (rows + 1) * gutter;
    let mut canvas: RgbaImage = ImageBuffer::from_pixel(canvas_w, canvas_h, Rgba([18, 22, 28, 255]));

    for (idx, img) in decoded.iter().enumerate() {
        let c = (idx as u32) % cols;
        let r = (idx as u32) / cols;
        let x0 = gutter + c * (tile_w + gutter);
        let y0 = gutter + r * (tile_h + gutter);
        let resized = img
            .resize_exact(tile_w, tile_h, image::imageops::FilterType::Triangle)
            .to_rgba8();
        image::imageops::overlay(&mut canvas, &resized, x0 as i64, y0 as i64);

        // Draw crisp accent border on the final (CURRENT) tile so the model immediately spots it
        let is_current = idx + 1 == decoded.len();
        let border_col = if is_current {
            Rgba([56, 189, 248, 255])
        } else {
            Rgba([71, 85, 105, 255])
        };
        for bx in 0..tile_w {
            if let Some(px) = canvas.get_pixel_mut_checked(x0 + bx, y0) {
                *px = border_col;
            }
            if let Some(px) = canvas.get_pixel_mut_checked(x0 + bx, y0 + tile_h - 1) {
                *px = border_col;
            }
        }
        for by in 0..tile_h {
            if let Some(px) = canvas.get_pixel_mut_checked(x0, y0 + by) {
                *px = border_col;
            }
            if let Some(px) = canvas.get_pixel_mut_checked(x0 + tile_w - 1, y0 + by) {
                *px = border_col;
            }
        }
    }

    let rgb = DynamicImage::ImageRgba8(canvas).to_rgb8();
    let mut out = Cursor::new(Vec::new());
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 74);
    enc.encode_image(&rgb).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(out.into_inner());

    Some((
        AiImage {
            mime_type: "image/jpeg".into(),
            base64_data: b64,
            detail: Some("high".into()),
        },
        cols,
        rows,
    ))
}

/// Spawns a lightweight background motion-stream sampler that captures compact desktop keyframes
/// while a task runs (strictly respecting blocked sensitive windows and cancellation).
pub fn spawn_background_video_sampler(
    buffer: VideoStreamBuffer,
    capture_settings: CaptureSettings,
    obs_perms: ObservationPermissions,
    cancel: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    let fps = capture_settings.video_stream_fps.clamp(0.25, 4.0);
    let interval_ms = (1000.0 / fps).round().clamp(250.0, 4000.0) as u64;
    let max_dim = capture_settings.video_stream_max_dimension.clamp(384, 1280);

    let mut stream_cap = capture_settings;
    stream_cap.max_image_dimension = max_dim;
    stream_cap.jpeg_quality = stream_cap.jpeg_quality.clamp(50, 80);
    stream_cap.image_format = "jpeg".into();

    buffer.set_active(true);

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(interval_ms));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = ticker.tick() => {}
            }

            if !obs_perms.allow_screen_capture {
                continue;
            }

            let cap_clone = stream_cap.clone();
            let perms_clone = obs_perms.clone();
            let sample = tokio::task::spawn_blocking(move || {
                // Privacy shield: never sample frames while a blocked sensitive window is active
                if let Some(win) = get_foreground_window() {
                    if find_blocked_window_match(&win, &perms_clone.blocked_window_patterns).is_some()
                    {
                        return None;
                    }
                }
                capture_screen(&cap_clone, Some(max_dim))
                    .ok()
                    .map(|(bundle, _)| bundle.frame)
            })
            .await
            .ok()
            .flatten();

            if let Some(frame) = sample {
                buffer.push_if_changed(&frame);
            }
        }
        buffer.set_active(false);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_jpeg_b64(w: u32, h: u32, rgb: [u8; 3]) -> String {
        let img = ImageBuffer::from_pixel(w, h, image::Rgb(rgb));
        let mut cur = Cursor::new(Vec::new());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cur, 75);
        enc.encode_image(&img).unwrap();
        base64::engine::general_purpose::STANDARD.encode(cur.into_inner())
    }

    fn mock_captured(hash: &str, rgb: [u8; 3]) -> CapturedFrame {
        let b64 = make_solid_jpeg_b64(320, 180, rgb);
        CapturedFrame {
            monitor_id: "monitor-1".into(),
            origin_x: 0,
            origin_y: 0,
            physical_width: 320,
            physical_height: 180,
            encoded_width: 320,
            encoded_height: 180,
            mime_type: "image/jpeg".into(),
            byte_size: b64.len(),
            base64_data: b64,
            perceptual_hash: hash.into(),
            captured_at: Utc::now(),
        }
    }

    #[test]
    fn filters_static_frames_and_packages_temporal_multi_frame_sequence() {
        let buf = VideoStreamBuffer::new(4, 2, VideoStreamMode::TemporalFrames, 1.5);
        let f1 = mock_captured("0000000000000000", [20, 30, 40]);
        let f1_dup = mock_captured("0000000000000000", [20, 30, 40]);
        let f2 = mock_captured("000000000000ffff", [80, 120, 160]);
        let f3_cur = mock_captured("ffffffffffffffff", [200, 210, 220]);

        assert!(buf.push_if_changed(&f1));
        assert!(!buf.push_if_changed(&f1_dup), "identical frame should be skipped");
        assert!(buf.push_if_changed(&f2));

        let tel = buf.telemetry();
        assert_eq!(tel.frames_captured, 2);
        assert_eq!(tel.frames_skipped_static, 1);
        assert_eq!(tel.buffered_frames, 2);

        let (imgs, legend) =
            buf.build_model_attachments(&f3_cur, 4, VideoStreamMode::TemporalFrames);
        assert_eq!(imgs.len(), 3);
        assert_eq!(imgs[0].detail.as_deref(), Some("low"));
        assert_eq!(imgs[2].detail.as_deref(), Some("high"));
        assert!(legend.contains("Temporal Multi-Frame"));
        assert!(legend.contains("Frame 3 [CURRENT"));
    }

    #[test]
    fn stitches_contact_sheet_storyboard_into_single_valid_jpeg() {
        let buf = VideoStreamBuffer::new(4, 2, VideoStreamMode::ContactSheet, 1.0);
        buf.push_if_changed(&mock_captured("0000000000000000", [255, 0, 0]));
        buf.push_if_changed(&mock_captured("0000ffff0000ffff", [0, 255, 0]));
        let cur = mock_captured("ffffffffffffffff", [0, 0, 255]);

        let (imgs, legend) = buf.build_model_attachments(&cur, 4, VideoStreamMode::ContactSheet);
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].mime_type, "image/jpeg");
        assert!(legend.contains("Contact Sheet 2x2"));

        let decoded_bytes = base64::engine::general_purpose::STANDARD
            .decode(&imgs[0].base64_data)
            .unwrap();
        let decoded_img = image::load_from_memory(&decoded_bytes).unwrap();
        assert!(decoded_img.width() >= 480);
        assert!(decoded_img.height() >= 270);
    }
}
