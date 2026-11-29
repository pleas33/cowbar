//! (beta) Other apps' title text in the middle of the title bar, Windows 8 style
//! (`[bar] center_titles`). Windows 11 always draws it on the left and strips any blank space at
//! the start, so the title starts with a tiny dot (U+02D1, which Windows keeps) followed by
//! spaces that push the text to the middle. Apps that draw their own title bar are left alone;
//! titles go back to normal when this is off or cowbar quits.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, DeleteObject, GetDC, GetTextExtentPoint32W, ReleaseDC, SelectObject};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_STYLE, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, NONCLIENTMETRICSW, SMTO_ABORTIFHUNG, SPI_GETNONCLIENTMETRICS, SendMessageTimeoutW, WM_SETTEXT,
    WS_CAPTION,
};
use windows::core::BOOL;

/// The tiny dot the padded title starts with (Windows strips leading spaces, not this).
const LEAD: char = '\u{02D1}';

static ON: AtomicBool = AtomicBool::new(false);
static START: Once = Once::new();
/// Windows cowbar padded: (their own title, the padded one cowbar set).
static DONE: Mutex<Option<HashMap<isize, (String, String)>>> = Mutex::new(None);

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if on {
        START.call_once(|| {
            std::thread::spawn(worker);
        });
    }
}

fn worker() {
    let mut was_on = false;
    let mut tick = 0u32;
    loop {
        let on = ON.load(Ordering::Relaxed);
        if on {
            // The window in front, 20 times a second (only when its width changed): its title
            // keeps to the middle while it's being resized. Every window, now and then.
            if tick % 14 == 0 {
                pass(None);
            } else {
                let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                if !fg.0.is_null() && eligible(fg) && width_changed(fg) {
                    pass(Some(fg));
                }
            }
            tick = tick.wrapping_add(1);
        } else if was_on {
            restore_all();
        }
        was_on = on;
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// True when `h` is a different width than last time it was looked at.
fn width_changed(h: HWND) -> bool {
    static WIDTHS: Mutex<Option<HashMap<isize, i32>>> = Mutex::new(None);
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, size_of::<RECT>() as u32).is_ok()
    };
    if !ok {
        return false;
    }
    let w = r.right - r.left;
    let mut g = WIDTHS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if map.len() > 256 {
        map.clear();
    }
    map.insert(h.0 as isize, w) != Some(w)
}

/// For windows that keep their title in the old 8-bit text (Java apps such as Minecraft / Lunar):
/// U+02D1 doesn't exist there and turns into "?", but the middle dot does.
const LEAD_ANSI: char = '\u{00B7}';

/// Longest padded title: Windows draws only the first 255 characters of a title (measured).
const MAX_TITLE: usize = 255;

/// An em space: about four ordinary spaces wide, so a wide (maximized) window needs far fewer
/// characters of padding and stays under that limit. Old-style windows can't hold it.
const EM: char = '\u{2003}';

/// The title without cowbar's padding (for the bar's own lists too). Takes off every layer, and a
/// "?" an old-style window made of the dot, so padding can never pile up.
pub fn strip(t: &str) -> &str {
    let mut s = t;
    loop {
        let Some(rest) = s.strip_prefix([LEAD, LEAD_ANSI, '?']) else { return s };
        // Only cowbar's padding: the dot followed by a run of (em) spaces.
        let pad = rest.chars().take_while(|c| *c == ' ' || *c == EM).count();
        if pad < 3 && !rest.starts_with(EM) {
            return s;
        }
        s = rest.trim_start_matches([' ', EM]);
    }
}

/// Center the titles of every eligible window, or just `only`.
fn pass(only: Option<HWND>) {
    let mut found: Vec<HWND> = Vec::new();
    match only {
        Some(h) => found.push(h),
        None => unsafe {
            let _ = EnumWindows(Some(collect), LPARAM(&mut found as *mut Vec<HWND> as isize));
        },
    }
    let mut g = DONE.lock().unwrap_or_else(|e| e.into_inner());
    let done = g.get_or_insert_with(HashMap::new);
    if only.is_none() {
        done.retain(|h, _| unsafe { IsWindow(Some(HWND(*h as *mut c_void))) }.as_bool());
    }
    for h in found {
        let key = h.0 as isize;
        let now = text_of(h);
        if now.is_empty() {
            continue;
        }
        // The app renamed itself since: that's its new title.
        let own = match done.get(&key) {
            Some((own, padded)) if *padded == now => own.clone(),
            _ => strip(&now).to_string(),
        };
        let Some(want) = padded(h, &own) else { continue };
        if want != now {
            set_text(h, &want);
        }
        done.insert(key, (own, want));
    }
}

/// Every padded title back to the app's own (the option was turned off, or cowbar is quitting).
pub fn restore_all() {
    let mut g = DONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(done) = g.as_mut() {
        for (h, (own, padded)) in done.drain() {
            let h = HWND(h as *mut c_void);
            if unsafe { IsWindow(Some(h)) }.as_bool() && text_of(h) == padded {
                set_text(h, &own);
            }
        }
    }
}

/// `own` padded to sit in the middle of the window's title bar.
fn padded(h: HWND, own: &str) -> Option<String> {
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        let mut r = RECT::default();
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, size_of::<RECT>() as u32).ok()?;
        let width = r.right - r.left;
        // Old-style windows get their title set directly (see set_text), which keeps the dot and
        // em spaces; only if that's unavailable do they need the plain fallback.
        let unicode = windows::Win32::UI::WindowsAndMessaging::IsWindowUnicode(h).as_bool() || def_set_text().is_some();
        let lead = if unicode { LEAD } else { LEAD_ANSI };
        let m = Measurer::new(dpi)?;
        let text_w = m.width(own);
        // Where Windows starts drawing the title text: after the window icon.
        let zoomed = windows::Win32::UI::WindowsAndMessaging::IsZoomed(h).as_bool();
        let start = ((if zoomed { TEXT_START_MAXIMIZED } else { TEXT_START }) * dpi as f32 / 96.0).round() as i32;
        // Right of the text, the minimize / maximize / close buttons.
        let buttons = (138 * dpi / 96) as i32;
        // The title's left edge for its middle to be the window's middle.
        let target = (width - text_w) / 2 - start;
        let space_w = m.width(" ").max(1);
        if target <= m.width(&lead.to_string()) + space_w || target + start + text_w > width - buttons {
            // Too long to center: the plain title.
            return Some(own.to_string());
        }
        // Windows draws only the first 255 characters of a title: kept under.
        let room = MAX_TITLE.saturating_sub(own.chars().count() + 1);
        // Em spaces for the bulk (few characters, so any width fits under the limit), then
        // ordinary spaces; each step measured as one whole string, the way Windows draws it, so
        // no rounding adds up, and the count that lands closest to the middle wins.
        let mut pad = lead.to_string();
        let mut used = 0;
        if unicode {
            let em = EM.to_string();
            while used < room && m.width(&format!("{pad}{em}")) <= target {
                pad.push(EM);
                used += 1;
            }
        }
        while used < room {
            let now = m.width(&pad);
            let next = m.width(&format!("{pad} "));
            if (next - target).abs() >= (now - target).abs() {
                break;
            }
            pad.push(' ');
            used += 1;
        }
        Some(format!("{pad}{own}"))
    }
}

/// Where Windows 11 starts a title's text, at 100% scale: past the window icon (measured on
/// screen). A maximized window loses some edge padding, so its text starts further left.
const TEXT_START: f32 = 29.5;
const TEXT_START_MAXIMIZED: f32 = 22.0;

/// Text widths in the title bar font at one DPI, measured whole, as Windows draws them.
struct Measurer {
    dc: windows::Win32::Graphics::Gdi::HDC,
    font: windows::Win32::Graphics::Gdi::HFONT,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
}

impl Measurer {
    fn new(dpi: u32) -> Option<Self> {
        unsafe {
            let mut m = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
            SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, m.cbSize, Some(&mut m as *mut _ as *mut c_void), 0, dpi).ok()?;
            let font = CreateFontIndirectW(&m.lfCaptionFont);
            let dc = GetDC(None);
            let old = SelectObject(dc, font.into());
            Some(Self { dc, font, old })
        }
    }

    fn width(&self, t: &str) -> i32 {
        let w: Vec<u16> = t.encode_utf16().collect();
        let mut sz = windows::Win32::Foundation::SIZE::default();
        unsafe {
            let _ = GetTextExtentPoint32W(self.dc, &w, &mut sz);
        }
        sz.cx
    }
}

impl Drop for Measurer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            ReleaseDC(None, self.dc);
            let _ = DeleteObject(self.font.into());
        }
    }
}

fn text_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn set_text(h: HWND, s: &str) {
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    unsafe {
        // Old-style (8-bit text) windows, like Java apps: a normal WM_SETTEXT goes through their
        // 8-bit text, which turns the dot and em spaces into "?". Windows' own setter stores the
        // title as given; the title bar is then told to redraw.
        if !windows::Win32::UI::WindowsAndMessaging::IsWindowUnicode(h).as_bool()
            && let Some(set) = def_set_text()
        {
            let ls = LargeString {
                length: ((w.len() - 1) * 2) as u32,
                max_and_ansi: (w.len() * 2) as u32,
                buffer: w.as_ptr(),
            };
            if set(h, &ls) != 0 {
                use windows::Win32::UI::WindowsAndMessaging::{
                    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
                };
                let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                return;
            }
        }
        let _ = SendMessageTimeoutW(h, WM_SETTEXT, WPARAM(0), LPARAM(w.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
    }
}

/// win32k's LARGE_STRING: byte length, capacity (top bit: 8-bit text), text.
#[repr(C)]
struct LargeString {
    length: u32,
    max_and_ansi: u32,
    buffer: *const u16,
}

type DefSetText = unsafe extern "system" fn(HWND, *const LargeString) -> i32;

/// Windows' own title setter (NtUserDefSetText in win32u.dll), if this Windows has it.
fn def_set_text() -> Option<DefSetText> {
    static F: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let f = *F.get_or_init(|| unsafe {
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let m = LoadLibraryW(windows::core::w!("win32u.dll")).ok()?;
        GetProcAddress(m, windows::core::s!("NtUserDefSetText")).map(|p| p as usize)
    });
    f.map(|p| unsafe { std::mem::transmute::<usize, DefSetText>(p) })
}

/// Visible, not minimized windows of other programs with a normal Windows title bar.
unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
    let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
    if eligible(h) {
        v.push(h);
    }
    BOOL(1)
}

/// A visible, not minimized window of another program with a normal Windows title bar.
fn eligible(h: HWND) -> bool {
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        if !(IsWindowVisible(h).as_bool()
            && !IsIconic(h).as_bool()
            && style & WS_CAPTION.0 == WS_CAPTION.0
            && !crate::winstyle::skipped(h))
        {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        pid != GetCurrentProcessId()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_padding_comes_off_again() {
        assert_eq!(super::strip("\u{02D1}      Notepad"), "Notepad");
        assert_eq!(super::strip("  keeps its own spaces"), "  keeps its own spaces");
        // Layers piled up by an old-style window that turned the dot into "?".
        assert_eq!(super::strip("?     ?      \u{00B7}    Lunar Client"), "Lunar Client");
        assert_eq!(super::strip("? question"), "? question");
        assert_eq!(super::strip("\u{02D1}\u{2003}\u{2003}\u{2003}  System Information"), "System Information");
    }
}
