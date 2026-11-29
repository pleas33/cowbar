//! On-screen display for the volume and media keys, replacing Windows' own pop-up. It drops in
//! under the bar, centered on the monitor the mouse is on, then fades out. Shape and motion come
//! from the theme's [style].

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, FontId, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

const TITLE: &str = "cowbar-osd";
const WIDTH: f32 = 300.0;
const HEIGHT: f32 = 52.0;
/// How long it stays after the last key.
const HOLD: Duration = Duration::from_millis(1400);

#[derive(Clone)]
pub enum Show {
    /// `app`: the app whose own volume changed ("Spotify"), None for the main Windows volume.
    Volume { pct: u32, muted: bool, app: Option<String> },
    Media { icon: MediaIcon, text: String },
}

#[derive(Clone, Copy)]
pub enum MediaIcon {
    Play,
    Pause,
    Next,
    Prev,
}

pub struct Osd {
    what: Option<Show>,
    mon: Mon,
    y_px: i32,
    /// When it last appeared from hidden, and when the last key came.
    since: Instant,
    last: Instant,
    /// Volume bar position, animated toward the real value.
    shown_pct: f32,
    serial: u64,
}

impl Default for Osd {
    fn default() -> Self {
        let long_ago = Instant::now() - Duration::from_secs(60);
        Self {
            what: None,
            mon: Mon::default(),
            y_px: 0,
            since: long_ago,
            last: long_ago,
            shown_pct: 0.0,
            serial: 0,
        }
    }
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

impl Osd {
    /// Show (or update) the pop-up. `y_px` is just under the bar on `mon`.
    pub fn show_now(&mut self, what: Show, mon: Mon, y_px: i32) {
        let now = Instant::now();
        if self.what.is_none() {
            self.since = now;
            self.serial += 1;
            if let Show::Volume { pct, .. } = &what {
                self.shown_pct = *pct as f32;
            }
        }
        self.what = Some(what);
        self.mon = mon;
        self.y_px = y_px;
        self.last = now;
    }

    pub fn draw(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(what) = self.what.clone() else { return };
        let st = pal.style;
        let anim = st.anim().max(0.001);
        let now = Instant::now();
        let idle = now.duration_since(self.last);
        let gone_after = HOLD + Duration::from_secs_f32(anim);
        if idle >= gone_after {
            self.what = None;
            return;
        }
        // 0..1 in, then 1..0 out after HOLD.
        let enter = ease_out(now.duration_since(self.since).as_secs_f32() / anim);
        let leave = if idle > HOLD {
            ease_out((idle - HOLD).as_secs_f32() / anim)
        } else {
            0.0
        };
        let t = (enter * (1.0 - leave)).clamp(0.0, 1.0);

        let s = self.mon.scale;
        let x_px = self.mon.left
            + (((self.mon.right - self.mon.left) as f32 - WIDTH * s) / 2.0).round() as i32;
        // Drops down from behind the bar.
        let y_px = self.y_px - ((1.0 - t) * (HEIGHT + 8.0) * s).round() as i32;
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_position(egui::pos2(x_px as f32 / s, y_px as f32 / s))
            .with_inner_size([WIDTH, HEIGHT]);
        appbar::place_popup(TITLE, self.mon, x_px, y_px, WIDTH, HEIGHT);
        appbar::style_overlay(TITLE, st.radius, pal.surface1, st.border > 0.0);

        if let Show::Volume { pct, .. } = &what {
            let k = if st.anim_ms <= 0.0 {
                1.0
            } else {
                (ctx.input(|i| i.stable_dt) / (anim / 3.0)).clamp(0.0, 1.0)
            };
            self.shown_pct += (*pct as f32 - self.shown_pct) * k;
            if (*pct as f32 - self.shown_pct).abs() < 0.2 {
                self.shown_pct = *pct as f32;
            }
        }
        let shown_pct = self.shown_pct;

        ctx.show_viewport_immediate(
            ViewportId::from_hash_of(("cowbar-osd", self.serial)),
            builder,
            |ui, _| {
                let rect = ui.max_rect();
                let p = ui.painter().clone();
                p.rect_filled(rect, 0.0, pal.base);
                let alpha = t;
                let icon_c = egui::pos2(rect.left() + 28.0, rect.center().y);
                match &what {
                    Show::Volume { pct, muted, app } => {
                        let col = if *muted { pal.red } else { pal.teal };
                        speaker(&p, icon_c, col.gamma_multiply(alpha), *muted, *pct);
                        if let Some(app) = app {
                            p.text(
                                egui::pos2(rect.left() + 54.0, rect.center().y - 7.0),
                                Align2::LEFT_BOTTOM,
                                app,
                                FontId::proportional(11.0),
                                pal.subtext.gamma_multiply(alpha),
                            );
                        }
                        let track = egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 54.0, rect.center().y - 3.0),
                            egui::pos2(rect.right() - 58.0, rect.center().y + 3.0),
                        );
                        p.rect_filled(track, 3.0, pal.surface1.gamma_multiply(alpha));
                        let w = track.width() * (shown_pct / 100.0).clamp(0.0, 1.0);
                        let fill = if *muted { pal.subtext } else { pal.accent };
                        p.rect_filled(
                            egui::Rect::from_min_size(track.min, egui::vec2(w, track.height())),
                            3.0,
                            fill.gamma_multiply(alpha),
                        );
                        p.text(
                            egui::pos2(rect.right() - 16.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            if *muted {
                                "mute".to_string()
                            } else {
                                format!("{}", shown_pct.round() as u32)
                            },
                            FontId::monospace(14.0),
                            pal.text.gamma_multiply(alpha),
                        );
                    }
                    Show::Media { icon, text } => {
                        media_icon(&p, icon_c, pal.accent.gamma_multiply(alpha), *icon);
                        let r = egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 54.0, rect.top()),
                            egui::pos2(rect.right() - 14.0, rect.bottom()),
                        );
                        let g = ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                text.clone(),
                                FontId::proportional(14.0),
                                pal.text.gamma_multiply(alpha),
                            )
                        });
                        let y = r.center().y - g.size().y / 2.0;
                        p.with_clip_rect(r).galley(egui::pos2(r.left(), y), g, pal.text);
                    }
                }
            },
        );
        if t < 1.0 || self.shown_pct.round() as i64 != pct_of(&what) {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(HOLD.saturating_sub(idle));
        }
    }
}

fn pct_of(w: &Show) -> i64 {
    match w {
        Show::Volume { pct, .. } => *pct as i64,
        Show::Media { .. } => 0,
    }
}

/// A small speaker with 0-3 sound waves for the level, or a cross when muted.
fn speaker(p: &egui::Painter, c: egui::Pos2, col: egui::Color32, muted: bool, pct: u32) {
    let body = [
        egui::pos2(c.x - 9.0, c.y - 3.5),
        egui::pos2(c.x - 5.0, c.y - 3.5),
        egui::pos2(c.x + 1.0, c.y - 8.0),
        egui::pos2(c.x + 1.0, c.y + 8.0),
        egui::pos2(c.x - 5.0, c.y + 3.5),
        egui::pos2(c.x - 9.0, c.y + 3.5),
    ];
    p.add(egui::Shape::convex_polygon(body.to_vec(), col, egui::Stroke::NONE));
    let stroke = egui::Stroke::new(1.6, col);
    if muted {
        let x = c.x + 8.0;
        p.line_segment([egui::pos2(x - 3.5, c.y - 3.5), egui::pos2(x + 3.5, c.y + 3.5)], stroke);
        p.line_segment([egui::pos2(x + 3.5, c.y - 3.5), egui::pos2(x - 3.5, c.y + 3.5)], stroke);
        return;
    }
    let waves = match pct {
        0 => 0,
        1..=33 => 1,
        34..=66 => 2,
        _ => 3,
    };
    for i in 0..waves {
        let r = 5.0 + i as f32 * 4.0;
        let pts: Vec<egui::Pos2> = (0..=10)
            .map(|k| {
                let a = -0.9 + 1.8 * k as f32 / 10.0;
                egui::pos2(c.x + 2.0 + r * a.cos(), c.y + r * a.sin())
            })
            .collect();
        p.add(egui::Shape::line(pts, stroke));
    }
}

fn media_icon(p: &egui::Painter, c: egui::Pos2, col: egui::Color32, icon: MediaIcon) {
    let tri = |x: f32, dir: f32| {
        egui::Shape::convex_polygon(
            vec![
                egui::pos2(x - 5.0 * dir, c.y - 7.0),
                egui::pos2(x + 6.0 * dir, c.y),
                egui::pos2(x - 5.0 * dir, c.y + 7.0),
            ],
            col,
            egui::Stroke::NONE,
        )
    };
    match icon {
        MediaIcon::Play => {
            p.add(tri(c.x, 1.0));
        }
        MediaIcon::Pause => {
            for dx in [-4.0, 4.0] {
                p.rect_filled(
                    egui::Rect::from_center_size(egui::pos2(c.x + dx, c.y), egui::vec2(4.0, 14.0)),
                    1.0,
                    col,
                );
            }
        }
        MediaIcon::Next | MediaIcon::Prev => {
            let d = if matches!(icon, MediaIcon::Next) { 1.0 } else { -1.0 };
            p.add(tri(c.x - 3.0 * d, d));
            p.rect_filled(
                egui::Rect::from_center_size(egui::pos2(c.x + 6.0 * d, c.y), egui::vec2(2.5, 14.0)),
                1.0,
                col,
            );
        }
    }
}
