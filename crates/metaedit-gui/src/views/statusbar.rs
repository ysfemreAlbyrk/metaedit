//! Status bar — last action outcome and file position.

use eframe::egui;
use egui::{Align, Frame, Layout, RichText};

use crate::state::App;
use crate::theme;

pub(crate) fn status_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::bottom("status")
        .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(18, 8)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                // in-flight background work indicator
                if !app.jobs.is_empty() {
                    ui.add(egui::Spinner::new().size(12.0).color(theme::ACCENT));
                    ui.label(
                        RichText::new(format!("{} working", app.jobs.len()))
                            .size(11.0)
                            .color(theme::TEXT_DIM),
                    );
                    ui.separator();
                }
                // Expire non-error messages after ~7s with a fade-out.
                if let Some((_msg, is_err, since)) = &app.status {
                    let elapsed = since.elapsed().as_secs_f32();
                    if !*is_err && elapsed > 7.0 {
                        app.status = None;
                    }
                    if let Some((msg, is_err, since)) = &app.status {
                        let fade = if *is_err {
                            1.0
                        } else {
                            (1.0 - (since.elapsed().as_secs_f32() - 5.0).max(0.0) / 2.0).max(0.15)
                        };
                        ui.label(
                            RichText::new(msg)
                                .size(12.0)
                                .color((if *is_err { theme::DANGER } else { theme::OK })
                                    .gamma_multiply(fade)),
                        );
                        ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    }
                }
                if app.status.is_none() {
                    ui.label(
                        RichText::new("ready — every change is recorded and can be undone")
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(p) = app.active_doc().map(|d| &d.path) {
                        ui.label(
                            RichText::new(p.display().to_string())
                                .size(11.0)
                                .color(theme::TEXT_DIM)
                                .monospace(),
                        );
                    }
                });
            });
        });
}
