//! Default output volume via WASAPI. Follows the default device: if you (or Windows, or the
//! output picker) switch devices, the next read opens the new one.
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};

pub struct Volume {
    ep: Option<IAudioEndpointVolume>,
    /// Id of the device `ep` belongs to.
    id: Option<String>,
}

impl Volume {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        Self {
            ep: open(),
            id: default_id(),
        }
    }

    /// (percent 0..=100, muted). Re-opens the device if it vanished or the default changed.
    pub fn read(&mut self) -> Option<(u32, bool)> {
        let now = default_id();
        if self.ep.is_none() || now != self.id {
            self.ep = open();
            self.id = now;
        }
        let ep = self.ep.as_ref()?;
        let r = unsafe {
            let v = ep.GetMasterVolumeLevelScalar();
            let m = ep.GetMute();
            match (v, m) {
                (Ok(v), Ok(m)) => Some(((v * 100.0).round() as u32, m.as_bool())),
                _ => None,
            }
        };
        if r.is_none() {
            self.ep = None;
        }
        r
    }

    /// Apply a volume key: up/down by 2 points (up also unmutes), or flip mute.
    pub fn apply_key(&mut self, vk: u32) {
        // Reuse the open device; look it up again only if it stopped answering.
        if self.ep.as_ref().is_none_or(|e| unsafe { e.GetMasterVolumeLevelScalar() }.is_err()) {
            let _ = self.read();
        }
        let Some(ep) = self.ep.as_ref() else { return };
        unsafe {
            match vk {
                crate::hotkey::VK_VOLUME_MUTE => {
                    if let Ok(m) = ep.GetMute() {
                        let _ = ep.SetMute(!m.as_bool(), std::ptr::null());
                    }
                }
                _ => {
                    let Ok(cur) = ep.GetMasterVolumeLevelScalar() else { return };
                    let d = if vk == crate::hotkey::VK_VOLUME_UP { 2 } else { -2 };
                    let pct = ((cur * 100.0).round() as i32 + d).clamp(0, 100);
                    let _ = ep.SetMasterVolumeLevelScalar(pct as f32 / 100.0, std::ptr::null());
                    if d > 0 {
                        let _ = ep.SetMute(false, std::ptr::null());
                    }
                }
            }
        }
    }
}

fn default_id() -> Option<String> {
    unsafe {
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let p = dev.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
        s
    }
}

fn open() -> Option<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

/// Change the default output volume by `delta` percentage points (clamped to 0..=100) and
/// unmute if it was raised. One worker thread applies every change in order, adding up any
/// that arrive while it's busy, so fast scrolling can't apply out of order or skip.
pub fn nudge(delta: i32) {
    let _ = worker().send(Op::Nudge(delta));
}

/// Flip mute on the default output.
pub fn toggle_mute() {
    let _ = worker().send(Op::Mute);
}

enum Op {
    Nudge(i32),
    Mute,
}

fn worker() -> &'static std::sync::mpsc::Sender<Op> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<Op>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Op>();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let mut ep = open();
            while let Ok(first) = rx.recv() {
                let mut delta = 0;
                let mut mutes = 0;
                for op in std::iter::once(first).chain(rx.try_iter()) {
                    match op {
                        Op::Nudge(d) => delta += d,
                        Op::Mute => mutes += 1,
                    }
                }
                // The default device may have changed, or the old one gone away.
                if ep.as_ref().is_none_or(|e| e.GetMasterVolumeLevelScalar().is_err()) {
                    ep = open();
                }
                let Some(e) = ep.as_ref() else { continue };
                if mutes % 2 == 1
                    && let Ok(m) = e.GetMute()
                {
                    let _ = e.SetMute(!m.as_bool(), std::ptr::null());
                }
                if delta != 0
                    && let Ok(cur) = e.GetMasterVolumeLevelScalar()
                {
                    let pct = ((cur * 100.0).round() as i32 + delta).clamp(0, 100);
                    let _ = e.SetMasterVolumeLevelScalar(pct as f32 / 100.0, std::ptr::null());
                    if delta > 0 {
                        let _ = e.SetMute(false, std::ptr::null());
                    }
                }
            }
        });
        tx
    })
}

static SET_TX: std::sync::OnceLock<std::sync::mpsc::Sender<u32>> = std::sync::OnceLock::new();

/// Set the default output to `pct` (0..=100). Fast drags are coalesced: a worker thread (which
/// owns its own COM objects) only applies the newest value, and unmutes when raised above 0.
pub fn set(pct: u32) {
    let tx = SET_TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            while let Ok(mut v) = rx.recv() {
                while let Ok(n) = rx.try_recv() {
                    v = n;
                }
                if let Some(ep) = open() {
                    let _ = ep
                        .SetMasterVolumeLevelScalar(v.min(100) as f32 / 100.0, std::ptr::null());
                    if v > 0 {
                        let _ = ep.SetMute(false, std::ptr::null());
                    }
                }
            }
        });
        tx
    });
    let _ = tx.send(pct);
}
