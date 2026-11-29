//! Script modules: each `[custom.<name>]` in the config runs a command on an interval and shows its
//! output as a pill.
use std::collections::BTreeMap;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::config::{self, Custom};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUT: u64 = 64 * 1024;

#[derive(Clone, Default, PartialEq)]
pub struct Output {
    pub text: String,
    pub tooltip: String,
    pub color: Option<String>,
    pub error: bool,
}

struct Worker {
    cfg: Custom,
    out: Arc<Mutex<Option<Output>>>,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Scripts {
    workers: BTreeMap<String, Worker>,
}

impl Scripts {
    /// Sync the running workers with the config: stop removed/edited ones, start new ones.
    pub fn apply(&mut self, customs: &BTreeMap<String, Custom>, ctx: &eframe::egui::Context) {
        self.workers.retain(|name, w| {
            let keep = customs.get(name).is_some_and(|c| *c == w.cfg);
            if !keep {
                w.stop.store(true, Ordering::SeqCst);
            }
            keep
        });
        for (name, c) in customs {
            if !c.enabled || c.exec.trim().is_empty() || self.workers.contains_key(name) {
                continue;
            }
            let out = Arc::new(Mutex::new(None));
            let stop = Arc::new(AtomicBool::new(false));
            let (cfg, o2, s2, ctx2) = (c.clone(), out.clone(), stop.clone(), ctx.clone());
            std::thread::spawn(move || run_loop(cfg, o2, s2, ctx2));
            self.workers.insert(
                name.clone(),
                Worker {
                    cfg: c.clone(),
                    out,
                    stop,
                },
            );
        }
    }

    /// (name, config, latest output) for every module that has something to show.
    pub fn items(&self) -> Vec<(String, Custom, Output)> {
        self.workers
            .iter()
            .filter_map(|(n, w)| {
                let o = w.out.lock().ok()?.clone()?;
                if o.text.is_empty() {
                    None
                } else {
                    Some((n.clone(), w.cfg.clone(), o))
                }
            })
            .collect()
    }
}

/// Run a command line through cmd.exe without opening a console window.
fn shell(cmdline: &str) -> Command {
    let mut c = Command::new("cmd");
    // /S strips the outer quotes, so the command line reaches cmd untouched.
    c.raw_arg("/D /S /C").raw_arg(format!("\"{cmdline}\""));
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Fire-and-forget (used for `on_click`).
pub fn fire(cmdline: &str) {
    let _ = shell(cmdline)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn run_loop(
    cfg: Custom,
    out: Arc<Mutex<Option<Output>>>,
    stop: Arc<AtomicBool>,
    ctx: eframe::egui::Context,
) {
    let every = config::parse_interval(&cfg.interval).unwrap_or(Duration::from_secs(30));
    while !stop.load(Ordering::SeqCst) {
        let res = run_once(&cfg.exec);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if let Ok(mut g) = out.lock()
            && g.as_ref() != Some(&res) {
                *g = Some(res);
                ctx.request_repaint();
            }
        let t0 = Instant::now();
        while t0.elapsed() < every && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn failure(text: &str, tip: String) -> Output {
    Output {
        text: text.into(),
        tooltip: tip,
        color: Some("red".into()),
        error: true,
    }
}

fn read_all<R: Read>(r: Option<R>) -> String {
    let mut buf = Vec::new();
    if let Some(r) = r {
        let _ = r.take(MAX_OUT).read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn run_once(exec: &str) -> Output {
    let mut child = match shell(exec)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return failure("can't start", e.to_string()),
    };
    let so = child.stdout.take();
    let se = child.stderr.take();
    let t_out = std::thread::spawn(move || read_all(so));
    let t_err = std::thread::spawn(move || read_all(se));

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                return failure("timeout", format!("no result after {}s", TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return failure("error", e.to_string()),
        }
    };
    let stdout = t_out.join().unwrap_or_default();
    let stderr = t_err.join().unwrap_or_default();
    if !status.success() {
        let msg = stderr.trim();
        let tip = if msg.is_empty() {
            format!("exit code {}", status.code().unwrap_or(-1))
        } else {
            msg.to_string()
        };
        return failure("err", tip);
    }
    parse(&stdout)
}

fn parse(stdout: &str) -> Output {
    #[derive(Deserialize)]
    struct J {
        #[serde(default)]
        text: String,
        #[serde(default)]
        tooltip: String,
        #[serde(default)]
        color: Option<String>,
    }
    let t = stdout.trim();
    if t.starts_with('{')
        && let Ok(j) = serde_json::from_str::<J>(t) {
            return Output {
                text: j.text.trim().to_string(),
                tooltip: j.tooltip,
                color: j.color,
                error: false,
            };
        }
    let mut lines = t.lines();
    let text = lines.next().unwrap_or("").trim().to_string();
    let tooltip = lines.collect::<Vec<_>>().join("\n");
    Output {
        text,
        tooltip,
        color: None,
        error: false,
    }
}
