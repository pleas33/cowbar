//! Which open programs want attention: apps flash their taskbar button when something happens
//! (a Discord message, a finished download, ...). Windows tells registered "shell hook" windows
//! about those flashes; cowbar listens with a hidden window and highlights that program's icon
//! until it's brought to the front. Nothing is hooked or injected anywhere.
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    RegisterShellHookWindow, RegisterWindowMessageW, TranslateMessage, WINDOW_EX_STYLE, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

const HSHELL_WINDOWACTIVATED: usize = 4;
const HSHELL_RUDEAPPACTIVATED: usize = 0x8004;
const HSHELL_FLASH: usize = 0x8006;
const HSHELL_WINDOWDESTROYED: usize = 2;

static WANT: Mutex<Option<HashSet<isize>>> = Mutex::new(None);
static SHELLHOOK: OnceLock<u32> = OnceLock::new();
static CTX: OnceLock<egui::Context> = OnceLock::new();

fn with<R>(f: impl FnOnce(&mut HashSet<isize>) -> R) -> R {
    let mut g = WANT.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashSet::new))
}

/// Does this window want attention?
pub fn wants(hwnd: isize) -> bool {
    with(|s| s.contains(&hwnd))
}

/// The user looked at it.
pub fn seen(hwnd: isize) {
    with(|s| {
        s.remove(&hwnd);
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if Some(&msg) == SHELLHOOK.get() {
        let target = lp.0;
        match wp.0 {
            HSHELL_FLASH => with(|s| {
                s.insert(target);
            }),
            HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED | HSHELL_WINDOWDESTROYED => seen(target),
            _ => return LRESULT(0),
        }
        if let Some(c) = CTX.get() {
            c.request_repaint();
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Start listening (once), on its own thread.
pub fn start(ctx: egui::Context) {
    if CTX.set(ctx).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let _ = SHELLHOOK.set(RegisterWindowMessageW(w!("SHELLHOOK")));
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            lpszClassName: w!("cowbar-attention"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            w!("cowbar-attention"),
            w!("cowbar attention"),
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
            return;
        };
        let _ = RegisterShellHookWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}
