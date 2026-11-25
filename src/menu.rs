//! moo start menu: app launcher + power actions, shown as a popup under the bar.
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::theme::Palette;

struct Entry {
    name: String,
    lname: String,
    path: PathBuf,
}

#[derive(Default)]
pub struct Menu {
    pub open: bool,
    query: String,
    entries: Vec<Entry>,
    sel: usize,
    seen_focus: bool,
    first_frame: bool,
    confirm: Option<&'static str>,
    dbg_focus: Option<bool>,
    /// When the menu last closed. A click on the launcher button first steals focus (closing
    /// the menu) and then registers as a click, which would reopen it; this suppresses that.
    closed_at: Option<std::time::Instant>,
}

fn walk(dir: &Path, out: &mut Vec<Entry>, depth: u8) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 4 {
                walk(&p, out, depth + 1);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk") || x.eq_ignore_ascii_case("url")) {
            let name = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let l = name.to_lowercase();
            if l.contains("uninstall") || l.starts_with("readme") || l.contains("release notes") {
                continue;
            }
            out.push(Entry { name, lname: l, path: p });
        }
    }
}

fn scan() -> Vec<Entry> {
    let mut v = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Ok(base) = std::env::var(var) {
            walk(&Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs"), &mut v, 0);
        }
    }
    v.sort_by(|a, b| a.lname.cmp(&b.lname));
    v.dedup_by(|a, b| a.lname == b.lname);
    v
}

/// Lower is better; None = no match.
fn score(q: &str, name: &str) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    if name.starts_with(q) {
        return Some(0);
    }
    if let Some(i) = name.find(q) {
        return Some(1 + i as i32);
    }
    let mut it = name.chars();
    if q.chars().all(|c| it.any(|n| n == c)) {
        return Some(200);
    }
    None
}

fn run(cmd: &str, args: &[&str]) {
    let _ = std::process::Command::new(cmd).args(args).spawn();
}

fn power(action: &str) {
    match action {
        "lock" => run("rundll32.exe", &["user32.dll,LockWorkStation"]),
        "sleep" => run("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
        "restart" => run("shutdown.exe", &["/r", "/t", "0"]),
        "shutdown" => run("shutdown.exe", &["/s", "/t", "0"]),
        _ => {}
    }
}

impl Menu {
    pub fn toggle(&mut self) {
        if self.open {
            self.open = false;
            self.closed_at = Some(std::time::Instant::now());
        } else if self.closed_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500)) {
            // Just closed by losing focus; this is the tail of the same click.
        } else {
            self.open = true;
            self.query.clear();
            self.entries = scan();
            self.sel = 0;
            self.seen_focus = false;
            self.first_frame = true;
            self.confirm = None;
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, bar_height: i32, pal: &Palette, current_theme: &str) -> Option<&'static str> {
        if !self.open {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        let pos = egui::pos2(6.0 / ppp, (bar_height as f32 + 4.0) / ppp);
        let builder = ViewportBuilder::default()
            .with_title("moo-menu")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(pos)
            .with_inner_size([440.0, 514.0]);

        let mut close = false;
        let mut launch: Option<PathBuf> = None;
        let mut act: Option<&'static str> = None;
        let mut pick_theme: Option<&'static str> = None;

        ctx.show_viewport_immediate(ViewportId::from_hash_of("moo-menu"), builder, |ui, _| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, pal.base);
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);

            match ui.input(|i| i.viewport().focused) {
                Some(true) => self.seen_focus = true,
                Some(false) if self.seen_focus => close = true,
                _ => {}
            }
            if std::env::var_os("MOO_DEBUG").is_some() {
                let f = ui.input(|i| i.viewport().focused);
                if f != self.dbg_focus {
                    eprintln!("moo: menu focused={f:?} seen_focus={}", self.seen_focus);
                    self.dbg_focus = f;
                }
            }
            if ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }

            let q = self.query.to_lowercase();
            let mut hits: Vec<(i32, usize)> = self
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| score(&q, &e.lname).map(|s| (s, i)))
                .collect();
            hits.sort_by(|a, b| a.0.cmp(&b.0).then(self.entries[a.1].lname.cmp(&self.entries[b.1].lname)));
            hits.truncate(60);
            if self.sel >= hits.len() {
                self.sel = hits.len().saturating_sub(1);
            }

            let mut moved = false;
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) && self.sel + 1 < hits.len() {
                self.sel += 1;
                moved = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) && self.sel > 0 {
                self.sel -= 1;
                moved = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                close = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                if let Some((_, i)) = hits.get(self.sel) {
                    launch = Some(self.entries[*i].path.clone());
                }
            }

            let inner = rect.shrink(10.0);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            let ui = &mut child;

            // Search box.
            let te = egui::TextEdit::singleline(&mut self.query)
                .hint_text("search apps...")
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 6));
            let r = ui.add(te);
            if self.first_frame {
                r.request_focus();
                self.first_frame = false;
            }
            if r.changed() {
                self.sel = 0;
            }
            ui.add_space(8.0);

            // Results.
            let list_h = inner.height() - 144.0;
            egui::ScrollArea::vertical().max_height(list_h).min_scrolled_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if hits.is_empty() {
                    ui.label(egui::RichText::new("no matches").color(pal.subtext));
                }
                for (row, (_, i)) in hits.iter().enumerate() {
                    let e = &self.entries[*i];
                    let (rc, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::click());
                    let selected = row == self.sel;
                    if selected {
                        ui.painter().rect_filled(rc, 3.0, pal.surface0);
                        if moved {
                            resp.scroll_to_me(None);
                        }
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rc, 3.0, pal.surface0.gamma_multiply(0.5));
                    }
                    if selected {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(rc.min + egui::vec2(0.0, 4.0), egui::vec2(3.0, rc.height() - 8.0)),
                            1.0,
                            pal.accent,
                        );
                    }
                    ui.painter().text(
                        rc.left_center() + egui::vec2(12.0, 0.0),
                        Align2::LEFT_CENTER,
                        &e.name,
                        FontId::monospace(13.0),
                        if selected { pal.pink } else { pal.text },
                    );
                    if resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        self.sel = row;
                    }
                    if resp.clicked() {
                        launch = Some(e.path.clone());
                    }
                }
            });

            // Theme row, then power row, both pinned to the bottom.
            let theme_rect = egui::Rect::from_min_max(
                egui::pos2(inner.left(), inner.bottom() - 34.0 - 36.0),
                egui::pos2(inner.right(), inner.bottom() - 34.0 - 8.0),
            );
            let mut trow = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(theme_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let tw = (theme_rect.width() - 4.0 * 6.0) / 5.0;
            for name in crate::theme::PRESETS {
                let Some(p) = crate::theme::preset(name) else { continue };
                let current = *name == current_theme;
                let (rc, resp) = trow.allocate_exact_size(egui::vec2(tw, 26.0), Sense::click());
                trow.painter().rect_filled(rc, 3.0, p.base);
                let ring = if current { p.accent } else if resp.hovered() { p.subtext } else { p.surface1 };
                trow.painter().rect_stroke(rc, 3.0, egui::Stroke::new(if current { 2.0 } else { 1.0 }, ring), egui::StrokeKind::Inside);
                // Three color dots as a preview.
                for (k, col) in [p.accent, p.green, p.yellow].into_iter().enumerate() {
                    trow.painter().circle_filled(egui::pos2(rc.left() + 10.0 + k as f32 * 9.0, rc.center().y), 3.0, col);
                }
                let short = name.split('-').last().unwrap_or(name);
                trow.painter().text(
                    egui::pos2(rc.right() - 6.0, rc.center().y),
                    Align2::RIGHT_CENTER,
                    short,
                    FontId::monospace(10.0),
                    p.text,
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(*name).clicked() {
                    pick_theme = Some(name);
                }
            }

            // Power row pinned to the bottom.
            let row_rect = egui::Rect::from_min_max(
                egui::pos2(inner.left(), inner.bottom() - 34.0),
                inner.right_bottom(),
            );
            ui.painter().line_segment(
                [row_rect.left_top() - egui::vec2(0.0, 6.0), row_rect.right_top() - egui::vec2(0.0, 6.0)],
                egui::Stroke::new(1.0, pal.surface0),
            );
            let mut prow = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let w = (row_rect.width() - 3.0 * 6.0) / 4.0;
            for (key, label, col) in [
                ("lock", "Lock", pal.teal),
                ("sleep", "Sleep", pal.lavender),
                ("restart", "Restart", pal.yellow),
                ("shutdown", "Shutdown", pal.red),
            ] {
                let asked = self.confirm == Some(key);
                let (rc, resp) = prow.allocate_exact_size(egui::vec2(w, 28.0), Sense::click());
                let fill = if asked { col } else if resp.hovered() { pal.surface1 } else { pal.surface0 };
                prow.painter().rect_filled(rc, 3.0, fill);
                let (txt, fg): (&str, Color32) = if asked { ("confirm?", pal.base) } else { (label, col) };
                prow.painter().text(rc.center(), Align2::CENTER_CENTER, txt, FontId::monospace(12.0), fg);
                if resp.clicked() {
                    if matches!(key, "restart" | "shutdown") && !asked {
                        self.confirm = Some(key);
                    } else {
                        act = Some(key);
                    }
                }
            }
        });

        if let Some(path) = launch {
            run("explorer.exe", &[&path.to_string_lossy()]);
            close = true;
        }
        if let Some(a) = act {
            power(a);
            close = true;
        }
        if close {
            self.open = false;
            self.closed_at = Some(std::time::Instant::now());
        }
        pick_theme
    }
}
