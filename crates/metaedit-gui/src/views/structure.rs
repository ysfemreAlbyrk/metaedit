//! Structure view — raw container layout for the active file.

use eframe::egui;
use egui::{pos2, vec2, Align2, CornerRadius, Frame, Rect, RichText, Sense, Stroke};
use egui_phosphor::regular as ic;
use metaedit_core::{Segment, StructureReport};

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
                RichText::new("widths log-scaled · red = bad CRC · dim = ancillary/optional · violet = unknown type")
                    .size(10.5)
                    .color(theme::EDGE),
            );
        });
    byte_map(ui, rep);
    ui.add_space(10.0);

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

/// Deterministic color per segment kind — the same kind always paints the
/// same hue, so repeated chunks (e.g. a run of IDATs) read as one band.
fn seg_kind_color(kind: &str) -> egui::Color32 {
    const PALETTE: &[egui::Color32] = &[
        theme::ACCENT,
        theme::CMP_L,
        theme::VIOLET,
        theme::ACCENT_WARM,
        theme::OK,
    ];
    let h: u32 = kind.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    PALETTE[(h as usize) % PALETTE.len()]
}

fn seg_color(s: &Segment) -> egui::Color32 {
    if s.crc_ok == Some(false) {
        theme::DANGER
    } else if s.description.contains("unknown") {
        theme::VIOLET
    } else {
        let c = seg_kind_color(&s.kind);
        if s.critical { c } else { c.gamma_multiply(0.55) }
    }
}

/// Proportional byte map — one band where each segment's width is its share
/// of the file. Widths are LOG-scaled (ln(len+1) shares) so an 8-byte
/// signature next to a 1 MB IDAT stays a visible, hoverable block instead
/// of a sub-pixel sliver. Hover a segment for real offset/length.
fn byte_map(ui: &mut egui::Ui, rep: &StructureReport) {
    const BAR_H: f32 = 30.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, BAR_H + 14.0), Sense::hover());
    let bar = Rect::from_min_size(rect.min, vec2(w, BAR_H));
    let p = ui.painter().clone();

    p.rect_filled(bar, CornerRadius::same(6), theme::BG_PANEL);
    p.rect_stroke(
        bar,
        CornerRadius::same(6),
        Stroke::new(1.0, theme::EDGE),
        egui::StrokeKind::Inside,
    );
    let inner = bar.shrink(1.5);

    let weight = |len: u64| (len as f64 + 1.0).ln();
    let total_w: f64 = rep.segments.iter().map(|s| weight(s.length)).sum::<f64>()
        + weight(rep.trailing_bytes);
    let px_per_w = inner.width() as f64 / total_w.max(f64::EPSILON);

    let clip = ui.painter().with_clip_rect(inner);
    let mut x = inner.min.x;
    for (i, s) in rep.segments.iter().enumerate() {
        let sw = (weight(s.length) * px_per_w).max(1.5) as f32;
        let seg = Rect::from_min_max(
            pos2(x.min(inner.max.x - 1.0), inner.min.y),
            pos2((x + sw).min(inner.max.x), inner.max.y),
        );
        let color = seg_color(s);
        clip.rect_filled(seg, CornerRadius::ZERO, color.gamma_multiply(0.30));
        clip.vline(seg.min.x, seg.y_range(), Stroke::new(1.0, color));
        if seg.width() > s.kind.len() as f32 * 6.5 + 10.0 {
            clip.text(
                seg.center(),
                Align2::CENTER_CENTER,
                &s.kind,
                egui::FontId::monospace(9.5),
                color,
            );
        }
        ui.interact(seg, ui.id().with(("struct-seg", i)), Sense::hover())
            .on_hover_text(format!(
                "{} @ {:#08x} — {} bytes\n{}",
                s.kind, s.offset, s.length, s.description
            ));
        x += sw;
    }

    // bytes past the logical end — warm hatched cap at the tail
    if rep.trailing_bytes > 0 {
        let cw = (weight(rep.trailing_bytes) * px_per_w).max(6.0) as f32;
        let cap = Rect::from_min_max(
            pos2((inner.max.x - cw).max(inner.min.x), inner.min.y),
            inner.max,
        );
        clip.rect_filled(cap, CornerRadius::ZERO, theme::ACCENT_WARM.gamma_multiply(0.25));
        clip.vline(cap.min.x, cap.y_range(), Stroke::new(1.0, theme::ACCENT_WARM));
        if cap.width() > 46.0 {
            clip.text(
                cap.center(),
                Align2::CENTER_CENTER,
                "TRAILING",
                egui::FontId::monospace(9.0),
                theme::ACCENT_WARM,
            );
        }
    }

    // ruler: start/end offsets under the band
    p.text(
        pos2(bar.min.x + 2.0, bar.max.y + 7.0),
        Align2::LEFT_CENTER,
        "0x0",
        egui::FontId::monospace(9.0),
        theme::EDGE,
    );
    p.text(
        pos2(bar.max.x - 2.0, bar.max.y + 7.0),
        Align2::RIGHT_CENTER,
        format!("{:#x}", rep.size_bytes),
        egui::FontId::monospace(9.0),
        theme::EDGE,
    );
}
