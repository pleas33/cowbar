#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appbar;
mod config;
mod hotkey;
mod media;
mod menu;
mod popup;
mod scripts;
mod tasks;
mod theme;
mod volume;
mod welcome;

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Align, Color32, Layout, RichText, UiBuilder};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use sysinfo::System;
use windows::Win32::Foundation::HWND;

struct Moo {
    guard: appbar::AppBarGuard,
    /// Height the bar was docked with; changing `bar.height` needs a restart.
    docked_height: i32,
    loaded: config::Loaded,
    cfg_mtime: Option<SystemTime>,
    cfg_checked: Instant,
    cfg_error: Option<String>,
    applied_font: Option<(String, f32)>,
    tasks: Vec<tasks::Task>,
    tasks_at: Instant,
    icons: HashMap<isize, (Option<egui::TextureHandle>, Instant)>,
    sys: System,
    sys_at: Instant,
    vol: volume::Volume,
    vol_val: Option<(u32, bool)>,
    menu: menu::Menu,
    media: media::Media,
    scripts: scripts::Scripts,
    welcome: welcome::Welcome,
    ctx_menu: popup::ContextMenu,
    preview: popup::Preview,
    dbg_pos: Option<egui::Pos2>,
    dbg_hover: Option<String>,
}

fn mtime() -> Option<SystemTime> {
    std::fs::metadata(config::path()).and_then(|m| m.modified()).ok()
}

fn open_config() {
    let _ = std::process::Command::new("cmd")
        .args(["/c", "start", "", &config::path().to_string_lossy()])
        .spawn();
}

fn open_task_manager() {
    let _ = std::process::Command::new("taskmgr.exe").spawn();
}

/// Open the Windows "Properties" sheet (the same one Explorer shows) for a file or folder.
fn show_properties(path: &std::path::Path) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    };
    let file = wide(path.as_os_str());
    let verb = wide(std::ffi::OsStr::new("properties"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: 1,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

fn exe_path() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()
}

impl Moo {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as *mut _),
            _ => panic!("moo: no Win32 window handle"),
        };
        let (loaded, cfg_error) = match config::load() {
            Ok(l) => (l, None),
            Err(e) => (config::fallback(), Some(e)),
        };
        let docked_height = loaded.cfg.bar.height;
        let first_run = loaded.first_run;
        let guard = appbar::AppBarGuard::dock_top(hwnd, docked_height);
        let mut sys = System::new().expect("moo: sysinfo unsupported on this platform");
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let mut vol = volume::Volume::new();
        let mut me = Self {
            guard,
            docked_height,
            loaded,
            cfg_mtime: mtime(),
            cfg_checked: Instant::now(),
            cfg_error,
            applied_font: None,
            tasks: tasks::list(),
            tasks_at: Instant::now(),
            icons: HashMap::new(),
            sys,
            sys_at: Instant::now(),
            vol_val: vol.read(),
            vol,
            menu: menu::Menu::default(),
            media: media::Media::start(cc.egui_ctx.clone()),
            scripts: scripts::Scripts::default(),
            welcome: welcome::Welcome { open: first_run },
            ctx_menu: popup::ContextMenu::default(),
            preview: popup::Preview::new(),
            dbg_pos: None,
            dbg_hover: None,
        };
        me.scripts.apply(&me.loaded.cfg.custom, &cc.egui_ctx);
        hotkey::configure(me.loaded.cfg.launcher.win_space, me.loaded.cfg.launcher.block_start);
        hotkey::start(cc.egui_ctx.clone());
        me.apply_style(&cc.egui_ctx);
        me
    }

    /// Hot reload: if the file changed, re-read it. A bad file keeps the last good config.
    fn check_config(&mut self, ctx: &egui::Context) {
        if self.cfg_checked.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.cfg_checked = Instant::now();
        let now = mtime();
        if now == self.cfg_mtime {
            return;
        }
        self.cfg_mtime = now;
        match config::load() {
            Ok(l) => {
                self.loaded = l;
                self.cfg_error = None;
                self.apply_style(ctx);
                self.scripts.apply(&self.loaded.cfg.custom, ctx);
                hotkey::configure(self.loaded.cfg.launcher.win_space, self.loaded.cfg.launcher.block_start);
            }
            Err(e) => self.cfg_error = Some(e),
        }
    }

    fn apply_style(&mut self, ctx: &egui::Context) {
        let cfg = &self.loaded.cfg;
        let want = (cfg.bar.font.clone(), cfg.bar.font_size);
        if self.applied_font.as_ref() != Some(&want) {
            let path = if cfg.bar.font.contains(['\\', '/', ':']) {
                cfg.bar.font.clone()
            } else {
                format!(r"C:\Windows\Fonts\{}", cfg.bar.font)
            };
            let mut fonts = egui::FontDefinitions::default();
            match std::fs::read(&path) {
                Ok(bytes) => {
                    fonts.font_data.insert("user".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.entry(fam).or_default().insert(0, "user".into());
                    }
                }
                Err(_) => {
                    self.cfg_error = Some(format!("font not found: {path} (using the default font)"));
                }
            }
            ctx.set_fonts(fonts);
            self.applied_font = Some(want);
        }
        let text = self.loaded.pal.text;
        let size = self.loaded.cfg.bar.font_size;
        ctx.all_styles_mut(|style| {
            style.visuals.override_text_color = Some(text);
            style.spacing.item_spacing = egui::vec2(4.0, 0.0);
            for (_, f) in style.text_styles.iter_mut() {
                f.size = size;
            }
        });
    }

    /// Load icons for new windows, retry failed ones occasionally, drop closed ones.
    fn refresh_icons(&mut self, ctx: &egui::Context) {
        self.icons.retain(|h, _| self.tasks.iter().any(|t| t.hwnd == *h));
        for t in &self.tasks {
            let need = match self.icons.get(&t.hwnd) {
                None => true,
                Some((None, at)) => at.elapsed() > Duration::from_secs(3),
                Some(_) => false,
            };
            if !need {
                continue;
            }
            let tex = tasks::icon_for(t.hwnd).map(|img| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.rgba);
                ctx.load_texture(format!("icon-{}", t.hwnd), ci, egui::TextureOptions::LINEAR)
            });
            self.icons.insert(t.hwnd, (tex, Instant::now()));
        }
    }
}

fn pill<R>(ui: &mut egui::Ui, fill: Color32, radius: u8, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(radius)
        .inner_margin(egui::Margin::symmetric(9, 3))
        .show(ui, add)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

impl eframe::App for Moo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.guard.ensure_position();
        if hotkey::take() {
            self.menu.toggle();
        }
        self.check_config(&ctx);
        if self.tasks_at.elapsed() > Duration::from_millis(500) {
            self.tasks = tasks::list();
            self.tasks_at = Instant::now();
            self.refresh_icons(&ctx);
        }
        if self.sys_at.elapsed() > Duration::from_secs(2) {
            self.sys.refresh_cpu_usage();
            self.sys.refresh_memory();
            self.vol_val = self.vol.read();
            self.sys_at = Instant::now();
        }
        ctx.request_repaint_after(Duration::from_millis(500));

        let pal = self.loaded.pal;
        let cfg = self.loaded.cfg.clone();
        let radius = cfg.bar.radius;

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, pal.base);
        if cfg.bar.border {
            ui.painter().line_segment(
                [rect.left_bottom() - egui::vec2(0.0, 1.0), rect.right_bottom() - egui::vec2(0.0, 1.0)],
                egui::Stroke::new(1.0, pal.surface1),
            );
        }

        let inner = rect.shrink2(egui::vec2(4.0, 3.0));

        // Left: launcher button + open programs (icons only).
        let center_left = rect.center().x - 130.0 - 12.0;
        let left_rect = egui::Rect::from_min_max(inner.min, egui::pos2(center_left, inner.max.y));
        let mut left = ui.new_child(
            UiBuilder::new().max_rect(left_rect).layout(Layout::left_to_right(Align::Center)),
        );
        left.set_clip_rect(left_rect);
        let brand = pill(&mut left, pal.accent, radius, |ui| {
            ui.label(RichText::new(&cfg.launcher.label).color(pal.base).strong());
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("click: menu    right-click: options");
        if brand.clicked() {
            self.menu.toggle();
        }
        if brand.secondary_clicked() {
            if let Some(p) = brand.interact_pointer_pos() {
                let ppp = ctx.pixels_per_point();
                self.ctx_menu.open_at(
                    p.x,
                    (self.docked_height as f32 + 2.0) / ppp,
                    vec![
                        ("Task Manager", popup::Action::TaskManager),
                        ("Edit config", popup::Action::EditConfig),
                        ("moo properties", popup::Action::Focus(-1)),
                        ("Quit moo", popup::Action::Quit),
                    ],
                );
            }
        }
        left.add_space(6.0);

        let mut clicked: Option<tasks::Task> = None;
        let mut hovered: Option<(tasks::Task, f32)> = None;
        let icon_size = cfg.tasks.icon_size;
        let slot = egui::vec2(icon_size + 12.0, (icon_size + 8.0).min(inner.height()));
        if cfg.tasks.enabled {
            for t in &self.tasks {
                let (rect, resp) = left.allocate_exact_size(slot, egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() && !self.ctx_menu.open {
                    hovered = Some((t.clone(), rect.center().x));
                }
                if resp.secondary_clicked() {
                    let ppp = ctx.pixels_per_point();
                    self.ctx_menu.open_at(
                        rect.left(),
                        (self.docked_height as f32 + 2.0) / ppp,
                        vec![
                            ("Switch to", popup::Action::Focus(t.hwnd)),
                            ("Close window", popup::Action::CloseWindow(t.hwnd)),
                            ("End process", popup::Action::EndProcess(t.hwnd)),
                        ],
                    );
                }
                let p = left.painter();
                if t.focused {
                    p.rect_filled(rect, radius, pal.surface0);
                } else if resp.hovered() {
                    p.rect_filled(rect, radius, pal.surface0.gamma_multiply(0.6));
                }
                let icon_rect = egui::Rect::from_center_size(rect.center() - egui::vec2(0.0, 1.0), egui::vec2(icon_size, icon_size));
                match self.icons.get(&t.hwnd) {
                    Some((Some(tex), _)) => {
                        let tint = if t.focused || resp.hovered() { Color32::WHITE } else { Color32::from_gray(215) };
                        p.image(tex.id(), icon_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
                    }
                    _ => {
                        let initial = t.title.chars().next().unwrap_or('?').to_uppercase().to_string();
                        p.text(icon_rect.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(13.0), pal.accent);
                    }
                }
                if t.focused {
                    let u = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 7.0, rect.bottom() - 3.0),
                        egui::pos2(rect.right() - 7.0, rect.bottom() - 1.0),
                    );
                    p.rect_filled(u, 1.0, pal.accent);
                }
                if resp.clicked() {
                    clicked = Some(t.clone());
                }
            }
        }
        if let Some(t) = clicked {
            tasks::activate(&t);
            self.tasks_at = Instant::now() - Duration::from_secs(1);
        }

        // Right: laid out right-to-left, so the first item added is the rightmost.
        let mut right = ui.new_child(
            UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)),
        );

        if let Some(err) = self.cfg_error.clone() {
            let r = pill(&mut right, pal.red, radius, |ui| {
                ui.label(RichText::new("config error").color(pal.base).strong());
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{err}\n\nclick to open the config"));
            if r.clicked() {
                open_config();
            }
        }

        if cfg.ram.enabled {
            let used = self.sys.used_memory() as f64 / 1e9;
            let total = self.sys.total_memory() as f64 / 1e9;
            pill(&mut right, pal.surface0, radius, |ui| {
                ui.label(RichText::new(format!("RAM {used:.1}/{total:.1} GB")).color(pal.yellow));
            });
        }
        if cfg.cpu.enabled {
            let cpu = self.sys.global_cpu_usage();
            pill(&mut right, pal.surface0, radius, |ui| {
                ui.label(RichText::new(format!("CPU {cpu:.0}%")).color(pal.green));
            });
        }
        if cfg.volume.enabled {
            if let Some((pct, muted)) = self.vol_val {
                pill(&mut right, pal.surface0, radius, |ui| {
                    let (txt, col) = if muted {
                        ("VOL muted".to_string(), pal.red)
                    } else {
                        (format!("VOL {pct}%"), pal.teal)
                    };
                    ui.label(RichText::new(txt).color(col));
                });
            }
        }

        // Script modules: sit just left of the clock side, in alphabetical order.
        for (name, c, out) in self.scripts.items() {
            let col = out
                .color
                .as_deref()
                .or(c.color.as_deref())
                .and_then(|s| theme::resolve_color(&pal, s))
                .unwrap_or(pal.text);
            let col = if out.error { pal.red } else { col };
            let clickable = c.on_click.is_some();
            let mut r = pill(&mut right, pal.surface0, radius, |ui| {
                ui.label(RichText::new(truncate(&out.text, 40)).color(col));
            })
            .response
            .interact(egui::Sense::click());
            if clickable {
                r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            let tip = if out.tooltip.is_empty() { name.clone() } else { format!("{name}\n{}", out.tooltip) };
            r = r.on_hover_text(tip);
            if r.clicked() {
                if let Some(cmd) = &c.on_click {
                    scripts::fire(cmd);
                }
            }
        }

        // Media pill: prev / play-pause / next + "artist - title". Hidden when nothing plays.
        if cfg.media.enabled {
            if let Some(now) = self.media.now() {
                let label = if now.artist.is_empty() {
                    now.title.clone()
                } else {
                    format!("{} - {}", now.artist, now.title)
                };
                let label = truncate(&label, cfg.media.max_chars);
                let mut cmd: Option<media::Cmd> = None;
                pill(&mut right, pal.surface0, radius, |ui| {
                    // right_to_left parent: add in reverse visual order.
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let btn = |ui: &mut egui::Ui, kind: u8, playing: bool| -> bool {
                        let (rc, resp) = ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::click());
                        let col = if resp.hovered() { pal.pink } else { pal.accent };
                        let c = rc.center();
                        let p = ui.painter();
                        let tri = |dx: f32, dir: f32| {
                            vec![
                                egui::pos2(c.x + dx - 4.0 * dir, c.y - 5.0),
                                egui::pos2(c.x + dx - 4.0 * dir, c.y + 5.0),
                                egui::pos2(c.x + dx + 4.0 * dir, c.y),
                            ]
                        };
                        match kind {
                            0 => {
                                p.add(egui::Shape::convex_polygon(tri(1.0, -1.0), col, egui::Stroke::NONE));
                                p.rect_filled(egui::Rect::from_center_size(egui::pos2(c.x - 5.0, c.y), egui::vec2(2.0, 10.0)), 0.0, col);
                            }
                            1 if playing => {
                                p.rect_filled(egui::Rect::from_center_size(egui::pos2(c.x - 3.0, c.y), egui::vec2(3.0, 11.0)), 0.0, col);
                                p.rect_filled(egui::Rect::from_center_size(egui::pos2(c.x + 3.0, c.y), egui::vec2(3.0, 11.0)), 0.0, col);
                            }
                            1 => {
                                p.add(egui::Shape::convex_polygon(tri(0.0, 1.0), col, egui::Stroke::NONE));
                            }
                            _ => {
                                p.add(egui::Shape::convex_polygon(tri(-1.0, 1.0), col, egui::Stroke::NONE));
                                p.rect_filled(egui::Rect::from_center_size(egui::pos2(c.x + 5.0, c.y), egui::vec2(2.0, 10.0)), 0.0, col);
                            }
                        }
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                    };
                    if btn(ui, 2, now.playing) {
                        cmd = Some(media::Cmd::Next);
                    }
                    if btn(ui, 1, now.playing) {
                        cmd = Some(media::Cmd::Toggle);
                    }
                    if btn(ui, 0, now.playing) {
                        cmd = Some(media::Cmd::Prev);
                    }
                    let col = if now.playing { pal.text } else { pal.subtext };
                    ui.label(RichText::new(label).color(col)).on_hover_text(format!("{} - {}", now.artist, now.title));
                });
                if let Some(c) = cmd {
                    self.media.send(c);
                }
            }
        }

        // Center: date + time pill.
        if cfg.clock.enabled {
            let now = chrono::Local::now();
            let center_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(260.0, inner.height()));
            let mut center = ui.new_child(
                UiBuilder::new().max_rect(center_rect).layout(Layout::left_to_right(Align::Center).with_main_justify(true)),
            );
            pill(&mut center, pal.surface0, radius, |ui| {
                if !cfg.clock.date_format.is_empty() {
                    ui.label(RichText::new(config::fmt_time(&now, &cfg.clock.date_format)).color(pal.subtext));
                }
                ui.label(RichText::new(config::fmt_time(&now, &cfg.clock.time_format)).color(pal.pink).strong());
            });
        }

        let picked = self.menu.show(&ctx, self.docked_height, &pal, &cfg.theme);
        if let Some(name) = picked {
            if let Err(e) = config::set_theme(name) {
                self.cfg_error = Some(e);
            }
        }
        self.welcome.show(&ctx, self.docked_height, &pal);

        // Hover preview: only exists while the pointer is over a task icon.
        if std::env::var_os("MOO_DEBUG").is_some() {
            let pos = ctx.input(|i| i.pointer.hover_pos());
            let h = hovered.as_ref().map(|(t, _)| t.title.clone());
            if (pos, &h) != (self.dbg_pos, &self.dbg_hover) {
                eprintln!("moo: pointer={pos:?} hovered_task={h:?} ppp={}", ctx.pixels_per_point());
                self.dbg_pos = pos;
                self.dbg_hover = h;
            }
        }
        let screen_w = ctx.input(|i| i.viewport().monitor_size).map(|s| s.x).unwrap_or(1700.0);
        self.preview.update(
            &ctx,
            hovered.as_ref().map(|(t, x)| (t, *x)),
            self.docked_height,
            &pal,
            screen_w,
        );

        // Right-click menus.
        if let Some(action) = self.ctx_menu.show(&ctx, &pal, screen_w) {
            match action {
                popup::Action::Focus(-1) => {
                    if let Some(p) = exe_path() {
                        show_properties(&p);
                    }
                }
                popup::Action::Focus(h) => tasks::focus(h),
                popup::Action::EndProcess(h) => {
                    tasks::end_process(h);
                    self.tasks_at = Instant::now() - Duration::from_secs(1);
                }
                popup::Action::CloseWindow(h) => {
                    tasks::close(h);
                    self.tasks_at = Instant::now() - Duration::from_secs(1);
                }
                popup::Action::TaskManager => open_task_manager(),
                popup::Action::EditConfig => open_config(),
                popup::Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    // `moo --watchdog <pid> <state>`: restore the taskbar after the bar dies.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--watchdog") {
        if let (Some(pid), Some(state)) = (
            args.get(2).and_then(|s| s.parse().ok()),
            args.get(3).and_then(|s| s.parse().ok()),
        ) {
            appbar::run_watchdog(pid, state);
        }
        return Ok(());
    }

    // Safety net: restore the native taskbar even if we panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        appbar::restore_taskbar();
        default_hook(info);
    }));
    appbar::install_ctrl_handler();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_inner_size([800.0, 36.0]),
        ..Default::default()
    };
    let result = eframe::run_native("moo", options, Box::new(|cc| Ok(Box::new(Moo::new(cc)))));
    appbar::restore_taskbar();
    result
}
