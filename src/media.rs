//! Now-playing via Windows' system media transport controls (Spotify, browsers, etc).
//!
//! Each bar (one per monitor) shows its own player. By default the main monitor's bar follows
//! Windows' current media session, and every other bar shows a *different* app that has media
//! (say, music on the main screen and a YouTube stream on the second), falling back to the
//! same one when only one app is playing. Clicking a bar's title switches that bar to the next
//! app; its buttons control the app it shows.
use std::sync::atomic::{AtomicUsize, Ordering};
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
    /// Switch this bar to the next app that is playing something.
    Source,
    Toggle,
    Next,
    Prev,
}

pub struct Media {
    /// What each bar shows, by bar index (0 = the main monitor).
    state: Arc<Mutex<Vec<Option<Now>>>>,
    /// How many bars there are, kept up to date by the UI.
    bars: Arc<AtomicUsize>,
    tx: Sender<(usize, Cmd)>,
}

impl Media {
    pub fn start(ctx: eframe::egui::Context) -> Self {
        let state = Arc::new(Mutex::new(Vec::new()));
        let bars = Arc::new(AtomicUsize::new(1));
        let (tx, rx) = channel();
        let (st, b) = (state.clone(), bars.clone());
        std::thread::spawn(move || worker(st, b, rx, ctx));
        Self { state, bars, tx }
    }

    /// Tell the worker how many bars (monitors) there are.
    pub fn set_bars(&self, n: usize) {
        if self.bars.swap(n.max(1), Ordering::Relaxed) != n.max(1) {
            // Wake the worker so new bars get their player straight away.
            let _ = self.tx.send((usize::MAX, Cmd::Source));
        }
    }

    /// What bar `bar` shows.
    pub fn now(&self, bar: usize) -> Option<Now> {
        self.state
            .lock()
            .ok()
            .and_then(|g| g.get(bar).cloned().flatten())
    }

    /// A command for the player bar `bar` shows.
    pub fn send(&self, bar: usize, c: Cmd) {
        let _ = self.tx.send((bar, c));
    }
}

/// The app the volume keys control (see `appvol`): one that is playing, preferring what the main
/// bar shows, else what the main bar shows even if paused. None = no media app at all.
pub static VOLUME_APP: Mutex<Option<String>> = Mutex::new(None);

/// Index into `apps` (app id, playing) of the volume keys' target; `main` is the main bar's.
fn volume_target(apps: &[(&str, bool)], main: Option<usize>) -> Option<usize> {
    main.filter(|&i| apps.get(i).is_some_and(|a| a.1))
        .or_else(|| apps.iter().position(|a| a.1))
        .or(main)
}

fn app_id(s: &Session) -> String {
    s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()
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

/// Every session with something to show, plus Windows' current session's app id.
fn sessions() -> (Vec<(Session, Now)>, Option<String>) {
    let Some(mgr) = Manager::RequestAsync().ok().and_then(|o| o.join().ok()) else {
        return (Vec::new(), None);
    };
    let all: Vec<(Session, Now)> = mgr
        .GetSessions()
        .map(|v| v.into_iter().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| read(&s).map(|n| (s, n)))
        .collect();
    let current = mgr.GetCurrentSession().ok().map(|s| app_id(&s));
    (all, current)
}

/// Which session (index into `all`) each bar shows. `picked[b]` is the app a user chose for bar
/// `b` by clicking its title, if it's still around.
fn assign(apps: &[&str], current: Option<&str>, picked: &[Option<&str>], bars: usize) -> Vec<Option<usize>> {
    let find = |id: &str| apps.iter().position(|a| *a == id);
    let mut out: Vec<Option<usize>> = Vec::with_capacity(bars);
    for b in 0..bars {
        let chosen = picked.get(b).copied().flatten().and_then(find);
        let pick = chosen.or_else(|| {
            if b == 0 {
                current.and_then(find).or((!apps.is_empty()).then_some(0))
            } else {
                // Something other than what the main bar shows, else the same.
                let main = out.first().copied().flatten();
                (0..apps.len()).find(|&i| Some(i) != main).or(main)
            }
        });
        out.push(pick);
    }
    out
}

fn worker(
    state: Arc<Mutex<Vec<Option<Now>>>>,
    bars: Arc<AtomicUsize>,
    rx: Receiver<(usize, Cmd)>,
    ctx: eframe::egui::Context,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut picked: Vec<Option<String>> = Vec::new();
    loop {
        // Wait up to 1s for a command, otherwise just refresh.
        let cmd = rx.recv_timeout(Duration::from_millis(1000)).ok();
        let n = bars.load(Ordering::Relaxed).max(1);
        picked.resize(n, None);
        let (all, current) = sessions();
        let apps: Vec<&str> = all.iter().map(|(_, n)| n.app.as_str()).collect();
        let picks: Vec<Option<&str>> = picked.iter().map(|p| p.as_deref()).collect();
        let mut shown = assign(&apps, current.as_deref(), &picks, n);
        drop(picks);
        let playing: Vec<(&str, bool)> =
            all.iter().map(|(_, n)| (n.app.as_str(), n.playing)).collect();
        let target = volume_target(&playing, shown.first().copied().flatten())
            .map(|i| all[i].1.app.clone());
        if let Ok(mut g) = VOLUME_APP.lock() {
            *g = target;
        }

        if let Some((bar, c)) = cmd
            && bar < n
        {
            match c {
                Cmd::Source => {
                    // The next app after the one this bar shows.
                    if all.len() > 1 {
                        let next = shown[bar].map_or(0, |i| (i + 1) % all.len());
                        picked[bar] = Some(all[next].1.app.clone());
                        shown[bar] = Some(next);
                    }
                }
                c => {
                    if let Some((s, now)) = shown[bar].and_then(|i| all.get(i)) {
                        // The state BEFORE the toggle: fast players would otherwise make us
                        // mistake the new state for the old one.
                        let before = matches!(c, Cmd::Toggle).then_some(now.playing);
                        let _ = match c {
                            Cmd::Toggle => s.TryTogglePlayPauseAsync().and_then(|o| o.join()),
                            Cmd::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
                            Cmd::Prev => s.TrySkipPreviousAsync().and_then(|o| o.join()),
                            Cmd::Source => unreachable!(),
                        };
                        if let Some(before) = before {
                            // Players report the new status late: flip the icon now on every
                            // bar showing this app, then wait (up to ~2s) for the real state.
                            if let Ok(mut g) = state.lock() {
                                for n in g.iter_mut().flatten() {
                                    if n.app == now.app {
                                        n.playing = !before;
                                    }
                                }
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
                }
            }
        }

        // Fresh reads after any command.
        let count = all.len();
        let fresh: Vec<Option<Now>> = shown
            .iter()
            .map(|i| {
                i.and_then(|i| all.get(i))
                    .and_then(|(s, _)| read(s))
                    .map(|mut n| {
                        n.sources = count;
                        n
                    })
            })
            .collect();
        if let Ok(mut g) = state.lock()
            && *g != fresh
        {
            *g = fresh;
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids_assign(apps: &[&str], current: Option<&str>, picked: &[Option<&str>], bars: usize) -> Vec<Option<usize>> {
        assign(apps, current, picked, bars)
    }

    #[test]
    fn second_monitor_shows_a_different_app_by_default() {
        let apps = ["Spotify.exe", "Chrome"];
        assert_eq!(ids_assign(&apps, Some("Spotify.exe"), &[], 2), vec![Some(0), Some(1)]);
        assert_eq!(ids_assign(&apps, Some("Chrome"), &[], 2), vec![Some(1), Some(0)]);
    }

    #[test]
    fn the_volume_keys_follow_what_is_playing() {
        let apps = [("Spotify.exe", false), ("Chrome", true)];
        // The main bar shows paused Spotify, but Chrome is the one playing.
        assert_eq!(volume_target(&apps, Some(0)), Some(1));
        // Both playing: what the main bar shows wins.
        let both = [("Spotify.exe", true), ("Chrome", true)];
        assert_eq!(volume_target(&both, Some(0)), Some(0));
        // Nothing playing: what the main bar shows.
        let none = [("Spotify.exe", false)];
        assert_eq!(volume_target(&none, Some(0)), Some(0));
        assert_eq!(volume_target(&[], None), None);
    }

    #[test]
    fn one_app_shows_on_every_monitor() {
        assert_eq!(ids_assign(&["Spotify.exe"], Some("Spotify.exe"), &[], 2), vec![Some(0), Some(0)]);
        assert_eq!(ids_assign(&[], None, &[], 2), vec![None, None]);
    }

    #[test]
    fn a_picked_app_sticks_to_its_monitor() {
        let apps = ["Spotify.exe", "Chrome", "VLC"];
        assert_eq!(
            ids_assign(&apps, Some("Spotify.exe"), &[None, Some("VLC")], 2),
            vec![Some(0), Some(2)]
        );
        // A picked app that went away falls back to the default.
        assert_eq!(
            ids_assign(&apps, Some("Spotify.exe"), &[Some("gone"), None], 2),
            vec![Some(0), Some(1)]
        );
    }
}
