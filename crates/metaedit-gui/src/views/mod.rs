//! View panels — the left sidebar, top bar, status bar and the
//! mode-switched central view (edit / compare / structure).

use eframe::egui;
use egui::Frame;

use self::{compare::compare_view, edit::edit_view, structure::structure_view};
use crate::state::{App, Mode};
use crate::theme;

pub mod compare;
pub mod edit;
pub mod sidebar;
pub mod statusbar;
pub mod structure;
pub mod topbar;

pub(crate) fn center_panel(app: &mut App, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::BG_DEEP).inner_margin(egui::Margin::same(18)))
        .show(ctx, |ui| match app.mode {
            Mode::Edit => edit_view(ui, app),
            Mode::Compare => compare_view(ui, app),
            Mode::Structure => structure_view(ui, app),
        });
}
