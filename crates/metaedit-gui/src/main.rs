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
use egui::{Align2, CornerRadius, Stroke};

use crate::chrome::{app_icon, resize_zones, style_native_window, title_bar};
use crate::state::{App, Mode};
use crate::views::{center_panel, sidebar::left_panel, statusbar::status_bar, topbar::top_bar};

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

        // drag & drop — in compare mode the drop position picks the side,
        // otherwise each dropped file becomes (or focuses) a tab
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(f) = dropped.first() {
            if let Some(p) = &f.path {
                if self.mode == Mode::Compare {
                    let center_x = ctx.content_rect().center().x;
                    let x = ctx
                        .input(|i| i.pointer.interact_pos().map(|p| p.x))
                        .unwrap_or(center_x - 1.0);
                    self.load_compare_side(x < center_x, p.clone());
                } else {
                    self.open_doc(p.clone());
                }
            }
        }
        // file hovering: status hint + translucent drop overlay with an accent frame
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            self.set_status(
                if self.mode == Mode::Compare {
                    "Drop on the half you want to load"
                } else {
                    "Drop to open"
                },
                false,
            );
            let rect = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop-overlay"),
            ));
            painter.rect_filled(
                rect,
                CornerRadius::ZERO,
                theme::BG_DEEP.linear_multiply(0.55),
            );
            painter.rect_stroke(
                rect.shrink(8.0),
                CornerRadius::same(14),
                Stroke::new(2.0, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if self.mode == Mode::Compare {
                    "drop on a half to load that side"
                } else {
                    "drop to open"
                },
                egui::FontId::proportional(22.0),
                theme::ACCENT,
            );
            ctx.request_repaint();
        }

        // keyboard shortcuts — skipped while a text field owns the keyboard
        if !ctx.wants_keyboard_input() {
            let (open, save, undo_k, close, next, prev) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::O) && i.modifiers.command,
                    i.key_pressed(egui::Key::S) && i.modifiers.command,
                    i.key_pressed(egui::Key::Z) && i.modifiers.command,
                    i.key_pressed(egui::Key::W) && i.modifiers.command,
                    i.key_pressed(egui::Key::Tab)
                        && i.modifiers.command
                        && !i.modifiers.shift,
                    i.key_pressed(egui::Key::Tab)
                        && i.modifiers.command
                        && i.modifiers.shift,
                )
            });
            if open && self.mode == Mode::Edit {
                self.open_dialog();
            }
            if save && self.mode == Mode::Edit {
                self.save();
            }
            if undo_k && self.mode == Mode::Edit {
                self.do_undo();
            }
            if close && self.mode == Mode::Edit {
                if let Some(i) = self.active {
                    self.try_close_tab(i);
                }
            }
            if (next || prev) && !self.docs.is_empty() {
                let n = self.docs.len();
                let cur = self.active.unwrap_or(0);
                self.focus_tab(if next { (cur + 1) % n } else { (cur + n - 1) % n });
            }
        }

        // image preview window — shows the active tab's thumbnail
        if self.preview_open {
            let thumb = self.active_doc().and_then(|d| d.thumb.clone());
            if let Some((uri, bytes)) = thumb {
                let mut open = self.preview_open;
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
                self.preview_open = open;
            } else {
                self.preview_open = false;
            }
        }

        title_bar(self, ctx);
        top_bar(self, ctx);
        status_bar(self, ctx);
        // Compare needs the full window width; Edit/Structure keep the sidebar.
        if self.mode != Mode::Compare {
            left_panel(self, ctx);
        }
        center_panel(self, ctx);
        resize_zones(ctx);

        // Window border: a 1px hairline along the outer edge gives the
        // borderless window a defined silhouette against same-colored
        // backgrounds. Hidden while maximized (the screen edge is enough).
        if !maximized {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("window-border"),
            ));
            painter.rect_stroke(
                ctx.content_rect().shrink(0.5),
                CornerRadius::ZERO,
                Stroke::new(1.0, theme::EDGE),
                egui::StrokeKind::Outside,
            );
        }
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
