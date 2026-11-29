//! Win32 AppBar docking (one bar per monitor) and handling of the native taskbar.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GWLP_WNDPROC, WM_NCCALCSIZE, WNDPROC,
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
    ABE_TOP, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE,
    ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GWL_STYLE, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    HWND_TOPMOST, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNA, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{BOOL, PCWSTR};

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

/// Put the popup window titled `title` at physical screen pixel (`x`, `y`) on `mon`, sized
/// `w_pts` x `h_pts` points at that monitor's own scale, kept inside the monitor. Popups are
/// placed in physical pixels because logical coordinates mean different things on monitors with
/// different scaling. Safe to call every frame; does nothing until the window exists.
pub fn place_popup(title: &str, mon: Mon, x: i32, y: i32, w_pts: f32, h_pts: f32) {
    let w = (w_pts * mon.scale).round() as i32;
    let h = (h_pts * mon.scale).round() as i32;
    let x = x.clamp(mon.left, (mon.right - w).max(mon.left));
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

/// winit answers WM_NCCALCSIZE for undecorated windows by leaving a 1px band along the top
/// outside the client area, which Windows paints light grey: the "white line" above the bar.
/// Answer it ourselves so the client area is the whole window, whatever the style bits say.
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
    let old = OLD_PROCS
        .lock()
        .ok()
        .and_then(|m| m.iter().find(|(h, _)| *h == hwnd.0 as isize).map(|(_, p)| *p))
        .unwrap_or(0);
    // SAFETY: `old` is the window procedure GetWindowLongPtrW returned for this very window.
    let old: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(old) };
    unsafe { CallWindowProcW(old, hwnd, msg, wparam, lparam) }
}

/// (window, its previous window procedure). Plain GWLP_WNDPROC subclassing, not comctl32's
/// SetWindowSubclass: without a v6 manifest Windows loads comctl32 v5, which lacks it.
static OLD_PROCS: std::sync::Mutex<Vec<(isize, isize)>> = std::sync::Mutex::new(Vec::new());

/// Make the whole window client area. Cheap to call every frame: does nothing once installed.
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

/// Overlay windows (the volume pop-up): never take focus from what the user is doing, and let
/// DWM round the corners, with its soft shadow, to roughly the theme's radius. Cheap to call
/// every frame: does the work only when the window or the look changes.
pub fn style_overlay(title: &str, radius: f32, border: eframe::egui::Color32, show_border: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, WS_EX_NOACTIVATE};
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

/// A bar registered as an AppBar on one monitor. Dropping it releases that monitor's space;
/// it does not touch the taskbar (see `restore_taskbar`).
pub struct AppBarGuard {
    hwnd: HWND,
    rc: RECT,
    /// cowbar set this monitor's work area itself (see `keep_work_area`): put it back on drop.
    work_set: bool,
    /// When cowbar last set the work area, and how long to wait before the next try. If Explorer
    /// puts its own work area straight back, setting ours again would start a loop: each change
    /// makes Explorer's taskbars re-dock and recompute it (seen at 4x a second, a whole CPU core
    /// in Explorer). So each quick revert doubles the wait, up to a minute.
    work_last: Option<std::time::Instant>,
    work_backoff: std::time::Duration,
}

const WORK_BACKOFF_MIN: std::time::Duration = std::time::Duration::from_secs(1);
const WORK_BACKOFF_MAX: std::time::Duration = std::time::Duration::from_secs(60);

/// The next wait after a set at `last`: double it if Explorer undid the last one within 10 s,
/// back to the minimum if ours held for a while.
fn next_backoff(since_last: Option<std::time::Duration>, cur: std::time::Duration) -> std::time::Duration {
    match since_last {
        Some(d) if d < std::time::Duration::from_secs(10) => (cur * 2).min(WORK_BACKOFF_MAX),
        _ => WORK_BACKOFF_MIN,
    }
}

impl AppBarGuard {
    /// Register `hwnd` as an AppBar. It reserves nothing until `place_on` is called.
    pub fn register(hwnd: HWND) -> Self {
        unsafe {
            // A bar must not be draggable, resizable or minimisable (Win+D would otherwise hide
            // it with everything else): drop the frame and the min/max buttons.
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
    /// Windows is meant to shrink the monitor's work area for a registered AppBar, but on
    /// secondary monitors it often doesn't (notably with the taskbar hidden): maximized windows
    /// then cover the bar, and look full-screen to cowbar. So check the work area and, when it
    /// starts above the bar's bottom edge, set it ourselves. Explorer can reset it later (display
    /// changes, restarts): this runs every frame and only acts when it's wrong.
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
            if mi.rcWork.top >= self.rc.bottom && mi.rcWork.bottom == mi.rcMonitor.bottom {
                return;
            }
            // Wrong again: wait out the backoff, and lengthen it if Explorer undid ours quickly.
            let since = self.work_last.map(|t| t.elapsed());
            if since.is_some_and(|d| d < self.work_backoff) {
                return;
            }
            self.work_backoff = next_backoff(since, self.work_backoff);
            self.work_last = Some(std::time::Instant::now());
            let mut work = mi.rcWork;
            work.top = work.top.max(self.rc.bottom);
            work.bottom = mi.rcMonitor.bottom;
            // No SPIF_SENDCHANGE: broadcasting the change makes Explorer recompute work areas,
            // which wipes this one again, a loop. New and re-maximized windows read it anyway.
            if SystemParametersInfoW(
                SPI_SETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut std::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
            {
                self.work_set = true;
                if std::env::var_os("COWBAR_DEBUG").is_some() {
                    eprintln!("cowbar: set work area top to {} on monitor at {}", work.top, mi.rcMonitor.left);
                }
            }
        }
    }
}

impl Drop for AppBarGuard {
    fn drop(&mut self) {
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
                if GetMonitorInfoW(hmon, &mut mi).as_bool() && mi.rcWork.top == self.rc.bottom {
                    let mut work = mi.rcWork;
                    work.top = mi.rcMonitor.top;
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

/// Reserve `height` pixels along the top of `mon` and move the window there. Returns the rectangle
/// Windows actually granted (another bar on the same edge can push it down).
fn place(hwnd: HWND, mon: Mon, height: i32) -> RECT {
    let want = RECT {
        left: mon.left,
        top: mon.top,
        right: mon.right,
        bottom: mon.top + height,
    };
    let granted;
    unsafe {
        let mut abd = data(hwnd);
        abd.uEdge = ABE_TOP;
        abd.rc = want;
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        // Windows trims the rectangle around other bars on the screen, including the native
        // taskbar, which is still visible for a moment at login. Keeping its trim would leave
        // the bar floating below the top edge (and a gap in the corner) until the next monitor
        // change. cowbar is the top bar: take the whole top strip of the monitor.
        abd.rc = want;
        SHAppBarMessage(ABM_SETPOS, &mut abd);
        // SETPOS trims it again; the reservation Windows keeps is fine (it only shapes the work
        // area), but the bar itself is still drawn across the whole top strip.
        abd.rc = want;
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

// ---------------------------------------------------------------------------------------------
// The native taskbar
// ---------------------------------------------------------------------------------------------

/// Take over the native taskbar, once: remember how it was, switch it to auto-hide so it stops
/// reserving space, start the watchdog, and (if `hide`) hide its windows. Call it after the first
/// bar is registered and before it is placed.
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
        if IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_HIDE);
            any = true;
        }
    });
    if any {
        HID.store(true, Ordering::SeqCst);
    }
}

/// Show every taskbar window. Also used by the watchdog, which has no other state.
pub fn show_all() {
    for_each_taskbar(|h| unsafe {
        let _ = ShowWindow(h, SW_SHOWNA);
    });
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

/// Explorer re-shows the taskbar now and then (Start menu, display changes, restarts): call this
/// a few times a second to keep it hidden.
pub fn keep_hidden() {
    if HIDE.load(Ordering::SeqCst) {
        hide_now();
    }
}

/// Put the native taskbar back the way we found it. Safe to call repeatedly.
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

/// Spawn a tiny copy of ourselves that waits for us to die and restores the taskbar,
/// so even a force-kill from Task Manager can't leave it hidden.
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
pub fn run_watchdog(pid: u32, state: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = CloseHandle(h);
        }
    }
    show_all();
    set_state(state);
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
