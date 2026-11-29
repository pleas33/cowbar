//! Keeps Windows' own Start menu from staying open while cowbar is taking over the Win key.
//!
//! On some Windows builds the shell reacts to the physical Win key even when cowbar's keyboard
//! hook swallows or masks it, so Start can still pop up. A keyboard hook can't prevent that.
//! What cowbar can do is notice it straight away: Windows announces every foreground change
//! (EVENT_SYSTEM_FOREGROUND), and Start / Search come to the foreground as a window owned by
//! StartMenuExperienceHost.exe or SearchHost.exe. When that happens, and the user did not open
//! Start on purpose, we dismiss it at once and hand the foreground back.
//!
//! "On purpose" means: `block_start` is off, or the Start window appeared without a recent Win
//! press and without cowbar's menu open (e.g. the user clicked a Search shortcut). Clicking a
//! Windows notification or a Search button outside those windows is left alone.
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GetMessageW, GetWindowThreadProcessId, IsWindow, MSG, PostMessageW,
    SC_CLOSE, SW_HIDE, SetForegroundWindow, ShowWindowAsync, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_SYSCOMMAND,
};
use windows::core::PWSTR;

/// A Win press this recent (ms) makes a Start window that appears now cowbar's business. Start
/// can take over 2 s to show when its host was idle (seen on Windows 11 25H2).
const WIN_WINDOW_MS: u64 = 4000;

static ENABLED: AtomicBool = AtomicBool::new(false);
/// The last ordinary (non-shell) window that had the foreground, to hand it back.
static LAST_NORMAL: AtomicIsize = AtomicIsize::new(0);
/// Is cowbar's own menu open? Set by the UI.
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static STARTED: OnceLock<()> = OnceLock::new();
/// Process ids already identified as Start / Search hosts. A restarted host gets a new id and is
/// identified again on first sight; stale ids are harmless (a reused id is a rare false match on
/// a window that then just gets sent to the back).
static START_PIDS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Turn the guard on or off (follows `block_start`).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Tell the guard whether cowbar's menu is open.
pub fn set_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Relaxed);
}

/// The Start / Search hosts. Matching the exe name (not window class or title) because the
/// class is the generic `Windows.UI.Core.CoreWindow` and titles are localized.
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
fn should_dismiss(enabled: bool, menu_open: bool, ms_since_win: Option<u64>) -> bool {
    enabled && (menu_open || ms_since_win.is_some_and(|d| d <= WIN_WINDOW_MS))
}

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
    // The exe lookup is the slow part of this callback, and every millisecond here is a
    // millisecond Start is visible. Remember the Start/Search host process ids once seen.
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
        // Explorer's desktop and cowbar's own windows (skipped by the hook flag) are not
        // somewhere to send the user back to; everything else is.
        let name = exe.rsplit('\\').next().unwrap_or("");
        if !name.eq_ignore_ascii_case("explorer.exe") {
            LAST_NORMAL.store(hwnd.0 as isize, Ordering::Relaxed);
        }
        return;
    }
    let win = crate::hotkey::last_win_down_ms();
    let since = (win != 0).then(|| crate::hotkey::now_ms().saturating_sub(win));
    let (enabled, menu_open) = (ENABLED.load(Ordering::Relaxed), MENU_OPEN.load(Ordering::Relaxed));
    let dismiss = should_dismiss(enabled, menu_open, since);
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
        // Hide it outright first: nothing is drawn after this, so it's the shortest flash.
        // (Windows can refuse this for some shell windows; the steps below still apply.)
        let _ = ShowWindowAsync(hwnd, SW_HIDE);
        // Take the foreground away: Start and Search dismiss themselves the moment they lose
        // it, which is faster than waiting for them to process a close message. Then send the
        // close too, in case they ignore the focus change.
        let back = HWND(LAST_NORMAL.load(Ordering::Relaxed) as *mut _);
        if !back.0.is_null() && IsWindow(Some(back)).as_bool() {
            let _ = SetForegroundWindow(back);
        }
        let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}

/// Start watching foreground changes. Safe to call more than once.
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
    fn dismisses_start_only_when_the_win_key_or_cowbar_menu_caused_it() {
        // Right after a Win press: that's the accidental Start we're here to stop.
        assert!(should_dismiss(true, false, Some(40)));
        assert!(should_dismiss(true, false, Some(WIN_WINDOW_MS)));
        // While cowbar's menu is open, Start never gets to stay.
        assert!(should_dismiss(true, true, None));
        // Opened long after any Win press with cowbar's menu shut: the user meant it (a click).
        assert!(!should_dismiss(true, false, Some(WIN_WINDOW_MS + 1)));
        assert!(!should_dismiss(true, false, None));
        // With block_start off, Start always belongs to Windows.
        assert!(!should_dismiss(false, true, Some(10)));
    }
}
