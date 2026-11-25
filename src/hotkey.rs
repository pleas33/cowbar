//! Global Win+Space hotkey (and optionally swallowing the lone Win-key tap that opens Start).
//! Runs a low-level keyboard hook on its own thread with its own message loop, so a busy UI
//! thread can never stall the user's typing.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_LWIN, VK_RWIN, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, SetWindowsHookExW, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Marks key events we injected ourselves so the hook ignores them.
const MAGIC: usize = 0x00C0_FFEE;
/// Unassigned virtual key pressed between Win-down and Win-up to stop Start from opening.
const MASK_VK: u8 = 0xE8;

static WIN_SPACE: AtomicBool = AtomicBool::new(true);
static BLOCK_START: AtomicBool = AtomicBool::new(false);
static REQUEST: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static COMBO: AtomicBool = AtomicBool::new(false);
static SWALLOWED_SPACE: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

pub fn configure(win_space: bool, block_start: bool) {
    WIN_SPACE.store(win_space, Ordering::SeqCst);
    BLOCK_START.store(block_start, Ordering::SeqCst);
}

/// True once per Win+Space press.
pub fn take() -> bool {
    REQUEST.swap(false, Ordering::SeqCst)
}

pub fn start(ctx: eframe::egui::Context) {
    if CTX.set(ctx).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), None, 0);
        if hook.is_err() {
            eprintln!("moo: could not install keyboard hook");
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
    });
}

unsafe extern "system" fn proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == 0 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if k.dwExtraInfo != MAGIC {
            let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
            let up = wp.0 as u32 == WM_KEYUP || wp.0 as u32 == WM_SYSKEYUP;
            let vk = k.vkCode;
            let is_win = vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32;
            if is_win {
                if down {
                    if !WIN_DOWN.swap(true, Ordering::SeqCst) {
                        COMBO.store(false, Ordering::SeqCst);
                    }
                } else if up {
                    WIN_DOWN.store(false, Ordering::SeqCst);
                    if !COMBO.load(Ordering::SeqCst) && BLOCK_START.load(Ordering::SeqCst) {
                        // A lone Win tap: press a dummy key so Windows doesn't open Start.
                        unsafe {
                            keybd_event(MASK_VK, 0, Default::default(), MAGIC);
                            keybd_event(MASK_VK, 0, KEYEVENTF_KEYUP, MAGIC);
                        }
                    }
                }
            } else if WIN_DOWN.load(Ordering::SeqCst) && down {
                COMBO.store(true, Ordering::SeqCst);
                if vk == VK_SPACE.0 as u32 && WIN_SPACE.load(Ordering::SeqCst) {
                    SWALLOWED_SPACE.store(true, Ordering::SeqCst);
                    REQUEST.store(true, Ordering::SeqCst);
                    // Windows never saw the Space, so it would treat the Win release as a
                    // lone tap and open Start. Press a dummy key while Win is still down.
                    unsafe {
                        keybd_event(MASK_VK, 0, Default::default(), MAGIC);
                        keybd_event(MASK_VK, 0, KEYEVENTF_KEYUP, MAGIC);
                    }
                    if let Some(c) = CTX.get() {
                        c.request_repaint();
                    }
                    return LRESULT(1);
                }
            } else if up && vk == VK_SPACE.0 as u32 && SWALLOWED_SPACE.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
