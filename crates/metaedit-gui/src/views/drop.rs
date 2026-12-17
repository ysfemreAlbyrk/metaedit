//! Drag & drop — file drops open tabs (or compare sides), hovering a
//! file paints a translucent accent overlay across the whole window.

use eframe::egui;
use egui::{Align2, CornerRadius, Stroke};

use crate::state::{App, Mode};
use crate::theme;

pub(crate) fn handle_drops(app: &mut App, ctx: &egui::Context) {
    // in compare mode the drop position picks the side, otherwise each
    // dropped file becomes (or focuses) a tab
    let dropped = ctx.input(|i| i.raw.dropped_files.clone());
    if let Some(f) = dropped.first() {
        if let Some(p) = &f.path {
            if app.mode == Mode::Compare {
                let center_x = ctx.content_rect().center().x;
                let x = ctx
                    .input(|i| i.pointer.interact_pos().map(|p| p.x))
                    .unwrap_or(center_x - 1.0);
                app.load_compare_side(x < center_x, p.clone());
            } else {
                app.open_doc(p.clone());
            }
        }
    }

    // file hovering: status hint + translucent drop overlay with an accent frame
    let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
    if !hovering {
        return;
    }
    app.set_status(
        if app.mode == Mode::Compare {
            "Drop on the half you want to load"
        } else {
            "Drop to open"
        },
        false,
    );
    let rect = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("drop-overlay"),
    ));
    painter.rect_filled(rect, CornerRadius::ZERO, theme::BG_DEEP.linear_multiply(0.55));
    painter.rect_stroke(
        rect.shrink(8.0),
        CornerRadius::same(14),
        Stroke::new(2.0, theme::ACCENT),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        if app.mode == Mode::Compare {
            "drop on a half to load that side"
        } else {
            "drop to open"
        },
        egui::FontId::proportional(22.0),
        theme::ACCENT,
    );
    ctx.request_repaint();
}
