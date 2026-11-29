//! Global hotkeys, via a low-level keyboard hook on its own thread.
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Marks key events we injected ourselves so the hook ignores them.
pub const MAGIC: usize = 0x00C0_FFEE;
/// Unassigned virtual key pressed between Win-down and Win-up to stop Start from opening.
const MASK_VK: u16 = 0xE8;

/// Command numbers for the desktop keys: 1..=9 are the digit keys.
pub const CMD_CLOSE_DESKTOP: u8 = 11;

const VK_SPACE_: u32 = 0x20;
const VK_X_: u32 = 0x58;
/// Longest gap between two key-repeat events of a held Space.
const SPACE_REPEAT_MS: u64 = 1200;
const VK_W_: u32 = 0x57;
const VK_L_: u32 = 0x4C;
/// A swallowed Win press with no Win auto-repeat (or cowbar combo key) for this long counts as
/// released: its release was missed.
const WIN_STALE_MS: u64 = 1500;

fn is_win(vk: u32) -> bool {
    vk == 0x5B || vk == 0x5C
}

// ---------------------------------------------------------------------------------------------
// Pure decision logic (unit tested below).

#[derive(Clone, Copy)]
struct Cfg {
    win_x: bool,
    win_space: bool,
    block_start: bool,
    app_keys: bool,
    desktop_keys: bool,
}

/// Only bookkeeping for keys whose key-down we swallowed (so the matching key-up is swallowed too).
#[derive(Default)]
struct State {
    swallowed_space: bool,
    /// Win+X went to cowbar: its release (and auto-repeat) are swallowed too.
    swallowed_x: bool,
    /// When the swallowed Space went down (ms).
    space_at: u64,
    /// A key was swallowed while Win was down, so Windows never saw "another key" and would treat
    /// the Win release as a lone tap.
    swallowed_any: bool,
    /// Some other key went down while Win was held, so the Win release is not a lone tap.
    other: bool,
    app_bits: u16,
    desk_bits: u16,
    /// The physical Win press was swallowed: Windows doesn't know Win is down.
    win_swallowed: bool,
    /// Which Win key (left/right) was swallowed, to replay the same one.
    win_vk: u32,
    /// Last sign of life of the swallowed press (its auto-repeat, or a cowbar combo key), in
    /// `Ev::t` time.
    win_at: u64,
    /// A Win press was replayed to Windows for a combo during this press.
    replayed: bool,
}

impl State {
    /// A swallowed Win press that still looks held.
    fn tracked_win(&self, t: u64) -> bool {
        self.win_swallowed && t.saturating_sub(self.win_at) <= WIN_STALE_MS
    }
}

#[derive(Clone, Copy)]
struct Ev {
    vk: u32,
    down: bool,
    win_held: bool,
    ctrl: bool,
    shift_or_alt: bool,
    /// Milliseconds on a monotonic clock.
    t: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Verdict {
    Pass,
    Swallow,
    /// Inject a mask key press (so Start doesn't open), then let the real Win release through.
    MaskThenPass,
    /// Swallow this key; inject a press of this Win key, then this key's own press, so Windows sees
    /// the combo.
    ReplayWin(u16),
    /// Swallow this key and lock the PC (Win+L while Windows doesn't know Win is down).
    Lock,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cmd {
    Menu,
    /// cowbar's Win+X menu.
    WinX,
    App(u8),
    Desktop(u8),
}

struct Decision {
    verdict: Verdict,
    cmd: Option<Cmd>,
}

fn digit(vk: u32) -> Option<u8> {
    if (0x31..=0x39).contains(&vk) {
        Some((vk - 0x30) as u8)
    } else {
        None
    }
}

/// A new Win press (not auto-repeat of one already down).
fn fresh_win_press(st: &State, ev: &Ev) -> bool {
    is_win(ev.vk) && ev.down && !ev.win_held && !st.tracked_win(ev.t)
}

fn decide(st: &mut State, cfg: Cfg, ev: Ev) -> Decision {
    let pass = Decision { verdict: Verdict::Pass, cmd: None };
    let swallow = Decision { verdict: Verdict::Swallow, cmd: None };

    if is_win(ev.vk) {
        if ev.down {
            if fresh_win_press(st, &ev) {
                *st = State::default();
            }
            // Windows already knows Win is down (replayed for a combo, or block_start is off): its
            // auto-repeat is Windows' business too.
            if !cfg.block_start || ev.win_held {
                return pass;
            }
            st.win_swallowed = true;
            st.win_vk = ev.vk;
            st.win_at = ev.t;
            return swallow;
        }
        // The release.
        let lone = cfg.block_start && !st.swallowed_any && !st.other;
        let (swallowed_any, replayed) = (st.swallowed_any, st.replayed);
        *st = State::default();
        // `ev.win_held` on a release: whether Windows has the key down (the OS key state is updated
        // after this hook runs).
        let verdict = if replayed {
            // Windows got (or is about to get: the replay may still be queued, and this release
            // then waits behind it) Win + another key: a combo, so the release can't open Start.
            Verdict::Pass
        } else if !ev.win_held {
            // Windows never saw this press: the release must not reach it either.
            if cfg.block_start { Verdict::Swallow } else { Verdict::Pass }
        } else if swallowed_any || cfg.block_start {
            // Windows saw the press with nothing after it (block_start off with a cowbar combo, or
            // the hook missed the press): mask the release.
            Verdict::MaskThenPass
        } else {
            Verdict::Pass
        };
        return Decision { verdict, cmd: lone.then_some(Cmd::Menu) };
    }

    // Any other key, while a swallowed Win press may be held.
    let tracked = st.tracked_win(ev.t);
    if tracked && ev.down && ev.vk == VK_L_ && !ev.ctrl && !ev.shift_or_alt {
        // Win+L.
        *st = State::default();
        return Decision { verdict: Verdict::Lock, cmd: None };
    }
    let mut d = decide_keys(st, cfg, Ev { win_held: ev.win_held || tracked, ..ev });
    if tracked {
        match d.verdict {
            // A cowbar combo key (or its auto-repeat) is a sign Win is still held.
            Verdict::Swallow => st.win_at = ev.t,
            // A Windows combo: give Windows its Win press first.
            Verdict::Pass if ev.down => {
                d.verdict = Verdict::ReplayWin(st.win_vk as u16);
                st.win_swallowed = false;
                st.replayed = true;
            }
            _ => {}
        }
    }
    d
}

/// Keys other than Win: cowbar's own Win combos, and the bookkeeping of what was swallowed.
fn decide_keys(st: &mut State, cfg: Cfg, ev: Ev) -> Decision {
    let pass = Decision { verdict: Verdict::Pass, cmd: None };
    let swallow = Decision { verdict: Verdict::Swallow, cmd: None };

    // Any other key going down while Win is held makes this a combo, not a lone tap.
    if ev.down && ev.win_held {
        st.other = true;
    }

    let n = if ev.vk == VK_W_ {
        Some(CMD_CLOSE_DESKTOP)
    } else {
        digit(ev.vk)
    };

    if !ev.down {
        if ev.vk == VK_SPACE_ && st.swallowed_space {
            st.swallowed_space = false;
            return swallow;
        }
        if ev.vk == VK_X_ && st.swallowed_x {
            st.swallowed_x = false;
            return swallow;
        }
        if let Some(n) = n {
            let bit = 1u16 << n;
            if st.app_bits & bit != 0 {
                st.app_bits &= !bit;
                return swallow;
            }
            if st.desk_bits & bit != 0 {
                st.desk_bits &= !bit;
                return swallow;
            }
        }
        return pass;
    }

    if !ev.win_held {
        // Win is not down, so anything remembered about a swallowed key is stale.
        *st = State::default();
        return pass;
    }

    if ev.vk == VK_X_ && cfg.win_x && !ev.ctrl && !ev.shift_or_alt {
        st.swallowed_any = true;
        if st.swallowed_x {
            return swallow; // auto-repeat while held
        }
        st.swallowed_x = true;
        return Decision { verdict: Verdict::Swallow, cmd: Some(Cmd::WinX) };
    }

    if ev.vk == VK_SPACE_ {
        if !cfg.win_space || ev.ctrl || ev.shift_or_alt {
            return pass;
        }
        if st.swallowed_space && ev.t.saturating_sub(st.space_at) <= SPACE_REPEAT_MS {
            st.space_at = ev.t;
            return swallow; // auto-repeat while held
        }
        st.swallowed_space = true;
        st.space_at = ev.t;
        st.swallowed_any = true;
        return Decision {
            verdict: Verdict::Swallow,
            cmd: Some(Cmd::Menu),
        };
    }

    let Some(n) = n else { return pass };
    if ev.shift_or_alt {
        return pass;
    }
    let bit = 1u16 << n;
    if ev.ctrl {
        if !cfg.desktop_keys {
            return pass;
        }
        if st.desk_bits & bit != 0 {
            return swallow;
        }
        st.desk_bits |= bit;
        st.swallowed_any = true;
        return Decision {
            verdict: Verdict::Swallow,
            cmd: Some(Cmd::Desktop(n)),
        };
    }
    // Plain Win+digit focuses an app; plain Win+T is left to Windows.
    if n == CMD_CLOSE_DESKTOP || !cfg.app_keys {
        return pass;
    }
    if st.app_bits & bit != 0 {
        return swallow;
    }
    st.app_bits |= bit;
    st.swallowed_any = true;
    Decision {
        verdict: Verdict::Swallow,
        cmd: Some(Cmd::App(n)),
    }
}

// ---------------------------------------------------------------------------------------------
// Windows glue.

static WIN_SPACE: AtomicBool = AtomicBool::new(true);
static WIN_X: AtomicBool = AtomicBool::new(true);
/// Win+X was pressed: the UI opens cowbar's Win+X menu.
static WINX_REQUEST: AtomicBool = AtomicBool::new(false);
/// When a Win key went down (hook time, ms), 0 when up.
static WIN_HELD_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Turn cowbar's Win+X menu on or off (off = Windows' own).
pub fn set_win_x(on: bool) {
    WIN_X.store(on, Ordering::SeqCst);
}

/// Was Win+X pressed since the last call?
pub fn take_win_x() -> bool {
    WINX_REQUEST.swap(false, Ordering::SeqCst)
}
static BLOCK_START: AtomicBool = AtomicBool::new(false);
static APP_KEYS: AtomicBool = AtomicBool::new(true);
static DESKTOP_KEYS: AtomicBool = AtomicBool::new(true);
static DEBUG: AtomicBool = AtomicBool::new(false);
/// Volume and media keys are cowbar's (so Windows' own volume/media pop-up never shows).
static MEDIA_KEYS: AtomicBool = AtomicBool::new(false);
static MEDIA_TX: OnceLock<Sender<u32>> = OnceLock::new();
/// The last media key (play/pause, next, previous) for the UI thread, 0 = none.
static MEDIA_CMD: AtomicU8 = AtomicU8::new(0);
/// Bumped after every volume key, once the new volume has been applied.
pub static VOLUME_EVENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static VOLUME_NOW: Mutex<Option<(u32, bool)>> = Mutex::new(None);
/// Which app the last volume key changed ("Spotify"), or None for the main Windows volume.
pub static VOLUME_APP_NAME: Mutex<Option<String>> = Mutex::new(None);

pub const VK_VOLUME_MUTE: u32 = 0xAD;
pub const VK_VOLUME_DOWN: u32 = 0xAE;
pub const VK_VOLUME_UP: u32 = 0xAF;
pub const VK_MEDIA_NEXT: u32 = 0xB0;
pub const VK_MEDIA_PREV: u32 = 0xB1;
pub const VK_MEDIA_PLAY_PAUSE: u32 = 0xB3;

/// Turn cowbar's handling of the volume and media keys on or off.
pub fn set_media_keys(on: bool) {
    MEDIA_KEYS.store(on, Ordering::SeqCst);
}

/// The media key pressed since the last call, if any.
pub fn take_media_cmd() -> Option<u32> {
    match MEDIA_CMD.swap(0, Ordering::SeqCst) {
        0 => None,
        k => Some(k as u32 + 0xAF),
    }
}

/// The worker that applies volume keys: COM work never runs in the hook callback.
fn start_media_worker() {
    let (tx, rx) = channel::<u32>();
    if MEDIA_TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let mut vol = crate::volume::Volume::new();
        for vk in rx {
            match vk {
                VK_VOLUME_UP | VK_VOLUME_DOWN | VK_VOLUME_MUTE => {
                    // The playing app's own volume if there is one, else the main volume.
                    let (now, app) = match crate::appvol::apply_key(vk) {
                        Some((pct, muted, app)) => (Some((pct, muted)), Some(app)),
                        None => {
                            vol.apply_key(vk);
                            (vol.read(), None)
                        }
                    };
                    if let Ok(mut a) = VOLUME_APP_NAME.lock() {
                        *a = app;
                    }
                    if let Ok(mut v) = VOLUME_NOW.lock() {
                        *v = now;
                    }
                    VOLUME_EVENT.fetch_add(1, Ordering::SeqCst);
                }
                // 0xB0..
                k => MEDIA_CMD.store((k - 0xAF) as u8, Ordering::SeqCst),
            }
            wake_ui();
        }
    });
}

/// True if the hook took the key.
fn media_key(vk: u32, down: bool) -> bool {
    if !MEDIA_KEYS.load(Ordering::Relaxed)
        || !matches!(
            vk,
            VK_VOLUME_MUTE
                | VK_VOLUME_DOWN
                | VK_VOLUME_UP
                | VK_MEDIA_NEXT
                | VK_MEDIA_PREV
                | VK_MEDIA_PLAY_PAUSE
        )
    {
        return false;
    }
    // No worker: let Windows have the key rather than dropping it.
    let Some(tx) = MEDIA_TX.get() else { return false };
    if down {
        // Holding a volume key repeats it; holding a media key must not.
        let repeatable = matches!(vk, VK_VOLUME_UP | VK_VOLUME_DOWN);
        let mut st = MEDIA_HELD.lock().unwrap_or_else(|e| e.into_inner());
        if repeatable || !st.contains(&vk) {
            st.push(vk);
            if tx.send(vk).is_err() {
                return false;
            }
        }
    } else {
        MEDIA_HELD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|&k| k != vk);
    }
    true
}

static MEDIA_HELD: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// When a real (not injected) mouse button last went down, in `now_ms` time; 0 = never.
static LAST_CLICK_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Milliseconds since the user last pressed a mouse button, if ever.
pub fn ms_since_click() -> Option<u64> {
    let t = LAST_CLICK_MS.load(Ordering::Relaxed);
    (t != 0).then(|| now_ms().saturating_sub(t))
}

/// Low-level mouse hook: only notes when a button goes down.
unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_MBUTTONDOWN, WM_XBUTTONDOWN.
    if code == 0 && matches!(wp.0 as u32, 0x0201 | 0x0204 | 0x0207 | 0x020B) {
        let m = unsafe { &*(lp.0 as *const windows::Win32::UI::WindowsAndMessaging::MSLLHOOKSTRUCT) };
        // LLMHF_INJECTED: clicks made by software, not the user.
        if m.flags & 1 == 0 {
            LAST_CLICK_MS.store(now_ms().max(1), Ordering::Relaxed);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

static REQUEST: AtomicBool = AtomicBool::new(false);
static APP_CMD: AtomicU8 = AtomicU8::new(0);
static DESK_CMD: AtomicU8 = AtomicU8::new(0);

static STATE: Mutex<State> = Mutex::new(State {
    swallowed_space: false,
    swallowed_x: false,
    space_at: 0,
    swallowed_any: false,
    other: false,
    app_bits: 0,
    desk_bits: 0,
    win_swallowed: false,
    win_vk: 0,
    win_at: 0,
    replayed: false,
});
static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

/// Work for the injection thread (the hook callback never injects or blocks itself).
enum Inject {
    /// Mask key, then this Win key's release.
    MaskedWinUp(u16),
    /// Press this Win key, then press `vk` (with its scan code and extended flag).
    Replay { win: u16, vk: u16, scan: u16, ext: bool },
    Lock,
    /// The dummy mask key, pressed and released (see the swallowed Win press in `proc`).
    Mask,
    /// A real key event that arrived while earlier injections were still queued: sent in its turn,
    /// so Windows sees every key in the order it was typed.
    Key { vk: u16, scan: u16, up: bool, ext: bool },
}
static INJECT: OnceLock<Sender<Inject>> = OnceLock::new();
/// Injections queued but not sent yet.
static PENDING: AtomicU32 = AtomicU32::new(0);
static WAKE: OnceLock<Sender<()>> = OnceLock::new();

pub fn configure(win_space: bool, block_start: bool, app_keys: bool, desktop_keys: bool) {
    WIN_SPACE.store(win_space, Ordering::SeqCst);
    BLOCK_START.store(block_start, Ordering::SeqCst);
    APP_KEYS.store(app_keys, Ordering::SeqCst);
    DESKTOP_KEYS.store(desktop_keys, Ordering::SeqCst);
}

/// True once per Win+Space press.
pub fn take() -> bool {
    REQUEST.swap(false, Ordering::SeqCst)
}

/// The latest Win+N press (N = 1..=9), once.
pub fn take_app_cmd() -> Option<u8> {
    match APP_CMD.swap(0, Ordering::SeqCst) {
        0 => None,
        c => Some(c),
    }
}

/// The latest Win+Ctrl+W (`CMD_CLOSE_DESKTOP`) or Win+Ctrl+N press, once.
pub fn take_desktop_cmd() -> Option<u8> {
    match DESK_CMD.swap(0, Ordering::SeqCst) {
        0 => None,
        c => Some(c),
    }
}

fn held(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

static START: OnceLock<std::time::Instant> = OnceLock::new();
static WIN_DOWN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Milliseconds on a monotonic clock (shared with the menu, which timestamps its own closes).
pub fn now_ms() -> u64 {
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1
}

/// When the Win key last went down (a fresh press, not key-repeat).
pub fn last_win_down_ms() -> u64 {
    WIN_DOWN_MS.load(Ordering::Relaxed)
}

fn debug(msg: &str) {
    if DEBUG.load(Ordering::Relaxed) {
        eprintln!("cowbar: {msg}");
    }
}

fn wake_ui() {
    // Never touch the UI context from the hook callback: if the UI thread is busy (opening the menu
    // scans the Start Menu), request_repaint can block, the callback overruns Windows' hook
    // timeout, and Windows silently skips the hook for the events that follow, such as the Win and
    // Space releases.
    if let Some(tx) = WAKE.get() {
        let _ = tx.send(());
    }
}

fn key_input(vk: u16, up: bool, extended: bool) -> INPUT {
    key_input_scan(vk, 0, up, extended)
}

fn key_input_scan(vk: u16, scan: u16, up: bool, extended: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MAGIC,
            },
        },
    }
}

/// One SendInput call, so the three events reach Windows contiguously and in this order.
fn send_masked_win_up(win_vk: u16) {
    let inputs = [
        key_input(MASK_VK, false, false),
        key_input(MASK_VK, true, false),
        key_input(win_vk, true, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Win down, then the combo key down, in one SendInput call so nothing lands between them.
fn send_replay(win: u16, vk: u16, scan: u16, ext: bool) {
    LAST_REPLAY_MS.store(now_ms(), Ordering::Relaxed);
    let inputs = [key_input(win, false, true), key_input_scan(vk, scan, false, ext)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Hand work to the injection thread.
fn queue(job: Inject) -> bool {
    PENDING.fetch_add(1, Ordering::SeqCst);
    let ok = INJECT.get().is_some_and(|tx| tx.send(job).is_ok());
    if !ok {
        PENDING.fetch_sub(1, Ordering::SeqCst);
    }
    ok
}

/// Re-send a real key event with cowbar's marker (so the hook lets it through).
fn send_key(vk: u16, scan: u16, up: bool, ext: bool) {
    let inputs = [key_input_scan(vk, scan, up, ext)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn start(ctx: eframe::egui::Context) {
    if CTX.set(ctx).is_err() {
        return;
    }
    DEBUG.store(
        std::env::var_os("COWBAR_DEBUG").is_some(),
        Ordering::Relaxed,
    );

    start_media_worker();
    let (tx, rx) = channel::<Inject>();
    let _ = INJECT.set(tx);
    std::thread::spawn(move || {
        for job in rx {
            match job {
                Inject::MaskedWinUp(win_vk) => send_masked_win_up(win_vk),
                Inject::Replay { win, vk, scan, ext } => send_replay(win, vk, scan, ext),
                Inject::Lock => unsafe {
                    let _ = windows::Win32::System::Shutdown::LockWorkStation();
                },
                Inject::Key { vk, scan, up, ext } => send_key(vk, scan, up, ext),
                Inject::Mask => unsafe {
                    let inputs = [key_input(MASK_VK, false, false), key_input(MASK_VK, true, false)];
                    SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
                },
            }
            PENDING.fetch_sub(1, Ordering::SeqCst);
        }
    });

    let (wtx, wrx) = channel::<()>();
    let _ = WAKE.set(wtx);
    std::thread::spawn(move || {
        while wrx.recv().is_ok() {
            while wrx.try_recv().is_ok() {}
            if let Some(c) = CTX.get() {
                c.request_repaint();
            }
        }
    });

    std::thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), None, 0);
        if hook.is_err() {
            eprintln!("cowbar: could not install keyboard hook");
            return;
        }
        debug("keyboard hook installed");
        // Same thread (it pumps messages): lets the menu tell a click away from Windows moving
        // focus on its own.
        let _ = SetWindowsHookExW(windows::Win32::UI::WindowsAndMessaging::WH_MOUSE_LL, Some(mouse_proc), None, 0);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
    });
}

static LAST_REPLAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// When cowbar last passed a Win shortcut on to Windows (0: never).
pub fn last_replay_ms() -> u64 {
    LAST_REPLAY_MS.load(Ordering::Relaxed)
}

static EAT_WIN_UP: AtomicBool = AtomicBool::new(false);

/// Open (or close) cowbar's menu, as the Win key does.
pub fn request_menu() {
    dispatch(Cmd::Menu);
}

fn dispatch(c: Cmd) {
    match c {
        Cmd::Menu => REQUEST.store(true, Ordering::SeqCst),
        Cmd::WinX => WINX_REQUEST.store(true, Ordering::SeqCst),
        Cmd::App(n) => APP_CMD.store(n, Ordering::SeqCst),
        Cmd::Desktop(n) => DESK_CMD.store(n, Ordering::SeqCst),
    }
    debug(&format!("hotkey {c:?}"));
    wake_ui();
}

unsafe extern "system" fn proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == 0 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if k.dwExtraInfo != MAGIC {
            let m = wp.0 as u32;
            let down = m == WM_KEYDOWN || m == WM_SYSKEYDOWN;
            let up = m == WM_KEYUP || m == WM_SYSKEYUP;
            if (down || up) && media_key(k.vkCode, down) {
                return LRESULT(1);
            }
            if down || up {
                let cfg = Cfg {
                    win_space: WIN_SPACE.load(Ordering::Relaxed),
                    win_x: WIN_X.load(Ordering::Relaxed),
                    block_start: BLOCK_START.load(Ordering::Relaxed),
                    app_keys: APP_KEYS.load(Ordering::Relaxed),
                    desktop_keys: DESKTOP_KEYS.load(Ordering::Relaxed),
                };
                // Windows doesn't count a Win press this hook swallowed as held, so cowbar keeps
                // track itself (or Win+X, Win+1... reached Windows instead of cowbar). A press
                // older than 30 s doesn't count, in case its release was ever missed.
                let win_down_at = WIN_HELD_AT.load(Ordering::Relaxed);
                let tracked = win_down_at != 0 && (k.time as u64).wrapping_sub(win_down_at) < 30_000;
                let win_held = held(VK_LWIN.0) || held(VK_RWIN.0) || tracked;
                if matches!(k.vkCode, 0x5B | 0x5C) {
                    WIN_HELD_AT.store(if down { (k.time as u64).max(1) } else { 0 }, Ordering::Relaxed);
                }
                let ev = Ev {
                    vk: k.vkCode,
                    down,
                    win_held,
                    ctrl: held(VK_CONTROL.0),
                    shift_or_alt: held(VK_SHIFT.0) || held(VK_MENU.0),
                    t: k.time as u64,
                };
                let (d, lone_win, fresh, close_now) = {
                    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    let fresh = fresh_win_press(&st, &ev);
                    if fresh {
                        WIN_DOWN_MS.store(now_ms(), Ordering::Relaxed);
                    }
                    // A Win release with nothing pressed in between (decide resets the state).
                    let lone = !ev.down && is_win(ev.vk) && !st.other && !st.swallowed_any;
                    let d = decide(&mut st, cfg, ev);
                    // Win pressed while cowbar's menu is open: close it right now (like Esc), not on
                    // the release, and make the release a non-tap so it neither reopens the menu nor
                    // reaches Windows.
                    let close_now = fresh && ev.down && is_win(ev.vk) && cfg.block_start && crate::startguard::menu_open();
                    if close_now {
                        st.swallowed_any = true;
                    }
                    (d, lone && !close_now, fresh, close_now)
                };
                // The release of the Win press that closed the menu: Windows never saw the press,
                // so it must not see the release either, or it opens its own Start.
                let mut d = d;
                if close_now {
                    EAT_WIN_UP.store(true, Ordering::SeqCst);
                    d.verdict = Verdict::Swallow;
                    d.cmd = None;
                } else if !ev.down && is_win(ev.vk) && EAT_WIN_UP.swap(false, Ordering::SeqCst) {
                    d.verdict = Verdict::Swallow;
                    d.cmd = None;
                }
                // Explorer can see the physical Win key even when this hook swallows it (seen right
                // after closing a File Explorer window, when focus falls to Explorer's own desktop
                // or taskbar): its Start then opens on the release.
                if close_now {
                    dispatch(Cmd::Menu);
                }
                // Closing the menu always masks: if Windows saw the press anyway, the mask makes
                // it a "Win + key" combo, which never opens Start.
                if close_now || (fresh && d.verdict == Verdict::Swallow && is_win(ev.vk)) {
                    let _ = queue(Inject::Mask);
                }
                if lone_win {
                    // In a full-screen game, bring the bars up too (only sets a flag: hook-safe).
                    crate::fullscreen::peek();
                }
                if DEBUG.load(Ordering::Relaxed) && matches!(ev.vk, 0x5B | 0x5C | 0x20) {
                    debug(&format!(
                        "key vk={:#x} down={} win_held={} -> {:?}",
                        ev.vk, ev.down, ev.win_held, d.verdict
                    ));
                }
                if let Some(c) = d.cmd {
                    dispatch(c);
                }
                match d.verdict {
                    Verdict::Pass => {
                        // Earlier injections still on their way: this key waits its turn.
                        if PENDING.load(Ordering::SeqCst) > 0
                            && queue(Inject::Key {
                                vk: k.vkCode as u16,
                                scan: k.scanCode as u16,
                                up,
                                ext: k.flags.0 & 1 != 0,
                            })
                        {
                            return LRESULT(1);
                        }
                    }
                    Verdict::Swallow => return LRESULT(1),
                    Verdict::MaskThenPass => {
                        if queue(Inject::MaskedWinUp(k.vkCode as u16)) {
                            debug("masked a Win release");
                            return LRESULT(1);
                        }
                    }
                    Verdict::ReplayWin(win) => {
                        let job = Inject::Replay {
                            win,
                            vk: k.vkCode as u16,
                            scan: k.scanCode as u16,
                            ext: k.flags.0 & 1 != 0, // LLKHF_EXTENDED
                        };
                        if queue(job) {
                            debug(&format!("replayed Win for vk={:#x}", k.vkCode));
                            return LRESULT(1);
                        }
                    }
                    Verdict::Lock => {
                        if queue(Inject::Lock) {
                            debug("Win+L: locking");
                            return LRESULT(1);
                        }
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LWIN: u32 = 0x5B;
    const SPACE: u32 = 0x20;
    const T: u32 = 0x54;
    const E: u32 = 0x45;

    fn cfg(block_start: bool) -> Cfg {
        Cfg {
            win_space: true,
            win_x: false,
            block_start,
            app_keys: true,
            desktop_keys: true,
        }
    }

    fn ev(vk: u32, down: bool, win_held: bool, ctrl: bool) -> Ev {
        Ev {
            vk,
            down,
            win_held,
            ctrl,
            shift_or_alt: false,
            t: 0,
        }
    }

    fn at(mut e: Ev, t: u64) -> Ev {
        e.t = t;
        e
    }

    // In these, `win_held` is what the OS believes: false while cowbar has swallowed the press.

    #[test]
    fn a_lone_win_tap_never_reaches_windows_and_opens_the_cowbar_menu() {
        let mut st = State::default();
        let down = decide(&mut st, cfg(true), ev(LWIN, true, false, false));
        assert_eq!((down.verdict, down.cmd), (Verdict::Swallow, None));
        let up = decide(&mut st, cfg(true), ev(LWIN, false, false, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::Swallow, Some(Cmd::Menu)));
    }

    #[test]
    fn win_auto_repeat_stays_swallowed() {
        let mut st = State::default();
        decide(&mut st, cfg(true), at(ev(LWIN, true, false, false), 0));
        assert!(!fresh_win_press(&st, &at(ev(LWIN, true, false, false), 500)));
        let rep = decide(&mut st, cfg(true), at(ev(LWIN, true, false, false), 500));
        assert_eq!((rep.verdict, rep.cmd), (Verdict::Swallow, None));
        let up = decide(&mut st, cfg(true), at(ev(LWIN, false, false, false), 900));
        assert_eq!((up.verdict, up.cmd), (Verdict::Swallow, Some(Cmd::Menu)));
    }

    #[test]
    fn a_windows_shortcut_gets_its_win_press_replayed() {
        let mut st = State::default();
        decide(&mut st, cfg(true), ev(LWIN, true, false, false));
        // Win+E: Windows must see Win go down just before E.
        let e = decide(&mut st, cfg(true), ev(E, true, false, false));
        assert_eq!((e.verdict, e.cmd), (Verdict::ReplayWin(LWIN as u16), None));
        // From here Windows knows Win is down (the replay), so the rest passes through.
        assert_eq!(decide(&mut st, cfg(true), ev(E, false, true, false)).verdict, Verdict::Pass);
        let up = decide(&mut st, cfg(true), ev(LWIN, false, true, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn win_x_opens_cowbars_menu_and_windows_never_sees_it() {
        let mut on = cfg(true);
        on.win_x = true;
        let mut st = State::default();
        decide(&mut st, on, ev(LWIN, true, false, false));
        let x = decide(&mut st, on, ev(0x58, true, false, false));
        assert_eq!((x.verdict, x.cmd), (Verdict::Swallow, Some(Cmd::WinX)));
        assert_eq!(decide(&mut st, on, ev(0x58, false, false, false)).verdict, Verdict::Swallow);
        // Not a lone tap: neither Start nor cowbar's main menu.
        let up = decide(&mut st, on, ev(LWIN, false, false, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::Swallow, None));
    }

    #[test]
    fn a_fast_win_e_releases_win_even_before_the_replay_lands() {
        // The real E and Win releases reach the hook before the injection thread has sent the
        // replayed Win press, so the OS still says Win is up.
        let mut st = State::default();
        decide(&mut st, cfg(true), ev(LWIN, true, false, false));
        let e = decide(&mut st, cfg(true), ev(E, true, false, false));
        assert_eq!(e.verdict, Verdict::ReplayWin(LWIN as u16));
        assert_eq!(decide(&mut st, cfg(true), ev(E, false, false, false)).verdict, Verdict::Pass);
        let up = decide(&mut st, cfg(true), ev(LWIN, false, false, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn the_right_win_key_is_replayed_as_itself() {
        const RWIN: u32 = 0x5C;
        let mut st = State::default();
        decide(&mut st, cfg(true), ev(RWIN, true, false, false));
        let d = decide(&mut st, cfg(true), ev(E, true, false, false));
        assert_eq!(d.verdict, Verdict::ReplayWin(RWIN as u16));
    }

    #[test]
    fn win_l_locks_and_forgets_the_press() {
        const L: u32 = 0x4C;
        let mut st = State::default();
        decide(&mut st, cfg(true), ev(LWIN, true, false, false));
        assert_eq!(decide(&mut st, cfg(true), ev(L, true, false, false)).verdict, Verdict::Lock);
        // The lock screen ate the releases.
        let d = decide(&mut st, cfg(true), ev(E, true, false, false));
        assert_eq!((d.verdict, d.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn a_missed_win_release_expires_instead_of_making_typing_into_shortcuts() {
        let mut st = State::default();
        decide(&mut st, cfg(true), at(ev(LWIN, true, false, false), 0));
        // No auto-repeat, no release: the release was missed.
        let d = decide(&mut st, cfg(true), at(ev(E, true, false, false), WIN_STALE_MS + 1));
        assert_eq!(d.verdict, Verdict::Pass);
        // And the next Win press is a fresh one.
        assert!(fresh_win_press(&st, &at(ev(LWIN, true, false, false), WIN_STALE_MS + 2)));
    }

    #[test]
    fn win_space_while_swallowed_opens_the_menu_once() {
        let mut st = State::default();
        decide(&mut st, cfg(true), ev(LWIN, true, false, false));
        let down = decide(&mut st, cfg(true), ev(SPACE, true, false, false));
        assert_eq!((down.verdict, down.cmd), (Verdict::Swallow, Some(Cmd::Menu)));
        decide(&mut st, cfg(true), ev(SPACE, false, false, false));
        // Windows saw nothing at all; the Win release must not toggle the menu again.
        let up = decide(&mut st, cfg(true), ev(LWIN, false, false, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::Swallow, None));
    }

    #[test]
    fn holding_a_cowbar_combo_keeps_the_win_press_alive() {
        let mut st = State::default();
        decide(&mut st, cfg(true), at(ev(LWIN, true, false, false), 0));
        // Win+2 held: the 2 auto-repeats, Win doesn't.
        decide(&mut st, cfg(true), at(ev(0x32, true, false, false), 100));
        decide(&mut st, cfg(true), at(ev(0x32, true, false, false), 1200));
        decide(&mut st, cfg(true), at(ev(0x32, false, false, false), 2000));
        // Win+E right after still counts as a Win combo.
        let d = decide(&mut st, cfg(true), at(ev(E, true, false, false), 2400));
        assert_eq!(d.verdict, Verdict::ReplayWin(LWIN as u16));
    }

    #[test]
    fn if_windows_saw_the_press_anyway_the_release_is_masked() {
        // The hook missed the press (Windows timed it out), so Windows has Win down.
        let mut st = State::default();
        let up = decide(&mut st, cfg(true), ev(LWIN, false, true, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::MaskThenPass, Some(Cmd::Menu)));
    }

    #[test]
    fn with_block_start_off_the_win_key_belongs_to_windows() {
        let mut st = State::default();
        let down = decide(&mut st, cfg(false), ev(LWIN, true, false, false));
        assert_eq!(down.verdict, Verdict::Pass);
        let up = decide(&mut st, cfg(false), ev(LWIN, false, true, false));
        assert_eq!((up.verdict, up.cmd), (Verdict::Pass, None));
        // And Win+E is not replayed: Windows has Win already.
        decide(&mut st, cfg(false), ev(LWIN, true, false, false));
        assert_eq!(decide(&mut st, cfg(false), ev(E, true, true, false)).verdict, Verdict::Pass);
    }

    #[test]
    fn space_alone_never_opens_the_menu() {
        let mut st = State::default();
        let d = decide(&mut st, cfg(true), ev(SPACE, true, false, false));
        assert_eq!(d.verdict, Verdict::Pass);
        assert_eq!(d.cmd, None);
    }

    #[test]
    fn space_alone_is_safe_even_after_a_missed_win_release() {
        // Win+Space, but the Win release never reaches the hook (Win+L, elevated window, ...).
        let mut st = State::default();
        assert_eq!(
            decide(&mut st, cfg(true), ev(SPACE, true, true, false)).cmd,
            Some(Cmd::Menu)
        );
        decide(&mut st, cfg(true), ev(SPACE, false, true, false));
        // Later: Win is not held any more, the user just types a space.
        let d = decide(&mut st, cfg(true), ev(SPACE, true, false, false));
        assert_eq!(d.verdict, Verdict::Pass);
        assert_eq!(d.cmd, None);
    }

    #[test]
    fn win_space_opens_the_menu_and_swallows_both_edges() {
        let mut st = State::default();
        decide(&mut st, cfg(false), ev(LWIN, true, false, false));
        let down = decide(&mut st, cfg(false), ev(SPACE, true, true, false));
        assert_eq!(
            (down.verdict, down.cmd),
            (Verdict::Swallow, Some(Cmd::Menu))
        );
        assert_eq!(
            decide(&mut st, cfg(false), ev(SPACE, false, true, false)).verdict,
            Verdict::Swallow
        );
        // Windows never saw a key between Win down and up, so the release must be masked even
        // though block_start is off.
        assert_eq!(
            decide(&mut st, cfg(false), ev(LWIN, false, true, false)).verdict,
            Verdict::MaskThenPass
        );
    }

    #[test]
    fn a_space_whose_release_was_lost_does_not_swallow_the_next_press() {
        let mut st = State::default();
        let first = decide(&mut st, cfg(true), at(ev(SPACE, true, true, false), 1000));
        assert_eq!(first.cmd, Some(Cmd::Menu));
        // The Space release never arrived.
        let again = decide(&mut st, cfg(true), at(ev(SPACE, true, true, false), 6000));
        assert_eq!((again.verdict, again.cmd), (Verdict::Swallow, Some(Cmd::Menu)));
        // But key-repeat (a short gap) is still swallowed without retriggering.
        let rep = decide(&mut st, cfg(true), at(ev(SPACE, true, true, false), 6400));
        assert_eq!((rep.verdict, rep.cmd), (Verdict::Swallow, None));
    }

    #[test]
    fn held_space_does_not_retrigger() {
        let mut st = State::default();
        assert_eq!(
            decide(&mut st, cfg(true), ev(SPACE, true, true, false)).cmd,
            Some(Cmd::Menu)
        );
        let repeat = decide(&mut st, cfg(true), ev(SPACE, true, true, false));
        assert_eq!((repeat.verdict, repeat.cmd), (Verdict::Swallow, None));
    }

    #[test]
    fn win_digit_focuses_an_app_and_ctrl_digit_changes_desktop() {
        let mut st = State::default();
        let app = decide(&mut st, cfg(true), ev(0x32, true, true, false));
        assert_eq!(
            (app.verdict, app.cmd),
            (Verdict::Swallow, Some(Cmd::App(2)))
        );
        decide(&mut st, cfg(true), ev(0x32, false, true, false));
        let desk = decide(&mut st, cfg(true), ev(0x32, true, true, true));
        assert_eq!(
            (desk.verdict, desk.cmd),
            (Verdict::Swallow, Some(Cmd::Desktop(2)))
        );
    }

    #[test]
    fn new_desktop_is_windows_own_win_ctrl_d_and_t_is_not_special() {
        const D: u32 = 0x44;
        let mut st = State::default();
        // Win+Ctrl+D is Windows' own new-desktop shortcut: cowbar must not swallow it.
        let d = decide(&mut st, cfg(true), ev(D, true, true, true));
        assert_eq!((d.verdict, d.cmd), (Verdict::Pass, None));
        decide(&mut st, cfg(true), ev(D, false, true, true));
        // Win+Ctrl+T used to be cowbar's new-desktop key; it now belongs to Windows again.
        let t = decide(&mut st, cfg(true), ev(T, true, true, true));
        assert_eq!((t.verdict, t.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn win_ctrl_w_closes_the_current_desktop_but_plain_win_w_is_left_to_windows() {
        const W: u32 = 0x57;
        let mut st = State::default();
        let close = decide(&mut st, cfg(true), ev(W, true, true, true));
        assert_eq!(
            (close.verdict, close.cmd),
            (Verdict::Swallow, Some(Cmd::Desktop(CMD_CLOSE_DESKTOP)))
        );
        decide(&mut st, cfg(true), ev(W, false, true, true));
        // Win+W alone opens the Widgets board in Windows; cowbar must not touch it.
        let plain = decide(&mut st, cfg(true), ev(W, true, true, false));
        assert_eq!((plain.verdict, plain.cmd), (Verdict::Pass, None));
        // And with the desktop keys switched off, even Win+Ctrl+W passes through.
        let off = Cfg { desktop_keys: false, ..cfg(true) };
        let d = decide(&mut st, off, ev(W, true, true, true));
        assert_eq!((d.verdict, d.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn shift_or_alt_combinations_belong_to_windows() {
        let mut st = State::default();
        let e = Ev {
            vk: 0x31,
            down: true,
            win_held: true,
            ctrl: false,
            shift_or_alt: true,
            t: 0,
        };
        let d = decide(&mut st, cfg(true), e);
        assert_eq!((d.verdict, d.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn other_win_shortcuts_pass_through_untouched() {
        let mut st = State::default();
        let d = decide(&mut st, cfg(true), ev(E, true, true, false));
        assert_eq!((d.verdict, d.cmd), (Verdict::Pass, None));
    }

    #[test]
    fn a_stale_swallowed_key_does_not_block_the_next_press() {
        let mut st = State::default();
        assert_eq!(
            decide(&mut st, cfg(true), ev(0x32, true, true, false)).cmd,
            Some(Cmd::App(2))
        );
        // Key-up and Win-up are both missed.
        decide(&mut st, cfg(true), ev(E, true, false, false)); // any key with Win up resets
        assert_eq!(
            decide(&mut st, cfg(true), ev(0x32, true, true, false)).cmd,
            Some(Cmd::App(2))
        );
    }

    #[test]
    fn disabled_features_stay_out_of_the_way() {
        let mut st = State::default();
        let off = Cfg {
            win_space: false,
            win_x: false,
            block_start: false,
            app_keys: false,
            desktop_keys: false,
        };
        for e in [
            ev(SPACE, true, true, false),
            ev(0x32, true, true, false),
            ev(0x32, true, true, true),
            ev(T, true, true, true),
        ] {
            let d = decide(&mut st, off, e);
            assert_eq!((d.verdict, d.cmd), (Verdict::Pass, None));
        }
    }
}

/// Press a shortcut on behalf of the user (modifiers down, key, then everything up), marked as
/// cowbar's own so this hook lets it through.
pub fn send_shortcut(mods: &[u16], key: u16) {
    let mut inputs: Vec<INPUT> = mods.iter().map(|m| key_input(*m, false, false)).collect();
    inputs.push(key_input(key, false, false));
    inputs.push(key_input(key, true, false));
    inputs.extend(mods.iter().rev().map(|m| key_input(*m, true, false)));
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}
