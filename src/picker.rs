//! Audio output picker: a small popup under the bar listing the active output devices.
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::audio::Device;
use crate::theme::Palette;

const TITLE: &str = "cowbar-output";
const WIDTH: f32 = 360.0;
const ROW: f32 = 28.0;

#[derive(Default)]
pub struct OutputPicker {
    pub open: bool,
    /// Right edge of the popup and its top, in physical screen pixels; it hangs left of the edge.
    right_px: i32,
    y_px: i32,
    devices: Vec<Device>,
    /// Filled by a worker thread: listing audio devices can block on a misbehaving driver, so the
    /// popup opens at once and the list appears when it arrives.
    pending: Option<Arc<Mutex<Option<Vec<Device>>>>>,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

impl OutputPicker {
    pub fn open_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        self.open = true;
        self.right_px = right_px;
        self.y_px = y_px;
        self.devices = Vec::new();
        let slot: Arc<Mutex<Option<Vec<Device>>>> = Arc::new(Mutex::new(None));
        self.pending = Some(slot.clone());
        std::thread::Builder::new()
            .name("cowbar-audio-list".into())
            .spawn(move || {
                let list = crate::audio::outputs();
                if let Ok(mut g) = slot.lock() {
                    *g = Some(list);
                }
            })
            .ok();
        self.mon = mon;
        self.seen_focus = false;
        self.serial += 1;
    }

    fn height(&self) -> f32 {
        self.devices.len().max(1) as f32 * ROW + 12.0
    }

    fn place(&self) {
        let x = self.right_px - (WIDTH * self.mon.scale).round() as i32;
        appbar::place_popup(TITLE, self.mon, x, self.y_px, WIDTH, self.height());
    }

    /// Returns the id of the device the user picked.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette) -> Option<String> {
        if !self.open {
            return None;
        }
        // Pick up the device list once the worker has it.
        if let Some(slot) = &self.pending {
            let got = slot.lock().ok().and_then(|mut g| g.take());
            if let Some(list) = got {
                self.devices = list;
                self.pending = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
            }
        }
        let (w, h) = (WIDTH, self.height());
        let s = self.mon.scale;
        let x_px = self.right_px - (w * s).round() as i32;
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([w, h]);
        let id = ViewportId::from_hash_of(("cowbar-output", self.serial));

        self.place();
        let mut close = false;
        let mut chosen: Option<String> = None;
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

            if self.devices.is_empty() {
                ui.painter().text(
                    rect.left_top() + egui::vec2(16.0, 6.0 + ROW / 2.0),
                    Align2::LEFT_CENTER,
                    if self.pending.is_some() {
                        "loading audio devices..."
                    } else {
                        "no active output devices"
                    },
                    FontId::monospace(13.0),
                    pal.subtext,
                );
            }
            for (n, d) in self.devices.iter().enumerate() {
                let rc = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 6.0, rect.top() + 6.0 + n as f32 * ROW),
                    egui::vec2(w - 12.0, ROW),
                );
                let resp = ui.interact(rc, ui.scope_id().with(n), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rc, 3.0, pal.surface0);
                }
                let (mark, col) = if d.default {
                    ("● ", pal.accent)
                } else {
                    ("  ", pal.text)
                };
                ui.painter().text(
                    rc.left_center() + egui::vec2(10.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!("{mark}{}", shorten(&d.name, 40)),
                    FontId::monospace(13.0),
                    col,
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&d.name)
                    .clicked()
                {
                    chosen = Some(d.id.clone());
                }
            }
        });
        self.place();
        if chosen.is_some() || close {
            self.open = false;
        }
        chosen
    }
}
