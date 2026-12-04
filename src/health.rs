//! Hang detection.
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{
    AddrModeFlat, CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, STACKFRAME64, SYMBOL_INFOW,
    SYMOPT_DEFERRED_LOADS, SYMOPT_UNDNAME, StackWalk64, SymCleanup, SymFromAddrW,
    SymFunctionTableAccess64, SymGetModuleBase64, SymInitializeW, SymSetOptions,
};
use windows::Win32::System::ProcessStatus::{
    EnumProcessModulesEx, GetModuleFileNameExW, LIST_MODULES_ALL,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
    THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// The UI thread, as `GetCurrentThreadId` reports it.
static UI_THREAD: AtomicU32 = AtomicU32::new(0);
/// Milliseconds since `START` at the last heartbeat.
static BEAT_MS: AtomicU64 = AtomicU64::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// A frozen UI is declared after this long without a heartbeat.
pub const STALL_AFTER: Duration = Duration::from_secs(5);

/// A freeze this long is a deadlock, not a slow frame: recover (see the module docs).
pub const RECOVER_AFTER: Duration = Duration::from_secs(12);

/// Freezes are counted over this window (seconds) to decide how to recover.
const RECOVERY_WINDOW_S: u64 = 10 * 60;

#[derive(Debug, PartialEq, Eq)]
enum Recovery {
    /// Restart with the same graphics setup.
    Restart,
    /// Restart on the next graphics setup.
    NextSetup,
    /// Too many freezes: just exit so the Windows taskbar comes back.
    GiveUp,
}

/// What to do about a freeze, given how many happened within the window (this one included).
fn plan(freezes_in_window: usize) -> Recovery {
    match freezes_in_window {
        0 | 1 => Recovery::Restart,
        2 | 3 => Recovery::NextSetup,
        _ => Recovery::GiveUp,
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The freeze times still inside the window, with `now` added.
fn record_freeze(previous: &str, now: u64) -> Vec<u64> {
    let mut v: Vec<u64> = previous
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .filter(|&t: &u64| t <= now && now - t < RECOVERY_WINDOW_S)
        .collect();
    v.push(now);
    v
}

fn recover() {
    let path = crate::config::path().with_file_name("recoveries.txt");
    let times = record_freeze(&std::fs::read_to_string(&path).unwrap_or_default(), unix_now());
    let text: String = times.iter().map(|t| format!("{t}\n")).collect();
    let _ = std::fs::write(&path, text);
    let what = plan(times.len());
    eprintln!("cowbar: UI frozen for {:?}, recovering: {what:?}", silence());
    match what {
        Recovery::Restart => crate::gfx::relaunch(false),
        Recovery::NextSetup => crate::gfx::relaunch(true),
        Recovery::GiveUp => {}
    }
    // The UI thread is stuck, so a normal exit would hang too.
    unsafe {
        use windows::Win32::System::Threading::TerminateProcess;
        let _ = TerminateProcess(GetCurrentProcess(), 4);
    }
}

/// A healthy bar uses a few hundred MB and a few thousand handles. Far past that is a leak:
/// restart fresh instead of slowing the whole PC down (2.7.0 reached 4 GB / 98k handles).
const MAX_PRIVATE_BYTES: usize = 1536 * 1024 * 1024;
const MAX_HANDLES: u32 = 20_000;

/// Memory (private bytes) and handle count of this process.
fn usage() -> Option<(usize, u32)> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetProcessHandleCount;
    unsafe {
        let me = GetCurrentProcess();
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        GetProcessMemoryInfo(me, &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb).ok()?;
        let mut handles = 0u32;
        GetProcessHandleCount(me, &mut handles).ok()?;
        Some((pmc.PrivateUsage, handles))
    }
}

/// Restart fresh if memory or handles have grown far past normal.
fn check_bloat() {
    let Some((bytes, handles)) = usage() else { return };
    if bytes < MAX_PRIVATE_BYTES && handles < MAX_HANDLES {
        return;
    }
    let msg = format!(
        "{} cowbar: restarting to flush a leak: {} MB, {handles} handles\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        bytes / (1024 * 1024)
    );
    eprint!("{msg}");
    let path = crate::config::path().with_file_name("flushes.txt");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::write(&path, old + &msg);
    crate::gfx::relaunch(false);
    unsafe {
        use windows::Win32::System::Threading::TerminateProcess;
        let _ = TerminateProcess(GetCurrentProcess(), 5);
    }
}

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Call once from the UI thread, then `beat()` every frame.
pub fn register_ui_thread() {
    UI_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    beat();
}

pub fn beat() {
    BEAT_MS.store(now_ms(), Ordering::Relaxed);
}

/// How long since the UI last reported in.
pub fn silence() -> Duration {
    Duration::from_millis(now_ms().saturating_sub(BEAT_MS.load(Ordering::Relaxed)))
}

/// Start the monitor thread (once).
pub fn start() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = START.get_or_init(Instant::now);
    std::thread::Builder::new()
        .name("cowbar-health".into())
        .spawn(|| {
            let mut reported_for: Option<u64> = None;
            let mut ticks: u32 = 0;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                ticks = ticks.wrapping_add(1);
                if ticks % 60 == 0 {
                    check_bloat();
                }
                let beat = BEAT_MS.load(Ordering::Relaxed);
                if UI_THREAD.load(Ordering::SeqCst) == 0 {
                    continue;
                }
                if silence() > STALL_AFTER {
                    // One report per stall: the same heartbeat value means the same freeze.
                    if reported_for != Some(beat) {
                        reported_for = Some(beat);
                        write_report(silence());
                    }
                    if silence() > RECOVER_AFTER && crate::gfx::confirmed() {
                        recover();
                    }
                } else {
                    reported_for = None;
                }
            }
        })
        .ok();
}

fn report_path() -> std::path::PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    crate::config::path().with_file_name(format!("hang-{stamp}.txt"))
}

fn write_report(silent_for: Duration) {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "cowbar {} : UI thread silent for {:.1}s",
        env!("CARGO_PKG_VERSION"),
        silent_for.as_secs_f32()
    );
    let _ = writeln!(out, "time: {}", chrono::Local::now().to_rfc3339());
    let _ = writeln!(out, "graphics: {}", crate::gfx::current().describe());
    let _ = writeln!(out, "\nUI thread stack (innermost first):");
    match ui_stack() {
        Ok(frames) => {
            for f in frames {
                let _ = writeln!(out, "  {f}");
            }
        }
        Err(e) => {
            let _ = writeln!(out, "  (could not read the stack: {e})");
        }
    }
    let path = report_path();
    let _ = std::fs::write(&path, out);
    eprintln!("cowbar: UI stalled, report written to {}", path.display());
}

/// "module+0xoffset" for an address, using the loaded module list.
struct Modules(Vec<(u64, u64, String)>);

impl Modules {
    fn load() -> Self {
        let mut v = Vec::new();
        unsafe {
            let proc = GetCurrentProcess();
            let mut mods = vec![HMODULE::default(); 1024];
            let mut needed = 0u32;
            if EnumProcessModulesEx(
                proc,
                mods.as_mut_ptr(),
                (mods.len() * std::mem::size_of::<HMODULE>()) as u32,
                &mut needed,
                LIST_MODULES_ALL,
            )
            .is_ok()
            {
                let n = (needed as usize / std::mem::size_of::<HMODULE>()).min(mods.len());
                for m in &mods[..n] {
                    let mut name = [0u16; 260];
                    let len = GetModuleFileNameExW(Some(proc), Some(*m), &mut name) as usize;
                    let path = String::from_utf16_lossy(&name[..len.min(260)]);
                    let mut info = windows::Win32::System::ProcessStatus::MODULEINFO::default();
                    if windows::Win32::System::ProcessStatus::GetModuleInformation(
                        proc,
                        *m,
                        &mut info,
                        std::mem::size_of_val(&info) as u32,
                    )
                    .is_ok()
                    {
                        let base = info.lpBaseOfDll as u64;
                        let short = path.rsplit('\\').next().unwrap_or(&path).to_string();
                        v.push((base, base + info.SizeOfImage as u64, short));
                    }
                }
            }
        }
        Modules(v)
    }

    fn describe(&self, addr: u64) -> String {
        for (lo, hi, name) in &self.0 {
            if addr >= *lo && addr < *hi {
                return format!("{name}+{:#x}", addr - lo);
            }
        }
        format!("{addr:#x}")
    }
}

fn ui_stack() -> Result<Vec<String>, String> {
    let tid = UI_THREAD.load(Ordering::SeqCst);
    unsafe {
        let proc = GetCurrentProcess();
        let th = OpenThread(
            THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_INFORMATION,
            false,
            tid,
        )
        .map_err(|e| format!("OpenThread: {e}"))?;
        let res = (|| {
            // The thread is frozen already; suspending it just keeps its stack still while we read.
            if SuspendThread(th) == u32::MAX {
                return Err("SuspendThread failed".to_string());
            }
            let r = walk(proc, th);
            let _ = ResumeThread(th);
            r
        })();
        let _ = CloseHandle(th);
        res
    }
}

/// `StackWalk64` wants plain function pointers; the crate's wrappers take a `HANDLE` and return
/// differently typed values, so these two adapt them.
unsafe extern "system" fn table_access(h: HANDLE, base: u64) -> *mut std::ffi::c_void {
    unsafe { SymFunctionTableAccess64(h, base) }
}

unsafe extern "system" fn module_base(h: HANDLE, addr: u64) -> u64 {
    unsafe { SymGetModuleBase64(h, addr) }
}

/// x64 only: that is the only target this program is built for.
unsafe fn walk(proc: HANDLE, th: HANDLE) -> Result<Vec<String>, String> {
    #[repr(C, align(16))]
    struct Aligned(CONTEXT);
    let mut ctx = Aligned(unsafe { std::mem::zeroed() });
    ctx.0.ContextFlags = CONTEXT_FULL_AMD64;
    unsafe { GetThreadContext(th, &mut ctx.0) }.map_err(|e| format!("GetThreadContext: {e}"))?;

    let have_syms = unsafe {
        SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS);
        SymInitializeW(proc, windows::core::PCWSTR::null(), true).is_ok()
    };
    let mods = Modules::load();

    let mut frame = STACKFRAME64::default();
    frame.AddrPC.Offset = ctx.0.Rip;
    frame.AddrPC.Mode = AddrModeFlat;
    frame.AddrFrame.Offset = ctx.0.Rbp;
    frame.AddrFrame.Mode = AddrModeFlat;
    frame.AddrStack.Offset = ctx.0.Rsp;
    frame.AddrStack.Mode = AddrModeFlat;

    let mut lines = Vec::new();
    for _ in 0..64 {
        let ok = unsafe {
            StackWalk64(
                0x8664, // IMAGE_FILE_MACHINE_AMD64
                proc,
                th,
                &mut frame,
                &mut ctx.0 as *mut CONTEXT as *mut std::ffi::c_void,
                None,
                Some(table_access),
                Some(module_base),
                None,
            )
        };
        if !ok.as_bool() || frame.AddrPC.Offset == 0 {
            break;
        }
        let pc = frame.AddrPC.Offset;
        let mut line = mods.describe(pc);
        if have_syms {
            // A symbol buffer: the struct plus room for a 256-char name.
            let mut buf = vec![0u8; std::mem::size_of::<SYMBOL_INFOW>() + 256 * 2];
            let sym = buf.as_mut_ptr() as *mut SYMBOL_INFOW;
            unsafe {
                (*sym).SizeOfStruct = std::mem::size_of::<SYMBOL_INFOW>() as u32;
                (*sym).MaxNameLen = 255;
                let mut disp = 0u64;
                if SymFromAddrW(proc, pc, Some(&mut disp), sym).is_ok() {
                    let n = (*sym).NameLen as usize;
                    let name = std::slice::from_raw_parts((*sym).Name.as_ptr(), n.min(255));
                    let _ = write!(line, "  {}+{:#x}", String::from_utf16_lossy(name), disp);
                }
            }
        }
        lines.push(line);
    }
    if have_syms {
        let _ = unsafe { SymCleanup(proc) };
    }
    if lines.is_empty() {
        Err("the stack walk returned no frames".into())
    } else {
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_freezes_escalate_then_give_up() {
        assert_eq!(plan(1), Recovery::Restart);
        assert_eq!(plan(2), Recovery::NextSetup);
        assert_eq!(plan(3), Recovery::NextSetup);
        assert_eq!(plan(4), Recovery::GiveUp);
    }

    #[test]
    fn only_recent_freezes_count() {
        let now = 1_000_000;
        let old = now - RECOVERY_WINDOW_S - 1;
        let recent = now - 60;
        let prev = format!("{old}\n{recent}\ngarbage\n{}\n", now + 5000);
        assert_eq!(record_freeze(&prev, now), vec![recent, now]);
        assert_eq!(record_freeze("", now), vec![now]);
    }

    #[test]
    fn silence_grows_until_the_next_beat() {
        beat();
        assert!(silence() < Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(120));
        assert!(silence() >= Duration::from_millis(100));
        beat();
        assert!(silence() < Duration::from_millis(50));
    }

    /// Freeze a real thread on purpose and check that its stack can be read from another thread.
    #[test]
    fn can_read_the_stack_of_a_frozen_thread() {
        use std::sync::mpsc::channel;
        let (tx, rx) = channel::<u32>();
        let (stop_tx, stop_rx) = channel::<()>();
        let t = std::thread::spawn(move || {
            tx.send(unsafe { GetCurrentThreadId() }).unwrap();
            let _ = stop_rx.recv(); // blocked here, like a hung UI thread
        });
        let tid = rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        UI_THREAD.store(tid, Ordering::SeqCst);
        let frames = ui_stack().expect("stack should be readable");
        let _ = stop_tx.send(());
        t.join().unwrap();
        UI_THREAD.store(0, Ordering::SeqCst);
        assert!(frames.len() >= 3, "expected several frames, got {frames:?}");
        assert!(
            frames
                .iter()
                .any(|f| f.contains("ntdll") || f.contains("KERNELBASE") || f.contains("cowbar")),
            "{frames:?}"
        );
    }
}
