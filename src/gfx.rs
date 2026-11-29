//! Picks a graphics setup that works on this PC, by trying them in order and remembering the one
//! that did. Some machines hang or crash with a given setup: hybrid-graphics laptops (an Intel or
//! AMD chip driving the screen plus an NVIDIA card) can freeze when the bar renders on the
//! NVIDIA card, some drivers break OpenGL, and a PC without a proper driver only has software
//! rendering. A bar that never draws is worse than a slow one, so:
//!
//! 1. DirectX 12 on the low-power GPU (the chip that drives the screen; plenty for a bar)
//! 2. DirectX 12 on the high-performance GPU
//! 3. OpenGL
//! 4. DirectX 12 in software (WARP), which every Windows 10/11 PC has
//!
//! Every start is a trial: `graphics.json` says "trying" until the bar has drawn for a few
//! seconds (`confirm`). If the bar doesn't get there within `STARTUP_LIMIT` (a hang while setting
//! up the GPU or on the first frames), cowbar moves to the next setup and restarts itself. If it
//! crashed or was closed while still "trying" (say from "not responding"), the next launch moves
//! on too. A clean quit counts as working.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How long the bar may take from launch to drawing its first frames.
const STARTUP_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    LowPower,
    HighPower,
    OpenGl,
    Software,
}

const ORDER: [Profile; 4] = [Profile::LowPower, Profile::HighPower, Profile::OpenGl, Profile::Software];

impl Profile {
    pub fn describe(self) -> &'static str {
        match self {
            Profile::LowPower => "DirectX 12, low-power GPU",
            Profile::HighPower => "DirectX 12, high-performance GPU",
            Profile::OpenGl => "OpenGL",
            Profile::Software => "DirectX 12, software (WARP)",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Status {
    /// Worked: drew for a while, or quit cleanly.
    Ok,
    /// This run is still proving itself. Found at the next start = it hung or crashed.
    Trying,
    /// The last run gave up on the setup before this one: try this one next.
    Next,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
struct State {
    profile: usize,
    status: Status,
}

/// Which setup to start with, given what happened last time.
fn pick(last: Option<State>) -> usize {
    match last {
        None => 0,
        Some(State { profile, status: Status::Trying }) => (profile + 1) % ORDER.len(),
        Some(State { profile, .. }) => profile.min(ORDER.len() - 1),
    }
}

fn path() -> std::path::PathBuf {
    crate::config::path().with_file_name("graphics.json")
}

fn load() -> Option<State> {
    serde_json::from_str(&std::fs::read_to_string(path()).ok()?).ok()
}

fn save(s: State) {
    if let Some(dir) = path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(j) = serde_json::to_string(&s) {
        let _ = std::fs::write(path(), j);
    }
}

static CURRENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static CONFIRMED: AtomicBool = AtomicBool::new(false);

/// The setup in use.
pub fn current() -> Profile {
    ORDER[CURRENT.load(Ordering::Relaxed)]
}

/// Choose the setup for this run, mark it as on trial, and start the startup timer.
pub fn choose() -> Profile {
    let idx = pick(load());
    CURRENT.store(idx, Ordering::Relaxed);
    save(State { profile: idx, status: Status::Trying });
    std::thread::Builder::new()
        .name("cowbar-gfx-check".into())
        .spawn(|| {
            std::thread::sleep(STARTUP_LIMIT);
            if !CONFIRMED.load(Ordering::SeqCst) {
                give_up();
            }
        })
        .ok();
    ORDER[idx]
}

/// The bar has been drawing for a while: this setup works here.
pub fn confirm() {
    if !CONFIRMED.swap(true, Ordering::SeqCst) {
        save(State { profile: CURRENT.load(Ordering::Relaxed), status: Status::Ok });
    }
}

/// Call every frame: the setup counts as working once frames have kept coming for 3 seconds.
pub fn frame() {
    static FIRST: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    if CONFIRMED.load(Ordering::Relaxed) {
        return;
    }
    if FIRST.get_or_init(std::time::Instant::now).elapsed() >= Duration::from_secs(3) {
        confirm();
    }
}

/// cowbar is quitting normally: whatever it ran with didn't crash.
pub fn clean_exit() {
    confirm();
}

/// The setup failed outright (eframe returned an error): start again with the next one.
/// Returns false if there's no next one.
pub fn failed() -> bool {
    let idx = CURRENT.load(Ordering::Relaxed);
    if idx + 1 >= ORDER.len() {
        return false;
    }
    CONFIRMED.store(true, Ordering::SeqCst); // the startup timer has nothing left to do
    save(State { profile: idx + 1, status: Status::Next });
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg("--after")
            .arg(std::process::id().to_string())
            .spawn();
    }
    true
}

/// This setup didn't get the bar drawing in time: restart with the next one. After the last one
/// there is nothing left to switch to, so leave things as they are (the hang report says why).
fn give_up() {
    if !failed() {
        return;
    }
    // The UI thread is stuck, so a normal exit could hang too.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), 3);
    }
}

/// `cowbar --after <pid>`: wait for the copy that restarted us to be gone, and its watchdog to
/// put the taskbar back, before starting.
pub fn wait_for(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(h, 10_000);
            let _ = CloseHandle(h);
        }
    }
    std::thread::sleep(Duration::from_millis(2000));
}

/// The window options for `profile`. `WGPU_BACKEND` / `WGPU_POWER_PREF` set by hand still win.
pub fn native_options(profile: Profile, viewport: eframe::egui::ViewportBuilder) -> eframe::NativeOptions {
    use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu;
    let mut o = eframe::NativeOptions { viewport, ..Default::default() };
    if profile == Profile::OpenGl {
        o.renderer = eframe::Renderer::Glow;
        return o;
    }
    o.renderer = eframe::Renderer::Wgpu;
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    // DirectX 12, never Vulkan: on some drivers (seen on an AMD RX 7900 XT) every cowbar window
    // stays blank white with it. OpenGL is its own setup (the glow renderer).
    setup.instance_descriptor.backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
    setup.power_preference = wgpu::PowerPreference::from_env().unwrap_or(match profile {
        Profile::HighPower => wgpu::PowerPreference::HighPerformance,
        _ => wgpu::PowerPreference::LowPower,
    });
    if profile == Profile::Software {
        setup.native_adapter_selector = Some(Arc::new(|adapters, _surface| {
            adapters
                .iter()
                .find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu)
                .cloned()
                .ok_or_else(|| "no software renderer found".to_string())
        }));
    }
    o.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_never_confirmed_moves_on() {
        assert_eq!(pick(None), 0);
        assert_eq!(pick(Some(State { profile: 0, status: Status::Trying })), 1);
        assert_eq!(pick(Some(State { profile: 1, status: Status::Next })), 1);
        assert_eq!(pick(Some(State { profile: 2, status: Status::Ok })), 2);
        // Past the last one: start over rather than stay stuck.
        assert_eq!(pick(Some(State { profile: 3, status: Status::Trying })), 0);
    }

    #[test]
    fn the_state_file_round_trips() {
        let s = State { profile: 2, status: Status::Next };
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(j, r#"{"profile":2,"status":"next"}"#);
        assert_eq!(serde_json::from_str::<State>(&j).unwrap(), s);
    }
}
