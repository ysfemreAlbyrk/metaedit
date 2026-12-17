//! metaedit-gui — a clean desktop app for reading and editing file metadata.

// Release builds are pure-GUI: no console window. Debug builds keep the
// console so eprintln!/log output stays visible.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chrome;
mod document;
mod state;
mod theme;
mod views;
mod widgets;

use eframe::egui;

use crate::chrome::{app_icon, style_native_window};
use crate::state::App;

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // fold in finished background jobs first so the frame draws fresh
        self.poll_jobs(ctx);

        // One-time: ask DWM for rounded corners + a real drop shadow on
        // the borderless window (Windows 11; silently no-ops elsewhere).
        if !self.dwm_styled {
            self.dwm_styled = true;
            style_native_window(frame);
        }

        // Windows 11 DWM quirk: restoring a borderless window from maximized
        // can leave a stale swapchain frame — repaint on the transition.
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized != self.was_maximized {
            self.was_maximized = maximized;
            ctx.request_repaint();
        }

        // everything per-frame that draws or handles input lives in views
        views::draw(self, ctx);
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("metaedit")
            .with_decorations(false)
            .with_inner_size([1240.0, 760.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "metaedit",
        opts,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
