//! Pinned apps: the same list as Windows' own taskbar pins.
//!
//! Windows keeps "Pin to taskbar" as shortcut files in
//! `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar`. Reading that folder
//! means "Pin to taskbar" anywhere in Windows (a desktop shortcut, the Start menu, File Explorer)
//! pins the app on cowbar too, and cowbar's own "Pin to bar" writes a shortcut there, so the
//! two stay one list. Pins show in their own strip at the left of the bar, XP quick-launch style.
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
use windows::core::PCWSTR;

use crate::tasks::IconImg;

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// The .lnk in the pinned folder: what launching and unpinning use.
    pub lnk: PathBuf,
    /// Shown on hover.
    pub name: String,
    /// The exe the shortcut points at, lower-cased, if it could be read. Used to light up a pin
    /// whose app is running, and to know which running app a "Pin to bar" refers to.
    pub exe: Option<String>,
}

pub fn folder() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        Path::new(&appdata)
            .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
    )
}

/// The pinned shortcuts, in a stable order (Windows doesn't store its pin order in this folder,
/// so alphabetical keeps it predictable).
pub fn list() -> Vec<Pin> {
    let Some(dir) = folder() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<Pin> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .map(|lnk| Pin {
            name: lnk
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            exe: link_target(&lnk).map(|t| t.to_lowercase()),
            lnk,
        })
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// The target of a shortcut, read straight from the .lnk file. Only the parts cowbar needs:
/// the "local base path" in the LinkInfo block, which is where Explorer keeps the full path for
/// ordinary shortcuts to programs. Shortcuts to UWP apps or shell folders have none; that's fine
/// (they just don't light up as running).
pub fn link_target(lnk: &Path) -> Option<String> {
    let b = std::fs::read(lnk).ok()?;
    let u32_at = |i: usize| -> Option<u32> {
        Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
    };
    let u16_at = |i: usize| -> Option<u16> {
        Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
    };
    // ShellLinkHeader: size 0x4C, then LinkFlags at 0x14.
    if u32_at(0)? != 0x4C {
        return None;
    }
    let flags = u32_at(0x14)?;
    let mut pos = 0x4C;
    if flags & 0x1 != 0 {
        // HasLinkTargetIDList: skip it (its size comes first).
        pos += 2 + u16_at(pos)? as usize;
    }
    if flags & 0x2 == 0 {
        return None; // no LinkInfo
    }
    let info = pos;
    let info_flags = u32_at(info + 8)?;
    if info_flags & 0x1 == 0 {
        return None; // no VolumeID / LocalBasePath
    }
    let base_off = u32_at(info + 16)? as usize;
    let start = info + base_off;
    let end = start + b.get(start..)?.iter().position(|&c| c == 0)?;
    let s: String = b[start..end].iter().map(|&c| c as char).collect();
    (!s.is_empty()).then_some(s)
}

/// The pin's icon. First the target exe's own icon, exactly how the bar draws running apps, so a
/// pinned Chrome looks the same as a running Chrome. Shortcuts with no plain exe target (File
/// Explorer, Store apps) fall back to the icon the shell shows for the shortcut itself; that call
/// needs COM on the calling thread, so it's initialised here.
pub fn icon(pin: &Pin) -> Option<IconImg> {
    if let Some(exe) = &pin.exe
        && let Some(img) = crate::tasks::icon_of_exe(exe)
    {
        return Some(img);
    }
    shell_icon(&pin.lnk)
}

fn shell_icon(lnk: &Path) -> Option<IconImg> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    let w: Vec<u16> = lnk
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        // Harmless if COM is already initialised on this thread (returns S_FALSE / RPC_E_...).
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let img = crate::tasks::hicon_to_rgba(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        img
    }
}

pub fn launch(pin: &Pin) {
    let _ = std::process::Command::new("explorer.exe").arg(&pin.lnk).spawn();
}

pub fn unpin(pin: &Pin) {
    let _ = std::fs::remove_file(&pin.lnk);
}

/// Pin a running program by its exe: writes a shortcut into the pinned folder (the same thing
/// "Pin to taskbar" does). `name` becomes the shortcut's name.
pub fn pin_exe(exe: &str, name: &str) -> Result<(), String> {
    let dir = folder().ok_or("no APPDATA")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe: String = name
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let lnk = dir.join(format!("{}.lnk", safe.trim()));
    // A tiny PowerShell call is the simplest reliable way to write a .lnk without pulling in
    // COM shell-link plumbing; it runs once per pin, hidden.
    let ps = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Save()",
        lnk.display().to_string().replace('\'', "''"),
        exe.replace('\'', "''"),
    );
    use std::os::windows::process::CommandExt;
    let st = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .creation_flags(0x0800_0000)
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() && lnk.exists() {
        Ok(())
    } else {
        Err("could not create the pin shortcut".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_pinned_shortcuts_without_crashing() {
        // Runs against this machine's real pinned folder; only checks the parser doesn't panic
        // and that a shortcut with a target yields an absolute path.
        for p in list() {
            if let Some(t) = &p.exe {
                assert!(t.contains(':'), "{t}");
            }
        }
    }

    #[test]
    fn rejects_files_that_are_not_shortcuts() {
        let dir = std::env::temp_dir().join("cowbar-pin-test");
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("not-a-link.lnk");
        std::fs::write(&f, b"hello").unwrap();
        assert_eq!(link_target(&f), None);
        let _ = std::fs::remove_file(&f);
    }
}
