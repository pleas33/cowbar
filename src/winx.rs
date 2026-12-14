//! cowbar's Win+X menu: the same shortcuts as Windows' "power user" menu (Device Manager, Terminal,
//! shut down, ...) in the theme, grouped, under the bar. Also opens on a right-click of the menu
//! button. Each item opens exactly what Windows' own menu would.
use std::os::windows::process::CommandExt;

use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

const TITLE: &str = "cowbar-winx";
const W: f32 = 250.0;
const ROW: f32 = 26.0;
const HEAD: f32 = 22.0;

#[derive(Clone, Copy)]
enum Do {
    /// `start <target>`: an ms-settings: page, an .msc console, an exe.
    Open(&'static str),
    /// Run as administrator.
    Admin(&'static str),
    Run,
    Desktop,
    SignOut,
    Sleep,
    Restart,
    ShutDown,
}

const GROUPS: &[(&str, &[(&str, Do)])] = &[
    (
        "system",
        &[
            ("Installed apps", Do::Open("ms-settings:appsfeatures")),
            ("Power options", Do::Open("ms-settings:powersleep")),
            ("System", Do::Open("ms-settings:about")),
            ("Device Manager", Do::Open("devmgmt.msc")),
            ("Network connections", Do::Open("ms-settings:network")),
            ("Disk Management", Do::Open("diskmgmt.msc")),
            ("Computer Management", Do::Open("compmgmt.msc")),
            ("Event Viewer", Do::Open("eventvwr.msc")),
        ],
    ),
    (
        "tools",
        &[
            ("Terminal", Do::Open("wt.exe")),
            ("Terminal (Admin)", Do::Admin("wt.exe")),
            ("Task Manager", Do::Open("taskmgr.exe")),
            ("Settings", Do::Open("ms-settings:")),
            ("File Explorer", Do::Open("explorer.exe")),
            ("Run", Do::Run),
        ],
    ),
    (
        "power",
        &[
            ("Sign out", Do::SignOut),
            ("Sleep", Do::Sleep),
            ("Restart", Do::Restart),
            ("Shut down", Do::ShutDown),
            ("Desktop", Do::Desktop),
        ],
    ),
];

fn height() -> f32 {
    GROUPS.iter().map(|(_, items)| HEAD + items.len() as f32 * ROW).sum::<f32>() + 16.0
}

fn run(exe: &str, args: &[&str]) {
    let _ = std::process::Command::new(exe).args(args).creation_flags(0x0800_0000).spawn();
}

fn act(d: Do) {
    match d {
        Do::Open(t) => run("cmd.exe", &["/c", "start", "", t]),
        Do::Admin(t) => run(
            "powershell.exe",
            &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &format!("Start-Process '{t}' -Verb RunAs")],
        ),
        Do::Run => run("explorer.exe", &["shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}"]),
        Do::Desktop => {
            std::thread::spawn(crate::workspaces::toggle_show_desktop);
        }
        Do::SignOut => run("shutdown.exe", &["/l"]),
        Do::Sleep => run("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
        Do::Restart => run("shutdown.exe", &["/r", "/t", "0"]),
        Do::ShutDown => run("shutdown.exe", &["/s", "/t", "0"]),
    }
}

#[derive(Default)]
pub struct WinX {
    pub open: bool,
    x_px: i32,
    y_px: i32,
    mon: Mon,
    serial: u64,
    seen_focus: bool,
    /// Keyboard selection (row number across all groups).
    sel: Option<usize>,
}

impl WinX {
    /// Open (or close, if open) at `x_px`, `y_px` on `mon`.
    pub fn toggle_at(&mut self, x_px: i32, y_px: i32, mon: Mon) {
        if self.open {
            self.open = false;
            return;
        }
        self.open = true;
        self.x_px = x_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.sel = None;
        self.serial += 1;
    }

    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.open {
            return;
        }
        let h = height();
        let s = self.mon.scale;
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(self.x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([W, h]);
        appbar::place_popup(TITLE, self.mon, self.x_px, self.y_px, W, h);
        let all: Vec<Do> = GROUPS.iter().flat_map(|(_, items)| items.iter().map(|(_, d)| *d)).collect();
        let mut chosen: Option<Do> = None;
        let mut close = false;
        ctx.show_viewport_immediate(ViewportId::from_hash_of((TITLE, self.serial)), builder, |ui, _| {
            let rect = ui.max_rect();
            let p = ui.painter().clone();
            p.rect_filled(rect, 0.0, pal.base);
            p.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
            match ui.input(|i| i.viewport().focused) {
                Some(true) => self.seen_focus = true,
                Some(false) if self.seen_focus => close = true,
                _ => {}
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) || ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                self.sel = Some(self.sel.map_or(0, |s| (s + 1).min(all.len() - 1)));
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                self.sel = Some(self.sel.map_or(0, |s| s.saturating_sub(1)));
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
                && let Some(s) = self.sel
            {
                chosen = Some(all[s]);
            }
            let mut y = rect.top() + 8.0;
            let mut n = 0;
            for (group, items) in GROUPS {
                p.text(egui::pos2(rect.left() + 12.0, y + HEAD / 2.0 + 2.0), Align2::LEFT_CENTER, *group, FontId::monospace(10.0), pal.subtext);
                y += HEAD;
                for (label, d) in items.iter() {
                    let r = egui::Rect::from_min_size(egui::pos2(rect.left() + 6.0, y), egui::vec2(W - 12.0, ROW - 2.0));
                    let resp = ui.interact(r, ui.scope_id().with(("winx", n)), Sense::click());
                    if resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        self.sel = Some(n);
                    }
                    let on = self.sel == Some(n);
                    if on {
                        p.rect_filled(r, 3.0, pal.surface0);
                        p.rect_filled(egui::Rect::from_min_size(r.min + egui::vec2(0.0, 5.0), egui::vec2(3.0, r.height() - 10.0)), 1.0, pal.accent);
                    }
                    let danger = matches!(d, Do::Restart | Do::ShutDown | Do::SignOut);
                    let col = if danger && on { pal.red } else if on { pal.text } else { pal.text.gamma_multiply(0.9) };
                    p.text(r.left_center() + egui::vec2(12.0, 0.0), Align2::LEFT_CENTER, *label, FontId::monospace(13.0), col);
                    if matches!(d, Do::Admin(_)) {
                        p.text(r.right_center() - egui::vec2(8.0, 0.0), Align2::RIGHT_CENTER, "admin", FontId::monospace(10.0), pal.yellow);
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        chosen = Some(*d);
                    }
                    y += ROW;
                    n += 1;
                }
            }
        });
        if let Some(d) = chosen {
            act(d);
            close = true;
        }
        if close {
            self.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_menu_has_the_windows_items() {
        let labels: Vec<&str> = super::GROUPS.iter().flat_map(|(_, i)| i.iter().map(|(l, _)| *l)).collect();
        for want in ["Device Manager", "Terminal (Admin)", "Task Manager", "Shut down", "Run"] {
            assert!(labels.contains(&want), "{want}");
        }
    }
}
