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
    /// How many apps currently have media to show (click the label to cycle when > 1).
    pub sources: usize,
    /// Name of the app being shown, e.g. "Spotify.exe".
    pub app: String,
}

pub enum Cmd {
    /// Switch to the next app that is playing something.
    Source,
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

fn app_id(s: &Session) -> String {
    s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()
}

/// The session the user picked (if it still exists), else Windows' current one. Also returns how
/// many sessions currently have something to show.
fn pick(selected: &Option<String>) -> (Option<Session>, usize) {
    let Some(mgr) = Manager::RequestAsync().ok().and_then(|o| o.join().ok()) else {
        return (None, 0);
    };
    let all: Vec<Session> = mgr
        .GetSessions()
        .map(|v| v.into_iter().collect())
        .unwrap_or_default();
    let count = all.iter().filter(|s| read(s).is_some()).count();
    let chosen = selected
        .as_ref()
        .and_then(|id| all.iter().find(|s| &app_id(s) == id).cloned())
        .or_else(|| mgr.GetCurrentSession().ok());
    (chosen, count)
}

/// App id of the next session (after `current`) that has something to show.
fn next_source(current: &str) -> Option<String> {
    let mgr = Manager::RequestAsync().ok()?.join().ok()?;
    let ids: Vec<String> = mgr
        .GetSessions()
        .ok()?
        .into_iter()
        .filter(|s| read(s).is_some())
        .map(|s| app_id(&s))
        .collect();
    if ids.len() < 2 {
        return None;
    }
    let pos = ids.iter().position(|i| i == current).unwrap_or(0);
    Some(ids[(pos + 1) % ids.len()].clone())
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
        sources: 1,
        app: app_id(s),
    })
}

fn worker(state: Arc<Mutex<Option<Now>>>, rx: Receiver<Cmd>, ctx: eframe::egui::Context) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut selected: Option<String> = None;
    loop {
        // Wait up to 1s for a command, otherwise just refresh.
        let cmd = rx.recv_timeout(Duration::from_millis(1000));
        if let Ok(Cmd::Source) = &cmd {
            let cur = selected
                .clone()
                .or_else(|| pick(&None).0.as_ref().map(app_id))
                .unwrap_or_default();
            if let Some(next) = next_source(&cur) {
                selected = Some(next);
            }
        }
        let (sess, count) = pick(&selected);
        if let (Ok(c), Some(s)) = (&cmd, &sess)
            && !matches!(c, Cmd::Source)
        {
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
                Cmd::Source => unreachable!(),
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
        let now = sess.as_ref().and_then(read).map(|mut n| {
            n.sources = count;
            n
        });
        if let Ok(mut g) = state.lock()
            && *g != now {
                *g = now;
                ctx.request_repaint();
            }
    }
}
