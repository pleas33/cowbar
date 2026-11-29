//! Keeps Windows' own Start menu from staying open while cowbar is taking over the Win key.
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GetMessageW, GetWindowThreadProcessId, IsWindow, MSG, PostMessageW,
    SC_CLOSE, SetForegroundWindow, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_SYSCOMMAND,
};
use windows::core::PWSTR;

/// A Win press this recent (ms) makes a Start window that appears now cowbar's business.

static ENABLED: AtomicBool = AtomicBool::new(false);
/// The last ordinary (non-shell) window that had the foreground, to hand it back.
static LAST_NORMAL: AtomicIsize = AtomicIsize::new(0);
/// Is cowbar's own menu open?
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static STARTED: OnceLock<()> = OnceLock::new();
/// Process ids already identified as Start / Search hosts.
static START_PIDS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Turn the guard on or off (follows `block_start`).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    crate::startblock::set(on);
}

/// Tell the guard whether cowbar's menu is open.
pub fn menu_open() -> bool {
    MENU_OPEN.load(Ordering::Relaxed)
}

pub fn set_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Relaxed);
}

/// The Start / Search hosts.
fn is_start_host(exe: &str) -> bool {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    name.eq_ignore_ascii_case("StartMenuExperienceHost.exe")
        || name.eq_ignore_ascii_case("SearchHost.exe")
        || name.eq_ignore_ascii_case("SearchApp.exe")
}

fn exe_of(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(proc);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Should a Start window that just took the foreground be dismissed?
/// With Start blocked, Windows' Start never stays, whatever opened it. Only a Win shortcut cowbar
/// passed on to Windows (Win+S: search lives in the same program as Start) may show it.
fn should_dismiss(enabled: bool, ms_since_replay: Option<u64>) -> bool {
    enabled && !ms_since_replay.is_some_and(|d| d <= REPLAY_GRACE_MS)
}

const REPLAY_GRACE_MS: u64 = 1500;

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.0.is_null() {
        return;
    }
    // The exe lookup is the slow part of this callback, and every millisecond here is a millisecond
    // Start is visible.
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let known_start = pid != 0 && START_PIDS.lock().is_ok_and(|p| p.contains(&pid));
    let exe = if known_start {
        String::new()
    } else {
        let Some(exe) = exe_of(hwnd) else { return };
        exe
    };
    if !known_start && is_start_host(&exe) && let Ok(mut p) = START_PIDS.lock() {
        p.push(pid);
    }
    if !known_start && !is_start_host(&exe) {
        // Explorer's desktop and cowbar's own windows (skipped by the hook flag) are not somewhere
        // to send the user back to; everything else is.
        let name = exe.rsplit('\\').next().unwrap_or("");
        if !name.eq_ignore_ascii_case("explorer.exe") {
            LAST_NORMAL.store(hwnd.0 as isize, Ordering::Relaxed);
        }
        return;
    }
    let win = crate::hotkey::last_replay_ms();
    let since = (win != 0).then(|| crate::hotkey::now_ms().saturating_sub(win));
    let (enabled, menu_open) = (ENABLED.load(Ordering::Relaxed), MENU_OPEN.load(Ordering::Relaxed));
    let dismiss = should_dismiss(enabled, since);
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!(
            "cowbar: start guard: start/search came forward (pid {pid}) enabled={enabled} \
             menu_open={menu_open} ms_since_win={since:?} -> dismiss={dismiss}"
        );
    }
    if !dismiss {
        return;
    }
    if std::env::var_os("COWBAR_DEBUG").is_some() {
        eprintln!("cowbar: start guard: dismissing start/search (pid {pid})");
    }
    unsafe {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowThreadProcessId, SW_HIDE, ShowWindowAsync, SwitchToThisWindow,
        };
        // Joined to Start's input for a moment, cowbar may hand the foreground over.
        let start_thread = GetWindowThreadProcessId(hwnd, None);
        let me = GetCurrentThreadId();
        let joined = start_thread != 0 && AttachThreadInput(start_thread, me, true).as_bool();
        // Hidden at once, so nothing is drawn...
        let _ = ShowWindowAsync(hwnd, SW_HIDE);
        // ...and the foreground handed back right away: a hidden Start that keeps the foreground
        // keeps keys from reaching cowbar's hook, so the next Win press would open Start again.
        let mut back = HWND(LAST_NORMAL.load(Ordering::Relaxed) as *mut _);
        if back.0.is_null() || !IsWindow(Some(back)).as_bool() {
            back = FindWindowW(windows::core::w!("Progman"), None).unwrap_or_default();
        }
        if !back.0.is_null() && !SetForegroundWindow(back).as_bool() {
            SwitchToThisWindow(back, true);
        }
        if joined {
            let _ = AttachThreadInput(start_thread, me, false);
        }
        let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}

/// Start watching foreground changes.
pub fn start() {
    if STARTED.set(()).is_err() {
        return;
    }
    std::thread::Builder::new()
        .name("cowbar-startguard".into())
        .spawn(|| unsafe {
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_invalid() {
                eprintln!("cowbar: could not watch the foreground window");
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_start_and_search_hosts_only() {
        assert!(is_start_host(
            r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe"
        ));
        assert!(is_start_host(
            r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"
        ));
        assert!(is_start_host("searchhost.EXE"));
        assert!(!is_start_host(r"C:\Windows\explorer.exe"));
        assert!(!is_start_host(r"C:\Program Files\Mozilla Firefox\firefox.exe"));
        assert!(!is_start_host(r"C:\dev\cowbar\target\release\cowbar.exe"));
    }

    #[test]
    fn start_never_stays_unless_a_win_shortcut_asked_for_it() {
        assert!(should_dismiss(true, None));
        assert!(should_dismiss(true, Some(REPLAY_GRACE_MS + 1)));
        // Win+S just passed on to Windows: search may open.
        assert!(!should_dismiss(true, Some(200)));
        // With block_start off, Start always belongs to Windows.
        assert!(!should_dismiss(false, None));
    }
}
