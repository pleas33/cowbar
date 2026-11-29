//! Volume keys for the music only (`volume.keys_media_only`): the volume keys change the volume
//! of the app that's playing (Spotify, a browser, ...) in Windows' volume mixer, so the game and
//! everything else keep theirs. With nothing playing, or an app whose audio can't be found, the
//! keys change the main Windows volume as before.
//!
//! The app comes from the media sessions (`media::VOLUME_APP`, e.g. "Spotify.exe", "Chrome", or a
//! Store app id like "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"); its audio is every audio
//! session on the default output whose process has that exe name.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR};

static ON: AtomicBool = AtomicBool::new(true);

/// Turn "volume keys change only the music" on or off (from the config).
pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The lower-case exe name (without .exe) a media app id stands for.
fn app_stem(app_id: &str) -> String {
    let s = app_id.rsplit(['!', '\\', '/']).next().unwrap_or(app_id);
    let s = s.strip_suffix(".exe").or_else(|| s.strip_suffix(".EXE")).unwrap_or(s);
    s.to_lowercase()
}

/// A name to show for the app, e.g. "Spotify".
fn display_name(stem: &str) -> String {
    let mut c = stem.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn exe_stem(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        ok.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let file = path.rsplit('\\').next()?;
        Some(app_stem(file))
    }
}

/// Every audio session of the app `stem` on the default output. Call on a COM thread.
fn sessions(stem: &str) -> Vec<ISimpleAudioVolume> {
    all_sessions()
        .into_iter()
        .filter(|(s, _)| s == stem)
        .map(|(_, v)| v)
        .collect()
}

/// Key for Windows' own "System sounds" session.
const SYSTEM: &str = "#system";

/// Every live audio session on the default output, with its app's exe stem (or `SYSTEM`).
/// Call on a COM thread.
fn all_sessions() -> Vec<(String, ISimpleAudioVolume)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else { return out };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return out };
        let Ok(list) = mgr.GetSessionEnumerator() else { return out };
        let n = list.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(ctl) = list.GetSession(i) else { continue };
            if ctl.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                continue;
            }
            let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
            let Ok(pid) = ctl2.GetProcessId() else { continue };
            let stem = if pid == 0 {
                SYSTEM.to_string()
            } else if let Some(s) = exe_stem(pid) {
                s
            } else {
                continue;
            };
            if let Ok(v) = ctl.cast::<ISimpleAudioVolume>() {
                out.push((stem, v));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The mixer: one row per app in the volume pop-up
// ---------------------------------------------------------------------------------------------

/// One app in the mixer.
#[derive(Clone, PartialEq, Debug)]
pub struct AppLevel {
    /// Exe stem ("spotify"), or "#system"; what `set_app` and `toggle_app_mute` take.
    pub key: String,
    pub name: String,
    pub pct: u32,
    pub muted: bool,
}

/// A name for the mixer: "System sounds", short names in capitals ("CS2"), else capitalized.
fn mixer_name(stem: &str) -> String {
    if stem == SYSTEM {
        "System sounds".into()
    } else if stem.len() <= 3 {
        stem.to_uppercase()
    } else {
        display_name(stem)
    }
}

/// Group sessions by app (an app can have several, e.g. a browser): the first one's level.
fn group(levels: Vec<(String, u32, bool)>) -> Vec<AppLevel> {
    let mut out: Vec<AppLevel> = Vec::new();
    for (key, pct, muted) in levels {
        if out.iter().any(|a| a.key == key) {
            continue;
        }
        out.push(AppLevel { name: mixer_name(&key), key, pct, muted });
    }
    // System sounds last, the rest by name.
    out.sort_by(|a, b| (a.key == SYSTEM, a.name.to_lowercase()).cmp(&(b.key == SYSTEM, b.name.to_lowercase())));
    out
}

enum MixCmd {
    Set(String, u32),
    Mute(String),
}

static LEVELS: std::sync::Mutex<Vec<AppLevel>> = std::sync::Mutex::new(Vec::new());
static MIXER_OPEN: AtomicBool = AtomicBool::new(false);

fn mixer_tx() -> &'static std::sync::mpsc::Sender<MixCmd> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<MixCmd>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<MixCmd>();
        std::thread::spawn(move || mixer_worker(rx));
        tx
    })
}

/// While the pop-up is open, read every app's level twice a second and apply slider changes
/// (fast drags are coalesced: only the newest value per app is applied).
fn mixer_worker(rx: std::sync::mpsc::Receiver<MixCmd>) {
    use std::time::Duration;
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    loop {
        let wait = if MIXER_OPEN.load(Ordering::Relaxed) { 500 } else { 60_000 };
        let first = match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(c) => Some(c),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        };
        if !MIXER_OPEN.load(Ordering::Relaxed) && first.is_none() {
            continue;
        }
        let mut sets: Vec<(String, u32)> = Vec::new();
        let mut mutes: Vec<String> = Vec::new();
        for c in first.into_iter().chain(rx.try_iter()) {
            match c {
                MixCmd::Set(k, v) => {
                    sets.retain(|(sk, _)| *sk != k);
                    sets.push((k, v));
                }
                MixCmd::Mute(k) => mutes.push(k),
            }
        }
        let all = all_sessions();
        unsafe {
            for (k, v) in &sets {
                for (_, s) in all.iter().filter(|(sk, _)| sk == k) {
                    let _ = s.SetMasterVolume(*v as f32 / 100.0, std::ptr::null());
                    if *v > 0 {
                        let _ = s.SetMute(false, std::ptr::null());
                    }
                }
            }
            for k in &mutes {
                let mine: Vec<_> = all.iter().filter(|(sk, _)| sk == k).collect();
                let now = mine.first().and_then(|(_, s)| s.GetMute().ok()).is_some_and(|m| m.as_bool());
                for (_, s) in mine {
                    let _ = s.SetMute(!now, std::ptr::null());
                }
            }
            let levels: Vec<(String, u32, bool)> = all
                .iter()
                .filter_map(|(k, s)| {
                    let v = s.GetMasterVolume().ok()?;
                    let m = s.GetMute().ok()?.as_bool();
                    Some((k.clone(), (v * 100.0).round() as u32, m))
                })
                .collect();
            if let Ok(mut g) = LEVELS.lock() {
                *g = group(levels);
            }
        }
        if let Some(c) = CTX.get() {
            c.request_repaint();
        }
    }
}

static CTX: std::sync::OnceLock<eframe::egui::Context> = std::sync::OnceLock::new();

/// The volume pop-up opened or closed: the mixer only reads levels while it's open.
pub fn set_mixer_open(open: bool, ctx: &eframe::egui::Context) {
    let _ = CTX.set(ctx.clone());
    if MIXER_OPEN.swap(open, Ordering::Relaxed) != open && open {
        // Wake the worker for a fresh read straight away.
        let _ = mixer_tx().send(MixCmd::Mute(String::new()));
    }
}

/// The apps playing sound, as last read.
pub fn levels() -> Vec<AppLevel> {
    LEVELS.lock().map(|g| g.clone()).unwrap_or_default()
}

/// Set app `key`'s volume (0..=100); raising it above 0 unmutes.
pub fn set_app(key: &str, pct: u32) {
    let _ = mixer_tx().send(MixCmd::Set(key.to_string(), pct.min(100)));
}

/// Mute or unmute app `key`.
pub fn toggle_app_mute(key: &str) {
    let _ = mixer_tx().send(MixCmd::Mute(key.to_string()));
}

/// Apply a volume key to the playing app. Returns (percent, muted, app name) when it did, or
/// None when the main volume should take the key instead. Call on a COM thread.
pub fn apply_key(vk: u32) -> Option<(u32, bool, String)> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let app = crate::media::VOLUME_APP.lock().ok()?.clone()?;
    let stem = app_stem(&app);
    let vols = sessions(&stem);
    let first = vols.first()?;
    unsafe {
        let cur = first.GetMasterVolume().ok()?;
        let muted = first.GetMute().ok()?.as_bool();
        let (pct, mute) = match vk {
            crate::hotkey::VK_VOLUME_MUTE => ((cur * 100.0).round() as i32, !muted),
            _ => {
                let d = if vk == crate::hotkey::VK_VOLUME_UP { 2 } else { -2 };
                let pct = ((cur * 100.0).round() as i32 + d).clamp(0, 100);
                (pct, muted && d < 0)
            }
        };
        for v in &vols {
            let _ = v.SetMasterVolume(pct as f32 / 100.0, std::ptr::null());
            let _ = v.SetMute(mute, std::ptr::null());
        }
        Some((pct as u32, mute, display_name(&stem)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_app_ids_map_to_exe_names() {
        assert_eq!(app_stem("Spotify.exe"), "spotify");
        assert_eq!(app_stem("Chrome"), "chrome");
        assert_eq!(app_stem("MSEdge"), "msedge");
        assert_eq!(app_stem("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "spotify");
        assert_eq!(app_stem(r"C:\Program Files\VLC\vlc.exe"), "vlc");
        assert_eq!(display_name("spotify"), "Spotify");
    }

    #[test]
    fn the_mixer_lists_each_app_once() {
        let rows = group(vec![
            ("#system".into(), 100, false),
            ("chrome".into(), 40, false),
            ("cs2".into(), 80, false),
            ("chrome".into(), 90, true),
            ("spotify".into(), 55, true),
        ]);
        let names: Vec<_> = rows.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Chrome", "CS2", "Spotify", "System sounds"]);
        assert_eq!(rows[0].pct, 40);
        assert!(rows[2].muted);
    }
}
