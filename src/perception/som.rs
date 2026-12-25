use crate::perception::privacy_blur::SensitiveRegion;
use crate::perception::uia::UiElementNode;

/// Minimal 5x7 monochrome bitmap glyphs for rendering crisp Set-of-Mark element tags (`e1`..`e99`)
/// directly onto the vision frame with zero external font dependencies.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'e' | 'E' => [0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110],
        _ => [0b00000; 7],
    }
}

fn set_px(rgba: &mut [u8], w: u32, h: u32, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let idx = ((y as u32 * w + x as u32) * 4) as usize;
    if idx + 3 < rgba.len() {
        rgba[idx] = color[0];
        rgba[idx + 1] = color[1];
        rgba[idx + 2] = color[2];
        rgba[idx + 3] = color[3];
    }
}

fn fill_rect(rgba: &mut [u8], w: u32, h: u32, x0: i32, y0: i32, rw: i32, rh: i32, color: [u8; 4]) {
    for dy in 0..rh {
        for dx in 0..rw {
            set_px(rgba, w, h, x0 + dx, y0 + dy, color);
        }
    }
}

fn stroke_rect(rgba: &mut [u8], w: u32, h: u32, x0: i32, y0: i32, rw: i32, rh: i32, color: [u8; 4]) {
    if rw <= 1 || rh <= 1 {
        return;
    }
    for dx in 0..rw {
        set_px(rgba, w, h, x0 + dx, y0, color);
        set_px(rgba, w, h, x0 + dx, y0 + rh - 1, color);
    }
    for dy in 0..rh {
        set_px(rgba, w, h, x0, y0 + dy, color);
        set_px(rgba, w, h, x0 + rw - 1, y0 + dy, color);
    }
}

fn draw_label_badge(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    x: i32,
    y: i32,
    text: &str,
    bg: [u8; 4],
    fg: [u8; 4],
) {
    let chars: Vec<char> = text.chars().take(5).collect();
    if chars.is_empty() {
        return;
    }
    let pad_x = 3i32;
    let pad_y = 2i32;
    let badge_w = pad_x * 2 + (chars.len() as i32) * 6 - 1;
    let badge_h = pad_y * 2 + 7;

    let bx = x.clamp(0, (w as i32 - badge_w).max(0));
    let by = y.clamp(0, (h as i32 - badge_h).max(0));

    fill_rect(rgba, w, h, bx, by, badge_w, badge_h, bg);
    stroke_rect(rgba, w, h, bx, by, badge_w, badge_h, [255, 255, 255, 255]);

    for (ci, ch) in chars.iter().enumerate() {
        let rows = glyph_5x7(*ch);
        let gx = bx + pad_x + (ci as i32) * 6;
        let gy = by + pad_y;
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    set_px(rgba, w, h, gx + rx, gy + ry as i32, fg);
                }
            }
        }
    }
}

fn rects_overlap(ax: i32, ay: i32, aw: i32, ah: i32, bx: i32, by: i32, bw: i32, bh: i32) -> bool {
    ax < bx + bw && ax + aw > bx && ay < by + bh && ay + ah > by
}

/// Paints compact Set-of-Mark (SoM) bounding boxes and element ID badges (`e1`, `e2`, ...)
/// directly onto the resized RGBA frame sent to vision models.
///
/// Privacy invariant: Any element overlapping a detected `SensitiveRegion` is strictly skipped
/// so sensitive blurred regions are never annotated or exposed.
pub fn annotate_som_on_rgba(
    rgba: &mut [u8],
    encoded_width: u32,
    encoded_height: u32,
    origin_x: i32,
    origin_y: i32,
    physical_width: u32,
    physical_height: u32,
    elements: &[UiElementNode],
    sensitive_regions: &[SensitiveRegion],
) -> usize {
    if encoded_width == 0 || encoded_height == 0 || physical_width == 0 || physical_height == 0 {
        return 0;
    }

    let scale_x = encoded_width as f64 / physical_width as f64;
    let scale_y = encoded_height as f64 / physical_height as f64;

    let mut annotated = 0usize;
    let mut placed_badges: Vec<(i32, i32, i32, i32)> = Vec::new();

    for el in elements {
        if annotated >= 50 {
            break;
        }
        if !el.is_enabled || el.is_offscreen || el.width < 8 || el.height < 8 {
            continue;
        }
        // Only tag interactive/actionable controls to keep the visual frame clean and legible
        if !matches!(
            el.control_type.as_str(),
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
        ) {
            continue;
        }

        // Never paint over or near a sensitive blurred region
        let hits_sensitive = sensitive_regions.iter().any(|s| {
            rects_overlap(
                el.x - 4,
                el.y - 4,
                el.width + 8,
                el.height + 8,
                s.x,
                s.y,
                s.width,
                s.height,
            )
        });
        if hits_sensitive {
            continue;
        }

        let x0 = ((el.x - origin_x) as f64 * scale_x).round() as i32;
        let y0 = ((el.y - origin_y) as f64 * scale_y).round() as i32;
        let rw = (el.width as f64 * scale_x).round().max(4.0) as i32;
        let rh = (el.height as f64 * scale_y).round().max(4.0) as i32;

        if x0 >= encoded_width as i32
            || y0 >= encoded_height as i32
            || x0 + rw <= 0
            || y0 + rh <= 0
        {
            continue;
        }

        let box_color = match el.control_type.as_str() {
            "Edit" => [245, 158, 11, 255],        // Amber for text inputs
            "Hyperlink" => [168, 85, 247, 255],   // Purple for links
            _ => [14, 165, 233, 255],             // Sky blue for buttons/menus
        };

        stroke_rect(rgba, encoded_width, encoded_height, x0, y0, rw, rh, box_color);

        // Place badge slightly above or inside top-left corner, avoiding overlapping prior badges
        let badge_w = 6 + (el.id.len().min(5) as i32) * 6;
        let badge_h = 11;
        let bx = x0.clamp(0, (encoded_width as i32 - badge_w).max(0));
        let mut by = (y0 - badge_h).max(0);
        if placed_badges
            .iter()
            .any(|&(px, py, pw, ph)| rects_overlap(bx, by, badge_w, badge_h, px, py, pw, ph))
        {
            by = (y0 + 1).clamp(0, (encoded_height as i32 - badge_h).max(0));
        }

        let badge_hits_sensitive = sensitive_regions.iter().any(|s| {
            let sx = ((s.x - origin_x) as f64 * scale_x).round() as i32;
            let sy = ((s.y - origin_y) as f64 * scale_y).round() as i32;
            let sw = (s.width as f64 * scale_x).round().max(4.0) as i32;
            let sh = (s.height as f64 * scale_y).round().max(4.0) as i32;
            rects_overlap(bx, by, badge_w, badge_h, sx, sy, sw, sh)
        });
        if !badge_hits_sensitive {
            draw_label_badge(
                rgba,
                encoded_width,
                encoded_height,
                bx,
                by,
                &el.id,
                [15, 23, 42, 255],
                [255, 255, 255, 255],
            );
            placed_badges.push((bx, by, badge_w, badge_h));
        }

        annotated += 1;
    }

    annotated
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_el(id: &str, ctrl: &str, x: i32, y: i32, w: i32, h: i32) -> UiElementNode {
        UiElementNode {
            id: id.into(),
            name: id.into(),
            control_type: ctrl.into(),
            automation_id: String::new(),
            class_name: String::new(),
            value: None,
            is_enabled: true,
            is_offscreen: false,
            is_keyboard_focusable: true,
            x,
            y,
            width: w,
            height: h,
            center_x: x + w / 2,
            center_y: y + h / 2,
        }
    }

    #[test]
    fn paints_som_markers_and_skips_sensitive_regions() {
        let mut rgba = vec![0u8; 320 * 240 * 4];
        let elements = vec![
            mk_el("e1", "Button", 40, 40, 80, 30),
            mk_el("e2", "Edit", 160, 120, 100, 30),
        ];
        let sensitive = vec![SensitiveRegion {
            x: 155,
            y: 115,
            width: 110,
            height: 40,
            reason: "password field".into(),
            source: "uia".into(),
        }];

        let count = annotate_som_on_rgba(&mut rgba, 320, 240, 0, 0, 320, 240, &elements, &sensitive);
        assert_eq!(count, 1, "Sensitive element e2 must be skipped by SoM");

        // Top-left border pixel of e1 (40, 40) should be sky blue [14, 165, 233, 255]
        let idx = ((40 * 320 + 40) * 4) as usize;
        assert_eq!(&rgba[idx..idx + 4], &[14, 165, 233, 255]);

        // Sensitive area around e2 (160, 120) must remain completely untouched [0, 0, 0, 0]
        let s_idx = ((120 * 320 + 160) * 4) as usize;
        assert_eq!(&rgba[s_idx..s_idx + 4], &[0, 0, 0, 0]);
    }
}
