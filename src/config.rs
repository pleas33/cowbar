//! User config: %APPDATA%\cowbar\config.toml, created with defaults on first run.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

use crate::theme::{self, Palette};

pub const DEFAULT_TOML: &str = r##"# cowbar config. Save the file and the bar updates within a second.
# If something is wrong, the bar keeps your last good settings and shows a red
# "config error" pill. Hover it for details, click it to open this file.

# Color theme. Easiest: right-click the bar and pick "Themes" to choose, make or share one.
# Stock: catppuccin-mocha | catppuccin-latte | gruvbox | nord | tokyo-night
# Your own themes are .cowtheme files in %APPDATA%\cowbar\themes; use the file name here.
theme = "catppuccin-mocha"

[bar]
height = 36                    # pixels (restart cowbar to apply)
radius = 3                     # corner rounding of pills; 0 = square
border = true                  # thin line under the bar
font = "CascadiaMono.ttf"      # file name in C:\Windows\Fonts, or a full path
font_size = 13.0
hide_taskbar = true            # hide the Windows taskbar completely, so it can't pop up when the
                               # mouse touches the screen edge (false = Windows auto-hide)
all_monitors = true            # one bar on every monitor
position = "top"               # top or bottom of the screen
taskbar_side = "leave"         # Windows' hidden taskbar: "follow" the bar (windows minimize toward it),
                               # "opposite" edge, or "leave" it where it is
hide_in_fullscreen = true      # the bar slips behind full-screen apps (games, F11 video)
match_windows = true           # Windows follows the theme: title bars, accent color, dark/light
                               # mode (false puts your own Windows colors back)
match_title_bars = true        # ... other apps' title bars
match_dark_mode = true         # ... dark / light mode (browsers follow it: false keeps their look)
match_accent = true            # ... the accent color (browsers use it too)
no_transparency = true         # ... turn off Windows' see-through "Mica" effect behind tabs and title bars
center_titles = false          # (beta) other apps' title text centered, Windows 8 style
minimize_animation = false     # Windows animates minimizing toward the hidden bottom taskbar
                               # (the wrong way); false = windows just vanish and come back

[launcher]
label = "cowbar"               # text on the menu button (right-click it to edit this file)
win_space = true               # Win+Space opens the cowbar menu
block_start = true             # true: a lone Win tap no longer opens the Windows Start menu
                               # (Win+Space replaces the Windows input-language switch)
web_search = "browser"         # search the web from the menu: browser (your browser's own search
                               # engine), google, bing, duckduckgo, brave, off
win_x = true                   # Win+X opens cowbar's menu of Windows tools (false = Windows' own)
show_account = false           # your Windows account (name) at the bottom of cowbar's menu
app_order = "newest"           # apps in the menu before you type: newest (latest installed first), name (A-Z)
                               # or type (games, browsers, chat, media, development, tools)
ai_search = "google"           # ask AI from the menu: google (AI Mode), chatgpt, perplexity, copilot, off
browser = "auto"               # for links and searches: auto (your default, never Edge), chrome, firefox,
                               # brave, opera, vivaldi, zen
                               # (start a search with ? to always search the web)

[workspaces]                   # virtual desktops: "1 2 +" left of the clock
enabled = true
keys = true                    # Win+Ctrl+W close this desktop (never desktop 1), Win+Ctrl+1..9 go to desktop N
                               # (Win+Ctrl+D, new desktop, is Windows' own shortcut and always works)

[tasks]                        # open programs
enabled = true
icon_size = 18
keys = true                    # Win+1..9 = focus the Nth icon on the bar
                               # (replaces Windows' "open taskbar app N" shortcuts; false keeps them)
attention = true               # highlight a program that wants attention (a new message, ...)
theme_icons = false            # beta: draw program icons in one color from the theme
front_in_color = false         # with themed icons, the program in front keeps its own colors
letters = false                # show each program's first letter instead of its icon
hover_names = true             # a small name tag under a pinned app on hover

[clock]
enabled = true
date_format = "%a %d %b"       # chrono/strftime codes; "" hides the date
time_format = "%I:%M %p"       # use "%H:%M" for 24 hour
seconds = false                # show seconds
click_to_change = true         # clicking the time cycles 12 h, 12 h + seconds, 24 h, 24 h + seconds

[media]                        # now playing + controls
enabled = true
max_chars = 30

[cpu]                          # how busy the processor is
enabled = true
style = "full"                 # full: CPU 23%, bare: 23%, speed: CPU 23% 4.2G, graph: a small graph (click the pill to cycle)

[ram]
enabled = true
style = "full"                 # full: RAM 15.0/34G, plain: 15.0/34G, percent: RAM 44%, bare: 44% (click the pill to cycle)

[volume]
enabled = true
keys_media_only = true         # volume keys change only the app playing music (Spotify, a
                               # browser...), not your game; nothing playing = Windows volume

[network]                      # connection, Wi-Fi signal, ping; warns when it drops
enabled = true

[battery]                      # only shown on machines with a battery
enabled = true

[osd]                          # volume and media keys show cowbar's pop-up instead of Windows'
enabled = true

[update]
check = true                   # look for new versions (an update pill appears on the bar)

[calendar]                     # click the clock: a calendar with your reminders
# Show events from other calendars: paste their private iCal link (Google: calendar settings ->
# "Secret address in iCal format"; iPhone: Calendar -> (i) -> Public Calendar -> Share Link).
links = []


# Script modules: show the output of any command as a pill. Copy, uncomment, edit.
# The first line of output is the text; extra lines become the tooltip. Or print JSON:
#   {"text": "hi", "tooltip": "more", "color": "green"}
# color is a theme name (green, red, teal, ...) or #rrggbb. Shown in alphabetical order.
# [custom.weather]
# exec = "curl -s wttr.in?format=3"
# interval = "10m"                      # 30s, 5m, 2h ... (1s to 24h)
# on_click = "start https://wttr.in"    # optional, runs when the pill is clicked
# color = "teal"                        # optional

# Override single colors of the theme (#rrggbb). Remove the leading # of a line to use it.
[colors]
# base = "#1e1e2e"        # bar background
# surface0 = "#313244"    # pill background
# surface1 = "#45475a"    # borders
# text = "#cdd6f4"
# subtext = "#a6adc8"
# accent = "#cba6f7"      # launcher button, selection, media buttons
# pink = "#f5c2e7"        # clock
# red = "#f38ba8"
# yellow = "#f9e2af"      # RAM
# green = "#a6e3a1"       # CPU
# teal = "#94e2d5"        # volume
# lavender = "#b4befe"
# attention = "#f9e2af"   # apps that want attention (a new message, ...)
# icons = "#cdd6f4"       # app icons, when "theme the icons" is on
"##;

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: String,
    pub bar: Bar,
    pub launcher: Launcher,
    pub tasks: Tasks,
    pub workspaces: Workspaces,
    pub clock: Clock,
    pub media: Media,
    pub cpu: Cpu,
    pub ram: Ram,
    pub volume: VolumeCfg,
    pub network: Toggle,
    pub battery: Toggle,
    pub osd: Toggle,
    pub update: Update,
    pub calendar: CalendarCfg,
    pub colors: Colors,
    pub custom: BTreeMap<String, Custom>,
}

#[derive(Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Custom {
    pub enabled: bool,
    pub exec: String,
    pub interval: String,
    pub on_click: Option<String>,
    pub color: Option<String>,
}

impl Default for Custom {
    fn default() -> Self {
        Self {
            enabled: true,
            exec: String::new(),
            interval: "30s".into(),
            on_click: None,
            color: None,
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Bar {
    pub height: i32,
    pub radius: u8,
    pub border: bool,
    pub font: String,
    pub font_size: f32,
    pub hide_taskbar: bool,
    pub all_monitors: bool,
    /// "top" or "bottom".
    pub position: String,
    /// Older name for taskbar_side = "follow"; still read so old configs load.
    pub move_taskbar: bool,
    /// Windows' own (hidden) taskbar: "follow" the bar, the "opposite" edge, or "leave".
    pub taskbar_side: String,
    pub hide_in_fullscreen: bool,
    /// Windows follows the theme: other apps' title bars, the accent color and dark/light mode.
    pub match_windows: bool,
    /// The parts of `match_windows`: other apps' title bars, dark/light mode, the accent color.
    /// Browsers follow dark mode and the accent: turn those off to keep a browser's own look.
    pub match_title_bars: bool,
    pub match_dark_mode: bool,
    pub match_accent: bool,
    /// Turn off Windows' transparency effects (Mica) while cowbar runs.
    pub no_transparency: bool,
    /// (beta) Other apps' title text in the middle of the title bar, Windows 8 style.
    pub center_titles: bool,
    /// Windows' minimize / restore animation (it heads for the hidden bottom taskbar).
    pub minimize_animation: bool,
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Launcher {
    pub label: String,
    pub win_space: bool,
    pub block_start: bool,
    /// Search the web from the menu: google, bing, duckduckgo, brave or off.
    pub web_search: String,
    /// Win+X opens cowbar's menu of Windows tools instead of Windows' own.
    pub win_x: bool,
    /// The Windows account's name at the bottom of the menu (click: account settings).
    pub show_account: bool,
    /// The order of the apps in the menu before you type: `name` (A-Z), `type` (grouped by kind) or `newest` (the most recently
    /// installed first, by when their Start Menu shortcut was made).
    pub app_order: String,
    /// Ask AI from the menu: google (AI Mode), chatgpt, perplexity, copilot or off.
    pub ai_search: String,
    /// Browser for links and searches: auto (the Windows default, never Edge) or a name.
    pub browser: String,
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Tasks {
    pub enabled: bool,
    pub icon_size: f32,
    pub keys: bool,
    /// Highlight programs that flash for attention (a new message, ...).
    pub attention: bool,
    /// Beta: draw program icons in one color from the theme.
    pub theme_icons: bool,
    /// With themed icons, the program in front keeps its own colors.
    pub front_in_color: bool,
    /// Show each program's first letter instead of its icon.
    pub letters: bool,
    /// A small name tag under an icon on hover.
    pub hover_names: bool,
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Clock {
    pub enabled: bool,
    pub date_format: String,
    pub time_format: String,
    /// Show seconds (click the time on the bar to switch).
    pub seconds: bool,
    /// Clicking the time on the bar cycles 12 h, seconds, 24 h.
    pub click_to_change: bool,
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    pub enabled: bool,
    pub max_chars: usize,
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Workspaces {
    pub enabled: bool,
    pub keys: bool,
}

impl Default for Workspaces {
    fn default() -> Self {
        Self {
            enabled: true,
            keys: true,
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Ram {
    pub enabled: bool,
    /// How the RAM pill reads: `full`, `plain`, `percent` or `bare` (see `RAM_STYLES`).
    pub style: String,
}

impl Default for Ram {
    fn default() -> Self {
        Self {
            enabled: true,
            style: "full".into(),
        }
    }
}

/// The RAM pill's looks, in the order a click cycles through them.
pub const RAM_STYLES: [&str; 4] = ["full", "plain", "percent", "bare"];
/// How the CPU pill reads (click the pill to cycle): CPU 23% | 23% | CPU 23% 4.2G | a small graph.
pub const CPU_STYLES: [&str; 4] = ["full", "bare", "speed", "graph"];

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Update {
    pub check: bool,
}

impl Default for Update {
    fn default() -> Self {
        Self { check: true }
    }
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Toggle {
    pub enabled: bool,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub base: Option<String>,
    pub surface0: Option<String>,
    pub surface1: Option<String>,
    pub text: Option<String>,
    pub subtext: Option<String>,
    pub accent: Option<String>,
    pub pink: Option<String>,
    pub red: Option<String>,
    pub yellow: Option<String>,
    pub green: Option<String>,
    pub teal: Option<String>,
    pub lavender: Option<String>,
    pub attention: Option<String>,
    pub icons: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "catppuccin-mocha".into(),
            bar: Bar::default(),
            launcher: Launcher::default(),
            tasks: Tasks::default(),
            workspaces: Workspaces::default(),
            clock: Clock::default(),
            media: Media::default(),
            cpu: Cpu::default(),
            ram: Ram::default(),
            volume: VolumeCfg::default(),
            network: Toggle { enabled: true },
            battery: Toggle { enabled: true },
            osd: Toggle { enabled: true },
            update: Update { check: true },
            calendar: CalendarCfg::default(),
            colors: Colors::default(),
            custom: BTreeMap::new(),
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        Self {
            height: 36,
            radius: 3,
            border: true,
            font: "CascadiaMono.ttf".into(),
            font_size: 13.0,
            hide_taskbar: true,
            all_monitors: true,
            position: "top".into(),
            move_taskbar: false,
            taskbar_side: "leave".into(),
            hide_in_fullscreen: true,
            match_windows: true,
            match_title_bars: true,
            match_dark_mode: true,
            match_accent: true,
            no_transparency: true,
            center_titles: false,
            minimize_animation: false,
        }
    }
}
impl Default for Launcher {
    fn default() -> Self {
        Self {
            label: "cowbar".into(),
            win_space: true,
            block_start: true,
            web_search: "browser".into(),
            win_x: true,
            show_account: false,
            app_order: "newest".into(),
            ai_search: "google".into(),
            browser: "auto".into(),
        }
    }
}
impl Default for Tasks {
    fn default() -> Self {
        Self {
            enabled: true,
            icon_size: 18.0,
            keys: true,
            attention: true,
            theme_icons: false,
            front_in_color: false,
            letters: false,
            hover_names: true,
        }
    }
}
impl Default for Clock {
    fn default() -> Self {
        Self {
            enabled: true,
            date_format: "%a %d %b".into(),
            time_format: "%I:%M %p".into(),
            seconds: false,
            click_to_change: true,
        }
    }
}
impl Default for Media {
    fn default() -> Self {
        Self {
            enabled: true,
            max_chars: 30,
        }
    }
}
impl Default for Toggle {
    fn default() -> Self {
        Self { enabled: true }
    }
}

pub struct Loaded {
    pub cfg: Config,
    pub pal: Palette,
    pub first_run: bool,
}

pub fn path() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("cowbar").join("config.toml")
}

/// Fallback used when the file can't be loaded at startup.
pub fn fallback() -> Loaded {
    Loaded {
        cfg: Config::default(),
        pal: theme::preset("catppuccin-mocha").unwrap(),
        first_run: false,
    }
}

/// Reads the config, creating the commented default file on first run.
pub fn load() -> Result<Loaded, String> {
    let p = path();
    let first_run = !p.exists();
    if first_run {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&p, DEFAULT_TOML)
            .map_err(|e| format!("can't create {}: {e}", p.display()))?;
    }
    let text = std::fs::read_to_string(&p).map_err(|e| format!("can't read config: {e}"))?;
    let cfg: Config = toml::from_str(&text).map_err(short_toml_error)?;
    validate(&cfg)?;
    let pal = resolve(&cfg)?;
    Ok(Loaded {
        cfg,
        pal,
        first_run,
    })
}

/// toml errors are a multi-line snippet; keep the location and the reason.
fn short_toml_error(e: toml::de::Error) -> String {
    let s = e.to_string();
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    match (lines.first(), lines.last()) {
        (Some(a), Some(b)) if lines.len() > 1 => format!("{a}: {b}"),
        _ => s,
    }
}

fn validate(cfg: &Config) -> Result<(), String> {
    if !(16..=120).contains(&cfg.bar.height) {
        return Err(format!(
            "bar.height {} out of range (16-120)",
            cfg.bar.height
        ));
    }
    if !(6.0..=48.0).contains(&cfg.bar.font_size) {
        return Err(format!(
            "bar.font_size {} out of range (6-48)",
            cfg.bar.font_size
        ));
    }
    if !(8.0..=64.0).contains(&cfg.tasks.icon_size) {
        return Err(format!(
            "tasks.icon_size {} out of range (8-64)",
            cfg.tasks.icon_size
        ));
    }
    let probe = theme::preset("catppuccin-mocha").unwrap();
    for (name, c) in &cfg.custom {
        if !c.enabled {
            continue;
        }
        if c.exec.trim().is_empty() {
            return Err(format!("custom.{name}: 'exec' is empty"));
        }
        parse_interval(&c.interval).map_err(|e| format!("custom.{name}: {e}"))?;
        if let Some(col) = &c.color
            && theme::resolve_color(&probe, col).is_none() {
                return Err(format!(
                    "custom.{name}.color: '{col}' is not a theme color name or #rrggbb"
                ));
            }
    }
    Ok(())
}

/// "30s", "5m", "2h" -> Duration (1s to 24h).
pub fn parse_interval(s: &str) -> Result<Duration, String> {
    let t = s.trim();
    let (num, mult) = if let Some(n) = t.strip_suffix('s') {
        (n, 1.0)
    } else if let Some(n) = t.strip_suffix('m') {
        (n, 60.0)
    } else if let Some(n) = t.strip_suffix('h') {
        (n, 3600.0)
    } else {
        return Err(format!("interval '{s}' needs a unit, like 30s, 5m or 2h"));
    };
    let n: f64 = num
        .trim()
        .parse()
        .map_err(|_| format!("interval '{s}' is not a number plus unit (30s, 5m, 2h)"))?;
    let secs = n * mult;
    if !(1.0..=86400.0).contains(&secs) {
        return Err(format!("interval '{s}' must be between 1s and 24h"));
    }
    Ok(Duration::from_secs_f64(secs))
}

/// Rewrite the root `theme = "..."` line in place (everything else, comments included, stays).
pub fn set_theme(name: &str) -> Result<(), String> {
    let p = path();
    let text = std::fs::read_to_string(&p).map_err(|e| format!("can't read config: {e}"))?;
    let new_line = format!("theme = \"{name}\"");
    let mut out: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut done = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            in_table = true;
        }
        let is_theme = !in_table
            && !done
            && t.strip_prefix("theme")
                .is_some_and(|rest| rest.trim_start().starts_with('='));
        if is_theme {
            out.push(new_line.clone());
            done = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !done {
        out.insert(0, new_line);
    }
    let mut body = out.join("\n");
    body.push('\n');
    std::fs::write(&p, body).map_err(|e| format!("can't write config: {e}"))
}

/// Set `key = value` inside `[table]` in place (comments and everything else stay).
pub fn set_key(table: &str, key: &str, value: &str) -> Result<(), String> {
    let p = path();
    let text = std::fs::read_to_string(&p).map_err(|e| format!("can't read config: {e}"))?;
    let new_line = format!("{key} = {value}");
    let header = format!("[{table}]");
    let mut out: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut done = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            if in_table && !done {
                // Leaving the table without seeing the key: add it at the table's end.
                out.push(new_line.clone());
                done = true;
            }
            in_table = t.split('#').next().unwrap_or("").trim() == header;
        }
        let is_key = in_table
            && !done
            && t.strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('='));
        if is_key {
            // Keep a trailing comment on that line.
            let comment = line.find(" #").map(|i| &line[i..]).unwrap_or("");
            out.push(format!("{new_line}{comment}"));
            done = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !done {
        if !in_table {
            out.push(String::new());
            out.push(header);
        }
        out.push(new_line);
    }
    let mut body = out.join("\n");
    body.push('\n');
    std::fs::write(&p, body).map_err(|e| format!("can't write config: {e}"))
}

fn resolve(cfg: &Config) -> Result<Palette, String> {
    let mut p = theme::lookup(&cfg.theme)?;
    macro_rules! ov {
        ($($f:ident),*) => {$(
            if let Some(s) = &cfg.colors.$f {
                p.$f = theme::parse_hex(s).map_err(|e| format!("colors.{}: {e}", stringify!($f)))?;
            }
        )*};
    }
    ov!(
        base, surface0, surface1, text, subtext, accent, pink, red, yellow, green, teal, lavender, attention, icons
    );
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        let list: Vec<String> = theme::FIELDS
            .iter()
            .map(|(f, _)| format!("{f}={}", theme::hex(p.slot(f).unwrap_or_default())))
            .collect();
        eprintln!("cowbar: bar theme '{}': {}", cfg.theme, list.join(" "));
    }
    Ok(p)
}

/// Format a time without panicking on a bad user format string.
pub fn fmt_time(now: &chrono::DateTime<chrono::Local>, fmt: &str) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    if write!(s, "{}", now.format(fmt)).is_err() {
        return "bad format".into();
    }
    s
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct VolumeCfg {
    pub enabled: bool,
    /// The volume keys change only the app that's playing (see `appvol`).
    pub keys_media_only: bool,
}

impl Default for VolumeCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            keys_media_only: true,
        }
    }
}

#[derive(Deserialize, Clone, Default)]
#[serde(default, deny_unknown_fields)]
pub struct CalendarCfg {
    /// iCal links (https:// or webcal://) whose events show in the calendar pop-up.
    pub links: Vec<String>,
}

/// `fmt` with seconds after the minutes ("%I:%M %p" -> "%I:%M:%S %p"), if it has none yet.
pub fn with_seconds(fmt: &str) -> String {
    if fmt.contains("%S") || fmt.contains("%T") || fmt.contains("%X") {
        return fmt.to_string();
    }
    if fmt.contains("%R") {
        return fmt.replacen("%R", "%T", 1);
    }
    match fmt.find("%M") {
        Some(i) => format!("{}:%S{}", &fmt[..i + 2], &fmt[i + 2..]),
        None => format!("{fmt}:%S"),
    }
}

#[cfg(test)]
mod seconds_tests {
    #[test]
    fn seconds_go_right_after_the_minutes() {
        assert_eq!(super::with_seconds("%I:%M %p"), "%I:%M:%S %p");
        assert_eq!(super::with_seconds("%H:%M"), "%H:%M:%S");
        assert_eq!(super::with_seconds("%H:%M:%S"), "%H:%M:%S");
        assert_eq!(super::with_seconds("%R"), "%T");
    }
}

/// Set `key = ["a", "b"]` inside `[table]` (see `set_key`).
pub fn set_list(table: &str, key: &str, items: &[String]) -> Result<(), String> {
    let quoted: Vec<String> = items
        .iter()
        .map(|s| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect();
    set_key(table, key, &format!("[{}]", quoted.join(", ")))
}

// ---------------------------------------------------------------------------------------------
// Profiles: whole configs saved under a name, to switch between (settings window > Profiles).
// ---------------------------------------------------------------------------------------------

/// Where saved profiles live: %APPDATA%\cowbar\profiles\<name>.toml.
pub fn profiles_dir() -> PathBuf {
    path().with_file_name("profiles")
}

/// The backup made before switching, importing or resetting.
pub const BACKUP: &str = "before last change";

fn profile_file(name: &str) -> PathBuf {
    let safe: String = name
        .trim()
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    profiles_dir().join(format!("{safe}.toml"))
}

/// Saved profile names, the backup last.
pub fn profiles() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(profiles_dir())
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "toml") {
                        p.file_stem().map(|s| s.to_string_lossy().into_owned())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| (n == BACKUP, n.to_lowercase()));
    v
}

/// Save the current config as a profile.
pub fn save_profile(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("give it a name first".into());
    }
    std::fs::create_dir_all(profiles_dir()).map_err(|e| e.to_string())?;
    std::fs::copy(path(), profile_file(name)).map(|_| ()).map_err(|e| format!("can't save: {e}"))
}

fn backup_current() -> Result<(), String> {
    std::fs::create_dir_all(profiles_dir()).map_err(|e| e.to_string())?;
    std::fs::copy(path(), profile_file(BACKUP)).map(|_| ()).map_err(|e| format!("can't back up: {e}"))
}

/// Replace the config with `text` (a whole config.toml), backing the current one up first.
/// Refused if it isn't a valid cowbar config.
pub fn use_config_text(text: &str) -> Result<(), String> {
    let cfg: Config = toml::from_str(text).map_err(short_toml_error)?;
    validate(&cfg)?;
    backup_current()?;
    std::fs::write(path(), text).map_err(|e| format!("can't write config: {e}"))
}

/// Switch to a saved profile.
pub fn load_profile(name: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(profile_file(name)).map_err(|e| format!("can't read it: {e}"))?;
    // Switching to the backup makes the current config the new backup: swap, don't lose it.
    use_config_text(&text)
}

pub fn delete_profile(name: &str) {
    let _ = std::fs::remove_file(profile_file(name));
}

/// Everything back to the defaults, keeping the theme and linked calendars (backed up first).
pub fn reset_all() -> Result<(), String> {
    let cur = std::fs::read_to_string(path()).unwrap_or_default();
    let keep: Option<toml::Table> = cur.parse().ok();
    backup_current()?;
    std::fs::write(path(), DEFAULT_TOML).map_err(|e| e.to_string())?;
    if let Some(k) = keep {
        if let Some(t) = k.get("theme").and_then(|v| v.as_str()) {
            let _ = set_theme(t);
        }
        if let Some(links) = k.get("calendar").and_then(|c| c.get("links")).and_then(|l| l.as_array()) {
            let l: Vec<String> = links.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
            let _ = set_list("calendar", "links", &l);
        }
    }
    Ok(())
}

/// One setting back to its default.
pub fn reset_key(table: &str, key: &str) -> Result<(), String> {
    let d: toml::Table = DEFAULT_TOML.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let v = d.get(table).and_then(|t| t.get(key)).ok_or("no default")?;
    set_key(table, key, &v.to_string())
}

/// The clock style after a click on the time: 12 h -> 12 h + seconds -> 24 h -> 24 h + seconds.
pub fn next_clock_style(time_format: &str, seconds: bool) -> (String, bool) {
    let is24 = ["%H", "%R", "%T", "%k"].iter().any(|c| time_format.contains(c));
    match (is24, seconds) {
        (false, false) => (time_format.to_string(), true),
        (false, true) => ("%H:%M".into(), false),
        (true, false) => (time_format.to_string(), true),
        (true, true) => ("%I:%M %p".into(), false),
    }
}

#[cfg(test)]
mod clock_style_tests {
    #[test]
    fn clicking_the_time_goes_round_all_four_styles() {
        let mut s = ("%I:%M %p".to_string(), false);
        let mut seen = vec![s.clone()];
        for _ in 0..4 {
            s = super::next_clock_style(&s.0, s.1);
            seen.push(s.clone());
        }
        assert_eq!(seen[1], ("%I:%M %p".into(), true));
        assert_eq!(seen[2], ("%H:%M".into(), false));
        assert_eq!(seen[3], ("%H:%M".into(), true));
        assert_eq!(seen[4], seen[0]);
    }
}

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Cpu {
    pub enabled: bool,
    /// `full`, `bare`, `speed` or `graph` (see `CPU_STYLES`).
    pub style: String,
}

impl Default for Cpu {
    fn default() -> Self {
        Self { enabled: true, style: "full".into() }
    }
}

impl Bar {
    /// Where Windows' hidden taskbar goes: `taskbar_side`, or "follow" for configs that still
    /// say `move_taskbar = true`.
    pub fn taskbar_side(&self) -> &str {
        if self.taskbar_side == "leave" && self.move_taskbar { "follow" } else { &self.taskbar_side }
    }
}

#[cfg(test)]
mod this_pc {
    /// Run with --ignored: does this PC's own config load?
    #[test]
    #[ignore]
    fn my_config_loads() {
        match super::load() {
            Ok(_) => eprintln!("config loads fine"),
            Err(e) => panic!("config error: {e}"),
        }
    }
}
