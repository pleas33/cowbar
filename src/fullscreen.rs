//! Keep the bars out of the way of full-screen apps (games, F11 video, presentations), per monitor.
//!
//! A monitor counts as full-screen when the top-most real window over its centre covers the whole
//! monitor. Looking at the top window, not just the foreground one, means a full-screen video on
//! one screen hides that screen's bar while you work on another, and a normal window raised over
//! a full-screen one brings the bar back. While a monitor is full-screen its bar drops to the
//! bottom of the window stack; afterwards it goes back on top. The bars are never hidden or
//! closed, so the UI keeps running and nothing has to be re-created.
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsIconic, IsWindowVisible, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

use crate::appbar::{self, Mon};

static ENABLED: AtomicBool = AtomicBool::new(true);
static STARTED: AtomicBool = AtomicBool::new(false);
/// Bar windows currently sunk behind a full-screen app, so nothing re-raises them meanwhile.
static LOWERED: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// A "peek" is on (since this hotkey::now_ms time; 0 = off): a Win tap in a full-screen app
/// brings the bars back on top, so another open app is a click away.
static PEEK_AT: AtomicU64 = AtomicU64::new(0);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}

/// A lone Win tap: show the bars over a full-screen app. Called from the keyboard hook, so it only
/// flips a flag; the watcher thread does the window work within a few dozen ms.
pub fn peek() {
    PEEK_AT.store(crate::hotkey::now_ms(), Ordering::SeqCst);
}

/// The peek ends when you're back in a full-screen app: the foreground window is one again, at
/// least a second after the Win tap (right after it, the game may still have focus).
fn peek_over(ms_since: u64, fg: Option<&Cand>, mons: &[Mon]) -> bool {
    ms_since >= 1000 && fg.is_some_and(|w| qualifies(w) && mons.iter().any(|m| covers(&w.rect, m)))
}

/// True while `hwnd` is sunk behind a full-screen app; placement code must keep its z-order.
pub fn is_lowered(hwnd: HWND) -> bool {
    LOWERED
        .lock()
        .map(|v| v.contains(&(hwnd.0 as isize)))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// Pure decision logic (unit tested below). No Windows calls in here.
// ---------------------------------------------------------------------------------------------

/// What we know about one top-level window.
#[derive(Clone, Debug)]
pub struct Cand {
    pub rect: RECT,
    pub class: String,
    pub ex_style: u32,
    pub visible: bool,
    pub iconic: bool,
    pub cloaked: bool,
    /// One of our own windows (bars, popups, previews).
    pub ours: bool,
}

/// The desktop, taskbars and Start/search flyouts always cover a lot; they never count.
const SKIP_CLASSES: [&str; 5] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
];

/// Is this a real window that can be "the app on this screen"?
fn qualifies(c: &Cand) -> bool {
    let skip_ex = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0;
    c.visible
        && !c.iconic
        && !c.cloaked
        && !c.ours
        && c.ex_style & skip_ex == 0
        && !SKIP_CLASSES.contains(&c.class.as_str())
        && c.rect.right > c.rect.left
        && c.rect.bottom > c.rect.top
}

/// Does `w` cover monitor `m` entirely (give or take 2 px)?
fn covers(w: &RECT, m: &Mon) -> bool {
    w.left <= m.left + 2 && w.top <= m.top + 2 && w.right >= m.right - 2 && w.bottom >= m.bottom - 2
}

/// The top-most real window over the centre of `mon`. `wins` must be in z-order, top first.
fn top_window<'a>(mon: &Mon, wins: &'a [Cand]) -> Option<&'a Cand> {
    let (cx, cy) = ((mon.left + mon.right) / 2, (mon.top + mon.bottom) / 2);
    wins.iter().find(|w| {
        qualifies(w)
            && w.rect.left <= cx
            && cx < w.rect.right
            && w.rect.top <= cy
            && cy < w.rect.bottom
    })
}

fn is_fullscreen(mon: &Mon, wins: &[Cand]) -> bool {
    top_window(mon, wins).is_some_and(|w| covers(&w.rect, mon))
}

// ---------------------------------------------------------------------------------------------
// Windows glue.
// ---------------------------------------------------------------------------------------------

fn enumerate() -> Vec<Cand> {
    let mut v: Vec<Cand> = Vec::new();
    unsafe {
        // EnumWindows walks the windows in z-order, top first.
        let _ = EnumWindows(Some(collect), LPARAM(&mut v as *mut Vec<Cand> as isize));
    }
    v
}

unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<Cand>) };
    if let Some(c) = cand_of(h) {
        v.push(c);
    }
    BOOL(1)
}

/// What we know about window `h`, or None if it's invisible or gone.
fn cand_of(h: HWND) -> Option<Cand> {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(h, &mut rect).ok()?;
        let mut buf = [0u16; 128];
        let n = GetClassNameW(h, &mut buf);
        let class = if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            String::new()
        };
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        Some(Cand {
            rect,
            class,
            ex_style: GetWindowLongW(h, GWL_EXSTYLE) as u32,
            visible: true,
            iconic: IsIconic(h).as_bool(),
            cloaked: cloaked != 0,
            ours: pid == GetCurrentProcessId(),
        })
    }
}

fn set_lowered(h: HWND, lower: bool) {
    {
        let mut v = LOWERED.lock().unwrap_or_else(|e| e.into_inner());
        let key = h.0 as isize;
        v.retain(|k| *k != key);
        if lower {
            v.push(key);
        }
    }
    unsafe {
        let after = if lower { HWND_BOTTOM } else { HWND_TOPMOST };
        let _ = SetWindowPos(
            h,
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Start the watcher thread (once).
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let debug = std::env::var_os("COWBAR_DEBUG").is_some();
    std::thread::spawn(move || {
        // Per monitor: the state last applied to its bar, or None if the bar window didn't exist yet.
        let mut applied: Vec<Option<bool>> = Vec::new();
        let mut seen_peek = 0;
        loop {
            // Look every 300 ms, but answer a new peek (a Win tap) within 50.
            for _ in 0..6 {
                if PEEK_AT.load(Ordering::SeqCst) != seen_peek {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let on = ENABLED.load(Ordering::SeqCst);
            let mons = appbar::monitors();
            let wins = if on { enumerate() } else { Vec::new() };
            let peek_at = PEEK_AT.load(Ordering::SeqCst);
            seen_peek = peek_at;
            let mut peeking = peek_at != 0;
            if peeking {
                let fg = cand_of(unsafe { GetForegroundWindow() });
                if peek_over(crate::hotkey::now_ms().saturating_sub(peek_at), fg.as_ref(), &mons) {
                    // Only clear the peek this pass saw; a newer Win tap keeps its own.
                    let _ = PEEK_AT.compare_exchange(peek_at, 0, Ordering::SeqCst, Ordering::SeqCst);
                    peeking = false;
                }
            }
            applied.resize(mons.len(), None);
            for (i, m) in mons.iter().enumerate() {
                let want = on && !peeking && is_fullscreen(m, &wins);
                if applied[i] == Some(want) {
                    continue;
                }
                let title = if i == 0 {
                    "cowbar".to_string()
                } else {
                    format!("cowbar-bar-{i}")
                };
                let Some(h) = appbar::find_window(&title) else {
                    continue;
                };
                if debug {
                    match top_window(m, &wins) {
                        Some(w) => eprintln!(
                            "cowbar: monitor {i} fullscreen={want} (top window class '{}' rect {:?})",
                            w.class, w.rect
                        ),
                        None => eprintln!("cowbar: monitor {i} fullscreen={want}"),
                    }
                }
                set_lowered(h, want);
                applied[i] = Some(want);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(left: i32, top: i32, right: i32, bottom: i32) -> Mon {
        Mon {
            left,
            top,
            right,
            bottom,
            primary: left == 0,
            scale: 1.0,
        }
    }

    fn win(class: &str, l: i32, t: i32, r: i32, b: i32) -> Cand {
        Cand {
            rect: RECT {
                left: l,
                top: t,
                right: r,
                bottom: b,
            },
            class: class.into(),
            ex_style: 0,
            visible: true,
            iconic: false,
            cloaked: false,
            ours: false,
        }
    }

    const M1: fn() -> Mon = || mon(0, 0, 2560, 1440);
    const M2: fn() -> Mon = || mon(2560, 0, 4480, 1080);

    #[test]
    fn a_peek_lasts_until_a_full_screen_app_has_focus_again() {
        let mons = [mon(0, 0, 1920, 1080)];
        let game = win("SDL_app", 0, 0, 1920, 1080);
        let app = win("Chrome_WidgetWin_1", 100, 100, 900, 700);
        let start = win("Windows.UI.Core.CoreWindow", 0, 0, 1920, 1080);
        // Right after the tap the game still has focus: keep peeking.
        assert!(!peek_over(200, Some(&game), &mons));
        // Start or another app in front: keep peeking.
        assert!(!peek_over(5000, Some(&start), &mons));
        assert!(!peek_over(5000, Some(&app), &mons));
        assert!(!peek_over(5000, None, &mons));
        // Back in the game: the bars go behind it again.
        assert!(peek_over(5000, Some(&game), &mons));
    }

    #[test]
    fn a_window_covering_the_monitor_is_fullscreen() {
        assert!(is_fullscreen(
            &M1(),
            &[win("UnityWndClass", 0, 0, 2560, 1440)]
        ));
    }

    #[test]
    fn a_window_a_pixel_or_two_bigger_still_counts() {
        assert!(is_fullscreen(&M1(), &[win("x", -1, -1, 2561, 1441)]));
        assert!(!is_fullscreen(&M1(), &[win("x", 0, 0, 2560, 1436)]));
    }

    #[test]
    fn a_maximized_window_under_the_bar_is_not_fullscreen() {
        // The bar reserves the top 36 px, so a maximized window starts below it, with its
        // invisible 8 px borders sticking out on the other sides.
        assert!(!is_fullscreen(
            &M1(),
            &[win("Chrome_WidgetWin_1", -8, 28, 2568, 1398)]
        ));
    }

    #[test]
    fn a_normal_window_raised_over_a_fullscreen_one_brings_the_bar_back() {
        let wins = [
            win("Notepad", 800, 400, 1700, 1000),
            win("Game", 0, 0, 2560, 1440),
        ];
        assert!(!is_fullscreen(&M1(), &wins));
    }

    #[test]
    fn the_desktop_and_shell_never_count_as_fullscreen() {
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Windows.UI.Core.CoreWindow",
        ] {
            assert!(
                !is_fullscreen(&M1(), &[win(class, 0, 0, 2560, 1440)]),
                "{class}"
            );
        }
    }

    #[test]
    fn click_through_overlays_tool_windows_and_our_own_windows_are_ignored() {
        let mut overlay = win("OverlayWnd", 0, 0, 2560, 1440);
        overlay.ex_style = WS_EX_TRANSPARENT.0;
        let mut toast = win("Toast", 0, 0, 2560, 1440);
        toast.ex_style = WS_EX_NOACTIVATE.0;
        let mut tool = win("Tool", 0, 0, 2560, 1440);
        tool.ex_style = WS_EX_TOOLWINDOW.0;
        let mut ours = win("Window Class", 0, 0, 2560, 1440);
        ours.ours = true;
        for w in [overlay, toast, tool, ours] {
            assert!(!is_fullscreen(&M1(), &[w]));
        }
    }

    #[test]
    fn minimized_cloaked_and_hidden_windows_are_ignored() {
        let mut a = win("x", 0, 0, 2560, 1440);
        a.iconic = true;
        let mut b = win("x", 0, 0, 2560, 1440);
        b.cloaked = true;
        let mut c = win("x", 0, 0, 2560, 1440);
        c.visible = false;
        for w in [a, b, c] {
            assert!(!is_fullscreen(&M1(), &[w]));
        }
    }

    #[test]
    fn each_monitor_is_judged_on_its_own() {
        let wins = [
            win("Player", 2560, 0, 4480, 1080),
            win("Editor", -8, 28, 2568, 1398),
        ];
        assert!(
            is_fullscreen(&M2(), &wins),
            "the second screen is full-screen"
        );
        assert!(
            !is_fullscreen(&M1(), &wins),
            "the first screen is just a maximized editor"
        );
    }

    #[test]
    fn nothing_open_means_not_fullscreen() {
        assert!(!is_fullscreen(&M1(), &[]));
    }
}
