//! Volume popup: a slider for the default output, a mute button, and a way into the output list.
use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

const TITLE: &str = "cowbar-volume";
const WIDTH: f32 = 280.0;
const HEIGHT: f32 = 98.0;

pub enum Action {
    /// Open the output device list in the same spot.
    Outputs(i32, i32, Mon),
}

#[derive(Default)]
pub struct VolumePopup {
    pub open: bool,
    right_px: i32,
    y_px: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
    /// What the slider shows; follows the system while not dragging.
    pct: f32,
    dragging: bool,
}

impl VolumePopup {
    pub fn open_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        self.open = true;
        self.right_px = right_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.dragging = false;
        self.serial += 1;
    }

    fn place(&self) {
        let x = self.right_px - (WIDTH * self.mon.scale).round() as i32;
        appbar::place_popup(TITLE, self.mon, x, self.y_px, WIDTH, HEIGHT);
    }

    /// `cur` is the latest (percent, muted) read from the system.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        pal: &Palette,
        cur: Option<(u32, bool)>,
    ) -> Option<Action> {
        if !self.open {
            return None;
        }
        let s = self.mon.scale;
        let x_px = self.right_px - (WIDTH * s).round() as i32;
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([WIDTH, HEIGHT]);
        let id = ViewportId::from_hash_of(("cowbar-volume", self.serial));
        let (sys_pct, muted) = cur.map(|(p, m)| (p as f32, m)).unwrap_or((self.pct, false));
        if !self.dragging {
            self.pct = sys_pct;
        }

        self.place();
        let mut close = false;
        let mut action = None;
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, pal.base);
            ui.painter().rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0, pal.surface1),
                egui::StrokeKind::Inside,
            );
            match ui.input(|i| i.viewport().focused) {
                Some(true) => self.seen_focus = true,
                Some(false) if self.seen_focus => close = true,
                _ => {}
            }
            if ui.input(|i| i.viewport().close_requested())
                || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                close = true;
            }

            // Header: "VOL 45%" and a mute button.
            let head = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(12.0, 8.0),
                egui::vec2(WIDTH - 24.0, 24.0),
            );
            let (txt, col) = if muted {
                ("VOL muted".to_string(), pal.red)
            } else {
                (format!("VOL {}%", self.pct.round() as u32), pal.teal)
            };
            ui.painter().text(
                head.left_center(),
                Align2::LEFT_CENTER,
                txt,
                FontId::monospace(13.0),
                col,
            );
            let mute = egui::Rect::from_min_size(
                egui::pos2(head.right() - 64.0, head.top()),
                egui::vec2(64.0, 24.0),
            );
            let mr = ui.interact(mute, ui.scope_id().with("mute"), Sense::click());
            ui.painter().rect_filled(
                mute,
                3.0,
                if mr.hovered() { pal.surface1 } else { pal.surface0 },
            );
            ui.painter().text(
                mute.center(),
                Align2::CENTER_CENTER,
                if muted { "unmute" } else { "mute" },
                FontId::monospace(12.0),
                pal.text,
            );
            if mr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                crate::volume::toggle_mute();
            }

            // Slider.
            let track = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(18.0, 46.0),
                egui::vec2(WIDTH - 36.0, 8.0),
            );
            let hit = track.expand2(egui::vec2(10.0, 9.0));
            let sr = ui.interact(hit, ui.scope_id().with("slider"), Sense::click_and_drag());
            if (sr.dragged() || sr.clicked() || sr.drag_started())
                && let Some(p) = sr.interact_pointer_pos()
            {
                let v = ((p.x - track.left()) / track.width() * 100.0)
                    .round()
                    .clamp(0.0, 100.0);
                if (v - self.pct).abs() >= 1.0 {
                    self.pct = v;
                    crate::volume::set(v as u32);
                }
                self.dragging = true;
            }
            if sr.drag_stopped() || (!sr.dragged() && !sr.is_pointer_button_down_on()) {
                self.dragging = false;
            }
            // Mouse wheel anywhere on the popup nudges by 2% a notch.
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.5 {
                let step = (dy / 50.0 * 2.0).round().clamp(-10.0, 10.0);
                let step = if step == 0.0 { dy.signum() } else { step };
                let v = (self.pct + step).round().clamp(0.0, 100.0);
                if v != self.pct {
                    self.pct = v;
                    crate::volume::set(v as u32);
                }
            }
            let fill = if muted { pal.red } else { pal.accent };
            ui.painter().rect_filled(track, 4.0, pal.surface1);
            let w = track.width() * (self.pct / 100.0).clamp(0.0, 1.0);
            ui.painter().rect_filled(
                egui::Rect::from_min_size(track.min, egui::vec2(w, track.height())),
                4.0,
                fill,
            );
            ui.painter().circle_filled(
                egui::pos2(track.left() + w, track.center().y),
                if sr.hovered() || self.dragging { 9.0 } else { 7.5 },
                pal.text,
            );
            if sr.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }

            // Link to the output device list.
            let row = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(6.0, 66.0),
                egui::vec2(WIDTH - 12.0, 26.0),
            );
            let rr = ui.interact(row, ui.scope_id().with("outputs"), Sense::click());
            if rr.hovered() {
                ui.painter().rect_filled(row, 3.0, pal.surface0);
            }
            ui.painter().text(
                row.left_center() + egui::vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                "choose audio output  >",
                FontId::monospace(12.0),
                pal.subtext,
            );
            if rr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                action = Some(Action::Outputs(self.right_px, self.y_px, self.mon));
            }
        });
        self.place();
        if action.is_some() || close {
            self.open = false;
        }
        action
    }
}
