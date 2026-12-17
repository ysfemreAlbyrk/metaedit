//! Edit view — field rows and the pending-edit workflow.

use eframe::egui;
use egui::{Align, CornerRadius, Frame, Layout, Pos2, RichText, Stroke, Vec2};
use egui_phosphor::regular as ic;
use metaedit_core::MetaField;

use crate::document::{differs, Document};
use crate::state::App;
use crate::theme;
use crate::widgets::mode_picker;

pub(crate) fn field_row(ui: &mut egui::Ui, f: &MetaField, doc: &mut Document) {
    ui.horizontal(|ui| {
        // key / label column
        ui.vertical(|ui| {
            ui.set_min_width(210.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&f.label).size(13.0).color(theme::TEXT));
                let edited = doc
                    .edits
                    .get(&f.key)
                    .map(|v| differs(v, doc.original.get(&f.key).and_then(|o| o.as_deref())))
                    .unwrap_or(false);
                if edited && !doc.removed.contains(&f.key) {
                    ui.label(
                        RichText::new("modified")
                            .size(9.5)
                            .color(theme::ACCENT_WARM)
                            .strong(),
                    );
                }
            });
            ui.label(
                RichText::new(&f.key).size(10.5).color(theme::TEXT_DIM).monospace(),
            );
        });

        ui.add_space(8.0);

        // value column
        let is_removed = doc.removed.contains(&f.key);
        if f.writable {
            let text = doc
                .edits
                .entry(f.key.clone())
                .or_insert_with(|| f.value.clone().unwrap_or_default());
            match f.value_kind {
                metaedit_core::ValueKind::Boolean => {
                    let mut v = matches!(text.trim(), "true" | "1" | "yes" | "on");
                    let resp = ui.checkbox(&mut v, "");
                    if resp.changed() {
                        *text = v.to_string();
                        doc.removed.remove(&f.key);
                    }
                    ui.label(
                        RichText::new(if v { "true" } else { "false" })
                            .size(11.5)
                            .color(theme::TEXT_DIM)
                            .monospace(),
                    );
                }
                metaedit_core::ValueKind::Raw => {
                    let resp = ui.add(
                        egui::TextEdit::multiline(text)
                            .desired_width(340.0)
                            .desired_rows(4)
                            .font(egui::TextStyle::Monospace)
                            .text_color(if is_removed { theme::TEXT_DIM } else { theme::TEXT })
                            .hint_text(f.example.clone().unwrap_or_default()),
                    );
                    if resp.changed() {
                        doc.removed.remove(&f.key);
                    }
                    if resp.hovered() && f.description.is_some() {
                        resp.on_hover_text(f.description.clone().unwrap());
                    }
                }
                _ => {
                    let resp = ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(300.0)
                            .font(egui::TextStyle::Monospace)
                            .text_color(if is_removed { theme::TEXT_DIM } else { theme::TEXT })
                            .hint_text(f.example.clone().unwrap_or_default()),
                    );
                    if resp.changed() {
                        doc.removed.remove(&f.key);
                    }
                    if resp.hovered() && f.description.is_some() {
                        resp.on_hover_text(f.description.clone().unwrap());
                    }
                }
            }
            if f.value_kind == metaedit_core::ValueKind::DateTime
                && ui
                    .button(RichText::new(ic::CLOCK).size(12.0).color(theme::ACCENT))
                    .on_hover_text("Fill with the current local time")
                    .clicked()
            {
                doc.edits.insert(
                    f.key.clone(),
                    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                );
                doc.removed.remove(&f.key);
            }
            // remove / restore button
            if is_removed {
                if ui
                    .button(
                        RichText::new(format!("{} restore", ic::ARROW_COUNTER_CLOCKWISE))
                            .size(11.0)
                            .color(theme::ACCENT),
                    )
                    .on_hover_text("Cancel removal")
                    .clicked()
                {
                    doc.removed.remove(&f.key);
                }
            } else if ui
                .button(
                    RichText::new(format!("{} clear", ic::TRASH))
                        .size(11.0)
                        .color(theme::DANGER),
                )
                .on_hover_text("Mark field for removal")
                .clicked()
            {
                doc.removed.insert(f.key.clone());
            }
            if is_removed {
                ui.label(RichText::new("will be removed").size(11.0).color(theme::DANGER));
            }
        } else {
            ui.add(
                egui::TextEdit::singleline(&mut f.value.clone().unwrap_or_default())
                    .desired_width(300.0)
                    .font(egui::TextStyle::Monospace)
                    .text_color(theme::TEXT_DIM)
                    .interactive(false),
            );
            ui.label(RichText::new("read-only").size(10.5).color(theme::TEXT_DIM));
        }

        // copy current value to clipboard
        let copy_val = if f.writable {
            doc.edits.get(&f.key).cloned().or_else(|| f.value.clone())
        } else {
            f.value.clone()
        };
        if let Some(v) = copy_val {
            if !v.is_empty()
                && ui
                    .button(RichText::new(ic::COPY).size(12.0).color(theme::TEXT_DIM))
                    .on_hover_text("Copy value")
                    .clicked()
            {
                ui.ctx().copy_text(v);
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:?}", f.value_kind).to_lowercase())
                    .size(10.5)
                    .color(theme::TEXT_DIM),
            );
        });
    });
}

/// The edit view's toolbar cluster — lives in the doc bar's right group.
/// Called inside a `right_to_left` layout, so items are added in
/// right-to-left order: Save first, view controls last.
pub(crate) fn edit_controls(ui: &mut egui::Ui, app: &mut App, filter_w: f32) {
    let dirty = app
        .active_doc()
        .map(|d| d.dirty_edits())
        .unwrap_or_default();
    let save = ui.add_enabled(
        !dirty.is_empty(),
        egui::Button::new(
            RichText::new(format!("{}  Save changes", ic::FLOPPY_DISK))
                .color(if !dirty.is_empty() {
                    theme::BG_DEEP
                } else {
                    theme::TEXT_DIM
                })
                .strong(),
        )
        .fill(if !dirty.is_empty() { theme::ACCENT } else { theme::BG_RAISED }),
    );
    if save.clicked() {
        app.save();
    }
    if !dirty.is_empty() {
        let tip = dirty
            .iter()
            .map(|e| match &e.value {
                Some(v) => format!("{} = {}", e.key, v),
                None => format!("{}  (remove)", e.key),
            })
            .collect::<Vec<_>>()
            .join("\n");
        ui.label(
            RichText::new(format!("● {} pending", dirty.len()))
                .size(11.5)
                .color(theme::ACCENT_WARM),
        )
        .on_hover_text(tip);
    }
    if app.active_doc().is_some() {
        if ui
            .button(RichText::new(format!("{}  Copy JSON", ic::CLIPBOARD_TEXT)).size(11.5))
            .on_hover_text("Copy the full inspection as JSON")
            .clicked()
        {
            app.copy_json(ui.ctx());
        }
        if ui
            .button(RichText::new(format!("{}  Export…", ic::EXPORT)).size(11.5))
            .on_hover_text("Write the inspection JSON to a file")
            .clicked()
        {
            app.export_json();
        }
    }
    // hairline between the action cluster and the view toggles
    ui.add_space(4.0);
    let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 18.0), egui::Sense::hover());
    ui.painter().vline(
        sep_rect.center().x,
        sep_rect.y_range(),
        Stroke::new(1.0, theme::EDGE),
    );
    ui.add_space(4.0);
    ui.checkbox(&mut app.show_readonly, "show read-only");
    ui.add(
        egui::TextEdit::singleline(&mut app.filter)
            .desired_width(filter_w)
            .hint_text(format!("{}  Filter by key or label…", ic::MAGNIFYING_GLASS)),
    );
    mode_picker(ui, &mut app.edit_mode);
}

/// File-type glyph for a recent path — extension-sniffed, cheap.
fn recent_icon(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" | "png" | "webp" | "tif" | "tiff" | "gif" => ic::IMAGE,
        "pdf" => ic::FILE_PDF,
        "mp3" | "flac" | "ogg" | "opus" | "m4a" | "wav" => ic::MUSIC_NOTE,
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" => ic::FILM_STRIP,
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" => ic::FILE_DOC,
        "zip" | "rar" | "7z" => ic::ARCHIVE,
        "ttf" | "otf" | "ttc" => ic::TEXT_T,
        "svg" => ic::VECTOR_TWO,
        "exe" | "dll" => ic::APP_WINDOW,
        _ => ic::FILE,
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Blank-page / no-file view — a quiet hero block, an explicit open
/// button, and recent files as clickable cards.
fn empty_state(ui: &mut egui::Ui, app: &mut App) {
    ui.add_space(64.0);
    ui.vertical_centered(|ui| {
        // fixed-rect badge — Frame::show would stretch to the row's full width
        let (badge, _) =
            ui.allocate_exact_size(Vec2::new(62.0, 62.0), egui::Sense::hover());
        ui.painter().rect_filled(badge, CornerRadius::same(14), theme::BG_RAISED);
        ui.painter().rect_stroke(
            badge,
            CornerRadius::same(14),
            Stroke::new(1.0, theme::EDGE),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            ic::DIAMONDS_FOUR,
            egui::FontId::proportional(30.0),
            theme::ACCENT,
        );
        ui.add_space(14.0);
        ui.label(RichText::new("No file open").size(18.0).color(theme::TEXT).strong());
        ui.add_space(2.0);
        ui.label(
            RichText::new("Drop a file anywhere, or")
                .size(12.5)
                .color(theme::TEXT_DIM),
        );
        ui.add_space(12.0);
        if ui
            .add(
                egui::Button::new(
                    RichText::new(format!("{}  Open file…", ic::FOLDER_OPEN))
                        .size(13.0)
                        .color(theme::BG_DEEP)
                        .strong(),
                )
                .fill(theme::ACCENT)
                .min_size(Vec2::new(140.0, 32.0)),
            )
            .clicked()
        {
            app.open_dialog();
        }
        ui.add_space(10.0);
        ui.label(
            RichText::new("JPEG · PNG · WebP · TIFF · GIF · PDF · audio · video · office · archives · fonts")
                .size(11.0)
                .color(theme::EDGE),
        );
    });

    if app.recent.is_empty() {
        return;
    }
    ui.add_space(36.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new("RECENT")
                .size(11.0)
                .color(theme::TEXT_DIM)
                .strong(),
        );
        ui.add_space(10.0);
        const CARD_W: f32 = 196.0;
        const CARD_H: f32 = 50.0;
        let mut open: Option<std::path::PathBuf> = None;
        for row in app.recent.iter().take(6).collect::<Vec<_>>().chunks(3) {
            // center the row — a ui.horizontal inside vertical_centered
            // spans the full width, so pad the left edge manually
            let row_w = row.len() as f32 * CARD_W + (row.len() - 1) as f32 * 10.0;
            let pad = ((ui.available_width() - row_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.spacing_mut().item_spacing.x = 10.0;
                for p in row {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(CARD_W, CARD_H), egui::Sense::hover());
                    let resp = ui.interact(rect, ui.id().with(*p), egui::Sense::click());
                    let fill = if resp.hovered() { theme::BG_HOVER } else { theme::BG_RAISED };
                    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0, theme::EDGE),
                        egui::StrokeKind::Inside,
                    );
                    let inner = rect.shrink2(Vec2::new(11.0, 0.0));
                    let mut cur = inner.min.x;
                    let icon_g = ui.painter().layout_no_wrap(
                        recent_icon(p).to_string(),
                        egui::FontId::proportional(15.0),
                        theme::TEXT_DIM,
                    );
                    let icon_w = icon_g.size().x;
                    ui.painter().galley(
                        Pos2::new(cur, rect.center().y - icon_g.size().y * 0.5),
                        icon_g,
                        theme::TEXT_DIM,
                    );
                    cur += icon_w + 9.0;
                    let name = truncate(
                        &p.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| p.display().to_string()),
                        20,
                    );
                    ui.painter().text(
                        Pos2::new(cur, rect.center().y - 7.0),
                        egui::Align2::LEFT_CENTER,
                        name,
                        egui::FontId::proportional(11.5),
                        theme::TEXT,
                    );
                    let dir = truncate(
                        &p.parent()
                            .map(|d| d.display().to_string())
                            .unwrap_or_default(),
                        26,
                    );
                    ui.painter().text(
                        Pos2::new(cur, rect.center().y + 8.0),
                        egui::Align2::LEFT_CENTER,
                        dir,
                        egui::FontId::proportional(9.5),
                        theme::TEXT_DIM,
                    );
                    resp.clone()
                        .on_hover_text(p.display().to_string())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        open = Some((*p).clone());
                    }
                }
            });
            ui.add_space(10.0);
        }
        if let Some(p) = open {
            app.open_doc(p);
        }
    });
}

pub(crate) fn edit_view(ui: &mut egui::Ui, app: &mut App) {
            let filter = app.filter.clone();
            let show_readonly = app.show_readonly;
            let Some(doc) = app.active_doc_mut() else {
                empty_state(ui, app);
                return;
            };

            if !doc.insp.warnings.is_empty() {
                for w in doc.insp.warnings.clone() {
                    ui.label(
                        RichText::new(format!("{}  {w}", ic::WARNING))
                            .size(11.5)
                            .color(theme::ACCENT_WARM),
                    );
                }
                ui.add_space(6.0);
            }

            // group fields by namespace, preserving order
            let mut groups: Vec<(String, Vec<MetaField>)> = Vec::new();
            for f in &doc.insp.fields {
                if !filter.is_empty()
                    && !f.key.to_lowercase().contains(&filter.to_lowercase())
                    && !f.label.to_lowercase().contains(&filter.to_lowercase())
                {
                    continue;
                }
                if !show_readonly && !f.writable {
                    continue;
                }
                if let Some((_, v)) = groups.iter_mut().find(|(n, _)| n == &f.namespace) {
                    v.push(f.clone());
                } else {
                    groups.push((f.namespace.clone(), vec![f.clone()]));
                }
            }

            egui::ScrollArea::vertical().show(ui, |ui| {
                for (ns, fields) in groups {
                    let color = theme::ns_color(&ns);
                    Frame::new()
                        .fill(theme::BG_PANEL)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            egui::CollapsingHeader::new(
                                RichText::new(format!(
                                    "{}   ({} fields)",
                                    ns.to_uppercase(),
                                    fields.len()
                                ))
                                .size(12.0)
                                .color(color)
                                .strong()
                                .monospace(),
                            )
                            .id_salt(format!("ns-{ns}"))
                            .default_open(true)
                            .show(ui, |ui| {
                                ui.add_space(6.0);
                                for f in &fields {
                                    field_row(ui, f, doc);
                                    ui.add_space(2.0);
                                }
                            });
                        });
                    ui.add_space(10.0);
                }
            });
}

