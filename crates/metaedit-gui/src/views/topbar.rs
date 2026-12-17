//! Top bar — mode tabs and app-level actions.

use eframe::egui;
use egui::{Align, CornerRadius, Frame, Layout, RichText, Stroke};
use egui_phosphor::regular as ic;

use crate::state::{App, Mode};
use crate::theme;

pub(crate) fn top_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("topbar")
        .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(18, 10)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                for (label, m, tip) in [
                    ("Edit", Mode::Edit, "Inspect and edit one file"),
                    ("Compare", Mode::Compare, "Two files side by side — push values either way"),
                    ("Structure", Mode::Structure, "Raw container layout: chunks, markers, hidden data"),
                ] {
                    let active = app.mode == m;
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .size(12.0)
                            .color(if active { theme::BG_DEEP } else { theme::TEXT_DIM })
                            .strong(),
                    )
                    .fill(if active { theme::ACCENT } else { theme::BG_RAISED });
                    if ui.add(btn).on_hover_text(tip).clicked() {
                        app.mode = m;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if app.mode != Mode::Compare
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Open file…").color(theme::BG_DEEP).strong(),
                                )
                                .fill(theme::ACCENT),
                            )
                            .on_hover_text("Pick a file (JPEG, PNG, WebP, TIFF, PDF)")
                            .clicked()
                    {
                        app.open_dialog();
                    }
                });
            });

            // tab strip — one chip per open document
            if !app.docs.is_empty() {
                ui.add_space(6.0);
                let mut focus: Option<usize> = None;
                let mut close: Option<usize> = None;
                let mut plus = false;
                ui.horizontal(|ui| {
                    for (i, d) in app.docs.iter().enumerate() {
                        let is_active = app.active == Some(i);
                        let armed = app.armed_close == Some(i);
                        let dirty = !d.dirty_edits().is_empty();
                        let name: String = {
                            let n = d.file_name();
                            if n.chars().count() > 24 {
                                format!("{}…", n.chars().take(23).collect::<String>())
                            } else {
                                n
                            }
                        };
                        Frame::new()
                            .fill(if is_active { theme::BG_HOVER } else { theme::BG_RAISED })
                            .stroke(Stroke::new(
                                1.0,
                                if is_active {
                                    theme::ACCENT.gamma_multiply(0.55)
                                } else {
                                    theme::EDGE
                                },
                            ))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let resp = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(&name)
                                                .size(12.0)
                                                .color(if is_active {
                                                    theme::TEXT
                                                } else {
                                                    theme::TEXT_DIM
                                                })
                                                .strong(),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(d.path.display().to_string());
                                if resp.clicked() {
                                    focus = Some(i);
                                }
                                if resp.middle_clicked() {
                                    close = Some(i);
                                }
                                if dirty {
                                    ui.label(
                                        RichText::new("●").size(8.0).color(theme::ACCENT_WARM),
                                    )
                                    .on_hover_text("unsaved changes");
                                }
                                let xcol = if armed { theme::DANGER } else { theme::TEXT_DIM };
                                let x = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(ic::X).size(9.5).color(xcol),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(if armed {
                                        "pending edits — click again to discard"
                                    } else {
                                        "close tab (Ctrl+W / middle click)"
                                    });
                                if x.clicked() {
                                    close = Some(i);
                                }
                            });
                        ui.add_space(4.0);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(ic::PLUS).size(12.0).color(theme::TEXT_DIM),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Open another file")
                        .clicked()
                    {
                        plus = true;
                    }
                });
                if let Some(i) = focus {
                    app.focus_tab(i);
                }
                if let Some(i) = close {
                    app.try_close_tab(i);
                }
                if plus {
                    app.open_dialog();
                }
            }
        });
}
