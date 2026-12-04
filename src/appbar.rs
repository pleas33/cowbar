//! Win32 AppBar docking (one bar per monitor) and handling of the native taskbar.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWL_EXSTYLE, GWLP_WNDPROC, GetLayeredWindowAttributes,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SetLayeredWindowAttributes, WINDOWPOS,
    WM_NCCALCSIZE, WM_WINDOWPOSCHANGING,
    WNDPROC, WS_EX_LAYERED,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::Console::{PHANDLER_ROUTINE, SetConsoleCtrlHandler};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_TOP, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE,
    ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GWL_STYLE, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    HWND_TOPMOST, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNA, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{BOOL, PCWSTR};

/// The bar sits along the bottom of the screen instead of the top (`[bar] position = "bottom"`).
static BOTTOM: AtomicBool = AtomicBool::new(false);
/// The bar's height in pixels, last placed (for flipping popups to open above it).
static BAR_PX: AtomicU32 = AtomicU32::new(0);

pub fn set_bottom(on: bool) {
    BOTTOM.store(on, Ordering::Relaxed);
}

pub fn is_bottom() -> bool {
    BOTTOM.load(Ordering::Relaxed)
}

static ORIGINAL_STATE: AtomicU32 = AtomicU32::new(0);
static STATE_SAVED: AtomicBool = AtomicBool::new(false);
static BAR_HWND: AtomicIsize = AtomicIsize::new(0);
static TAKEN: AtomicBool = AtomicBool::new(false);
/// Keep the taskbar windows hidden (config `bar.hide_taskbar`).
static HIDE: AtomicBool = AtomicBool::new(false);
/// We actually hid a taskbar window, so restoring must show it again.
static HID: AtomicBool = AtomicBool::new(false);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Monitors
// ---------------------------------------------------------------------------------------------

/// A monitor's rectangle in physical pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mon {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub primary: bool,
    /// Windows display scale: 1.0 = 100%, 1.25 = 125%.
    pub scale: f32,
}

impl Default for Mon {
    fn default() -> Self {
        Mon {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
            primary: true,
            scale: 1.0,
        }
    }
}

impl Mon {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    /// The primary screen as reported by the metrics API, for when enumeration finds nothing.
    pub fn fallback() -> Self {
        unsafe {
            Mon {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
                primary: true,
                scale: 1.0,
            }
        }
    }
}

/// All monitors, primary first, then left to right.
pub fn monitors() -> Vec<Mon> {
    let mut v: Vec<Mon> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(mon_cb),
            LPARAM(&mut v as *mut Vec<Mon> as isize),
        );
    }
    v.sort_by_key(|m| (!m.primary, m.left, m.top));
    v
}

unsafe extern "system" fn mon_cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<Mon>) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(h, &mut mi) }.as_bool() {
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        v.push(Mon {
            left: mi.rcMonitor.left,
            top: mi.rcMonitor.top,
            right: mi.rcMonitor.right,
            bottom: mi.rcMonitor.bottom,
            primary: mi.dwFlags & 1 != 0,
            scale: dx as f32 / 96.0,
        });
    }
    BOOL(1)
}

/// The index of the monitor the mouse pointer is on (0, the primary, if it can't be told).
pub fn monitor_index_at_cursor(mons: &[Mon]) -> usize {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_ok()
        && let Some(i) = mons
            .iter()
            .position(|m| p.x >= m.left && p.x < m.right && p.y >= m.top && p.y < m.bottom)
        {
            return i;
        }
    0
}

/// Put the popup window titled `title` at physical screen pixel (`x`, `y`) on `mon`, sized `w_pts`
/// x `h_pts` points at that monitor's own scale, kept inside the monitor.
pub fn place_popup(title: &str, mon: Mon, x: i32, y: i32, w_pts: f32, h_pts: f32) {
    let w = (w_pts * mon.scale).round() as i32;
    let h = (h_pts * mon.scale).round() as i32;
    let x = x.clamp(mon.left, (mon.right - w).max(mon.left));
    // Bar at the bottom: a popup meant to hang just under the bar opens just above it instead
    // (popups at the cursor, such as right-click menus, stay where they are).
    let bar = BAR_PX.load(Ordering::Relaxed) as i32;
    let y = if is_bottom() && y - mon.top <= bar + (24.0 * mon.scale) as i32 {
        mon.bottom - (y - mon.top) - h
    } else {
        y
    };
    let y = y.clamp(mon.top, (mon.bottom - h).max(mon.top));
    let Some(hwnd) = find_window(title) else {
        return;
    };
    unsafe {
        // Same 1px light strip as on the bar.
        fill_client(hwnd);
        let mut cur = RECT::default();
        if GetWindowRect(hwnd, &mut cur).is_ok()
            && cur.left == x
            && cur.top == y
            && cur.right - cur.left == w
            && cur.bottom - cur.top == h
        {
            return;
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
    }
}

/// winit answers WM_NCCALCSIZE for undecorated windows by leaving a 1px band along the top outside
/// the client area, which Windows paints light grey: the "white line" above the bar.
unsafe extern "system" fn no_frame_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE {
        // Leaving the proposed rect untouched makes client == window.
        return LRESULT(0);
    }
    if msg == WM_WINDOWPOSCHANGING {
        let docked = DOCKED
            .lock()
            .ok()
            .and_then(|d| d.iter().find(|(h, _)| *h == hwnd.0 as isize).map(|(_, r)| *r));
        if let Some(rc) = docked {
            // SAFETY: for this message lparam points to the WINDOWPOS about to be applied.
            hold_docked(unsafe { &mut *(lparam.0 as *mut WINDOWPOS) }, rc);
        }
    }
    let old = OLD_PROCS
        .lock()
        .ok()
        .and_then(|m| m.iter().find(|(h, _)| *h == hwnd.0 as isize).map(|(_, p)| *p))
        .unwrap_or(0);
    // SAFETY: `old` is the window procedure GetWindowLongPtrW returned for this very window.
    let old: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(old) };
    unsafe { CallWindowProcW(old, hwnd, msg, wparam, lparam) }
}

/// (window, its previous window procedure).
static OLD_PROCS: std::sync::Mutex<Vec<(isize, isize)>> = std::sync::Mutex::new(Vec::new());

/// (bar window, where it is docked).
static DOCKED: std::sync::Mutex<Vec<(isize, RECT)>> = std::sync::Mutex::new(Vec::new());

/// Remember where `hwnd` is docked, or forget it.
fn set_docked(hwnd: HWND, rc: Option<RECT>) {
    if let Ok(mut d) = DOCKED.lock() {
        d.retain(|(h, _)| *h != hwnd.0 as isize);
        d.extend(rc.map(|r| (hwnd.0 as isize, r)));
    }
}

/// Turn any move or resize of a docked bar into its docked rectangle, before it is applied. When
/// Windows changes the work area (its taskbar popping up) it shoves the bar down: refusing here
/// means it never jumps, where moving it back afterwards shows for a few frames.
fn hold_docked(pos: &mut WINDOWPOS, rc: RECT) {
    if !pos.flags.contains(SWP_NOMOVE) {
        (pos.x, pos.y) = (rc.left, rc.top);
    }
    if !pos.flags.contains(SWP_NOSIZE) {
        (pos.cx, pos.cy) = (rc.right - rc.left, rc.bottom - rc.top);
    }
}

/// Make the whole window client area.
pub fn fill_client(hwnd: HWND) {
    unsafe {
        let mine = no_frame_proc as *const () as usize as isize;
        if GetWindowLongPtrW(hwnd, GWLP_WNDPROC) == mine {
            return;
        }
        let Ok(mut map) = OLD_PROCS.lock() else { return };
        // Record before swapping so the first message through us finds its target.
        let prev = GetWindowLongPtrW(hwnd, GWLP_WNDPROC);
        map.retain(|(h, _)| *h != hwnd.0 as isize);
        map.push((hwnd.0 as isize, prev));
        drop(map);
        if SetWindowLongPtrW(hwnd, GWLP_WNDPROC, mine) != 0 {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// Overlay windows (the volume pop-up): never take focus from what the user is doing, and let DWM
/// round the corners, with its soft shadow, to roughly the theme's radius.
pub fn style_overlay(title: &str, radius: f32, border: eframe::egui::Color32, show_border: bool) {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE;
    static DONE: std::sync::Mutex<(isize, u32, u32)> = std::sync::Mutex::new((0, 0, 0));
    let Some(hwnd) = find_window(title) else { return };
    let corner: u32 = if radius <= 0.5 {
        1 // DWMWCP_DONOTROUND
    } else if radius < 6.0 {
        3 // DWMWCP_ROUNDSMALL
    } else {
        2 // DWMWCP_ROUND
    };
    // COLORREF is 0x00BBGGRR; DWMWA_COLOR_NONE hides the border.
    let col = if show_border {
        border.r() as u32 | (border.g() as u32) << 8 | (border.b() as u32) << 16
    } else {
        0xFFFF_FFFE
    };
    let Ok(mut done) = DONE.lock() else { return };
    let key = (hwnd.0 as isize, corner, col);
    if *done == key {
        return;
    }
    *done = key;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const u32 as *const std::ffi::c_void,
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &col as *const u32 as *const std::ffi::c_void,
            4,
        );
    }
}

/// The window with exactly this title, once the OS has created it.
pub fn find_window(title: &str) -> Option<HWND> {
    let t = wide(title);
    let h = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(t.as_ptr())) }.ok()?;
    if h.0.is_null() { None } else { Some(h) }
}

// ---------------------------------------------------------------------------------------------
// Docking one bar
// ---------------------------------------------------------------------------------------------

/// A bar registered as an AppBar on one monitor.
pub struct AppBarGuard {
    hwnd: HWND,
    rc: RECT,
    /// cowbar set this monitor's work area itself (see `keep_work_area`): put it back on drop.
    work_set: bool,
    /// When cowbar last set the work area, and how long to wait before the next try.
    work_last: Option<std::time::Instant>,
    work_backoff: std::time::Duration,
    /// Last refit of maximized windows while waiting out the backoff.
    refit_last: Option<std::time::Instant>,
}

/// How long after setting the work area to refit maximized windows (once).
const REFIT_DELAY: std::time::Duration = std::time::Duration::from_millis(200);
const WORK_BACKOFF_MIN: std::time::Duration = std::time::Duration::from_secs(1);
const WORK_BACKOFF_MAX: std::time::Duration = std::time::Duration::from_secs(60);

/// The next wait after a set at `last`: double it if Explorer undid the last one within 10 s, back
/// to the minimum if ours held for a while.
fn next_backoff(since_last: Option<std::time::Duration>, cur: std::time::Duration) -> std::time::Duration {
    match since_last {
        Some(d) if d < std::time::Duration::from_secs(10) => (cur * 2).min(WORK_BACKOFF_MAX),
        _ => WORK_BACKOFF_MIN,
    }
}

impl AppBarGuard {
    /// Register `hwnd` as an AppBar.
    pub fn register(hwnd: HWND) -> Self {
        unsafe {
            // A bar must not be draggable, resizable or minimisable (Win+D would otherwise hide it
            // with everything else): drop the frame and the min/max buttons.
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let drop =
                (WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0 | WS_MINIMIZEBOX.0 | WS_SYSMENU.0) as isize;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !drop);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            fill_client(hwnd);
            SHAppBarMessage(ABM_NEW, &mut data(hwnd));

            // Flush look: no Win11 rounded corners, no DWM border.
            let round: u32 = 1; // DWMWCP_DONOTROUND
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let none: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &none as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
        Self {
            hwnd,
            rc: RECT::default(),
            work_set: false,
            work_last: None,
            work_backoff: WORK_BACKOFF_MIN,
            refit_last: None,
        }
    }

    /// Reserve `height` pixels along the top of `mon` (also after a monitor change).
    pub fn place_on(&mut self, mon: Mon, height: i32) {
        self.rc = place(self.hwnd, mon, height);
    }

    /// Re-apply the docked rectangle if something (eframe/winit) moved the window, and make sure
    /// the monitor's work area leaves room for the bar.
    pub fn ensure_position(&mut self) {
        if self.rc.right <= self.rc.left {
            return; // not placed yet
        }
        self.keep_work_area();
        unsafe {
            let mut cur = RECT::default();
            if GetWindowRect(self.hwnd, &mut cur).is_err() {
                return;
            }
            let want = self.rc;
            if cur.left != want.left
                || cur.top != want.top
                || cur.right != want.right
                || cur.bottom != want.bottom
            {
                // While a full-screen app is up the bar stays behind it: keep its z-order.
                let (after, flags) = if crate::fullscreen::is_lowered(self.hwnd) {
                    (None, SWP_NOACTIVATE | SWP_NOZORDER)
                } else {
                    (Some(HWND_TOPMOST), SWP_NOACTIVATE)
                };
                let _ = SetWindowPos(
                    self.hwnd,
                    after,
                    want.left,
                    want.top,
                    want.right - want.left,
                    want.bottom - want.top,
                    flags,
                );
            }
        }
    }
}

impl AppBarGuard {
    /// Windows is meant to shrink the monitor's work area for a registered AppBar, but on secondary
    /// monitors it often doesn't (notably with the taskbar hidden): maximized windows then cover
    /// the bar, and look full-screen to cowbar.
    fn keep_work_area(&mut self) {
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
        use windows::Win32::UI::WindowsAndMessaging::{
            SPI_SETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        };
        unsafe {
            let hmon = MonitorFromRect(&self.rc, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return;
            }
            // The bottom too: cowbar puts the Windows taskbar on auto-hide, so nothing should be
            // reserved there, but a work area set while the taskbar still reserved its strip keeps
            // that gap and maximized windows stop short of the bottom edge.
            // And exactly the bar's height: a work area left from a taller bar (or another
            // monitor's scale) leaves a strip of desktop between the bar and maximized windows.
            // Bar at the bottom: the same, upside down.
            let (want_top, want_bottom) = if self.rc.top > mi.rcMonitor.top {
                (mi.rcMonitor.top, self.rc.top)
            } else {
                (self.rc.bottom, mi.rcMonitor.bottom)
            };
            if mi.rcWork.top == want_top && mi.rcWork.bottom == want_bottom {
                return;
            }
            // Wrong again: wait out the backoff, and lengthen it if Explorer undid ours quickly.
            let since = self.work_last.map(|t| t.elapsed());
            if since.is_some_and(|d| d < self.work_backoff) {
                // Refit maximized windows once per backoff wait, not on a timer: Windows snaps
                // them back to its own work area, and a 200 ms refit fought every maximized app
                // nonstop (2.7.0: pegged CPU, glitchy mouse).
                if self.refit_last.is_none_or(|t| self.work_last.is_some_and(|w| t < w))
                    && since.is_some_and(|d| d >= REFIT_DELAY)
                {
                    self.refit_last = Some(std::time::Instant::now());
                    let mut work = mi.rcWork;
                    work.top = want_top;
                    work.bottom = want_bottom;
                    refit_maximized(mi.rcMonitor, work);
                }
                return;
            }
            self.work_backoff = next_backoff(since, self.work_backoff);
            self.work_last = Some(std::time::Instant::now());
            let mut work = mi.rcWork;
            work.top = want_top;
            work.bottom = want_bottom;
            // No SPIF_SENDCHANGE: broadcasting the change makes Explorer recompute work areas,
            // which wipes this one again, a loop.
            if SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut std::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
            {
                self.work_set = true;
                refit_maximized(mi.rcMonitor, work);
                if std::env::var_os("COWBAR_DEBUG").is_some() {
                    eprintln!("cowbar: set work area top to {} on monitor at {}", work.top, mi.rcMonitor.left);
                }
            }
        }
    }
}

/// Windows already maximized on this monitor keep their old spot when the work area changes
/// (Java/Minecraft never re-reads it): move them to fill the new one, keeping their border.
fn refit_maximized(mon: RECT, work: RECT) {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, IsWindowVisible, IsZoomed, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER,
        SetWindowPos,
    };
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        unsafe {
            let (mon, work) = *(l.0 as *const (RECT, RECT));
            let mut r = RECT::default();
            if IsWindowVisible(h).as_bool() && IsZoomed(h).as_bool() && GetWindowRect(h, &mut r).is_ok() {
                let b = mon.left - r.left; // the invisible border a maximized window hangs over the edge
                let centre_in = r.left + b >= mon.left && r.right - b <= mon.right && (r.left + r.right) / 2 >= mon.left && (r.left + r.right) / 2 < mon.right;
                if centre_in && (0..=16).contains(&b) && (r.top + b != work.top || r.bottom - b != work.bottom) {
                    let _ = SetWindowPos(
                        h,
                        None,
                        work.left - b,
                        work.top - b,
                        work.right - work.left + 2 * b,
                        work.bottom - work.top + 2 * b,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                }
            }
        }
        true.into()
    }
    let data = (mon, work);
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&data as *const _ as isize));
    }
}

impl Drop for AppBarGuard {
    fn drop(&mut self) {
        set_docked(self.hwnd, None);
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut data(self.hwnd));
        }
        if self.work_set {
            // Give the space back: the work area's top goes back to the monitor's top.
            use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromRect};
            use windows::Win32::UI::WindowsAndMessaging::{
                SPI_SETWORKAREA, SPIF_SENDCHANGE, SystemParametersInfoW,
            };
            unsafe {
                let hmon = MonitorFromRect(&self.rc, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool()
                    && (mi.rcWork.top == self.rc.bottom || mi.rcWork.bottom == self.rc.top)
                {
                    let mut work = mi.rcWork;
                    work.top = mi.rcMonitor.top;
                    work.bottom = mi.rcMonitor.bottom;
                    let _ = SystemParametersInfoW(
                        SPI_SETWORKAREA,
                        0,
                        Some(&mut work as *mut RECT as *mut std::ffi::c_void),
                        SPIF_SENDCHANGE,
                    );
                }
            }
        }
    }
}

/// Reserve `height` pixels along the top of `mon` and move the window there.
fn place(hwnd: HWND, mon: Mon, height: i32) -> RECT {
    BAR_PX.store(height.max(0) as u32, Ordering::Relaxed);
    let bottom = is_bottom();
    let want = RECT {
        left: mon.left,
        top: if bottom { mon.bottom - height } else { mon.top },
        right: mon.right,
        bottom: if bottom { mon.bottom } else { mon.top + height },
    };
    let granted;
    unsafe {
        let mut abd = data(hwnd);
        abd.uEdge = if bottom { ABE_BOTTOM } else { ABE_TOP };
        abd.rc = want;
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        // Windows trims the rectangle around other bars on the screen, including the native
        // taskbar, which is still visible for a moment at login.
        abd.rc = want;
        SHAppBarMessage(ABM_SETPOS, &mut abd);
        // SETPOS trims it again; the reservation Windows keeps is fine (it only shapes the work
        // area), but the bar itself is still drawn across the whole top strip.
        abd.rc = want;
        // Before the move below, which must go to the new spot.
        set_docked(hwnd, Some(want));
        granted = abd.rc;
        if std::env::var_os("COWBAR_DEBUG").is_some() {
            eprintln!(
                "cowbar: docked rect L={} T={} R={} B={}",
                abd.rc.left, abd.rc.top, abd.rc.right, abd.rc.bottom
            );
        }
        let (after, flags) = if crate::fullscreen::is_lowered(hwnd) {
            (None, SWP_NOACTIVATE | SWP_NOZORDER)
        } else {
            (Some(HWND_TOPMOST), SWP_NOACTIVATE)
        };
        let _ = SetWindowPos(
            hwnd,
            after,
            abd.rc.left,
            abd.rc.top,
            abd.rc.right - abd.rc.left,
            abd.rc.bottom - abd.rc.top,
            flags,
        );
    }
    granted
}

// --------------------------------------------------------------------------------------------- The
// native taskbar
// ---------------------------------------------------------------------------------------------

/// Take over the native taskbar, once: remember how it was, switch it to auto-hide so it stops
/// reserving space, start the watchdog, and (if `hide`) hide its windows.
pub fn take_over_taskbar(owner: HWND, hide: bool) {
    if !TAKEN.swap(true, Ordering::SeqCst) {
        unsafe {
            let state = SHAppBarMessage(ABM_GETSTATE, &mut data(owner)) as u32;
            ORIGINAL_STATE.store(state, Ordering::SeqCst);
            STATE_SAVED.store(true, Ordering::SeqCst);
            BAR_HWND.store(owner.0 as isize, Ordering::SeqCst);

            let mut st = data(owner);
            st.lParam = LPARAM((state | ABS_AUTOHIDE) as isize);
            SHAppBarMessage(ABM_SETSTATE, &mut st);
            spawn_watchdog(state);
            // Explorer re-shows the taskbar now and then (Start menu, display changes, edge
            // reveal), so a small thread keeps it hidden while `bar.hide_taskbar` is on.
            std::thread::spawn(|| {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    keep_hidden();
                }
            });
            if std::env::var_os("COWBAR_DEBUG").is_some() {
                let after = SHAppBarMessage(ABM_GETSTATE, &mut data(owner)) as u32;
                eprintln!(
                    "cowbar: taskbar state before={state:#x} after={after:#x} (autohide bit={ABS_AUTOHIDE:#x})"
                );
            }
        }
    }
    set_hide(hide);
}

const TRAY_CLASSES: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

fn for_each_taskbar(mut f: impl FnMut(HWND)) {
    for class in TRAY_CLASSES {
        let c = wide(class);
        let mut prev: Option<HWND> = None;
        loop {
            let found = unsafe { FindWindowExW(None, prev, PCWSTR(c.as_ptr()), PCWSTR::null()) };
            let Ok(h) = found else { break };
            if h.0.is_null() {
                break;
            }
            // cowbar's own tray host shares the class name; it's not a taskbar.
            if h.0 as isize != crate::tray::our_window() {
                f(h);
            }
            prev = Some(h);
        }
    }
}

fn hide_now() {
    let mut any = false;
    for_each_taskbar(|h| unsafe {
        // Counts as hidden even if an earlier run (force-killed) left it that way, so turning
        // the option off or quitting still brings it back.
        set_see_through(h, true);
        any = true;
        if IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
        }
    });
    if any {
        HID.store(true, Ordering::SeqCst);
    }
}

/// Show every taskbar window.
pub fn show_all() {
    for_each_taskbar(|h| unsafe {
        set_see_through(h, false);
        let _ = ShowWindow(h, SW_SHOWNA);
    });
}

/// Make a taskbar window fully transparent, or solid again; true if it changed. Explorer re-shows
/// a hidden taskbar before `keep_hidden` can react, which flickers over the bar: a transparent one
/// draws nothing (and lets clicks through) in the meantime. Only a window that is layered with
/// alpha 0 counts as ours to make solid, so this also works from the watchdog process.
fn set_see_through(h: HWND, on: bool) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let layered = ex & WS_EX_LAYERED.0 as isize != 0;
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        let clear = layered
            && GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && flags.0 & LWA_ALPHA.0 != 0
            && alpha == 0;
        if on == clear {
            return false;
        }
        if on {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
            SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_ok()
        } else {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
            true
        }
    }
}

/// Turn "keep the taskbar hidden" on or off at runtime (config hot reload).
pub fn set_hide(hide: bool) {
    HIDE.store(hide, Ordering::SeqCst);
    if hide {
        hide_now();
    } else if HID.swap(false, Ordering::SeqCst) {
        show_all();
    }
}

/// Explorer re-shows the taskbar now and then (Start menu, display changes, restarts): call this a
/// few times a second to keep it hidden.
pub fn keep_hidden() {
    if HIDE.load(Ordering::SeqCst) {
        hide_now();
    }
}

/// Put the native taskbar back the way we found it.
pub fn restore_taskbar() {
    // Stop the keep-hidden thread first, or it could hide the taskbar again right after we show it.
    HIDE.store(false, Ordering::SeqCst);
    if HID.swap(false, Ordering::SeqCst) {
        show_all();
    }
    if STATE_SAVED.load(Ordering::SeqCst) {
        set_state(ORIGINAL_STATE.load(Ordering::SeqCst));
    }
}

fn set_state(state: u32) {
    unsafe {
        let hwnd = HWND(BAR_HWND.load(Ordering::SeqCst) as *mut _);
        let mut abd = data(hwnd);
        abd.lParam = LPARAM(state as isize);
        SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

/// Spawn a tiny copy of ourselves that waits for us to die and restores the taskbar, so even a
/// force-kill from Task Manager can't leave it hidden.
fn spawn_watchdog(state: u32) {
    use std::os::windows::process::CommandExt;
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .args([
                "--watchdog",
                &std::process::id().to_string(),
                &state.to_string(),
            ])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn();
    }
}

/// Entry point for `cowbar --watchdog <pid> <state>`.
/// Returns the bar's exit code, if it could be read.
pub fn run_watchdog(pid: u32, state: u32) -> Option<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    let mut exit = None;
    unsafe {
        let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        if let Ok(h) = OpenProcess(access, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let mut code = 0u32;
            if GetExitCodeProcess(h, &mut code).is_ok() {
                exit = Some(code);
            }
            let _ = CloseHandle(h);
        }
    }
    show_all();
    set_state(state);
    exit
}

unsafe extern "system" fn ctrl_handler(_: u32) -> BOOL {
    restore_taskbar();
    BOOL(0) // let default handling continue (exit)
}

pub fn install_ctrl_handler() {
    unsafe {
        let handler: PHANDLER_ROUTINE = Some(ctrl_handler);
        let _ = SetConsoleCtrlHandler(handler, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_docked_bar_cannot_be_moved_or_resized() {
        let rc = RECT { left: 2560, top: 0, right: 4480, bottom: 29 };
        let mut pos = WINDOWPOS { x: 2560, y: 48, cx: 100, cy: 100, ..Default::default() };
        hold_docked(&mut pos, rc);
        assert_eq!((pos.x, pos.y, pos.cx, pos.cy), (2560, 0, 1920, 29));
        // A change that doesn't move or size it (z-order only) is left alone.
        let mut pos = WINDOWPOS { flags: SWP_NOMOVE | SWP_NOSIZE, ..Default::default() };
        hold_docked(&mut pos, rc);
        assert_eq!((pos.x, pos.y, pos.cx, pos.cy), (0, 0, 0, 0));
    }

    #[test]
    fn a_work_area_fight_backs_off_to_a_minute() {
        let mut b = WORK_BACKOFF_MIN;
        for _ in 0..10 {
            b = next_backoff(Some(Duration::from_millis(300)), b);
        }
        assert_eq!(b, WORK_BACKOFF_MAX);
        // Ours held for a while: Explorer changing it later isn't a fight.
        assert_eq!(next_backoff(Some(Duration::from_secs(30)), b), WORK_BACKOFF_MIN);
        assert_eq!(next_backoff(None, b), WORK_BACKOFF_MIN);
    }
}

/// Where Windows' own (hidden) taskbar goes (`[bar] taskbar_side`): "follow" the bar's edge, so
/// windows minimize toward cowbar, the "opposite" edge, or "leave" it where it is.
/// Windows' settings changed (someone used the taskbar settings, say). Their changes stand, but
/// cowbar stays in charge of the screen: the taskbar goes back to auto-hide (so it reserves no
/// space) and stays hidden.
pub fn reassert_taskbar() {
    if !TAKEN.load(Ordering::SeqCst) {
        return;
    }
    unsafe {
        let owner = HWND(BAR_HWND.load(Ordering::SeqCst) as *mut _);
        let state = SHAppBarMessage(ABM_GETSTATE, &mut data(owner)) as u32;
        if state & ABS_AUTOHIDE == 0 {
            set_state(state | ABS_AUTOHIDE);
        }
    }
    keep_hidden();
}

pub fn move_taskbar(side: &str) {
    // Only when the choice or the bar's edge changes (and once at startup): a change made in
    // Windows' own Settings is left alone otherwise.
    static LAST: std::sync::Mutex<Option<(String, bool)>> = std::sync::Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = (side.to_string(), is_bottom());
        if last.as_ref() == Some(&now) {
            return;
        }
        *last = Some(now);
    }
    let want_bottom = match side {
        "follow" => is_bottom(),
        "opposite" => !is_bottom(),
        _ => return,
    };
    // One move at a time (switching top/bottom quickly).
    static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    // Newer Windows 11 has its own taskbar-position setting, applied at once: no restart.
    if set_taskbar_location(want_bottom) {
        return;
    }
    move_taskbar_by_restart(want_bottom);
}

/// Windows 11's own taskbar position (`TaskbarLocation`: 1 top, 3 bottom). False on Windows
/// versions that don't have it.
fn set_taskbar_location(bottom: bool) -> bool {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use windows::core::w;
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");
    let mut cur = 0u32;
    let mut len = 4u32;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, key, w!("TaskbarLocation"), RRF_RT_REG_DWORD, None, Some(&mut cur as *mut u32 as *mut _), Some(&mut len)).0 != 0 {
            return false;
        }
        let want: u32 = if bottom { 3 } else { 1 };
        if cur == want {
            return true;
        }
        if RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("TaskbarLocation"), REG_DWORD.0, Some(&want as *const u32 as *const _), 4).0 != 0 {
            return false;
        }
        // The taskbar moves when told its settings changed.
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("TraySettings").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        );
    }
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!("cowbar: Windows' taskbar moved to the {}", if bottom { "bottom" } else { "top" });
    }
    true
}

/// Older Windows: the edge lives in StuckRects3, read only when Explorer starts, so Explorer
/// restarts once.
fn move_taskbar_by_restart(want_bottom: bool) {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
    };
    use windows::core::w;
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StuckRects3");
    let read = || {
        let mut buf = [0u8; 256];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key, w!("Settings"), RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)).0 == 0
        };
        (ok && len >= 13).then_some((buf, len))
    };
    // Byte 12: 1 = top, 3 = bottom.
    let want = if want_bottom { 3u8 } else { 1u8 };
    match read() {
        Some((buf, _)) if buf[12] == want => return,
        None => return,
        _ => {}
    }
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!("cowbar: moving Windows' taskbar to the {}; restarting Explorer", if want_bottom { "bottom" } else { "top" });
    }
    // Explorer first, and cleanly: it saves its taskbar position as it closes (which would
    // overwrite ours), and Windows starts it again by itself after a forced kill. Asked to exit
    // (what "Exit Explorer" does), it saves, closes and stays closed until it's started below.
    let explorer_running = || {
        std::process::Command::new("tasklist.exe")
            .args(["/fi", "imagename eq explorer.exe", "/nh"])
            .creation_flags(NO_WINDOW)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("explorer.exe"))
            .unwrap_or(false)
    };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, PostMessageW};
        // Explorer's taskbar, not cowbar's own window of the same class (for tray icons).
        let ours = crate::tray::our_window();
        let mut after: Option<HWND> = None;
        while let Ok(tray) = FindWindowExW(None, after, w!("Shell_TrayWnd"), None) {
            if tray.0.is_null() {
                break;
            }
            if tray.0 as isize != ours {
                // WM_USER + 436: the taskbar's own "exit Explorer".
                let _ = PostMessageW(Some(tray), 0x0400 + 436, WPARAM(0), LPARAM(0));
                break;
            }
            after = Some(tray);
        }
    }
    let t0 = std::time::Instant::now();
    while explorer_running() && t0.elapsed() < std::time::Duration::from_secs(6) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    if explorer_running() {
        // It didn't exit in time: force it.
        let _ = std::process::Command::new("taskkill.exe")
            .args(["/f", "/im", "explorer.exe"])
            .creation_flags(NO_WINDOW)
            .status();
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    if let Some((mut buf, len)) = read() {
        buf[12] = want;
        unsafe {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("Settings"), REG_BINARY.0, Some(buf.as_ptr() as *const _), len);
        }
    }
    let _ = std::process::Command::new("explorer.exe").spawn();
}
