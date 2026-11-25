//! Win32 AppBar docking plus safe handling of the native taskbar.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::core::BOOL;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::Console::{SetConsoleCtrlHandler, PHANDLER_ROUTINE};
use windows::Win32::UI::Shell::{
    ABE_TOP, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE,
    ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowRect, SetWindowPos, HWND_TOPMOST, SM_CXSCREEN, SWP_NOACTIVATE,
};

static ORIGINAL_STATE: AtomicU32 = AtomicU32::new(0);
static STATE_SAVED: AtomicBool = AtomicBool::new(false);
static BAR_HWND: AtomicIsize = AtomicIsize::new(0);

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

/// Docks on creation, undocks and restores the taskbar on drop.
pub struct AppBarGuard {
    hwnd: HWND,
    rc: RECT,
}

impl AppBarGuard {
    /// Re-apply the docked rectangle if something (eframe/winit) moved the window.
    pub fn ensure_position(&self) {
        unsafe {
            let mut cur = RECT::default();
            if GetWindowRect(self.hwnd, &mut cur).is_err() {
                return;
            }
            let want = self.rc;
            if cur.left != want.left || cur.top != want.top || cur.right != want.right || cur.bottom != want.bottom {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    want.left,
                    want.top,
                    want.right - want.left,
                    want.bottom - want.top,
                    SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn dock_top(hwnd: HWND, height: i32) -> Self {
        unsafe {
            // Remember the user's taskbar state *before* touching it.
            let state = SHAppBarMessage(ABM_GETSTATE, &mut data(hwnd)) as u32;
            if !STATE_SAVED.swap(true, Ordering::SeqCst) {
                ORIGINAL_STATE.store(state, Ordering::SeqCst);
            }
            BAR_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

            let mut abd = data(hwnd);
            SHAppBarMessage(ABM_NEW, &mut abd);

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

            // Auto-hide the native taskbar so it stops reserving space.
            let mut st = data(hwnd);
            st.lParam = LPARAM((state | ABS_AUTOHIDE) as isize);
            SHAppBarMessage(ABM_SETSTATE, &mut st);
            spawn_watchdog(state);
            let after = SHAppBarMessage(ABM_GETSTATE, &mut data(hwnd)) as u32;
            eprintln!("moo: taskbar state before={state:#x} after={after:#x} (autohide bit={ABS_AUTOHIDE:#x})");

            // Claim the top edge of the primary monitor.
            let width = GetSystemMetrics(SM_CXSCREEN);
            let mut abd = data(hwnd);
            abd.uEdge = ABE_TOP;
            abd.rc = RECT { left: 0, top: 0, right: width, bottom: height };
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            abd.rc.bottom = abd.rc.top + height;
            SHAppBarMessage(ABM_SETPOS, &mut abd);
            eprintln!(
                "moo: docked rect L={} T={} R={} B={}",
                abd.rc.left, abd.rc.top, abd.rc.right, abd.rc.bottom
            );

            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                abd.rc.left,
                abd.rc.top,
                abd.rc.right - abd.rc.left,
                abd.rc.bottom - abd.rc.top,
                SWP_NOACTIVATE,
            );
        }
        let rc = unsafe {
            RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: height }
        };
        Self { hwnd, rc }
    }
}

impl Drop for AppBarGuard {
    fn drop(&mut self) {
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut data(self.hwnd));
        }
        restore_taskbar();
    }
}

/// Put the native taskbar back the way we found it. Safe to call repeatedly.
pub fn restore_taskbar() {
    if !STATE_SAVED.load(Ordering::SeqCst) {
        return;
    }
    set_state(ORIGINAL_STATE.load(Ordering::SeqCst));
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
            .args(["--watchdog", &std::process::id().to_string(), &state.to_string()])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn();
    }
}

/// Entry point for `moo --watchdog <pid> <state>`.
pub fn run_watchdog(pid: u32, state: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
    };
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = CloseHandle(h);
        }
    }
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
