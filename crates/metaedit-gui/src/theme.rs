//! Palette + egui visuals — every color the app uses lives here.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Vec2};


pub const BG_DEEP: Color32 = Color32::from_rgb(11, 14, 20);
pub const BG_PANEL: Color32 = Color32::from_rgb(16, 21, 30);
pub const BG_RAISED: Color32 = Color32::from_rgb(22, 28, 40);
pub const BG_HOVER: Color32 = Color32::from_rgb(30, 38, 54);
pub const EDGE: Color32 = Color32::from_rgb(38, 47, 64);
pub const TEXT: Color32 = Color32::from_rgb(223, 230, 239);
pub const TEXT_DIM: Color32 = Color32::from_rgb(126, 140, 158);
pub const ACCENT: Color32 = Color32::from_rgb(63, 213, 186); // teal
pub const ACCENT_WARM: Color32 = Color32::from_rgb(238, 179, 99); // amber
pub const DANGER: Color32 = Color32::from_rgb(240, 102, 112);
pub const OK: Color32 = Color32::from_rgb(120, 210, 130);
pub const VIOLET: Color32 = Color32::from_rgb(169, 148, 230);
/// Compare pane accent — left is cool, right is warm.
pub const CMP_L: Color32 = Color32::from_rgb(125, 178, 222);
pub const CMP_R: Color32 = Color32::from_rgb(238, 179, 99);

pub fn ns_color(ns: &str) -> Color32 {
    match ns {
        "exif" => ACCENT,
        "pdf" => ACCENT_WARM,
        "png" => VIOLET,
        "xmp" => Color32::from_rgb(240, 160, 190),
        "image" => Color32::from_rgb(240, 160, 190),
        "file" => Color32::from_rgb(150, 175, 140),
        "audio" => Color32::from_rgb(120, 200, 245),
        "video" => Color32::from_rgb(235, 130, 160),
        "office" => Color32::from_rgb(120, 160, 235),
        "epub" => Color32::from_rgb(200, 160, 110),
        "svg" => Color32::from_rgb(180, 210, 120),
        "archive" => Color32::from_rgb(210, 170, 80),
        "pe" => Color32::from_rgb(160, 160, 175),
        "font" => Color32::from_rgb(150, 190, 200),
        "fs" => Color32::from_rgb(140, 170, 210),
        _ => TEXT_DIM,
    }
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG_DEEP;
    v.window_fill = BG_PANEL;
    v.extreme_bg_color = BG_DEEP;
    v.faint_bg_color = BG_RAISED;
    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.bg_fill = BG_RAISED;
    v.widgets.inactive.weak_bg_fill = BG_RAISED;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, EDGE);
    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, EDGE);
    v.widgets.active.bg_fill = BG_HOVER;
    v.widgets.active.weak_bg_fill = BG_HOVER;
    v.widgets.active.fg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.bg_stroke = Stroke::new(1.0, EDGE);
    v.widgets.open.bg_fill = BG_HOVER;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.25);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, EDGE);
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(14.0, 7.0);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);
        s.visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
        s.visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
        s.visuals.widgets.active.corner_radius = CornerRadius::same(6);
        s.visuals.widgets.open.corner_radius = CornerRadius::same(6);
    });
}
