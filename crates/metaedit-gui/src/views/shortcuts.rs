//! Global keyboard shortcuts — skipped while a text field owns the
//! keyboard (Ctrl+O open, Ctrl+S save, Ctrl+Z undo, Ctrl+W close tab,
//! Ctrl+Tab / Ctrl+Shift+Tab cycle tabs).

use eframe::egui;

use crate::state::{App, Mode};

pub(crate) fn shortcuts(app: &mut App, ctx: &egui::Context) {
    if ctx.wants_keyboard_input() {
        return;
    }
    let (open, save, undo_k, close, next, prev) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::O) && i.modifiers.command,
            i.key_pressed(egui::Key::S) && i.modifiers.command,
            i.key_pressed(egui::Key::Z) && i.modifiers.command,
            i.key_pressed(egui::Key::W) && i.modifiers.command,
            i.key_pressed(egui::Key::Tab) && i.modifiers.command && !i.modifiers.shift,
            i.key_pressed(egui::Key::Tab) && i.modifiers.command && i.modifiers.shift,
        )
    });
    if open && app.mode == Mode::Edit {
        app.open_dialog();
    }
    if save && app.mode == Mode::Edit {
        app.save();
    }
    if undo_k && app.mode == Mode::Edit {
        app.do_undo();
    }
    if close && app.mode == Mode::Edit {
        if let Some(i) = app.active {
            app.try_close_tab(i);
        }
    }
    if (next || prev) && !app.docs.is_empty() {
        let n = app.docs.len();
        let cur = app.active.unwrap_or(0);
        app.focus_tab(if next { (cur + 1) % n } else { (cur + n - 1) % n });
    }
}
