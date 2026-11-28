//! "Start with Windows": a per-user entry under HKCU\...\Run. No admin rights needed.
use std::os::windows::process::CommandExt;

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::PCWSTR;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "cowbar";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The command currently registered to run at login, if any.
fn registered() -> Option<String> {
    let (k, v) = (wide(RUN_KEY), wide(VALUE));
    let mut len = 0u32;
    unsafe {
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut len),
        );
        if r.0 != 0 || !(2..=8192).contains(&len) {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut len),
        );
        if r.0 != 0 {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

fn reg(args: &[&str]) -> bool {
    std::process::Command::new("reg.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// The Store build's startup task id (StartupTask in the package manifest).
const STORE_TASK: &str = "cowbarStartup";

pub fn set(on: bool) -> Result<(), String> {
    if cfg!(feature = "store") && windows::ApplicationModel::Package::Current().is_ok() {
        return set_store_task(on);
    }
    let full = format!(r"HKCU\{RUN_KEY}");
    let ok = if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        reg(&[
            "add",
            &full,
            "/v",
            VALUE,
            "/t",
            "REG_SZ",
            "/d",
            &format!("\"{}\"", exe.display()),
            "/f",
        ])
    } else {
        // Deleting a value that isn't there is fine.
        reg(&["delete", &full, "/v", VALUE, "/f"]) || registered().is_none()
    };
    if ok {
        Ok(())
    } else {
        Err("could not update the startup entry".into())
    }
}

/// Inside a Store package the Run key is private to the package and does nothing; the package's
/// own startup task is what Windows honors (and what Settings > Apps > Startup shows).
fn set_store_task(on: bool) -> Result<(), String> {
    use windows::ApplicationModel::StartupTask;
    let fail = |e: windows::core::Error| format!("could not update the startup task: {}", e.message());
    let task = StartupTask::GetAsync(&windows::core::HSTRING::from(STORE_TASK))
        .and_then(|op| op.join())
        .map_err(fail)?;
    if on {
        task.RequestEnableAsync().and_then(|op| op.join()).map_err(fail)?;
    } else {
        task.Disable().map_err(fail)?;
    }
    Ok(())
}
