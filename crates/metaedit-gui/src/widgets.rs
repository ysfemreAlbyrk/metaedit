//! Shared painted widgets — the mode pill and the file-kind badge.

use eframe::egui;
use egui::{CornerRadius, Frame, Pos2, Rect, RichText, Stroke, Vec2};


use crate::theme;

pub(crate) fn kind_badge(ui: &mut egui::Ui, kind: metaedit_core::FileKind) {
    let (txt, color) = match kind.as_str() {
        "jpeg" => ("JPEG", theme::ACCENT),
        "png" => ("PNG", theme::VIOLET),
        "webp" => ("WEBP", theme::ACCENT),
        "tiff" => ("TIFF", theme::ACCENT),
        "gif" => ("GIF", theme::VIOLET),
        "pdf" => ("PDF", theme::ACCENT_WARM),
        other => (other, theme::TEXT_DIM),
    };
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(txt.to_uppercase()).size(11.0).color(color).strong());
        });
}


/// Segmented auto/content/patch picker — one pill, three intents.
/// `auto` keeps today's behavior; `content` forces the real transform;
/// `patch` rewrites only the stored declaration.
///
/// Painted manually (alloc + painter) rather than widgets-inside-a-Frame:
/// `Frame::show` inside a `right_to_left` layout collapses to zero size.
pub(crate) fn mode_picker(ui: &mut egui::Ui, mode: &mut metaedit_core::EditMode) {
    use metaedit_core::EditMode;
    const SEGS: &[(EditMode, &str, &str)] = &[
        (
            EditMode::Auto,
            "auto",
            "Per-field default — transform the content where a transform exists, \
             patch stored declarations otherwise",
        ),
        (
            EditMode::Content,
            "content",
            "Make the file really become the value — resize / re-encode / transcode \
             the actual bytes",
        ),
        (
            EditMode::Patch,
            "patch only",
            "Rewrite the stored declaration and leave content untouched — the file \
             reports a value it may not physically hold (dims, durations, stats)",
        ),
    ];

    let font = egui::FontId::proportional(11.0);
    const PAD_X: f32 = 10.0;
    const INSET: f32 = 3.0;
    let galley_sizes: Vec<Vec2> = SEGS
        .iter()
        .map(|(_, label, _)| {
            ui.painter()
                .layout_no_wrap(label.to_string(), font.clone(), theme::TEXT)
                .size()
        })
        .collect();
    let seg_h = galley_sizes.iter().map(|s| s.y).fold(0.0, f32::max) + 8.0;
    let pill_w = galley_sizes.iter().map(|s| s.x + PAD_X * 2.0).sum::<f32>()
        + (SEGS.len() - 1) as f32
        + INSET * 2.0;
    let pill_h = seg_h + INSET * 2.0;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(pill_w, pill_h), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(9), theme::BG_PANEL);
    p.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, theme::EDGE),
        egui::StrokeKind::Inside,
    );

    let mut x = rect.min.x + INSET;
    for ((m, label, tip), gs) in SEGS.iter().zip(galley_sizes.iter()) {
        let seg_w = gs.x + PAD_X * 2.0;
        let seg = Rect::from_min_size(
            Pos2::new(x, rect.min.y + INSET),
            Vec2::new(seg_w, seg_h),
        );
        let resp = ui
            .interact(seg, ui.id().with(*label), egui::Sense::click())
            .on_hover_text(*tip);
        let active = *mode == *m;
        if active {
            p.rect_filled(seg, CornerRadius::same(7), theme::ACCENT);
        } else if resp.hovered() {
            p.rect_filled(seg, CornerRadius::same(7), theme::BG_HOVER);
        }
        if resp.clicked() {
            *mode = *m;
        }
        p.text(
            seg.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            if active { theme::BG_DEEP } else { theme::TEXT_DIM },
        );
        x += seg_w + 1.0;
        // hairline separator between segments
        if (x - INSET) < rect.max.x - 1.0 {
            p.vline(
                x - 0.5,
                (seg.min.y + 3.0)..=(seg.max.y - 3.0),
                Stroke::new(1.0, theme::EDGE),
            );
        }
    }
}
