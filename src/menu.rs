//! cowbar start menu: searchable launcher for apps and Windows settings, with pins, and power
//! actions, shown as a popup under the bar.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId,
};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

#[derive(Clone)]
enum Kind {
    /// A Start Menu shortcut (.lnk / .url).
    App(PathBuf),
    /// Opened with `start`: an ms-settings: page or an .msc console.
    Open(&'static str),
    /// A classic Control Panel item (main.cpl, powercfg.cpl, ...).
    Control(&'static str),
    /// The typed words asked in an AI chat (Google AI Mode, ChatGPT, ...) in the browser.
    Ai(String),
    /// A web search for the typed words, in the default browser.
    Web(String),
    /// A built-in program started with `start`: shells with no Start Menu .lnk to find (Windows
    /// Terminal is a Store app).
    Exe(&'static str),
}

#[derive(Clone)]
struct Entry {
    name: String,
    lname: String,
    /// Extra search words (lowercase), e.g. "cursor" for the mouse pages.
    kw: String,
    kind: Kind,
    /// Stable key for pins.txt.
    id: String,
    /// When the shortcut was made (seconds since 1970; 0 if unknown): how new the app is.
    added: u64,
}

impl Entry {
    fn is_setting(&self) -> bool {
        !self.is_app()
    }
    fn is_app(&self) -> bool {
        matches!(self.kind, Kind::App(_) | Kind::Exe(_))
    }
}

/// (name, what to open, search words).
const SETTINGS: &[(&str, &str, &str)] = &[
    // System
    (
        "Display",
        "ms-settings:display",
        "screen monitor resolution scale brightness refresh rate hdr orientation",
    ),
    (
        "Night light",
        "ms-settings:nightlight",
        "display blue light color temperature warm",
    ),
    (
        "Sound",
        "ms-settings:sound",
        "audio volume speakers headphones microphone output input devices",
    ),
    (
        "Notifications",
        "ms-settings:notifications",
        "alerts toasts do not disturb",
    ),
    (
        "Power & battery",
        "ms-settings:powersleep",
        "sleep screen timeout power mode energy",
    ),
    (
        "Battery saver",
        "ms-settings:batterysaver",
        "power saving laptop",
    ),
    (
        "Storage",
        "ms-settings:storagesense",
        "disk drive space cleanup temporary files",
    ),
    (
        "Multitasking",
        "ms-settings:multitasking",
        "snap windows desktops alt tab",
    ),
    (
        "Projecting to this PC",
        "ms-settings:project",
        "cast screen miracast",
    ),
    ("Clipboard", "ms-settings:clipboard", "history paste copy"),
    (
        "Remote Desktop",
        "ms-settings:remotedesktop",
        "rdp connect remote",
    ),
    (
        "About",
        "ms-settings:about",
        "pc name specs version windows edition device",
    ),
    (
        "Troubleshoot",
        "ms-settings:troubleshoot",
        "fix problems diagnose",
    ),
    (
        "Recovery",
        "ms-settings:recovery",
        "reset pc restore advanced startup",
    ),
    (
        "Activation",
        "ms-settings:activation",
        "product key license",
    ),
    // Bluetooth & devices
    (
        "Bluetooth & devices",
        "ms-settings:bluetooth",
        "pair wireless add device",
    ),
    ("Printers & scanners", "ms-settings:printers", "print scan"),
    (
        "Mouse",
        "ms-settings:mousetouchpad",
        "cursor pointer buttons primary scroll wheel speed sensitivity dpi click",
    ),
    (
        "Touchpad",
        "ms-settings:devices-touchpad",
        "laptop gestures tap scroll cursor mouse",
    ),
    (
        "Typing",
        "ms-settings:typing",
        "keyboard autocorrect spelling text suggestions",
    ),
    ("Camera", "ms-settings:camera", "webcam"),
    ("Pen & Windows Ink", "ms-settings:pen", "stylus tablet"),
    (
        "AutoPlay",
        "ms-settings:autoplay",
        "removable drives memory card",
    ),
    ("USB", "ms-settings:usb", "ports devices connected charging"),
    // Network
    (
        "Network & internet",
        "ms-settings:network",
        "connection status wifi ethernet",
    ),
    (
        "Wi-Fi",
        "ms-settings:network-wifi",
        "wireless network internet connect",
    ),
    (
        "Ethernet",
        "ms-settings:network-ethernet",
        "wired network cable lan",
    ),
    ("VPN", "ms-settings:network-vpn", "virtual private network"),
    ("Proxy", "ms-settings:network-proxy", "network server"),
    (
        "Airplane mode",
        "ms-settings:network-airplanemode",
        "wireless radio flight",
    ),
    (
        "Mobile hotspot",
        "ms-settings:network-mobilehotspot",
        "share internet tethering",
    ),
    // Personalization
    (
        "Personalization",
        "ms-settings:personalization",
        "customize appearance",
    ),
    (
        "Background",
        "ms-settings:personalization-background",
        "wallpaper desktop picture slideshow",
    ),
    (
        "Colors",
        "ms-settings:colors",
        "accent dark mode light theme transparency",
    ),
    (
        "Themes",
        "ms-settings:themes",
        "appearance desktop icons cursor",
    ),
    (
        "Lock screen",
        "ms-settings:lockscreen",
        "wallpaper sign-in screen saver",
    ),
    (
        "Start",
        "ms-settings:personalization-start",
        "menu pinned recommended folders",
    ),
    (
        "Taskbar",
        "ms-settings:taskbar",
        "icons alignment hide auto-hide tray",
    ),
    ("Fonts", "ms-settings:fonts", "typeface install text"),
    // Apps
    (
        "Installed apps",
        "ms-settings:appsfeatures",
        "uninstall programs remove software features",
    ),
    (
        "Default apps",
        "ms-settings:defaultapps",
        "browser file types associations open with",
    ),
    (
        "Startup apps",
        "ms-settings:startupapps",
        "login boot run automatically",
    ),
    (
        "Optional features",
        "ms-settings:optionalfeatures",
        "windows add feature",
    ),
    // Accounts
    (
        "Your info",
        "ms-settings:yourinfo",
        "account profile picture name microsoft",
    ),
    (
        "Email & accounts",
        "ms-settings:emailandaccounts",
        "add account",
    ),
    (
        "Sign-in options",
        "ms-settings:signinoptions",
        "password pin windows hello fingerprint face",
    ),
    (
        "Other users",
        "ms-settings:otherusers",
        "family add user accounts",
    ),
    (
        "Access work or school",
        "ms-settings:workplace",
        "organization connect",
    ),
    // More pages people look for.
    ("Volume mixer", "ms-settings:apps-volume", "sound app volume output per app mixer"),
    ("Sound devices", "ms-settings:sound-devices", "speakers headphones microphone output input"),
    ("Graphics", "ms-settings:display-advancedgraphics", "gpu graphics performance preference game"),
    ("HDR", "ms-settings:display-hdr", "hdr high dynamic range display video"),
    ("Focus", "ms-settings:quiethours", "focus assist do not disturb dnd quiet hours"),
    ("Backup", "ms-settings:backup", "onedrive back up files restore"),
    ("Phone Link", "ms-settings:mobile-devices", "phone android iphone mobile link"),
    ("Captures", "ms-settings:gaming-captures", "game clips screenshots record capture"),
    ("Find my device", "ms-settings:findmydevice", "lost stolen locate"),
    ("Device encryption", "ms-settings:deviceencryption", "bitlocker encrypt security"),
    ("Windows Insider Program", "ms-settings:windowsinsider", "preview builds beta"),
    ("Delivery optimization", "ms-settings:delivery-optimization", "update download bandwidth"),
    ("Energy recommendations", "ms-settings:energyrecommendations", "power saving eco battery"),
    ("Text input", "ms-settings:personalization-textinput", "touch keyboard emoji themes ime"),
    ("Privacy & security", "ms-settings:privacy-general", "ads advertising id tracking permissions"),
    ("Advanced keyboard settings", "ms-settings:keyboard-advanced", "input method language bar keyboard"),
    // Time & language
    (
        "Date & time",
        "ms-settings:dateandtime",
        "clock timezone time zone sync",
    ),
    (
        "Language & region",
        "ms-settings:regionlanguage",
        "keyboard layout input format country display language",
    ),
    (
        "Speech",
        "ms-settings:speech",
        "voice recognition microphone language",
    ),
    // Gaming
    (
        "Game Bar",
        "ms-settings:gaming-gamebar",
        "xbox overlay capture record",
    ),
    (
        "Game Mode",
        "ms-settings:gaming-gamemode",
        "performance fps gaming",
    ),
    // Accessibility
    (
        "Accessibility",
        "ms-settings:easeofaccess",
        "ease of access",
    ),
    (
        "Text size",
        "ms-settings:easeofaccess-display",
        "bigger larger font accessibility",
    ),
    (
        "Mouse pointer and touch",
        "ms-settings:easeofaccess-mousepointer",
        "cursor size color accessibility",
    ),
    (
        "Text cursor",
        "ms-settings:easeofaccess-textcursor",
        "caret indicator thickness accessibility",
    ),
    (
        "Visual effects",
        "ms-settings:easeofaccess-visualeffects",
        "animations transparency scroll bars accessibility",
    ),
    (
        "Color filters",
        "ms-settings:easeofaccess-colorfilter",
        "color blind grayscale accessibility",
    ),
    (
        "Contrast themes",
        "ms-settings:easeofaccess-highcontrast",
        "high contrast accessibility",
    ),
    (
        "Keyboard accessibility",
        "ms-settings:easeofaccess-keyboard",
        "sticky filter on-screen keys accessibility",
    ),
    (
        "Mouse accessibility",
        "ms-settings:easeofaccess-mouse",
        "mouse keys numeric pad pointer accessibility",
    ),
    (
        "Narrator",
        "ms-settings:easeofaccess-narrator",
        "screen reader accessibility",
    ),
    (
        "Magnifier",
        "ms-settings:easeofaccess-magnifier",
        "zoom accessibility",
    ),
    (
        "Audio accessibility",
        "ms-settings:easeofaccess-audio",
        "mono sound captions accessibility",
    ),
    // Privacy & security
    ("Privacy & security", "ms-settings:privacy", "permissions"),
    (
        "Microphone privacy",
        "ms-settings:privacy-microphone",
        "apps access permission mic",
    ),
    (
        "Camera privacy",
        "ms-settings:privacy-webcam",
        "apps access permission webcam",
    ),
    (
        "Location privacy",
        "ms-settings:privacy-location",
        "apps access permission gps",
    ),
    (
        "Windows Security",
        "ms-settings:windowsdefender",
        "antivirus defender virus protection firewall",
    ),
    // Update
    (
        "Windows Update",
        "ms-settings:windowsupdate",
        "updates install restart patch",
    ),
    // Classic Control Panel and consoles
    (
        "Mouse (classic)",
        "control:main.cpl",
        "cursor pointer buttons double-click scroll wheel speed control panel",
    ),
    (
        "Keyboard (classic)",
        "control:keyboard",
        "repeat rate delay control panel",
    ),
    (
        "Sound (classic)",
        "control:mmsys.cpl",
        "playback recording devices levels control panel",
    ),
    (
        "Power options (classic)",
        "control:powercfg.cpl",
        "plan sleep performance control panel",
    ),
    (
        "Network connections",
        "control:ncpa.cpl",
        "adapters wifi ethernet properties control panel",
    ),
    (
        "System properties",
        "control:sysdm.cpl",
        "advanced environment variables performance computer name",
    ),
    (
        "Programs and features",
        "control:appwiz.cpl",
        "uninstall change program control panel",
    ),
    (
        "Date and time (classic)",
        "control:timedate.cpl",
        "clock zone internet time control panel",
    ),
    (
        "Region (classic)",
        "control:intl.cpl",
        "format number currency control panel",
    ),
    (
        "Game controllers",
        "control:joy.cpl",
        "gamepad joystick calibrate control panel",
    ),
    (
        "Windows Firewall",
        "control:firewall.cpl",
        "network security ports control panel",
    ),
    (
        "Devices and printers",
        "control:printers",
        "control panel hardware",
    ),
    (
        "Device Manager",
        "devmgmt.msc",
        "drivers hardware update disable",
    ),
    (
        "Disk Management",
        "diskmgmt.msc",
        "partitions drives format volumes",
    ),
    (
        "Services",
        "services.msc",
        "background processes start stop",
    ),
    ("Event Viewer", "eventvwr.msc", "logs errors diagnose"),
    ("Task Scheduler", "taskschd.msc", "scheduled tasks automate"),
    (
        "Computer Management",
        "compmgmt.msc",
        "admin tools users groups shared folders",
    ),
];

fn settings_entries() -> Vec<Entry> {
    SETTINGS
        .iter()
        .map(|(name, target, kw)| {
            let (kind, id) = match target.strip_prefix("control:") {
                Some(arg) => (Kind::Control(arg), format!("cpl:{arg}")),
                None => (Kind::Open(target), format!("set:{target}")),
            };
            Entry {
                name: (*name).into(),
                lname: name.to_lowercase(),
                kw: (*kw).into(),
                kind,
                id,
                added: 0,
            }
        })
        .collect()
}

#[derive(Default)]
pub struct Menu {
    pub open: bool,
    /// The monitor the menu opens on.
    pub mon: Mon,
    /// The account chip in the power row (`[launcher] show_account`).
    pub show_account: bool,
    /// `[launcher] app_order`: how the apps are listed before you type.
    pub order: Order,
    query: String,
    entries: Vec<Entry>,
    pins: Vec<String>,
    /// Highlighted row, or none: a freshly opened menu highlights nothing, so a stray Enter just
    /// closes it instead of launching whatever happened to be first.
    sel: Option<usize>,
    seen_focus: bool,
    first_frame: bool,
    /// The menu has drawn once since opening (it shows from then on: no black flash).
    drawn: bool,
    /// Where the cursor was when the menu opened.
    open_cursor: (i32, i32),
    mouse_moved: bool,
    /// The highlight came from hovering (not arrows or typing): it goes when the mouse leaves.
    sel_by_mouse: bool,
    confirm: Option<&'static str>,
    /// The power row shows lock / sleep / restart / shut down (after the power button).
    power_open: bool,
    dbg_focus: Option<bool>,
    /// When the menu last closed.
    closed_at: Option<std::time::Instant>,
    focus_tries: u8,
}

fn walk(dir: &Path, out: &mut Vec<Entry>, depth: u8) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 4 {
                walk(&p, out, depth + 1);
            }
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("lnk") || x.eq_ignore_ascii_case("url"))
        {
            let name = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let l = name.to_lowercase();
            if l.contains("uninstall") || l.starts_with("readme") || l.contains("release notes") {
                continue;
            }
            let id = format!("app:{l}");
            let added = e
                .metadata()
                .ok()
                .and_then(|m| m.created().or_else(|_| m.modified()).ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            out.push(Entry {
                name,
                lname: l,
                kw: String::new(),
                kind: Kind::App(p),
                id,
                added,
            });
        }
    }
}

fn scan() -> Vec<Entry> {
    let mut apps = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Ok(base) = std::env::var(var) {
            walk(
                &Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs"),
                &mut apps,
                0,
            );
        }
    }
    // Shells: Windows Terminal is a Store app with no .lnk, and Command Prompt / PowerShell
    // shortcuts are tucked away, so list them outright.
    let have_wt = std::env::var("LOCALAPPDATA")
        .map(|b| Path::new(&b).join(r"Microsoft\WindowsApps\wt.exe").exists())
        .unwrap_or(false);
    let shells: [(&str, &'static str, &str, bool); 3] = [
        ("Terminal", "wt.exe", "windows terminal shell console cli cmd powershell", have_wt),
        ("Windows PowerShell", "powershell.exe", "terminal shell console cli ps", true),
        ("Command Prompt", "cmd.exe", "terminal shell console cli cmd dos", true),
    ];
    // Real shortcuts win the dedup below, so the shells go in after them.
    apps.sort_by(|a, b| a.lname.cmp(&b.lname));
    apps.dedup_by(|a, b| a.lname == b.lname);
    for (name, exe, kw, ok) in shells {
        let lname = name.to_lowercase();
        if ok && !apps.iter().any(|a| a.lname == lname) {
            apps.push(Entry {
                name: name.into(),
                lname,
                kw: kw.into(),
                kind: Kind::Exe(exe),
                id: format!("exe:{exe}"),
                added: 0,
            });
        }
    }
    apps.sort_by(|a, b| a.lname.cmp(&b.lname));
    apps.dedup_by(|a, b| a.lname == b.lname);
    let mut all = settings_entries();
    all.extend(apps);
    all
}

/// How the apps are listed before you type (`[launcher] app_order`).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Order {
    /// A to Z.
    Name,
    /// The most recently installed first.
    #[default]
    Newest,
    /// Grouped by what kind of program they are, A to Z inside each group.
    Type,
}

impl Order {
    pub fn from_config(s: &str) -> Order {
        match s {
            "name" => Order::Name,
            "type" => Order::Type,
            _ => Order::Newest,
        }
    }
}

/// What kind of program an app is, as far as its name and Start Menu folder tell.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Category {
    Games,
    Browsers,
    Chat,
    Media,
    Dev,
    Tools,
    Other,
}

impl Category {
    fn label(self) -> &'static str {
        match self {
            Category::Games => "games",
            Category::Browsers => "browsers",
            Category::Chat => "chat & social",
            Category::Media => "media & creative",
            Category::Dev => "development",
            Category::Tools => "tools & utilities",
            Category::Other => "other",
        }
    }
}

/// Words (in an app's name or Start Menu folder) that say what it is. The first group that
/// matches wins, in this order.
const CATEGORY_WORDS: &[(Category, &[&str])] = &[
    (
        Category::Games,
        &[
            "steam", "epic games", "riot", "valorant", "league of legends", "counter-strike", "call of duty",
            "apex legends", "fortnite", "minecraft", "lunar client", "faceit", "battle.net", "blizzard",
            "ea app", "origin", "ubisoft", "uplay", "rockstar", "gog galaxy", "roblox", "osu", "overwatch",
            "gunfire", "deadlock", "rocket league", "genshin", "gta", "cs2", "dota", "game", "games", "launcher",
        ],
    ),
    (
        Category::Browsers,
        &["chrome", "firefox", "edge", "brave", "opera", "vivaldi", "zen browser", "tor browser", "browser"],
    ),
    (
        Category::Chat,
        &["discord", "telegram", "whatsapp", "slack", "teams", "zoom", "skype", "signal", "element", "messenger", "yapfast", "twitter", "reddit"],
    ),
    (
        Category::Media,
        &[
            "spotify", "vlc", "obs", "itunes", "audacity", "streamlabs", "wallpaper engine", "handbrake", "gimp",
            "photoshop", "premiere", "after effects", "illustrator", "davinci", "blender", "media player", "foobar",
            "winamp", "kdenlive", "shotcut", "paint", "krita", "spotifast", "capcut", "lightroom", "fl studio",
            "ableton", "reaper", "voicemeeter", "videolan",
        ],
    ),
    (
        Category::Dev,
        &[
            "visual studio", "vs code", "code", "git", "python", "node", "rust", "cargo", "terminal", "powershell",
            "command prompt", "docker", "android studio", "intellij", "pycharm", "cursor", "claude", "java", "unity",
            "unreal", "godot", "postman", "wsl", "ubuntu", "putty", "winscp", "filezilla", "notepad++",
            "software development kit", "sdk", "application verifier", "app cert kit", "desktop apps", "uwp apps",
            "windows kits",
        ],
    ),
    (
        Category::Tools,
        &[
            "7-zip", "winrar", "winzip", "notepad", "calculator", "malwarebytes", "defender", "security", "driver",
            "nvidia", "geforce", "amd", "radeon", "logitech", "g hub", "steelseries", "razer", "corsair", "icue",
            "torrent", "transmission", "qbittorrent", "cleaner", "ccleaner", "everything", "powertoys", "task manager",
            "control panel", "settings", "onedrive", "dropbox", "pulsar", "wootility", "dashboard", "cowbar",
            "monitor", "benchmark", "cpu-z", "gpu-z", "hwinfo", "afterburner", "sensor", "backup", "vpn", "wireguard",
            // What Windows itself puts in the menu.
            "event viewer", "registry editor", "task scheduler", "computer management", "system information",
            "disk cleanup", "file explorer", "character map", "remote desktop", "system configuration",
            "memory diagnostics", "odbc", "iscsi", "component services", "services", "recoverydrive",
            "recovery drive", "steps recorder", "narrator", "magnify", "on-screen keyboard", "voiceaccess",
            "voice access", "livecaptions", "live captions", "dfrgui", "defragment", "run", "lghub", "rawmhub",
            "administrative tools", "windows tools", "windows accessories", "windows system", "accessibility",
        ],
    ),
];

fn category(e: &Entry) -> Category {
    let find = |text: &str| {
        CATEGORY_WORDS
            .iter()
            .find(|(_, words)| words.iter().any(|w| has_word(text, w)))
            .map(|(cat, _)| *cat)
    };
    // The name first ("Wallpaper Engine" is media, though Steam lists it)...
    if let Some(c) = find(&e.lname) {
        return c;
    }
    // ... then the folders the shortcut sits in under Programs (Steam puts its games in "Steam").
    if let Kind::App(p) = &e.kind {
        let path = p.to_string_lossy().to_lowercase();
        if let Some(rest) = path.split(r"start menu\programs\").nth(1) {
            let folders: Vec<&str> = rest.split('\\').rev().skip(1).collect();
            if let Some(c) = find(&folders.join(" ")) {
                return c;
            }
        }
    }
    Category::Other
}

/// `word` in `text`, as whole words (so "git" is not "digital"); a word with a space or dash is
/// matched as is.
fn has_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let start = from + i;
        let end = start + word.len();
        let before = text[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = text[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return true;
        }
        from = start + word.len().max(1);
        if from >= text.len() {
            return false;
        }
    }
    false
}

/// The apps in the order they are listed before you type: A to Z (how `scan` returns them), the
/// most recently installed first, or grouped by type.
fn order_apps(entries: &[Entry], apps: &mut [usize], order: Order) {
    match order {
        Order::Name => {}
        Order::Newest => apps.sort_by(|&a, &b| {
            entries[b].added.cmp(&entries[a].added).then(entries[a].lname.cmp(&entries[b].lname))
        }),
        Order::Type => apps.sort_by(|&a, &b| {
            category(&entries[a]).cmp(&category(&entries[b])).then(entries[a].lname.cmp(&entries[b].lname))
        }),
    }
}

fn pins_path() -> PathBuf {
    crate::config::path().with_file_name("pins.txt")
}

fn load_pins() -> Vec<String> {
    std::fs::read_to_string(pins_path())
        .map(|t| {
            t.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn save_pins(pins: &[String]) {
    let _ = std::fs::write(pins_path(), pins.join("\n"));
}

/// Lower is better; None = no match.
fn score(q: &str, name: &str) -> Option<i32> {
    if name.starts_with(q) {
        return Some(0);
    }
    if let Some(i) = name.find(q) {
        return Some(1 + i as i32);
    }
    // Loose "letters in order" match, only for longer words so short queries stay precise.
    if q.chars().count() >= 3 {
        let mut it = name.chars();
        if q.chars().all(|c| it.any(|n| n == c)) {
            return Some(200);
        }
    }
    None
}

fn better(a: Option<i32>, b: Option<i32>) -> Option<i32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// One search word against an entry's name and keywords.
fn term_score(t: &str, e: &Entry) -> Option<i32> {
    let mut best = score(t, &e.lname);
    for w in e.kw.split_whitespace() {
        if w.starts_with(t) {
            best = better(best, Some(60));
        } else if t.chars().count() >= 3 && w.contains(t) {
            best = better(best, Some(90));
        }
    }
    best
}

/// Does something on the PC match the query by name (each word starts or is part of its name)?
/// Matches only through keywords or loose letters don't count.
fn named_match(entries: &[Entry], query: &str) -> bool {
    let q = query.trim().to_lowercase();
    const FILLER: &[&str] = &["settings", "setting", "options", "option", "windows", "win", "open", "change", "page", "my", "the"];
    let terms: Vec<&str> = q.split_whitespace().filter(|t| !FILLER.contains(t)).collect();
    !terms.is_empty()
        && entries.iter().any(|e| {
            terms.iter().all(|t| e.lname.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(t)) || (t.len() >= 4 && e.lname.contains(t)))
        })
}

/// A question or a sentence: "what is", "how to", "weather tomorrow", "...?".
fn looks_like_web(query: &str) -> bool {
    let q = query.trim().to_lowercase();
    const ASK: &[&str] = &[
        "what", "whats", "what's", "how", "why", "who", "whos", "who's", "when", "where", "which", "is", "are", "can",
        "does", "do", "should", "will", "weather", "define", "meaning", "news", "score", "price", "near",
    ];
    q.ends_with('?') || q.split_whitespace().next().is_some_and(|w| ASK.contains(&w)) || q.split_whitespace().count() >= 4
}

/// Entries matching every word of the query, best first.
fn search(entries: &[Entry], pins: &[String], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    // "taskbar settings", "open sound", "change wallpaper": words like these just say "a Windows
    // setting", so any setting page matches them (when there's a real word to search for too).
    const FILLER: &[&str] = &["settings", "setting", "options", "option", "windows", "win", "open", "change", "page", "my", "the"];
    let has_real = terms.iter().any(|t| !FILLER.contains(t));
    let mut scored: Vec<(i32, bool, usize)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let mut total = 0;
        let mut ok = true;
        for t in &terms {
            if has_real && FILLER.contains(t) && e.is_setting() {
                continue;
            }
            match term_score(t, e) {
                Some(s) => total += s,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            scored.push((total, !pins.contains(&e.id), i));
        }
    }
    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(entries[b.2].is_setting().cmp(&entries[a.2].is_setting()))
            .then(entries[a.2].lname.cmp(&entries[b.2].lname))
    });
    scored.into_iter().map(|(_, _, i)| i).collect()
}

fn run(cmd: &str, args: &[&str]) {
    let _ = std::process::Command::new(cmd)
        .args(args)
        .creation_flags(0x0800_0000)
        .spawn();
}

fn launch(kind: &Kind) {
    match kind {
        Kind::App(path) => {
            let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
        }
        Kind::Open(target) => run("cmd.exe", &["/c", "start", "", target]),
        Kind::Control(arg) => run("control.exe", &[arg]),
        Kind::Exe(exe) => run("cmd.exe", &["/c", "start", "", exe]),
        Kind::Ai(q) => {
            crate::browser::open_url(&ai_url(&ai_engine(), q));
        }
        Kind::Web(q) => {
            let engine = web_engine();
            // "Your browser": its own engine, if it's a browser cowbar knows how to ask.
            if (engine == "browser" || engine.is_empty()) && crate::browser::search(q) {
                return;
            }
            if let Some(url) = web_url(&engine, q) {
                crate::browser::open_url(&url);
            }
        }
    }
}

/// Something picked from an entry's right-click menu.
#[derive(Clone, Copy, PartialEq)]
enum CtxAct {
    Open,
    Admin,
    /// Show the program itself (the shortcut's target) in Explorer.
    Location,
    /// Show the Start Menu shortcut in Explorer.
    Shortcut,
    CopyPath,
    Pin,
    Uninstall,
}

/// Run something through the shell with a verb ("runas" asks Windows for admin). On its own
/// thread: the UAC prompt would otherwise hold up the bar.
fn shell_exec(verb: &'static str, file: PathBuf) {
    std::thread::spawn(move || {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::HSTRING;
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED
                    | windows::Win32::System::Com::COINIT_DISABLE_OLE1DDE,
            )
        };
        unsafe {
            ShellExecuteW(
                None,
                &HSTRING::from(verb),
                &HSTRING::from(file.as_os_str()),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
    });
}

/// Where a .lnk points (None for .url shortcuts and Store-app links with no file target).
fn lnk_target(lnk: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    if !lnk.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
        return None;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(lnk.as_os_str()), STGM_READ)
            .ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        (n > 0 && p.exists()).then_some(p)
    }
}

/// The full path of a built-in program (cmd.exe, wt.exe, ...), from PATH.
fn exe_path(exe: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(exe))
        .find(|p| p.exists())
}

/// Select `p` in an Explorer window.
fn reveal(p: &Path) {
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", p.display()))
        .spawn();
}

/// The program a menu entry runs, if it is a file on disk.
fn entry_program(kind: &Kind) -> Option<PathBuf> {
    match kind {
        Kind::App(lnk) => lnk_target(lnk),
        Kind::Exe(exe) => exe_path(exe),
        _ => None,
    }
}

fn do_ctx(kind: &Kind, act: CtxAct, ctx: &egui::Context) {
    match act {
        CtxAct::Open => launch(kind),
        CtxAct::Admin => match kind {
            Kind::App(p) => shell_exec("runas", p.clone()),
            Kind::Exe(exe) => shell_exec("runas", exe_path(exe).unwrap_or_else(|| PathBuf::from(exe))),
            _ => {}
        },
        CtxAct::Location => {
            if let Some(p) = entry_program(kind) {
                reveal(&p);
            } else if let Kind::App(lnk) = kind {
                reveal(lnk);
            }
        }
        CtxAct::Shortcut => {
            if let Kind::App(lnk) = kind {
                reveal(lnk);
            }
        }
        CtxAct::CopyPath => {
            let p = entry_program(kind).or_else(|| match kind {
                Kind::App(lnk) => Some(lnk.clone()),
                _ => None,
            });
            if let Some(p) = p {
                ctx.copy_text(p.display().to_string());
            }
        }
        CtxAct::Uninstall => run("cmd.exe", &["/c", "start", "", "ms-settings:appsfeatures"]),
        CtxAct::Pin => {}
    }
}

/// Windows only lets the process that last got input take the foreground.
fn grab_focus() {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
    use windows::core::PCWSTR;
    let title: Vec<u16> = "cowbar-menu"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let Ok(h) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) else {
            return;
        };
        if h.0.is_null() {
            return;
        }
        // Join the focused app's input for a moment, which lets this window take the foreground.
        // (No fake key presses: a stream of them right after a Win tap gets Windows' Start to
        // open on its own.)
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId};
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        let joined = fg_thread != 0 && fg_thread != me
            && windows::Win32::System::Threading::AttachThreadInput(fg_thread, me, true).as_bool();
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        if joined {
            let _ = windows::Win32::System::Threading::AttachThreadInput(fg_thread, me, false);
        }
    }
}

/// "class 'title' (exe)" of the foreground window, for debug logs.
fn foreground_desc() -> String {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    };
    unsafe {
        let h = GetForegroundWindow();
        let mut cls = [0u16; 128];
        let mut title = [0u16; 128];
        let n = GetClassNameW(h, &mut cls) as usize;
        let t = GetWindowTextW(h, &mut title) as usize;
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        format!(
            "{} '{}' (pid {pid})",
            String::from_utf16_lossy(&cls[..n]),
            String::from_utf16_lossy(&title[..t])
        )
    }
}

fn dbg_close(why: &str) {
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!("cowbar: menu closing: {why}");
    }
}

/// The cursor in physical screen pixels.
fn cursor_pos() -> (i32, i32) {
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

fn power(action: &str) {
    match action {
        "lock" => run("rundll32.exe", &["user32.dll,LockWorkStation"]),
        "sleep" => run("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
        "restart" => run("shutdown.exe", &["/r", "/t", "0"]),
        "shutdown" => run("shutdown.exe", &["/s", "/t", "0"]),
        "account" => {
            let _ = std::process::Command::new("explorer.exe").arg("ms-settings:yourinfo").spawn();
        }
        _ => {}
    }
}

/// The signed-in account's display name (a Microsoft account's full name), else the user name.
fn account_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let ok = unsafe { GetUserNameExW(NameDisplay, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len) };
        if ok && len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            std::env::var("USERNAME").unwrap_or_default()
        }
    })
    .clone()
}

impl Menu {
    /// The Win key went down very recently.
    fn win_just_pressed() -> bool {
        let win = crate::hotkey::last_win_down_ms();
        win != 0 && crate::hotkey::now_ms().saturating_sub(win) < 1500
    }

    /// Did the user just take focus somewhere else themselves: a real mouse click in the last 400
    /// ms (clicking outside the menu), or Alt held (Alt+Tab)?
    fn user_left() -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
        crate::hotkey::poll_click();
        let clicked = crate::hotkey::ms_since_click().is_some_and(|ms| ms < 400);
        let alt = unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } as u16 & 0x8000 != 0;
        clicked || alt
    }

    pub fn toggle(&mut self) {
        if self.open {
            dbg_close("toggle");
            self.open = false;
            self.closed_at = Some(std::time::Instant::now());
        } else if self
            .closed_at
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500))
            && !Self::win_just_pressed()
        {
            // Just closed by losing focus to a click; this is the tail of the same click.
        } else {
            self.open = true;
            crate::hotkey::forget_clicks();
            self.query.clear();
            self.entries = scan();
            self.pins = load_pins();
            self.sel = None;
            self.seen_focus = false;
            self.first_frame = true;
            self.drawn = false;
            self.open_cursor = cursor_pos();
            self.mouse_moved = false;
            self.sel_by_mouse = false;
            self.focus_tries = 40;
            self.confirm = None;
            self.power_open = false;
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        bar_height: i32,
        pal: &Palette,
    ) {
        if !self.open {
            return;
        }
        crate::hotkey::poll_click();
        let s = self.mon.scale;
        let x_px = self.mon.left + (6.0 * s) as i32;
        let y_px = self.mon.top + bar_height + (4.0 * s) as i32;
        let pos = egui::pos2(x_px as f32 / s, y_px as f32 / s);
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title("cowbar-menu")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(pos)
            .with_inner_size([440.0, 514.0])
            // Hidden for its very first frame: a new window is black until it has drawn once,
            // which flashed like a console window on every Win press.
            .with_visible(self.drawn);
        let first_show = !self.drawn;

        let mut close = false;
        appbar::place_popup("cowbar-menu", self.mon, x_px, y_px, 440.0, 514.0);
        if self.focus_tries > 0 && !self.seen_focus {
            grab_focus();
            self.focus_tries -= 1;
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let mut to_launch: Option<Kind> = None;
        let mut act: Option<&'static str> = None;
        let mut toggle_pin: Option<String> = None;
        let mut ctx_pick: Option<(Kind, CtxAct)> = None;

        if !self.mouse_moved && cursor_pos() != self.open_cursor {
            self.mouse_moved = true;
        }
        let hover_ok = self.mouse_moved;
        ctx.show_viewport_immediate(ViewportId::from_hash_of("cowbar-menu"), builder, |ui, _| {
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
                // Losing focus means the user clicked elsewhere: close.
                Some(false) if self.seen_focus => {
                    // Close only when the user moved on: a click elsewhere, or switching away from
                    // the keyboard.
                    if Self::win_just_pressed() || !Self::user_left() {
                        self.seen_focus = false;
                        self.focus_tries = 20;
                    } else {
                        dbg_close("focus lost to a click/alt");
                        close = true;
                    }
                }
                _ => {}
            }
            if std::env::var_os("COWBAR_DEBUG").is_some() {
                let f = ui.input(|i| i.viewport().focused);
                if f != self.dbg_focus {
                    eprintln!("cowbar: menu focused={f:?} seen_focus={}", self.seen_focus);
                    if f == Some(false) {
                        eprintln!("cowbar: focus went to {}", foreground_desc());
                    }
                    self.dbg_focus = f;
                }
            }
            if ui.input(|i| i.viewport().close_requested()) {
                dbg_close("close requested");
                close = true;
            }

            // Empty query: pinned items first, then every app.
            let searching = !self.query.trim().is_empty();
            let mut pinned_n = 0;
            let engine = web_engine();
            let web_on = engine_name(&engine).is_some();
            let hits: Vec<usize> = if searching {
                // "?words" is always a web search; otherwise the web row comes after the matches
                // (and is the one picked when nothing on the PC matches).
                let forced = self.query.trim_start().starts_with('?');
                let mut h = if forced {
                    Vec::new()
                } else {
                    let mut h = search(&self.entries, &self.pins, &self.query);
                    h.truncate(80);
                    h
                };
                if web_on && !web_query(&self.query).is_empty() {
                    // A question with nothing on the PC matching it by name ("weather" only matches
                    // Firewall's letters loosely): the web search comes first and is picked.
                    if forced || (looks_like_web(&self.query) && !named_match(&self.entries, &self.query)) {
                        h.insert(0, WEB_ROW);
                    } else {
                        h.push(WEB_ROW);
                    }
                }
                if ai_on() && !web_query(&self.query).is_empty() {
                    h.push(AI_ROW);
                }
                h
            } else {
                let mut h: Vec<usize> = self
                    .pins
                    .iter()
                    .filter_map(|id| self.entries.iter().position(|e| &e.id == id))
                    .collect();
                pinned_n = h.len();
                let mut apps: Vec<usize> = (0..self.entries.len())
                    .filter(|&i| self.entries[i].is_app() && !self.pins.contains(&self.entries[i].id))
                    .collect();
                order_apps(&self.entries, &mut apps, self.order);
                h.extend(apps);
                h
            };
            // Nothing is highlighted while the search box is empty, so Enter is a safe way out.
            if hits.is_empty() {
                self.sel = None;
            } else if searching && self.sel.is_none() {
                self.sel = Some(0);
                self.sel_by_mouse = false;
            } else if self.sel.is_some_and(|s| s >= hits.len()) {
                self.sel = Some(hits.len() - 1);
            }

            let mut moved = false;
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) && !hits.is_empty()
            {
                self.sel = Some(match self.sel {
                    None => 0,
                    Some(s) if s + 1 < hits.len() => s + 1,
                    Some(s) => s,
                });
                self.sel_by_mouse = false;
                moved = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp))
                && let Some(s) = self.sel
                && s > 0
            {
                self.sel = Some(s - 1);
                self.sel_by_mouse = false;
                moved = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                dbg_close("escape");
                close = true;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::P))
                && let Some(i) = self.sel.and_then(|s| hits.get(s)) {
                    if *i < AI_ROW {
                        toggle_pin = Some(self.entries[*i].id.clone());
                    }
                }
            // Enter launches the highlighted entry, and closes the menu either way: with nothing
            // highlighted it is just a way out.
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                if let Some(i) = self.sel.and_then(|s| hits.get(s)) {
                    to_launch = Some(if *i == AI_ROW {
                        Kind::Ai(web_query(&self.query).to_string())
                    } else if *i == WEB_ROW {
                        Kind::Web(web_query(&self.query).to_string())
                    } else {
                        self.entries[*i].kind.clone()
                    });
                }
                dbg_close("enter");
                close = true;
            }

            let inner = rect.shrink(10.0);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            let ui = &mut child;

            // Search box, with a close button to its right.
            let close_w = 30.0;
            // Theme colors, with whichever text color stands out most against the box.
            let field_bg = pal.surface0;
            let typed = crate::theme::contrasting(field_bg, &[pal.text, pal.base]);
            let te = egui::TextEdit::singleline(&mut self.query)
                .background_color(field_bg)
                .text_color(typed)
                .hint_text(egui::RichText::new(if web_on { "search apps, settings or the web..." } else { "search apps and settings..." }).color(pal.subtext))
                .desired_width(ui.available_width() - close_w - 6.0)
                .margin(egui::Margin::symmetric(8, 6));
            let r = ui.add(te);
            let close_rc = egui::Rect::from_min_size(
                egui::pos2(inner.right() - close_w, r.rect.top()),
                egui::vec2(close_w, r.rect.height()),
            );
            let cr = ui.interact(close_rc, ui.scope_id().with("close"), Sense::click());
            ui.painter().rect_filled(
                close_rc,
                3.0,
                if cr.hovered() { pal.red } else { pal.surface0 },
            );
            let xc = close_rc.center();
            let xs = 4.5;
            let stroke = egui::Stroke::new(
                1.6,
                if cr.hovered() { pal.base } else { pal.subtext },
            );
            ui.painter().line_segment(
                [xc + egui::vec2(-xs, -xs), xc + egui::vec2(xs, xs)],
                stroke,
            );
            ui.painter().line_segment(
                [xc + egui::vec2(-xs, xs), xc + egui::vec2(xs, -xs)],
                stroke,
            );
            if cr
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("close (Esc)")
                .clicked()
            {
                close = true;
            }
            if self.first_frame {
                r.request_focus();
                self.first_frame = false;
            }
            if r.changed() {
                self.sel = None;
            }
            ui.add_space(8.0);

            // Results.
            let list_h = inner.height() - 108.0;
            egui::ScrollArea::vertical()
                .max_height(list_h)
                .min_scrolled_height(list_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut any_hovered = false;
                    if hits.is_empty() {
                        ui.label(egui::RichText::new("no matches").color(pal.subtext));
                    }
                    for (row, i) in hits.iter().enumerate() {
                        // Section labels in the unfiltered view only.
                        let header: Option<&str> = if searching {
                            None
                        } else if pinned_n > 0 && row == 0 {
                            Some("pinned")
                        } else if row >= pinned_n && self.order == Order::Type {
                            // A label above each group of the same kind.
                            let c = category(&self.entries[*i]);
                            (row == pinned_n || category(&self.entries[hits[row - 1]]) != c).then(|| c.label())
                        } else if pinned_n > 0 && row == pinned_n {
                            Some("apps")
                        } else {
                            None
                        };
                        if let Some(text) = header {
                            ui.label(egui::RichText::new(text).size(11.0).color(pal.subtext));
                        }
                        if *i == WEB_ROW {
                            // The web search row: its own look, so it's clearly not an app.
                            let q = web_query(&self.query).to_string();
                            let name = engine_name(&engine).unwrap_or("the web");
                            if let Some(k) = web_row(ui, pal, row, self.sel, moved, hover_ok, "⌕", &format!("search {name} for"), &q, "web ↗") {
                                match k {
                                    RowEvent::Hovered => {
                                        any_hovered = true;
                                        self.sel = Some(row);
                                        self.sel_by_mouse = true;
                                    }
                                    RowEvent::HoveredStill => any_hovered = true,
                                    RowEvent::Clicked => to_launch = Some(Kind::Web(q)),
                                }
                            }
                            continue;
                        }
                        if *i == AI_ROW {
                            let q = web_query(&self.query).to_string();
                            let name = ai_name(&ai_engine());
                            if let Some(k) = web_row(ui, pal, row, self.sel, moved, hover_ok, "✦", &format!("ask {name} about"), &q, "AI ↗") {
                                match k {
                                    RowEvent::Hovered => {
                                        any_hovered = true;
                                        self.sel = Some(row);
                                        self.sel_by_mouse = true;
                                    }
                                    RowEvent::HoveredStill => any_hovered = true,
                                    RowEvent::Clicked => to_launch = Some(Kind::Ai(q)),
                                }
                            }
                            continue;
                        }
                        let e = &self.entries[*i];
                        let pinned = self.pins.contains(&e.id);
                        let (rc, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 26.0),
                            Sense::click(),
                        );
                        let selected = Some(row) == self.sel;
                        if selected {
                            ui.painter().rect_filled(rc, 3.0, pal.surface0);
                            if moved {
                                resp.scroll_to_me(None);
                            }
                        } else if hover_ok && resp.hovered() {
                            ui.painter()
                                .rect_filled(rc, 3.0, pal.surface0.gamma_multiply(0.5));
                        }
                        if selected {
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    rc.min + egui::vec2(0.0, 4.0),
                                    egui::vec2(3.0, rc.height() - 8.0),
                                ),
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

                        // Right side: a "setting" tag, then the pin control.
                        let pin_rc = egui::Rect::from_min_max(
                            egui::pos2(rc.right() - 62.0, rc.top()),
                            rc.right_bottom(),
                        );
                        if e.is_setting() {
                            ui.painter().text(
                                egui::pos2(pin_rc.left() - 4.0, rc.center().y),
                                Align2::RIGHT_CENTER,
                                "setting",
                                FontId::monospace(10.0),
                                pal.subtext,
                            );
                        }
                        let over_pin = ui
                            .input(|i| i.pointer.hover_pos())
                            .is_some_and(|p| pin_rc.contains(p));
                        if pinned || selected || (hover_ok && resp.hovered()) {
                            let (label, col) = if pinned {
                                (if over_pin { "unpin" } else { "pinned" }, pal.accent)
                            } else {
                                ("pin", if over_pin { pal.pink } else { pal.subtext })
                            };
                            ui.painter().text(
                                egui::pos2(rc.right() - 8.0, rc.center().y),
                                Align2::RIGHT_CENTER,
                                label,
                                FontId::monospace(11.0),
                                col,
                            );
                        }
                        if resp.hovered() {
                            any_hovered = true;
                        }
                        if hover_ok && resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                            self.sel = Some(row);
                            self.sel_by_mouse = true;
                        }
                        // Right-click: open, run as admin, file location, ...
                        let is_app = e.is_app();
                        let is_lnk = matches!(&e.kind, Kind::App(p) if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")));
                        let can_admin = is_lnk || matches!(e.kind, Kind::Exe(_));
                        let kind = e.kind.clone();
                        let id = e.id.clone();
                        resp.context_menu(|ui| {
                            ui.set_min_width(190.0);
                            let mut item = |ui: &mut egui::Ui, label: &str, a: CtxAct| {
                                if ui.button(label).clicked() {
                                    ctx_pick = Some((kind.clone(), a));
                                    ui.close();
                                }
                            };
                            item(ui, "Open", CtxAct::Open);
                            if can_admin {
                                item(ui, "Run as administrator", CtxAct::Admin);
                            }
                            if is_app {
                                ui.separator();
                                item(ui, "Open file location", CtxAct::Location);
                                if is_lnk {
                                    item(ui, "Open shortcut location", CtxAct::Shortcut);
                                }
                                item(ui, "Copy path", CtxAct::CopyPath);
                            }
                            ui.separator();
                            item(ui, if pinned { "Unpin" } else { "Pin to top" }, CtxAct::Pin);
                            if matches!(kind, Kind::App(_)) {
                                item(ui, "Uninstall...", CtxAct::Uninstall);
                            }
                        });
                        if ctx_pick.as_ref().is_some_and(|(_, a)| *a == CtxAct::Pin) {
                            ctx_pick = None;
                            toggle_pin = Some(id);
                        }
                        if resp.clicked() {
                            let on_pin = ui
                                .input(|i| i.pointer.interact_pos())
                                .is_some_and(|p| pin_rc.contains(p));
                            if on_pin {
                                toggle_pin = Some(e.id.clone());
                            } else {
                                to_launch = Some(e.kind.clone());
                            }
                        }
                    }
                    // Mouse left the list: a highlight it made goes with it, so Enter just closes
                    // again.
                    if self.sel_by_mouse && !any_hovered {
                        self.sel = None;
                        self.sel_by_mouse = false;
                    }
                });

            // Power row pinned to the bottom.
            let row_rect = egui::Rect::from_min_max(
                egui::pos2(inner.left(), inner.bottom() - 34.0),
                inner.right_bottom(),
            );
            ui.painter().line_segment(
                [
                    row_rect.left_top() - egui::vec2(0.0, 6.0),
                    row_rect.right_top() - egui::vec2(0.0, 6.0),
                ],
                egui::Stroke::new(1.0, pal.surface0),
            );
            let mut prow = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            // Your account (if shown) and a small power button at the right, which opens a
            // little list above it: lock, sleep, restart, shut down.
            let pw = 30.0;
            if self.show_account {
                // Your account: a letter in a circle and the full name. Click: account page.
                let name = account_name();
                let aw = row_rect.width() - pw - 6.0;
                let (rc, resp) = prow.allocate_exact_size(egui::vec2(aw, 28.0), Sense::click());
                if resp.hovered() {
                    prow.painter().rect_filled(rc, 3.0, pal.surface0);
                }
                let c = egui::pos2(rc.left() + 14.0, rc.center().y);
                prow.painter().circle_filled(c, 10.0, pal.surface1);
                let initial: String = name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                prow.painter().text(c, Align2::CENTER_CENTER, initial, FontId::monospace(12.0), pal.text);
                let max = ((aw - 40.0) / 7.3).max(4.0) as usize;
                let shown = if name.chars().count() > max {
                    format!("{}…", name.chars().take(max - 1).collect::<String>())
                } else {
                    name.clone()
                };
                prow.painter().text(egui::pos2(rc.left() + 30.0, rc.center().y), Align2::LEFT_CENTER, shown, FontId::monospace(12.0), pal.text);
                if resp.on_hover_text(&name).clicked() {
                    act = Some("account");
                }
                prow.add_space(6.0);
            } else {
                prow.add_space(row_rect.width() - pw);
            }
            let (prc, presp) = prow.allocate_exact_size(egui::vec2(pw, 28.0), Sense::click());
            let lit = presp.hovered() || self.power_open;
            if lit {
                prow.painter().rect_filled(prc, 3.0, pal.surface0);
            }
            icon(prow.painter(), prc.center(), '\u{E7E8}', 15.0, if lit { pal.red } else { pal.subtext });
            if presp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("power").clicked() {
                self.power_open = !self.power_open;
                self.confirm = None;
            }
            if !self.power_open {
                return;
            }
            // The list, just above the button.
            const ROW: f32 = 30.0;
            let items = [
                ("lock", '\u{E72E}', "Lock", "Lock", pal.text),
                ("sleep", '\u{E708}', "Sleep", "Sleep", pal.text),
                ("restart", '\u{E777}', "Restart", "Restart now?", pal.yellow),
                ("shutdown", '\u{E7E8}', "Shut down", "Shut down now?", pal.red),
            ];
            let panel = egui::Rect::from_min_size(
                egui::pos2(row_rect.right() - 170.0, row_rect.top() - 8.0 - items.len() as f32 * ROW - 8.0),
                egui::vec2(170.0, items.len() as f32 * ROW + 8.0),
            );
            let p = ui.painter();
            p.rect_filled(panel, 4.0, pal.base);
            p.rect_stroke(panel, 4.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
            let mut inside = false;
            for (i, (key, glyph, label, ask, col)) in items.into_iter().enumerate() {
                let rc = egui::Rect::from_min_size(panel.min + egui::vec2(4.0, 4.0 + i as f32 * ROW), egui::vec2(panel.width() - 8.0, ROW - 2.0));
                let r = ui.interact(rc, ui.scope_id().with(("power", key)), Sense::click());
                inside |= r.hovered();
                let asked = self.confirm == Some(key);
                if asked {
                    p.rect_filled(rc, 3.0, col.gamma_multiply(0.25));
                } else if r.hovered() {
                    p.rect_filled(rc, 3.0, pal.surface0);
                }
                let fg = if asked || key == "shutdown" || key == "restart" { col } else { pal.text };
                icon(p, egui::pos2(rc.left() + 16.0, rc.center().y), glyph, 14.0, fg);
                p.text(egui::pos2(rc.left() + 34.0, rc.center().y), Align2::LEFT_CENTER, if asked { ask } else { label }, FontId::monospace(12.0), fg);
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    // Restart and shut down ask once more first.
                    if matches!(key, "restart" | "shutdown") && !asked {
                        self.confirm = Some(key);
                    } else {
                        act = Some(key);
                        self.power_open = false;
                    }
                }
            }
            // A click anywhere else closes the list.
            if !inside && !presp_hovered(&prc, ui) && ui.input(|i| i.pointer.any_click()) {
                self.power_open = false;
                self.confirm = None;
            }
        });
        // Drawn once while hidden: show it now, with its contents.
        self.drawn = true;
        if first_show {
            ctx.request_repaint();
        }

        if let Some(id) = toggle_pin {
            if let Some(pos) = self.pins.iter().position(|p| *p == id) {
                self.pins.remove(pos);
            } else {
                self.pins.push(id);
            }
            save_pins(&self.pins);
        }
        if let Some((kind, a)) = ctx_pick {
            do_ctx(&kind, a, ctx);
            close = true;
        }
        if let Some(kind) = to_launch {
            launch(&kind);
            close = true;
        }
        if let Some(a) = act {
            power(a);
            close = true;
        }
        appbar::place_popup("cowbar-menu", self.mon, x_px, y_px, 440.0, 514.0);
        if close {
            self.open = false;
            self.closed_at = Some(std::time::Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(entries: &[Entry], hits: &[usize]) -> Vec<String> {
        hits.iter().map(|i| entries[*i].name.clone()).collect()
    }

    fn app(name: &str, added: u64) -> Entry {
        Entry {
            name: name.into(),
            lname: name.to_lowercase(),
            kw: String::new(),
            kind: Kind::Exe("x.exe"),
            id: format!("app:{}", name.to_lowercase()),
            added,
        }
    }

    #[test]
    fn newest_first_lists_the_latest_installed_on_top() {
        // scan() returns apps A to Z.
        let entries = vec![app("Alpha", 100), app("Bravo", 300), app("Charlie", 200), app("Delta", 300)];
        let mut apps: Vec<usize> = (0..entries.len()).collect();
        order_apps(&entries, &mut apps, Order::Name);
        assert_eq!(names(&entries, &apps), ["Alpha", "Bravo", "Charlie", "Delta"]);
        order_apps(&entries, &mut apps, Order::Newest);
        // Same age: by name.
        assert_eq!(names(&entries, &apps), ["Bravo", "Delta", "Charlie", "Alpha"]);
    }

    #[test]
    fn by_type_groups_the_apps_and_sorts_each_group_a_to_z() {
        let entries: Vec<Entry> = [
            "Zen Browser", "Discord", "Apex Legends", "VLC media player", "Visual Studio Code", "7-Zip",
            "Google Chrome", "Counter-Strike", "Lunar Client", "Spotify", "Digital Gadget", "OBS Studio",
        ]
        .iter()
        .map(|n| app(n, 0))
        .collect();
        let mut apps: Vec<usize> = (0..entries.len()).collect();
        order_apps(&entries, &mut apps, Order::Type);
        let by: Vec<(Category, &str)> = apps.iter().map(|&i| (category(&entries[i]), entries[i].name.as_str())).collect();
        assert_eq!(
            by,
            [
                (Category::Games, "Apex Legends"),
                (Category::Games, "Counter-Strike"),
                (Category::Games, "Lunar Client"),
                (Category::Browsers, "Google Chrome"),
                (Category::Browsers, "Zen Browser"),
                (Category::Chat, "Discord"),
                (Category::Media, "OBS Studio"),
                (Category::Media, "Spotify"),
                (Category::Media, "VLC media player"),
                (Category::Dev, "Visual Studio Code"),
                (Category::Tools, "7-Zip"),
                // "git" is not in "digital".
                (Category::Other, "Digital Gadget"),
            ]
        );
    }

    #[test]
    fn steam_shortcuts_and_game_folders_are_games() {
        let mk = |p: &str| Entry {
            name: "Some Title".into(),
            lname: "some title".into(),
            kw: String::new(),
            kind: Kind::App(PathBuf::from(p)),
            id: "app:x".into(),
            added: 0,
        };
        assert_eq!(category(&mk(r"C:\Users\u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Steam\Some Title.url")), Category::Games);
        assert_eq!(category(&mk(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Games\Some Title.lnk")), Category::Games);
        assert_eq!(category(&mk(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Some Title.lnk")), Category::Other);
        // An internet shortcut is not a game by itself (Git's FAQ page).
        assert_eq!(category(&mk(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Git\Some Title.url")), Category::Dev);
        assert_eq!(category(&mk(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Some Title.url")), Category::Other);
    }

    /// `cargo test print_categories -- --ignored --nocapture`: how this PC's apps are grouped.
    #[test]
    #[ignore]
    fn print_categories_of_this_pc() {
        let entries = scan();
        let mut apps: Vec<usize> = (0..entries.len()).filter(|&i| entries[i].is_app()).collect();
        order_apps(&entries, &mut apps, Order::Type);
        for i in apps {
            println!("{:<18} {}", category(&entries[i]).label(), entries[i].name);
        }
    }

    #[test]
    fn app_order_values() {
        assert_eq!(Order::from_config("name"), Order::Name);
        assert_eq!(Order::from_config("newest"), Order::Newest);
        assert_eq!(Order::from_config("type"), Order::Type);
        // The default, for anything else.
        assert_eq!(Order::from_config("whatever"), Order::Newest);
        assert_eq!(Order::default(), Order::from_config(&crate::config::Config::default().launcher.app_order));
    }

    #[test]
    fn the_app_order_setting_is_known() {
        assert_eq!(crate::config::Config::default().launcher.app_order, "newest");
    }

    #[test]
    fn mouse_finds_several_settings() {
        let entries = settings_entries();
        let hits = search(&entries, &[], "mouse");
        let found = names(&entries, &hits);
        assert!(found.len() >= 4, "only {found:?}");
        for want in [
            "Mouse",
            "Mouse (classic)",
            "Mouse pointer and touch",
            "Touchpad",
        ] {
            assert!(
                found.iter().any(|n| n == want),
                "missing {want} in {found:?}"
            );
        }
        // The plain Mouse page should lead.
        assert_eq!(found[0], "Mouse");
    }

    #[test]
    fn several_words_all_have_to_match() {
        let entries = settings_entries();
        let found = names(&entries, &search(&entries, &[], "mouse pointer"));
        assert!(
            found.iter().any(|n| n == "Mouse pointer and touch"),
            "{found:?}"
        );
        assert!(!found.iter().any(|n| n == "Display"), "{found:?}");
    }

    #[test]
    fn keywords_are_searchable() {
        let entries = settings_entries();
        let found = names(&entries, &search(&entries, &[], "wallpaper"));
        assert!(found.iter().any(|n| n == "Background"), "{found:?}");
        let found = names(&entries, &search(&entries, &[], "bluetooth"));
        assert_eq!(found[0], "Bluetooth & devices");
    }

    #[test]
    fn nonsense_matches_nothing() {
        let entries = settings_entries();
        assert!(search(&entries, &[], "zzzqqq").is_empty());
    }

    #[test]
    fn pinned_entry_wins_a_tie() {
        let entries = settings_entries();
        let id = entries
            .iter()
            .find(|e| e.name == "Touchpad")
            .unwrap()
            .id
            .clone();
        let with_pin = names(&entries, &search(&entries, &[id], "touch"));
        let without = names(&entries, &search(&entries, &[], "touch"));
        assert_eq!(with_pin[0], "Touchpad");
        assert_ne!(without.first(), None);
    }

    #[test]
    fn every_setting_has_a_unique_id_and_a_target() {
        let entries = settings_entries();
        let mut ids: Vec<&String> = entries.iter().map(|e| &e.id).collect();
        ids.sort();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "duplicate setting ids");
        assert!(entries.iter().all(|e| !e.name.is_empty()));
    }
}

// ---------------------------------------------------------------------------------------------
// Web search from the menu
// ---------------------------------------------------------------------------------------------

/// The results list's marker for the "search the web" row.
const WEB_ROW: usize = usize::MAX;

static WEB_ENGINE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Which engine the menu searches the web with (`[launcher] web_search`): google, bing,
/// duckduckgo, brave, or off.
pub fn set_web_search(engine: &str) {
    let mut g = WEB_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    if *g != engine {
        *g = engine.to_string();
    }
}

fn web_engine() -> String {
    WEB_ENGINE.lock().map(|g| g.clone()).unwrap_or_default()
}

/// The engine's name for the menu row, or None when web search is off.
fn engine_name(engine: &str) -> Option<&'static str> {
    match engine {
        "browser" | "" => Some("your browser"),
        "google" => Some("Google"),
        "bing" => Some("Bing"),
        "duckduckgo" => Some("DuckDuckGo"),
        "brave" => Some("Brave Search"),
        _ => None,
    }
}

fn web_url(engine: &str, query: &str) -> Option<String> {
    let base = match engine {
        "google" | "browser" | "" => "https://www.google.com/search?q=",
        "bing" => "https://www.bing.com/search?q=",
        "duckduckgo" => "https://duckduckgo.com/?q=",
        "brave" => "https://search.brave.com/search?q=",
        _ => return None,
    };
    let q = query.trim();
    (!q.is_empty()).then(|| format!("{base}{}", url_encode(q)))
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The words to search the web for: everything typed, without a leading "?" (which means "this
/// is a web search").
fn web_query(typed: &str) -> &str {
    typed.trim().trim_start_matches('?').trim()
}

#[cfg(test)]
mod web_tests {
    use super::*;

    #[test]
    fn searches_open_the_right_page() {
        assert_eq!(
            web_url("google", "best pizza & wings").as_deref(),
            Some("https://www.google.com/search?q=best+pizza+%26+wings")
        );
        assert!(web_url("duckduckgo", "rust").unwrap().starts_with("https://duckduckgo.com/?q=rust"));
        assert_eq!(web_url("off", "x"), None);
        assert_eq!(web_query("  ?weather today "), "weather today");
        assert_eq!(engine_name("off"), None);
        assert_eq!(url_encode("ä"), "%C3%A4");
    }
}

// ---------------------------------------------------------------------------------------------
// Ask AI from the menu
// ---------------------------------------------------------------------------------------------

/// The results list's marker for the "ask AI" row (just before `WEB_ROW`).
const AI_ROW: usize = usize::MAX - 1;

static AI_ENGINE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Which AI the menu asks (`[launcher] ai_search`): google (AI Mode), chatgpt, perplexity,
/// copilot, or off.
pub fn set_ai_search(engine: &str) {
    let mut g = AI_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    if *g != engine {
        *g = engine.to_string();
    }
}

fn ai_engine() -> String {
    AI_ENGINE.lock().map(|g| g.clone()).unwrap_or_default()
}

fn ai_on() -> bool {
    ai_engine() != "off"
}

fn ai_name(engine: &str) -> &'static str {
    match engine {
        "chatgpt" => "ChatGPT",
        "perplexity" => "Perplexity",
        "copilot" => "Copilot",
        _ => "Google AI",
    }
}

fn ai_url(engine: &str, q: &str) -> String {
    let q = url_encode(q.trim());
    match engine {
        "chatgpt" => format!("https://chatgpt.com/?q={q}"),
        "perplexity" => format!("https://www.perplexity.ai/search?q={q}"),
        "copilot" => format!("https://copilot.microsoft.com/?q={q}"),
        // Google's AI Mode (Gemini doesn't let other apps fill in a question).
        _ => format!("https://www.google.com/search?udm=50&q={q}"),
    }
}

enum RowEvent {
    /// The mouse moved onto it: it becomes the selection.
    Hovered,
    /// The mouse is resting on it.
    HoveredStill,
    Clicked,
}

/// A "search the web" / "ask AI" row: framed and marked so it never looks like an app.
#[allow(clippy::too_many_arguments)]
fn web_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    row: usize,
    sel: Option<usize>,
    moved: bool,
    hover_ok: bool,
    mark: &str,
    what: &str,
    q: &str,
    tag: &str,
) -> Option<RowEvent> {
    let (rc, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
    let selected = Some(row) == sel;
    ui.painter().rect_filled(rc, 4.0, if selected { pal.surface0 } else { pal.surface0.gamma_multiply(0.35) });
    ui.painter().rect_stroke(
        rc,
        4.0,
        egui::Stroke::new(1.0, pal.accent.gamma_multiply(if selected { 0.9 } else { 0.4 })),
        egui::StrokeKind::Inside,
    );
    if selected && moved {
        resp.scroll_to_me(None);
    }
    ui.painter().text(rc.left_center() + egui::vec2(12.0, 0.0), Align2::LEFT_CENTER, mark, FontId::proportional(15.0), pal.accent);
    let mut shown: String = q.chars().take(26).collect();
    if q.chars().count() > 26 {
        shown.push('…');
    }
    ui.painter().text(
        rc.left_center() + egui::vec2(32.0, 0.0),
        Align2::LEFT_CENTER,
        format!("{what} \"{shown}\""),
        FontId::monospace(13.0),
        if selected { pal.accent } else { pal.text },
    );
    ui.painter().text(rc.right_center() - egui::vec2(10.0, 0.0), Align2::RIGHT_CENTER, tag, FontId::monospace(11.0), pal.subtext);
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        return Some(RowEvent::Clicked);
    }
    if resp.hovered() {
        let moving = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        return Some(if hover_ok && moving { RowEvent::Hovered } else { RowEvent::HoveredStill });
    }
    None
}

#[cfg(test)]
mod ai_tests {
    #[test]
    fn ai_questions_open_the_right_page() {
        assert_eq!(super::ai_url("google", "why is the sky blue"), "https://www.google.com/search?udm=50&q=why+is+the+sky+blue");
        assert_eq!(super::ai_url("chatgpt", "hi"), "https://chatgpt.com/?q=hi");
    }
}

/// A symbol from Windows' own icon font (Segoe Fluent Icons / MDL2 Assets), so it looks like
/// Windows draws it; a plain ring-and-line power sign if that font isn't there.
fn icon(p: &egui::Painter, c: egui::Pos2, glyph: char, size: f32, col: Color32) {
    let family = egui::FontFamily::Name("icons".into());
    let have = p.ctx().fonts(|f| f.families().contains(&family));
    if have {
        p.text(c, Align2::CENTER_CENTER, glyph, FontId::new(size, family), col);
        return;
    }
    let r = size * 0.45;
    let stroke = egui::Stroke::new(1.5, col);
    let start = -std::f32::consts::FRAC_PI_2 + 0.65;
    let end = start + std::f32::consts::TAU - 1.3;
    let pts: Vec<egui::Pos2> = (0..=24)
        .map(|i| {
            let a = start + (end - start) * i as f32 / 24.0;
            egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, stroke));
    p.line_segment([egui::pos2(c.x, c.y - r - 1.5), egui::pos2(c.x, c.y - 1.0)], stroke);
}

/// Is the pointer over `rc`?
fn presp_hovered(rc: &egui::Rect, ui: &egui::Ui) -> bool {
    ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| rc.contains(p))
}

#[cfg(test)]
mod web_first_tests {
    #[test]
    fn questions_and_weather_go_to_the_web() {
        assert!(super::looks_like_web("weather"));
        assert!(super::looks_like_web("how tall is everest"));
        assert!(super::looks_like_web("best pizza near me?"));
        assert!(!super::looks_like_web("spotify"));
        assert!(!super::looks_like_web("firewall"));
    }
}
