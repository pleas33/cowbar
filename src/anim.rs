//! The minimize / restore animation (`bar.minimize_animation`). Windows animates a minimized
//! window down toward its own (hidden) taskbar, the wrong way with cowbar at the top, and there's
//! no supported way to aim it at cowbar. So while cowbar runs the animation is off: windows just
//! vanish and come back. The user's own setting is saved and put back when cowbar quits, the
//! option is turned on, or cowbar is uninstalled (`restore`).
use std::sync::Mutex;

use windows::Win32::UI::WindowsAndMessaging::{
    ANIMATIONINFO, SPI_GETANIMATION, SPI_SETANIMATION, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SystemParametersInfoW,
};

/// What was last applied: Some(true) = animation off (cowbar's way), Some(false) = left alone.
static APPLIED: Mutex<Option<bool>> = Mutex::new(None);

fn saved_path() -> std::path::PathBuf {
    crate::config::path().with_file_name("minimize-animation.txt")
}

fn get() -> Option<bool> {
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    unsafe {
        SystemParametersInfoW(SPI_GETANIMATION, ai.cbSize, Some(&mut ai as *mut _ as *mut _), Default::default())
            .ok()?;
    }
    Some(ai.iMinAnimate != 0)
}

fn put(on: bool) {
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: on as i32 };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_SETANIMATION,
            ai.cbSize,
            Some(&mut ai as *mut _ as *mut _),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
    }
}

/// Called every frame with the config: `animation` true = leave Windows' animation alone.
pub fn set(animation: bool) {
    let off = !animation;
    let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
    if *applied == Some(off) {
        return;
    }
    *applied = Some(off);
    drop(applied);
    if off {
        if get() == Some(true) {
            // Remember that the user had it on, once (a crash leaves the file for next time).
            if !saved_path().exists() {
                let _ = std::fs::write(saved_path(), "on");
            }
            put(false);
        }
    } else {
        restore();
    }
}

/// Put the user's animation back if cowbar turned it off.
pub fn restore() {
    if std::fs::read_to_string(saved_path()).is_ok_and(|s| s.trim() == "on") {
        put(true);
    }
    let _ = std::fs::remove_file(saved_path());
}

/// cowbar is quitting: give the animation back, and forget what was applied.
pub fn on_quit() {
    restore();
    *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
