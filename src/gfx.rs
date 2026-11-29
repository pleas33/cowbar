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

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug)]
struct State {
    profile: usize,
    status: Status,
    /// The PC's graphics when this was decided (see `fingerprint`). Empty in older files.
    #[serde(default)]
    gpus: String,
}

/// Which setup to start with, given what happened last time and the graphics now. New graphics
/// (a driver update, a new card) start over from the best setup: what failed before may work now.
fn pick(last: Option<&State>, gpus: &str) -> usize {
    match last {
        None => 0,
        Some(s) if s.gpus != gpus => 0,
        Some(State { profile, status: Status::Trying, .. }) => (profile + 1) % ORDER.len(),
        Some(State { profile, .. }) => (*profile).min(ORDER.len() - 1),
    }
}

/// The graphics adapters and their driver versions, e.g.
/// "10de:2560 drv 32.0.15.6094; 8086:a7a0 drv 31.0.101.5186". Changes when a driver is updated
/// or a card is added or swapped. Software adapters (WARP) are left out.
fn fingerprint() -> String {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIDevice, IDXGIFactory1,
    };
    use windows::core::Interface;
    let mut parts = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return String::new() };
        let mut i = 0;
        while let Ok(a) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            // The user-mode driver version, packed as four 16-bit parts.
            let drv = a.CheckInterfaceSupport(&IDXGIDevice::IID).map_or(String::from("?"), |v| {
                let v = v as u64;
                format!("{}.{}.{}.{}", v >> 48, (v >> 32) & 0xFFFF, (v >> 16) & 0xFFFF, v & 0xFFFF)
            });
            parts.push(format!("{:04x}:{:04x} drv {drv}", d.VendorId, d.DeviceId));
        }
    }
    parts.sort();
    parts.dedup();
    parts.join("; ")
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
/// This PC's graphics fingerprint, read once at startup.
static GPUS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn gpus() -> String {
    GPUS.get().cloned().unwrap_or_default()
}

fn save_as(profile: usize, status: Status) {
    save(State { profile, status, gpus: gpus() });
}

/// The setup in use.
pub fn current() -> Profile {
    ORDER[CURRENT.load(Ordering::Relaxed)]
}

/// Choose the setup for this run, mark it as on trial, and start the startup timer.
pub fn choose() -> Profile {
    let _ = GPUS.set(fingerprint());
    let idx = pick(load().as_ref(), &gpus());
    CURRENT.store(idx, Ordering::Relaxed);
    save_as(idx, Status::Trying);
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
        save_as(CURRENT.load(Ordering::Relaxed), Status::Ok);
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
    save_as(idx + 1, Status::Next);
    spawn_successor();
    true
}

/// Whether this run's setup has proven itself (the startup trial is over).
pub fn confirmed() -> bool {
    CONFIRMED.load(Ordering::SeqCst)
}

/// Start a fresh copy that takes over once this one is gone, after a freeze (health.rs).
/// `next_setup`: also move on to the next graphics setup, in case the graphics are the cause.
pub fn relaunch(next_setup: bool) {
    CONFIRMED.store(true, Ordering::SeqCst);
    if next_setup {
        save_as((CURRENT.load(Ordering::Relaxed) + 1) % ORDER.len(), Status::Next);
    }
    spawn_successor();
}

fn spawn_successor() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg("--after")
            .arg(std::process::id().to_string())
            .spawn();
    }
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

    const PC: &str = "10de:2560 drv 32.0.15.6094; 8086:a7a0 drv 31.0.101.5186";

    fn st(profile: usize, status: Status) -> State {
        State { profile, status, gpus: PC.into() }
    }

    #[test]
    fn a_run_that_never_confirmed_moves_on() {
        assert_eq!(pick(None, PC), 0);
        assert_eq!(pick(Some(&st(0, Status::Trying)), PC), 1);
        assert_eq!(pick(Some(&st(1, Status::Next)), PC), 1);
        assert_eq!(pick(Some(&st(2, Status::Ok)), PC), 2);
        // Past the last one: start over rather than stay stuck.
        assert_eq!(pick(Some(&st(3, Status::Trying)), PC), 0);
    }

    #[test]
    fn new_graphics_start_over_from_the_best_setup() {
        // Settled on OpenGL, then the NVIDIA driver was updated.
        let updated = "10de:2560 drv 32.0.15.7000; 8086:a7a0 drv 31.0.101.5186";
        assert_eq!(pick(Some(&st(2, Status::Ok)), updated), 0);
        // A file from 2.3.1 has no fingerprint: test again once.
        let old = State { gpus: String::new(), ..st(2, Status::Ok) };
        assert_eq!(pick(Some(&old), PC), 0);
    }

    #[test]
    fn the_state_file_round_trips() {
        let s = st(2, Status::Next);
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<State>(&j).unwrap(), s);
        let old: State = serde_json::from_str(r#"{"profile":1,"status":"ok"}"#).unwrap();
        assert_eq!(old.gpus, "");
    }

    #[test]
    fn this_pc_has_a_fingerprint() {
        let f = fingerprint();
        // CI machines have only the software adapter, which is left out: just no crash here.
        assert!(f.is_empty() || f.contains("drv"), "{f}");
        eprintln!("fingerprint: {f}");
    }
}
