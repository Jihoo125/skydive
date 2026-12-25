use eframe::egui::{self, Color32, Rounding, Stroke, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct FluentPalette {
    pub is_dark: bool,
    pub bg_window: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_input: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub purple: Color32,
}

impl FluentPalette {
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg_window: Color32::from_rgb(15, 18, 25),
            bg_panel: Color32::from_rgb(20, 24, 34),
            bg_card: Color32::from_rgb(26, 31, 44),
            bg_input: Color32::from_rgb(18, 22, 31),
            border: Color32::from_rgb(46, 54, 72),
            text_primary: Color32::from_rgb(236, 241, 248),
            text_secondary: Color32::from_rgb(163, 175, 196),
            text_muted: Color32::from_rgb(112, 125, 148),
            accent: Color32::from_rgb(59, 130, 246),
            success: Color32::from_rgb(34, 197, 94),
            warning: Color32::from_rgb(245, 158, 11),
            danger: Color32::from_rgb(239, 68, 68),
            purple: Color32::from_rgb(168, 85, 247),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_window: Color32::from_rgb(243, 246, 251),
            bg_panel: Color32::from_rgb(255, 255, 255),
            bg_card: Color32::from_rgb(248, 250, 253),
            bg_input: Color32::from_rgb(255, 255, 255),
            border: Color32::from_rgb(214, 222, 235),
            text_primary: Color32::from_rgb(19, 25, 38),
            text_secondary: Color32::from_rgb(76, 88, 108),
            text_muted: Color32::from_rgb(122, 134, 154),
            accent: Color32::from_rgb(37, 99, 235),
            success: Color32::from_rgb(22, 163, 74),
            warning: Color32::from_rgb(217, 119, 6),
            danger: Color32::from_rgb(220, 38, 38),
            purple: Color32::from_rgb(147, 51, 234),
        }
    }

    pub fn for_theme(theme: &str) -> Self {
        if theme.eq_ignore_ascii_case("light") {
            Self::light()
        } else {
            Self::dark()
        }
    }
}

pub fn apply_fluent_theme(ctx: &egui::Context, theme: &str, compact: bool) -> FluentPalette {
    let p = FluentPalette::for_theme(theme);
    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.window_fill = p.bg_window;
    visuals.panel_fill = p.bg_panel;
    visuals.faint_bg_color = p.bg_card;
    visuals.extreme_bg_color = p.bg_input;
    visuals.window_rounding = Rounding::same(10.0);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.selection.bg_fill = p.accent.linear_multiply(0.32);
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);
    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.rounding = Rounding::same(7.0);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, p.accent);
    visuals.widgets.hovered.rounding = Rounding::same(7.0);
    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(7.0);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = if compact {
        egui::vec2(6.0, 5.0)
    } else {
        egui::vec2(8.0, 7.0)
    };
    style.spacing.button_padding = if compact {
        egui::vec2(8.0, 4.0)
    } else {
        egui::vec2(10.0, 6.0)
    };
    ctx.set_style(style);
    p
}

pub fn card_frame(p: FluentPalette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(12.0))
}

pub fn badge_ui(ui: &mut egui::Ui, label: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110)))
        .rounding(Rounding::same(99.0))
        .inner_margin(egui::Margin::symmetric(7.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(11.0).strong().color(color));
        });
}
