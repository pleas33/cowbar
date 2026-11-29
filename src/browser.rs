//! Searching with the user's own browser and its own search engine (`[launcher] web_search =
//! "browser"`), for people whose browser is set up just the way they like.
use std::os::windows::process::CommandExt;

use windows::Win32::System::Registry::{HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

fn reg_string(root: HKEY, key: &str, value: Option<&str>) -> Option<String> {
    let k = HSTRING::from(key);
    let v = value.map(HSTRING::from);
    let vp = v.as_ref().map_or(windows::core::PCWSTR::null(), |v| windows::core::PCWSTR(v.as_ptr()));
    let mut len = 0u32;
    unsafe {
        if RegGetValueW(root, windows::core::PCWSTR(k.as_ptr()), vp, RRF_RT_REG_SZ, None, None, Some(&mut len)).0 != 0 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        if RegGetValueW(
            root,
            windows::core::PCWSTR(k.as_ptr()),
            vp,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
        .0 != 0
        {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

/// The default browser's exe, from Windows' "open https links with" choice.
pub fn default_browser() -> Option<String> {
    let prog = reg_string(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice",
        Some("ProgId"),
    )?;
    let cmd = reg_string(HKEY_CLASSES_ROOT, &format!(r"{prog}\shell\open\command"), None)?;
    exe_of_command(&cmd).filter(|e| std::path::Path::new(e).exists() && !is_edge(e))
}

/// A browser that's really installed, for when Windows' default-browser choice points at one
/// that isn't (e.g. Edge removed).
fn installed_browser() -> Option<String> {
    registered_browsers().into_iter().next()
}

/// Every installed browser Windows lists (Internet Explorer and Edge left out), as exe paths.
fn registered_browsers() -> Vec<String> {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    };
    let base = r"SOFTWARE\Clients\StartMenuInternet";
    let mut found: Vec<String> = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut names = Vec::new();
        unsafe {
            let mut key = HKEY::default();
            let b = HSTRING::from(base);
            if RegOpenKeyExW(root, windows::core::PCWSTR(b.as_ptr()), None, KEY_READ, &mut key).0 != 0 {
                continue;
            }
            for i in 0.. {
                let mut buf = [0u16; 256];
                let mut len = buf.len() as u32;
                if RegEnumKeyExW(key, i, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None).0 != 0 {
                    break;
                }
                names.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            let _ = RegCloseKey(key);
        }
        for n in names.iter().filter(|n| !n.to_uppercase().contains("IEXPLORE") && !n.to_uppercase().contains("EDGE")) {
            if let Some(cmd) = reg_string(root, &format!(r"{base}\{n}\shell\open\command"), None)
                && let Some(exe) = exe_of_command(&cmd)
                && std::path::Path::new(&exe).exists()
                && !is_edge(&exe)
                && !found.contains(&exe)
            {
                found.push(exe);
            }
        }
    }
    found
}

/// The browser to use: the one picked in the settings, else the default one, else (when the
/// default is broken or is Edge) another installed one. cowbar never starts Edge.
pub fn browser() -> Option<String> {
    let pick = PREFERRED.lock().map(|g| g.clone()).unwrap_or_default();
    if !pick.is_empty() && pick != "auto"
        && let Some(exe) = find_named(&pick)
    {
        return Some(exe);
    }
    default_browser().or_else(installed_browser)
}

/// Is this Microsoft Edge? (cowbar never starts it.)
pub fn is_edge(exe: &str) -> bool {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    name == "msedge.exe" || name.starts_with("msedge")
}

/// The program part of an "open" command line: `"C:\...\chrome.exe" --single-argument %1`.
fn exe_of_command(cmd: &str) -> Option<String> {
    let cmd = cmd.trim();
    let exe = if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        cmd.split(".exe").next().map(|s| s.trim())?
    };
    let exe = if exe.to_lowercase().ends_with(".exe") { exe.to_string() } else { format!("{exe}.exe") };
    (!exe.is_empty()).then_some(exe)
}

/// How to ask this browser to search: Some(args) for the query `q`.
fn search_args(exe: &str, q: &str) -> Option<Vec<String>> {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    let stem = name.trim_end_matches(".exe");
    // Chromium browsers search with their own engine when given "? words".
    const CHROMIUM: &[&str] = &["chrome", "msedge", "brave", "opera", "vivaldi", "arc", "thorium", "chromium", "yandex", "launcher"];
    // Firefox-based browsers have -search.
    const FIREFOX: &[&str] = &["firefox", "zen", "librewolf", "waterfox", "floorp", "mullvadbrowser", "palemoon"];
    if CHROMIUM.contains(&stem) {
        Some(vec![format!("? {q}")])
    } else if FIREFOX.contains(&stem) {
        Some(vec!["-search".into(), q.to_string()])
    } else {
        None
    }
}

/// Search `q` with the default browser's own engine. False if the browser isn't one cowbar knows
/// how to ask (the caller then uses a normal search link).
pub fn search(q: &str) -> bool {
    let Some(exe) = browser() else { return false };
    let Some(args) = search_args(&exe, q) else { return false };
    std::process::Command::new(&exe).args(args).creation_flags(0x0000_0008).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_are_asked_the_way_they_understand() {
        assert_eq!(
            exe_of_command(r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --single-argument %1"#).as_deref(),
            Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
        );
        assert_eq!(search_args(r"C:\x\chrome.exe", "cats").unwrap(), vec!["? cats"]);
        assert_eq!(search_args(r"C:\x\zen.exe", "cats").unwrap(), vec!["-search", "cats"]);
        assert_eq!(search_args(r"C:\x\weird.exe", "cats"), None);
    }
}


#[cfg(test)]
mod this_pc {
    #[test]
    fn finds_this_pcs_browser() {
        // Informational: what cowbar sees as the default browser here.
        eprintln!("default browser: {:?}, will use: {:?}", super::default_browser(), super::browser());
    }
}

/// Open a web link in the user's browser: the default one, or an installed one when the default
/// is broken. Started directly (never through Windows' link handling, which can open File
/// Explorer for a broken default, or Edge). cowbar never starts Edge: with no other browser,
/// nothing opens.
pub fn open_url(url: &str) {
    if let Some(exe) = browser() {
        let _ = std::process::Command::new(exe).arg(url).creation_flags(0x0000_0008).spawn();
    }
}

#[cfg(test)]
mod edge_tests {
    #[test]
    fn edge_is_recognised() {
        assert!(super::is_edge(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"));
        assert!(!super::is_edge(r"C:\Program Files\Mozilla Firefox\firefox.exe"));
        if let Some(b) = super::browser() {
            assert!(!super::is_edge(&b));
        }
    }
}

static PREFERRED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The browser chosen in the settings (`[launcher] browser`): "auto", or a name like "chrome",
/// "firefox", "brave", "opera", "vivaldi", "zen".
pub fn set_preferred(name: &str) {
    let mut g = PREFERRED.lock().unwrap_or_else(|e| e.into_inner());
    if *g != name {
        *g = name.to_string();
    }
}

/// An installed browser by name: from the browsers Windows lists, else the usual install spots.
fn find_named(name: &str) -> Option<String> {
    let want = name.to_lowercase();
    if want == "edge" || want == "msedge" {
        return None;
    }
    let matches = |exe: &str| {
        let stem = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
        stem.trim_end_matches(".exe") == want
    };
    if let Some(exe) = registered_browsers().into_iter().find(|e| matches(e)) {
        return Some(exe);
    }
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let pf = std::env::var("ProgramFiles").unwrap_or_default();
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_default();
    let spots: Vec<String> = match want.as_str() {
        "chrome" => vec![format!(r"{pf}\Google\Chrome\Application\chrome.exe"), format!(r"{pf86}\Google\Chrome\Application\chrome.exe"), format!(r"{local}\Google\Chrome\Application\chrome.exe")],
        "firefox" => vec![format!(r"{pf}\Mozilla Firefox\firefox.exe"), format!(r"{pf86}\Mozilla Firefox\firefox.exe")],
        "brave" => vec![format!(r"{pf}\BraveSoftware\Brave-Browser\Application\brave.exe"), format!(r"{local}\BraveSoftware\Brave-Browser\Application\brave.exe")],
        "opera" => vec![format!(r"{local}\Programs\Opera GX\opera.exe"), format!(r"{local}\Programs\Opera\opera.exe")],
        "vivaldi" => vec![format!(r"{local}\Vivaldi\Application\vivaldi.exe"), format!(r"{pf}\Vivaldi\Application\vivaldi.exe")],
        "zen" => vec![format!(r"{pf}\Zen Browser\zen.exe"), format!(r"{local}\Programs\Zen Browser\zen.exe")],
        _ => vec![],
    };
    spots.into_iter().find(|p| std::path::Path::new(p).exists())
}
