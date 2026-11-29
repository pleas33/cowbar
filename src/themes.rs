//! Themes panel, opened from any right-click menu on the bar.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId,
};

use crate::appbar::{self, Mon};
use crate::theme::{self, Palette, UserTheme};

const TITLE: &str = "cowbar-themes";
/// Community theme gallery (GitHub Pages, built from the repo's `themes/` folder).
pub const GALLERY_URL: &str = "https://pleas33.github.io/cowbar/";
const W: f32 = 470.0;
const H_LIST: f32 = 470.0;
const H_EDIT: f32 = 580.0;
const ROW: f32 = 34.0;
const STATUS_FOR: Duration = Duration::from_secs(8);

struct Editor {
    /// The user theme being edited; None = a new theme (also used for "edit" on a stock theme).
    id: Option<String>,
    name: String,
    author: String,
    pal: Palette,
    hex: Vec<String>,
    /// Picker state per slot.
    hsva: Vec<egui::ecolor::Hsva>,
    sel: usize,
    /// Master mode: the official gallery theme being edited (published with "publish").
    official: Option<String>,
}

impl Editor {
    fn new(id: Option<String>, name: String, author: String, pal: Palette) -> Self {
        let hex = theme::FIELDS
            .iter()
            .map(|(f, _)| theme::hex(pal.slot(f).unwrap_or(Color32::BLACK)))
            .collect();
        let hsva = theme::FIELDS
            .iter()
            .map(|(f, _)| egui::ecolor::Hsva::from(pal.slot(f).unwrap_or(Color32::BLACK)))
            .collect();
        Self {
            id,
            name,
            author,
            official: None,
            pal,
            hex,
            hsva,
            sel: 0,
        }
    }
}

enum DialogDone {
    Picked(Vec<PathBuf>),
    Saved(Result<PathBuf, String>),
    Cancelled,
}

/// What a click in the panel asked for, carried out after drawing.
enum Act {
    Apply(String),
    Edit(String),
    New,
    SaveFile(String),
    Copy(String),
    Delete(String),
    Import,
    Folder,
    Gallery,
    Close,
    EditorSave,
    EditorSaveFile,
    EditorCopy,
    EditorPublish,
    /// Master mode: (own theme, official theme it replaces).
    PublishOver(String, String),
    EditorCancel,
}

#[derive(Default)]
pub struct Themes {
    pub open: bool,
    x: i32,
    y: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
    users: Vec<UserTheme>,
    editor: Option<Editor>,
    /// The theme row under the mouse, previewed on the bar.
    hovered: Option<Palette>,
    confirm_delete: Option<String>,
    status: Option<(String, bool, Instant)>,
    /// A file dialog running on its own thread (it would block the bar otherwise).
    dialog: Option<Arc<Mutex<Option<DialogDone>>>>,
}

fn run(cmd: &str, args: &[&str]) {
    let _ = std::process::Command::new(cmd)
        .args(args)
        .creation_flags(0x0800_0000)
        .spawn();
}

/// A small flat button drawn at `rc`.
fn button(
    ui: &mut egui::Ui,
    rc: egui::Rect,
    id: egui::Id,
    label: &str,
    col: Color32,
    fill: Option<Color32>,
    pal: &Palette,
) -> egui::Response {
    let r = ui.interact(rc, id, Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rc, 3.0, pal.surface1);
    } else if let Some(f) = fill {
        ui.painter().rect_filled(rc, 3.0, f);
    }
    ui.painter().text(
        rc.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(11.0),
        if r.hovered() { pal.text } else { col },
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A theme's look in miniature: its background with a few of its colors as pills.
fn swatch(ui: &egui::Ui, rc: egui::Rect, p: &Palette) {
    ui.painter().rect_filled(rc, 3.0, p.base);
    ui.painter().rect_stroke(
        rc,
        3.0,
        egui::Stroke::new(1.0, p.surface1),
        egui::StrokeKind::Inside,
    );
    let pill = egui::Rect::from_min_size(rc.min + egui::vec2(4.0, 5.0), egui::vec2(14.0, rc.height() - 10.0));
    ui.painter().rect_filled(pill, 2.0, p.accent);
    for (k, col) in [p.green, p.yellow, p.teal, p.pink].into_iter().enumerate() {
        ui.painter().circle_filled(
            egui::pos2(pill.right() + 8.0 + k as f32 * 9.0, rc.center().y),
            3.0,
            col,
        );
    }
}

impl Themes {
    pub fn open_at(&mut self, x: i32, y: i32, mon: Mon) {
        self.open = true;
        self.x = x;
        self.y = y;
        self.mon = mon;
        self.users = theme::user_themes();
        self.seen_focus = false;
        self.hovered = None;
        self.confirm_delete = None;
        self.serial += 1;
    }

    fn reopen(&mut self) {
        let (x, y, mon) = (self.x, self.y, self.mon);
        self.open_at(x, y, mon);
    }

    /// The palette the bar should show right now instead of the configured one, if any.
    pub fn preview(&self) -> Option<Palette> {
        if !self.open {
            return None;
        }
        self.editor.as_ref().map(|e| e.pal).or(self.hovered)
    }

    fn say(&mut self, msg: impl Into<String>, err: bool) {
        self.status = Some((msg.into(), err, Instant::now()));
    }

    /// Install dropped files (on the panel or the bar).
    pub fn install_dropped(&mut self, files: &[egui::DroppedFileHandle]) -> Option<String> {
        let mut apply = None;
        for f in files {
            match theme::install_file(f.path()) {
                Ok((id, name)) => {
                    self.say(format!("installed '{name}'"), false);
                    apply = Some(id);
                }
                Err(e) => self.say(e, true),
            }
        }
        if apply.is_some() {
            self.users = theme::user_themes();
        }
        apply
    }

    fn start_dialog(&mut self, ctx: &egui::Context, save: Option<(String, String)>) {
        let slot: Arc<Mutex<Option<DialogDone>>> = Arc::new(Mutex::new(None));
        self.dialog = Some(slot.clone());
        // Close the panel so the always-on-top popup can't cover the dialog; it reopens after.
        self.open = false;
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("cowbar-theme-dialog".into())
            .spawn(move || {
                let filter = ("cowbar theme", [theme::EXT]);
                let done = match save {
                    Some((name, text)) => {
                        let file = format!("{}.{}", theme::slug(&name), theme::EXT);
                        match rfd::FileDialog::new()
                            .set_title("Save cowbar theme")
                            .add_filter(filter.0, &filter.1)
                            .set_file_name(&file)
                            .save_file()
                        {
                            Some(p) => DialogDone::Saved(
                                std::fs::write(&p, text)
                                    .map(|_| p)
                                    .map_err(|e| format!("can't save: {e}")),
                            ),
                            None => DialogDone::Cancelled,
                        }
                    }
                    None => match rfd::FileDialog::new()
                        .set_title("Import cowbar themes")
                        .add_filter(filter.0, &filter.1)
                        .pick_files()
                    {
                        Some(v) => DialogDone::Picked(v),
                        None => DialogDone::Cancelled,
                    },
                };
                if let Ok(mut g) = slot.lock() {
                    *g = Some(done);
                }
                ctx.request_repaint();
            })
            .ok();
    }

    /// Finish a file dialog that has returned.
    fn poll_dialog(&mut self, ctx: &egui::Context) -> Option<String> {
        let slot = self.dialog.as_ref()?;
        let Some(done) = slot.lock().ok().and_then(|mut g| g.take()) else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return None;
        };
        self.dialog = None;
        let mut apply = None;
        match done {
            DialogDone::Picked(paths) => {
                for p in paths {
                    match theme::install_file(&p) {
                        Ok((id, name)) => {
                            self.say(format!("installed '{name}'"), false);
                            apply = Some(id);
                        }
                        Err(e) => self.say(e, true),
                    }
                }
            }
            DialogDone::Saved(Ok(p)) => {
                self.say(format!("saved {}", p.display()), false);
            }
            DialogDone::Saved(Err(e)) => self.say(e, true),
            DialogDone::Cancelled => {}
        }
        self.reopen();
        apply
    }

    /// Draw the panel.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, current: &str) -> Option<String> {
        let mut apply = self.poll_dialog(ctx);
        if !self.open {
            return apply;
        }
        if let Some((_, _, at)) = &self.status
            && at.elapsed() > STATUS_FOR
        {
            self.status = None;
        }
        let h = if self.editor.is_some() { H_EDIT } else { H_LIST };
        let s = self.mon.scale;
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(self.x as f32 / s, self.y as f32 / s))
            .with_inner_size([W, h]);
        let id = ViewportId::from_hash_of(("cowbar-themes", self.serial));
        appbar::place_popup(TITLE, self.mon, self.x, self.y, W, h);

        let mut acts: Vec<Act> = Vec::new();
        let mut dropped: Vec<egui::DroppedFileHandle> = Vec::new();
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
                Some(false) if self.seen_focus => acts.push(Act::Close),
                _ => {}
            }
            if ui.input(|i| i.viewport().close_requested()) {
                acts.push(Act::Close);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                acts.push(if self.editor.is_some() {
                    Act::EditorCancel
                } else {
                    Act::Close
                });
            }
            dropped = ui.input(|i| i.raw.dropped_files.clone());
            let file_over = ui.input(|i| !i.raw.hovered_files.is_empty());

            let inner = rect.shrink(10.0);
            // Header: title and a close button.
            let title = match &self.editor {
                None => "themes",
                Some(e) if e.id.is_some() => "edit theme",
                Some(_) => "new theme",
            };
            ui.painter().text(
                egui::pos2(inner.left() + 2.0, inner.top() + 12.0),
                Align2::LEFT_CENTER,
                title,
                FontId::monospace(14.0),
                pal.accent,
            );
            let x_rc = egui::Rect::from_min_size(
                egui::pos2(inner.right() - 26.0, inner.top()),
                egui::vec2(26.0, 24.0),
            );
            if button(ui, x_rc, egui::Id::unique("themes-x"), "x", pal.subtext, None, pal)
                .on_hover_text("close (Esc)")
                .clicked()
            {
                acts.push(Act::Close);
            }
            let body = egui::Rect::from_min_max(
                egui::pos2(inner.left(), inner.top() + 32.0),
                inner.max,
            );
            if self.editor.is_some() {
                self.draw_editor(ui, body, pal, &mut acts);
            } else {
                self.draw_list(ui, body, pal, current, &mut acts);
            }

            if file_over {
                ui.painter().rect_filled(rect, 0.0, pal.base.gamma_multiply(0.85));
                ui.painter().rect_stroke(
                    rect.shrink(6.0),
                    4.0,
                    egui::Stroke::new(2.0, pal.accent),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "drop to install",
                    FontId::monospace(16.0),
                    pal.accent,
                );
            }
        });
        appbar::place_popup(TITLE, self.mon, self.x, self.y, W, h);

        if !dropped.is_empty()
            && let Some(id) = self.install_dropped(&dropped)
        {
            apply = Some(id);
        }
        for act in acts {
            match act {
                Act::Apply(id) => {
                    self.confirm_delete = None;
                    apply = Some(id);
                }
                Act::Edit(id) => {
                    if let Some((name, author, p)) = theme::describe(&id) {
                        // Master mode (the maintainer's PC): an official gallery theme is edited
                        // as itself, to publish to the site.
                        let official = (theme::is_stock(&id) && !theme::PRESETS.contains(&id.as_str()) && master::repo().is_some())
                            .then(|| id.clone());
                        let (eid, name) = if official.is_some() {
                            (None, name)
                        } else if theme::is_stock(&id) {
                            (None, format!("my {name}"))
                        } else {
                            (Some(id), name)
                        };
                        let mut ed = Editor::new(eid, name, author, p);
                        ed.official = official;
                        self.editor = Some(ed);
                    }
                }
                Act::New => {
                    let (name, author) = theme::describe(current)
                        .map(|(n, a, _)| (format!("my {n}"), a))
                        .unwrap_or_else(|| ("my theme".into(), String::new()));
                    self.editor = Some(Editor::new(None, name, author, *pal));
                }
                Act::SaveFile(id) => {
                    if let Some((name, author, p)) = theme::describe(&id) {
                        let text = theme::theme_text(&name, &author, &p);
                        self.start_dialog(ctx, Some((name, text)));
                    }
                }
                Act::Copy(id) => {
                    if let Some((name, author, p)) = theme::describe(&id) {
                        ctx.copy_text(theme::theme_text(&name, &author, &p));
                        self.say(format!("copied '{name}' - paste it anywhere to share"), false);
                    }
                }
                Act::Delete(id) => {
                    if self.confirm_delete.as_deref() == Some(id.as_str()) {
                        self.confirm_delete = None;
                        match theme::delete_user(&id) {
                            Ok(()) => {
                                if id == current {
                                    apply = Some(theme::PRESETS[0].to_string());
                                }
                                self.users = theme::user_themes();
                                self.say("deleted", false);
                            }
                            Err(e) => self.say(e, true),
                        }
                    } else {
                        self.confirm_delete = Some(id);
                    }
                }
                Act::Import => self.start_dialog(ctx, None),
                Act::Folder => {
                    let dir = theme::themes_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    run("explorer.exe", &[&dir.to_string_lossy()]);
                }
                Act::Gallery => crate::browser::open_url(GALLERY_URL),
                Act::Close => {
                    self.open = false;
                    self.hovered = None;
                }
                Act::EditorSave | Act::EditorSaveFile | Act::EditorCopy => {
                    let Some(e) = &self.editor else { continue };
                    let name = e.name.trim().to_string();
                    if name.is_empty() {
                        self.say("give the theme a name first", true);
                        continue;
                    }
                    let text = theme::theme_text(&name, e.author.trim(), &e.pal);
                    if std::env::var_os("COWBAR_DEBUG").is_some() {
                        eprintln!("cowbar: saving theme:\n{text}");
                    }
                    match act {
                        Act::EditorCopy => {
                            ctx.copy_text(text);
                            self.say("copied - paste it anywhere to share", false);
                        }
                        Act::EditorSaveFile => self.start_dialog(ctx, Some((name, text))),
                        _ => match theme::save_user(e.id.as_deref(), &name, e.author.trim(), &e.pal) {
                            Ok(id) => {
                                self.editor = None;
                                self.users = theme::user_themes();
                                self.say(format!("saved '{name}'"), false);
                                apply = Some(id);
                            }
                            Err(err) => self.say(err, true),
                        },
                    }
                }
                Act::EditorPublish => {
                    let Some(e) = &self.editor else { continue };
                    let Some(id) = e.official.clone() else { continue };
                    let (name, author, pal) = (e.name.trim().to_string(), e.author.trim().to_string(), e.pal);
                    self.publish(ctx, id, name, author, pal);
                }
                Act::PublishOver(mine, official) => {
                    // Your colors, under the official theme's own name and author.
                    let (Some((_, _, pal)), Some((name, author, _))) = (theme::describe(&mine), theme::describe(&official)) else {
                        continue;
                    };
                    self.publish(ctx, official, name, author, pal);
                }
                Act::EditorCancel => self.editor = None,
            }
        }
        if let Some(m) = PUBLISHED.get()
            && let Some((msg, bad)) = m.lock().unwrap_or_else(|p| p.into_inner()).take()
        {
            self.say(msg, bad);
        }
        apply
    }

    /// Master mode: publish `pal` as the official theme `id`, in the background.
    fn publish(&mut self, ctx: &egui::Context, id: String, name: String, author: String, pal: Palette) {
        let Some(repo) = master::repo() else { return };
        let text = theme::theme_text(&name, &author, &pal);
        self.say(format!("publishing '{name}'..."), false);
        let status = PUBLISHED.get_or_init(Default::default).clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let msg = match master::publish(&repo, &id, &name, &text) {
                Ok(()) => (format!("published '{name}': the site and everyone's cowbar update in a minute"), false),
                Err(e) => (format!("publish failed: {e}"), true),
            };
            *status.lock().unwrap_or_else(|p| p.into_inner()) = Some(msg);
            c.request_repaint();
        });
    }

    fn draw_list(
        &mut self,
        ui: &mut egui::Ui,
        body: egui::Rect,
        pal: &Palette,
        current: &str,
        acts: &mut Vec<Act>,
    ) {
        self.hovered = None;
        let footer_h = 58.0;
        let list_rect = egui::Rect::from_min_max(
            body.min,
            egui::pos2(body.right(), body.bottom() - footer_h),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        let users = self.users.clone();
        let confirm = self.confirm_delete.clone();
        let mut hovered = None;
        egui::ScrollArea::vertical()
            .max_height(list_rect.height())
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let section = |ui: &mut egui::Ui, t: &str| {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(t).size(11.0).color(pal.subtext));
                };
                section(ui, "stock");
                for id in theme::PRESETS {
                    let p = theme::preset(id).unwrap();
                    if Self::row(ui, pal, id, id, "", &p, true, *id == current, false, acts) {
                        hovered = Some(p);
                    }
                }
                section(ui, "gallery");
                for g in theme::gallery() {
                    if Self::row(
                        ui, pal, &g.id, &g.name, &g.author, &g.pal, true, g.id == current, false,
                        acts,
                    ) {
                        hovered = Some(g.pal);
                    }
                }
                section(ui, &format!("yours ({})", users.len()));
                if users.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "none yet: make one with + new, or drop a .cowtheme file here",
                        )
                        .size(11.0)
                        .color(pal.subtext),
                    );
                }
                for u in &users {
                    let asking = confirm.as_deref() == Some(u.id.as_str());
                    if Self::row(
                        ui, pal, &u.id, &u.name, &u.author, &u.pal, false, u.id == current, asking,
                        acts,
                    ) {
                        hovered = Some(u.pal);
                    }
                }
            });
        self.hovered = hovered;

        // Footer: actions, then a status line.
        let brow = egui::Rect::from_min_size(
            egui::pos2(body.left(), body.bottom() - footer_h + 8.0),
            egui::vec2(body.width(), 26.0),
        );
        ui.painter().line_segment(
            [brow.left_top() - egui::vec2(0.0, 5.0), brow.right_top() - egui::vec2(0.0, 5.0)],
            egui::Stroke::new(1.0, pal.surface0),
        );
        let bw = (brow.width() - 3.0 * 6.0) / 4.0;
        for (n, (label, tip, act)) in [
            ("+ new", "make a theme from the current colors", 0),
            ("import", "install .cowtheme files", 1),
            ("folder", "open the themes folder", 2),
            ("get more", "browse and share themes online", 3),
        ]
        .into_iter()
        .enumerate()
        {
            let rc = egui::Rect::from_min_size(
                egui::pos2(brow.left() + n as f32 * (bw + 6.0), brow.top()),
                egui::vec2(bw, brow.height()),
            );
            let col = if n == 0 { pal.accent } else { pal.text };
            if button(ui, rc, egui::Id::unique(("themes-foot", n)), label, col, Some(pal.surface0), pal)
                .on_hover_text(tip)
                .clicked()
            {
                acts.push(match act {
                    0 => Act::New,
                    1 => Act::Import,
                    2 => Act::Folder,
                    _ => Act::Gallery,
                });
            }
        }
        self.status_line(ui, body, pal, "hover to preview  ·  click to use  ·  drop files to install");
    }

    fn status_line(&self, ui: &egui::Ui, body: egui::Rect, pal: &Palette, hint: &str) {
        let (text, col) = match &self.status {
            Some((m, true, _)) => (m.as_str(), pal.red),
            Some((m, false, _)) => (m.as_str(), pal.green),
            None => (hint, pal.subtext),
        };
        let max = 62;
        let shown: String = if text.chars().count() > max {
            let head: String = text.chars().take(max - 1).collect();
            format!("{head}…")
        } else {
            text.to_string()
        };
        ui.painter().text(
            egui::pos2(body.left() + 2.0, body.bottom() - 9.0),
            Align2::LEFT_CENTER,
            shown,
            FontId::monospace(10.5),
            col,
        );
    }

    /// One theme row.
    #[allow(clippy::too_many_arguments)]
    fn row(
        ui: &mut egui::Ui,
        pal: &Palette,
        id: &str,
        name: &str,
        author: &str,
        p: &Palette,
        stock: bool,
        current: bool,
        asking_delete: bool,
        acts: &mut Vec<Act>,
    ) -> bool {
        let (rc, resp) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), Sense::click());
        let hovered = resp.hovered();
        if current {
            ui.painter().rect_filled(rc, 3.0, pal.surface0);
            ui.painter().rect_filled(
                egui::Rect::from_min_size(rc.min + egui::vec2(0.0, 6.0), egui::vec2(3.0, rc.height() - 12.0)),
                1.0,
                pal.accent,
            );
        } else if hovered {
            ui.painter().rect_filled(rc, 3.0, pal.surface0.gamma_multiply(0.5));
        }
        let sw = egui::Rect::from_min_size(rc.min + egui::vec2(10.0, 6.0), egui::vec2(64.0, ROW - 12.0));
        swatch(ui, sw, p);
        let tx = sw.right() + 10.0;
        let name_col = if current { pal.accent } else { pal.text };
        let short: String = if name.chars().count() > 22 {
            let head: String = name.chars().take(21).collect();
            format!("{head}…")
        } else {
            name.to_string()
        };
        if author.is_empty() {
            ui.painter().text(egui::pos2(tx, rc.center().y), Align2::LEFT_CENTER, short, FontId::monospace(12.5), name_col);
        } else {
            ui.painter().text(egui::pos2(tx, rc.center().y - 6.0), Align2::LEFT_CENTER, short, FontId::monospace(12.5), name_col);
            ui.painter().text(
                egui::pos2(tx, rc.center().y + 8.0),
                Align2::LEFT_CENTER,
                format!("by {author}"),
                FontId::monospace(9.5),
                pal.subtext,
            );
        }

        // Buttons from the right: delete (own themes only), copy, save, edit.
        let mut over_button = false;
        let mut clicked_button = false;
        let mut right = rc.right() - 4.0;
        let mut btn = |ui: &mut egui::Ui, w: f32, label: &str, col: Color32, tip: &str, act: Act| {
            let b = egui::Rect::from_min_size(egui::pos2(right - w, rc.top() + 5.0), egui::vec2(w, ROW - 10.0));
            right -= w + 2.0;
            let r = button(ui, b, egui::Id::unique(("theme-btn", id.to_string(), label.to_string())), label, col, None, pal)
                .on_hover_text(tip);
            over_button |= r.hovered();
            if r.clicked() {
                clicked_button = true;
                acts.push(act);
            }
        };
        if hovered || current || asking_delete {
            if !stock {
                let (label, col) = if asking_delete { ("sure?", pal.red) } else { ("del", pal.red) };
                btn(ui, 42.0, label, col, "delete this theme", Act::Delete(id.to_string()));
            }
            // Master mode: "my lan party 2004" can replace the official "lan party 2004".
            if !stock
                && master::repo().is_some()
                && let Some((uname, _, _)) = theme::describe(id)
                && let Some(off) = uname.strip_prefix("my ").and_then(|n| theme::gallery().iter().find(|g| g.name == n))
            {
                btn(
                    ui,
                    56.0,
                    "publish",
                    pal.accent,
                    "publish these colors as the official theme, on the site and in everyone's cowbar",
                    Act::PublishOver(id.to_string(), off.id.clone()),
                );
            }
            btn(ui, 40.0, "copy", pal.subtext, "copy as text to paste in a chat, issue or post", Act::Copy(id.to_string()));
            btn(ui, 40.0, "save", pal.subtext, "save as a .cowtheme file to share", Act::SaveFile(id.to_string()));
            btn(
                ui,
                40.0,
                "edit",
                pal.subtext,
                if stock { "make your own copy of this theme" } else { "change this theme" },
                Act::Edit(id.to_string()),
            );
        }
        if !clicked_button && !over_button && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            acts.push(Act::Apply(id.to_string()));
        }
        hovered
    }

    fn draw_editor(&mut self, ui: &mut egui::Ui, body: egui::Rect, pal: &Palette, acts: &mut Vec<Act>) {
        let Some(e) = self.editor.as_mut() else { return };
        let font = FontId::monospace(12.0);

        // Name and author.
        let y0 = body.top();
        let label = |ui: &egui::Ui, x: f32, y: f32, t: &str| {
            ui.painter().text(egui::pos2(x, y), Align2::LEFT_CENTER, t, FontId::monospace(11.0), pal.subtext);
        };
        label(ui, body.left() + 2.0, y0 + 12.0, "name");
        ui.put(
            egui::Rect::from_min_size(egui::pos2(body.left() + 40.0, y0), egui::vec2(200.0, 24.0)),
            egui::TextEdit::singleline(&mut e.name)
                .font(font.clone())
                .text_color(pal.text)
                .char_limit(40)
                .margin(egui::Margin::symmetric(6, 4)),
        );
        label(ui, body.left() + 252.0, y0 + 12.0, "by");
        ui.put(
            egui::Rect::from_min_size(egui::pos2(body.left() + 274.0, y0), egui::vec2(body.width() - 274.0, 24.0)),
            egui::TextEdit::singleline(&mut e.author)
                .font(font.clone())
                .text_color(pal.text)
                .char_limit(40)
                .hint_text("you (optional)")
                .margin(egui::Margin::symmetric(6, 4)),
        );

        // The color slots, two columns.
        let per_col = theme::FIELDS.len().div_ceil(2);
        let grid_top = y0 + 34.0;
        let cell_h = 28.0;
        let col_w = (body.width() - 10.0) / 2.0;
        for (n, (field, what)) in theme::FIELDS.iter().enumerate() {
            let (c, r) = (n / per_col, n % per_col);
            let cell = egui::Rect::from_min_size(
                egui::pos2(body.left() + c as f32 * (col_w + 10.0), grid_top + r as f32 * cell_h),
                egui::vec2(col_w, cell_h - 4.0),
            );
            let selected = e.sel == n;
            let resp = ui.interact(cell, egui::Id::unique(("theme-cell", n)), Sense::click());
            if selected {
                ui.painter().rect_filled(cell, 3.0, pal.surface0);
                ui.painter().rect_stroke(cell, 3.0, egui::Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
            } else if resp.hovered() {
                ui.painter().rect_filled(cell, 3.0, pal.surface0.gamma_multiply(0.5));
            }
            let col = e.pal.slot(field).unwrap_or(Color32::BLACK);
            let sw = egui::Rect::from_min_size(cell.min + egui::vec2(4.0, 3.0), egui::vec2(26.0, cell.height() - 6.0));
            ui.painter().rect_filled(sw, 2.0, col);
            ui.painter().rect_stroke(sw, 2.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
            ui.painter().text(
                egui::pos2(sw.right() + 8.0, cell.center().y),
                Align2::LEFT_CENTER,
                *field,
                FontId::monospace(11.5),
                if selected { pal.accent } else { pal.text },
            );
            if resp.on_hover_text(*what).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                e.sel = n;
            }
            let hex_rc = egui::Rect::from_min_size(
                egui::pos2(cell.right() - 82.0, cell.top() + 1.0),
                egui::vec2(78.0, cell.height() - 2.0),
            );
            let te = ui.put(
                hex_rc,
                egui::TextEdit::singleline(&mut e.hex[n])
                    .font(FontId::monospace(11.0))
                    .text_color(pal.text)
                    .char_limit(7)
                    .margin(egui::Margin::symmetric(4, 2)),
            );
            if te.gained_focus() {
                e.sel = n;
            }
            if te.changed()
                && let Ok(parsed) = theme::parse_hex(&e.hex[n])
                && let Some(slot) = e.pal.slot_mut(field)
            {
                *slot = parsed;
                e.hsva[n] = egui::ecolor::Hsva::from(parsed);
            }
        }

        // Inline color picker for the selected slot.
        let picker_top = grid_top + per_col as f32 * cell_h + 8.0;
        let (field, what) = theme::FIELDS[e.sel];
        ui.painter().text(
            egui::pos2(body.left() + 2.0, picker_top + 6.0),
            Align2::LEFT_CENTER,
            format!("{field}  ·  {what}"),
            FontId::monospace(11.0),
            pal.subtext,
        );
        let picker_rect = egui::Rect::from_min_max(
            egui::pos2(body.left(), picker_top + 16.0),
            egui::pos2(body.right(), body.bottom() - 58.0),
        );
        let mut pc = ui.new_child(egui::UiBuilder::new().max_rect(picker_rect));
        // The picker's square is slider_width tall, with three slider rows under it.
        let rows = 3.0 * (pc.spacing().interact_size.y + pc.spacing().item_spacing.y) + 8.0;
        pc.spacing_mut().slider_width = (picker_rect.width() - 120.0)
            .min(picker_rect.height() - rows)
            .clamp(60.0, 320.0);
        pc.set_clip_rect(picker_rect.intersect(pc.clip_rect()));
        let mut hsva = e.hsva[e.sel];
        if egui::color_picker::color_picker_hsva_2d(&mut pc, &mut hsva, egui::color_picker::Alpha::Opaque)
            && let Some(slot) = e.pal.slot_mut(field)
        {
            hsva.a = 1.0;
            e.hsva[e.sel] = hsva;
            let col = Color32::from(hsva);
            *slot = col;
            e.hex[e.sel] = theme::hex(col);
            if std::env::var_os("COWBAR_DEBUG").is_some() {
                eprintln!("cowbar: picker {field} h={:.3} s={:.3} v={:.3} -> {}", hsva.h, hsva.s, hsva.v, theme::hex(col));
            }
        }

        // Footer.
        let brow = egui::Rect::from_min_size(
            egui::pos2(body.left(), body.bottom() - 50.0),
            egui::vec2(body.width(), 26.0),
        );
        ui.painter().line_segment(
            [brow.left_top() - egui::vec2(0.0, 5.0), brow.right_top() - egui::vec2(0.0, 5.0)],
            egui::Stroke::new(1.0, pal.surface0),
        );
        let official = self.editor.as_ref().is_some_and(|e| e.official.is_some());
        let mut buttons = vec![
            ("save", "save and use this theme", pal.accent, Act::EditorSave),
            ("save file", "also save a .cowtheme file to share", pal.text, Act::EditorSaveFile),
            ("copy", "copy as text to share", pal.text, Act::EditorCopy),
            ("cancel", "back without saving (Esc)", pal.subtext, Act::EditorCancel),
        ];
        if official {
            // Master mode: this official theme goes to the site and everyone's cowbar.
            buttons[0] = ("publish", "publish this official theme to the site and everyone's cowbar", pal.accent, Act::EditorPublish);
        }
        let count = buttons.len() as f32;
        let bw = (brow.width() - (count - 1.0) * 6.0) / count;
        for (n, (label, tip, col, act)) in buttons.into_iter().enumerate() {
            let rc = egui::Rect::from_min_size(
                egui::pos2(brow.left() + n as f32 * (bw + 6.0), brow.top()),
                egui::vec2(bw, brow.height()),
            );
            if button(ui, rc, egui::Id::unique(("themes-edfoot", n)), label, col, Some(pal.surface0), pal)
                .on_hover_text(tip)
                .clicked()
            {
                acts.push(act);
            }
        }
        self.status_line(ui, body, pal, "changes preview live on the bar");
    }
}

/// The result of the last publish, for the status line.
static PUBLISHED: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<Option<(String, bool)>>>> =
    std::sync::OnceLock::new();

/// Master mode: the maintainer edits the official gallery themes from cowbar itself. It is on
/// only where cowbar's own repository is checked out (with push rights, which only the maintainer
/// has), so nobody else can change the official themes.
mod master {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};

    const NO_WINDOW: u32 = 0x0800_0000;

    /// The cowbar repository on this PC (%USERPROFILE%\dev\cowbar, or COWBAR_REPO).
    pub fn repo() -> Option<PathBuf> {
        static R: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        R.get_or_init(|| {
            let dir = std::env::var_os("COWBAR_REPO").map(PathBuf::from).or_else(|| {
                std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("dev").join("cowbar"))
            })?;
            let git = std::fs::read_to_string(dir.join(".git").join("config")).ok()?;
            (git.contains("pleas33/cowbar") && dir.join("themes").is_dir()).then_some(dir)
        })
        .clone()
    }

    fn git(repo: &Path, args: &[&str]) -> Result<(), String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(err.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("git failed").trim().to_string())
        }
    }

    /// Write the official theme `id`, commit just that file, push: the site rebuilds itself and
    /// every cowbar picks the new colors up from it.
    pub fn publish(repo: &Path, id: &str, name: &str, text: &str) -> Result<(), String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("not an official theme".into());
        }
        let rel = format!("themes/{id}.cowtheme");
        let path = repo.join(&rel);
        // Keep the file's opening comments (who shared it).
        let head: String = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .take_while(|l| l.starts_with('#'))
            .map(|l| format!("{l}\n"))
            .collect();
        // Name, author and colors only: the site's gallery takes nothing else (a [style] block
        // would fail its build).
        let body: String = text
            .lines()
            .take_while(|l| !l.trim_start().starts_with("[style]"))
            .filter(|l| !l.starts_with('#'))
            .map(|l| format!("{l}\n"))
            .collect();
        let body = format!("{}\n", body.trim_end());
        std::fs::write(&path, format!("{head}{body}")).map_err(|e| format!("writing {rel}: {e}"))?;
        git(repo, &["add", "--", &rel])?;
        // Only this file goes into the commit, whatever else is being worked on.
        match git(repo, &["commit", "-m", &format!("Theme: {name}"), "--", &rel]) {
            Ok(()) => {}
            Err(e) if e.contains("nothing to commit") || e.contains("no changes added") => {
                return Err("no changes to publish".into());
            }
            Err(e) => return Err(e),
        }
        git(repo, &["push", "origin", "HEAD:main"])
    }
}
