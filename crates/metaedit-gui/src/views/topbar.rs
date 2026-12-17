//! Doc bar — open-file tabs on the left, the active view's control
//! cluster on the right. One thin band under the app bar.

use eframe::egui;
use egui::{
    Align, CornerRadius, Frame, Layout, Rect, RichText, ScrollArea, Stroke, UiBuilder, pos2,
};
use egui_phosphor::regular as ic;

use crate::state::{App, Mode};
use crate::theme;
use crate::views::edit::edit_controls;

pub(crate) fn top_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("docbar")
        .exact_height(42.0)
        .frame(
            Frame::new()
                .fill(theme::BG_PANEL)
                .inner_margin(egui::Margin::symmetric(18, 0)),
        )
        .show(ctx, |ui| {
            // ui.horizontal's child max_rect is truncated short of the
            // panel's true height (content then centers too high) — give
            // the row the panel's real rect explicitly.
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt("docbar_row")
                    .max_rect(ui.max_rect())
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                // Render the right-aligned control cluster first — its
                // response rect tells us the exact width it consumed, so
                // the tab strip gets a bounded region that never overlaps
                // at small widths.
                let row = ui.max_rect();
                // Fixed part of the control cluster (everything but the
                // filter) measured at ~677 px — the filter soaks up whatever
                // space remains after the tab strip gets its share.
                const CLUSTER_FIXED: f32 = 677.0;
                const TABS_MIN: f32 = 200.0;
                let filter_w = if app.mode == Mode::Edit {
                    (row.width() - CLUSTER_FIXED - TABS_MIN).clamp(60.0, 160.0)
                } else {
                    0.0
                };
                let controls_w = ui
                    .with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // nothing to control on a blank page
                        if app.mode == Mode::Edit && app.active_doc().is_some() {
                            edit_controls(ui, app, filter_w);
                        }
                    })
                    .response
                    .rect
                    .width();
                let tabs_rect = Rect::from_min_max(
                    row.min,
                    pos2(
                        (row.max.x - controls_w - 10.0).max(row.min.x + 80.0),
                        row.max.y,
                    ),
                )
                // keep chips off the bar's top/bottom edges
                .shrink2(egui::Vec2::new(0.0, 6.0));
                let mut strip = ui.new_child(
                    UiBuilder::new()
                        .id_salt("doc_tabs")
                        .max_rect(tabs_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(&mut strip, |ui| {
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt("doc_tabs_row")
                                .max_rect(ui.max_rect())
                                .layout(Layout::left_to_right(Align::Center)),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                tab_strip(ui, app);
                            },
                        );
                    });
                },
            );
            // bottom hairline separating the bar from the content
            let sep = ui.max_rect();
            ui.painter().hline(
                sep.x_range(),
                sep.max.y - 0.5,
                Stroke::new(1.0, theme::EDGE),
            );
        });
}

/// One chip per open tab — name (or "untitled" for blank tabs), dirty
/// dot, two-click close — plus a framed "+" chip that opens a blank page.
fn tab_strip(ui: &mut egui::Ui, app: &mut App) {
    let mut focus: Option<usize> = None;
    let mut close: Option<usize> = None;
    let mut plus = false;
    for (i, d) in app.docs.iter().enumerate() {
        let is_active = app.active == Some(i);
        let armed = app.armed_close == Some(i);
        let dirty = d.as_ref().is_some_and(|d| !d.dirty_edits().is_empty());
        let (name, tip): (String, String) = match d {
            Some(d) => {
                let n = d.file_name();
                let name = if n.chars().count() > 24 {
                    format!("{}…", n.chars().take(23).collect::<String>())
                } else {
                    n
                };
                (name, d.path.display().to_string())
            }
            None => ("untitled".to_string(), "empty tab — open a file to fill it".to_string()),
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
            .inner_margin(egui::Margin::symmetric(10, 5))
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
                    .on_hover_text(tip);
                if resp.clicked() {
                    focus = Some(i);
                }
                if resp.middle_clicked() {
                    close = Some(i);
                }
                if dirty {
                    ui.label(RichText::new("●").size(8.0).color(theme::ACCENT_WARM))
                        .on_hover_text("unsaved changes");
                }
                let xcol = if armed { theme::DANGER } else { theme::TEXT_DIM };
                let x = ui
                    .add(
                        egui::Button::new(RichText::new(ic::X).size(9.5).color(xcol)).frame(false),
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
    }
    // "+" chip — same frame language as the tabs, opens a blank page
    Frame::new()
        .fill(theme::BG_RAISED)
        .stroke(Stroke::new(1.0, theme::EDGE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(9, 5))
        .show(ui, |ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(ic::PLUS).size(11.0).color(theme::TEXT_DIM),
                    )
                    .frame(false),
                )
                .on_hover_text("New empty tab")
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
        app.new_tab();
    }
}
