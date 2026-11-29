//! Loaded into Explorer (by a WH_GETMESSAGE hook cowbar sets on the desktop's thread) while
//! cowbar blocks Windows' Start. The approach follows Open-Shell (MIT licensed, (c) the Open-Shell
//! Team): on Windows 11, Explorer opens Start from "shell hotkeys" for Win and Ctrl+Esc, which fire
//! even when a keyboard hook swallows the key. Here they are kept from being registered (and the
//! ones already registered are removed), so Windows falls back to a plain WM_SYSCOMMAND/SC_TASKLIST
//! to the desktop window, which the hook cancels and hands to cowbar instead. Start never opens.
//!
//! With cowbar not running (or Start blocking off), SC_TASKLIST goes through, so Start still opens.
//!
//! No dependencies: plain Win32 declarations below.
#![allow(non_snake_case, clippy::missing_safety_doc)]

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

type Hwnd = *mut c_void;
type Hmodule = *mut c_void;
type Bool = i32;

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
}

const WM_NULL: u32 = 0;
const WM_SYSCOMMAND: u32 = 0x0112;
const SC_TASKLIST: usize = 0xF130;
const PM_REMOVE: usize = 1;
const MOD_CONTROL: u32 = 0x0002;
const MOD_WIN: u32 = 0x0008;
const VK_ESCAPE: u32 = 0x1B;
const THREAD_SET_CONTEXT: u32 = 0x0010;
const PAGE_READWRITE: u32 = 0x04;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;
const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;

#[link(name = "user32")]
unsafe extern "system" {
    fn CallNextHookEx(hhk: *mut c_void, code: i32, wparam: usize, lparam: isize) -> isize;
    fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> Bool;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> Bool;
    fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Hmodule;
    fn GetModuleHandleExW(flags: u32, name: *const u16, out: *mut Hmodule) -> Bool;
    fn GetProcAddress(module: Hmodule, name: *const u8) -> *mut c_void;
    fn VirtualProtect(addr: *mut c_void, size: usize, new: u32, old: *mut u32) -> Bool;
    fn OpenThread(access: u32, inherit: Bool, id: u32) -> *mut c_void;
    fn QueueUserAPC(f: unsafe extern "system" fn(usize), thread: *mut c_void, data: usize) -> u32;
    fn CloseHandle(h: *mut c_void) -> Bool;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// cowbar's hidden window while it blocks Start (title "cowbar-start-block").
fn cowbar_window() -> Hwnd {
    let title = wide("cowbar-start-block");
    unsafe { FindWindowW(core::ptr::null(), title.as_ptr()) }
}

static SETUP: AtomicBool = AtomicBool::new(false);
static REAL_REGISTER: AtomicUsize = AtomicUsize::new(0);

type ShellRegisterHotKey = unsafe extern "system" fn(Hwnd, i32, u32, u32, Hwnd) -> Bool;

/// Explorer's ShellRegisterHotKey, minus Win and Ctrl+Esc (Start).
unsafe extern "system" fn register_hook(hwnd: Hwnd, id: i32, mods: u32, vk: u32, target: Hwnd) -> Bool {
    if (mods == MOD_WIN && vk == 0) || (mods == MOD_CONTROL && vk == VK_ESCAPE) {
        return 0;
    }
    let real = REAL_REGISTER.load(Ordering::Relaxed);
    if real == 0 {
        return 0;
    }
    let f: ShellRegisterHotKey = unsafe { core::mem::transmute(real) };
    unsafe { f(hwnd, id, mods, vk, target) }
}

/// Runs on the thread that registered the shell hotkeys (only it can remove them).
unsafe extern "system" fn drop_start_hotkeys(_: usize) {
    unsafe {
        UnregisterHotKey(core::ptr::null_mut(), 1);
        UnregisterHotKey(core::ptr::null_mut(), 2);
    }
}

/// Point `module`'s import of user32 ordinal `ordinal` at `to`; returns the old target.
unsafe fn patch_import(module: Hmodule, dll: &str, ordinal: u16, to: usize) -> Option<usize> {
    unsafe {
        let base = module as *const u8;
        if base.is_null() || *(base as *const u16) != 0x5A4D {
            return None;
        }
        let nt = base.add(*(base.add(0x3C) as *const u32) as usize);
        // IMAGE_NT_HEADERS64: optional header at +24, import directory entry at +24+120.
        let import_rva = *(nt.add(24 + 120) as *const u32) as usize;
        if import_rva == 0 {
            return None;
        }
        let mut desc = base.add(import_rva) as *const u32;
        loop {
            // IMAGE_IMPORT_DESCRIPTOR: OriginalFirstThunk, TimeDateStamp, ForwarderChain, Name, FirstThunk.
            let (oft, name, ft) = (*desc, *desc.add(3), *desc.add(4));
            if name == 0 {
                return None;
            }
            let dname = core::ffi::CStr::from_ptr(base.add(name as usize) as *const core::ffi::c_char);
            if dname.to_bytes().eq_ignore_ascii_case(dll.as_bytes()) && oft != 0 {
                let mut names = base.add(oft as usize) as *const u64;
                let mut slots = base.add(ft as usize) as *mut usize;
                while *names != 0 {
                    // Imported by ordinal: high bit set, ordinal in the low 16 bits.
                    if *names & (1 << 63) != 0 && (*names & 0xFFFF) as u16 == ordinal {
                        let mut old = 0u32;
                        if VirtualProtect(slots as *mut c_void, 8, PAGE_READWRITE, &mut old) == 0 {
                            return None;
                        }
                        let prev = *slots;
                        *slots = to;
                        VirtualProtect(slots as *mut c_void, 8, old, &mut old);
                        return Some(prev);
                    }
                    names = names.add(1);
                    slots = slots.add(1);
                }
            }
            desc = desc.add(5);
        }
    }
}

/// Once, inside Explorer: stay loaded, keep the Start hotkeys from coming back, remove the ones
/// already there.
unsafe fn setup() {
    unsafe {
        let mut me: Hmodule = core::ptr::null_mut();
        // Pinned: Explorer keeps calling into this DLL through the patched import.
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            setup as *const u16,
            &mut me,
        );
        let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
        // ShellRegisterHotKey is exported by ordinal 2671 only.
        let real = GetProcAddress(user32, 2671usize as *const u8);
        let twinui = GetModuleHandleW(wide("twinui.dll").as_ptr());
        if real.is_null() || twinui.is_null() {
            return;
        }
        REAL_REGISTER.store(real as usize, Ordering::Relaxed);
        let _ = patch_import(twinui, "user32.dll", 2671, register_hook as *const () as usize);
        let shell = FindWindowW(wide("ApplicationManager_ImmersiveShellWindow").as_ptr(), core::ptr::null());
        if !shell.is_null() {
            let thread = OpenThread(THREAD_SET_CONTEXT, 0, GetWindowThreadProcessId(shell, core::ptr::null_mut()));
            if !thread.is_null() {
                QueueUserAPC(drop_start_hotkeys, thread, 0);
                CloseHandle(thread);
            }
        }
    }
}

/// The hook cowbar sets on the desktop window's thread in Explorer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn cowbar_getmsg(code: i32, wparam: usize, lparam: isize) -> isize {
    unsafe {
        if code >= 0 && !SETUP.swap(true, Ordering::SeqCst) {
            setup();
        }
        if code >= 0 && wparam == PM_REMOVE && lparam != 0 {
            let msg = &mut *(lparam as *mut Msg);
            if msg.message == WM_SYSCOMMAND && msg.wparam & 0xFFF0 == SC_TASKLIST {
                let cowbar = cowbar_window();
                if !cowbar.is_null() {
                    msg.message = WM_NULL;
                    let open = RegisterWindowMessageW(wide("cowbar.OpenMenu").as_ptr());
                    PostMessageW(cowbar, open, 0, 0);
                }
            }
        }
        CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
    }
}
