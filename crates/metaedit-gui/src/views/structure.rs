//! Structure view — raw container layout for the active file.

use eframe::egui;
use egui::{CornerRadius, Frame, RichText};
use egui_phosphor::regular as ic;

use crate::state::App;
use crate::theme;
use crate::widgets::kind_badge;

pub(crate) fn structure_view(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("STRUCTURE")
                .size(11.0)
                .color(theme::TEXT_DIM)
                .strong(),
        );
        ui.label(
            RichText::new("physical container layout — switch to Edit to modify values")
                .size(11.0)
                .color(theme::EDGE),
        );
    });
    ui.add_space(10.0);

    let Some(rep) = app.active_doc().and_then(|d| d.structure.as_ref()) else {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(ic::DIAMONDS_FOUR).size(42.0).color(theme::EDGE));
            ui.add_space(8.0);
            ui.label(
                RichText::new("No file open")
                    .size(18.0)
                    .color(theme::TEXT_DIM),
            );
        });
        return;
    };

    // summary card
    Frame::new()
        .fill(theme::BG_PANEL)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                kind_badge(ui, rep.kind);
                ui.label(
                    RichText::new(format!("{} bytes", rep.size_bytes))
                        .size(12.0)
                        .color(theme::TEXT_DIM)
                        .monospace(),
                );
                ui.label(
                    RichText::new(format!("{} segments", rep.segments.len()))
                        .size(12.0)
                        .color(theme::TEXT_DIM),
                );
                if rep.trailing_bytes > 0 {
                    ui.label(
                        RichText::new(format!("{} {} byte(s) after logical end", ic::WARNING, rep.trailing_bytes))
                            .size(12.0)
                            .color(theme::ACCENT_WARM)
                            .strong(),
                    );
                }
            });
            if !rep.warnings.is_empty() {
                ui.add_space(6.0);
                for w in &rep.warnings {
                    ui.label(
                        RichText::new(format!("{}  {w}", ic::WARNING))
                            .size(11.5)
                            .color(theme::ACCENT_WARM),
                    );
                }
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("red = bad CRC · dim = ancillary/optional · violet = unknown type")
                    .size(10.5)
                    .color(theme::EDGE),
            );
        });
    ui.add_space(8.0);

    egui::ScrollArea::vertical().id_salt("struct-scroll").show(ui, |ui| {
        egui::Grid::new("struct-grid")
            .striped(true)
            .num_columns(5)
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                // header
                for h in ["OFFSET", "LEN", "TYPE", "CRC", "DESCRIPTION"] {
                    ui.label(RichText::new(h).size(10.0).color(theme::TEXT_DIM).strong());
                }
                ui.end_row();
                for s in &rep.segments {
                    let bad_crc = s.crc_ok == Some(false);
                    let unknown = s.description.contains("unknown");
                    let color = if bad_crc {
                        theme::DANGER
                    } else if unknown {
                        theme::VIOLET
                    } else if s.critical {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    };
                    ui.label(
                        RichText::new(format!("{:#08x}", s.offset))
                            .size(11.5)
                            .color(theme::TEXT_DIM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(s.length.to_string())
                            .size(11.5)
                            .color(theme::TEXT_DIM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(&s.kind)
                            .size(11.5)
                            .color(color)
                            .strong()
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(match s.crc_ok {
                            Some(true) => "ok",
                            Some(false) => "BAD",
                            None => "—",
                        })
                        .size(11.5)
                        .color(match s.crc_ok {
                            Some(false) => theme::DANGER,
                            Some(true) => theme::OK,
                            None => theme::TEXT_DIM,
                        })
                        .monospace(),
                    );
                    let mut desc = s.description.clone();
                    if let Some(p) = &s.preview {
                        desc.push_str(&format!("  —  {p}"));
                    }
                    ui.label(RichText::new(desc).size(11.5).color(color));
                    ui.end_row();
                }
                if rep.trailing_bytes > 0 {
                    ui.label(
                        RichText::new("…")
                            .size(11.5)
                            .color(theme::ACCENT_WARM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(rep.trailing_bytes.to_string())
                            .size(11.5)
                            .color(theme::ACCENT_WARM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new("TRAILING")
                            .size(11.5)
                            .color(theme::ACCENT_WARM)
                            .strong()
                            .monospace(),
                    );
                    ui.label(RichText::new("—").size(11.5).color(theme::TEXT_DIM));
                    ui.label(
                        RichText::new("bytes after the logical end — invisible to normal readers")
                            .size(11.5)
                            .color(theme::ACCENT_WARM),
                    );
                    ui.end_row();
                }
            });
    });
}
