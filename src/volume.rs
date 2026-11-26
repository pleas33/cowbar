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
