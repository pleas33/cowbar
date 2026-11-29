//! Windows itself matches the cowbar theme (`bar.match_windows`): other apps' title bars take the
//! theme's colors, and Windows' accent color and dark/light mode follow the theme too, so File
//! Explorer, Settings and the rest fit with the bar.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, Once};
use std::time::Duration;

use eframe::egui::Color32;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, REG_DWORD, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetClassNameW, GetWindowLongW, GetWindowThreadProcessId, HWND_BROADCAST,
    IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE, WS_CAPTION,
};
use windows::core::{BOOL, PCWSTR};

use crate::theme::Palette;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const DWM: &str = r"Software\Microsoft\Windows\DWM";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
/// DWMWA_COLOR_DEFAULT: hand the title bar color back to Windows.
const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

/// What Windows should look like for one theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    caption: u32,
    text: u32,
    border: u32,
    accent: [u8; 3],
    dark: bool,
    /// Which parts of Windows follow the theme.
    title_bars: bool,
    set_dark: bool,
    set_accent: bool,
    no_transparency: bool,
}

fn colorref(c: Color32) -> u32 {
    (c.b() as u32) << 16 | (c.g() as u32) << 8 | c.r() as u32
}

/// Relative brightness, 0 (black) to 1 (white).
fn luma(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

impl Look {
    pub fn of(p: &Palette) -> Look {
        Look {
            caption: colorref(p.base),
            text: colorref(p.text),
            border: colorref(p.surface1),
            accent: [p.accent.r(), p.accent.g(), p.accent.b()],
            dark: luma(p.base) < 0.5,
            title_bars: true,
            set_dark: true,
            set_accent: true,
            no_transparency: true,
        }
    }
}

/// What the worker should apply: None = the option is off.
static WANT: Mutex<Option<Look>> = Mutex::new(None);
/// Title bars cowbar has colored, and with which look.
static STYLED: Mutex<Option<HashMap<isize, Look>>> = Mutex::new(None);
static START: Once = Once::new();

/// Called every frame with the current config and (real, not previewed) theme.
pub fn set(on: bool, title_bars: bool, dark_mode: bool, accent: bool, no_transparency: bool, pal: &Palette) {
    let look = (on && (title_bars || dark_mode || accent || no_transparency)).then(|| Look {
        title_bars,
        set_dark: dark_mode,
        set_accent: accent,
        no_transparency,
        ..Look::of(pal)
    });
    *WANT.lock().unwrap_or_else(|e| e.into_inner()) = look;
    START.call_once(|| {
        std::thread::spawn(worker);
    });
}

fn worker() {
    let mut applied: Option<Option<Look>> = None;
    loop {
        let want = *WANT.lock().unwrap_or_else(|e| e.into_inner());
        if applied != Some(want) {
            match want {
                Some(look) if look.set_dark || look.set_accent || look.no_transparency => apply_system(look),
                _ => restore(),
            }
            applied = Some(want);
        }
        title_bars(want);
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Put every title bar cowbar colored back to Windows' own colors (cowbar is quitting).
pub fn reset_title_bars() {
    let mut styled = STYLED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = styled.as_mut() {
        for h in map.keys() {
            paint(HWND(*h as *mut c_void), COLOR_DEFAULT, COLOR_DEFAULT, COLOR_DEFAULT);
        }
        map.clear();
    }
}

// ---------------------------------------------------------------------------------------------
// Title bars
// ---------------------------------------------------------------------------------------------

fn title_bars(want: Option<Look>) {
    let Some(look) = want.filter(|l| l.title_bars) else {
        reset_title_bars();
        return;
    };
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut found as *mut Vec<HWND> as isize));
    }
    let mut styled = STYLED.lock().unwrap_or_else(|e| e.into_inner());
    let map = styled.get_or_insert_with(HashMap::new);
    let mut next = HashMap::with_capacity(found.len());
    for h in found {
        let key = h.0 as isize;
        if map.get(&key) != Some(&look) {
            paint(h, look.caption, look.text, look.border);
        }
        next.insert(key, look);
    }
    // Windows colored before that are now left alone (they turned out to draw their own title bar,
    // e.g. once restored from minimized): hand their colors back to Windows.
    for key in map.keys().filter(|k| !next.contains_key(k)) {
        let h = HWND(*key as *mut c_void);
        if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(h)) }.as_bool() && skipped(h) {
            paint(h, COLOR_DEFAULT, COLOR_DEFAULT, COLOR_DEFAULT);
        }
    }
    *map = next;
}

/// Windows whose title bar is left alone.
const SKIP_CLASSES: &[&str] = &["CabinetWClass"];

pub fn skipped(h: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    SKIP_CLASSES.contains(&class.as_str()) || draws_own_title_bar(h)
}

/// True if the window draws over its own title bar: tabs or toolbars up there (Notepad, File
/// Explorer, Terminal, browsers, Settings...).
fn draws_own_title_bar(h: HWND) -> bool {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic};
    unsafe {
        if IsIconic(h).as_bool() {
            return false; // no geometry while minimized: decided when it's restored
        }
        let mut wr = RECT::default();
        if GetWindowRect(h, &mut wr).is_err() {
            return false;
        }
        let mut pt = POINT::default();
        if !ClientToScreen(h, &mut pt).as_bool() {
            return false;
        }
        let dpi = GetDpiForWindow(h).max(96) as i32;
        caption_gap_is_custom(pt.y - wr.top, dpi)
    }
}

/// `gap`: pixels from the window's top edge to its client area.
fn caption_gap_is_custom(gap: i32, dpi: i32) -> bool {
    gap < 16 * dpi / 96
}

/// Visible windows of other programs that have a title bar.
unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        if IsWindowVisible(h).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0 && !skipped(h) {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != GetCurrentProcessId() {
                v.push(h);
            }
        }
    }
    BOOL(1)
}

fn paint(h: HWND, caption: u32, text: u32, border: u32) {
    for (attr, val) in [
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_TEXT_COLOR, text),
        (DWMWA_BORDER_COLOR, border),
    ] {
        unsafe {
            let _ = DwmSetWindowAttribute(h, attr, &val as *const u32 as *const c_void, 4);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Accent color and dark mode
// ---------------------------------------------------------------------------------------------

/// The user's own settings, as they were before cowbar changed them.
#[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
struct Saved {
    apps_use_light_theme: Option<u32>,
    system_uses_light_theme: Option<u32>,
    accent_color: Option<u32>,
    colorization_color: Option<u32>,
    accent_color_menu: Option<u32>,
    accent_palette: Option<Vec<u8>>,
    /// Windows' "transparency effects" (Mica): 1 on, 0 off.
    enable_transparency: Option<u32>,
}

fn saved_path() -> std::path::PathBuf {
    crate::config::path().with_file_name("windows-colors.json")
}

fn read_saved() -> Saved {
    Saved {
        apps_use_light_theme: get_dword(PERSONALIZE, "AppsUseLightTheme"),
        system_uses_light_theme: get_dword(PERSONALIZE, "SystemUsesLightTheme"),
        accent_color: get_dword(DWM, "AccentColor"),
        colorization_color: get_dword(DWM, "ColorizationColor"),
        accent_color_menu: get_dword(ACCENT, "AccentColorMenu"),
        accent_palette: get_binary(ACCENT, "AccentPalette"),
        enable_transparency: get_dword(PERSONALIZE, "EnableTransparency"),
    }
}

/// The registry values for `look`, in the same shape as the saved ones.
fn wanted(look: Look) -> Saved {
    let [r, g, b] = look.accent;
    let abgr = 0xFF00_0000 | (b as u32) << 16 | (g as u32) << 8 | r as u32;
    let argb = 0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
    let light = if look.dark { 0 } else { 1 };
    Saved {
        apps_use_light_theme: Some(light),
        system_uses_light_theme: Some(light),
        accent_color: Some(abgr),
        colorization_color: Some(argb),
        accent_color_menu: Some(abgr),
        // Windows keeps eight shades of the accent; use the theme's color for all of them.
        accent_palette: Some([r, g, b, 0xFF].repeat(8)),
        enable_transparency: Some(0),
    }
}

fn write(s: &Saved) {
    let dwords = [
        (PERSONALIZE, "AppsUseLightTheme", s.apps_use_light_theme),
        (PERSONALIZE, "SystemUsesLightTheme", s.system_uses_light_theme),
        (DWM, "AccentColor", s.accent_color),
        (DWM, "ColorizationColor", s.colorization_color),
        (ACCENT, "AccentColorMenu", s.accent_color_menu),
        (PERSONALIZE, "EnableTransparency", s.enable_transparency),
    ];
    for (key, name, v) in dwords {
        if let Some(v) = v {
            set_dword(key, name, v);
        }
    }
    if let Some(p) = &s.accent_palette {
        set_binary(ACCENT, "AccentPalette", p);
    }
}

fn apply_system(look: Look) {
    let now = read_saved();
    let mut want = wanted(look);
    // The parts that don't follow the theme stay as the user had them (their saved colors if
    // cowbar changed them before, else what they are now): e.g. dark mode left alone so a
    // browser keeps its own look.
    let original: Saved = std::fs::read_to_string(saved_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(read_saved);
    if !look.set_dark {
        want.apps_use_light_theme = original.apps_use_light_theme;
        want.system_uses_light_theme = original.system_uses_light_theme;
    }
    if !look.set_accent {
        want.accent_color = original.accent_color;
        want.colorization_color = original.colorization_color;
        want.accent_color_menu = original.accent_color_menu;
        want.accent_palette = original.accent_palette.clone();
    }
    if !look.no_transparency {
        want.enable_transparency = original.enable_transparency;
    }
    if now == want {
        return;
    }
    // A backup from before cowbar managed transparency: add the user's own value to it.
    if let Ok(t) = std::fs::read_to_string(saved_path())
        && let Ok(mut b) = serde_json::from_str::<Saved>(&t)
        && b.enable_transparency.is_none()
    {
        b.enable_transparency = now.enable_transparency;
        if let Ok(j) = serde_json::to_string_pretty(&b) {
            let _ = std::fs::write(saved_path(), j);
        }
    }
    // Save the user's own colors once, before the first change.
    let path = saved_path();
    if !path.exists()
        && let Ok(json) = serde_json::to_string_pretty(&now)
    {
        let _ = std::fs::write(&path, json);
    }
    write(&want);
    broadcast();
}

/// Put the user's own accent color and light/dark mode back, if cowbar changed them.
pub fn restore() {
    let path = saved_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    if let Ok(saved) = serde_json::from_str::<Saved>(&text) {
        write(&saved);
        broadcast();
    }
    let _ = std::fs::remove_file(&path);
}

/// Tell running apps (Explorer, Settings, ...) that the colors changed.
fn broadcast() {
    for what in ["ImmersiveColorSet", "WindowsThemeElement"] {
        let w = wide(what);
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                3000,
                None,
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------------------------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn get_dword(key: &str, name: &str) -> Option<u32> {
    let (k, n) = (wide(key), wide(name));
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut len),
        )
    };
    (r.0 == 0).then_some(v)
}

fn get_binary(key: &str, name: &str) -> Option<Vec<u8>> {
    let (k, n) = (wide(key), wide(name));
    let mut buf = vec![0u8; 256];
    let mut len = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut len),
        )
    };
    if r.0 != 0 {
        return None;
    }
    buf.truncate(len as usize);
    Some(buf)
}

fn set_dword(key: &str, name: &str, v: u32) {
    let (k, n) = (wide(key), wide(name));
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            REG_DWORD.0,
            Some(&v as *const u32 as *const c_void),
            4,
        );
    }
}

fn set_binary(key: &str, name: &str, v: &[u8]) {
    let (k, n) = (wide(key), wide(name));
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            REG_BINARY.0,
            Some(v.as_ptr() as *const c_void),
            v.len() as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_maps_to_windows_colors() {
        let mut p = crate::theme::preset("catppuccin-mocha").unwrap();
        p.base = Color32::from_rgb(0x48, 0x4d, 0x45);
        p.accent = Color32::from_rgb(0xc3, 0xb7, 0x93);
        let look = Look::of(&p);
        assert_eq!(look.caption, 0x00454d48);
        assert!(look.dark);
        let w = wanted(look);
        assert_eq!(w.accent_color, Some(0xFF93b7c3));
        assert_eq!(w.colorization_color, Some(0xFFc3b793));
        assert_eq!(w.apps_use_light_theme, Some(0));
        assert_eq!(w.accent_palette.as_ref().map(Vec::len), Some(32));
    }

    #[test]
    fn a_light_theme_turns_on_light_mode() {
        let p = crate::theme::preset("catppuccin-latte").unwrap();
        assert!(!Look::of(&p).dark);
    }
}

#[cfg(test)]
mod caption_tests {
    use super::caption_gap_is_custom;

    #[test]
    fn tabbed_windows_are_told_apart_from_normal_title_bars() {
        // Notepad/Explorer: client area starts at the top border (~1-8 px).
        assert!(caption_gap_is_custom(1, 96));
        assert!(caption_gap_is_custom(8, 144));
        // A normal window: ~31 px of caption at 100%, ~46 at 150%.
        assert!(!caption_gap_is_custom(31, 96));
        assert!(!caption_gap_is_custom(46, 144));
    }
}
