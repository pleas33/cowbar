//! Why cowbar closed, written to `exit-log.txt` next to config.toml, and whether the watchdog
//! should start it again.
//!
//! A panic ends the process without anything in the Windows logs, so the panic hook records it
//! here, and the watchdog adds how the process ended.
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A Rust panic on the main thread exits with this code.
const PANIC: u32 = 101;

/// At most this many automatic restarts within the window.
const MAX_RESTARTS: usize = 3;
const WINDOW_S: u64 = 10 * 60;

/// The log is cut back to its newer half once it grows past this.
const MAX_LOG: usize = 64 * 1024;

fn file(name: &str) -> PathBuf {
    crate::config::path().with_file_name(name)
}

/// Whether this exit code means cowbar crashed. Quitting (0), being ended from Task Manager, by
/// Setup or by `taskkill /F` (1), and cowbar's own restarts (3 and 4, which start the next copy
/// themselves) all stay closed.
pub fn is_crash(code: u32) -> bool {
    // Ctrl+C, and a program that couldn't start because Windows is shutting down.
    const CONTROL_C: u32 = 0xC000_013A;
    const DLL_INIT_FAILED: u32 = 0xC000_0142;
    // 0xC0000000 and up are Windows' error codes: access violation, abort, stack overflow...
    code == PANIC || (code >= 0xC000_0000 && code != CONTROL_C && code != DLL_INIT_FAILED)
}

fn describe(code: u32) -> String {
    match code {
        0 => "quit normally".into(),
        1 => "ended from outside (Task Manager, Setup or taskkill) or failed to start".into(),
        3 | 4 => "restarted itself after a freeze".into(),
        PANIC => "crashed (panic)".into(),
        c if is_crash(c) => format!("crashed (Windows error {c:#010x})"),
        c => format!("closed with code {c:#x}"),
    }
}

/// The crash times still inside the window with `now` added, and whether to restart.
fn plan(previous: &str, now: u64) -> (Vec<u64>, bool) {
    let mut times: Vec<u64> = previous
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .filter(|&t: &u64| t <= now && now - t < WINDOW_S)
        .collect();
    times.push(now);
    let restart = times.len() <= MAX_RESTARTS;
    (times, restart)
}

fn append(path: &Path, line: &str) {
    if let Ok(old) = std::fs::read_to_string(path)
        && old.len() > MAX_LOG
    {
        let skip = old.len() - MAX_LOG / 2;
        let start = old
            .bytes()
            .enumerate()
            .skip(skip)
            .find(|&(_, b)| b == b'\n')
            .map_or(old.len(), |(i, _)| i + 1);
        let _ = std::fs::write(path, &old[start..]);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Add a timestamped line to the log.
pub fn note(what: &str) {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    append(
        &file("exit-log.txt"),
        &format!("{now}  cowbar {}  {what}", env!("CARGO_PKG_VERSION")),
    );
}

/// Record a panic: the thread, the source line and the message.
pub fn panicked(info: &std::panic::PanicHookInfo) {
    let thread = std::thread::current();
    note(&format!(
        "panic in thread '{}': {}",
        thread.name().unwrap_or("unnamed"),
        info.to_string().replace(['\r', '\n'], " ")
    ));
}

/// For the watchdog, once the bar is gone and the taskbar is back: record how it ended, and start
/// it again if it crashed.
pub fn after_exit(code: u32) {
    note(&describe(code));
    if !is_crash(code) {
        return;
    }
    let path = file("crashes.txt");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (times, restart) = plan(&std::fs::read_to_string(&path).unwrap_or_default(), now);
    let text: String = times.iter().map(|t| format!("{t}\n")).collect();
    // Without the count a crash on startup would restart forever.
    if std::fs::write(&path, text).is_err() {
        note("not restarting: couldn't save the crash count");
        return;
    }
    if !restart {
        note("not restarting: too many crashes in 10 minutes");
        return;
    }
    // Let Explorer settle with its taskbar back.
    std::thread::sleep(std::time::Duration::from_secs(2));
    match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn()) {
        Ok(_) => note("restarted"),
        Err(e) => note(&format!("couldn't restart: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_crashes_restart() {
        for code in [101, 0xC000_0005, 0xC000_0409, 0xC000_00FD] {
            assert!(is_crash(code), "{code:#x}");
        }
        for code in [0, 1, 3, 4, 0x4001_0004, 0xC000_013A, 0xC000_0142] {
            assert!(!is_crash(code), "{code:#x}");
        }
    }

    #[test]
    fn restarts_stop_after_repeated_crashes() {
        let now = 1_000_000;
        let mut saved = String::new();
        for i in 0..5 {
            let (times, restart) = plan(&saved, now + i);
            assert_eq!(restart, i < 3, "crash {}", i + 1);
            saved = times.iter().map(|t| format!("{t}\n")).collect();
        }
        // Once they are old, restarting works again.
        assert!(plan(&saved, now + WINDOW_S + 10).1);
    }

    #[test]
    fn the_log_stays_small() {
        let path = std::env::temp_dir().join(format!("cowbar-exitlog-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        for i in 0..3000 {
            append(&path, &format!("line {i} — {}", "x".repeat(60)));
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.len() <= MAX_LOG + 100, "{}", text.len());
        assert!(text.starts_with("line "));
        assert!(text.contains("line 2999 "));
    }
}
