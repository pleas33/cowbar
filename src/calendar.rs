//! The calendar pop-up (click the clock): a month, the selected day's reminders and calendar
//! events, and a line to add a reminder. Also the pop-up that shows a reminder going off.
use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::reminders::{self, Alert, Reminders, Repeat};
use crate::theme::Palette;

const TITLE: &str = "cowbar-calendar";
const WIDTH: f32 = 330.0;
const CELL_H: f32 = 30.0;
const ROW_H: f32 = 24.0;

#[derive(Default)]
pub struct CalendarPopup {
    pub open: bool,
    center_px: i32,
    y_px: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
    /// First day of the month shown.
    month: Option<NaiveDate>,
    selected: Option<NaiveDate>,
    new_time: String,
    new_text: String,
    new_repeat: Repeat,
    error: Option<String>,
}

fn first_of(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap()
}

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    if n >= 0 {
        d.checked_add_months(chrono::Months::new(n as u32)).unwrap_or(d)
    } else {
        d.checked_sub_months(chrono::Months::new((-n) as u32)).unwrap_or(d)
    }
}

/// The 6 x 7 days shown for a month, starting on the Monday on or before the 1st.
fn grid(month: NaiveDate) -> Vec<NaiveDate> {
    let start = month - chrono::Days::new(month.weekday().num_days_from_monday() as u64);
    (0..42).map(|i| start + chrono::Days::new(i)).collect()
}

impl CalendarPopup {
    pub fn toggle_at(&mut self, center_px: i32, y_px: i32, mon: Mon) {
        if self.open {
            self.open = false;
            return;
        }
        let today = Local::now().date_naive();
        self.open = true;
        self.center_px = center_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.serial += 1;
        self.month = Some(first_of(today));
        self.selected = Some(today);
        self.error = None;
    }

    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, rem: &mut Reminders) {
        if !self.open {
            return;
        }
        let today = Local::now().date_naive();
        let month = self.month.unwrap_or_else(|| first_of(today));
        let selected = self.selected.unwrap_or(today);
        let items = rem.on(selected);
        let list_h = items.len().max(1) as f32 * ROW_H;
        let height = 44.0 + 22.0 + 6.0 * CELL_H + 14.0 + 26.0 + list_h + 12.0 + 30.0 + 22.0;

        let s = self.mon.scale;
        let x_px = self.center_px - (WIDTH * s / 2.0).round() as i32;
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([WIDTH, height]);
        let id = ViewportId::from_hash_of(("cowbar-calendar", self.serial));
        appbar::place_popup(TITLE, self.mon, x_px, self.y_px, WIDTH, height);

        let mut close = false;
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            let rect = ui.max_rect();
            let p = ui.painter().clone();
            p.rect_filled(rect, 0.0, pal.base);
            p.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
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
            let mono = |n: f32| FontId::monospace(n);
            let x0 = rect.left() + 12.0;
            let inner_w = WIDTH - 24.0;

            // Header: month name, < today >.
            let mut y = rect.top() + 12.0;
            p.text(egui::pos2(x0, y + 10.0), Align2::LEFT_CENTER, month.format("%B %Y").to_string(), mono(14.0), pal.text);
            let nav = |label: &str, right: f32, w: f32| -> bool {
                let r = egui::Rect::from_min_size(egui::pos2(rect.right() - right, y), egui::vec2(w, 22.0));
                let resp = ui.interact(r, ui.scope_id().with(("nav", label)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(r, 3.0, pal.surface0);
                }
                p.text(r.center(), Align2::CENTER_CENTER, label, mono(12.0), pal.subtext);
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            };
            if nav(">", 34.0, 22.0) {
                self.month = Some(add_months(month, 1));
            }
            if nav("today", 92.0, 54.0) {
                self.month = Some(first_of(today));
                self.selected = Some(today);
            }
            if nav("<", 120.0, 22.0) {
                self.month = Some(add_months(month, -1));
            }
            y += 32.0;

            // Weekday names.
            let cw = inner_w / 7.0;
            for (i, d) in ["mo", "tu", "we", "th", "fr", "sa", "su"].iter().enumerate() {
                p.text(egui::pos2(x0 + cw * (i as f32 + 0.5), y + 8.0), Align2::CENTER_CENTER, *d, mono(11.0), pal.subtext);
            }
            y += 22.0;

            // Days.
            for (i, d) in grid(month).into_iter().enumerate() {
                let (row, col) = (i / 7, i % 7);
                let cell = egui::Rect::from_min_size(
                    egui::pos2(x0 + col as f32 * cw, y + row as f32 * CELL_H),
                    egui::vec2(cw, CELL_H),
                )
                .shrink(2.0);
                let resp = ui.interact(cell, ui.scope_id().with(("day", d)), Sense::click());
                let in_month = d.month() == month.month();
                if d == selected {
                    p.rect_filled(cell, 4.0, pal.surface1);
                } else if resp.hovered() {
                    p.rect_filled(cell, 4.0, pal.surface0);
                }
                if d == today {
                    p.rect_stroke(cell, 4.0, egui::Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
                }
                let col_text = if !in_month {
                    pal.subtext.gamma_multiply(0.5)
                } else if d == today {
                    pal.accent
                } else {
                    pal.text
                };
                p.text(cell.center() - egui::vec2(0.0, 2.0), Align2::CENTER_CENTER, d.day().to_string(), mono(12.0), col_text);
                if rem.has_any_on(d) {
                    p.circle_filled(egui::pos2(cell.center().x, cell.bottom() - 4.0), 2.0, pal.pink);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.selected = Some(d);
                    if !in_month {
                        self.month = Some(first_of(d));
                    }
                }
            }
            y += 6.0 * CELL_H + 14.0;
            p.line_segment([egui::pos2(x0, y - 7.0), egui::pos2(x0 + inner_w, y - 7.0)], egui::Stroke::new(1.0, pal.surface1));

            // The selected day.
            let day_title = if selected == today {
                format!("today, {}", selected.format("%a %d %b"))
            } else {
                selected.format("%A %d %B").to_string()
            };
            p.text(egui::pos2(x0, y + 10.0), Align2::LEFT_CENTER, day_title, mono(13.0), pal.text);
            y += 26.0;
            let mut remove = None;
            if items.is_empty() {
                p.text(egui::pos2(x0, y + ROW_H / 2.0), Align2::LEFT_CENTER, "nothing yet", mono(12.0), pal.subtext);
            }
            for (i, it) in items.iter().enumerate() {
                let row = egui::Rect::from_min_size(egui::pos2(x0, y + i as f32 * ROW_H), egui::vec2(inner_w, ROW_H));
                let time = it.time.map(|t| t.format("%H:%M").to_string()).unwrap_or_else(|| "all day".into());
                p.text(egui::pos2(row.left(), row.center().y), Align2::LEFT_CENTER, time, mono(12.0), pal.subtext);
                let mut text: String = it.text.chars().take(26).collect();
                if it.text.chars().count() > 26 {
                    text.push('…');
                }
                let col = if it.reminder.is_some() { pal.text } else { pal.lavender };
                p.text(egui::pos2(row.left() + 66.0, row.center().y), Align2::LEFT_CENTER, text, mono(12.0), col);
                if let Some(idx) = it.reminder {
                    if it.repeat != Repeat::Never {
                        p.text(egui::pos2(row.right() - 26.0, row.center().y), Align2::RIGHT_CENTER, it.repeat.label(), mono(10.0), pal.subtext);
                    }
                    let x = egui::Rect::from_center_size(egui::pos2(row.right() - 10.0, row.center().y), egui::vec2(18.0, 18.0));
                    let xr = ui.interact(x, ui.scope_id().with(("del", idx, i)), Sense::click());
                    p.text(x.center(), Align2::CENTER_CENTER, "×", mono(13.0), if xr.hovered() { pal.red } else { pal.subtext });
                    if xr.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("delete").clicked() {
                        remove = Some(idx);
                    }
                }
            }
            y += list_h + 12.0;
            if let Some(idx) = remove {
                rem.remove(idx);
            }

            // Add a reminder: [time] [text] [repeat] [add].
            let field = |ui: &mut egui::Ui, r: egui::Rect, text: &mut String, hint: &str, id: &str| {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
                child.add_sized(
                    r.size(),
                    egui::TextEdit::singleline(text)
                        .id_salt(id)
                        .hint_text(hint)
                        .font(FontId::monospace(12.0))
                        .text_color(pal.text)
                        .background_color(pal.surface0)
                        .margin(egui::Margin::symmetric(6, 4)),
                )
            };
            let time_r = egui::Rect::from_min_size(egui::pos2(x0, y), egui::vec2(58.0, 26.0));
            let text_r = egui::Rect::from_min_size(egui::pos2(x0 + 62.0, y), egui::vec2(inner_w - 62.0 - 112.0, 26.0));
            let tr = field(ui, time_r, &mut self.new_time, "15:30", "cal-time");
            let xr = field(ui, text_r, &mut self.new_text, "remind me to...", "cal-text");
            let rep = egui::Rect::from_min_size(egui::pos2(text_r.right() + 4.0, y), egui::vec2(62.0, 26.0));
            let rr = ui.interact(rep, ui.scope_id().with("repeat"), Sense::click());
            p.rect_filled(rep, 3.0, if rr.hovered() { pal.surface1 } else { pal.surface0 });
            p.text(rep.center(), Align2::CENTER_CENTER, self.new_repeat.label(), mono(11.0), pal.subtext);
            if rr.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("how often").clicked() {
                self.new_repeat = self.new_repeat.next();
            }
            let add = egui::Rect::from_min_size(egui::pos2(rep.right() + 4.0, y), egui::vec2(42.0, 26.0));
            let ar = ui.interact(add, ui.scope_id().with("add"), Sense::click());
            p.rect_filled(add, 3.0, if ar.hovered() { pal.accent } else { pal.surface1 });
            p.text(add.center(), Align2::CENTER_CENTER, "add", mono(12.0), if ar.hovered() { pal.base } else { pal.text });
            let enter = (tr.lost_focus() || xr.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
            if ar.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || enter {
                let text = self.new_text.trim().to_string();
                let time = if self.new_time.trim().is_empty() { None } else { reminders::parse_time(&self.new_time) };
                if text.is_empty() {
                    self.error = Some("type what to remind you of".into());
                } else if !self.new_time.trim().is_empty() && time.is_none() {
                    self.error = Some("time like 15:30 or 3:30pm (empty = all day)".into());
                } else {
                    rem.add(selected, time, &text, self.new_repeat);
                    self.new_text.clear();
                    self.new_time.clear();
                    self.new_repeat = Repeat::Never;
                    self.error = None;
                }
            }
            y += 30.0;
            if let Some(e) = &self.error {
                p.text(egui::pos2(x0, y + 8.0), Align2::LEFT_CENTER, e, mono(11.0), pal.red);
            }
        });
        if close {
            self.open = false;
        }
    }
}

/// The pop-up for a reminder going off: under the bar, in the middle, until dismissed.
#[derive(Default)]
pub struct AlertPopup {
    current: Option<Alert>,
    serial: u64,
}

const ALERT_TITLE: &str = "cowbar-reminder";
const ALERT_W: f32 = 380.0;
const ALERT_H: f32 = 92.0;

impl AlertPopup {
    /// `hold`: don't bring a new one up now (a full-screen game is in front).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, rem: &mut Reminders, mon: Mon, y_px: i32, hold: bool) {
        if self.current.is_none() && !hold {
            if let Some(a) = rem.due(Local::now().naive_local()) {
                self.current = Some(a);
                self.serial += 1;
                unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
                        windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK,
                    );
                }
            }
        }
        let Some(alert) = self.current.clone() else { return };
        let s = mon.scale;
        let x_px = (mon.left + mon.right) / 2 - (ALERT_W * s / 2.0).round() as i32;
        let builder = ViewportBuilder::default()
            .with_title(ALERT_TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_position(egui::pos2(x_px as f32 / s, y_px as f32 / s))
            .with_inner_size([ALERT_W, ALERT_H]);
        appbar::place_popup(ALERT_TITLE, mon, x_px, y_px, ALERT_W, ALERT_H);
        let mut done: Option<bool> = None; // Some(true) = dismiss, Some(false) = snooze
        ctx.show_viewport_immediate(ViewportId::from_hash_of(("cowbar-reminder", self.serial)), builder, |ui, _| {
            let rect = ui.max_rect();
            let p = ui.painter().clone();
            p.rect_filled(rect, 0.0, pal.base);
            p.rect_stroke(rect, 0.0, egui::Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
            let x0 = rect.left() + 14.0;
            let when = alert.occurrence.format("%H:%M").to_string();
            p.text(egui::pos2(x0, rect.top() + 16.0), Align2::LEFT_CENTER, format!("reminder · {when}"), FontId::monospace(11.0), pal.accent);
            let mut text: String = alert.text.chars().take(40).collect();
            if alert.text.chars().count() > 40 {
                text.push('…');
            }
            p.text(egui::pos2(x0, rect.top() + 40.0), Align2::LEFT_CENTER, text, FontId::monospace(14.0), pal.text);
            let button = |label: &str, right: f32, w: f32, main: bool| -> bool {
                let r = egui::Rect::from_min_size(egui::pos2(rect.right() - right, rect.bottom() - 34.0), egui::vec2(w, 24.0));
                let resp = ui.interact(r, ui.scope_id().with(label), Sense::click());
                let bg = if resp.hovered() { pal.accent } else if main { pal.surface1 } else { pal.surface0 };
                p.rect_filled(r, 3.0, bg);
                p.text(r.center(), Align2::CENTER_CENTER, label, FontId::monospace(12.0), if resp.hovered() { pal.base } else { pal.text });
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            };
            if button("dismiss", 84.0, 72.0, true) {
                done = Some(true);
            }
            if button("snooze 10m", 186.0, 96.0, false) {
                done = Some(false);
            }
        });
        match done {
            Some(true) => {
                rem.dismiss(&alert);
                self.current = None;
            }
            Some(false) => {
                rem.snooze(&alert, 10);
                self.current = None;
            }
            None => {}
        }
    }

    pub fn active(&self) -> bool {
        self.current.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_month_grid_starts_on_a_monday() {
        let nov = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(); // a Sunday
        let g = grid(nov);
        assert_eq!(g.len(), 42);
        assert_eq!(g[0], NaiveDate::from_ymd_opt(2026, 10, 26).unwrap());
        assert_eq!(g[6], nov);
        assert_eq!(add_months(nov, -1), NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
    }
}
