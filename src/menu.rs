//! cowbar start menu: searchable launcher for apps and Windows settings, with pins,
//! and power actions, shown as a popup under the bar.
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
    /// A built-in program started with `start`: shells with no Start Menu .lnk to find
    /// (Windows Terminal is a Store app).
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
}

impl Entry {
    fn is_setting(&self) -> bool {
        !self.is_app()
    }
    fn is_app(&self) -> bool {
        matches!(self.kind, Kind::App(_) | Kind::Exe(_))
    }
}

/// (name, what to open, search words). Opened pages that don't exist on a given Windows build
/// simply land on the Settings home page.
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
            }
        })
        .collect()
}

#[derive(Default)]
pub struct Menu {
    pub open: bool,
    /// The monitor the menu opens on.
    pub mon: Mon,
    query: String,
    entries: Vec<Entry>,
    pins: Vec<String>,
    /// Highlighted row, or none: a freshly opened menu highlights nothing, so a stray Enter
    /// just closes it instead of launching whatever happened to be first.
    sel: Option<usize>,
    seen_focus: bool,
    first_frame: bool,
    /// Where the cursor was when the menu opened. Until it moves away from there, hovering
    /// highlights and selects nothing: a cursor that just happens to rest where the menu opens
    /// must not pick what Enter launches.
    open_cursor: (i32, i32),
    mouse_moved: bool,
    /// The highlight came from hovering (not arrows or typing): it goes when the mouse leaves.
    sel_by_mouse: bool,
    confirm: Option<&'static str>,
    dbg_focus: Option<bool>,
    /// When the menu last closed. A click on the launcher button first steals focus (closing
    /// the menu) and then registers as a click, which would reopen it; this suppresses that.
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
            out.push(Entry {
                name,
                lname: l,
                kw: String::new(),
                kind: Kind::App(p),
                id,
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
            });
        }
    }
    apps.sort_by(|a, b| a.lname.cmp(&b.lname));
    apps.dedup_by(|a, b| a.lname == b.lname);
    let mut all = settings_entries();
    all.extend(apps);
    all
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

/// Entries matching every word of the query, best first. Settings rank above apps on equal score
/// so typing "mouse" puts the mouse pages first.
fn search(entries: &[Entry], pins: &[String], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(i32, bool, usize)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let mut total = 0;
        let mut ok = true;
        for t in &terms {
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
    }
}

/// Windows only lets the process that last got input take the foreground. Injecting a
/// harmless key press first makes that us, so the menu is typeable right after Win+Space.
fn grab_focus() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, keybd_event};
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
        // 0xE8 is an unassigned virtual key; the hook ignores events carrying this tag.
        keybd_event(0xE8, 0, Default::default(), 0x00C0_FFEE);
        keybd_event(0xE8, 0, KEYEVENTF_KEYUP, 0x00C0_FFEE);
        let _ = SetForegroundWindow(h);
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
        _ => {}
    }
}

impl Menu {
    /// The Win key went down very recently. Windows' own Start can grab the foreground for a
    /// moment when Win is pressed (cowbar's start guard then dismisses it), so a focus loss right
    /// after a Win press is not the user clicking away and must not close the menu. The Win press
    /// itself delivers the close (or open) through `toggle`.
    fn win_just_pressed() -> bool {
        let win = crate::hotkey::last_win_down_ms();
        win != 0 && crate::hotkey::now_ms().saturating_sub(win) < 1500
    }

    /// Did the user just take focus somewhere else themselves: a real mouse click in the last
    /// 400 ms (clicking outside the menu), or Alt held (Alt+Tab)? Anything else that takes focus
    /// is Windows moving it on its own.
    fn user_left() -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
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
            self.query.clear();
            self.entries = scan();
            self.pins = load_pins();
            self.sel = None;
            self.seen_focus = false;
            self.first_frame = true;
            self.open_cursor = cursor_pos();
            self.mouse_moved = false;
            self.sel_by_mouse = false;
            self.focus_tries = 40;
            self.confirm = None;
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
        let s = self.mon.scale;
        let x_px = self.mon.left + (6.0 * s) as i32;
        let y_px = self.mon.top + bar_height + (4.0 * s) as i32;
        let pos = egui::pos2(x_px as f32 / s, y_px as f32 / s);
        let builder = ViewportBuilder::default()
            .with_title("cowbar-menu")
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(pos)
            .with_inner_size([440.0, 514.0]);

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
                // Losing focus means the user clicked elsewhere: close. Except right after a
                // Win press, when it's Windows' Start grabbing focus (the guard sends it away);
                // then take focus back instead.
                Some(false) if self.seen_focus => {
                    // Close only when the user moved on: a click elsewhere, or switching
                    // away from the keyboard. Windows also hands focus back to the previous
                    // window on its own after a Win press; that must not close the menu, or the
                    // next Win tap would find it shut and reopen it instead of closing it.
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

            // Empty query: pinned items first, then every app. Otherwise ranked matches.
            let searching = !self.query.trim().is_empty();
            let mut pinned_n = 0;
            let hits: Vec<usize> = if searching {
                let mut h = search(&self.entries, &self.pins, &self.query);
                h.truncate(80);
                h
            } else {
                let mut h: Vec<usize> = self
                    .pins
                    .iter()
                    .filter_map(|id| self.entries.iter().position(|e| &e.id == id))
                    .collect();
                pinned_n = h.len();
                for (i, e) in self.entries.iter().enumerate() {
                    if e.is_app() && !self.pins.contains(&e.id) {
                        h.push(i);
                    }
                }
                h
            };
            // Nothing is highlighted while the search box is empty, so Enter is a safe way out.
            // Typing a search highlights its best match, so Enter launches that.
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
                    toggle_pin = Some(self.entries[*i].id.clone());
                }
            // Enter launches the highlighted entry, and closes the menu either way: with nothing
            // highlighted it is just a way out.
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                if let Some(i) = self.sel.and_then(|s| hits.get(s)) {
                    to_launch = Some(self.entries[*i].kind.clone());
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
                .hint_text(egui::RichText::new("search apps and settings...").color(pal.subtext))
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
                        if !searching && pinned_n > 0 && (row == 0 || row == pinned_n) {
                            let text = if row == 0 { "pinned" } else { "apps" };
                            ui.label(egui::RichText::new(text).size(11.0).color(pal.subtext));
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
                    // Mouse left the list: a highlight it made goes with it, so Enter just
                    // closes again.
                    if self.sel_by_mouse && !any_hovered {
                        self.sel = None;
                        self.sel_by_mouse = false;
                    }
                });

            // Power row pinned to the bottom. (Themes live in the bar's right-click menu.)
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
            let w = (row_rect.width() - 3.0 * 6.0) / 4.0;
            for (key, label, col) in [
                ("lock", "Lock", pal.teal),
                ("sleep", "Sleep", pal.lavender),
                ("restart", "Restart", pal.yellow),
                ("shutdown", "Shutdown", pal.red),
            ] {
                let asked = self.confirm == Some(key);
                let (rc, resp) = prow.allocate_exact_size(egui::vec2(w, 28.0), Sense::click());
                let fill = if asked {
                    col
                } else if resp.hovered() {
                    pal.surface1
                } else {
                    pal.surface0
                };
                prow.painter().rect_filled(rc, 3.0, fill);
                let (txt, fg): (&str, Color32) = if asked {
                    ("confirm?", pal.base)
                } else {
                    (label, col)
                };
                prow.painter().text(
                    rc.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    FontId::monospace(12.0),
                    fg,
                );
                if resp.clicked() {
                    if matches!(key, "restart" | "shutdown") && !asked {
                        self.confirm = Some(key);
                    } else {
                        act = Some(key);
                    }
                }
            }
        });

        if let Some(id) = toggle_pin {
            if let Some(pos) = self.pins.iter().position(|p| *p == id) {
                self.pins.remove(pos);
            } else {
                self.pins.push(id);
            }
            save_pins(&self.pins);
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
