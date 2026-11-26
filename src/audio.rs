//! Audio output devices: list the active ones and change the Windows default output.
//!
//! Changing the default needs the undocumented `IPolicyConfig` interface: the one Windows' own
//! sound settings and every audio-switcher tool use. Its method order has been stable since
//! Windows 7, and the order below is what matters, since a wrong slot would call another method.
#![allow(dead_code, non_snake_case)]
use std::ffi::c_void;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::core::{GUID, PCWSTR};
use windows_core::{HRESULT, IUnknown, IUnknown_Vtbl, interface};

#[derive(Clone, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The current default output.
    pub default: bool,
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
    fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
    fn GetProcessingPeriod(
        &self,
        device: PCWSTR,
        default: i32,
        default_period: *mut i64,
        min_period: *mut i64,
    ) -> HRESULT;
    fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
    fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    fn GetPropertyValue(
        &self,
        device: PCWSTR,
        fx_store: i32,
        key: *const c_void,
        value: *mut c_void,
    ) -> HRESULT;
    fn SetPropertyValue(
        &self,
        device: PCWSTR,
        fx_store: i32,
        key: *const c_void,
        value: *mut c_void,
    ) -> HRESULT;
    fn SetDefaultEndpoint(&self, device: PCWSTR, role: i32) -> HRESULT;
    fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
}

/// CLSID_PolicyConfigClient.
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn id_of(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let p = dev.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn friendly_name(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ).ok()?;
        let v = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let p = PropVariantToStringAlloc(&v).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

/// Active output devices, in the order Windows lists them.
pub fn outputs() -> Vec<Device> {
    unsafe {
        // The UI thread already initialised COM; this is for any other thread. A mode mismatch
        // error is expected and harmless.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            Ok(e) => e,
            Err(_) => return Vec::new(),
        };
        let default_id = en
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|d| id_of(&d));
        let Ok(coll) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return Vec::new();
        };
        let n = coll.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..n {
            let Ok(dev) = coll.Item(i) else { continue };
            let Some(id) = id_of(&dev) else { continue };
            let name = friendly_name(&dev).unwrap_or_else(|| id.clone());
            out.push(Device {
                default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
            });
        }
        out
    }
}

/// Make `id` the default output for apps and media, as Windows' own sound settings do. The
/// separate "communications" default (voice chat) is left alone on purpose.
pub fn set_default(id: &str) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let pc: IPolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)
            .map_err(|e| format!("audio policy unavailable: {e}"))?;
        let w: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        for role in [0, 1] {
            // 0 = eConsole, 1 = eMultimedia
            pc.SetDefaultEndpoint(PCWSTR(w.as_ptr()), role)
                .ok()
                .map_err(|e| format!("could not set the output device: {e}"))?;
        }
    }
    Ok(())
}

/// Id of the default output for one role (0 console, 1 multimedia, 2 communications).
#[cfg(test)]
fn default_for(role: i32) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en
            .GetDefaultAudioEndpoint(eRender, windows::Win32::Media::Audio::ERole(role))
            .ok()?;
        id_of(&dev)
    }
}

/// Integration tests against the real audio devices. They are ignored by default (CI machines
/// have no sound card); run them with `cargo test -- --ignored audio::`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "uses the real audio devices"]
    fn lists_outputs_and_marks_exactly_one_default() {
        let devs = outputs();
        for d in &devs {
            println!(
                "{} {} [{}]",
                if d.default { ">" } else { " " },
                d.name,
                d.id
            );
        }
        assert!(!devs.is_empty(), "no active output devices found");
        assert_eq!(devs.iter().filter(|d| d.default).count(), 1);
    }

    /// Calls the real SetDefaultEndpoint with the device that is already the default, which
    /// proves the interface layout without changing anything. It skips itself if the console and
    /// multimedia defaults differ, because then the call would not be a no-op.
    #[test]
    #[ignore = "uses the real audio devices"]
    fn setting_the_current_default_again_succeeds_and_changes_nothing() {
        let (console, media) = (default_for(0), default_for(1));
        if console != media {
            println!(
                "skipped: console and multimedia defaults differ, so this would not be a no-op"
            );
            return;
        }
        let before = outputs();
        let current = before.iter().find(|d| d.default).expect("a default device");
        set_default(&current.id)
            .expect("SetDefaultEndpoint failed: the interface layout may be wrong");
        let after = outputs();
        let now = after.iter().find(|d| d.default).expect("a default device");
        assert_eq!(current.id, now.id);
        assert_eq!(before.len(), after.len(), "a device appeared or vanished");
    }
}
