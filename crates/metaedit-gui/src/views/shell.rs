//! Window shell — assembles the chrome and panels for one frame and
//! paints the hairline window border.

use eframe::egui;
use egui::{CornerRadius, Stroke};

use crate::chrome::{resize_zones, title_bar};
use crate::state::{App, Mode};
use crate::theme;
use crate::views::{center_panel, sidebar::left_panel, statusbar::status_bar, topbar::top_bar};

pub(crate) fn shell(app: &mut App, ctx: &egui::Context) {
    title_bar(app, ctx);
    top_bar(app, ctx);
    status_bar(app, ctx);
    // Compare needs the full window width; Edit/Structure keep the sidebar
    // while a document is actually open (blank tabs get a clean canvas).
    if app.mode != Mode::Compare && app.active_doc().is_some() {
        left_panel(app, ctx);
    }
    center_panel(app, ctx);
    resize_zones(ctx);

    // Window border: a 1px hairline along the outer edge gives the
    // borderless window a defined silhouette against same-colored
    // backgrounds. Hidden while maximized (the screen edge is enough).
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if !maximized {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("window-border"),
        ));
        painter.rect_stroke(
            ctx.content_rect().shrink(0.5),
            CornerRadius::ZERO,
            Stroke::new(1.0, theme::EDGE),
            egui::StrokeKind::Outside,
        );
    }
}
