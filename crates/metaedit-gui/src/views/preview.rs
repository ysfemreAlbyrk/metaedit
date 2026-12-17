//! Image preview window — shows the active tab's thumbnail in a
//! floating egui window.

use eframe::egui;

use crate::state::App;

pub(crate) fn preview_window(app: &mut App, ctx: &egui::Context) {
    if !app.preview_open {
        return;
    }
    let thumb = app.active_doc().and_then(|d| d.thumb.clone());
    let Some((uri, bytes)) = thumb else {
        app.preview_open = false;
        return;
    };
    let mut open = app.preview_open;
    egui::Window::new("Preview")
        .id(egui::Id::new("img-preview"))
        .open(&mut open)
        .default_size([640.0, 480.0])
        .resizable(true)
        .show(ctx, |ui| {
            ui.centered_and_justified(|ui| {
                ui.add(
                    egui::Image::from_bytes(uri.clone(), bytes.clone())
                        .fit_to_exact_size(ui.available_size()),
                );
            });
        });
    app.preview_open = open;
}
