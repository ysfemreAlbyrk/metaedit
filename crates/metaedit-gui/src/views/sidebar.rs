//! Left panel — file card, recent files, undo history.

use eframe::egui;
use std::path::PathBuf;
use egui::{Align, CornerRadius, Frame, Layout, RichText, Sense, Vec2};
use egui_phosphor::regular as ic;
use metaedit_core::HistoryEntry;

use crate::state::App;
use crate::theme;
use crate::widgets::kind_badge;

pub(crate) fn left_panel(app: &mut App, ctx: &egui::Context) {
    egui::SidePanel::left("left")
        .default_width(300.0)
        .resizable(true)
        .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::same(16)))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("left-panel")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
            ui.label(RichText::new("FILE").size(11.0).color(theme::TEXT_DIM).strong());
            ui.add_space(4.0);
            if let Some(doc) = app.active_doc() {
                let name = doc.file_name();
                let kind = doc.insp.kind;
                let size_bytes = doc.insp.size_bytes;
                let path_disp = doc.path.display().to_string();
                let mime = doc
                    .field_val("file.mime_type")
                    .unwrap_or("-")
                    .to_string();
                let size = doc
                    .field_val("file.size")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("{size_bytes} bytes"));
                let dims = match (doc.field_val("image.width"), doc.field_val("image.height")) {
                    (Some(w), Some(h)) => Some(format!("{w} × {h}px")),
                    _ => None,
                };
                let facts: Vec<String> = [
                    dims,
                    doc.field_val("image.color_type").map(|s| s.to_string()),
                    doc.field_val("image.compression").map(|s| s.to_string()),
                    doc.field_val("pdf.page_count").map(|p| format!("{p} pages")),
                ]
                .into_iter()
                .flatten()
                .collect();
                let thumb = doc.thumb.clone();
                let mut open_preview = false;
                let mut reveal = false;
                Frame::new()
                    .fill(theme::BG_RAISED)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(RichText::new(name).size(15.0).color(theme::TEXT).strong());
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            kind_badge(ui, kind);
                            ui.label(
                                RichText::new(format!("{mime} · {size}"))
                                    .size(11.5)
                                    .color(theme::TEXT_DIM),
                            );
                        });
                        if !facts.is_empty() {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(facts.join("  ·  "))
                                    .size(11.0)
                                    .color(theme::TEXT_DIM),
                            );
                        }
                        if let Some((uri, bytes)) = &thumb {
                            ui.add_space(6.0);
                            let img = egui::Image::from_bytes(uri.clone(), bytes.clone())
                                .max_size(Vec2::new(252.0, 150.0))
                                .sense(Sense::click());
                            let resp = ui.add(img).on_hover_text("Click to enlarge");
                            if resp.clicked() {
                                open_preview = true;
                            }
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if thumb.is_some()
                                && ui
                                    .button(
                                        RichText::new(format!("{}  Preview", ic::EYE)).size(11.5),
                                    )
                                    .clicked()
                            {
                                open_preview = true;
                            }
                            if ui
                                .button(
                                    RichText::new(format!("{}  Open folder", ic::FOLDER_OPEN))
                                        .size(11.5),
                                )
                                .on_hover_text("Reveal in the OS file manager")
                                .clicked()
                            {
                                reveal = true;
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(path_disp)
                                .size(10.5)
                                .color(theme::TEXT_DIM),
                        );
                    });
                if open_preview {
                    app.preview_open = true;
                }
                if reveal {
                    app.reveal_in_folder();
                }
            } else {
                Frame::new()
                    .fill(theme::BG_RAISED)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new("Drop a file here\nor click “Open file…”")
                                    .size(13.0)
                                    .color(theme::TEXT_DIM),
                            );
                        });
                    });
            }

            if !app.recent.is_empty() {
                ui.add_space(14.0);
                ui.label(RichText::new("RECENT").size(11.0).color(theme::TEXT_DIM).strong());
                ui.add_space(4.0);
                let open_paths: Vec<PathBuf> =
                    app.docs.iter().map(|d| d.path.clone()).collect();
                let mut clicked: Option<PathBuf> = None;
                for p in &app.recent {
                    if open_paths.contains(p) {
                        continue;
                    }
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(name).size(12.0).color(theme::TEXT),
                            )
                            .frame(false),
                        )
                        .on_hover_text(p.display().to_string())
                        .clicked()
                    {
                        clicked = Some(p.clone());
                    }
                }
                if let Some(p) = clicked {
                    app.open_doc(p);
                }
            }

            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("HISTORY").size(11.0).color(theme::TEXT_DIM).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_undo = app
                        .active_doc()
                        .map(|d| d.history.iter().rev().any(|e| e.backup.is_some()))
                        .unwrap_or(false);
                    if ui
                        .add_enabled(
                            can_undo,
                            egui::Button::new(
                                RichText::new(format!("{}  Undo", ic::ARROW_COUNTER_CLOCKWISE))
                                    .size(12.0),
                            ),
                        )
                        .clicked()
                    {
                        app.do_undo();
                    }
                });
            });
            ui.add_space(6.0);

            {
                let mut restore_id = None;
                match app.active_doc() {
                    Some(doc) if !doc.history.is_empty() => {
                        for e in doc.history.iter().rev() {
                            if let Some(id) = history_row(ui, e) {
                                restore_id = Some(id);
                            }
                        }
                    }
                    _ => {
                        ui.label(
                            RichText::new("No changes recorded yet.")
                                .size(12.0)
                                .color(theme::TEXT_DIM),
                        );
                    }
                }
                if let Some(id) = restore_id {
                    app.do_restore(id);
                }
            }
            });
        });
}

pub(crate) fn history_row(ui: &mut egui::Ui, e: &HistoryEntry) -> Option<u64> {
    let mut restore = None;
    Frame::new()
        .fill(theme::BG_RAISED)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (tag, color) = match e.action.as_str() {
                    "edit" => ("edit", theme::ACCENT),
                    "undo" => ("undo", theme::ACCENT_WARM),
                    "restore" => ("restore", theme::VIOLET),
                    other => (other, theme::TEXT_DIM),
                };
                ui.label(RichText::new(format!("#{id}", id = e.id)).size(12.0).color(color).strong().monospace());
                ui.label(RichText::new(tag).size(11.0).color(color));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if e.backup.is_some()
                        && ui
                            .button(
                                RichText::new(format!("{} restore", ic::CLOCK_COUNTER_CLOCKWISE))
                                    .size(11.0)
                                    .color(theme::ACCENT),
                            )
                            .on_hover_text("Restore this snapshot")
                            .clicked()
                    {
                        restore = Some(e.id);
                    }
                });
            });
            ui.label(
                RichText::new(e.timestamp.format("%Y-%m-%d %H:%M").to_string())
                    .size(10.5)
                    .color(theme::TEXT_DIM),
            );
            if !e.note.is_empty() {
                ui.label(
                    RichText::new(&e.note)
                        .size(11.0)
                        .color(theme::TEXT)
                        .monospace(),
                );
            }
        });
    ui.add_space(6.0);
    restore
}
