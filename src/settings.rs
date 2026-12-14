//! The settings window (right-click the bar > Settings...): every config.toml option with a real
//! control and an (i) bubble explaining it. Changes are written into config.toml in place
//! (comments kept), and the bar picks them up within a second like any edit to the file.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Sense, ViewportBuilder, ViewportId};
use toml::Value;

use crate::config;
use crate::theme::Palette;

enum Kind {
    Bool,
    /// A switch that shows the opposite of the stored value ("instant" for animation = false).
    BoolNot,
    Int { min: i64, max: i64 },
    Float { min: f64, max: f64, step: f64 },
    Text { hint: &'static str },
    /// (value, label); a label with "{now}" shows the value formatted with the current time.
    Choice(&'static [(&'static str, &'static str)]),
}

struct Setting {
    table: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    kind: Kind,
}

const fn s(table: &'static str, key: &'static str, label: &'static str, help: &'static str, kind: Kind) -> Setting {
    Setting { table, key, label, help, kind }
}

/// Buttons that open other parts of cowbar.
#[derive(Clone, Copy, PartialEq)]
pub enum Link {
    Themes,
    Calendars,
    ConfigFile,
}

struct Section {
    name: &'static str,
    blurb: &'static str,
    settings: &'static [Setting],
    links: &'static [(&'static str, Link)],
}

const DATE_FORMATS: &[(&str, &str)] = &[
    ("%a %d %b", "{now}"),
    ("%A %d %B", "{now}"),
    ("%d/%m/%Y", "{now}"),
    ("%m/%d/%Y", "{now}"),
    ("%Y-%m-%d", "{now}"),
    ("%b %d", "{now}"),
    ("", "no date"),
];
const TIME_FORMATS: &[(&str, &str)] = &[("%I:%M %p", "{now}  (12 hour)"), ("%H:%M", "{now}  (24 hour, military)")];
const POSITIONS: &[(&str, &str)] = &[("top", "Top"), ("bottom", "Bottom")];
const TASKBAR_SIDES: &[(&str, &str)] = &[("follow", "follow the bar"), ("opposite", "opposite edge"), ("leave", "leave it alone")];

const CPU_STYLES: &[(&str, &str)] = &[
    ("full", "CPU 23%"),
    ("bare", "23%"),
    ("speed", "CPU 23% 4.2G (speed)"),
    ("graph", "CPU ▁▂▅▃▂▃▆▄ 23% (graph)"),
];
const WEB_ENGINES: &[(&str, &str)] = &[
    ("browser", "your browser's own search engine"),
    ("google", "Google"),
    ("bing", "Bing"),
    ("duckduckgo", "DuckDuckGo"),
    ("brave", "Brave Search"),
    ("off", "off (apps and settings only)"),
];
const AI_ENGINES: &[(&str, &str)] = &[
    ("google", "Google AI Mode"),
    ("chatgpt", "ChatGPT"),
    ("perplexity", "Perplexity"),
    ("copilot", "Copilot"),
    ("off", "off"),
];
const APP_ORDERS: &[(&str, &str)] = &[("newest", "newest first (latest installed)"), ("name", "A to Z"), ("type", "by type (games, browsers, media...)")];
const BROWSERS: &[(&str, &str)] = &[
    ("auto", "auto (your default, never Edge)"),
    ("chrome", "Chrome"),
    ("firefox", "Firefox"),
    ("brave", "Brave"),
    ("opera", "Opera / Opera GX"),
    ("vivaldi", "Vivaldi"),
    ("zen", "Zen"),
];
const RAM_STYLES: &[(&str, &str)] = &[
    ("full", "RAM 15.0/34G"),
    ("plain", "15.0/34G"),
    ("percent", "RAM 44%"),
    ("bare", "44%"),
];

const SECTIONS: &[Section] = &[
    // The newest settings in one place (each is also in its own section below).
    Section {
        name: "New",
        blurb: "What's new lately. Each of these is also in its own section.",
        links: &[],
        settings: &[
            s("bar", "position", "Bar position", "Which edge of the screen the bar sits on. Menus and pop-ups open toward the middle.", Kind::Choice(POSITIONS)),
            s("bar", "taskbar_side", "  · Windows' hidden taskbar", "Where Windows' own taskbar (kept hidden) sits. Follow the bar: windows minimize toward cowbar. Opposite: they shrink away to the other edge. Leave it: cowbar doesn't touch it.", Kind::Choice(TASKBAR_SIDES)),
            s("launcher", "block_start", "Win opens cowbar's menu", "Windows' Start menu never opens while cowbar runs (not even for a moment): the Win key and Ctrl+Esc open cowbar's menu. Every Win shortcut (Win+E, Win+Shift+S, ...) still works.", Kind::Bool),
            s("launcher", "show_account", "Show my account in the menu", "Your Windows account name at the bottom of cowbar's menu, like Windows' Start. Click it for your account settings.", Kind::Bool),
            s("launcher", "app_order", "Apps in the menu", "The order of the apps you see when you open cowbar's menu, before you type. Newest first puts what you installed or downloaded most recently at the top. By type groups them (games, browsers, chat, media, development, tools), A to Z in each group. Pinned apps stay above. Searching is unaffected.", Kind::Choice(APP_ORDERS)),
            s("bar", "no_transparency", "No see-through \"Mica\" effect", "Windows 11 lets a blurred, tinted wallpaper show through the tabs and title area of the window in front. On: that turns solid. Your own setting comes back when this is off or cowbar is uninstalled.", Kind::Bool),
            s("launcher", "browser", "Browser for links and searches", "Where cowbar opens web searches, AI questions and links. Auto = your Windows default browser, never Edge.", Kind::Choice(BROWSERS)),
            s("launcher", "ai_search", "Ask AI in the menu", "Under the web search, a second row asks an AI about what you typed, in your browser.", Kind::Choice(AI_ENGINES)),
            s("launcher", "win_x", "Win+X opens cowbar's tools menu", "Win+X shows cowbar's own version of Windows' power-user menu in your theme. Off = Windows' own Win+X menu.", Kind::Bool),
            s("tasks", "theme_icons", "Theme the app icons (beta)", "Draws every program icon on the bar in one color from your theme, so the whole bar matches.", Kind::Bool),
            s("tasks", "front_in_color", "App in front keeps its colors", "With themed icons on, the program you're using shows its normal full-color icon.", Kind::Bool),
            s("tasks", "attention", "Highlight apps that want attention", "When a program flashes for attention, its icon gets a highlight square until you open it.", Kind::Bool),
            s("volume", "keys_media_only", "Volume keys change the music only", "The volume keys change only the app that's playing music, so your game keeps its volume.", Kind::Bool),
            s("bar", "center_titles", "Centered window titles (beta)", "Other apps' title text sits in the middle of the title bar, like Windows 8. Windows 11 won't move it by itself, so a tiny dot starts the title, by the app icon. Apps that draw their own title bar (browsers, Explorer, Notepad) are left as they are. Off or quitting cowbar puts titles back.", Kind::Bool),
        ],
    },
    Section {
        name: "Look",
        blurb: "How the bar looks. Colors come from the theme.",
        links: &[("Themes...", Link::Themes)],
        settings: &[
            s("bar", "border", "Line under the bar", "A thin line along the bottom edge of the bar.", Kind::Bool),
            s("launcher", "label", "Menu button text", "The word on the button at the far left that opens cowbar's menu.", Kind::Text { hint: "cowbar" }),
            s("bar", "match_windows", "Windows matches the theme", "Windows follows the cowbar theme (the three switches below pick which parts). Off: your own Windows colors come back.", Kind::Bool),
            s("bar", "match_title_bars", "  · other apps' title bars", "Programs with a normal Windows title bar get the theme's colors on it.", Kind::Bool),
            s("bar", "match_dark_mode", "  · dark / light mode", "Windows (and the apps that follow it) switch to dark or light with the theme. Browsers follow this too: turn it off to keep your browser's own look.", Kind::Bool),
            s("bar", "no_transparency", "  · no see-through \"Mica\" effect", "Windows 11 lets a blurred, tinted wallpaper show through the tabs and title area of the window in front. On: that turns solid. Your own setting comes back when this is off or cowbar is uninstalled.", Kind::Bool),
            s("bar", "match_accent", "  · accent color", "Windows' accent color (selections, switches, highlights) becomes the theme's. Some browsers use it too: turn it off to keep your browser's own colors.", Kind::Bool),
            s("bar", "center_titles", "Centered window titles (beta)", "Other apps' title text sits in the middle of the title bar, like Windows 8. Windows 11 won't move it by itself, so a tiny dot starts the title, by the app icon. Apps that draw their own title bar (browsers, Explorer, Notepad) are left as they are. Off or quitting cowbar puts titles back.", Kind::Bool),
            s("bar", "minimize_animation", "Instant minimize & restore", "On: windows vanish and come back instantly. Off: Windows' own animation, which shrinks windows toward the hidden taskbar at the bottom (the wrong way with cowbar at the top). Your own Windows setting returns when cowbar quits.", Kind::BoolNot),
        ],
    },
    Section {
        name: "Bar",
        blurb: "Where the bar is and what's on it.",
        links: &[],
        settings: &[
            s("bar", "all_monitors", "A bar on every monitor", "Off = only on the main monitor.", Kind::Bool),
            s("bar", "position", "Bar position", "Which edge of the screen the bar sits on. Menus and pop-ups open toward the middle.", Kind::Choice(POSITIONS)),
            s("bar", "taskbar_side", "  · Windows' hidden taskbar", "Where Windows' own taskbar (kept hidden) sits. Follow the bar: windows minimize toward cowbar. Opposite: they shrink away to the other edge. Leave it: cowbar doesn't touch it.", Kind::Choice(TASKBAR_SIDES)),
            s("bar", "hide_taskbar", "Hide the Windows taskbar", "Keeps the Windows taskbar hidden completely, so it can't pop up when the mouse touches the screen edge. Off = it uses Windows' own auto-hide.", Kind::Bool),
            s("bar", "hide_in_fullscreen", "Hide behind full-screen apps", "Games and full-screen video cover the bar. Tap Win in a game to bring it up for a moment.", Kind::Bool),
            s("tasks", "enabled", "Open programs", "Icons of your open programs on the left of the bar.", Kind::Bool),
            s("tasks", "attention", "Highlight apps that want attention", "When a program flashes for attention (a new Discord message, a finished download, ...), its icon gets a highlight square until you open it.", Kind::Bool),
            s("tasks", "theme_icons", "Theme the app icons (beta)", "Draws every program icon on the bar in one color from your theme (the app in front in the accent color), so the whole bar matches. Beta: some icons may look plain.", Kind::Bool),
            s("tasks", "hover_names", "Name tags on pinned apps", "Point at a pinned app on the bar and a small tag with its name shows right under it. (Open programs show their window preview instead.)", Kind::Bool),
            s("tasks", "front_in_color", "App in front keeps its colors", "With themed icons on, the program you're using shows its normal full-color icon; the rest stay in the theme's colors.", Kind::Bool),
            s("tasks", "letters", "Letters instead of icons", "Shows each program as its first letter on a small tile (S for Spotify, C for Chrome) instead of its icon. Hover a letter to see the full name, click it to switch to that program, like always.", Kind::Bool),
            s("workspaces", "enabled", "Desktops", "The \"1 2 +\" buttons left of the clock for Windows' virtual desktops.", Kind::Bool),
        ],
    },
    Section {
        name: "Clock",
        blurb: "The clock in the middle. Click the date for the calendar, the time for seconds.",
        links: &[("Linked calendars...", Link::Calendars)],
        settings: &[
            s("clock", "enabled", "Show the clock", "The date and time in the middle of the bar.", Kind::Bool),
            s("clock", "date_format", "Date", "How the date is written.", Kind::Choice(DATE_FORMATS)),
            s("clock", "time_format", "Time", "12 or 24 hour time.", Kind::Choice(TIME_FORMATS)),
            s("clock", "seconds", "Seconds", "Show seconds on the clock.", Kind::Bool),
            s("clock", "click_to_change", "Click the time to change it", "Each click on the time goes to the next style: 12 hour, 12 hour with seconds, 24 hour (military), 24 hour with seconds. Off = clicking the time does nothing.", Kind::Bool),
        ],
    },
    Section {
        name: "Pills",
        blurb: "The little boxes on the right of the bar.",
        links: &[],
        settings: &[
            s("media", "enabled", "Now playing", "What's playing (Spotify, a browser, ...) with back / play / next.", Kind::Bool),
            s("cpu", "enabled", "CPU", "How busy the processor is.", Kind::Bool),
            s("cpu", "style", "CPU style", "How the CPU pill reads. Clicking the pill also cycles through these.", Kind::Choice(CPU_STYLES)),
            s("ram", "enabled", "Memory", "How much memory is in use.", Kind::Bool),
            s("ram", "style", "Memory style", "How the memory pill reads. Clicking the pill also cycles through these.", Kind::Choice(RAM_STYLES)),
            s("volume", "enabled", "Volume", "Click it for the volume mixer: a slider for every app playing sound.", Kind::Bool),
            s("network", "enabled", "Network", "Connection, Wi-Fi signal and ping. Turns yellow when shaky and red when it drops.", Kind::Bool),
            s("battery", "enabled", "Battery", "Only shows on machines with a battery.", Kind::Bool),
        ],
    },
    Section {
        name: "Keys",
        blurb: "The Win key and shortcuts.",
        links: &[],
        settings: &[
            s("launcher", "block_start", "Win opens cowbar's menu", "Windows' Start menu never opens while cowbar runs (not even for a moment): the Win key and Ctrl+Esc open cowbar's menu. Every Win shortcut (Win+E, Win+Shift+S, ...) still works.", Kind::Bool),
            s("launcher", "web_search", "Web search in the menu", "Type in cowbar's menu and the last result searches the web in your default browser (it's picked straight away when nothing on your PC matches). Start with ? to always search the web.", Kind::Choice(WEB_ENGINES)),
            s("launcher", "browser", "Browser for links and searches", "Where cowbar opens web searches, AI questions and links (donate, GitHub, theme gallery). Auto = your Windows default browser, never Edge; if that's missing, another installed browser. Pick one to always use it.", Kind::Choice(BROWSERS)),
            s("launcher", "ai_search", "Ask AI in the menu", "Under the web search, a second row asks an AI about what you typed, in your browser. (Gemini can't be filled in by other apps; Google AI Mode is Google's AI that can.)", Kind::Choice(AI_ENGINES)),
            s("launcher", "win_x", "Win+X opens cowbar's tools menu", "Win+X shows cowbar's own version of Windows' power-user menu (Device Manager, Terminal, Task Manager, shut down, ...) in your theme. Off = Windows' own Win+X menu.", Kind::Bool),
            s("launcher", "show_account", "Show my account in the menu", "Your Windows account name at the bottom of cowbar's menu, like Windows' Start. Click it for your account settings.", Kind::Bool),
            s("launcher", "app_order", "Apps in the menu", "The order of the apps you see when you open cowbar's menu, before you type. Newest first puts what you installed or downloaded most recently at the top. By type groups them (games, browsers, chat, media, development, tools), A to Z in each group. Pinned apps stay above. Searching is unaffected.", Kind::Choice(APP_ORDERS)),
            s("launcher", "win_space", "Win+Space opens the menu", "Also opens cowbar's menu. This replaces Windows' keyboard-language switch on Win+Space.", Kind::Bool),
            s("tasks", "keys", "Win+1 to Win+9", "Switch to the 1st to 9th program on the bar. Off = Windows' own Win+number shortcuts.", Kind::Bool),
            s("workspaces", "keys", "Desktop shortcuts", "Win+Ctrl+1 to 9 go to desktop N, Win+Ctrl+W closes the current one.", Kind::Bool),
            s("osd", "enabled", "cowbar's volume pop-up", "The volume and media keys show cowbar's themed pop-up instead of Windows' own.", Kind::Bool),
            s("volume", "keys_media_only", "Volume keys change the music only", "The volume keys (or knob) change only the app that's playing music, so your game keeps its volume. Nothing playing = the normal Windows volume.", Kind::Bool),
        ],
    },
    // Sizes and fonts: easy to wreck the bar with a stray click, so kept apart.
    Section {
        name: "Advanced",
        blurb: "Sizes and fonts. Careful: these change how the whole bar is laid out. (Profiles keeps a copy of your settings from before the last change.)",
        links: &[],
        settings: &[
            s("bar", "height", "Bar height", "How tall the bar is, in pixels. Takes effect after restarting cowbar.", Kind::Int { min: 16, max: 120 }),
            s("bar", "radius", "Pill rounding", "How round the corners of the pills are. 0 = square.", Kind::Int { min: 0, max: 16 }),
            s("bar", "font", "Font", "A font file name from C:\\Windows\\Fonts (like CascadiaMono.ttf or segoeui.ttf), or a full path to one.", Kind::Text { hint: "CascadiaMono.ttf" }),
            s("bar", "font_size", "Font size", "Size of the text on the bar.", Kind::Float { min: 6.0, max: 48.0, step: 0.5 }),
            s("tasks", "icon_size", "Program icon size", "Size of those icons, in pixels.", Kind::Float { min: 8.0, max: 64.0, step: 1.0 }),
            s("media", "max_chars", "Now playing length", "Longest song title shown before it's cut short.", Kind::Int { min: 10, max: 80 }),
        ],
    },
    Section {
        name: "Updates",
        blurb: "Keeping cowbar up to date.",
        links: &[],
        settings: &[s("update", "check", "Check for updates", "An update pill appears on the bar when there's a new version. One click installs it.", Kind::Bool)],
    },
];

/// Settings that only apply after cowbar restarts.
const NEEDS_RESTART: &[&str] = &["bar.height"];

const WEBSITE: &str = "https://pleas33.github.io/cowbar/";
const GITHUB: &str = "https://github.com/pleas33/cowbar";
const DONATE: &str = "https://github.com/sponsors/pleas33";

/// Pages after the setting sections.
const PROFILES: usize = SECTIONS.len();
const CONFIG_FILE: usize = SECTIONS.len() + 1;
const ABOUT: usize = SECTIONS.len() + 2;

enum DialogDone {
    Exported(Result<std::path::PathBuf, String>),
    Imported(Result<String, String>),
}

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    page: usize,
    search: String,
    file: Option<toml::Table>,
    defaults: Option<toml::Table>,
    read_at: Option<Instant>,
    /// Text being typed, by "table.key", written when the box is left.
    typing: HashMap<String, String>,
    /// A slider being dragged, written when it's let go.
    dragging: HashMap<String, f64>,
    saved_note: Option<Instant>,
    profile_name: String,
    /// A message on the Profiles page: (text, is_error).
    message: Option<(String, bool)>,
    /// "reset everything" was clicked once: the second click does it.
    confirm_reset: Option<Instant>,
    dialog: std::sync::Arc<std::sync::Mutex<Option<DialogDone>>>,
}

fn open_url(url: &str) {
    if url.starts_with("http") {
        crate::browser::open_url(url);
    } else {
        let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
    }
}

impl SettingsWindow {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.read_at = None;
    }

    fn value(&self, t: &str, k: &str) -> Option<Value> {
        let get = |tab: &Option<toml::Table>| tab.as_ref()?.get(t)?.as_table()?.get(k).cloned();
        get(&self.file).or_else(|| get(&self.defaults))
    }

    fn default_value(&self, t: &str, k: &str) -> Option<Value> {
        self.defaults.as_ref()?.get(t)?.as_table()?.get(k).cloned()
    }

    fn write(&mut self, t: &str, k: &str, v: Value) {
        if config::set_key(t, k, &v.to_string()).is_ok() {
            if let Some(f) = self.file.as_mut() {
                let tab = f.entry(t.to_string()).or_insert_with(|| Value::Table(Default::default()));
                if let Some(tab) = tab.as_table_mut() {
                    tab.insert(k.to_string(), v);
                }
            }
            self.saved_note = Some(Instant::now());
            self.typing.remove(&format!("{t}.{k}"));
        }
    }

    fn reread(&mut self) {
        self.file = std::fs::read_to_string(config::path()).ok().and_then(|s| s.parse().ok());
        self.typing.clear();
        self.read_at = Some(Instant::now());
    }

    /// Returns a link the user clicked (themes, calendars, ...) for the bar to open.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, updater: &crate::update::Updater) -> Option<Link> {
        if !self.open {
            return None;
        }
        // Re-read the file now and then, so edits made by hand show up here too.
        if self.read_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            if self.defaults.is_none() {
                self.defaults = config::DEFAULT_TOML.parse().ok();
            }
            self.file = std::fs::read_to_string(config::path()).ok().and_then(|s| s.parse().ok());
            self.read_at = Some(Instant::now());
        }
        // A file dialog finished.
        if let Some(done) = self.dialog.lock().ok().and_then(|mut g| g.take()) {
            self.message = Some(match done {
                DialogDone::Exported(Ok(p)) => (format!("saved to {}", p.display()), false),
                DialogDone::Imported(Ok(name)) => {
                    self.reread();
                    (format!("now using {name} (your old setup is under \"{}\")", config::BACKUP), false)
                }
                DialogDone::Exported(Err(e)) | DialogDone::Imported(Err(e)) => (e, true),
            });
        }
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title("cowbar settings")
            .with_inner_size([720.0, 540.0])
            .with_min_inner_size([580.0, 400.0])
            .with_resizable(true)
            .with_decorations(true);
        let mut link = None;
        let mut close = false;
        ctx.show_viewport_immediate(ViewportId::from_hash_of("cowbar-settings"), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }
            style(ui, pal);
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, pal.base);

            // Sidebar: search, sections, then Profiles and About.
            let side = egui::Rect::from_min_size(rect.min, egui::vec2(170.0, rect.height()));
            ui.painter().rect_filled(side, 0.0, pal.surface0.gamma_multiply(0.6));
            let mut sb = ui.new_child(egui::UiBuilder::new().max_rect(side.shrink(10.0)));
            sb.add_space(4.0);
            sb.label(RichText::new("cowbar").monospace().size(18.0).color(pal.accent));
            sb.label(RichText::new("settings").monospace().size(12.0).color(pal.subtext));
            sb.add_space(10.0);
            sb.add(egui::TextEdit::singleline(&mut self.search).hint_text("search...").desired_width(150.0));
            sb.add_space(10.0);
            let mut nav = |sb: &mut egui::Ui, i: usize, name: &str| {
                let on = i == self.page && self.search.trim().is_empty();
                let (r, resp) = sb.allocate_exact_size(egui::vec2(150.0, 28.0), Sense::click());
                if on || resp.hovered() {
                    sb.painter().rect_filled(r, 5.0, if on { pal.surface1 } else { pal.surface0 });
                }
                sb.painter().text(
                    r.left_center() + egui::vec2(10.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    name,
                    egui::FontId::monospace(13.0),
                    if on { pal.text } else { pal.subtext },
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.page = i;
                    self.search.clear();
                }
            };
            for (i, sec) in SECTIONS.iter().enumerate() {
                nav(&mut sb, i, sec.name);
            }
            sb.add_space(10.0);
            nav(&mut sb, PROFILES, "Profiles");
            nav(&mut sb, CONFIG_FILE, "Config file");
            nav(&mut sb, ABOUT, "About");
            sb.add_space(10.0);
            let (r, resp) = sb.allocate_exact_size(egui::vec2(150.0, 28.0), Sense::click());
            if resp.hovered() {
                sb.painter().rect_filled(r, 5.0, pal.surface0);
            }
            sb.painter().text(
                r.left_center() + egui::vec2(10.0, 0.0),
                egui::Align2::LEFT_CENTER,
                "Donate \u{2665}",
                egui::FontId::monospace(13.0),
                pal.pink,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(DONATE).clicked() {
                open_url(DONATE);
            }
            if self.saved_note.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                let r = side.shrink(10.0);
                sb.painter().text(
                    egui::pos2(r.left() + 10.0, r.bottom() - 6.0),
                    egui::Align2::LEFT_BOTTOM,
                    "saved ✓",
                    egui::FontId::monospace(12.0),
                    pal.green,
                );
                ui.ctx().request_repaint_after(Duration::from_millis(300));
            }

            // The page.
            let main = egui::Rect::from_min_max(egui::pos2(side.right() + 20.0, rect.top() + 16.0), rect.max - egui::vec2(16.0, 12.0));
            let mut mu = ui.new_child(egui::UiBuilder::new().max_rect(main));
            let query = self.search.trim().to_lowercase();
            if !query.is_empty() {
                mu.label(RichText::new(format!("results for \"{}\"", self.search.trim())).monospace().size(18.0).color(pal.text));
                mu.add_space(10.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut mu, |ui| {
                    let mut any = false;
                    // "New" repeats settings found in their own sections: search those only.
                    for sec in SECTIONS.iter().filter(|s| s.name != "New") {
                        for st in sec.settings {
                            let hay = format!("{} {} {} {}", st.label, st.help, st.key, sec.name).to_lowercase();
                            if query.split_whitespace().all(|w| hay.contains(w)) {
                                any = true;
                                ui.label(RichText::new(sec.name).size(11.0).color(pal.subtext));
                                self.row(ui, pal, st);
                                ui.add_space(4.0);
                            }
                        }
                    }
                    if !any {
                        ui.label(RichText::new("nothing matches. Try other words, or open the config file under More.").color(pal.subtext));
                    }
                });
            } else if self.page == PROFILES {
                self.profiles_page(&mut mu, pal);
            } else if self.page == CONFIG_FILE {
                if let Some(l) = self.config_page(&mut mu, pal) {
                    link = Some(l);
                }
            } else if self.page == ABOUT {
                self.about_page(&mut mu, pal, updater);
            } else {
                let sec = &SECTIONS[self.page.min(SECTIONS.len() - 1)];
                mu.label(RichText::new(sec.name).monospace().size(20.0).color(pal.text));
                mu.label(RichText::new(sec.blurb).size(13.0).color(pal.subtext));
                mu.add_space(12.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut mu, |ui| {
                    for st in sec.settings {
                        self.row(ui, pal, st);
                        ui.add_space(4.0);
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        for (label, l) in sec.links {
                            if ui.add(egui::Button::new(RichText::new(*label).monospace().color(pal.text)).fill(pal.surface1)).clicked() {
                                link = Some(*l);
                            }
                        }
                        let changed = sec.settings.iter().any(|st| self.value(st.table, st.key) != self.default_value(st.table, st.key));
                        if changed
                            && ui
                                .add(egui::Button::new(RichText::new("reset this page").monospace().color(pal.subtext)).fill(pal.base))
                                .on_hover_text("Put every setting on this page back to its default.")
                                .clicked()
                        {
                            for st in sec.settings {
                                let _ = config::reset_key(st.table, st.key);
                            }
                            self.reread();
                            self.saved_note = Some(Instant::now());
                        }
                    });
                });
            }
        });
        if close {
            self.open = false;
        }
        link
    }

    fn row(&mut self, ui: &mut egui::Ui, pal: &Palette, st: &Setting) {
        let id = format!("{}.{}", st.table, st.key);
        let cur = self.value(st.table, st.key);
        let changed = cur != self.default_value(st.table, st.key);
        egui::Frame::new()
            .fill(pal.surface0.gamma_multiply(0.5))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(st.label).size(14.0).color(pal.text));
                    // The (i) bubble.
                    ui.label(RichText::new("ⓘ").size(13.0).color(pal.subtext)).on_hover_ui(|ui| {
                        ui.set_max_width(300.0);
                        ui.label(RichText::new(st.help).size(13.0).color(pal.text));
                    });
                    if NEEDS_RESTART.contains(&id.as_str()) {
                        ui.label(RichText::new("restart needed").size(10.0).color(pal.yellow))
                            .on_hover_text("Quit cowbar from its right-click menu and start it again to see this change.");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Back to the default.
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
                        if changed {
                            ui.painter().text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                "↺",
                                egui::FontId::proportional(14.0),
                                if resp.hovered() { pal.accent } else { pal.subtext },
                            );
                            if resp.on_hover_text("back to the default").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                let _ = config::reset_key(st.table, st.key);
                                self.reread();
                                self.saved_note = Some(Instant::now());
                            }
                        }
                        self.control(ui, pal, st, &id, cur);
                    });
                });
            });
    }

    fn profiles_page(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.label(RichText::new("Profiles").monospace().size(20.0).color(pal.text));
        ui.label(RichText::new("Save your whole setup under a name and switch between setups in one click. Before every switch, your current setup is kept as \"before last change\", so nothing is lost.").size(13.0).color(pal.subtext));
        ui.add_space(12.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Save the current setup.
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.profile_name).hint_text("name, like gaming or work").desired_width(220.0));
                if ui.add(egui::Button::new(RichText::new("save current setup").monospace()).fill(pal.surface1)).clicked() {
                    let name = self.profile_name.trim().to_string();
                    self.message = Some(match config::save_profile(&name) {
                        Ok(()) => {
                            self.profile_name.clear();
                            (format!("saved \"{name}\""), false)
                        }
                        Err(e) => (e, true),
                    });
                }
            });
            ui.add_space(10.0);

            // The saved ones.
            let list = config::profiles();
            if list.is_empty() {
                ui.label(RichText::new("no saved setups yet").color(pal.subtext));
            }
            for name in list {
                egui::Frame::new().fill(pal.surface0.gamma_multiply(0.5)).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let backup = name == config::BACKUP;
                        ui.label(RichText::new(&name).size(14.0).color(if backup { pal.subtext } else { pal.text }));
                        if backup {
                            ui.label(RichText::new("ⓘ").color(pal.subtext)).on_hover_text("Made automatically before your last switch, import or reset. Use it to undo.");
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("×").color(pal.subtext)).fill(pal.base)).on_hover_text("delete").clicked() {
                                config::delete_profile(&name);
                            }
                            if ui.add(egui::Button::new(RichText::new("use").monospace()).fill(pal.surface1)).clicked() {
                                self.message = Some(match config::load_profile(&name) {
                                    Ok(()) => {
                                        self.reread();
                                        (format!("now using \"{name}\""), false)
                                    }
                                    Err(e) => (format!("can't use it: {e}"), true),
                                });
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
            ui.add_space(12.0);

            // Files: share or back up.
            ui.label(RichText::new("Share or back up").size(14.0).color(pal.text));
            ui.label(RichText::new("Save your setup as a file, or load one someone gave you.").size(12.0).color(pal.subtext));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("export to a file...").monospace()).fill(pal.surface1)).clicked() {
                    let (slot, ctx) = (self.dialog.clone(), ui.ctx().clone());
                    std::thread::spawn(move || {
                        let done = rfd::FileDialog::new()
                            .set_title("Save cowbar setup")
                            .add_filter("cowbar config", &["toml"])
                            .set_file_name("cowbar-setup.toml")
                            .save_file()
                            .map(|p| std::fs::copy(config::path(), &p).map(|_| p).map_err(|e| format!("can't save: {e}")));
                        if let (Some(d), Ok(mut g)) = (done, slot.lock()) {
                            *g = Some(DialogDone::Exported(d));
                        }
                        ctx.request_repaint();
                    });
                }
                if ui.add(egui::Button::new(RichText::new("import from a file...").monospace()).fill(pal.surface1)).clicked() {
                    let (slot, ctx) = (self.dialog.clone(), ui.ctx().clone());
                    std::thread::spawn(move || {
                        let done = rfd::FileDialog::new()
                            .set_title("Load a cowbar setup")
                            .add_filter("cowbar config", &["toml"])
                            .pick_file()
                            .map(|p| {
                                let text = std::fs::read_to_string(&p).map_err(|e| format!("can't read it: {e}"))?;
                                config::use_config_text(&text).map_err(|e| format!("that isn't a cowbar setup: {e}"))?;
                                Ok(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
                            });
                        if let (Some(d), Ok(mut g)) = (done, slot.lock()) {
                            *g = Some(DialogDone::Imported(d));
                        }
                        ctx.request_repaint();
                    });
                }
            });
            ui.add_space(12.0);

            // Reset everything.
            let armed = self.confirm_reset.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
            let label = if armed { "click again to reset everything" } else { "reset everything to defaults" };
            if ui
                .add(egui::Button::new(RichText::new(label).monospace().color(if armed { pal.base } else { pal.red })).fill(if armed { pal.red } else { pal.base }))
                .on_hover_text("Every setting back to its default. Your theme and linked calendars stay, and your current setup is kept as \"before last change\".")
                .clicked()
            {
                if armed {
                    self.confirm_reset = None;
                    self.message = Some(match config::reset_all() {
                        Ok(()) => {
                            self.reread();
                            ("everything is back to the defaults".into(), false)
                        }
                        Err(e) => (e, true),
                    });
                } else {
                    self.confirm_reset = Some(Instant::now());
                }
            }
            if armed {
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
            if let Some((m, err)) = &self.message {
                ui.add_space(8.0);
                ui.label(RichText::new(m).size(13.0).color(if *err { pal.red } else { pal.green }));
            }
        });
    }

    /// The config file: what it is, where it is, and what only it can do.
    fn config_page(&mut self, ui: &mut egui::Ui, pal: &Palette) -> Option<Link> {
        let mut link = None;
        ui.label(RichText::new("Config file").monospace().size(20.0).color(pal.text));
        ui.label(RichText::new("Everything in these settings is saved in one text file. Edit it by hand if you like: save it and the bar updates within a second. A mistake never breaks the bar: it keeps your last good settings and shows a red \"config error\" pill until it's fixed.").size(13.0).color(pal.subtext));
        ui.add_space(12.0);
        let path = config::path();
        egui::Frame::new().fill(pal.surface0.gamma_multiply(0.5)).corner_radius(6).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(path.display().to_string()).monospace().size(12.0).color(pal.text));
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("open the config file").monospace()).fill(pal.surface1)).clicked() {
                link = Some(Link::ConfigFile);
            }
            if ui.add(egui::Button::new(RichText::new("open its folder").monospace()).fill(pal.surface1)).clicked()
                && let Some(dir) = path.parent()
            {
                open_url(&dir.to_string_lossy());
            }
            if ui
                .add(egui::Button::new(RichText::new("copy the path").monospace()).fill(pal.surface1))
                .clicked()
            {
                ui.ctx().copy_text(path.display().to_string());
                self.saved_note = Some(Instant::now());
            }
        });
        ui.add_space(16.0);
        ui.label(RichText::new("Only in the file").size(14.0).color(pal.text));
        for (what, how) in [
            ("Script pills", "show the output of any command on the bar, like the weather: [custom.weather] with exec, interval, on_click and color"),
            ("Single colors", "change one color of the theme without making a whole theme: the [colors] section"),
            ("Your own clock format", "any date or time layout, with strftime codes like %A %d %B"),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("• {what}:")).size(13.0).color(pal.text));
                ui.label(RichText::new(how).size(13.0).color(pal.subtext));
            });
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Every option in the file has a comment explaining it, with examples to copy.").size(12.0).color(pal.subtext));
        link
    }

    fn about_page(&mut self, ui: &mut egui::Ui, pal: &Palette, updater: &crate::update::Updater) {
        ui.label(RichText::new("cowbar").monospace().size(26.0).color(pal.accent));
        ui.label(RichText::new(format!("version {}", env!("CARGO_PKG_VERSION"))).monospace().size(13.0).color(pal.subtext));
        ui.add_space(6.0);
        ui.label(RichText::new("A waybar-style bar for Windows. Free, no trial, nothing locked.").size(14.0).color(pal.text));
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("check for updates").monospace()).fill(pal.surface1)).clicked() {
                updater.check_now(ui.ctx());
            }
            let status = match updater.checked() {
                Some(crate::update::Checked::Checking) => ("checking…", pal.subtext),
                Some(crate::update::Checked::UpToDate) => ("you have the newest version ✓", pal.green),
                Some(crate::update::Checked::Newer) => ("a new version is out: click the update pill on the bar", pal.yellow),
                Some(crate::update::Checked::Failed) => ("couldn't reach GitHub, try again later", pal.red),
                None => ("", pal.subtext),
            };
            ui.label(RichText::new(status.0).size(13.0).color(status.1));
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            for (label, url) in [("website & themes", WEBSITE), ("GitHub", GITHUB), ("donate ♥", DONATE)] {
                if ui.add(egui::Button::new(RichText::new(label).monospace()).fill(pal.surface1)).on_hover_text(url).clicked() {
                    open_url(url);
                }
            }
        });
        ui.add_space(8.0);
        if ui
            .add(egui::Button::new(RichText::new("open cowbar's folder").monospace().color(pal.subtext)).fill(pal.base))
            .on_hover_text("Your config, themes, reminders and saved setups live here.")
            .clicked()
        {
            if let Some(dir) = config::path().parent() {
                open_url(&dir.to_string_lossy());
            }
        }
    }

    fn control(&mut self, ui: &mut egui::Ui, pal: &Palette, st: &Setting, id: &str, cur: Option<Value>) {
        match &st.kind {
            Kind::BoolNot => {
                let stored = cur.and_then(|v| v.as_bool()).unwrap_or(false);
                if switch(ui, pal, !stored).clicked() {
                    self.write(st.table, st.key, Value::Boolean(!stored));
                }
            }
            Kind::Bool => {
                let on = cur.and_then(|v| v.as_bool()).unwrap_or(false);
                if switch(ui, pal, on).clicked() {
                    self.write(st.table, st.key, Value::Boolean(!on));
                }
            }
            Kind::Int { min, max } => {
                let file_v = cur.and_then(|v| v.as_integer()).unwrap_or(*min) as f64;
                let mut v = *self.dragging.get(id).unwrap_or(&file_v);
                let r = ui.add(egui::Slider::new(&mut v, *min as f64..=*max as f64).step_by(1.0).fixed_decimals(0));
                self.slider_done(st, id, v, r, |x| Value::Integer(x.round() as i64));
            }
            Kind::Float { min, max, step } => {
                let file_v = cur.and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(*min);
                let mut v = *self.dragging.get(id).unwrap_or(&file_v);
                let r = ui.add(egui::Slider::new(&mut v, *min..=*max).step_by(*step));
                self.slider_done(st, id, v, r, Value::Float);
            }
            Kind::Text { hint } => {
                let file_v = cur.and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let buf = self.typing.entry(id.to_string()).or_insert_with(|| file_v.clone());
                let r = ui.add(egui::TextEdit::singleline(buf).hint_text(*hint).desired_width(200.0));
                if !r.has_focus() && !r.lost_focus() && *buf != file_v && !r.changed() {
                    // Changed in the file meanwhile: follow it.
                    *buf = file_v.clone();
                }
                if r.lost_focus() {
                    let v = buf.trim().to_string();
                    if v != file_v {
                        self.write(st.table, st.key, Value::String(v));
                    }
                }
            }
            Kind::Choice(opts) => {
                let file_v = cur.and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let now = chrono::Local::now();
                let label = |val: &str, lab: &str| -> String {
                    if lab.contains("{now}") {
                        lab.replace("{now}", &config::fmt_time(&now, val))
                    } else {
                        lab.to_string()
                    }
                };
                let shown = opts
                    .iter()
                    .find(|(v, _)| *v == file_v)
                    .map(|(v, l)| label(v, l))
                    .unwrap_or_else(|| format!("custom: {file_v}"));
                let mut pick = None;
                egui::ComboBox::from_id_salt(id).selected_text(shown).width(200.0).show_ui(ui, |ui| {
                    for (v, l) in opts.iter() {
                        if ui.selectable_label(*v == file_v, label(v, l)).clicked() {
                            pick = Some(v.to_string());
                        }
                    }
                });
                if let Some(v) = pick
                    && v != file_v
                {
                    self.write(st.table, st.key, Value::String(v));
                }
                let _ = pal;
            }
        }
    }

    fn slider_done(&mut self, st: &Setting, id: &str, v: f64, r: egui::Response, to: impl Fn(f64) -> Value) {
        if r.dragged() {
            self.dragging.insert(id.to_string(), v);
        } else if r.drag_stopped() || (r.changed() && !r.dragged()) {
            self.dragging.remove(id);
            self.write(st.table, st.key, to(v));
        }
    }
}

/// An on/off switch.
fn switch(ui: &mut egui::Ui, pal: &Palette, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(40.0, 22.0), Sense::click());
    let t = ui.ctx().animate_bool(resp.id, on);
    let bg = if on { pal.accent } else { pal.surface1 };
    ui.painter().rect_filled(r, 11.0, bg);
    let x = egui::lerp(r.left() + 11.0..=r.right() - 11.0, t);
    ui.painter().circle_filled(egui::pos2(x, r.center().y), 8.0, if on { pal.base } else { pal.subtext });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The window's widgets in the theme's colors.
fn style(ui: &mut egui::Ui, pal: &Palette) {
    let v = ui.visuals_mut();
    v.override_text_color = Some(pal.text);
    v.panel_fill = pal.base;
    v.window_fill = pal.base;
    v.extreme_bg_color = pal.surface0;
    v.selection.bg_fill = pal.accent.gamma_multiply(0.6);
    v.selection.stroke.color = pal.text;
    v.hyperlink_color = pal.accent;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.bg_fill = pal.surface1;
        w.weak_bg_fill = pal.surface1;
        w.fg_stroke.color = pal.text;
        w.bg_stroke.color = Color32::TRANSPARENT;
    }
    v.widgets.hovered.weak_bg_fill = pal.surface1.gamma_multiply(1.3);
    v.widgets.noninteractive.bg_stroke.color = pal.surface1;
    v.widgets.noninteractive.fg_stroke.color = pal.text;
    v.slider_trailing_fill = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_exists_in_the_default_config() {
        let defaults: toml::Table = config::DEFAULT_TOML.parse().unwrap();
        for sec in SECTIONS {
            for st in sec.settings {
                let v = defaults.get(st.table).and_then(|t| t.as_table()).and_then(|t| t.get(st.key));
                assert!(v.is_some(), "{}.{} is not in the default config", st.table, st.key);
            }
        }
    }
}
