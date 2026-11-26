//! Now-playing via Windows' system media transport controls (Spotify, browsers, etc).
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

#[derive(Clone, Default, PartialEq)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

pub enum Cmd {
    Toggle,
    Next,
    Prev,
}

pub struct Media {
    state: Arc<Mutex<Option<Now>>>,
    tx: Sender<Cmd>,
}

impl Media {
    pub fn start(ctx: eframe::egui::Context) -> Self {
        let state = Arc::new(Mutex::new(None));
        let (tx, rx) = channel();
        let st = state.clone();
        std::thread::spawn(move || worker(st, rx, ctx));
        Self { state, tx }
    }

    pub fn now(&self) -> Option<Now> {
        self.state.lock().ok().and_then(|g| g.clone())
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

fn session() -> Option<Session> {
    let mgr = Manager::RequestAsync().ok()?.join().ok()?;
    mgr.GetCurrentSession().ok()
}

fn read(s: &Session) -> Option<Now> {
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    let artist = props.Artist().map(|a| a.to_string()).unwrap_or_default();
    let playing = s
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .map(|p| p == Status::Playing)
        .unwrap_or(false);
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    Some(Now {
        title,
        artist,
        playing,
    })
}

fn worker(state: Arc<Mutex<Option<Now>>>, rx: Receiver<Cmd>, ctx: eframe::egui::Context) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    loop {
        // Wait up to 1s for a command, otherwise just refresh.
        let cmd = rx.recv_timeout(Duration::from_millis(1000));
        let sess = session();
        if let (Ok(c), Some(s)) = (&cmd, &sess) {
            // Read the state BEFORE sending the toggle: players that react fast would
            // otherwise make us mistake the new state for the old one.
            let before = if matches!(c, Cmd::Toggle) {
                read(s).map(|n| n.playing)
            } else {
                None
            };
            let _ = match c {
                Cmd::Toggle => s.TryTogglePlayPauseAsync().and_then(|o| o.join()),
                Cmd::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
                Cmd::Prev => s.TrySkipPreviousAsync().and_then(|o| o.join()),
            };
            if let Some(before) = before {
                // Players report the new status late: flip the icon now, then wait (up to
                // ~2s) for the real state to change so it can't flicker back.
                if let Ok(mut g) = state.lock()
                    && let Some(n) = g.as_mut()
                {
                    n.playing = !before;
                    ctx.request_repaint();
                }
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(100));
                    if read(s).map(|n| n.playing) != Some(before) {
                        break;
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        let now = sess.as_ref().and_then(read);
        if let Ok(mut g) = state.lock()
            && *g != now {
                *g = now;
                ctx.request_repaint();
            }
    }
}
