//! Compare mode — two files side by side with push/pull actions.

use eframe::egui;
use egui::{Align, CornerRadius, Frame, Layout, RichText, Stroke};
use egui_phosphor::regular as ic;
use metaedit_core::{inspect, undo, MetaField};

use crate::document::CompareSide;
use crate::state::App;
use crate::theme;
use crate::widgets::kind_badge;

// compare mode
// ---------------------------------------------------------------------------

/// What a compare column wants the app to do after rendering (avoids holding
/// two mutable borrows of App while also calling its methods).
#[derive(Clone, Copy)]
pub(crate) enum CmpAction {
    Open(bool),
    Close(bool),
    Save(bool),
    Undo(bool),
    Swap,
}

pub(crate) fn compare_view(ui: &mut egui::Ui, app: &mut App) {
    let mut actions: Vec<CmpAction> = Vec::new();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("COMPARE")
                .size(11.0)
                .color(theme::TEXT_DIM)
                .strong(),
        );
        ui.label(
            RichText::new(format!(
                "{} / {} pushes a value into the other file's pending edits — shared rows, one scroll",
                ic::ARROW_RIGHT,
                ic::ARROW_LEFT
            ))
            .size(11.0)
            .color(theme::EDGE),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let both = app.cmp_left.is_some() && app.cmp_right.is_some();
            if ui
                .add_enabled(
                    both,
                    egui::Button::new(RichText::new(format!("{}  swap", ic::SWAP)).size(11.5)),
                )
                .on_hover_text("Swap left and right files")
                .clicked()
            {
                actions.push(CmpAction::Swap);
            }
        });
    });
    ui.add_space(10.0);

    // side headers — one per half, scroll-independent
    ui.columns(2, |cols| {
        cmp_side_header(&mut cols[0], &app.cmp_left, true, &mut actions);
        cmp_side_header(&mut cols[1], &app.cmp_right, false, &mut actions);
    });

    if app.cmp_left.is_none() && app.cmp_right.is_none() {
        ui.add_space(50.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(ic::ARROWS_LEFT_RIGHT)
                    .size(34.0)
                    .color(theme::EDGE),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("load two files — drop each on its half")
                    .size(13.0)
                    .color(theme::TEXT_DIM),
            );
        });
    } else {
        ui.add_space(8.0);
        cmp_rows(ui, &mut app.cmp_left, &mut app.cmp_right);
    }

    for action in actions {
        match action {
            CmpAction::Open(left) => app.pick_compare_file(left),
            CmpAction::Close(left) => {
                if left {
                    app.cmp_left = None;
                } else {
                    app.cmp_right = None;
                }
            }
            CmpAction::Save(left) => app.save_compare_side(left),
            CmpAction::Undo(left) => {
                let r = {
                    let Some(side) =
                        (if left { &mut app.cmp_left } else { &mut app.cmp_right })
                    else {
                        continue;
                    };
                    let path = side.path.clone();
                    match undo(&path) {
                        Ok(_) => {
                            if let Ok(i) = inspect(&path) {
                                side.insp = i;
                            }
                            side.edits.clear();
                            Ok("Undid last change".to_string())
                        }
                        Err(e) => Err(format!("[{}] {}", e.code.as_str(), e.message)),
                    }
                };
                match r {
                    Ok(m) => app.set_status(m, false),
                    Err(m) => app.set_status(m, true),
                }
            }
            CmpAction::Swap => std::mem::swap(&mut app.cmp_left, &mut app.cmp_right),
        }
    }
}


/// One side's header card — or a drop target when empty.
pub(crate) fn cmp_side_header(
    ui: &mut egui::Ui,
    side: &Option<CompareSide>,
    left: bool,
    actions: &mut Vec<CmpAction>,
) {
    let Some(s) = side else {
        Frame::new()
            .fill(theme::BG_PANEL)
            .stroke(Stroke::new(1.0, theme::EDGE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 18))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(ic::FOLDER_DOTTED)
                            .size(18.0)
                            .color(theme::EDGE),
                    );
                    ui.label(
                        RichText::new(if left {
                            "drop left file here"
                        } else {
                            "drop right file here"
                        })
                        .size(12.5)
                        .color(theme::TEXT_DIM),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new(format!("{}  Open…", ic::FOLDER_OPEN)).size(11.5))
                            .clicked()
                        {
                            actions.push(CmpAction::Open(left));
                        }
                    });
                });
            });
        return;
    };

    let dirty = s.dirty_edits().len();
    let name = s
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let kind = s.insp.kind;
    let path_disp = s.path.display().to_string();
    Frame::new()
        .fill(theme::BG_PANEL)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                kind_badge(ui, kind);
                ui.label(RichText::new(name).size(14.0).color(theme::TEXT).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(RichText::new(ic::X).size(11.0).color(theme::TEXT_DIM))
                        .on_hover_text("Close this side")
                        .clicked()
                    {
                        actions.push(CmpAction::Close(left));
                    }
                    let save = ui.add_enabled(
                        dirty > 0,
                        egui::Button::new(
                            RichText::new(format!("{} Save", ic::FLOPPY_DISK))
                                .color(theme::BG_DEEP)
                                .strong(),
                        )
                        .fill(if dirty > 0 { theme::ACCENT } else { theme::BG_RAISED }),
                    );
                    if save.clicked() {
                        actions.push(CmpAction::Save(left));
                    }
                    if ui
                        .button(
                            RichText::new(ic::ARROW_COUNTER_CLOCKWISE)
                                .size(11.0)
                                .color(theme::TEXT_DIM),
                        )
                        .on_hover_text("Undo last recorded change to this file")
                        .clicked()
                    {
                        actions.push(CmpAction::Undo(left));
                    }
                    if dirty > 0 {
                        ui.label(
                            RichText::new(format!("● {dirty}"))
                                .size(11.5)
                                .color(theme::ACCENT_WARM),
                        );
                    }
                });
            });
            ui.label(
                RichText::new(path_disp)
                    .size(10.5)
                    .color(theme::TEXT_DIM)
                    .monospace(),
            );
        });
}

/// Renders one side's value cell — editable when the field is writable on
/// that side, dimmed read-only text otherwise, "not present" when the key
/// doesn't exist in that file at all.
pub(crate) fn cmp_value_cell(
    ui: &mut egui::Ui,
    side: Option<&mut CompareSide>,
    f: Option<&MetaField>,
    val_w: f32,
) {
    match (side, f) {
        (Some(s), Some(f)) if f.writable => {
            let text = s
                .edits
                .entry(f.key.clone())
                .or_insert_with(|| f.value.clone().unwrap_or_default());
            ui.add(
                egui::TextEdit::singleline(text)
                    .desired_width(val_w)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(f.example.clone().unwrap_or_default()),
            );
        }
        (_, Some(f)) => {
            let v = f.value.clone().unwrap_or_default();
            ui.label(
                RichText::new(if v.is_empty() { "—".into() } else { v })
                    .size(12.0)
                    .color(theme::TEXT_DIM)
                    .monospace(),
            );
        }
        _ => {
            ui.label(
                RichText::new("not present")
                    .size(11.0)
                    .italics()
                    .color(theme::EDGE),
            );
        }
    }
}

/// The unified field table: every row contains BOTH sides' cells, so the
/// two halves can never scroll out of sync — there is only one ScrollArea.
/// Keys are the ordered union of both files' fields; a field missing on one
/// side renders an empty cell there.
pub(crate) fn cmp_rows(
    ui: &mut egui::Ui,
    left: &mut Option<CompareSide>,
    right: &mut Option<CompareSide>,
) {
    let mut keys: Vec<String> = Vec::new();
    for side in [left.as_ref(), right.as_ref()].into_iter().flatten() {
        for f in &side.insp.fields {
            if !keys.contains(&f.key) {
                keys.push(f.key.clone());
            }
        }
    }

    let label_w = 150.0f32;
    let arrows_w = 92.0f32;
    let val_w = ((ui.available_width() - label_w * 2.0 - arrows_w - 60.0) / 2.0).max(110.0);

    let mut last_ns = String::new();
    egui::ScrollArea::vertical()
        .id_salt("cmp-rows")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for key in &keys {
                let lf = left
                    .as_ref()
                    .and_then(|s| s.insp.fields.iter().find(|f| &f.key == key))
                    .cloned();
                let rf = right
                    .as_ref()
                    .and_then(|s| s.insp.fields.iter().find(|f| &f.key == key))
                    .cloned();
                let ns = key.split('.').next().unwrap_or("");
                if ns != last_ns {
                    last_ns = ns.to_string();
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(last_ns.to_uppercase())
                            .size(10.0)
                            .color(theme::ns_color(&last_ns))
                            .strong()
                            .monospace(),
                    );
                }
                // currently-shown text per side (edit buffer, else original)
                let shown = |side: &Option<CompareSide>, f: &Option<MetaField>| {
                    side.as_ref()
                        .and_then(|s| s.edits.get(key).cloned())
                        .or_else(|| f.as_ref().and_then(|g| g.value.clone()))
                        .unwrap_or_default()
                };
                let shown_l = shown(left, &lf);
                let shown_r = shown(right, &rf);
                let mark_diff =
                    lf.is_some() && rf.is_some() && !shown_l.is_empty() && !shown_r.is_empty()
                        && shown_l != shown_r;

                ui.horizontal(|ui| {
                    // left label + key
                    let (lt, lk) = match &lf {
                        Some(f) => (f.label.clone(), f.key.clone()),
                        None => (key.clone(), String::new()),
                    };
                    ui.vertical(|ui| {
                        ui.set_min_width(label_w);
                        ui.set_max_width(label_w);
                        ui.label(RichText::new(lt).size(12.0).color(theme::TEXT));
                        if !lk.is_empty() {
                            ui.label(
                                RichText::new(lk).size(9.5).color(theme::TEXT_DIM).monospace(),
                            );
                        }
                    });
                    ui.add_space(6.0);
                    cmp_value_cell(ui, left.as_mut(), lf.as_ref(), val_w);
                    // center column: transfer arrows + diff marker — fixed
                    // alloc; vertical_centered would grab all remaining width
                    ui.allocate_ui_with_layout(
                        egui::vec2(arrows_w, 30.0),
                        Layout::top_down(Align::Center),
                        |ui| {
                            ui.horizontal(|ui| {
                            let can_lr =
                                rf.as_ref().map(|g| g.writable).unwrap_or(false) && !shown_l.is_empty();
                            if ui
                                .add_enabled(
                                    can_lr,
                                    egui::Button::new(
                                        RichText::new(ic::ARROW_RIGHT).size(12.0),
                                    )
                                    .frame_when_inactive(false),
                                )
                                .on_hover_text("Push left value → right's pending edits")
                                .clicked()
                            {
                                if let Some(r) = right.as_mut() {
                                    r.edits.insert(key.clone(), shown_l.clone());
                                }
                            }
                            if mark_diff {
                                ui.label(
                                    RichText::new(ic::NOT_EQUALS)
                                        .size(11.0)
                                        .color(theme::ACCENT_WARM),
                                )
                                .on_hover_text("values differ between the two files");
                            }
                            let can_rl =
                                lf.as_ref().map(|g| g.writable).unwrap_or(false) && !shown_r.is_empty();
                            if ui
                                .add_enabled(
                                    can_rl,
                                    egui::Button::new(
                                        RichText::new(ic::ARROW_LEFT).size(12.0),
                                    )
                                    .frame_when_inactive(false),
                                )
                                .on_hover_text("Push right value → left's pending edits")
                                .clicked()
                            {
                                if let Some(l) = left.as_mut() {
                                    l.edits.insert(key.clone(), shown_r.clone());
                                }
                            }
                            });
                        },
                    );
                    cmp_value_cell(ui, right.as_mut(), rf.as_ref(), val_w);
                    ui.add_space(6.0);
                    // right label + key
                    let (rt, rk) = match &rf {
                        Some(f) => (f.label.clone(), f.key.clone()),
                        None => (key.clone(), String::new()),
                    };
                    ui.vertical(|ui| {
                        ui.set_min_width(label_w);
                        ui.set_max_width(label_w);
                        ui.label(RichText::new(rt).size(12.0).color(theme::TEXT));
                        if !rk.is_empty() {
                            ui.label(
                                RichText::new(rk).size(9.5).color(theme::TEXT_DIM).monospace(),
                            );
                        }
                    });
                });
                ui.add_space(2.0);
                ui.separator();
                ui.add_space(2.0);
            }
        });
}
