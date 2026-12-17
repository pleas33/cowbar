#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod appbar;
mod appvol;
mod startblock;
mod browser;
mod attention;
mod audio;
mod calendar;
mod centertitle;
mod deskpop;
mod config;
mod exitlog;
mod fullscreen;
mod gfx;
mod health;
mod hotkey;
mod media;
mod menu;
mod nametag;
mod net;
mod osd;
mod picker;
mod pins;
mod popup;
mod reminders;
mod sampler;
mod scripts;
mod settings;
mod startup;
mod tasks;
mod theme;
mod tray;
mod update;
mod themes;
mod volume;
mod startguard;
mod volpop;
mod welcome;
mod winx;
mod winstyle;
mod workspaces;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Align, Color32, Layout, RichText, UiBuilder, ViewportBuilder, ViewportId,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;

struct Cowbar {
    /// The bar on the primary monitor (the window eframe created).
    guard: appbar::AppBarGuard,
    /// Bars on the other monitors; `guards[i]` belongs to `mons[i + 1]`.
    guards: Vec<Option<appbar::AppBarGuard>>,
    mons: Vec<appbar::Mon>,
    mons_at: Instant,
    /// Height the bars were docked with; changing `bar.height` needs a restart.
    docked_height: i32,
    loaded: config::Loaded,
    cfg_mtime: Option<SystemTime>,
    cfg_checked: Instant,
    cfg_error: Option<String>,
    applied_font: Option<(String, f32)>,
    tasks: Vec<tasks::Task>,
    /// Each program's icon in color and as a one-color copy (for "theme the icons").
    icons: HashMap<isize, (Option<(egui::TextureHandle, egui::TextureHandle)>, Instant)>,
    /// Pinned apps (Windows' own taskbar pins), re-read every few seconds, with their icons.
    pins: Vec<pins::Pin>,
    pin_icons: HashMap<PathBuf, Option<(egui::TextureHandle, egui::TextureHandle)>>,
    /// Each program's letter for "letters instead of icons".
    letters: HashMap<isize, char>,
    nametag: nametag::NameTag,
    /// The pinned app under the mouse this frame: (name, icon center x in pixels, bar index).
    pin_hover: Option<(String, i32, usize)>,
    winx: winx::WinX,
    pins_at: Instant,
    /// Slow system queries run on their own thread; the UI only reads its latest snapshot.
    sampler: sampler::Sampler,
    snap_gen: u64,
    cpu: f32,
    cpu_mhz: u64,
    /// Recent CPU readings (one every couple of seconds), for the graph style.
    cpu_hist: std::collections::VecDeque<f32>,
    cpu_hist_at: Instant,
    used_gb: f64,
    total_gb: f64,
    vol_val: Option<(u32, bool)>,
    desks: workspaces::Desktops,
    /// The desktop is currently shown (windows hidden by the show-desktop strip).
    desktop_up: bool,
    desktop_toggled_at: Instant,
    /// (desktop being shown, desktop the user right-clicked) while the "Close desktop" menu is up.
    pending_close: Option<(usize, usize)>,
    /// The "+" pop-up listing the virtual desktops.
    deskpop: deskpop::DesktopPopup,
    /// The desktop just clicked, shown as current at once while Windows slides over to it.
    desk_target: Option<(usize, Instant)>,
    menu: menu::Menu,
    media: media::Media,
    scripts: scripts::Scripts,
    welcome: welcome::Welcome,
    ctx_menu: popup::ContextMenu,
    themes: themes::Themes,
    /// Text color the egui style currently overrides with (changes while a theme is previewed).
    styled_text: Color32,
    picker: picker::OutputPicker,
    volpop: volpop::VolumePopup,
    tray_pop: tray::TrayPopup,
    net: net::Net,
    net_pop: net::NetPopup,
    reminders: reminders::Reminders,
    calendar: calendar::CalendarPopup,
    alert: calendar::AlertPopup,
    /// Seconds switched on the bar, until config.toml (written at the same time) says so too.
    /// Clock style switched on the bar (time format, seconds), until config.toml says so too.
    clock_style: Option<(String, bool)>,
    settings: settings::SettingsWindow,
    osd: osd::Osd,
    updater: update::Updater,
    osd_seen: u64,
    /// When the volume was last changed from cowbar (keys, scroll), to ignore stale samples.
    vol_touched: Instant,
    /// An error from the audio worker, shown in the red config pill on the next frame.
    audio_errors: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    preview: popup::Preview,
    /// The task icon under the mouse this frame: (task, icon centre x in physical screen pixels,
    /// monitor index).
    hover: Option<(tasks::Task, i32, usize)>,
    dbg_pos: Option<egui::Pos2>,
    dbg_hover: Option<String>,
    dbg_bar: HashMap<usize, String>,
}

fn mtime() -> Option<SystemTime> {
    std::fs::metadata(config::path())
        .and_then(|m| m.modified())
        .ok()
}

/// Where "Donate" in the right-click menu goes.
const DONATE_URL: &str = "https://github.com/sponsors/pleas33";

fn open_config() {
    let _ = std::process::Command::new("cmd")
        .args(["/c", "start", "", &config::path().to_string_lossy()])
        .spawn();
}

fn open_task_manager() {
    let _ = std::process::Command::new("taskmgr.exe").spawn();
}

fn install_theme_cli(path: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW,
    };
    use windows::core::HSTRING;
    let (msg, err) = match theme::install_file(std::path::Path::new(path)) {
        Ok((id, name)) => {
            // First run: create config.toml so there is a file to switch the theme in.
            if !config::path().exists() {
                let _ = config::load();
            }
            match config::set_theme(&id) {
                Ok(()) => (format!("Installed the theme \"{name}\" and switched to it."), false),
                Err(e) => (
                    format!("Installed the theme \"{name}\", but couldn't switch to it:\n\n{e}"),
                    true,
                ),
            }
        }
        Err(e) => (format!("Couldn't install this theme:\n\n{e}"), true),
    };
    let icon = if err { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        let _ = MessageBoxW(None, &HSTRING::from(msg), &HSTRING::from("cowbar"), MB_OK | icon);
    }
}

fn already_running_box() {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    use windows::core::HSTRING;
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from("cowbar is already running."),
            &HSTRING::from("cowbar"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// Ask before quitting from the menu. The box waits on its own thread, so the bar keeps running.
fn confirm_quit(ctx: &egui::Context) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    use windows::core::w;
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::SeqCst) {
        return; // Already on screen.
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let answer = unsafe {
            MessageBoxW(
                None,
                w!("Are you sure you want to quit cowbar?"),
                w!("Quit cowbar"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
            )
        };
        ASKING.store(false, Ordering::SeqCst);
        if answer == IDYES {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
    });
}

/// Claim cowbar's per-user mutex, which the process then holds until it exits.
fn single_instance() -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    for _ in 0..15 {
        let Ok(h) = (unsafe { CreateMutexW(None, false, windows::core::w!("Local\\cowbar-bar")) }) else {
            // Can't tell: don't stand in the way.
            return true;
        };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            // Deliberately never closed: Windows releases it when cowbar exits.
            return true;
        }
        unsafe {
            let _ = CloseHandle(h);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    false
}

fn read_monitors() -> Vec<appbar::Mon> {
    let m = appbar::monitors();
    if m.is_empty() {
        vec![appbar::Mon::fallback()]
    } else {
        m
    }
}

impl Cowbar {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as *mut _),
            _ => panic!("cowbar: no Win32 window handle"),
        };
        let (loaded, cfg_error) = match config::load() {
            Ok(l) => (l, None),
            Err(e) => (config::fallback(), Some(e)),
        };
        let docked_height = loaded.cfg.bar.height;
        let first_run = loaded.first_run;
        // The Store build is updated by the Store, never by itself.
        let updater = update::Updater::start(cc.egui_ctx.clone(), loaded.cfg.update.check && !cfg!(feature = "store"));
        let mons = read_monitors();
        appbar::set_bottom(loaded.cfg.bar.position == "bottom");
        let side = loaded.cfg.bar.taskbar_side().to_string();
        std::thread::spawn(move || appbar::move_taskbar(&side));
        let mut guard = appbar::AppBarGuard::register(hwnd);
        appbar::take_over_taskbar(hwnd, loaded.cfg.bar.hide_taskbar);
        let primary_h = docked_height;
        guard.place_on(mons[0], primary_h);

        let mut me = Self {
            guard,
            guards: Vec::new(),
            mons,
            mons_at: Instant::now(),
            docked_height,
            loaded,
            // A config that failed to load at startup (caught mid-save, say) is tried again soon:
            // never stuck on the defaults for the whole session.
            cfg_mtime: if cfg_error.is_some() { None } else { mtime() },
            cfg_checked: Instant::now(),
            cfg_error,
            applied_font: None,
            tasks: Vec::new(),
            icons: HashMap::new(),
            pins: pins::list(),
            pin_icons: HashMap::new(),
            letters: HashMap::new(),
            nametag: nametag::NameTag::default(),
            pin_hover: None,
            winx: winx::WinX::default(),
            pins_at: Instant::now() - Duration::from_secs(10),
            sampler: sampler::Sampler::start(cc.egui_ctx.clone()),
            snap_gen: 0,
            cpu: 0.0,
            cpu_mhz: 0,
            cpu_hist: std::collections::VecDeque::new(),
            cpu_hist_at: Instant::now(),
            used_gb: 0.0,
            total_gb: 0.0,
            vol_val: None,
            menu: menu::Menu::default(),
            media: media::Media::start(cc.egui_ctx.clone()),
            scripts: scripts::Scripts::default(),
            welcome: welcome::Welcome { open: first_run },
            ctx_menu: popup::ContextMenu::default(),
            themes: themes::Themes::default(),
            styled_text: Color32::TRANSPARENT,
            picker: picker::OutputPicker::default(),
            volpop: volpop::VolumePopup::default(),
            tray_pop: {
                tray::start(cc.egui_ctx.clone());
                attention::start(cc.egui_ctx.clone());
                tray::TrayPopup::default()
            },
            net: net::Net::start(cc.egui_ctx.clone()),
            net_pop: net::NetPopup::default(),
            reminders: reminders::Reminders::start(),
            calendar: calendar::CalendarPopup::default(),
            alert: calendar::AlertPopup::default(),
            clock_style: None,
            settings: settings::SettingsWindow::default(),
            osd: osd::Osd::default(),
            updater,
            osd_seen: 0,
            vol_touched: Instant::now() - Duration::from_secs(10),
            audio_errors: std::sync::Arc::new(std::sync::Mutex::new(None)),
            preview: popup::Preview::new(),
            hover: None,
            dbg_pos: None,
            dbg_hover: None,
            dbg_bar: HashMap::new(),
            desks: workspaces::Desktops::default(),
            desktop_up: false,
            desktop_toggled_at: Instant::now() - Duration::from_secs(5),
            pending_close: None,
            deskpop: deskpop::DesktopPopup::default(),
            desk_target: None,
        };
        me.scripts.apply(&me.loaded.cfg.custom, &cc.egui_ctx);
        hotkey::configure(
            me.loaded.cfg.launcher.win_space,
            me.loaded.cfg.launcher.block_start,
            me.loaded.cfg.tasks.enabled && me.loaded.cfg.tasks.keys,
            me.loaded.cfg.workspaces.enabled && me.loaded.cfg.workspaces.keys,
        );
        hotkey::set_media_keys(me.loaded.cfg.osd.enabled);
        menu::set_web_search(&me.loaded.cfg.launcher.web_search);
        hotkey::set_win_x(me.loaded.cfg.launcher.win_x);
        menu::set_ai_search(&me.loaded.cfg.launcher.ai_search);
        browser::set_preferred(&me.loaded.cfg.launcher.browser);
        appvol::set_enabled(me.loaded.cfg.volume.keys_media_only);
        hotkey::start(cc.egui_ctx.clone());
        startguard::set_enabled(me.loaded.cfg.launcher.block_start);
        startguard::start();
        theme::refresh_gallery();
        health::register_ui_thread();
        health::start();
        fullscreen::set_enabled(me.loaded.cfg.bar.hide_in_fullscreen);
        fullscreen::start();
        me.apply_style(&cc.egui_ctx);
        me
    }

    /// Hot reload: if the file changed, re-read it.
    fn check_config(&mut self, ctx: &egui::Context) {
        if self.cfg_checked.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.cfg_checked = Instant::now();
        // A newer theme gallery arrived from the site: re-read, in case the theme in use changed.
        static GALLERY_SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let g = theme::gallery_generation();
        if GALLERY_SEEN.swap(g, std::sync::atomic::Ordering::Relaxed) != g {
            self.cfg_mtime = None;
        }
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
                appbar::set_hide(self.loaded.cfg.bar.hide_taskbar);
                let bottom = self.loaded.cfg.bar.position == "bottom";
                if bottom != appbar::is_bottom() {
                    appbar::set_bottom(bottom);
                    self.guard.place_on(self.mons[0], self.docked_height);
                    self.guards.clear();
                }
                // The bar moved, or the taskbar choice changed: put the taskbar where it belongs
                // (nothing happens when it's already there).
                let side = self.loaded.cfg.bar.taskbar_side().to_string();
                std::thread::spawn(move || appbar::move_taskbar(&side));
                fullscreen::set_enabled(self.loaded.cfg.bar.hide_in_fullscreen);
                startguard::set_enabled(self.loaded.cfg.launcher.block_start);
                hotkey::set_media_keys(self.loaded.cfg.osd.enabled);
                menu::set_web_search(&self.loaded.cfg.launcher.web_search);
                hotkey::set_win_x(self.loaded.cfg.launcher.win_x);
                menu::set_ai_search(&self.loaded.cfg.launcher.ai_search);
                browser::set_preferred(&self.loaded.cfg.launcher.browser);
                appvol::set_enabled(self.loaded.cfg.volume.keys_media_only);
                hotkey::configure(
                    self.loaded.cfg.launcher.win_space,
                    self.loaded.cfg.launcher.block_start,
                    self.loaded.cfg.tasks.enabled && self.loaded.cfg.tasks.keys,
                    self.loaded.cfg.workspaces.enabled && self.loaded.cfg.workspaces.keys,
                );
            }
            Err(e) => {
                // Keep the last good settings, and look again shortly (it may have been caught
                // half-written).
                self.cfg_error = Some(e);
                self.cfg_mtime = None;
            }
        }
    }

    /// Notice monitors being plugged in, removed or rearranged, and re-dock.
    fn refresh_monitors(&mut self) {
        if self.mons_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.mons_at = Instant::now();
        let fresh = read_monitors();
        if fresh != self.mons {
            self.mons = fresh;
            self.guard.place_on(self.mons[0], self.docked_height);
            // Dropping the guards releases their space; the windows re-register next frame.
            self.guards.clear();
        }
    }

    /// Register and place the bar window for monitor `idx` (1 and up) once it exists.
    fn dock_secondary(&mut self, idx: usize, title: &str) {
        let mon = self.mons[idx];
        let bar_h = self.bar_h_px(mon);
        if self.guards.len() < idx {
            self.guards.resize_with(idx, || None);
        }
        match &mut self.guards[idx - 1] {
            Some(g) => g.ensure_position(),
            slot @ None => {
                if let Some(h) = appbar::find_window(title) {
                    let mut g = appbar::AppBarGuard::register(h);
                    g.place_on(mon, bar_h);
                    *slot = Some(g);
                }
            }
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
            // Cascadia Mono, the default, ships with Windows 11 but not Windows 10: there, the
            // default quietly becomes Consolas (on every Windows) instead of an error pill.
            let read = std::fs::read(&path).or_else(|e| {
                if cfg.bar.font.eq_ignore_ascii_case("CascadiaMono.ttf") {
                    std::fs::read(r"C:\Windows\Fonts\consola.ttf")
                } else {
                    Err(e)
                }
            });
            match read {
                Ok(bytes) => {
                    fonts.font_data.insert(
                        "user".into(),
                        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
                    );
                    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts
                            .families
                            .entry(fam)
                            .or_default()
                            .insert(0, "user".into());
                    }
                }
                Err(_) => {
                    self.cfg_error =
                        Some(format!("font not found: {path} (using the default font)"));
                }
            }
            // Windows' own icon font (power and other symbols, the same ones Windows draws):
            // Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on Windows 10.
            if let Some(bytes) = [r"C:\Windows\Fonts\SegoeIcons.ttf", r"C:\Windows\Fonts\segmdl2.ttf"]
                .iter()
                .find_map(|p| std::fs::read(p).ok())
            {
                fonts.font_data.insert("icons".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                fonts.families.insert(egui::FontFamily::Name("icons".into()), vec!["icons".into()]);
            }
            ctx.set_fonts(fonts);
            self.applied_font = Some(want);
        }
        let text = self.loaded.pal.text;
        self.styled_text = text;
        let size = self.loaded.cfg.bar.font_size;
        ctx.all_styles_mut(|style| {
            style.visuals.override_text_color = Some(text);
            style.spacing.item_spacing = egui::vec2(4.0, 0.0);
            // A bar is all icons and small pills, so hover labels should appear at once rather than
            // after egui's usual pause.
            style.interaction.tooltip_delay = 0.05;
            for f in style.text_styles.values_mut() {
                f.size = size;
            }
        });
    }

    /// Adopt the sampler's newest snapshot.
    fn adopt_snapshot(&mut self, ctx: &egui::Context) {
        if self
            .sampler
            .generation
            .load(std::sync::atomic::Ordering::SeqCst)
            == self.snap_gen
        {
            return;
        }
        let mut snap = self.sampler.take();
        self.snap_gen = self
            .sampler
            .generation
            .load(std::sync::atomic::Ordering::SeqCst);
        self.tasks = std::mem::take(&mut snap.tasks);
        self.desks = snap.desks;
        // Right after a volume change, the sample can be from just before it: keep ours.
        if self.vol_touched.elapsed() > Duration::from_millis(700) {
            self.vol_val = snap.vol;
        }
        self.cpu = snap.cpu;
        self.cpu_mhz = snap.cpu_mhz;
        if self.cpu_hist_at.elapsed() >= Duration::from_millis(1900) {
            self.cpu_hist_at = Instant::now();
            self.cpu_hist.push_back(snap.cpu);
            while self.cpu_hist.len() > 8 {
                self.cpu_hist.pop_front();
            }
        }
        self.used_gb = snap.used_gb;
        self.total_gb = snap.total_gb;
        // Our own click just toggled show-desktop; for a moment Windows still reports the old
        // state.
        if self.desktop_toggled_at.elapsed() > Duration::from_millis(900) {
            self.desktop_up = snap.desktop_up;
        }
        self.icons
            .retain(|h, _| self.tasks.iter().any(|t| t.hwnd == *h));
        self.letters
            .retain(|h, _| self.tasks.iter().any(|t| t.hwnd == *h));
        for (h, img) in snap.new_icons {
            let tex = img.map(|img| icon_textures(ctx, &format!("icon-{h}"), &img));
            self.icons.insert(h, (tex, Instant::now()));
        }
    }

    /// Re-read the pinned apps (someone may have pinned or unpinned one anywhere in Windows) and
    /// load the icons of any new pins.
    fn refresh_pins(&mut self, ctx: &egui::Context) {
        if self.pins_at.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.pins_at = Instant::now();
        let fresh = pins::list();
        // Load icons for any pin that has none yet, also for the pins read at startup (which the
        // "list changed" check below would otherwise skip forever).
        let missing = self.pins.iter().any(|p| !self.pin_icons.contains_key(&p.lnk));
        if fresh == self.pins && !missing {
            return;
        }
        self.pins = fresh;
        self.pin_icons
            .retain(|lnk, _| self.pins.iter().any(|p| &p.lnk == lnk));
        for pin in &self.pins {
            if self.pin_icons.contains_key(&pin.lnk) {
                continue;
            }
            let tex = pins::icon(pin)
                .map(|img| icon_textures(ctx, &format!("pin-{}", pin.lnk.display()), &img));
            self.pin_icons.insert(pin.lnk.clone(), tex);
        }
    }

    /// Volume and media keys: apply media commands, and show the pop-up.
    fn osd_frame(&mut self, ctx: &egui::Context, pal: &theme::Palette) {
        let mon = self.mons[appbar::monitor_index_at_cursor(&self.mons)];
        let y = mon.top + self.bar_h_px(mon) + (8.0 * mon.scale) as i32;
        let ev = hotkey::VOLUME_EVENT.load(std::sync::atomic::Ordering::SeqCst);
        if ev != self.osd_seen {
            self.osd_seen = ev;
            if let Some((pct, muted)) = hotkey::VOLUME_NOW.lock().ok().and_then(|v| *v) {
                let app = hotkey::VOLUME_APP_NAME.lock().ok().and_then(|a| a.clone());
                // The volume pill shows the main volume: only an app-less change moves it.
                if app.is_none() {
                    self.vol_val = Some((pct, muted));
                    self.vol_touched = Instant::now();
                }
                self.osd.show_now(osd::Show::Volume { pct, muted, app }, mon, y);
            }
        }
        if let Some(k) = hotkey::take_media_cmd() {
            // Media keys control the main monitor's player.
            let now = self.media.now(0);
            let (cmd, icon) = match k {
                hotkey::VK_MEDIA_NEXT => (media::Cmd::Next, osd::MediaIcon::Next),
                hotkey::VK_MEDIA_PREV => (media::Cmd::Prev, osd::MediaIcon::Prev),
                _ => (
                    media::Cmd::Toggle,
                    // Shows what it is about to become.
                    if now.as_ref().is_some_and(|n| n.playing) {
                        osd::MediaIcon::Pause
                    } else {
                        osd::MediaIcon::Play
                    },
                ),
            };
            self.media.send(0, cmd);
            let text = match &now {
                Some(n) if n.artist.is_empty() => n.title.clone(),
                Some(n) => format!("{} - {}", n.artist, n.title),
                None => "nothing playing".into(),
            };
            self.osd.show_now(osd::Show::Media { icon, text }, mon, y);
        }
        self.osd.draw(ctx, pal);
    }

    /// Bar height in physical pixels on `mon`.
    fn bar_h_px(&self, mon: appbar::Mon) -> i32 {
        let base = self.mons.first().map_or(1.0, |m| m.scale).max(0.5);
        ((self.docked_height as f32 / base) * mon.scale)
            .round()
            .max(16.0) as i32
    }

    /// Open the output picker with its right edge at `right_px`, `y_px` (physical screen pixels).
    fn open_picker(&mut self, right_px: i32, y_px: i32, mon: appbar::Mon) {
        self.picker.open_at(right_px, y_px, mon);
    }

    /// Draw one bar.
    fn draw_bar(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        pal: theme::Palette,
        cfg: &config::Config,
    ) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let mon = self.mons[idx.min(self.mons.len() - 1)];
        // This bar's window sits at the monitor's top-left, so a local point maps to a physical
        // screen pixel by scaling with this window's own pixels-per-point.
        let to_px = move |x: f32| mon.left + (x * ppp).round() as i32;
        let radius = cfg.bar.radius;
        if std::env::var_os("COWBAR_DEBUG").is_some() {
            use std::sync::atomic::{AtomicU32, Ordering};
            static SEEN: AtomicU32 = AtomicU32::new(0);
            let bit = 1u32 << idx.min(31);
            if SEEN.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                let native = ctx.input(|i| i.viewport().native_pixels_per_point);
                eprintln!(
                    "cowbar: bar {idx}: ppp={ppp} native_ppp={native:?} ui_rect={:?} mon={mon:?}",
                    ui.max_rect()
                );
            }
        }

        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, pal.base);
        if cfg.bar.border {
            ui.painter().line_segment(
                [
                    rect.left_bottom() - egui::vec2(0.0, 1.0),
                    rect.right_bottom() - egui::vec2(0.0, 1.0),
                ],
                egui::Stroke::new(1.0, pal.surface1),
            );
        }

        let inner = rect.shrink2(egui::vec2(4.0, 3.0));
        let popup_y = mon.top + self.bar_h_px(mon) + (2.0 * mon.scale) as i32;

        // Right-click on empty bar space: a menu with Task Manager first.
        let bg = ui.interact(rect, ui.scope_id().with("bar-bg"), egui::Sense::click());
        if bg.secondary_clicked()
            && let Some(p) = bg.interact_pointer_pos()
        {
            self.ctx_menu.open_at(
                to_px(p.x),
                popup_y,
                mon,
                vec![
                    ("Task Manager", popup::Action::TaskManager),
                    ("Settings...", popup::Action::Settings),
                    ("Quit cowbar", popup::Action::Quit),
                ],
            );
        }

        // Left: launcher button + open programs (icons only).
        let clock_now = chrono::Local::now();
        let from_cfg = (cfg.clock.time_format.clone(), cfg.clock.seconds);
        if self.clock_style.as_ref() == Some(&from_cfg) {
            self.clock_style = None;
        }
        let (time_fmt, seconds) = self.clock_style.clone().unwrap_or(from_cfg);
        let clock = ClockLayout::measure(ui, cfg, &clock_now, &time_fmt, seconds);
        let clock_half = if cfg.clock.enabled { clock.pill_w / 2.0 } else { 130.0 };
        let center_left = rect.center().x - clock_half - 12.0;
        let (ws_slot, ws_gap) = (26.0_f32, 4.0_f32);
        let ws_w = if cfg.workspaces.enabled {
            (self.desks.count + 1) as f32 * (ws_slot + ws_gap) + 8.0
        } else {
            0.0
        };
        let left_rect =
            egui::Rect::from_min_max(inner.min, egui::pos2(center_left - ws_w, inner.max.y));
        let mut left = ui.new_child(
            UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.set_clip_rect(left_rect);
        let brand = pill(&mut left, pal.accent, radius, |ui| {
            ui.label(RichText::new(&cfg.launcher.label).color(pal.base).strong());
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
        if brand.clicked() {
            self.menu.mon = mon;
            self.menu.toggle();
        }
        if brand.secondary_clicked()
            && let Some(p) = brand.interact_pointer_pos() {
                self.ctx_menu.open_at(
                    to_px(p.x),
                    popup_y,
                    mon,
                    vec![
                        ("Task Manager", popup::Action::TaskManager),
                        ("Settings...", popup::Action::Settings),
                        ("Quit cowbar", popup::Action::Quit),
                    ],
                );
            }
        left.add_space(6.0);

        let icon_size = cfg.tasks.icon_size;
        let slot = egui::vec2(icon_size + 12.0, (icon_size + 8.0).min(inner.height()));
        // Pins are launchers, not windows: a tighter slot so a row of them costs little space.
        let pin_slot = egui::vec2(icon_size + 4.0, slot.y);

        // Pinned apps: their own strip, XP quick-launch style, ending in a thin divider.
        let running_exes: Vec<(String, isize)> = self
            .tasks
            .iter()
            .filter_map(|t| tasks::exe_path(t.hwnd).map(|e| (e.to_lowercase(), t.hwnd)))
            .collect();
        let mut launch: Option<usize> = None;
        if cfg.tasks.enabled && !self.pins.is_empty() {
            for (i, pin) in self.pins.iter().enumerate() {
                let (rect, resp) = left.allocate_exact_size(pin_slot, egui::Sense::click());
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = left.painter();
                // The hover box fades in and out (a quick 0.12 s) instead of snapping.
                let fade = left.ctx().animate_bool_with_time(resp.id.with("pin-hover"), resp.hovered(), 0.12);
                if fade > 0.0 {
                    p.rect_filled(rect, radius, pal.surface0.gamma_multiply(0.6 * fade));
                }
                if resp.hovered() {
                    if !self.ctx_menu.open {
                        self.pin_hover = Some((pin.name.clone(), to_px(rect.center().x), idx));
                    }
                }
                let icon_rect = egui::Rect::from_center_size(
                    rect.center() - egui::vec2(0.0, 1.0),
                    egui::vec2(icon_size, icon_size),
                );
                let icon = if cfg.tasks.letters { None } else { self.pin_icons.get(&pin.lnk) };
                match icon {
                    _ if cfg.tasks.letters => {
                        let letter = pin.name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?');
                        letter_tile(p, icon_rect, &letter.to_uppercase().to_string(), pal.icons);
                    }
                    Some(Some((color, mono))) => {
                        let (tex, tint) = if cfg.tasks.theme_icons {
                            (mono, pal.icons)
                        } else {
                            (color, Color32::WHITE)
                        };
                        p.image(
                            tex.id(),
                            icon_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            tint,
                        );
                    }
                    _ => {
                        let initial =
                            pin.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                        p.text(
                            icon_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(13.0),
                            pal.accent,
                        );
                    }
                }
                if resp.clicked() {
                    launch = Some(i);
                }
                if resp.secondary_clicked() {
                    // Running and the app supports it: New tab / New window like a running
                    // app's menu; otherwise just start another copy.
                    // The File Explorer pin is a shell link with no exe target: match it to
                    // explorer.exe so open Explorer windows count.
                    let pin_exe = pin.exe.clone().or_else(|| {
                        pin.name.eq_ignore_ascii_case("File Explorer").then(|| {
                            let win = std::env::var("WINDIR").unwrap_or("C:\\Windows".into());
                            format!("{win}\\explorer.exe").to_lowercase()
                        })
                    });
                    let running = pin_exe.as_ref().and_then(|e| {
                        running_exes.iter().find(|(r, _)| r == e).map(|(_, h)| *h)
                    });
                    let mut items = Vec::new();
                    let tab = running.filter(|h| tasks::has_new_tab(*h));
                    if let Some(h) = tab {
                        items.push(("New tab", popup::Action::NewTab(h)));
                    }
                    // New window always: through the running app where it supports that,
                    // otherwise by starting the pin again.
                    match running.filter(|h| tasks::new_window_target(*h).is_some()) {
                        Some(h) => items.push(("New window", popup::Action::NewWindow(h))),
                        None => items.push(("New window", popup::Action::OpenPin(i))),
                    }
                    items.push(("Unpin from bar", popup::Action::Unpin(i)));
                    self.ctx_menu.open_at(
                        to_px(rect.left()),
                        popup_y,
                        mon,
                        items,
                    );
                }
            }
            // Divider between pinned and running apps.
            let (div, _) = left.allocate_exact_size(egui::vec2(9.0, pin_slot.y), egui::Sense::hover());
            left.painter().line_segment(
                [
                    egui::pos2(div.center().x, div.top() + 4.0),
                    egui::pos2(div.center().x, div.bottom() - 4.0),
                ],
                egui::Stroke::new(1.0, pal.surface1),
            );
        }
        if let Some(i) = launch
            && let Some(pin) = self.pins.get(i)
        {
            // Already running: bring it forward, like a taskbar pin does.
            let open = pin
                .exe
                .as_ref()
                .and_then(|e| running_exes.iter().find(|(r, _)| r == e).map(|(_, h)| *h));
            match open {
                Some(h) => tasks::focus(h),
                None => pins::launch(pin),
            }
            self.sampler.poke();
        }

        let mut clicked: Option<tasks::Task> = None;
        if cfg.tasks.enabled {
            for t in &self.tasks {
                let (rect, resp) = left.allocate_exact_size(slot, egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() && !self.ctx_menu.open {
                    self.hover = Some((t.clone(), to_px(rect.center().x), idx));
                }
                if resp.secondary_clicked() {
                    // Themes first; the destructive ones last, Close window at the very bottom.
                    let mut items = vec![
                        ("Themes...", popup::Action::Themes),
                        ("Switch to", popup::Action::Focus(t.hwnd)),
                    ];
                    // Only where another window makes sense (not Spotify, Discord, games...).
                    if tasks::has_new_tab(t.hwnd) {
                        items.push(("New tab", popup::Action::NewTab(t.hwnd)));
                    }
                    if tasks::new_window_target(t.hwnd).is_some() {
                        items.push(("New window", popup::Action::NewWindow(t.hwnd)));
                    }
                    items.extend([
                        ("Pin to bar", popup::Action::Pin(t.hwnd)),
                        ("End process", popup::Action::EndProcess(t.hwnd)),
                        ("Close window", popup::Action::CloseWindow(t.hwnd)),
                    ]);
                    self.ctx_menu.open_at(to_px(rect.left()), popup_y, mon, items);
                }
                let p = left.painter();
                // Wants attention (a message in Discord, ...): a highlight until it's opened.
                if t.focused {
                    attention::seen(t.hwnd);
                }
                let wants = cfg.tasks.attention && !t.focused && attention::wants(t.hwnd);
                if wants {
                    // A soft glow behind the icon (the bar under it is drawn below).
                    p.rect_filled(rect.shrink(1.0), radius, pal.attention.gamma_multiply(0.26));
                } else if t.focused {
                    p.rect_filled(rect, radius, pal.surface0);
                } else if resp.hovered() {
                    p.rect_filled(rect, radius, pal.surface0.gamma_multiply(0.6));
                }
                let icon_rect = egui::Rect::from_center_size(
                    rect.center() - egui::vec2(0.0, 1.0),
                    egui::vec2(icon_size, icon_size),
                );
                let icon = if cfg.tasks.letters { None } else { self.icons.get(&t.hwnd) };
                match icon {
                    _ if cfg.tasks.letters => {
                        // Letters instead of icons: the program's first letter on a small tile.
                        let letter = self
                            .letters
                            .entry(t.hwnd)
                            .or_insert_with(|| app_letter(t.hwnd, &t.title))
                            .to_string();
                        let col = if wants { pal.attention } else if t.focused { pal.accent } else { pal.icons };
                        letter_tile(p, icon_rect, &letter, col);
                    }
                    Some((Some((color, mono)), _)) => {
                        // "Theme the icons": the one-color copy in the theme's text color, the
                        // app in front in the accent color.
                        let (tex, tint) = if cfg.tasks.theme_icons && !(t.focused && cfg.tasks.front_in_color) {
                            (mono, if wants { pal.attention } else if t.focused { pal.accent } else { pal.icons })
                        } else if t.focused || resp.hovered() {
                            (color, Color32::WHITE)
                        } else {
                            (color, Color32::from_gray(215))
                        };
                        p.image(
                            tex.id(),
                            icon_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            tint,
                        );
                    }
                    _ => {
                        let initial = t
                            .title
                            .chars()
                            .next()
                            .unwrap_or('?')
                            .to_uppercase()
                            .to_string();
                        p.text(
                            icon_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(13.0),
                            pal.accent,
                        );
                    }
                }
                if t.focused {
                    // The bar under the app in front (attention is the highlight alone, so the two
                    // never look alike).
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
            self.sampler.poke();
        }

        // Right: laid out right-to-left, so the first item added is the rightmost.
        let strip_w = 18.0_f32;
        // The right side starts one pill gap (4 px, like between the other pills) after the clock's
        // measured edge, and nothing is drawn left of that: a long song title shrinks and scrolls
        // instead of running into the clock.
        let right_rect = egui::Rect::from_min_max(
            egui::pos2(rect.center().x + clock_half + 4.0, inner.min.y),
            egui::pos2(inner.max.x - strip_w - 2.0, inner.max.y),
        );
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(right_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        right.set_clip_rect(right_rect.intersect(right.clip_rect()));
        // Tight spacing on the right so the media player gets the room.
        right.spacing_mut().item_spacing.x = 4.0;

        // Show desktop: a strip at the far top-right corner, like the thin button at the right end
        // of the Windows taskbar.
        let strip =
            egui::Rect::from_min_max(egui::pos2(rect.max.x - strip_w, rect.min.y), rect.max);
        let strip_id = ui.scope_id().with(("show-desktop", idx));
        let strip_resp = ui
            .interact(strip, strip_id, egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hot = ctx.animate_bool_with_time(strip_id.with("hover"), strip_resp.hovered(), 0.14);
        let lit = ctx.animate_bool_with_time(strip_id.with("lit"), self.desktop_up, 0.2);
        // Divider: always there, so the strip can be found.
        ui.painter().line_segment(
            [
                strip.left_top() + egui::vec2(0.0, 6.0),
                strip.left_bottom() - egui::vec2(0.0, 7.0),
            ],
            egui::Stroke::new(1.0, pal.surface1.gamma_multiply(0.55 + 0.45 * hot)),
        );
        if hot > 0.0 {
            ui.painter()
                .rect_filled(strip, 0.0, pal.surface0.gamma_multiply(0.85 * hot));
        }
        if lit > 0.0 {
            // A little "windows hidden" marker: a slim accent bar down the strip's centre.
            let bar = egui::Rect::from_center_size(
                strip.center(),
                egui::vec2(4.0, strip.height() - 12.0),
            );
            ui.painter()
                .rect_filled(bar, 2.0, pal.accent.gamma_multiply(lit));
        } else if hot > 0.0 {
            // On hover, a faint outline of a window hints at what the strip does.
            let w = egui::Rect::from_center_size(strip.center(), egui::vec2(8.0, 10.0));
            ui.painter().rect_stroke(
                w,
                1.0,
                egui::Stroke::new(1.0, pal.subtext.gamma_multiply(hot)),
                egui::StrokeKind::Inside,
            );
        }
        if std::env::var_os("COWBAR_DEBUG").is_some() {
            let (hov, clk, down) = (
                strip_resp.hovered(),
                strip_resp.clicked(),
                ctx.input(|i| i.pointer.primary_down()),
            );
            let line = format!("bar {idx}: hovered={hov} clicked={clk} primary_down={down}");
            if clk || (hov && self.dbg_bar.get(&(idx + 100)) != Some(&line)) {
                eprintln!("cowbar: strip {line}");
                self.dbg_bar.insert(idx + 100, line);
            }
        }
        if strip_resp.clicked() && self.desktop_toggled_at.elapsed() > Duration::from_millis(450) {
            // A second click inside 450 ms would toggle straight back, so it is ignored.
            self.desktop_toggled_at = Instant::now();
            self.desktop_up = !self.desktop_up;
            if std::env::var_os("COWBAR_DEBUG").is_some() {
                eprintln!("cowbar: strip click accepted, sending Win+D");
            }
            std::thread::spawn(workspaces::toggle_show_desktop);
        }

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

        // A newer cowbar is out: the update pill, at the far right.
        let (avail, ustate) = self.updater.status();
        if let Some(rel) = avail {
            let (txt, bg, fg, tip) = match &ustate {
                update::State::Downloading => ("updating...".to_string(), pal.surface0, pal.accent, "downloading the update".to_string()),
                update::State::Installing => ("updating...".to_string(), pal.surface0, pal.accent, "installing - cowbar restarts in a moment".to_string()),
                update::State::Failed(e) => ("update failed".to_string(), pal.red, pal.base, e.clone()),
                update::State::Idle => (format!("update {}", rel.version), pal.accent, pal.base, format!("cowbar {} is out - click to update", rel.version)),
            };
            let r = pill(&mut right, bg, radius, |ui| {
                ui.label(RichText::new(txt).color(fg).strong());
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
            // Only a failure explains itself on hover.
            let r = if matches!(ustate, update::State::Failed(_)) { r.on_hover_text(tip) } else { r };
            if r.clicked() {
                self.updater.go(&ctx);
            }
        }

        // Tray: a small arrow that drops down the box of tray icons, like "Show hidden icons".
        {
            let open = self.tray_pop.open;
            let r = pill(&mut right, pal.surface0, radius, |ui| {
                let (rc, _) = ui.allocate_exact_size(egui::vec2(12.0, ui.text_style_height(&egui::TextStyle::Body)), egui::Sense::hover());
                let c = rc.center();
                let col = if open { pal.accent } else { pal.subtext };
                // Points down when closed (the box opens below), up when open.
                let (a, b) = if open { (2.5, -2.5) } else { (-2.5, 2.5) };
                ui.painter().add(egui::Shape::line(
                    vec![
                        egui::pos2(c.x - 4.0, c.y + a),
                        egui::pos2(c.x, c.y + b),
                        egui::pos2(c.x + 4.0, c.y + a),
                    ],
                    egui::Stroke::new(1.6, col),
                ));
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                self.tray_pop.toggle_at(to_px(r.rect.right()), popup_y, mon);
            }
        }

        let ns = self.net.get();
        if cfg.battery.enabled
            && let Some(b) = &ns.battery
        {
            let col = if b.charging || b.plugged {
                pal.green
            } else if b.pct <= 15 {
                pal.red
            } else if b.pct <= 30 {
                pal.yellow
            } else {
                pal.green
            };
            pill(&mut right, pal.surface0, radius, |ui| {
                ui.label(RichText::new(net::battery_text(b)).color(col));
            });
        }
        if cfg.network.enabled {
            let (txt, level) = net::summary(&ns);
            let (bg, fg) = match level {
                0 => (pal.surface0, pal.lavender),
                1 => (pal.surface0, pal.yellow),
                _ => (pal.red, pal.base),
            };
            let r = pill(&mut right, bg, radius, |ui| {
                ui.label(RichText::new(txt).color(fg));
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                self.net_pop.toggle_at(to_px(r.rect.right()), popup_y, mon);
            }
        }

        if cfg.ram.enabled {
            let used = self.used_gb;
            let total = self.total_gb;
            let pct = if total > 0.0 { used / total * 100.0 } else { 0.0 };
            // Fixed widths (monospace) so the pill doesn't change size as the numbers do.
            let txt = match cfg.ram.style.as_str() {
                "plain" => format!("{used:>4.1}/{total:.0}G"),
                "percent" => format!("RAM {pct:>3.0}%"),
                "bare" => format!("{pct:>3.0}%"),
                _ => format!("RAM {used:>4.1}/{total:.0}G"),
            };
            let r = pill(&mut right, pal.surface0, radius, |ui| {
                ui.label(RichText::new(txt).color(pal.yellow));
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                // Next look; saved to the config so it sticks.
                let styles = config::RAM_STYLES;
                let cur = styles.iter().position(|s| *s == cfg.ram.style).unwrap_or(0);
                let next = styles[(cur + 1) % styles.len()];
                self.loaded.cfg.ram.style = next.to_string();
                if let Err(e) = config::set_key("ram", "style", &format!("\"{next}\"")) {
                    self.cfg_error = Some(e);
                }
            }
        }
        if cfg.cpu.enabled {
            let cpu = self.cpu;
            // Fixed widths (monospace) so the pill doesn't change size as the numbers do.
            let txt = match cfg.cpu.style.as_str() {
                "bare" => format!("{cpu:>3.0}%"),
                "speed" if self.cpu_mhz > 0 => {
                    format!("CPU {cpu:>3.0}% {:.1}G", self.cpu_mhz as f64 / 1000.0)
                }
                "graph" => format!("CPU {} {cpu:>3.0}%", spark(&self.cpu_hist, 8)),
                _ => format!("CPU {cpu:>3.0}%"),
            };
            let r = pill(&mut right, pal.surface0, radius, |ui| {
                ui.label(RichText::new(txt).color(pal.green));
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                // Next look, like the memory pill; saved so it sticks.
                let styles = config::CPU_STYLES;
                let cur = styles.iter().position(|s| *s == cfg.cpu.style).unwrap_or(0);
                let next = styles[(cur + 1) % styles.len()];
                self.loaded.cfg.cpu.style = next.to_string();
                if let Err(e) = config::set_key("cpu", "style", &format!("\"{next}\"")) {
                    self.cfg_error = Some(e);
                }
            }
        }
        if cfg.volume.enabled
            && let Some((pct, muted)) = self.vol_val {
                let r = pill(&mut right, pal.surface0, radius, |ui| {
                    let (txt, col) = if muted {
                        ("VOL muted".to_string(), pal.red)
                    } else {
                        (format!("VOL {pct:>3}%"), pal.teal)
                    };
                    ui.label(RichText::new(txt).color(col));
                })
                .response
                .interact(egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    // One wheel notch is ~50 points of scroll: 2% per notch, 1% minimum.
                    let dy = ui.input(|i| i.smooth_scroll_delta.y);
                    if dy.abs() > 0.5 {
                        let step = ((dy / 50.0 * 2.0).round() as i32).clamp(-10, 10);
                        let step = if step == 0 { dy.signum() as i32 } else { step };
                        volume::nudge(step);
                        if let Some((p, _)) = self.vol_val.as_mut() {
                            *p = (*p as i32 + step).clamp(0, 100) as u32;
                        }
                        self.vol_touched = Instant::now();
                        self.sampler.poke();
                    }
                }
                if r.middle_clicked() {
                    volume::toggle_mute();
                    self.sampler.poke();
                }
                if r.clicked() {
                    self.picker.open = false;
                    self.volpop.open_at(to_px(r.rect.right()), popup_y, mon);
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
            let tip = if out.tooltip.is_empty() {
                name.clone()
            } else {
                format!("{name}\n{}", out.tooltip)
            };
            r = r.on_hover_text(tip);
            if r.clicked()
                && let Some(cmd) = &c.on_click {
                    scripts::fire(cmd);
                }
        }

        // A fixed gap between the media player and the pills to its right.
        right.add_space(12.0);

        // Media pill: "artist - title", prev / play-pause / next, and an arrow that opens the audio
        // output picker.
        if cfg.media.enabled
            && let Some(now) = self.media.now(idx) {
                let label = if now.artist.is_empty() {
                    now.title.clone()
                } else {
                    format!("{} - {}", now.artist, now.title)
                };
                let mut cmd: Option<media::Cmd> = None;
                let mut arrow_right: Option<f32> = None;
                pill(&mut right, pal.surface0, radius, |ui| {
                    // right_to_left parent: add in reverse visual order.
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // Output arrow, the rightmost item.
                    let (arc, aresp) =
                        ui.allocate_exact_size(egui::vec2(14.0, ui.text_style_height(&egui::TextStyle::Body)), egui::Sense::click());
                    let acol = if aresp.hovered() {
                        pal.pink
                    } else {
                        pal.subtext
                    };
                    let c = arc.center();
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![
                            egui::pos2(c.x - 4.0, c.y - 2.0),
                            egui::pos2(c.x + 4.0, c.y - 2.0),
                            egui::pos2(c.x, c.y + 3.0),
                        ],
                        acol,
                        egui::Stroke::NONE,
                    ));
                    if aresp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        arrow_right = Some(arc.right());
                    }

                    let btn = |ui: &mut egui::Ui, kind: u8, playing: bool| -> bool {
                        let (rc, resp) =
                            ui.allocate_exact_size(egui::vec2(16.0, ui.text_style_height(&egui::TextStyle::Body)), egui::Sense::click());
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
                                p.add(egui::Shape::convex_polygon(
                                    tri(1.0, -1.0),
                                    col,
                                    egui::Stroke::NONE,
                                ));
                                p.rect_filled(
                                    egui::Rect::from_center_size(
                                        egui::pos2(c.x - 5.0, c.y),
                                        egui::vec2(2.0, 10.0),
                                    ),
                                    0.0,
                                    col,
                                );
                            }
                            1 if playing => {
                                p.rect_filled(
                                    egui::Rect::from_center_size(
                                        egui::pos2(c.x - 3.0, c.y),
                                        egui::vec2(3.0, 10.0),
                                    ),
                                    0.0,
                                    col,
                                );
                                p.rect_filled(
                                    egui::Rect::from_center_size(
                                        egui::pos2(c.x + 3.0, c.y),
                                        egui::vec2(3.0, 10.0),
                                    ),
                                    0.0,
                                    col,
                                );
                            }
                            1 => {
                                p.add(egui::Shape::convex_polygon(
                                    tri(1.0, 1.0),
                                    col,
                                    egui::Stroke::NONE,
                                ));
                            }
                            _ => {
                                p.add(egui::Shape::convex_polygon(
                                    tri(-1.0, 1.0),
                                    col,
                                    egui::Stroke::NONE,
                                ));
                                p.rect_filled(
                                    egui::Rect::from_center_size(
                                        egui::pos2(c.x + 5.0, c.y),
                                        egui::vec2(2.0, 10.0),
                                    ),
                                    0.0,
                                    col,
                                );
                            }
                        }
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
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
                    let r = marquee(ui, &label, cfg.media.max_chars, col, cfg.bar.font_size);
                    // No tooltip: it covered the whole player.
                    let multi = now.sources > 1;
                    if multi && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        cmd = Some(media::Cmd::Source);
                    }
                });
                if let Some(c) = cmd {
                    self.media.send(idx, c);
                }
                if let Some(x) = arrow_right {
                    self.open_picker(to_px(x), popup_y, mon);
                }
            }

        // Desktops: "1 2 +" just left of the clock.
        if cfg.workspaces.enabled {
            let ws_rect = egui::Rect::from_min_max(
                egui::pos2(center_left - ws_w, inner.min.y),
                egui::pos2(center_left, inner.max.y),
            );
            let mut ws = ui.new_child(
                UiBuilder::new()
                    .max_rect(ws_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            ws.spacing_mut().item_spacing.x = ws_gap;
            let mut d = self.desks;
            // A desktop just clicked shows as current straight away (Windows takes a moment).
            if let Some((t, at)) = self.desk_target {
                if d.current == t || at.elapsed() > Duration::from_millis(2500) || t >= d.count {
                    self.desk_target = None;
                } else {
                    d.current = t;
                    ws.ctx().request_repaint_after(Duration::from_millis(100));
                }
            }
            for i in 0..d.count {
                let (rc, resp) =
                    ws.allocate_exact_size(egui::vec2(ws_slot, 22.0), egui::Sense::click());
                let current = i == d.current;
                let fill = if current {
                    pal.accent
                } else if resp.hovered() {
                    pal.surface1
                } else {
                    pal.surface0
                };
                ws.painter().rect_filled(rc, radius, fill);
                ws.painter().text(
                    rc.center(),
                    egui::Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    egui::FontId::monospace(cfg.bar.font_size),
                    if current { pal.base } else { pal.subtext },
                );
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() && !current {
                    let from = self.desks.current;
                    self.desk_target = Some((i, Instant::now()));
                    std::thread::spawn(move || workspaces::switch(from, i));
                    self.sampler.poke();
                }
                if resp.secondary_clicked() && d.count > 1 && i > 0 {
                    // Closing acts on the desktop being shown, so the action switches there first.
                    self.pending_close = Some((d.current, i));
                    self.ctx_menu.open_at(
                        to_px(rc.left()),
                        popup_y,
                        mon,
                        vec![("Close desktop", popup::Action::CloseDesktop)],
                    );
                }
            }
            let (rc, resp) =
                ws.allocate_exact_size(egui::vec2(ws_slot, 22.0), egui::Sense::click());
            let fill = if resp.hovered() {
                pal.surface1
            } else {
                pal.surface0
            };
            ws.painter().rect_filled(rc, radius, fill);
            ws.painter().text(
                rc.center(),
                egui::Align2::CENTER_CENTER,
                "+",
                egui::FontId::monospace(cfg.bar.font_size),
                pal.green,
            );
            let resp = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("desktops (right-click: new desktop)");
            if resp.clicked() {
                // The desktops pop-up, under (or above) the "+".
                self.deskpop.toggle_at(to_px(rc.left()), popup_y, mon, d.count);
            }
            if resp.secondary_clicked() {
                std::thread::spawn(workspaces::add);
                self.sampler.poke();
            }
        }

        // Center: date + time pill.
        if cfg.clock.enabled {
            let center_rect = egui::Rect::from_center_size(
                rect.center(),
                egui::vec2(clock.pill_w, inner.height()),
            );
            let mut center = ui.new_child(
                UiBuilder::new()
                    .max_rect(center_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let clock = pill(&mut center, pal.surface0, radius, |ui| {
                // Exactly the measured width: date at the left, time at the right.
                ui.set_width(clock.inner_w);
                if let Some(date) = &clock.date {
                    ui.label(RichText::new(date).color(pal.subtext));
                    ui.add_space(clock.inner_gap);
                }
                ui.label(RichText::new(&clock.time).color(pal.pink).strong()).rect
            });
            let time_rect = clock.inner;
            // Click the time: seconds on/off. Click the date (or the rest): the calendar.
            let cr = clock
                .response
                .interact(egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if cr.clicked() {
                let on_time = cr
                    .interact_pointer_pos()
                    .is_some_and(|p| p.x >= time_rect.left() - 4.0);
                if on_time && cfg.clock.click_to_change {
                    // 12 h -> 12 h with seconds -> 24 h -> 24 h with seconds -> 12 h.
                    let (fmt, secs) = config::next_clock_style(&time_fmt, seconds);
                    self.clock_style = Some((fmt.clone(), secs));
                    let _ = config::set_key("clock", "time_format", &format!("{fmt:?}"));
                    let _ = config::set_key("clock", "seconds", if secs { "true" } else { "false" });
                } else if !on_time {
                    self.calendar.toggle_at(to_px(cr.rect.center().x), popup_y, mon);
                }
            }
            // Right-click the clock: link Google / iPhone calendars.
            if cr.secondary_clicked() {
                self.calendar.open_links_at(to_px(cr.rect.center().x), popup_y, mon);
            }
            // Something still to come today: a small dot on the clock.
            let today = clock_now.date_naive();
            let later = self.reminders.on(today).iter().any(|it| {
                it.time.is_none_or(|t| t > clock_now.time())
            });
            if later {
                ui.painter().circle_filled(
                    egui::pos2(cr.rect.right() - 4.0, cr.rect.top() + 4.0),
                    2.5,
                    pal.accent,
                );
            }
            if std::env::var_os("COWBAR_DEBUG").is_some() {
                let line = format!(
                    "ppp={ppp} ui_rect={:?} clock_pill={:?}",
                    ui.max_rect().size(),
                    clock.response.rect.size()
                );
                if self.dbg_bar.get(&idx) != Some(&line) {
                    eprintln!("cowbar: bar {idx} steady: {line}");
                    self.dbg_bar.insert(idx, line);
                }
            }
        }
    }
}

fn pill<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    radius: u8,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(radius)
        .inner_margin(egui::Margin::symmetric(4, 3))
        .show(ui, add)
}

/// The clock pill's text and its exact size, worked out from the text before drawing.
struct ClockLayout {
    date: Option<String>,
    time: String,
    /// Width inside the pill's margins.
    inner_w: f32,
    /// The whole pill, margins included.
    pill_w: f32,
    /// Space between the date and the time that pushes the time to the right end.
    inner_gap: f32,
}

impl ClockLayout {
    /// The pill's horizontal margins (`pill`: 4 px each side).
    const MARGINS: f32 = 8.0;
    /// The clock pill's narrowest width; wider only when the text needs it.
    const MIN_PILL_W: f32 = 220.0;
    /// Least room between the date and the time.
    const MIN_GAP: f32 = 16.0;

    fn measure(ui: &egui::Ui, cfg: &config::Config, now: &chrono::DateTime<chrono::Local>, time_format: &str, seconds: bool) -> Self {
        let date = (!cfg.clock.date_format.is_empty())
            .then(|| config::fmt_time(now, &cfg.clock.date_format));
        let fmt = if seconds { config::with_seconds(time_format) } else { time_format.to_string() };
        let time = config::fmt_time(now, &fmt);
        let font = egui::TextStyle::Body.resolve(ui.style());
        let text_w = |s: &str| {
            ui.fonts_mut(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x)
        };
        let time_w = text_w(&time);
        let date_w = date.as_deref().map_or(0.0, text_w);
        Self::fit(date, time, date_w, time_w, ui.spacing().item_spacing.x)
    }

    /// The sizes, given the text widths.
    fn fit(date: Option<String>, time: String, date_w: f32, time_w: f32, spacing: f32) -> Self {
        let needed = match date {
            Some(_) => date_w + Self::MIN_GAP + time_w,
            None => time_w,
        };
        let inner_w = needed.max(Self::MIN_PILL_W - Self::MARGINS).ceil();
        // date, [spacing] gap [spacing], time
        let inner_gap = (inner_w - date_w - time_w - 2.0 * spacing).max(0.0);
        Self { date, time, inner_w, pill_w: inner_w + Self::MARGINS, inner_gap }
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

/// A label `max_chars` wide.
fn marquee(ui: &mut egui::Ui, text: &str, max_chars: usize, color: egui::Color32, size: f32) -> egui::Response {
    let font = egui::FontId::monospace(size);
    let cell = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
    // At most max_chars wide, and never wider than the room left (it scrolls instead).
    let width = (cell * max_chars as f32).min(ui.available_width().max(cell * 4.0));
    let full = ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), font.clone(), color)
    });
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(width.min(full.size().x.max(cell)), ui.text_style_height(&egui::TextStyle::Body)),
        egui::Sense::click(),
    );
    let painter = ui.painter().with_clip_rect(rect);
    let overflow = full.size().x - rect.width();
    if overflow > 1.0 && !resp.hovered() {
        // Too long: cut off with "…", and it scrolls only under the mouse (scrolling all the time
        // meant redrawing the bar 20 times a second, the bar's biggest idle CPU cost).
        // Monospace: every letter is one cell wide.
        let fit = ((rect.width() / cell) as usize).saturating_sub(1);
        let cut: String = text.chars().take(fit).collect();
        let g = ui.fonts_mut(|f| f.layout_no_wrap(format!("{}…", cut.trim_end()), font.clone(), color));
        painter.galley(egui::pos2(rect.min.x, rect.center().y - g.size().y / 2.0), g, color);
        return resp;
    }
    let x = if overflow > 1.0 {
        // Under the mouse: 1.5s pause, then scroll at 30px/s to the end, pause, and jump back.
        let t = ui.input(|i| i.time) as f32;
        let gap = 24.0;
        let cycle_len = full.size().x + gap;
        let pause = 1.5;
        let run = cycle_len / 30.0;
        let p = t % (pause + run);
        let off = if p < pause { 0.0 } else { (p - pause) * 30.0 };
        // Still during the pause; 20 frames a second while moving is smooth enough at 30px/s.
        let wait = if p < pause { ((pause - p) * 1000.0) as u64 } else { 50 };
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(wait.max(16)));
        // Draw twice so the text wraps around seamlessly.
        painter.galley(egui::pos2(rect.min.x + cycle_len - off, rect.center().y - full.size().y / 2.0), full.clone(), color);
        rect.min.x - off
    } else {
        rect.min.x
    };
    painter.galley(egui::pos2(x, rect.center().y - full.size().y / 2.0), full, color);
    resp
}

impl eframe::App for Cowbar {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if std::env::var_os("COWBAR_FPS").is_some() {
            // Frames per 5 s and what asked for them (for hunting down idle CPU use).
            static FRAMES: std::sync::Mutex<(u32, Option<Instant>, Vec<String>)> = std::sync::Mutex::new((0, None, Vec::new()));
            let mut g = FRAMES.lock().unwrap();
            g.0 += 1;
            for c in ctx.repaint_causes() {
                g.2.push(format!("{c}"));
            }
            let t = *g.1.get_or_insert_with(Instant::now);
            if t.elapsed() >= Duration::from_secs(5) {
                let mut counts: HashMap<String, u32> = HashMap::new();
                for c in g.2.drain(..) {
                    *counts.entry(c).or_default() += 1;
                }
                let mut v: Vec<_> = counts.into_iter().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                eprintln!("cowbar fps: {} frames in 5s; causes: {:?}", g.0, &v[..v.len().min(6)]);
                g.0 = 0;
                g.1 = Some(Instant::now());
            }
        }
        health::beat();
        gfx::frame();
        self.adopt_snapshot(&ctx);
        if let Some(e) = self.audio_errors.lock().ok().and_then(|mut g| g.take()) {
            self.cfg_error = Some(e);
        }
        self.guard.ensure_position();
        self.refresh_monitors();
        self.refresh_pins(&ctx);
        self.hover = None;
        self.pin_hover = None;
        if hotkey::take_win_x() {
            // Win+X: cowbar's menu at the left, under the bar, on the monitor the mouse is on.
            let m = self.mons[appbar::monitor_index_at_cursor(&self.mons)];
            let y = m.top + self.bar_h_px(m) + (2.0 * m.scale) as i32;
            self.winx.toggle_at(m.left + (6.0 * m.scale) as i32, y, m);
        }
        let winx_pal = self.loaded.pal;
        self.winx.show(&ctx, &winx_pal);
        if hotkey::take() {
            if std::env::var_os("COWBAR_DEBUG").is_some() {
                eprintln!("cowbar: toggling menu (open was {})", self.menu.open);
            }
            // Open on the monitor the mouse is on.
            self.menu.mon = self.mons[appbar::monitor_index_at_cursor(&self.mons)];
            self.menu.toggle();
        }
        if let Some(n) = hotkey::take_app_cmd() {
            // Win+N acts like clicking the Nth icon on the bar: focus it, or minimize it if it is
            // already the focused window.
            if let Some(t) = self.tasks.get(n as usize - 1) {
                tasks::activate(t);
                self.sampler.poke();
            }
        }
        if let Some(cmd) = hotkey::take_desktop_cmd() {
            // The sampler refreshes every 250 ms, so this count is at most that old.
            let d = self.desks;
            if cmd == hotkey::CMD_CLOSE_DESKTOP {
                // Desktop 1 is the one that always stays: closing the first of several would pull
                // the others around, and closing the only one is impossible.
                if d.count > 1 && d.current > 0 {
                    std::thread::spawn(workspaces::close_current);
                }
            } else if (cmd as usize) <= d.count && (cmd as usize - 1) != d.current {
                let (from, to) = (d.current, cmd as usize - 1);
                std::thread::spawn(move || workspaces::switch(from, to));
            }
            self.sampler.poke();
        }
        self.check_config(&ctx);
        // Wake once a second, just after the clock ticks over, instead of twice a second.
        let into_sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_millis() as u64);
        ctx.request_repaint_after(Duration::from_millis(1005 - into_sec));

        // A theme being hovered or edited in the themes panel previews on the bar.
        let pal = self.themes.preview().unwrap_or(self.loaded.pal);
        if pal.text != self.styled_text {
            ctx.all_styles_mut(|s| s.visuals.override_text_color = Some(pal.text));
            self.styled_text = pal.text;
        }
        let cfg = self.loaded.cfg.clone();

        // A .cowtheme file dropped on the bar installs and switches to it.
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty()
            && let Some(id) = self.themes.install_dropped(&dropped)
            && let Err(e) = config::set_theme(&id)
        {
            self.cfg_error = Some(e);
        }

        // The primary monitor's bar is this window; every other monitor gets its own window.
        self.draw_bar(ui, 0, pal, &cfg);
        let bars = if cfg.bar.all_monitors {
            self.mons.len()
        } else {
            1
        };
        self.guards.truncate(bars.saturating_sub(1));
        for idx in 1..bars {
            let title = format!("cowbar-bar-{idx}");
            self.dock_secondary(idx, &title);
            let mon = self.mons[idx];
            let s = mon.scale;
            let bar_h = self.bar_h_px(mon);
            // Sized and positioned in this monitor's own scale (points = pixels / scale), then
            // pinned to exact pixels by `dock_secondary`.
            let builder = ViewportBuilder::default()
                .with_title(title.clone())
                .with_decorations(false)
                .with_resizable(false)
                .with_minimize_button(false)
                .with_maximize_button(false)
                .with_taskbar(false)
                .with_always_on_top()
                .with_active(false)
                .with_position(egui::pos2(
                    mon.left as f32 / s,
                    (if appbar::is_bottom() { mon.bottom - bar_h } else { mon.top }) as f32 / s,
                ))
                .with_inner_size([mon.width() as f32 / s, bar_h as f32 / s]);
            ctx.show_viewport_immediate(ViewportId::from_hash_of(title), builder, |ui, _| {
                self.draw_bar(ui, idx, pal, &cfg);
            });
        }

        // Popups.
        let ppp = ctx.pixels_per_point();
        let primary_h = self.bar_h_px(self.mons[0]);
        let menu_h = self.bar_h_px(self.menu.mon);
        self.menu.show_account = cfg.launcher.show_account;
        self.menu.order = menu::Order::from_config(&cfg.launcher.app_order);
        self.menu.show(&ctx, menu_h, &pal);
        startguard::set_menu_open(self.menu.open);
        let real_pal = self.loaded.pal;
        winstyle::set(
            cfg.bar.match_windows,
            cfg.bar.match_title_bars,
            cfg.bar.match_dark_mode,
            cfg.bar.match_accent,
            cfg.bar.no_transparency,
            &real_pal,
        );
        anim::set(cfg.bar.minimize_animation);
        centertitle::set(cfg.bar.center_titles);
        if let Some(id) = self.themes.show(&ctx, &real_pal, &cfg.theme)
            && let Err(e) = config::set_theme(&id)
        {
            self.cfg_error = Some(e);
        }
        if let Some(yes) = self.welcome.show(&ctx, primary_h, &pal)
            && let Err(e) = startup::set(yes) {
                self.cfg_error = Some(e);
            }

        // Hover preview: only exists while the pointer is over a task icon.
        if std::env::var_os("COWBAR_DEBUG").is_some() {
            let pos = ctx.input(|i| i.pointer.hover_pos());
            let h = self.hover.as_ref().map(|(t, _, _)| t.title.clone());
            if (pos, &h) != (self.dbg_pos, &self.dbg_hover) {
                eprintln!("cowbar: pointer={pos:?} hovered_task={h:?} ppp={ppp}");
                self.dbg_pos = pos;
                self.dbg_hover = h;
            }
        }
        let hover = self.hover.take();
        let hovered = hover.as_ref().map(|(t, x, i)| {
            let m = self.mons[(*i).min(self.mons.len() - 1)];
            (t, *x, m, m.top + self.bar_h_px(m) + (4.0 * m.scale) as i32)
        });
        self.preview.update(&ctx, hovered, &pal);
        // Pinned apps have no window to preview: they get a name tag instead, as long as they're
        // pointed at. Open programs keep their window preview.
        match self.pin_hover.clone() {
            Some((name, x, i)) if self.loaded.cfg.tasks.hover_names && hovered.is_none() => {
                let m = self.mons[i.min(self.mons.len() - 1)];
                let y = m.top + self.bar_h_px(m) + (4.0 * m.scale) as i32;
                self.nametag.show_pin(&ctx, &pal, &name, x, m, y);
            }
            _ => self.nametag.show(&ctx, &pal, None),
        }
        let alive: Vec<isize> = self.tasks.iter().map(|t| t.hwnd).collect();
        self.nametag.retain(|h| alive.contains(&h));

        if self.updater.should_quit() {
            // The setup is replacing cowbar: quit the normal way (the taskbar comes back, and the
            // setup starts the new version when it's done).
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.media.set_bars(self.mons.len());
        self.tray_pop.show(&ctx, &pal);
        let (count, current) = (self.desks.count, self.desk_target.map_or(self.desks.current, |(t, _)| t));
        match self.deskpop.show(&ctx, &pal, count, current) {
            Some(deskpop::Action::Switch(i)) => {
                let from = self.desks.current;
                self.desk_target = Some((i, Instant::now()));
                std::thread::spawn(move || workspaces::switch(from, i));
                self.sampler.poke();
            }
            Some(deskpop::Action::Close(i)) => {
                // Windows closes the desktop in view: go there first.
                let from = self.desks.current;
                std::thread::spawn(move || {
                    if i != from {
                        workspaces::switch(from, i);
                        std::thread::sleep(Duration::from_millis(300));
                    }
                    workspaces::close_current();
                });
                self.sampler.poke();
            }
            Some(deskpop::Action::Add) => {
                std::thread::spawn(workspaces::add);
                self.sampler.poke();
            }
            None => {}
        }
        self.osd_frame(&ctx, &pal);
        let ns = self.net.get();
        self.net_pop.show(&ctx, &pal, &ns);

        // Settings window, and what its buttons open.
        if let Some(link) = self.settings.show(&ctx, &pal, &self.updater) {
            let mon = self.mons[0];
            let y = mon.top + self.bar_h_px(mon) + (2.0 * mon.scale) as i32;
            let cx = (mon.left + mon.right) / 2;
            match link {
                settings::Link::Themes => self.themes.open_at(cx, y, mon),
                settings::Link::Calendars => self.calendar.open_links_at(cx, y, mon),
                settings::Link::ConfigFile => open_config(),
            }
        }

        // Calendar and reminders.
        self.reminders.refresh();
        self.reminders.set_links(&self.loaded.cfg.calendar.links);
        self.calendar.show(&ctx, &pal, &mut self.reminders);
        {
            let mon = self.mons[0];
            let y = mon.top + self.bar_h_px(mon) + (8.0 * mon.scale) as i32;
            // Not over a full-screen game: it waits until the game is left.
            let hold = fullscreen::any_lowered();
            self.alert.show(&ctx, &pal, &mut self.reminders, mon, y, hold);
            if self.alert.active() {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }

        // Volume popup.
        if let Some(volpop::Action::Outputs(x, y, m)) =
            self.volpop.show(&ctx, &pal, self.vol_val)
        {
            self.open_picker(x, y, m);
        }

        // Audio output picker.
        if let Some(id) = self.picker.show(&ctx, &pal) {
            // Changing the default device can block on a misbehaving driver: never on the UI
            // thread.
            let errors = self.audio_errors.clone();
            std::thread::Builder::new()
                .name("cowbar-audio-set".into())
                .spawn(move || {
                    if let Err(e) = audio::set_default(&id)
                        && let Ok(mut g) = errors.lock() {
                            *g = Some(e);
                        }
                })
                .ok();
            // Re-read the volume soon, since the default device just changed.
            self.sampler.poke();
        }

        // Right-click menus.
        if let Some(action) = self.ctx_menu.show(&ctx, &pal) {
            match action {
                popup::Action::Focus(h) => tasks::focus(h),
                popup::Action::NewTab(h) => tasks::open_new_tab(h),
                popup::Action::NewWindow(h) => {
                    if let Some(w) = tasks::new_window_target(h) {
                        tasks::open_new_window(&w);
                        self.sampler.poke();
                    }
                }
                popup::Action::Pin(h) => {
                    if let Some(exe) = tasks::exe_path(h) {
                        let name = std::path::Path::new(&exe)
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "app".into());
                        // Writing the shortcut runs a short helper; keep it off the UI thread.
                        let errors = self.audio_errors.clone();
                        std::thread::spawn(move || {
                            if let Err(e) = pins::pin_exe(&exe, &name)
                                && let Ok(mut g) = errors.lock()
                            {
                                *g = Some(e);
                            }
                        });
                        // Pick the new pin up on the next pin refresh.
                        self.pins_at = Instant::now() - Duration::from_secs(10);
                    }
                }
                popup::Action::OpenPin(i) => {
                    if let Some(pin) = self.pins.get(i) {
                        pins::launch(pin);
                    }
                    self.sampler.poke();
                }
                popup::Action::Unpin(i) => {
                    if let Some(pin) = self.pins.get(i) {
                        pins::unpin(pin);
                    }
                    self.pins_at = Instant::now() - Duration::from_secs(10);
                }
                popup::Action::EndProcess(h) => {
                    tasks::end_process(h);
                    self.sampler.poke();
                }
                popup::Action::CloseWindow(h) => {
                    tasks::close(h);
                    self.sampler.poke();
                }
                popup::Action::TaskManager => open_task_manager(),
                popup::Action::CloseDesktop => {
                    if let Some((from, target)) = self.pending_close.take() {
                        std::thread::spawn(move || {
                            workspaces::switch(from, target);
                            workspaces::close_current();
                        });
                        self.sampler.poke();
                    }
                }
                popup::Action::Settings => self.settings.toggle(),
                popup::Action::Calendars => {
                    let mon = self.mons[0];
                    let y = mon.top + self.bar_h_px(mon) + (2.0 * mon.scale) as i32;
                    self.calendar.open_links_at((mon.left + mon.right) / 2, y, mon);
                }
                popup::Action::Themes => {
                    let (x, y, m) = self.ctx_menu.anchor();
                    self.themes.open_at(x, y, m);
                }
                popup::Action::Donate => {
                    browser::open_url(DONATE_URL);
                }
                popup::Action::Quit => confirm_quit(&ctx),
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    // `cowbar --watchdog <pid> <state>`: restore the taskbar after the bar dies.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--watchdog") {
        if let (Some(pid), Some(state)) = (
            args.get(2).and_then(|s| s.parse().ok()),
            args.get(3).and_then(|s| s.parse().ok()),
        ) {
            let exit = appbar::run_watchdog(pid, state);
            // The bar died without quitting: give the minimize animation back too.
            anim::restore();
            if let Some(code) = exit {
                exitlog::after_exit(code);
            }
        }
        return Ok(());
    }
    // `cowbar --restore-colors` (run by the uninstaller): put the user's own Windows accent color
    // and light/dark mode back.
    if args.get(1).map(String::as_str) == Some("--restore-colors") {
        winstyle::restore();
        anim::restore();
        return Ok(());
    }
    // `cowbar --install-theme <file>` (what double-clicking a .cowtheme runs), or a theme file
    // dropped onto cowbar.exe: install it, switch to it, say so, and exit.
    let theme_arg = match args.get(1).map(String::as_str) {
        Some("--install-theme") => args.get(2).cloned(),
        Some(a) if a.to_lowercase().ends_with(&format!(".{}", theme::EXT)) => Some(a.to_string()),
        _ => None,
    };
    if let Some(path) = theme_arg {
        install_theme_cli(&path);
        return Ok(());
    }

    // `cowbar --after <pid>`: a copy whose graphics setup didn't work restarted us; let it go.
    if args.get(1).map(String::as_str) == Some("--after")
        && let Some(pid) = args.get(2).and_then(|s| s.parse().ok())
    {
        gfx::wait_for(pid);
    }

    // One bar at a time: two copies fight over the screen edges and the Win key, and freeze.
    if !single_instance() {
        already_running_box();
        return Ok(());
    }

    // Graphics: the setup that works on this PC (see gfx.rs), on trial until the bar draws.
    let profile = gfx::choose();

    // Safety net: restore the native taskbar even if we panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        appbar::restore_taskbar();
        exitlog::panicked(info);
        default_hook(info);
    }));
    appbar::install_ctrl_handler();

    let viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_resizable(false)
        .with_minimize_button(false)
        .with_maximize_button(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_inner_size([800.0, 36.0]);
    let options = gfx::native_options(profile, viewport);
    let result = eframe::run_native(
        "cowbar",
        options,
        Box::new(|cc| Ok(Box::new(Cowbar::new(cc)))),
    );
    appbar::restore_taskbar();
    winstyle::reset_title_bars();
    centertitle::restore_all();
    anim::on_quit();
    match &result {
        Ok(()) => gfx::clean_exit(),
        // The graphics setup failed outright (no such GPU, driver error): the next one.
        Err(e) => {
            eprintln!("cowbar: graphics setup '{}' failed: {e}", profile.describe());
            exitlog::note(&format!("graphics setup '{}' failed: {e}", profile.describe()));
            gfx::failed();
        }
    }
    result
}

#[cfg(test)]
mod clock_tests {
    use super::ClockLayout;

    #[test]
    fn a_short_clock_keeps_the_classic_width() {
        let c = ClockLayout::fit(Some("Sat 28 Nov".into()), "08:43 PM".into(), 70.0, 56.0, 4.0);
        assert_eq!(c.pill_w, ClockLayout::MIN_PILL_W);
        // The gap pushes the time to the right end: date + gap + time + spacing fills it.
        assert!((70.0 + 4.0 + c.inner_gap + 4.0 + 56.0 - c.inner_w).abs() < 0.01);
    }

    #[test]
    fn a_wide_clock_gets_exactly_the_room_it_needs() {
        // The laptop that showed the overlap: the text needed more than 260 px.
        let c = ClockLayout::fit(Some("Saturday 28 November".into()), "08:43:12 PM".into(), 190.0, 100.0, 4.0);
        assert_eq!(c.inner_w, 190.0 + ClockLayout::MIN_GAP + 100.0);
        assert_eq!(c.pill_w, c.inner_w + ClockLayout::MARGINS);
        assert!(c.inner_gap >= ClockLayout::MIN_GAP - 8.0);
    }

    #[test]
    fn the_width_depends_only_on_the_text() {
        // No feedback from the last frame: measuring twice gives the same answer.
        let a = ClockLayout::fit(None, "08:43 PM".into(), 0.0, 300.0, 4.0);
        let b = ClockLayout::fit(None, "08:43 PM".into(), 0.0, 300.0, 4.0);
        assert_eq!(a.pill_w, b.pill_w);
        assert_eq!(a.pill_w, 308.0);
    }
}

/// A tiny bar graph of recent percentages, padded on the left to `width` characters.
fn spark(values: &std::collections::VecDeque<f32>, width: usize) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let mut s: String = values
        .iter()
        .map(|v| BARS[((v.clamp(0.0, 100.0) / 100.0) * 7.0).round() as usize])
        .collect();
    let n = s.chars().count();
    if n < width {
        s = format!("{}{s}", "▁".repeat(width - n));
    }
    s
}

#[cfg(test)]
mod spark_tests {
    #[test]
    fn the_cpu_graph_is_always_the_same_width() {
        let v: std::collections::VecDeque<f32> = [0.0, 50.0, 100.0].into_iter().collect();
        let s = super::spark(&v, 8);
        assert_eq!(s.chars().count(), 8);
        assert!(s.ends_with("▁▅█"));
    }
}

/// An icon as two textures: as it is, and a one-color copy (light where the icon is bright, never
/// fully dark, so it shows up tinted in any theme color).
fn icon_textures(
    ctx: &egui::Context,
    name: &str,
    img: &tasks::IconImg,
) -> (egui::TextureHandle, egui::TextureHandle) {
    let color = egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.rgba);
    let mono_px = mono_rgba(&img.rgba);
    let mono = egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &mono_px);
    (
        ctx.load_texture(name, color, egui::TextureOptions::LINEAR),
        ctx.load_texture(format!("{name}-mono"), mono, egui::TextureOptions::LINEAR),
    )
}

/// The one-color copy: each icon's own darkest-to-brightest range stretched over 40%..100%, so
/// the details inside it (Spotify's waves, Chrome's rings) stay visible in a single color.
fn mono_rgba(rgba: &[u8]) -> Vec<u8> {
    let lum = |p: &[u8]| (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
    let (mut lo, mut hi) = (1.0_f32, 0.0_f32);
    for p in rgba.chunks_exact(4).filter(|p| p[3] > 128) {
        let l = lum(p);
        lo = lo.min(l);
        hi = hi.max(l);
    }
    let span = (hi - lo).max(0.2);
    rgba.chunks_exact(4)
        .flat_map(|p| {
            let t = ((lum(p) - lo) / span).clamp(0.0, 1.0);
            let v = ((0.4 + 0.6 * t) * 255.0).round() as u8;
            [v, v, v, p[3]]
        })
        .collect()
}

#[cfg(test)]
mod mono_tests {
    #[test]
    fn the_one_color_copy_keeps_the_shape_and_stays_visible() {
        let px = [0, 0, 0, 255, 255, 255, 255, 0];
        let m = super::mono_rgba(&px);
        assert_eq!(m[3], 255); // shape (alpha) kept
        assert!(m[0] >= 100); // the darkest part stays a visible grey (40%), not invisible
        assert_eq!(m[4], 255);
        assert_eq!(m[7], 0);
    }
}

/// The letter shown for a program in "letters instead of icons": the first letter of its name
/// ("Spotify.exe" -> S, "chrome.exe" -> C), or of its title for Store apps hosted by Windows.
fn app_letter(hwnd: isize, title: &str) -> char {
    let from = |s: &str| s.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_ascii_uppercase());
    let name = tasks::exe_path(hwnd).and_then(|p| {
        let file = p.rsplit('\\').next()?.to_string();
        let stem = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(&file).to_string();
        (!stem.eq_ignore_ascii_case("ApplicationFrameHost")).then_some(stem)
    });
    name.as_deref().and_then(from).or_else(|| from(title)).unwrap_or('?')
}

/// A small rounded tile with a letter on it, in `col`.
fn letter_tile(p: &egui::Painter, r: egui::Rect, letter: &str, col: Color32) {
    p.rect_filled(r.shrink(0.5), 4.0, col.gamma_multiply(0.18));
    p.rect_stroke(r.shrink(0.5), 4.0, egui::Stroke::new(1.0, col.gamma_multiply(0.6)), egui::StrokeKind::Inside);
    p.text(
        r.center() + egui::vec2(0.0, 0.5),
        egui::Align2::CENTER_CENTER,
        letter,
        egui::FontId::monospace((r.height() * 0.72).max(9.0)),
        col,
    );
}
