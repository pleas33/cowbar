//! System tray (notification area) host, and the little box of tray icons that opens from the
//! arrow on the bar.
//!
//! Apps put icons in the tray with `Shell_NotifyIcon`, which sends a WM_COPYDATA to the first
//! top-level window of class `Shell_TrayWnd`. cowbar creates its own topmost `Shell_TrayWnd`, so
//! those messages reach cowbar first: an icon appears, changes or goes away on the very message,
//! with no polling. Every message is then forwarded to Explorer's own (hidden) tray, so Explorer
//! always has the full set too: if cowbar quits or crashes, nothing is lost.
//!
//! Anything else sent to `Shell_TrayWnd` (AppBar messages, including cowbar's own, and the icon
//! position queries) is passed straight on to Explorer and its answer returned.

use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use eframe::egui::{self, Sense, ViewportBuilder, ViewportId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW,
    GetCursorPos, GetMessageW, GetWindowThreadProcessId, HICON, HWND_BROADCAST, HWND_TOPMOST,
    IsWindow, KillTimer, MSG, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW,
    SendNotifyMessageW, SetTimer, SetWindowPos, TranslateMessage, WINDOW_EX_STYLE, WM_COPYDATA,
    WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::appbar::{self, Mon};
use crate::tasks::IconImg;
use crate::theme::Palette;

// ---------------------------------------------------------------------------------------------
// Shell_NotifyIcon wire format
// ---------------------------------------------------------------------------------------------

#[repr(C)]
struct CopyData {
    dw_data: usize,
    cb_data: u32,
    lp_data: *const u8,
}

/// NOTIFYICONDATAW as the shell sends it to the tray: handles are always 32 bits wide here,
/// whatever the bitness of the app, so 32- and 64-bit apps arrive in the same layout.
#[repr(C)]
#[derive(Clone, Copy)]
struct Nid {
    cb_size: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: u32,
}

const TRAY_SIGNATURE: u32 = 0x3475_3423;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x1;

const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_CONTEXTMENU: u32 = 0x007B;
const NIN_SELECT: u32 = 0x0400;

// ---------------------------------------------------------------------------------------------
// Icon store
// ---------------------------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Key {
    Guid([u8; 16]),
    Id(u32, u32),
}

#[derive(Clone)]
pub struct Icon {
    key: Key,
    hwnd: u32,
    uid: u32,
    callback: u32,
    version: u32,
    pub tip: String,
    img: Option<std::sync::Arc<IconImg>>,
    /// Bumped whenever the image changes, so the UI knows to re-upload the texture.
    img_gen: u64,
    hidden: bool,
}

static ICONS: Mutex<Vec<Icon>> = Mutex::new(Vec::new());
/// Bumped on every change to ICONS.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static IMG_GEN: AtomicU64 = AtomicU64::new(0);
static CTX: OnceLock<egui::Context> = OnceLock::new();
static OUR_TRAY: AtomicIsize = AtomicIsize::new(0);

/// Our own Shell_TrayWnd, so code that walks the taskbar windows can skip it.
pub fn our_window() -> isize {
    OUR_TRAY.load(Ordering::SeqCst)
}

/// The visible icons, in the order they were added.
pub fn icons() -> Vec<Icon> {
    let mut v = ICONS.lock().map(|g| g.clone()).unwrap_or_default();
    v.retain(|i| !i.hidden);
    v
}

fn wstr(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

fn changed() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Apply one Shell_NotifyIcon call. Returns what the caller of Shell_NotifyIcon should see.
fn apply(msg: u32, nid: &Nid) -> bool {
    let key = if nid.flags & NIF_GUID != 0 && nid.guid != [0; 16] {
        Key::Guid(nid.guid)
    } else {
        Key::Id(nid.hwnd, nid.uid)
    };
    let Ok(mut icons) = ICONS.lock() else {
        return false;
    };
    let pos = icons.iter().position(|i| i.key == key);
    let ok = match msg {
        NIM_ADD | NIM_MODIFY => {
            let i = match (pos, msg) {
                (Some(p), _) => p,
                (None, NIM_ADD) => {
                    icons.push(Icon {
                        key: key.clone(),
                        hwnd: nid.hwnd,
                        uid: nid.uid,
                        callback: 0,
                        version: 0,
                        tip: String::new(),
                        img: None,
                        img_gen: 0,
                        hidden: false,
                    });
                    icons.len() - 1
                }
                _ => return false,
            };
            let ic = &mut icons[i];
            // A GUID icon may move to another window; follow it.
            if nid.hwnd != 0 {
                ic.hwnd = nid.hwnd;
                ic.uid = nid.uid;
            }
            if nid.flags & NIF_MESSAGE != 0 {
                ic.callback = nid.callback;
            }
            if nid.flags & NIF_TIP != 0 {
                ic.tip = wstr(&nid.tip);
            }
            if nid.flags & NIF_STATE != 0 && nid.state_mask & NIS_HIDDEN != 0 {
                ic.hidden = nid.state & NIS_HIDDEN != 0;
            }
            if nid.flags & NIF_ICON != 0 {
                // The icon handle belongs to the app and is only promised to live for this call:
                // copy the pixels now.
                let h = HICON(nid.hicon as usize as *mut _);
                ic.img = if nid.hicon == 0 {
                    None
                } else {
                    unsafe { crate::tasks::hicon_to_rgba(h) }.map(std::sync::Arc::new)
                };
                ic.img_gen = IMG_GEN.fetch_add(1, Ordering::SeqCst) + 1;
            }
            true
        }
        NIM_DELETE => {
            if let Some(p) = pos {
                icons.remove(p);
                true
            } else {
                false
            }
        }
        NIM_SETVERSION => {
            if let Some(p) = pos {
                icons[p].version = nid.version;
                true
            } else {
                false
            }
        }
        _ => pos.is_some(), // NIM_SETFOCUS
    };
    drop(icons);
    changed();
    ok
}

/// Explorer's own Shell_TrayWnd (any window of that class that isn't ours).
fn explorer_tray() -> Option<HWND> {
    let ours = our_window();
    let mut prev: Option<HWND> = None;
    loop {
        let h = unsafe { FindWindowExW(None, prev, w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
        if h.0.is_null() {
            return None;
        }
        if h.0 as isize != ours {
            return Some(h);
        }
        prev = Some(h);
    }
}

fn forward(msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let ex = explorer_tray()?;
    let mut out = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(ex, msg, wparam, lparam, SMTO_ABORTIFHUNG, 1000, Some(&mut out))
    };
    (ok.0 != 0).then_some(LRESULT(out as isize))
}

static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
const RAISE_TIMER: usize = 1;
const REANNOUNCE_TIMER: usize = 2;

fn raise(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Ask every app to (re)add its tray icons. They go to the topmost Shell_TrayWnd: ours.
fn announce() {
    if let Some(&m) = TASKBAR_CREATED.get() {
        // We receive the broadcast too; this tells the handler it's ours.
        OWN_ANNOUNCE.store(true, Ordering::SeqCst);
        unsafe {
            let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_COPYDATA && lparam.0 != 0 {
            let cds = &*(lparam.0 as *const CopyData);
            if cds.dw_data == 1 && cds.cb_data >= 8 && !cds.lp_data.is_null() {
                let sig = (cds.lp_data as *const u32).read_unaligned();
                let what = (cds.lp_data.add(4) as *const u32).read_unaligned();
                if sig == TRAY_SIGNATURE {
                    let mut nid: Nid = std::mem::zeroed();
                    let n = ((cds.cb_data - 8) as usize).min(std::mem::size_of::<Nid>());
                    std::ptr::copy_nonoverlapping(
                        cds.lp_data.add(8),
                        &mut nid as *mut Nid as *mut u8,
                        n,
                    );
                    let ok = apply(what, &nid);
                    // Keep Explorer's tray complete. Its answer doesn't matter to us.
                    let _ = forward(msg, wparam, lparam);
                    return LRESULT(ok as isize);
                }
            }
            // AppBar messages, icon-rect queries, ...: Explorer handles them.
            return forward(msg, wparam, lparam).unwrap_or(LRESULT(0));
        }
        if msg == WM_TIMER {
            match wparam.0 {
                RAISE_TIMER => raise(hwnd),
                REANNOUNCE_TIMER => {
                    let _ = KillTimer(Some(hwnd), REANNOUNCE_TIMER);
                    announce();
                }
                _ => {}
            }
            return LRESULT(0);
        }
        if Some(&msg) == TASKBAR_CREATED.get() {
            // Explorer restarted (or someone announced a taskbar). Its new tray window may now be
            // above ours: get back on top, then ask apps once more so their icons come to us.
            // Ignore our own announcement, which we also receive.
            if !OWN_ANNOUNCE.swap(false, Ordering::SeqCst) {
                raise(hwnd);
                let _ = SetTimer(Some(hwnd), REANNOUNCE_TIMER, 1500, None);
            }
            return LRESULT(0);
        }
        // Other messages apps send the taskbar (WM_USER range and up): Explorer's business.
        if msg >= 0x0400 && msg < 0xC000 {
            return forward(msg, wparam, lparam).unwrap_or(LRESULT(0));
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

static OWN_ANNOUNCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Start hosting the tray. Call once, from startup; the window lives on its own thread.
pub fn start(ctx: egui::Context) {
    let _ = CTX.set(ctx);
    std::thread::spawn(|| unsafe {
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        let atom = RegisterClassW(&class);
        if std::env::var_os("COWBAR_DEBUG").is_some() {
            eprintln!("cowbar: tray class atom={atom} err={:?}", windows::core::Error::from_thread());
        }
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0),
            w!("Shell_TrayWnd"),
            w!("cowbar tray"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        ) else {
            eprintln!("cowbar: tray window failed: {:?}", windows::core::Error::from_thread());
            return;
        };
        OUR_TRAY.store(hwnd.0 as isize, Ordering::SeqCst);
        raise(hwnd);
        // Explorer can push its tray back above ours (restarts, display changes): stay on top.
        let _ = SetTimer(Some(hwnd), RAISE_TIMER, 2000, None);
        announce();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Clicking an icon
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Click {
    Left,
    Right,
    Middle,
    Double,
    Hover,
}

fn makelong(lo: u32, hi: u32) -> u32 {
    (lo & 0xFFFF) | ((hi & 0xFFFF) << 16)
}

/// Tell the app its icon was clicked, the way Explorer does.
pub fn click(icon: &Icon, how: Click) {
    let hwnd = HWND(icon.hwnd as usize as *mut _);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || icon.callback == 0 {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // Apps bring up their menu or window from this message: let them take the foreground.
        let _ = AllowSetForegroundWindow(pid);
        let mut pt = Default::default();
        let _ = GetCursorPos(&mut pt);
        let events: &[u32] = match how {
            Click::Left => &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
            Click::Right => &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
            Click::Middle => &[WM_MBUTTONDOWN, WM_MBUTTONUP],
            Click::Double => &[WM_LBUTTONDBLCLK, WM_LBUTTONUP],
            Click::Hover => &[WM_MOUSEMOVE],
        };
        for &ev in events {
            let (wp, lp) = if icon.version >= 4 {
                (
                    makelong(pt.x as u32, pt.y as u32) as usize,
                    makelong(ev, icon.uid) as isize,
                )
            } else {
                // Old-style icons get neither NIN_SELECT nor WM_CONTEXTMENU.
                if ev == NIN_SELECT || ev == WM_CONTEXTMENU {
                    continue;
                }
                (icon.uid as usize, ev as isize)
            };
            let _ = PostMessageW(Some(hwnd), icon.callback, WPARAM(wp), LPARAM(lp));
        }
    }
}

/// Drop icons whose window has gone away without removing them (the app crashed).
fn prune() {
    let Ok(mut icons) = ICONS.lock() else { return };
    let before = icons.len();
    icons.retain(|i| unsafe { IsWindow(Some(HWND(i.hwnd as usize as *mut _))).as_bool() });
    if icons.len() != before {
        drop(icons);
        changed();
    }
}

// ---------------------------------------------------------------------------------------------
// The box
// ---------------------------------------------------------------------------------------------

const TITLE: &str = "cowbar-tray";
const CELL: f32 = 32.0;
const PAD: f32 = 6.0;
const COLS: usize = 5;

#[derive(Default)]
pub struct TrayPopup {
    pub open: bool,
    right_px: i32,
    y_px: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
    textures: HashMap<Key, (u64, egui::TextureHandle)>,
}

impl TrayPopup {
    pub fn toggle_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        if self.open {
            self.open = false;
            return;
        }
        prune();
        self.open = true;
        self.right_px = right_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.serial += 1;
    }

    fn size(n: usize) -> (f32, f32) {
        let n = n.max(1);
        let cols = n.min(COLS);
        let rows = n.div_ceil(COLS);
        (
            cols as f32 * CELL + 2.0 * PAD,
            rows as f32 * CELL + 2.0 * PAD,
        )
    }

    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.open {
            return;
        }
        let icons = icons();
        let (w, h) = Self::size(icons.len());
        let s = self.mon.scale;
        let x_px = self.right_px - (w * s).round() as i32;

        // Textures: upload new or changed images, forget icons that went away.
        self.textures.retain(|k, _| icons.iter().any(|i| &i.key == k));
        for ic in &icons {
            let fresh = self.textures.get(&ic.key).is_some_and(|(g, _)| *g == ic.img_gen);
            if !fresh && let Some(img) = &ic.img {
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.rgba);
                let tex = ctx.load_texture(
                    format!("tray-{:?}-{}", ic.key, ic.img_gen),
                    ci,
                    egui::TextureOptions::LINEAR,
                );
                self.textures.insert(ic.key.clone(), (ic.img_gen, tex));
            }
        }

        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / s, self.y_px as f32 / s))
            .with_inner_size([w, h]);
        let id = ViewportId::from_hash_of(("cowbar-tray", self.serial));
        appbar::place_popup(TITLE, self.mon, x_px, self.y_px, w, h);
        let mut close = false;
        let mut fire: Option<(Icon, Click)> = None;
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
                Some(false) if self.seen_focus => close = true,
                _ => {}
            }
            if ui.input(|i| i.viewport().close_requested())
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                close = true;
            }
            if icons.is_empty() {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "-",
                    egui::FontId::monospace(12.0),
                    pal.subtext,
                );
            }
            for (n, ic) in icons.iter().enumerate() {
                let cell = egui::Rect::from_min_size(
                    rect.min
                        + egui::vec2(
                            PAD + (n % COLS) as f32 * CELL,
                            PAD + (n / COLS) as f32 * CELL,
                        ),
                    egui::vec2(CELL, CELL),
                );
                let resp = ui.interact(cell, ui.scope_id().with(("tray", n)), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(cell.shrink(2.0), 4.0, pal.surface0);
                }
                let img_rect = egui::Rect::from_center_size(cell.center(), egui::vec2(16.0, 16.0));
                match self.textures.get(&ic.key) {
                    Some((_, tex)) => {
                        egui::Image::new((tex.id(), img_rect.size())).paint_at(ui, img_rect);
                    }
                    None => {
                        ui.painter().rect_filled(img_rect.shrink(2.0), 3.0, pal.surface1);
                    }
                }
                let how = if resp.double_clicked() {
                    Some(Click::Double)
                } else if resp.clicked() {
                    Some(Click::Left)
                } else if resp.secondary_clicked() {
                    Some(Click::Right)
                } else if resp.middle_clicked() {
                    Some(Click::Middle)
                } else if resp.hovered() && ui.input(|i| i.pointer.is_moving()) {
                    Some(Click::Hover)
                } else {
                    None
                };
                if !ic.tip.is_empty() {
                    resp.on_hover_text(&ic.tip);
                }
                if let Some(how) = how {
                    fire = Some((ic.clone(), how));
                }
            }
        });
        if let Some((ic, how)) = fire {
            click(&ic, how);
            // Opening an app's window or menu takes focus away and closes the box, as on Windows.
        }
        if close {
            self.open = false;
        }
    }
}
