//! Trial and license.
//!
//! cowbar runs for TRIAL_DAYS from its install. After that everything keeps working: cowbar just
//! shows a closable reminder at startup and an "unlock cowbar" pill. Every install starts a new
//! trial (the installer writes a fresh stamp).
//!
//! Keys are sold and checked by Lemon Squeezy. Activating sends the key and a name for this PC to
//! Lemon Squeezy's public license API; the answer must name cowbar's own store and product, so a
//! key from some other product doesn't count. A valid license is re-checked about once a week,
//! and stays good for OFFLINE_GRACE without reaching the API (a PC that's offline keeps working).
//!
//! The release workflow sets COWBAR_RELEASE, which turns the trial on, and bakes in the store and
//! product ids (COWBAR_LS_STORE_ID and COWBAR_LS_PRODUCT_ID) once Lemon Squeezy is set up; until
//! then only the master key unlocks. A build with neither is a development build: always
//! unlocked, no trial.

use std::os::windows::process::CommandExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};
use serde::{Deserialize, Serialize};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

pub const TRIAL_DAYS: u64 = 14;
const RECHECK: Duration = Duration::from_secs(7 * 24 * 3600);
const OFFLINE_GRACE: Duration = Duration::from_secs(30 * 24 * 3600);
const API: &str = "https://api.lemonsqueezy.com/v1/licenses";
/// Where "Buy cowbar" goes: the checkout, or the website when the build doesn't name one.
const BUY_URL: Option<&str> = option_env!("COWBAR_BUY_URL");
/// Where "Donate" goes: GitHub Sponsors, unless the build names somewhere else.
const DONATE_URL: Option<&str> = option_env!("COWBAR_DONATE_URL");
const SITE: &str = "https://pleas33.github.io/cowbar/";
const SITE_DONATE: &str = "https://github.com/sponsors/pleas33";
/// The Microsoft Store build: the Store sells cowbar and runs the trial.
const STORE: bool = cfg!(feature = "store");
pub const PRICE: &str = if STORE { "$9.99" } else { "$10" };
const DAY: u64 = 24 * 3600;
/// SHA-256 of the key that always unlocks, offline and forever, without asking Lemon Squeezy.
/// Only the hash ships, so the key itself isn't sitting in the exe as text.
const MASTER_SHA256: &str = "df8195cbb08e5f763879e2d1780b205af3955ab22534fb9128c6efad7913eaf9";

fn is_master(key: &str) -> bool {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(key.trim().to_ascii_lowercase().as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex == MASTER_SHA256
}

fn store_id() -> Option<u64> {
    option_env!("COWBAR_LS_STORE_ID").and_then(|s| s.trim().parse().ok())
}

fn product_id() -> Option<u64> {
    option_env!("COWBAR_LS_PRODUCT_ID").and_then(|s| s.trim().parse().ok())
}

/// Lemon Squeezy is set up for this build, so keys can be checked.
fn keys_on_sale() -> bool {
    store_id().is_some() && product_id().is_some()
}

/// A release build (the release workflow sets COWBAR_RELEASE), which runs the trial, rather than
/// a development one.
pub fn selling() -> bool {
    option_env!("COWBAR_RELEASE").is_some_and(|v| !v.trim().is_empty()) || keys_on_sale()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Saved {
    /// When cowbar first ran (unix seconds): the trial counts from here.
    #[serde(default)]
    first_run: u64,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    instance: Option<String>,
    /// Last time Lemon Squeezy confirmed the license (unix seconds).
    #[serde(default)]
    checked: u64,
    /// The install stamp the trial was started under: a reinstall brings a new one.
    #[serde(default)]
    install: Option<String>,
}

fn saved_path() -> std::path::PathBuf {
    crate::config::path().with_file_name("license.json")
}

fn load() -> Saved {
    std::fs::read_to_string(saved_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(s: &Saved) {
    if let Ok(t) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(saved_path(), t);
    }
}

/// The stamp the installer writes on every install (HKLM\Software\cowbar\InstallStamp).
/// None for a portable or development copy.
fn install_stamp() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 64];
    let mut sz = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("Software\\cowbar"),
            w!("InstallStamp"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut sz),
        )
    }
    .ok()
    .ok()?;
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len])).filter(|s| !s.is_empty())
}

/// When the trial started. A new install (a stamp this copy hasn't seen) starts a fresh trial;
/// otherwise the earliest time on record, in the license file or the registry.
fn trial_start(saved_first: u64, reg_first: u64, same_install: bool, now: u64) -> u64 {
    if !same_install {
        return now;
    }
    [saved_first, reg_first].into_iter().filter(|&t| t > 0).min().unwrap_or(now)
}

/// The trial start, remembered in the license file and the registry.
fn first_run(saved: &mut Saved) -> u64 {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_QWORD, RRF_RT_REG_QWORD, RegGetValueW, RegSetKeyValueW,
    };
    use windows::core::w;
    let mut reg = 0u64;
    let mut sz = 8u32;
    let got = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\cowbar"),
            w!("FirstRun"),
            RRF_RT_REG_QWORD,
            None,
            Some(&mut reg as *mut u64 as *mut _),
            Some(&mut sz),
        )
    }
    .is_ok();
    let stamp = install_stamp();
    let same = saved.install == stamp;
    let t = trial_start(saved.first_run, if got { reg } else { 0 }, same, now());
    if saved.first_run != t || !same {
        saved.first_run = t;
        saved.install = stamp;
        save(saved);
    }
    if !got || reg != t {
        unsafe {
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                w!("Software\\cowbar"),
                w!("FirstRun"),
                REG_QWORD.0,
                Some(&t as *const u64 as *const _),
                8,
            );
        }
    }
    t
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    /// Development build, or a valid license.
    Unlocked,
    /// Still in the trial: whole days left.
    Trial(u64),
    /// The trial is over and there's no valid license: still fully usable, with a reminder.
    Locked,
}

fn status_of(s: &Saved, first: u64) -> Status {
    status_at(selling(), s, first, now())
}

fn status_at(selling: bool, s: &Saved, first: u64, now: u64) -> Status {
    if !selling || s.key.as_deref().is_some_and(is_master) {
        return Status::Unlocked;
    }
    if s.key.is_some() && now.saturating_sub(s.checked) <= OFFLINE_GRACE.as_secs() {
        return Status::Unlocked;
    }
    let used = now.saturating_sub(first);
    let total = TRIAL_DAYS * DAY;
    if used < total {
        Status::Trial((total - used).div_ceil(DAY))
    } else {
        Status::Locked
    }
}

/// Lemon Squeezy's answer, the parts cowbar looks at.
#[derive(Deserialize, Default)]
struct Answer {
    #[serde(default)]
    activated: Option<bool>,
    #[serde(default)]
    valid: Option<bool>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    instance: Option<Instance>,
    #[serde(default)]
    meta: Option<Meta>,
}

#[derive(Deserialize, Default)]
struct Instance {
    id: String,
}

#[derive(Deserialize, Default)]
struct Meta {
    store_id: u64,
    product_id: u64,
}

fn post(action: &str, form: &[(&str, &str)]) -> Result<Answer, String> {
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.args(["-sS", "--max-time", "20", "-A", "cowbar", "-H", "Accept: application/json"]);
    for (k, v) in form {
        // --data-urlencode keeps keys with odd characters intact; the value never meets a shell.
        cmd.args(["--data-urlencode", &format!("{k}={v}")]);
    }
    cmd.arg(format!("{API}/{action}"));
    let out = cmd
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|_| "couldn't reach the license server".to_string())?;
    if out.stdout.is_empty() {
        return Err("couldn't reach the license server - check your connection".into());
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "unexpected answer from the license server".into())
}

/// The answer names cowbar's own store and product.
fn ours(a: &Answer) -> bool {
    a.meta
        .as_ref()
        .is_some_and(|m| Some(m.store_id) == store_id() && Some(m.product_id) == product_id())
}

fn pc_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "this PC".into())
}

#[derive(Default)]
struct Shared {
    saved: Saved,
    first: u64,
    busy: bool,
    message: Option<(String, bool)>,
    /// Store build: the license as the Store last reported it (None until it answers).
    store: Option<Status>,
}

/// The Microsoft Store's view of the license, for the Store build.
mod store {
    use super::{DAY, Status};
    use windows::ApplicationModel::Package;
    use windows::Services::Store::StoreContext;

    /// None when cowbar isn't running as an installed Store package (a development run).
    pub fn query() -> Option<Status> {
        Package::Current().ok()?;
        let lic = StoreContext::GetDefault().ok()?.GetAppLicenseAsync().ok()?.join().ok()?;
        Some(status_from(
            lic.IsActive().ok()?,
            lic.IsTrial().ok()?,
            lic.TrialTimeRemaining().map(|t| t.Duration.max(0) as u64 / 10_000_000).unwrap_or(0),
        ))
    }

    /// Active and bought: unlocked. Active trial: days left. Not active: the trial ran out.
    pub fn status_from(active: bool, trial: bool, secs_left: u64) -> Status {
        match (active, trial) {
            (true, false) => Status::Unlocked,
            (true, true) => Status::Trial(secs_left.div_ceil(DAY).max(1)),
            (false, _) => Status::Locked,
        }
    }

    /// cowbar's page in the Store app, where the trial is bought.
    pub fn page() -> Option<String> {
        let family = Package::Current().ok()?.Id().ok()?.FamilyName().ok()?;
        Some(format!("ms-windows-store://pdp/?PFN={family}"))
    }
}

pub struct License {
    shared: Arc<Mutex<Shared>>,
    window: Window,
    /// The startup reminder hasn't been shown yet this run.
    nag: bool,
}

impl License {
    pub fn start(ctx: egui::Context) -> Self {
        let mut saved = load();
        let first = first_run(&mut saved);
        let shared = Arc::new(Mutex::new(Shared {
            saved,
            first,
            ..Default::default()
        }));
        let sh = shared.clone();
        if STORE {
            // Ask the Store now and then: a trial runs out, or gets bought, while cowbar runs.
            std::thread::spawn(move || {
                loop {
                    let st = store::query();
                    if let Ok(mut s) = sh.lock()
                        && s.store != st
                    {
                        s.store = st;
                        ctx.request_repaint();
                    }
                    std::thread::sleep(Duration::from_secs(if st.is_some() { 3600 } else { 60 }));
                }
            });
            return Self {
                shared,
                window: Window::default(),
                nag: true,
            };
        }
        // Re-check an activated license now and then (it may have been refunded or disabled).
        std::thread::spawn(move || {
            loop {
                let due = sh.lock().ok().and_then(|s| {
                    let (key, inst) = (s.saved.key.clone()?, s.saved.instance.clone()?);
                    (now().saturating_sub(s.saved.checked) >= RECHECK.as_secs()).then_some((key, inst))
                });
                if let Some((key, inst)) = due
                    && keys_on_sale()
                    && let Ok(a) = post("validate", &[("license_key", &key), ("instance_id", &inst)])
                    && let Ok(mut s) = sh.lock()
                {
                    if a.valid == Some(true) && ours(&a) {
                        s.saved.checked = now();
                    } else if a.error.is_some() || a.valid == Some(false) {
                        // Refunded, disabled or deactivated: back to trial rules.
                        s.saved.key = None;
                        s.saved.instance = None;
                    }
                    save(&s.saved);
                    ctx.request_repaint();
                }
                // Offline or not due: look again in a few hours.
                std::thread::sleep(Duration::from_secs(6 * 3600));
            }
        });
        Self {
            shared,
            // The free key comes already typed in: cowbar is free, paying is a donation.
            window: Window {
                key: "cb007".into(),
                ..Default::default()
            },
            nag: true,
        }
    }

    /// True once per run: whether to show the startup reminder now.
    pub fn take_nag(&mut self) -> bool {
        std::mem::take(&mut self.nag)
    }

    pub fn status(&self) -> Status {
        self.shared
            .lock()
            .map(|s| {
                if STORE {
                    // Not a Store install (a development run), or no answer yet: unlocked.
                    s.store.unwrap_or(Status::Unlocked)
                } else {
                    status_of(&s.saved, s.first)
                }
            })
            .unwrap_or(Status::Unlocked)
    }

    pub fn open_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        self.window.open_at(right_px, y_px, mon);
    }

    fn activate(&self, ctx: &egui::Context, key: String) {
        let key = key.trim().to_string();
        if key.is_empty() {
            return;
        }
        // The master key unlocks on the spot: no network, never re-checked (it has no instance).
        if is_master(&key) {
            if let Ok(mut s) = self.shared.lock() {
                s.saved.key = Some(key);
                s.saved.instance = None;
                s.saved.checked = now();
                save(&s.saved);
                s.message = Some(("cowbar is unlocked - thank you!".into(), false));
            }
            ctx.request_repaint();
            return;
        }
        // A release before Lemon Squeezy is set up: there's nothing to check other keys against.
        if !keys_on_sale() {
            if let Ok(mut s) = self.shared.lock() {
                s.message = Some(("that key didn't work".into(), true));
            }
            ctx.request_repaint();
            return;
        }
        if let Ok(mut s) = self.shared.lock() {
            if s.busy {
                return;
            }
            s.busy = true;
            s.message = Some(("checking the key...".into(), false));
        }
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = post("activate", &[("license_key", &key), ("instance_name", &pc_name())]);
            let msg = match result {
                Ok(a) if a.activated == Some(true) && ours(&a) => {
                    if let Ok(mut s) = sh.lock() {
                        s.saved.key = Some(key);
                        s.saved.instance = a.instance.map(|i| i.id);
                        s.saved.checked = now();
                        save(&s.saved);
                    }
                    ("cowbar is unlocked - thank you!".to_string(), false)
                }
                Ok(a) if a.activated == Some(true) => ("that key is for a different product".into(), true),
                Ok(a) => (
                    a.error.unwrap_or_else(|| "that key didn't work".into()),
                    true,
                ),
                Err(e) => (e, true),
            };
            if let Ok(mut s) = sh.lock() {
                s.busy = false;
                s.message = Some(msg);
            }
            ctx.request_repaint();
        });
    }

    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette) {
        let status = self.status();
        let (busy, message, has_key) = self
            .shared
            .lock()
            .map(|s| (s.busy, s.message.clone(), s.saved.key.is_some() || s.store.is_some()))
            .unwrap_or_default();
        if let Some(key) = self.window.show(ctx, pal, status, busy, message, has_key) {
            self.activate(ctx, key);
        }
    }
}

fn open(target: &str) {
    let _ = std::process::Command::new("explorer.exe").arg(target).spawn();
}

// ---------------------------------------------------------------------------------------------
// The license window
// ---------------------------------------------------------------------------------------------

const TITLE: &str = "cowbar-license";
const W: f32 = 380.0;
const H: f32 = if STORE { 174.0 } else { 212.0 };

#[derive(Default)]
struct Window {
    open: bool,
    right_px: i32,
    y_px: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
    key: String,
}

impl Window {
    fn open_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        self.open = true;
        self.right_px = right_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.serial += 1;
    }

    /// Returns a key to activate when the user asks.
    fn show(
        &mut self,
        ctx: &egui::Context,
        pal: &Palette,
        status: Status,
        busy: bool,
        message: Option<(String, bool)>,
        has_key: bool,
    ) -> Option<String> {
        if !self.open {
            return None;
        }
        let s = self.mon.scale;
        let x_px = self.right_px - (W * s).round() as i32;
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([W, H]);
        appbar::place_popup(TITLE, self.mon, x_px, self.y_px, W, H);
        let mut close = false;
        let mut activate = None;
        ctx.show_viewport_immediate(
            ViewportId::from_hash_of(("cowbar-license", self.serial)),
            builder,
            |ui, _| {
                let rect = ui.max_rect();
                let p = ui.painter().clone();
                p.rect_filled(rect, 0.0, pal.base);
                p.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
                match ui.input(|i| i.viewport().focused) {
                    Some(true) => self.seen_focus = true,
                    Some(false) if self.seen_focus && !busy => close = true,
                    _ => {}
                }
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                    close = true;
                }
                let x = rect.left() + 16.0;
                let mut y = rect.top() + 14.0;
                let (head, col) = match status {
                    Status::Unlocked if has_key => ("cowbar is unlocked".to_string(), pal.green),
                    Status::Unlocked => ("cowbar (development build)".to_string(), pal.green),
                    Status::Trial(d) => (
                        format!("free trial: {d} day{} left", if d == 1 { "" } else { "s" }),
                        pal.accent,
                    ),
                    Status::Locked => ("your free trial is over".to_string(), pal.yellow),
                };
                p.text(egui::pos2(x, y), Align2::LEFT_TOP, head, FontId::monospace(14.0), col);

                // Close: the reminder never gets in the way (Esc or clicking elsewhere works too).
                let xb = egui::Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.top() + 20.0), egui::vec2(24.0, 24.0));
                let xr = ui.interact(xb, ui.scope_id().with("lic-close"), Sense::click());
                if xr.hovered() {
                    p.rect_filled(xb, 4.0, pal.surface0);
                }
                p.text(xb.center(), Align2::CENTER_CENTER, "×", FontId::proportional(16.0), pal.subtext);
                if xr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    close = true;
                }

                y += 24.0;
                let what = if STORE { "buying it in the Store" } else { "a key" };
                let blurb = if status == Status::Locked {
                    format!("cowbar keeps working. If you like it, {what}\n({PRICE}) unlocks it for good, or chip in what you can.")
                } else {
                    format!("One {PRICE} purchase unlocks cowbar for good.")
                };
                p.text(egui::pos2(x, y), Align2::LEFT_TOP, blurb, FontId::proportional(13.0), pal.subtext);
                y += 44.0;

                // Key field (the Store build has no keys: the Store purchase is the license).
                if !STORE {
                let field = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(W - 32.0, 28.0));
                let te = ui.put(
                    field,
                    egui::TextEdit::singleline(&mut self.key)
                        .hint_text(egui::RichText::new("paste your license key").color(pal.subtext))
                        .background_color(pal.surface0)
                        .text_color(crate::theme::contrasting(pal.surface0, &[pal.text, pal.base]))
                        .font(FontId::monospace(12.0))
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !busy {
                    activate = Some(self.key.clone());
                }
                y += 38.0;
                }

                // Buttons.
                #[derive(Clone, Copy)]
                enum Do {
                    Activate,
                    Buy,
                    Donate,
                }
                let buy = format!("Buy - {PRICE}");
                let mut buttons = vec![];
                if !STORE {
                    buttons.push(("Activate", pal.accent, pal.base, Do::Activate));
                }
                let buy_bg = if STORE { pal.accent } else { pal.surface0 };
                let buy_fg = if STORE { pal.base } else { pal.text };
                buttons.push((buy.as_str(), buy_bg, buy_fg, Do::Buy));
                buttons.push(("Donate", pal.surface0, pal.pink, Do::Donate));
                let gaps = (buttons.len() - 1) as f32 * 8.0;
                let bw = (W - 32.0 - gaps) / buttons.len() as f32;
                for (n, (label, bg, fg, act)) in buttons.into_iter().enumerate() {
                    let b = egui::Rect::from_min_size(egui::pos2(x + n as f32 * (bw + 8.0), y), egui::vec2(bw, 28.0));
                    let r = ui.interact(b, ui.scope_id().with(("lic-btn", n)), Sense::click());
                    let bg = if r.hovered() { bg.gamma_multiply(0.85) } else { bg };
                    p.rect_filled(b, 4.0, bg);
                    p.text(b.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), fg);
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        match act {
                            Do::Activate if !busy => activate = Some(self.key.clone()),
                            Do::Activate => {}
                            Do::Buy if STORE => open(&store::page().unwrap_or_else(|| SITE.into())),
                            Do::Buy => open(BUY_URL.unwrap_or(SITE)),
                            Do::Donate => open(DONATE_URL.unwrap_or(SITE_DONATE)),
                        }
                    }
                }
                y += 40.0;
                if let Some((m, err)) = &message {
                    p.text(
                        egui::pos2(x, y),
                        Align2::LEFT_TOP,
                        m,
                        FontId::proportional(12.5),
                        if *err { pal.red } else { pal.green },
                    );
                }
            },
        );
        appbar::place_popup(TITLE, self.mon, x_px, self.y_px, W, H);
        if close {
            self.open = false;
        }
        activate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn development_builds_are_unlocked() {
        // (Not selling() itself: the release workflow runs the tests with COWBAR_RELEASE set.)
        assert_eq!(status_at(false, &Saved::default(), 0, 100 * DAY), Status::Unlocked);
    }

    #[test]
    fn the_trial_counts_down_then_locks() {
        let s = Saved::default();
        let t0 = 1_000_000_000;
        assert_eq!(status_at(true, &s, t0, t0), Status::Trial(14));
        assert_eq!(status_at(true, &s, t0, t0 + 13 * DAY + 1), Status::Trial(1));
        assert_eq!(status_at(true, &s, t0, t0 + 14 * DAY), Status::Locked);
    }

    #[test]
    fn the_store_license_maps_to_a_status() {
        assert_eq!(store::status_from(true, false, 0), Status::Unlocked);
        assert_eq!(store::status_from(true, true, 13 * DAY + 5), Status::Trial(14));
        assert_eq!(store::status_from(true, true, 0), Status::Trial(1));
        assert_eq!(store::status_from(false, true, 0), Status::Locked);
    }

    #[test]
    fn a_reinstall_starts_a_fresh_trial() {
        let (t0, later) = (1_000_000_000, 1_000_000_000 + 40 * DAY);
        // Same install: the earliest start on record holds, wherever it's kept.
        assert_eq!(trial_start(t0, t0 + DAY, true, later), t0);
        assert_eq!(trial_start(0, t0, true, later), t0);
        assert_eq!(trial_start(0, 0, true, later), later);
        // New install stamp: the trial starts over today.
        assert_eq!(trial_start(t0, t0, false, later), later);
    }

    #[test]
    fn the_master_key_always_unlocks() {
        let t0 = 1_000_000_000;
        let s = Saved {
            key: Some(" CB007 ".into()),
            checked: 0,
            ..Default::default()
        };
        assert_eq!(status_at(true, &s, t0, t0 + 10_000 * DAY), Status::Unlocked);
        assert!(!is_master("cb0070"));
    }

    #[test]
    fn a_license_unlocks_and_survives_a_month_offline() {
        let t0 = 1_000_000_000;
        let s = Saved {
            key: Some("KEY".into()),
            checked: t0,
            ..Default::default()
        };
        let later = t0 + 60 * DAY; // trial long over
        assert_eq!(status_at(true, &s, t0, t0 + 29 * DAY), Status::Unlocked);
        assert_eq!(status_at(true, &s, t0 - 60 * DAY, later), Status::Locked);
    }
}
