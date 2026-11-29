//! Slow or blocking system queries, run on their own thread so the UI thread never waits on them.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sysinfo::System;

use crate::{tasks, volume, workspaces};

/// Everything the bar shows that comes from a possibly-slow query.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub tasks: Vec<tasks::Task>,
    pub desks: workspaces::Desktops,
    pub desktop_up: bool,
    pub vol: Option<(u32, bool)>,
    pub cpu: f32,
    /// Average processor speed, MHz (0 if unknown).
    pub cpu_mhz: u64,
    pub used_gb: f64,
    pub total_gb: f64,
    /// Icons decoded this round that the UI has not uploaded yet: (window, rgba image).
    pub new_icons: Vec<(isize, Option<tasks::IconImg>)>,
}

pub struct Sampler {
    latest: Arc<Mutex<Snapshot>>,
    /// Bumped every time the worker finishes a round; the UI uses it to know it has news.
    pub generation: Arc<AtomicU64>,
    /// Ask for a refresh right now (after the user clicked something that changes the state).
    poke: Arc<AtomicBool>,
}

/// Keep icons where they are.
pub fn stable_order(prev: &[tasks::Task], fresh: Vec<tasks::Task>) -> Vec<tasks::Task> {
    let mut out: Vec<tasks::Task> = Vec::with_capacity(fresh.len());
    for p in prev {
        if let Some(f) = fresh.iter().find(|f| f.hwnd == p.hwnd) {
            out.push(f.clone());
        }
    }
    for f in fresh {
        if !out.iter().any(|o| o.hwnd == f.hwnd) {
            out.push(f);
        }
    }
    out
}

impl Sampler {
    pub fn start(ctx: eframe::egui::Context) -> Self {
        let latest = Arc::new(Mutex::new(Snapshot::default()));
        let generation = Arc::new(AtomicU64::new(0));
        let poke = Arc::new(AtomicBool::new(true));
        let (l2, g2, p2) = (latest.clone(), generation.clone(), poke.clone());
        std::thread::Builder::new()
            .name("cowbar-sampler".into())
            .spawn(move || run(l2, g2, p2, ctx))
            .ok();
        Self {
            latest,
            generation,
            poke,
        }
    }

    /// The newest snapshot.
    pub fn take(&self) -> Snapshot {
        let mut g = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        let out = g.clone();
        g.new_icons.clear();
        out
    }

    /// Refresh soon instead of waiting for the next tick.
    pub fn poke(&self) {
        self.poke.store(true, Ordering::SeqCst);
    }
}

fn run(
    latest: Arc<Mutex<Snapshot>>,
    generation: Arc<AtomicU64>,
    poke: Arc<AtomicBool>,
    ctx: eframe::egui::Context,
) {
    // The volume reader owns COM objects, so it must live and die on this thread.
    let mut vol = volume::Volume::new();
    let mut sys = System::new().ok();
    if let Some(s) = sys.as_mut() {
        s.refresh_cpu_usage();
        s.refresh_memory();
    }
    let mut prev_tasks: Vec<tasks::Task> = Vec::new();
    let mut icon_state: std::collections::HashMap<isize, (bool, Instant)> =
        std::collections::HashMap::new();
    let mut last_slow = Instant::now() - Duration::from_secs(10);
    let mut last_desktop_toggle_guard = Instant::now();
    let mut slow = (0.0_f32, 0.0_f64, 0.0_f64, None::<(u32, bool)>, 0_u64);

    loop {
        // 250 ms ticks, or immediately when poked.
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(250) && !poke.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
        }
        poke.store(false, Ordering::SeqCst);

        let fresh = tasks::list();
        let tasks_now = stable_order(&prev_tasks, fresh);

        // Icons: decode new windows' icons here (they send messages to other processes).
        icon_state.retain(|h, _| tasks_now.iter().any(|t| t.hwnd == *h));
        let mut new_icons = Vec::new();
        for t in &tasks_now {
            let need = match icon_state.get(&t.hwnd) {
                None => true,
                Some((false, at)) => at.elapsed() > Duration::from_secs(3),
                Some((true, _)) => false,
            };
            if need {
                let img = tasks::icon_for(t.hwnd);
                icon_state.insert(t.hwnd, (img.is_some(), Instant::now()));
                new_icons.push((t.hwnd, img));
            }
        }
        prev_tasks = tasks_now.clone();

        let desks = workspaces::read();
        let desktop_up = workspaces::desktop_shown();

        // Every two seconds: CPU, memory and the audio device.
        if last_slow.elapsed() > Duration::from_secs(2) {
            last_slow = Instant::now();
            if let Some(s) = sys.as_mut() {
                s.refresh_cpu_usage();
                s.refresh_cpu_frequency();
                let cpus = s.cpus();
                slow.4 = if cpus.is_empty() {
                    0
                } else {
                    cpus.iter().map(|c| c.frequency()).sum::<u64>() / cpus.len() as u64
                };
                s.refresh_memory();
                slow.0 = s.global_cpu_usage();
                slow.1 = s.used_memory() as f64 / 1e9;
                slow.2 = s.total_memory() as f64 / 1e9;
            }
            slow.3 = vol.read();
        }
        let _ = &mut last_desktop_toggle_guard;

        let changed;
        {
            let mut g = latest.lock().unwrap_or_else(|e| e.into_inner());
            // Nothing new: don't wake the UI (redrawing the bar 4 times a second costs CPU).
            changed = !new_icons.is_empty()
                || g.tasks != tasks_now
                || g.desks != desks
                || g.desktop_up != desktop_up
                || g.vol != slow.3
                || g.cpu != slow.0
                || g.cpu_mhz != slow.4
                || g.used_gb != slow.1;
            let mut keep_icons = std::mem::take(&mut g.new_icons);
            keep_icons.extend(new_icons);
            *g = Snapshot {
                tasks: tasks_now,
                desks,
                desktop_up,
                vol: slow.3,
                cpu: slow.0,
                cpu_mhz: slow.4,
                used_gb: slow.1,
                total_gb: slow.2,
                new_icons: keep_icons,
            };
        }
        if changed {
            generation.fetch_add(1, Ordering::SeqCst);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: isize, focused: bool) -> tasks::Task {
        tasks::Task {
            hwnd: h,
            title: format!("w{h}"),
            focused,
        }
    }

    fn ids(v: &[tasks::Task]) -> Vec<isize> {
        v.iter().map(|t| t.hwnd).collect()
    }

    #[test]
    fn existing_windows_keep_their_slot_when_windows_reshuffles() {
        let prev = vec![t(1, true), t(2, false), t(3, false)];
        let fresh = vec![t(3, true), t(1, false), t(2, false)];
        let out = stable_order(&prev, fresh);
        assert_eq!(ids(&out), vec![1, 2, 3]);
        assert!(
            out[2].focused && !out[0].focused,
            "only the highlight moves"
        );
    }

    #[test]
    fn closed_windows_drop_out_and_new_ones_go_on_the_end() {
        let prev = vec![t(1, false), t(2, false), t(3, false)];
        let fresh = vec![t(9, true), t(3, false), t(1, false)];
        assert_eq!(ids(&stable_order(&prev, fresh)), vec![1, 3, 9]);
    }

    #[test]
    fn starting_from_nothing_keeps_windows_own_order() {
        assert_eq!(
            ids(&stable_order(&[], vec![t(5, false), t(4, false)])),
            vec![5, 4]
        );
    }
}
