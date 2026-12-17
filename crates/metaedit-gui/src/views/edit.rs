//! Edit view — field rows and the pending-edit workflow.

use eframe::egui;
use egui::{Align, CornerRadius, Frame, Layout, RichText};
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

pub(crate) fn edit_view(ui: &mut egui::Ui, app: &mut App) {
    // toolbar
    ui.horizontal(|ui| {
                ui.label(
                    RichText::new("METADATA")
                        .size(11.0)
                        .color(theme::TEXT_DIM)
                        .strong(),
                );
                ui.add_space(12.0);
                mode_picker(ui, &mut app.edit_mode);
                ui.add_space(12.0);
                ui.add(
                    egui::TextEdit::singleline(&mut app.filter)
                        .desired_width(200.0)
                        .hint_text(format!("{}  Filter by key or label…", ic::MAGNIFYING_GLASS)),
                );
                ui.checkbox(&mut app.show_readonly, "show read-only");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                    ui.add_space(6.0);
                    if app.active_doc().is_some() {
                        if ui
                            .button(
                                RichText::new(format!("{}  Copy JSON", ic::CLIPBOARD_TEXT))
                                    .size(11.5),
                            )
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
                });
            });
            ui.add_space(10.0);

            let filter = app.filter.clone();
            let show_readonly = app.show_readonly;
            let Some(doc) = app.active_doc_mut() else {
                // empty state
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(ic::DIAMONDS_FOUR).size(42.0).color(theme::EDGE));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("No file open")
                            .size(18.0)
                            .color(theme::TEXT_DIM),
                    );
                    ui.label(
                        RichText::new("JPEG · PNG · WebP · TIFF · GIF · PDF")
                            .size(12.0)
                            .color(theme::EDGE),
                    );
                });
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

