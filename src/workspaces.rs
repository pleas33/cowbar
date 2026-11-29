//! Virtual desktops.
use std::ffi::c_void;

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, KEYEVENTF_KEYUP, VK_CONTROL, VK_D, VK_F4, VK_LEFT, VK_LWIN, VK_RIGHT,
    VK_RWIN, keybd_event,
};
use windows::core::PCWSTR;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Desktops {
    pub count: usize,
    /// Zero-based index of the desktop being shown.
    pub current: usize,
}

impl Default for Desktops {
    fn default() -> Self {
        Self {
            count: 1,
            current: 0,
        }
    }
}

/// Marks keys we inject so our own keyboard hook ignores them (same tag as hotkey.rs).
const MAGIC: usize = 0x00C0_FFEE;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_binary(subkey: &str, value: &str) -> Option<Vec<u8>> {
    let (sk, v) = (wide(subkey), wide(value));
    let mut len = 0u32;
    unsafe {
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut len),
        );
        if r.0 != 0 || len == 0 || len > 64 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut len),
        );
        if r.0 != 0 {
            return None;
        }
        buf.truncate(len as usize);
        Some(buf)
    }
}

/// Count and current desktop.
pub fn read() -> Desktops {
    const BASE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
    let ids =
        read_binary(&format!(r"{BASE}\VirtualDesktops"), "VirtualDesktopIDs").unwrap_or_default();
    let count = (ids.len() / 16).max(1);
    let mut sid = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut sid);
    }
    let cur = read_binary(
        &format!(r"{BASE}\SessionInfo\{sid}\VirtualDesktops"),
        "CurrentVirtualDesktop",
    )
    .or_else(|| read_binary(&format!(r"{BASE}\VirtualDesktops"), "CurrentVirtualDesktop"));
    let current = cur
        .filter(|c| c.len() >= 16)
        .and_then(|c| ids.as_chunks::<16>().0.iter().position(|id| id == &c[..16]))
        .unwrap_or(0)
        .min(count - 1);
    Desktops { count, current }
}

fn held(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// Press `key` with the given modifiers.
fn chord(mods: &[u16], key: u16) {
    let to_press: Vec<u16> = mods
        .iter()
        .copied()
        .filter(|m| {
            if *m == VK_LWIN.0 {
                !(held(VK_LWIN.0) || held(VK_RWIN.0))
            } else {
                !held(*m)
            }
        })
        .collect();
    unsafe {
        for m in &to_press {
            keybd_event(*m as u8, 0, Default::default(), MAGIC);
        }
        keybd_event(key as u8, 0, Default::default(), MAGIC);
        keybd_event(key as u8, 0, KEYEVENTF_KEYUP, MAGIC);
        for m in to_press.iter().rev() {
            keybd_event(*m as u8, 0, KEYEVENTF_KEYUP, MAGIC);
        }
    }
}

/// Show the desktop, or bring the windows back if they were hidden: Windows' own Win+D toggle.
pub fn toggle_show_desktop() {
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!(
            "cowbar: toggle_show_desktop: win held={} (a held Win means the chord skips pressing it)",
            held(VK_LWIN.0) || held(VK_RWIN.0)
        );
    }
    chord(&[VK_LWIN.0], VK_D.0);
}

/// True while the desktop is what has focus (after Win+D, or a click on the wallpaper): the
/// foreground window is then the desktop's own window, class Progman or WorkerW.
pub fn desktop_shown() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(h, &mut buf);
        if n <= 0 {
            return false;
        }
        let class = String::from_utf16_lossy(&buf[..n as usize]);
        class == "Progman" || class == "WorkerW"
    }
}

/// New desktop (Windows also switches to it, like Win+Ctrl+D does).
pub fn add() {
    chord(&[VK_LWIN.0, VK_CONTROL.0], VK_D.0);
}

/// Close the desktop being shown; its windows move to the neighbour.
pub fn close_current() {
    chord(&[VK_LWIN.0, VK_CONTROL.0], VK_F4.0);
}

/// Move from desktop `from` to desktop `to` by pressing Win+Ctrl+Left/Right the right number of
/// times.
pub fn switch(from: usize, to: usize) {
    let (key, n) = if to > from {
        (VK_RIGHT.0, to - from)
    } else {
        (VK_LEFT.0, from - to)
    };
    let mut at = from;
    for step in 0..n {
        chord(&[VK_LWIN.0, VK_CONTROL.0], key);
        if step + 1 == n {
            break;
        }
        // Explorer drops presses that arrive mid-slide: wait until it has actually moved on
        // (usually well under the old fixed quarter second), so the steps chain smoothly.
        let next = if to > from { at + 1 } else { at.saturating_sub(1) };
        let t0 = std::time::Instant::now();
        while read().current != next && t0.elapsed() < std::time::Duration::from_millis(450) {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
        at = next;
    }
}

/// Each desktop's name as Windows has it ("Desktop 1", or the name it was given).
pub fn names(count: usize) -> Vec<String> {
    const BASE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
    let ids = read_binary(BASE, "VirtualDesktopIDs").unwrap_or_default();
    (0..count)
        .map(|i| {
            ids.get(i * 16..i * 16 + 16)
                .and_then(|b| read_string(&format!(r"{BASE}\Desktops\{}", guid(b)), "Name"))
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("Desktop {}", i + 1))
        })
        .collect()
}

/// A desktop id as the registry spells it: {xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}.
fn guid(b: &[u8]) -> String {
    format!(
        "{{{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn read_string(subkey: &str, value: &str) -> Option<String> {
    use windows::Win32::System::Registry::RRF_RT_REG_SZ;
    let (sk, v) = (wide(subkey), wide(value));
    let mut buf = [0u16; 260];
    let mut len = (buf.len() * 2) as u32;
    unsafe {
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sk.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut len),
        );
        if r.0 != 0 {
            return None;
        }
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

#[cfg(test)]
mod name_tests {
    #[test]
    fn desktop_ids_are_spelled_like_the_registry() {
        let b = [0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF];
        assert_eq!(super::guid(&b), "{00112233-4455-6677-8899-AABBCCDDEEFF}");
        assert_eq!(super::names(1).len(), 1);
    }
}
