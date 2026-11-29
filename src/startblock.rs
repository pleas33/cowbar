//! Windows' Start never opens while cowbar blocks it (`[launcher] block_start`): the small
//! cowbar-shellhook DLL goes into Explorer (see shellhook/lib.rs) and turns every "open Start" into
//! "open cowbar's menu". Explorer looks for the hidden window here to know cowbar wants that; with
//! the window gone (blocking off, cowbar closed), Start works as usual again.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    GetWindowThreadProcessId, HHOOK, HOOKPROC, MSG, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_GETMESSAGE, WINDOW_EX_STYLE,
    WM_CLOSE, WM_DESTROY, WM_NULL, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, s, w};

static WANT: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// The hidden window, while blocking (as isize).
static WINDOW: Mutex<isize> = Mutex::new(0);

pub fn set(on: bool) {
    WANT.store(on, Ordering::SeqCst);
    if on && !RUNNING.swap(true, Ordering::SeqCst) {
        std::thread::Builder::new().name("cowbar-startblock".into()).spawn(run).ok();
    } else if !on {
        let h = *WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// The DLL next to cowbar.exe: named after the version, so an update never has to replace a file
/// Explorer still has loaded.
fn dll_path() -> Option<std::path::PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [format!("cowbar-shellhook-{}.dll", env!("CARGO_PKG_VERSION")), "cowbar_shellhook.dll".into()]
        .into_iter()
        .map(|n| dir.join(n))
        .find(|p| p.exists())
}

static HOOK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn take_hook() -> Option<HHOOK> {
    let h = HOOK.swap(0, Ordering::SeqCst);
    (h != 0).then(|| HHOOK(h as *mut _))
}

/// Hook the desktop window's thread in Explorer, which loads the DLL there.
unsafe fn hook_explorer() {
    unsafe {
        if let Some(h) = take_hook() {
            let _ = UnhookWindowsHookEx(h);
        }
        let Some(path) = dll_path() else {
            debug("cowbar-shellhook DLL not found");
            return;
        };
        let Ok(module) = LoadLibraryW(&HSTRING::from(path.as_os_str())) else { return };
        let Some(proc) = GetProcAddress(module, s!("cowbar_getmsg")) else { return };
        let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) else { return };
        let thread = GetWindowThreadProcessId(progman, None);
        if thread == 0 {
            return;
        }
        let proc: HOOKPROC = Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
        >(proc));
        match SetWindowsHookExW(WH_GETMESSAGE, proc, Some(HINSTANCE(module.0)), thread) {
            Ok(h) => {
                HOOK.store(h.0 as isize, Ordering::SeqCst);
                // Wake the thread so the DLL loads and sets itself up now, not on the first Win press.
                let _ = PostMessageW(Some(progman), WM_NULL, WPARAM(0), LPARAM(0));
                debug("start block hooked into Explorer");
            }
            Err(e) => debug(&format!("start block hook failed: {e}")),
        }
    }
}

fn debug(m: &str) {
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!("cowbar: {m}");
    }
}

static mut OPEN_MSG: u32 = 0;
static mut TASKBAR_CREATED: u32 = 0;

unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if m == OPEN_MSG && m != 0 {
            crate::hotkey::request_menu();
            return LRESULT(0);
        }
        if m == TASKBAR_CREATED && m != 0 {
            // Explorer restarted: into the new one.
            hook_explorer();
            return LRESULT(0);
        }
        if m == windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE {
            // Someone moved the taskbar in Windows' Settings: back where cowbar keeps it.
            crate::appbar::reassert_taskbar();
        }
        if m == WM_DESTROY {
            windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

fn run() {
    unsafe {
        OPEN_MSG = RegisterWindowMessageW(w!("cowbar.OpenMenu"));
        TASKBAR_CREATED = RegisterWindowMessageW(w!("TaskbarCreated"));
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("cowbar.StartBlock");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        loop {
            // A top-level (not message-only) window, so it hears TaskbarCreated; never shown.
            let Ok(h) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("cowbar-start-block"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(inst.into()),
                None,
            ) else {
                break;
            };
            *WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = h.0 as isize;
            hook_explorer();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_CLOSE && msg.hwnd == h {
                    let _ = DestroyWindow(h);
                    continue;
                }
                DispatchMessageW(&msg);
            }
            *WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = 0;
            if let Some(hk) = take_hook() {
                let _ = UnhookWindowsHookEx(hk);
            }
            // Turned back on while closing: start over.
            if !WANT.load(Ordering::SeqCst) {
                break;
            }
        }
        RUNNING.store(false, Ordering::SeqCst);
    }
}
