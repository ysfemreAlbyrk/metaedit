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


/// Shared segmented-pill renderer — painted manually (alloc + painter)
/// rather than widgets-inside-a-Frame: `Frame::show` inside a
/// `right_to_left` layout collapses to zero size.
fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut T,
    segs: &[(T, Option<&str>, &str, &str)],
    font_size: f32,
    pad_x: f32,
) -> egui::Response {
    const INSET: f32 = 3.0;
    const ICON_GAP: f32 = 5.0;
    let font = egui::FontId::proportional(font_size);
    let galley_sizes: Vec<Vec2> = segs
        .iter()
        .map(|(_, icon, label, _)| {
            let text_w = ui
                .painter()
                .layout_no_wrap(label.to_string(), font.clone(), theme::TEXT)
                .size();
            let icon_w = icon.map_or(0.0, |ic| {
                ui.painter()
                    .layout_no_wrap(ic.to_string(), font.clone(), theme::TEXT)
                    .size()
                    .x
                    + ICON_GAP
            });
            Vec2::new(text_w.x + icon_w, text_w.y.max(13.0))
        })
        .collect();
    let seg_h = galley_sizes.iter().map(|s| s.y).fold(0.0, f32::max) + 8.0;
    let pill_w = galley_sizes.iter().map(|s| s.x + pad_x * 2.0).sum::<f32>()
        + (segs.len() - 1) as f32
        + INSET * 2.0;
    let pill_h = seg_h + INSET * 2.0;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, pill_h), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(9), theme::BG_PANEL);
    p.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, theme::EDGE),
        egui::StrokeKind::Inside,
    );

    let mut x = rect.min.x + INSET;
    for ((m, icon, label, tip), gs) in segs.iter().zip(galley_sizes.iter()) {
        let seg_w = gs.x + pad_x * 2.0;
        let seg = Rect::from_min_size(
            Pos2::new(x, rect.min.y + INSET),
            Vec2::new(seg_w, seg_h),
        );
        let resp = ui
            .interact(seg, ui.id().with((id_salt, *label)), egui::Sense::click())
            .on_hover_text(*tip);
        let active = *value == *m;
        if active {
            p.rect_filled(seg, CornerRadius::same(7), theme::ACCENT);
        } else if resp.hovered() {
            p.rect_filled(seg, CornerRadius::same(7), theme::BG_HOVER);
        }
        if resp.clicked() {
            *value = *m;
        }
        let col = if active { theme::BG_DEEP } else { theme::TEXT_DIM };
        let content_w = gs.x;
        let mut tx = seg.center().x - content_w * 0.5;
        if let Some(ic) = icon {
            let iw = ui
                .painter()
                .layout_no_wrap(ic.to_string(), font.clone(), theme::TEXT)
                .size()
                .x;
            p.text(
                Pos2::new(tx, seg.center().y),
                egui::Align2::LEFT_CENTER,
                *ic,
                font.clone(),
                col,
            );
            tx += iw + ICON_GAP;
        }
        p.text(
            Pos2::new(tx, seg.center().y),
            egui::Align2::LEFT_CENTER,
            *label,
            font.clone(),
            col,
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
    resp
}

/// Segmented auto/content/patch picker — one pill, three intents.
/// `auto` keeps today's behavior; `content` forces the real transform;
/// `patch` rewrites only the stored declaration.
pub(crate) fn mode_picker(ui: &mut egui::Ui, mode: &mut metaedit_core::EditMode) {
    use metaedit_core::EditMode;
    const SEGS: &[(EditMode, Option<&str>, &str, &str)] = &[
        (
            EditMode::Auto,
            None,
            "auto",
            "Per-field default — transform the content where a transform exists, \
             patch stored declarations otherwise",
        ),
        (
            EditMode::Content,
            None,
            "content",
            "Make the file really become the value — resize / re-encode / transcode \
             the actual bytes",
        ),
        (
            EditMode::Patch,
            None,
            "patch only",
            "Rewrite the stored declaration and leave content untouched — the file \
             reports a value it may not physically hold (dims, durations, stats)",
        ),
    ];
    segmented(ui, "edit_mode", mode, SEGS, 11.0, 10.0);
}

/// Top-level navigation — Edit / Compare / Structure as one centered
/// segmented switcher living in the title bar.
pub(crate) fn nav_switch(ui: &mut egui::Ui, mode: &mut crate::state::Mode) -> egui::Response {
    use crate::state::Mode;
    use egui_phosphor::regular as ic;
    const SEGS: &[(Mode, Option<&str>, &str, &str)] = &[
        (Mode::Edit, Some(ic::NOTE_PENCIL), "Edit", "Inspect and edit one file"),
        (
            Mode::Compare,
            Some(ic::ARROWS_LEFT_RIGHT),
            "Compare",
            "Two files side by side — push values either way",
        ),
        (
            Mode::Structure,
            Some(ic::TREE_STRUCTURE),
            "Structure",
            "Raw container layout: chunks, markers, hidden data",
        ),
    ];
    segmented(ui, "nav", mode, SEGS, 12.0, 14.0)
}
