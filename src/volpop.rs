//! Volume popup: a slider for the default output, a mute button, a mixer row for every app that is
//! playing sound (its own slider and mute), and a way into the output list.
use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::appvol::{self, AppLevel};
use crate::theme::Palette;

const TITLE: &str = "cowbar-volume";
const WIDTH: f32 = 320.0;
/// The main volume: header and slider.
const MASTER_H: f32 = 62.0;
/// "apps" label above the mixer rows.
const APPS_HEAD_H: f32 = 22.0;
const ROW_H: f32 = 30.0;
/// "choose audio output" at the bottom.
const OUTPUTS_H: f32 = 34.0;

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
    /// The app slider being dragged, and its value.
    app_drag: Option<(String, f32)>,
    height: f32,
}

fn height_for(apps: usize) -> f32 {
    let mixer = if apps == 0 { 0.0 } else { APPS_HEAD_H + apps as f32 * ROW_H };
    MASTER_H + mixer + OUTPUTS_H
}

/// A slider track: drag or click sets it (0..=100).
fn slider(
    ui: &mut egui::Ui,
    id: egui::Id,
    track: egui::Rect,
    value: f32,
    fill: egui::Color32,
    pal: &Palette,
    knob: f32,
) -> (Option<f32>, egui::Response) {
    let hit = track.expand2(egui::vec2(8.0, 9.0));
    let r = ui.interact(hit, id, Sense::click_and_drag());
    let mut out = None;
    if (r.dragged() || r.clicked() || r.drag_started())
        && let Some(p) = r.interact_pointer_pos()
    {
        let v = ((p.x - track.left()) / track.width() * 100.0).round().clamp(0.0, 100.0);
        if (v - value).abs() >= 1.0 {
            out = Some(v);
        }
    }
    let shown = out.unwrap_or(value);
    ui.painter().rect_filled(track, track.height() / 2.0, pal.surface1);
    let w = track.width() * (shown / 100.0).clamp(0.0, 1.0);
    ui.painter().rect_filled(
        egui::Rect::from_min_size(track.min, egui::vec2(w, track.height())),
        track.height() / 2.0,
        fill,
    );
    let grow = if r.hovered() || r.dragged() { 1.5 } else { 0.0 };
    ui.painter()
        .circle_filled(egui::pos2(track.left() + w, track.center().y), knob + grow, pal.text);
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (out, r)
}

/// Mouse wheel: 2 points a notch.
fn wheel_step(dy: f32) -> f32 {
    let step = (dy / 50.0 * 2.0).round().clamp(-10.0, 10.0);
    if step == 0.0 { dy.signum() } else { step }
}

impl VolumePopup {
    pub fn open_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        self.open = true;
        self.right_px = right_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.dragging = false;
        self.app_drag = None;
        self.serial += 1;
    }

    fn place(&self) {
        let x = self.right_px - (WIDTH * self.mon.scale).round() as i32;
        appbar::place_popup(TITLE, self.mon, x, self.y_px, WIDTH, self.height);
    }

    /// `cur` is the latest (percent, muted) read from the system.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        pal: &Palette,
        cur: Option<(u32, bool)>,
    ) -> Option<Action> {
        appvol::set_mixer_open(self.open, ctx);
        if !self.open {
            return None;
        }
        let apps: Vec<AppLevel> = appvol::levels();
        self.height = height_for(apps.len());
        let s = self.mon.scale;
        let x_px = self.right_px - (WIDTH * s).round() as i32;
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([WIDTH, self.height]);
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
            let hover = ui.input(|i| i.pointer.hover_pos());
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            let mut wheel_used = false;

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
            ui.painter().text(head.left_center(), Align2::LEFT_CENTER, txt, FontId::monospace(13.0), col);
            let mute = egui::Rect::from_min_size(
                egui::pos2(head.right() - 64.0, head.top()),
                egui::vec2(64.0, 24.0),
            );
            let mr = ui.interact(mute, ui.scope_id().with("mute"), Sense::click());
            ui.painter()
                .rect_filled(mute, 3.0, if mr.hovered() { pal.surface1 } else { pal.surface0 });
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

            // Main volume slider.
            let track = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(18.0, 44.0),
                egui::vec2(WIDTH - 36.0, 8.0),
            );
            let fill = if muted { pal.red } else { pal.accent };
            let (v, sr) = slider(ui, ui.scope_id().with("slider"), track, self.pct, fill, pal, 7.5);
            if let Some(v) = v {
                self.pct = v;
                crate::volume::set(v as u32);
            }
            if sr.dragged() || sr.is_pointer_button_down_on() {
                self.dragging = true;
            } else if self.dragging {
                self.dragging = false;
            }

            // Mixer: one row per app playing sound.
            let mut y = MASTER_H;
            if !apps.is_empty() {
                ui.painter().line_segment(
                    [rect.left_top() + egui::vec2(10.0, y), rect.right_top() + egui::vec2(-10.0, y)],
                    egui::Stroke::new(1.0, pal.surface1),
                );
                ui.painter().text(
                    rect.left_top() + egui::vec2(12.0, y + APPS_HEAD_H / 2.0 + 1.0),
                    Align2::LEFT_CENTER,
                    "apps",
                    FontId::monospace(11.0),
                    pal.subtext,
                );
                y += APPS_HEAD_H;
            }
            let mut still_dragging = false;
            for app in &apps {
                let row = egui::Rect::from_min_size(
                    rect.left_top() + egui::vec2(0.0, y),
                    egui::vec2(WIDTH, ROW_H),
                );
                let name: String = app.name.chars().take(13).collect();
                ui.painter().text(
                    egui::pos2(row.left() + 12.0, row.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::monospace(12.0),
                    if app.muted { pal.subtext } else { pal.text },
                );
                let track = egui::Rect::from_min_max(
                    egui::pos2(row.left() + 120.0, row.center().y - 3.0),
                    egui::pos2(row.right() - 66.0, row.center().y + 3.0),
                );
                let value = match &self.app_drag {
                    Some((k, v)) if *k == app.key => *v,
                    _ => app.pct as f32,
                };
                let fill = if app.muted { pal.subtext } else { pal.accent };
                let (nv, r) =
                    slider(ui, ui.scope_id().with(("app", &app.key)), track, value, fill, pal, 6.0);
                if let Some(nv) = nv {
                    self.app_drag = Some((app.key.clone(), nv));
                    appvol::set_app(&app.key, nv as u32);
                }
                if r.dragged() || r.is_pointer_button_down_on() {
                    still_dragging = true;
                }
                // Percent; click it to mute the app.
                let btn = egui::Rect::from_min_size(
                    egui::pos2(row.right() - 58.0, row.center().y - 11.0),
                    egui::vec2(48.0, 22.0),
                );
                let br = ui.interact(btn, ui.scope_id().with(("mute", &app.key)), Sense::click());
                if br.hovered() {
                    ui.painter().rect_filled(btn, 3.0, pal.surface0);
                }
                ui.painter().text(
                    btn.center(),
                    Align2::CENTER_CENTER,
                    if app.muted { "muted".to_string() } else { format!("{}%", value.round() as u32) },
                    FontId::monospace(12.0),
                    if app.muted { pal.red } else { pal.subtext },
                );
                if br.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("mute / unmute").clicked() {
                    appvol::toggle_app_mute(&app.key);
                }
                // Mouse wheel over a row changes that app.
                if dy.abs() > 0.5 && hover.is_some_and(|p| row.contains(p)) {
                    wheel_used = true;
                    let nv = (value + wheel_step(dy)).clamp(0.0, 100.0);
                    if nv != value {
                        self.app_drag = Some((app.key.clone(), nv));
                        appvol::set_app(&app.key, nv as u32);
                    }
                }
                y += ROW_H;
            }
            // Let the app's own level take over again once the value has been applied.
            if !still_dragging && !wheel_used
                && let Some((k, v)) = &self.app_drag
                && apps.iter().any(|a| a.key == *k && (a.pct as f32 - v).abs() < 1.0)
            {
                self.app_drag = None;
            }

            // Mouse wheel anywhere else: the main volume.
            if dy.abs() > 0.5 && !wheel_used {
                let v = (self.pct + wheel_step(dy)).round().clamp(0.0, 100.0);
                if v != self.pct {
                    self.pct = v;
                    crate::volume::set(v as u32);
                }
            }

            // Link to the output device list.
            let row = egui::Rect::from_min_size(
                rect.left_top() + egui::vec2(6.0, y + 4.0),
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
            appvol::set_mixer_open(false, ctx);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popup_grows_with_the_apps() {
        assert_eq!(height_for(0), MASTER_H + OUTPUTS_H);
        assert_eq!(height_for(3), MASTER_H + APPS_HEAD_H + 3.0 * ROW_H + OUTPUTS_H);
    }
}
