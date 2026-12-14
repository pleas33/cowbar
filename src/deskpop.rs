//! The desktops pop-up (the "+" next to the desktop numbers): every virtual desktop by name, the
//! one in view marked, click to go there, x to close one, and a button for a new desktop. Like
//! Windows' own desktop flyout, in the cowbar theme.
use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

const TITLE: &str = "cowbar-desktops";
const WIDTH: f32 = 240.0;
const HEAD_H: f32 = 30.0;
const ROW_H: f32 = 30.0;
const ADD_H: f32 = 38.0;

pub enum Action {
    Switch(usize),
    Close(usize),
    Add,
}

#[derive(Default)]
pub struct DesktopPopup {
    pub open: bool,
    x_px: i32,
    y_px: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
    names: Vec<String>,
}

fn height_for(n: usize) -> f32 {
    HEAD_H + n as f32 * ROW_H + ADD_H
}

impl DesktopPopup {
    pub fn toggle_at(&mut self, x_px: i32, y_px: i32, mon: Mon, count: usize) {
        if self.open {
            self.open = false;
            return;
        }
        self.open = true;
        self.x_px = x_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.serial += 1;
        self.names = crate::workspaces::names(count);
    }

    /// `count` and `current`: the desktops right now.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, count: usize, current: usize) -> Option<Action> {
        if !self.open {
            return None;
        }
        // Desktops added or closed while open (names re-read only then).
        if self.names.len() != count {
            self.names = crate::workspaces::names(count);
        }
        let h = height_for(count);
        let s = self.mon.scale;
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(self.x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([WIDTH, h]);
        appbar::place_popup(TITLE, self.mon, self.x_px, self.y_px, WIDTH, h);
        let mut close = false;
        let mut action = None;
        ctx.show_viewport_immediate(ViewportId::from_hash_of((TITLE, self.serial)), builder, |ui, _| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, pal.base);
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
            match ui.input(|i| i.viewport().focused) {
                Some(true) => self.seen_focus = true,
                Some(false) if self.seen_focus => close = true,
                _ => {}
            }
            if ui.input(|i| i.viewport().close_requested()) || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                close = true;
            }
            ui.painter().text(
                rect.left_top() + egui::vec2(12.0, HEAD_H / 2.0),
                Align2::LEFT_CENTER,
                "desktops",
                FontId::monospace(11.0),
                pal.subtext,
            );
            for (i, name) in self.names.iter().enumerate() {
                let row = egui::Rect::from_min_size(
                    rect.left_top() + egui::vec2(6.0, HEAD_H + i as f32 * ROW_H),
                    egui::vec2(WIDTH - 12.0, ROW_H - 4.0),
                );
                let here = i == current;
                let r = ui.interact(row, ui.scope_id().with(("desk", i)), Sense::click());
                let x_btn = egui::Rect::from_min_size(egui::pos2(row.right() - 26.0, row.top() + 3.0), egui::vec2(22.0, row.height() - 6.0));
                let xr = (count > 1).then(|| ui.interact(x_btn, ui.scope_id().with(("close", i)), Sense::click()));
                let over_x = xr.as_ref().is_some_and(|x| x.hovered());
                let fill = if here { pal.surface0 } else if r.hovered() && !over_x { pal.surface0.gamma_multiply(0.7) } else { pal.base };
                ui.painter().rect_filled(row, 3.0, fill);
                if here {
                    // The desktop in view: an accent stripe.
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(row.left_top() + egui::vec2(0.0, 5.0), egui::vec2(3.0, row.height() - 10.0)),
                        1.5,
                        pal.accent,
                    );
                }
                let label: String = name.chars().take(22).collect();
                ui.painter().text(
                    row.left_center() + egui::vec2(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!("{}  {label}", i + 1),
                    FontId::monospace(12.0),
                    if here { pal.accent } else { pal.text },
                );
                if let Some(xr) = xr {
                    if xr.hovered() {
                        ui.painter().rect_filled(x_btn, 3.0, pal.surface1);
                    }
                    if r.hovered() || xr.hovered() {
                        ui.painter().text(x_btn.center(), Align2::CENTER_CENTER, "x", FontId::monospace(12.0), pal.red);
                    }
                    if xr.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("close this desktop (its windows move over)").clicked() {
                        action = Some(Action::Close(i));
                    }
                }
                if action.is_none() && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !here {
                    action = Some(Action::Switch(i));
                }
            }
            // New desktop.
            let add = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(6.0, HEAD_H + count as f32 * ROW_H + 4.0),
                egui::vec2(WIDTH - 12.0, ADD_H - 10.0),
            );
            ui.painter().line_segment(
                [add.left_top() - egui::vec2(0.0, 3.0), add.right_top() - egui::vec2(0.0, 3.0)],
                egui::Stroke::new(1.0, pal.surface1),
            );
            let ar = ui.interact(add, ui.scope_id().with("add"), Sense::click());
            ui.painter().rect_filled(add, 3.0, if ar.hovered() { pal.surface1 } else { pal.surface0 });
            ui.painter().text(add.center(), Align2::CENTER_CENTER, "+  new desktop", FontId::monospace(12.0), pal.green);
            if ar.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                action = Some(Action::Add);
            }
        });
        if close || matches!(action, Some(Action::Switch(_)) | Some(Action::Add)) {
            self.open = false;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_popup_grows_with_the_desktops() {
        assert!(super::height_for(3) > super::height_for(1));
    }
}
