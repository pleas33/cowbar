//! The little name tag under a program's icon on hover ("Spotify", "Google Chrome"): shows at
//! once, just as wide as the name, until the bigger window preview takes over.
use std::collections::HashMap;

use eframe::egui::{self, Align2, FontId, ViewportBuilder, ViewportId};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::core::{HSTRING, PCWSTR};

use crate::appbar::{self, Mon};
use crate::theme::Palette;

const TITLE: &str = "cowbar-nametag";
const H: f32 = 22.0;
const FONT: f32 = 12.0;
/// Names longer than this are cut short.
const MAX_CHARS: usize = 28;

/// A program's own name from its exe ("Google Chrome", "Microsoft Edge", "Spotify"), or the exe
/// file name if it has none.
fn exe_description(path: &str) -> Option<String> {
    unsafe {
        let p = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(PCWSTR(p.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(p.as_ptr()), None, size, data.as_mut_ptr() as *mut _).ok()?;
        // The first language / code page the file lists.
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let tr = HSTRING::from("\\VarFileInfo\\Translation");
        let lang = if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(tr.as_ptr()), &mut ptr, &mut len).as_bool()
            && len >= 4
        {
            let w = std::slice::from_raw_parts(ptr as *const u16, 2);
            format!("{:04x}{:04x}", w[0], w[1])
        } else {
            "040904b0".to_string()
        };
        for l in [lang.as_str(), "040904b0", "040904e4"] {
            let key = HSTRING::from(format!("\\StringFileInfo\\{l}\\FileDescription"));
            let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(key.as_ptr()), &mut ptr, &mut len).as_bool() && len > 1 {
                let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let end = s.iter().position(|c| *c == 0).unwrap_or(s.len());
                let name = String::from_utf16_lossy(&s[..end]).trim().to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        None
    }
}

/// What to call a program: its own name, else its exe name, else its window title.
pub fn app_name(hwnd: isize, title: &str) -> String {
    let path = crate::tasks::exe_path(hwnd);
    let stem = path.as_deref().and_then(|p| {
        let file = p.rsplit('\\').next()?;
        Some(file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file).to_string())
    });
    // Store apps all run inside ApplicationFrameHost: their title is the better name there.
    if stem.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("ApplicationFrameHost")) {
        return shorten(title);
    }
    let name = path
        .as_deref()
        .and_then(exe_description)
        .or(stem)
        .unwrap_or_else(|| title.to_string());
    shorten(&name)
}

fn shorten(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= MAX_CHARS {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(MAX_CHARS - 1).collect();
        t.push('…');
        t
    }
}

/// The tag's width for a name, in points: the text plus a little padding.
fn width_for(name: &str) -> f32 {
    (name.chars().count() as f32 * FONT * 0.6 + 16.0).ceil().max(32.0)
}

#[derive(Default)]
pub struct NameTag {
    names: HashMap<isize, String>,
    serial: u64,
    shown_for: isize,
}

impl NameTag {
    /// Call every frame. `hovered`: the hovered program (hwnd, title), the icon's center x in
    /// pixels, its monitor and the y just under the bar. None hides the tag.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, hovered: Option<(isize, &str, i32, Mon, i32)>) {
        let Some((hwnd, title, cx, mon, y_px)) = hovered else {
            self.shown_for = 0;
            return;
        };
        let name = self.names.entry(hwnd).or_insert_with(|| app_name(hwnd, title)).clone();
        self.draw(ctx, pal, hwnd, &name, cx, mon, y_px);
    }

    /// The tag for a pinned app: its shortcut's name.
    pub fn show_pin(&mut self, ctx: &egui::Context, pal: &Palette, name: &str, cx: i32, mon: Mon, y_px: i32) {
        // A key that never clashes with a window handle.
        let key = -(name.bytes().fold(7_isize, |h, b| h.wrapping_mul(31).wrapping_add(b as isize)).abs() + 1);
        self.draw(ctx, pal, key, &shorten(name), cx, mon, y_px);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, ctx: &egui::Context, pal: &Palette, key: isize, name: &str, cx: i32, mon: Mon, y_px: i32) {
        if self.shown_for != key {
            self.shown_for = key;
            self.serial += 1;
        }
        let name = name.to_string();
        let w = width_for(&name);
        let x_px = cx - (w * mon.scale / 2.0).round() as i32;
        let builder = ViewportBuilder::default()
            .with_drag_and_drop(false) // RegisterDragDrop can stall seconds on COM: only the bar and Themes take drops
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_mouse_passthrough(true)
            .with_position(egui::pos2(x_px as f32 / mon.scale, y_px as f32 / mon.scale))
            .with_inner_size([w, H]);
        appbar::place_popup(TITLE, mon, x_px, y_px, w, H);
        // One window for every tag, moved and re-labelled: a fresh window per app made the tag
        // flicker when sliding along the icons.
        ctx.show_viewport_immediate(ViewportId::from_hash_of(TITLE), builder, |ui, _| {
            let r = ui.max_rect();
            // Square corners: the window itself is square, so rounded ones left its background
            // showing in the corners ("curved but not").
            ui.painter().rect_filled(r, 0.0, pal.base);
            ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0, pal.surface1), egui::StrokeKind::Inside);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, &name, FontId::monospace(FONT), pal.text);
        });
    }

    /// Forget names of programs that closed.
    pub fn retain(&mut self, alive: impl Fn(isize) -> bool) {
        self.names.retain(|h, _| alive(*h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_fits_the_name() {
        assert!(width_for("Spotify") < width_for("Google Chrome"));
        assert!(width_for("a") >= 32.0);
        assert_eq!(shorten("short"), "short");
        assert_eq!(shorten(&"x".repeat(40)).chars().count(), MAX_CHARS);
    }

    #[test]
    fn windows_own_programs_have_names() {
        let n = exe_description(r"C:\Windows\explorer.exe");
        assert!(n.is_some_and(|n| n.to_lowercase().contains("explorer")));
    }
}
