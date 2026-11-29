//! Open-window list (the "tasks" module).
use std::ffi::c_void;

use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, ReleaseDC,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, GCLP_HICON, GW_OWNER, GWL_EXSTYLE, GetClassLongPtrW,
    GetForegroundWindow, GetIconInfo, GetWindow, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL2, ICONINFO, IsIconic, IsWindowVisible,
    SMTO_ABORTIFHUNG, SW_MINIMIZE, SW_RESTORE, SendMessageTimeoutW, SetForegroundWindow,
    ShowWindowAsync, WM_GETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, PostMessageW, WM_CLOSE};
use windows::core::{BOOL, PCWSTR, PWSTR};

#[derive(Clone)]
pub struct Task {
    pub hwnd: isize,
    pub title: String,
    pub focused: bool,
}

pub fn list() -> Vec<Task> {
    let mut v: Vec<Task> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut v as *mut Vec<Task> as isize));
    }
    let fg = unsafe { GetForegroundWindow() }.0 as isize;
    for t in &mut v {
        t.focused = t.hwnd == fg;
    }
    v
}

unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> BOOL {
    let out = unsafe { &mut *(lp.0 as *mut Vec<Task>) };
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        // Skip ourselves.
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return BOOL(1);
        }
        // Skip cloaked windows (hidden UWP shells, other virtual desktops).
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        // Alt-Tab rules: tool windows and owned windows don't get a button.
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let app = ex & WS_EX_APPWINDOW.0 != 0;
        let tool = ex & WS_EX_TOOLWINDOW.0 != 0;
        let owned = GetWindow(hwnd, GW_OWNER)
            .map(|h| !h.0.is_null())
            .unwrap_or(false);
        if (tool || owned) && !app {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            return BOOL(1);
        }
        out.push(Task {
            hwnd: hwnd.0 as isize,
            title: String::from_utf16_lossy(&buf[..n as usize]),
            focused: false,
        });
    }
    BOOL(1)
}

#[derive(Clone)]
pub struct IconImg {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Fetch the best icon for a window: its own icon first, then the exe's icon.
pub fn icon_for(hwnd_raw: isize) -> Option<IconImg> {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        for kind in [ICON_BIG, ICON_SMALL2] {
            let mut res = 0usize;
            let _ = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                50,
                Some(&mut res),
            );
            if res != 0
                && let Some(img) = hicon_to_rgba(HICON(res as *mut _)) {
                    return Some(img);
                }
        }
        let cls = GetClassLongPtrW(hwnd, GCLP_HICON);
        if cls != 0
            && let Some(img) = hicon_to_rgba(HICON(cls as *mut _)) {
                return Some(img);
            }
        exe_icon(hwnd)
    }
}

/// Full path of the program that owns a window, e.g. `C:\...\chrome.exe`.
pub fn exe_path(hwnd_raw: isize) -> Option<String> {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(proc);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// The icon of an exe file, the same way the bar's running-app icons are fetched.
pub fn icon_of_exe(path: &str) -> Option<IconImg> {
    let w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut large = HICON::default();
        let n = ExtractIconExW(PCWSTR(w.as_ptr()), 0, Some(&mut large), None, 1);
        if n == 0 || large.is_invalid() {
            return None;
        }
        let img = hicon_to_rgba(large);
        let _ = DestroyIcon(large);
        img
    }
}

unsafe fn exe_icon(hwnd: HWND) -> Option<IconImg> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(proc);
        ok.ok()?;
        let mut large = HICON::default();
        let n = ExtractIconExW(PCWSTR(buf.as_ptr()), 0, Some(&mut large), None, 1);
        if n == 0 || large.is_invalid() {
            return None;
        }
        let img = hicon_to_rgba(large);
        let _ = DestroyIcon(large);
        img
    }
}

pub(crate) unsafe fn hicon_to_rgba(hicon: HICON) -> Option<IconImg> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(hicon, &mut info).ok()?;
        let cleanup = |info: &ICONINFO| {
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(info.hbmColor.into());
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(info.hbmMask.into());
            }
        };
        if info.hbmColor.is_invalid() {
            cleanup(&info);
            return None;
        }
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            info.hbmColor.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        );
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            cleanup(&info);
            return None;
        }
        let (w, h) = (bm.bmWidth as usize, bm.bmHeight as usize);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; w * h * 4];
        let hdc = GetDC(None);
        let lines = GetDIBits(
            hdc,
            info.hbmColor,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, hdc);
        cleanup(&info);
        if lines == 0 {
            return None;
        }
        // BGRA -> RGBA; icons without an alpha channel get full opacity.
        let has_alpha = buf.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for p in buf.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        Some(IconImg { w, h, rgba: buf })
    }
}

pub fn close(hwnd_raw: isize) {
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as *mut _)),
            WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub fn focus(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Kill the process that owns this window. Never kills cowbar itself, and windows owned by
/// explorer.exe (File Explorer, which shares a process with the shell) get a normal close.
pub fn end_process(hwnd_raw: isize) {
    use windows::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return;
        }
        let Ok(h) = OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) else {
            // Protected or elevated process: fall back to asking it to close.
            close(hwnd_raw);
            return;
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let is_explorer =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok()
                && String::from_utf16_lossy(&buf[..len as usize])
                    .rsplit('\\')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case("explorer.exe"));
        if is_explorer {
            close(hwnd_raw);
        } else {
            let _ = TerminateProcess(h, 1);
        }
        let _ = CloseHandle(h);
    }
}

pub fn is_minimized(hwnd_raw: isize) -> bool {
    unsafe { IsIconic(HWND(hwnd_raw as *mut _)).as_bool() }
}

/// Snapshot of a window's contents, scaled down to at most `max_w` pixels wide.
/// Minimized windows can't be captured (returns None).
pub fn capture(hwnd_raw: isize, max_w: usize) -> Option<IconImg> {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        if IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w < 8 || h < 8 || w > 8192 || h > 8192 {
            return None;
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        // 2 = PW_RENDERFULLCONTENT, so GPU-composited windows (browsers, games) render too.
        let ok = PrintWindow(hwnd, mem, PRINT_WINDOW_FLAGS(2)).as_bool();
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !ok || lines == 0 {
            return None;
        }

        // Box-sample down to the thumbnail size (BGRA in, RGBA out).
        let (w, h) = (w as usize, h as usize);
        let ow = w.min(max_w).max(1);
        let oh = ((h * ow) / w).max(1);
        let mut out = vec![255u8; ow * oh * 4];
        for oy in 0..oh {
            let y0 = oy * h / oh;
            let y1 = (((oy + 1) * h) / oh).clamp(y0 + 1, h);
            let ys = ((y1 - y0) / 3).max(1);
            for ox in 0..ow {
                let x0 = ox * w / ow;
                let x1 = (((ox + 1) * w) / ow).clamp(x0 + 1, w);
                let xs = ((x1 - x0) / 3).max(1);
                let (mut rr, mut gg, mut bb, mut n) = (0u32, 0u32, 0u32, 0u32);
                let mut y = y0;
                while y < y1 {
                    let mut x = x0;
                    while x < x1 {
                        let i = (y * w + x) * 4;
                        bb += buf[i] as u32;
                        gg += buf[i + 1] as u32;
                        rr += buf[i + 2] as u32;
                        n += 1;
                        x += xs;
                    }
                    y += ys;
                }
                let o = (oy * ow + ox) * 4;
                out[o] = (rr / n) as u8;
                out[o + 1] = (gg / n) as u8;
                out[o + 2] = (bb / n) as u8;
            }
        }
        Some(IconImg {
            w: ow,
            h: oh,
            rgba: out,
        })
    }
}

/// Click behaviour: focus it, or minimize if it is already focused.
pub fn activate(task: &Task) {
    unsafe {
        let hwnd = HWND(task.hwnd as *mut _);
        if task.focused {
            let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
        } else {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}
