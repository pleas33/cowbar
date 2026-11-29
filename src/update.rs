//! Update check and one-click update.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const API: &str = "https://api.github.com/repos/pleas33/cowbar/releases/latest";
const EVERY: Duration = Duration::from_secs(6 * 3600);
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
    /// The setup .exe, when the release has one.
    pub setup: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Idle,
    /// Downloading the setup.
    Downloading,
    /// The setup is running; cowbar is about to quit.
    Installing,
    Failed(String),
}

#[derive(Default)]
struct Shared {
    available: Option<Release>,
    state: State,
    quit: bool,
}

pub struct Updater {
    shared: Arc<Mutex<Shared>>,
}

/// "2.0.10" -> [2, 0, 10]; a leading "v" and anything after a '-' are ignored.
fn parse(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split('-')
        .next()
        .unwrap_or("")
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// Is `latest` a newer version than `current`?
pub fn newer(latest: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse(latest), parse(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

pub(crate) fn curl(args: &[&str]) -> Option<Vec<u8>> {
    let out = std::process::Command::new("curl.exe")
        .args(["-sSL", "--fail", "--max-time", "60", "-A", "cowbar-updater"])
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn fetch_latest() -> Option<Release> {
    let body = curl(&["-H", "Accept: application/vnd.github+json", API])?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let tag = v.get("tag_name")?.as_str()?;
    let page = v.get("html_url")?.as_str()?.to_string();
    let setup = v.get("assets")?.as_array()?.iter().find_map(|a| {
        let name = a.get("name")?.as_str()?;
        (name.starts_with("cowbar-setup-") && name.ends_with(".exe"))
            .then(|| a.get("browser_download_url")?.as_str().map(str::to_string))
            .flatten()
    });
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page,
        setup,
    })
}

/// Installed with the setup (under Program Files), so the setup can update it in place.
fn installed() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let dir = exe.parent().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["ProgramFiles", "ProgramW6432"].iter().any(|var| {
        std::env::var(var).is_ok_and(|pf| dir == format!("{}\\cowbar", pf.to_lowercase()))
    })
}

fn open(target: &str) {
    if target.starts_with("http") {
        crate::browser::open_url(target);
    } else {
        let _ = std::process::Command::new("explorer.exe").arg(target).spawn();
    }
}

/// Run the setup through the shell, so Windows can ask for admin (CreateProcess can't elevate).
fn run_setup(path: &std::path::Path) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::HSTRING;
    let file = HSTRING::from(path.as_os_str());
    let args = HSTRING::from("/SILENT /SUPPRESSMSGBOXES /NORESTART");
    let r = unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &file, &args, None, SW_SHOWNORMAL)
    };
    // Success is any value above 32; 5 or less means it failed or the user said no to admin.
    r.0 as isize > 32
}

impl Updater {
    /// Start checking in the background (unless `check` is off).
    pub fn start(ctx: eframe::egui::Context, check: bool) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        if check {
            let sh = shared.clone();
            std::thread::Builder::new()
                .name("cowbar-update".into())
                .spawn(move || {
                    // Let login settle before the first check.
                    std::thread::sleep(Duration::from_secs(20));
                    loop {
                        if let Some(r) = fetch_latest()
                            && newer(&r.version, env!("CARGO_PKG_VERSION"))
                            && let Ok(mut s) = sh.lock()
                            && s.available.as_ref() != Some(&r)
                        {
                            s.available = Some(r);
                            ctx.request_repaint();
                        }
                        std::thread::sleep(EVERY);
                    }
                })
                .ok();
        }
        Self { shared }
    }

    /// The newer release, if there is one, and what the updater is doing.
    pub fn status(&self) -> (Option<Release>, State) {
        self.shared
            .lock()
            .map(|s| (s.available.clone(), s.state.clone()))
            .unwrap_or_default()
    }

    /// The setup is running: cowbar should quit now so it can be replaced.
    pub fn should_quit(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.quit)
    }

    /// The update pill was clicked.
    pub fn go(&self, ctx: &eframe::egui::Context) {
        let Some(rel) = self.status().0 else { return };
        if matches!(self.status().1, State::Downloading | State::Installing) {
            return;
        }
        let Some(url) = rel.setup.clone().filter(|_| installed()) else {
            // Portable copy, or no setup in the release: the release page has the download.
            open(&rel.page);
            return;
        };
        if let Ok(mut s) = self.shared.lock() {
            s.state = State::Downloading;
        }
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let dir: PathBuf = std::env::temp_dir().join("cowbar-update");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("cowbar-setup-{}.exe", rel.version));
            let p = path.to_string_lossy().to_string();
            let ok = curl(&["-o", &p, &url]).is_some()
                && std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000);
            let state = if !ok {
                State::Failed("download failed - click to try again".into())
            } else if run_setup(&path) {
                State::Installing
            } else {
                State::Failed("the update was cancelled - click to try again".into())
            };
            if let Ok(mut s) = sh.lock() {
                s.quit = state == State::Installing;
                s.state = state;
            }
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(newer("2.0.4", "2.0.3"));
        assert!(newer("v2.1.0", "2.0.9"));
        assert!(newer("2.0.10", "2.0.9"));
        assert!(newer("3.0", "2.9.9"));
        assert!(!newer("2.0.3", "2.0.3"));
        assert!(!newer("v2.0.2", "2.0.3"));
        assert!(!newer("2.0", "2.0.0"));
    }
}

/// What a "check for updates now" found.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Checked {
    Checking,
    UpToDate,
    Newer,
    Failed,
}

static CHECKED: std::sync::Mutex<Option<Checked>> = std::sync::Mutex::new(None);

impl Updater {
    /// Look for a new version right now (the settings window's button). A newer one also brings
    /// up the update pill, like the regular check.
    pub fn check_now(&self, ctx: &eframe::egui::Context) {
        *CHECKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Checked::Checking);
        let (sh, ctx) = (self.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = match fetch_latest() {
                Some(r) if newer(&r.version, env!("CARGO_PKG_VERSION")) => {
                    if let Ok(mut s) = sh.lock() {
                        s.available = Some(r);
                    }
                    Checked::Newer
                }
                Some(_) => Checked::UpToDate,
                None => Checked::Failed,
            };
            *CHECKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            ctx.request_repaint();
        });
    }

    pub fn checked(&self) -> Option<Checked> {
        *CHECKED.lock().unwrap_or_else(|e| e.into_inner())
    }
}
