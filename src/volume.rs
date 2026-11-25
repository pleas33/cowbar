//! Default output volume via WASAPI.
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};

pub struct Volume {
    ep: Option<IAudioEndpointVolume>,
}

impl Volume {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        Self { ep: open() }
    }

    /// (percent 0..=100, muted). Re-opens the device if it vanished.
    pub fn read(&mut self) -> Option<(u32, bool)> {
        if self.ep.is_none() {
            self.ep = open();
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

fn open() -> Option<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}
