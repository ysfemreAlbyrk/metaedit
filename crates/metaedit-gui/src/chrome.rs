//! Window chrome: custom title bar, resize zones, DWM styling, icon.

use std::sync::Arc;

use eframe::egui;
use egui::{pos2, vec2, Align, Align2, Area, Color32, CornerRadius, CursorIcon, Frame, PointerButton, ResizeDirection, RichText, Sense, Shape, Stroke, ViewportCommand};
use egui_phosphor::regular as ic;

use crate::state::App;
use crate::theme;

/// The accent-diamond mark — drawn, not a glyph.
pub(crate) fn paint_mark(painter: &egui::Painter, c: egui::Pos2, r: f32, core_r: f32, core_col: Color32) {
    let diamond = |rr: f32, col: Color32| {
        Shape::convex_polygon(
            vec![
                c + vec2(0.0, -rr),
                c + vec2(rr, 0.0),
                c + vec2(0.0, rr),
                c + vec2(-rr, 0.0),
            ],
            col,
            Stroke::NONE,
        )
    };
    painter.add(diamond(r, theme::ACCENT));
    painter.add(diamond(core_r, core_col));
}

// ---------------------------------------------------------------------------
// custom title bar (decorations=false)
// ---------------------------------------------------------------------------


/// minimize/maximize/close buttons — the window chrome is ours.
pub(crate) fn title_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("titlebar")
        .exact_height(40.0)
        .frame(
            Frame::new()
                .fill(theme::BG_DEEP)
                .inner_margin(egui::Margin::symmetric(10, 0)),
        )
        .show(ctx, |ui| {
            // Canonical pattern (egui custom_window_frame example): register
            // the drag interact on the WHOLE bar rect first; the window
            // buttons and nav switcher are allocated afterwards so they
            // win clicks at their spots, while every other pixel drags.
            let bar_rect = ui.max_rect().expand2(vec2(10.0, 0.0));
            let bar_resp =
                ui.interact(bar_rect, egui::Id::new("titlebar_drag"), Sense::click_and_drag());
            if bar_resp.drag_started_by(PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if bar_resp.double_clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
            }

            // hairline separator under the bar
            let sep = ui.max_rect();
            ui.painter().hline(
                sep.x_range(),
                sep.max.y - 0.5,
                Stroke::new(1.0, theme::EDGE),
            );
            // ui.horizontal's child max_rect is truncated short of the
            // panel's true height (content then centers too high) — give
            // the row the panel's real rect explicitly.
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("titlebar_row")
                    .max_rect(ui.max_rect())
                    .layout(egui::Layout::left_to_right(Align::Center)),
                |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                // Tight wordmark: mark + "meta" + accent "edit", baseline-aligned.
                let (mrect, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                paint_mark(ui.painter(), mrect.center(), 7.5, 3.2, theme::BG_DEEP);
                ui.add_space(1.0);
                ui.label(
                    RichText::new("meta").size(14.0).color(theme::TEXT).strong(),
                );
                ui.label(
                    RichText::new("edit").size(14.0).color(theme::ACCENT).strong(),
                );
                // version capsule — hand-painted fixed rect; Frame::show
                // would stretch to the row's full height
                let ver = concat!("v", env!("CARGO_PKG_VERSION"));
                let font = egui::FontId::monospace(9.5);
                let g = ui
                    .painter()
                    .layout_no_wrap(ver.to_string(), font.clone(), theme::TEXT_DIM);
                let (cap, _) = ui.allocate_exact_size(
                    g.size() + egui::vec2(12.0, 5.0),
                    egui::Sense::hover(),
                );
                let p = ui.painter();
                p.rect_filled(cap, CornerRadius::same(7), theme::BG_PANEL);
                p.rect_stroke(
                    cap,
                    CornerRadius::same(7),
                    Stroke::new(1.0, theme::EDGE),
                    egui::StrokeKind::Inside,
                );
                p.galley(cap.center() - g.size() * 0.5, g, theme::TEXT_DIM);

                // centered mode switcher — the measured width is persisted so
                // the pill is exactly centered (one-frame convergence)
                let sw_id = egui::Id::new("nav_switch_w");
                let sw = ctx
                    .data_mut(|d| d.get_temp::<f32>(sw_id))
                    .unwrap_or(210.0);
                let pad = ui.max_rect().center().x - sw * 0.5 - ui.cursor().min.x;
                ui.add_space(pad.max(10.0));
                let nav = crate::widgets::nav_switch(ui, &mut app.mode);
                ctx.data_mut(|d| d.insert_temp(sw_id, nav.rect.width()));

                // right-aligned window controls
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if win_btn(ui, ic::X, true, "Close") {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    let max_icon = if maximized { ic::COPY } else { ic::SQUARE };
                    let max_tip = if maximized { "Restore" } else { "Maximize" };
                    if win_btn(ui, max_icon, false, max_tip) {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                    }
                    if win_btn(ui, ic::MINUS, false, "Minimize") {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                });
                },
            );
        });
}


/// One title-bar window button — custom hover (close turns danger-red).
pub(crate) fn win_btn(ui: &mut egui::Ui, icon: &str, danger: bool, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            if danger { theme::DANGER } else { theme::BG_HOVER },
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(12.0),
        if resp.hovered() && danger {
            Color32::WHITE
        } else {
            theme::TEXT_DIM
        },
    );
    resp.on_hover_text(tip).clicked()
}

/// Invisible resize strips around the window edges — borderless windows
/// need these since the OS no longer provides frame resizing. Pattern from
/// egui_desktop::render_resize_handles: an Area pinned at the edge with
/// `set_min_size` + `allocate_space`, then `ui.interact` on the allocated
/// (relative) rect — NOT `allocate_rect` with absolute coords, which the
/// Area's clipping rect can swallow.
pub(crate) fn resize_zones(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let s = ctx.content_rect();
    if s.width() < 100.0 || s.height() < 100.0 {
        return;
    }
    let t = 8.0; // edge thickness
    let c = t * 1.5; // corner size
    use ResizeDirection as D;
    let zones = [
        // (pos, size, cursor, direction)
        (s.min, vec2(s.width(), t), CursorIcon::ResizeVertical, D::North),
        (pos2(s.min.x, s.max.y - t), vec2(s.width(), t), CursorIcon::ResizeVertical, D::South),
        (s.min, vec2(t, s.height()), CursorIcon::ResizeHorizontal, D::West),
        (pos2(s.max.x - t, s.min.y), vec2(t, s.height()), CursorIcon::ResizeHorizontal, D::East),
        (s.min, vec2(c, c), CursorIcon::ResizeNwSe, D::NorthWest),
        (pos2(s.max.x - c, s.min.y), vec2(c, c), CursorIcon::ResizeNeSw, D::NorthEast),
        (pos2(s.min.x, s.max.y - c), vec2(c, c), CursorIcon::ResizeNeSw, D::SouthWest),
        (s.max - vec2(c, c), vec2(c, c), CursorIcon::ResizeNwSe, D::SouthEast),
    ];
    for (i, (pos, size, cursor, dir)) in zones.into_iter().enumerate() {
        // Default Order — above panels, below Foreground popups/menus.
        Area::new(egui::Id::new(("winresize", i)))
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let (_id, allocated) = ui.allocate_space(size);
                let resp =
                    ui.interact(allocated, egui::Id::new(("winresize_h", i)), Sense::click_and_drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(cursor);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                }
            });
    }
}

/// Ask DWM for rounded corners and a real drop shadow on our borderless
/// window — Windows 11 honors DWMWA_WINDOW_CORNER_PREFERENCE; extending
/// a 1px invisible frame margin brings the shadow back. No-op elsewhere.
#[cfg(windows)]
pub(crate) fn style_native_window(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND,
    };
    use windows_sys::Win32::UI::Controls::MARGINS;
    let Ok(handle) = frame.window_handle() else { return };
    let RawWindowHandle::Win32(w) = handle.as_raw() else { return };
    let hwnd = w.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let pref: i32 = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &pref as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

#[cfg(not(windows))]
pub(crate) fn style_native_window(_frame: &eframe::Frame) {}

/// Taskbar/window icon generated in code — dark rounded square holding the
/// same accent-diamond mark as the top bar. No asset files needed.
pub(crate) fn app_icon() -> Arc<egui::IconData> {
    const S: usize = 64;
    let c = S as f32 / 2.0;
    let mut rgba = vec![0u8; S * S * 4];
    let bg = theme::BG_PANEL.to_array();
    let acc = theme::ACCENT.to_array();
    let dark = theme::BG_DEEP.to_array();
    for y in 0..S {
        for x in 0..S {
            let (fx, fy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            // signed distance to a rounded box, half-extent 32, radius 14
            let (qx, qy) = (fx.abs() - 18.0, fy.abs() - 18.0);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 14.0;
            if d > 0.0 {
                continue; // transparent corner
            }
            let m = fx.abs() + fy.abs(); // manhattan distance → diamond
            let col = if m <= 9.0 {
                dark
            } else if m <= 22.0 {
                acc
            } else {
                bg
            };
            let i = (y * S + x) * 4;
            rgba[i..i + 4].copy_from_slice(&col);
        }
    }
    Arc::new(egui::IconData {
        rgba,
        width: S as u32,
        height: S as u32,
    })
}
