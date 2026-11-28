//! Right-click context menus and hover previews. Both are small popup windows under the bar,
//! because egui can't draw outside the bar's own 36px window.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId,
};

use crate::appbar::{self, Mon};
use crate::tasks::{self, IconImg, Task};
use crate::theme::Palette;

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Focus(isize),
    EndProcess(isize),
    CloseWindow(isize),
    /// Pin the program behind this window to the bar.
    Pin(isize),
    /// Unpin the n-th pinned app.
    Unpin(usize),
    TaskManager,
    CloseDesktop,
    EditConfig,
    /// Open the themes panel (stock themes, your own, make / import / share).
    Themes,
    /// Trial / license key window.
    License,
    Quit,
}

impl Action {
    fn destructive(self) -> bool {
        matches!(
            self,
            Action::CloseWindow(_) | Action::EndProcess(_) | Action::CloseDesktop | Action::Quit
        )
    }
}

#[derive(Default)]
pub struct ContextMenu {
    pub open: bool,
    /// Top-left of the menu in physical screen pixels, and the monitor it belongs to.
    x: i32,
    y: i32,
    mon: Mon,
    items: Vec<(&'static str, Action)>,
    /// The license line at the bottom of every menu ("trial: 12 days left"); opens the License
    /// window. Set by the bar each frame.
    pub license_line: Option<(String, Color32)>,
    seen_focus: bool,
    serial: u64,
}

impl ContextMenu {
    /// Where the menu was opened (physical pixels) and on which monitor, so a panel picked from it
    /// can open in the same spot.
    pub fn anchor(&self) -> (i32, i32, Mon) {
        (self.x, self.y, self.mon)
    }

    /// Every right-click menu on the bar offers Themes, so it is reachable from anywhere on it.
    pub fn open_at(&mut self, x: i32, y: i32, mon: Mon, mut items: Vec<(&'static str, Action)>) {
        if !items.iter().any(|(_, a)| *a == Action::Themes) {
            let at = items
                .iter()
                .position(|(_, a)| *a == Action::Quit)
                .unwrap_or(items.len());
            items.insert(at, ("Themes...", Action::Themes));
        }
        if std::env::var_os("COWBAR_DEBUG").is_some() {
            eprintln!(
                "cowbar: context menu opened at x={x} y={y} items={}",
                items.len()
            );
        }
        self.open = true;
        self.x = x;
        self.y = y;
        self.mon = mon;
        self.items = items;
        self.seen_focus = false;
        self.serial += 1; // fresh window id, so it appears at the new spot
    }

    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette) -> Option<Action> {
        if !self.open {
            return None;
        }
        let (w, row) = (210.0_f32, 28.0_f32);
        let lines = self.items.len() + usize::from(self.license_line.is_some());
        let h = lines as f32 * row + 12.0;
        let s = self.mon.scale;
        let builder = ViewportBuilder::default()
            .with_title("cowbar-context")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(self.x as f32 / s, self.y as f32 / s))
            .with_inner_size([w, h]);
        let id = ViewportId::from_hash_of(("cowbar-ctx", self.serial));

        appbar::place_popup("cowbar-context", self.mon, self.x, self.y, w, h);
        let mut close = false;
        let mut chosen: Option<Action> = None;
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
            if ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                close = true;
            }

            for (n, (label, action)) in self.items.iter().enumerate() {
                let rc = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 6.0, rect.top() + 6.0 + n as f32 * row),
                    egui::vec2(w - 12.0, row),
                );
                let resp = ui.interact(rc, ui.scope_id().with(n), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rc, 3.0, pal.surface0);
                }
                let col: Color32 = if action.destructive() {
                    pal.red
                } else {
                    pal.text
                };
                ui.painter().text(
                    rc.left_center() + egui::vec2(10.0, 0.0),
                    Align2::LEFT_CENTER,
                    *label,
                    FontId::monospace(13.0),
                    col,
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    chosen = Some(*action);
                }
            }

            // The license line, last, under a thin rule.
            if let Some((text, col)) = &self.license_line {
                let n = self.items.len();
                let rc = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 6.0, rect.top() + 6.0 + n as f32 * row),
                    egui::vec2(w - 12.0, row),
                );
                ui.painter().hline(
                    rc.x_range(),
                    rc.top(),
                    egui::Stroke::new(1.0, pal.surface1),
                );
                let resp = ui.interact(rc, ui.scope_id().with("license"), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rc, 3.0, pal.surface0);
                }
                ui.painter().text(
                    rc.left_center() + egui::vec2(10.0, 0.0),
                    Align2::LEFT_CENTER,
                    text,
                    FontId::monospace(12.0),
                    *col,
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(Action::License);
                }
            }
        });
        appbar::place_popup("cowbar-context", self.mon, self.x, self.y, w, h);
        if chosen.is_some() || close {
            self.open = false;
        }
        chosen
    }
}

const SHOW_DELAY: Duration = Duration::from_millis(350);
const REFRESH: Duration = Duration::from_millis(1000);
const THUMB_W: usize = 480;

/// Window preview that exists only while the mouse is over a task icon.
pub struct Preview {
    hwnd: isize,
    since: Instant,
    last: Option<Instant>,
    tex: Option<egui::TextureHandle>,
    img: [usize; 2],
    pending: Arc<Mutex<Option<(isize, IconImg)>>>,
    inflight: Arc<AtomicBool>,
}

impl Preview {
    pub fn new() -> Self {
        Self {
            hwnd: 0,
            since: Instant::now(),
            last: None,
            tex: None,
            img: [0, 0],
            pending: Arc::new(Mutex::new(None)),
            inflight: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Call every frame. `hovered` is (task, x of its icon in physical pixels, its monitor, y of
    /// the popup's top in physical pixels). Passing None (or simply not hovering) makes the
    /// popup disappear.
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        hovered: Option<(&Task, i32, Mon, i32)>,
        pal: &Palette,
    ) {
        let Some((t, ax, mon, y_px)) = hovered else {
            self.hwnd = 0;
            self.tex = None;
            return;
        };
        if self.hwnd != t.hwnd {
            self.hwnd = t.hwnd;
            self.since = Instant::now();
            self.last = None;
            self.tex = None;
            self.img = [0, 0];
        }
        if self.since.elapsed() < SHOW_DELAY {
            ctx.request_repaint_after(Duration::from_millis(80));
            return;
        }
        if std::env::var_os("COWBAR_DEBUG").is_some() && self.last.is_none() {
            eprintln!(
                "cowbar: preview showing for hwnd {} '{}' at x={ax}",
                t.hwnd, t.title
            );
        }

        // Pick up a finished capture (only if it is still for the hovered window).
        let done = self.pending.lock().ok().and_then(|mut g| g.take());
        if let Some((h, img)) = done
            && h == self.hwnd {
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.rgba);
                self.tex =
                    Some(ctx.load_texture("cowbar-preview", ci, egui::TextureOptions::LINEAR));
                self.img = [img.w, img.h];
            }
        // Start a new capture on a worker thread: a hung window must never freeze the bar.
        let minimized = tasks::is_minimized(t.hwnd);
        let due = self.last.is_none_or(|l| l.elapsed() > REFRESH);
        if !minimized && due && !self.inflight.swap(true, Ordering::SeqCst) {
            self.last = Some(Instant::now());
            let (hwnd, pending, flag, c) = (
                t.hwnd,
                self.pending.clone(),
                self.inflight.clone(),
                ctx.clone(),
            );
            std::thread::spawn(move || {
                if let Some(img) = tasks::capture(hwnd, THUMB_W)
                    && let Ok(mut g) = pending.lock() {
                        *g = Some((hwnd, img));
                    }
                flag.store(false, Ordering::SeqCst);
                c.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        let s = mon.scale;
        let w = 300.0_f32;
        let inner_w = w - 16.0;
        let aspect = if self.img[1] > 0 {
            self.img[0] as f32 / self.img[1] as f32
        } else {
            1.0
        };
        let has_img = self.tex.is_some() && self.img[0] > 0;
        let img_h = if has_img {
            (inner_w / aspect).min(190.0)
        } else {
            0.0
        };
        let h = 8.0 + 20.0 + if has_img { 6.0 + img_h } else { 0.0 } + 8.0;
        let x_px = ax - (w * s / 2.0) as i32;

        let builder = ViewportBuilder::default()
            .with_title("cowbar-preview")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_mouse_passthrough(true)
            .with_position(egui::pos2(x_px as f32 / s, y_px as f32 / s))
            .with_inner_size([w, h]);
        appbar::place_popup("cowbar-preview", mon, x_px, y_px, w, h);

        let title = if t.title.chars().count() > 38 {
            let head: String = t.title.chars().take(37).collect();
            format!("{head}…")
        } else {
            t.title.clone()
        };
        let tex = self.tex.clone();
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("cowbar-preview"),
            builder,
            |ui, _| {
                let rect = ui.max_rect();
                ui.painter().rect_filled(rect, 0.0, pal.base);
                ui.painter().rect_stroke(
                    rect,
                    0.0,
                    egui::Stroke::new(1.0, pal.surface1),
                    egui::StrokeKind::Inside,
                );
                let label = if minimized {
                    format!("{title}  (minimized)")
                } else {
                    title.clone()
                };
                ui.painter().text(
                    egui::pos2(rect.left() + 8.0, rect.top() + 18.0),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::monospace(12.0),
                    pal.text,
                );
                if let Some(tex) = &tex
                    && has_img {
                        let dw = (img_h * aspect).min(inner_w);
                        let r = egui::Rect::from_min_size(
                            egui::pos2(rect.center().x - dw / 2.0, rect.top() + 34.0),
                            egui::vec2(dw, img_h),
                        );
                        ui.painter().image(
                            tex.id(),
                            r,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        ui.painter().rect_stroke(
                            r,
                            0.0,
                            egui::Stroke::new(1.0, pal.surface0),
                            egui::StrokeKind::Outside,
                        );
                    }
            },
        );
        appbar::place_popup("cowbar-preview", mon, x_px, y_px, w, h);
    }
}
