//! Network and battery: a background thread that pings once a second and reads the link,
//! Wi-Fi and battery state, and the popup with the details.
//!
//! "Interrupted" means pings stop coming back. Two well-known resolvers are pinged (the second
//! only when the first misses), so one of them having a bad moment doesn't count as a drop.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, FontId, Key, Modifiers, Sense, ViewportBuilder, ViewportId};
use windows::Win32::NetworkManagement::IpHelper::{
    GetBestInterface, GetIfEntry2, ICMP_ECHO_REPLY, IcmpCreateFile, IcmpSendEcho, MIB_IF_ROW2,
};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces,
    WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, wlan_interface_state_connected,
    wlan_intf_opcode_current_connection,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::Foundation::HANDLE;

use crate::appbar::{self, Mon};
use crate::theme::Palette;

/// 1.1.1.1 and 8.8.8.8 as IPv4 addresses in network byte order.
const TARGETS: [u32; 2] = [u32::from_le_bytes([1, 1, 1, 1]), u32::from_le_bytes([8, 8, 8, 8])];
/// Misses in a row before the connection counts as down.
const DOWN_AFTER: u32 = 2;
const HISTORY: usize = 60;
const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_WIFI: u32 = 71;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Link {
    #[default]
    Unknown,
    /// No adapter with a route out at all (cable out, Wi-Fi off or not joined).
    Offline,
    Ethernet,
    Wifi,
    Other,
}

#[derive(Clone)]
pub struct Outage {
    pub at: chrono::DateTime<chrono::Local>,
    /// None while it is still down.
    pub lasted: Option<Duration>,
}

#[derive(Clone, Default)]
pub struct Battery {
    pub pct: u8,
    pub charging: bool,
    pub plugged: bool,
    /// Time left on battery, when Windows knows it.
    pub left: Option<Duration>,
}

#[derive(Clone, Default)]
pub struct NetState {
    pub link: Link,
    pub adapter: String,
    pub ssid: Option<String>,
    /// Wi-Fi signal quality, 0-100.
    pub signal: Option<u32>,
    pub link_mbps: u64,
    /// Last ping in ms; None when the last ping got no answer.
    pub ping: Option<u32>,
    /// Last minute of pings: Some(ms) or None for a miss.
    pub history: VecDeque<Option<u32>>,
    /// Internet unreachable right now (several misses in a row, or offline).
    pub down: bool,
    pub drops: VecDeque<Outage>,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub battery: Option<Battery>,
}

impl NetState {
    pub fn loss_pct(&self) -> f32 {
        if self.history.is_empty() {
            return 0.0;
        }
        let miss = self.history.iter().filter(|p| p.is_none()).count();
        miss as f32 * 100.0 / self.history.len() as f32
    }

    pub fn avg_ping(&self) -> Option<u32> {
        let ok: Vec<u32> = self.history.iter().flatten().copied().collect();
        (!ok.is_empty()).then(|| ok.iter().sum::<u32>() / ok.len() as u32)
    }

    /// Something is off but it isn't down: missed pings lately, or a slow line.
    pub fn shaky(&self) -> bool {
        let recent = self.history.iter().rev().take(30);
        let mut missed = false;
        let mut slow = 0;
        for p in recent {
            match p {
                None => missed = true,
                Some(ms) if *ms > 150 => slow += 1,
                _ => {}
            }
        }
        missed || slow >= 3
    }
}

fn wstr(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

fn ping(icmp: HANDLE, dest: u32) -> Option<u32> {
    let data = *b"cowbar";
    let mut reply = [0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + 64];
    let n = unsafe {
        IcmpSendEcho(
            icmp,
            dest,
            data.as_ptr() as *const c_void,
            data.len() as u16,
            None,
            reply.as_mut_ptr() as *mut c_void,
            reply.len() as u32,
            900,
        )
    };
    if n == 0 {
        return None;
    }
    let r = unsafe { (reply.as_ptr() as *const ICMP_ECHO_REPLY).read_unaligned() };
    (r.Status == 0).then_some(r.RoundTripTime)
}

/// The adapter Windows would use to reach the internet: type, name, speed, byte counters.
fn route() -> Option<(Link, String, u64, u64, u64)> {
    unsafe {
        let mut idx = 0u32;
        if GetBestInterface(TARGETS[0], &mut idx) != 0 {
            return None;
        }
        let mut row = MIB_IF_ROW2 {
            InterfaceIndex: idx,
            ..Default::default()
        };
        GetIfEntry2(&mut row).ok().ok()?;
        let link = match row.Type {
            IF_TYPE_ETHERNET => Link::Ethernet,
            IF_TYPE_WIFI => Link::Wifi,
            _ => Link::Other,
        };
        Some((
            link,
            wstr(&row.Alias),
            row.ReceiveLinkSpeed / 1_000_000,
            row.InOctets,
            row.OutOctets,
        ))
    }
}

/// (SSID, signal 0-100) of the connected Wi-Fi network. The SSID can be withheld by Windows
/// when location access is off; the signal is still there.
fn wifi() -> Option<(Option<String>, u32)> {
    unsafe {
        let mut ver = 0u32;
        let mut h = HANDLE::default();
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
            return None;
        }
        let mut out = None;
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
            let n = (*list).dwNumberOfItems as usize;
            let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
            for it in items {
                if it.isState != wlan_interface_state_connected {
                    continue;
                }
                let mut size = 0u32;
                let mut data: *mut c_void = std::ptr::null_mut();
                if WlanQueryInterface(
                    h,
                    &it.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    None,
                    &mut size,
                    &mut data,
                    None,
                ) == 0
                    && !data.is_null()
                {
                    let a = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                    let ss = &a.wlanAssociationAttributes.dot11Ssid;
                    let len = (ss.uSSIDLength as usize).min(32);
                    let ssid = String::from_utf8_lossy(&ss.ucSSID[..len]).into_owned();
                    let ssid = if ssid.is_empty() {
                        let p = wstr(&a.strProfileName);
                        (!p.is_empty()).then_some(p)
                    } else {
                        Some(ssid)
                    };
                    out = Some((ssid, a.wlanAssociationAttributes.wlanSignalQuality));
                    WlanFreeMemory(data);
                    break;
                }
            }
            WlanFreeMemory(list as *const c_void);
        }
        WlanCloseHandle(h, None);
        out
    }
}

fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    // 128: no system battery. 255: unknown.
    if s.BatteryFlag == 128 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some(Battery {
        pct: s.BatteryLifePercent,
        charging: s.BatteryFlag & 8 != 0,
        plugged: s.ACLineStatus == 1,
        left: (s.BatteryLifeTime != u32::MAX).then(|| Duration::from_secs(s.BatteryLifeTime as u64)),
    })
}

pub struct Net {
    state: Arc<Mutex<NetState>>,
}

impl Net {
    pub fn start(ctx: egui::Context) -> Self {
        let state = Arc::new(Mutex::new(NetState::default()));
        let st = state.clone();
        std::thread::spawn(move || {
            let icmp = unsafe { IcmpCreateFile() }.unwrap_or_default();
            let mut misses = 0u32;
            let mut last_bytes: Option<(Instant, u64, u64)> = None;
            let mut down_since: Option<Instant> = None;
            loop {
                let tick = Instant::now();
                let r = route();
                let p = if r.is_some() && !icmp.is_invalid() {
                    ping(icmp, TARGETS[0]).or_else(|| ping(icmp, TARGETS[1]))
                } else {
                    None
                };
                let w = match r {
                    Some((Link::Wifi, ..)) => wifi(),
                    _ => None,
                };
                let bat = battery();
                misses = if p.is_some() { 0 } else { misses + 1 };
                let down = r.is_none() || misses >= DOWN_AFTER;

                if let Ok(mut s) = st.lock() {
                    match &r {
                        Some((link, name, mbps, rx, tx)) => {
                            s.link = *link;
                            s.adapter = name.clone();
                            s.link_mbps = *mbps;
                            if let Some((t, prx, ptx)) = last_bytes {
                                let dt = t.elapsed().as_secs_f64().max(0.001);
                                s.rx_bps = rx.saturating_sub(prx) as f64 / dt;
                                s.tx_bps = tx.saturating_sub(ptx) as f64 / dt;
                            }
                            last_bytes = Some((Instant::now(), *rx, *tx));
                        }
                        None => {
                            s.link = Link::Offline;
                            s.adapter.clear();
                            s.link_mbps = 0;
                            s.rx_bps = 0.0;
                            s.tx_bps = 0.0;
                            last_bytes = None;
                        }
                    }
                    s.ssid = w.as_ref().and_then(|(n, _)| n.clone());
                    s.signal = w.map(|(_, q)| q);
                    s.ping = p;
                    s.history.push_back(p);
                    while s.history.len() > HISTORY {
                        s.history.pop_front();
                    }
                    // Drop log: open an entry when it goes down, close it when it comes back.
                    if down && !s.down {
                        down_since = Some(Instant::now());
                        s.drops.push_back(Outage {
                            at: chrono::Local::now(),
                            lasted: None,
                        });
                        while s.drops.len() > 10 {
                            s.drops.pop_front();
                        }
                    } else if !down
                        && s.down
                        && let (Some(since), Some(last)) = (down_since.take(), s.drops.back_mut())
                    {
                        last.lasted = Some(since.elapsed());
                    }
                    s.down = down;
                    s.battery = bat;
                }
                ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(1).saturating_sub(tick.elapsed()));
            }
        });
        Self { state }
    }

    pub fn get(&self) -> NetState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

/// What the bar pill says, and how worried it should look (0 fine, 1 shaky, 2 down).
pub fn summary(s: &NetState) -> (String, u8) {
    let kind = match s.link {
        Link::Unknown => return ("NET ...".into(), 0),
        Link::Offline => return ("NET offline".into(), 2),
        Link::Ethernet => "ETH".to_string(),
        Link::Wifi => match s.signal {
            Some(q) => format!("WIFI {q:>3}%"),
            None => "WIFI".into(),
        },
        Link::Other => "NET".into(),
    };
    if s.down {
        return (format!("{kind} no internet"), 2);
    }
    // Fixed width (monospace), so the pill keeps its size as the ping changes.
    let ping = match s.ping {
        Some(p) => format!(" {:>3}ms", p.min(999)),
        None => "   --".into(),
    };
    (format!("{kind}{ping}"), s.shaky() as u8)
}

fn rate(bps: f64) -> String {
    let bits = bps * 8.0;
    if bits >= 1e9 {
        format!("{:.1} Gb/s", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1} Mb/s", bits / 1e6)
    } else {
        format!("{:.0} kb/s", bits / 1e3)
    }
}

fn dur(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{}s", s.max(1))
    }
}

pub fn battery_text(b: &Battery) -> String {
    let mark = if b.charging {
        "+"
    } else if b.plugged {
        "="
    } else {
        ""
    };
    format!("BAT {:>3}%{mark}", b.pct)
}

pub fn battery_tip(b: &Battery) -> String {
    if b.charging {
        "charging".into()
    } else if b.plugged {
        "plugged in".into()
    } else if let Some(l) = b.left {
        format!("{} left", dur(l))
    } else {
        "on battery".into()
    }
}

// ---------------------------------------------------------------------------------------------
// The popup
// ---------------------------------------------------------------------------------------------

const TITLE: &str = "cowbar-network";
const WIDTH: f32 = 320.0;

#[derive(Default)]
pub struct NetPopup {
    pub open: bool,
    right_px: i32,
    y_px: i32,
    mon: Mon,
    seen_focus: bool,
    serial: u64,
}

fn open(target: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("cmd.exe")
        .args(["/c", "start", "", target])
        .creation_flags(0x0800_0000)
        .spawn();
}

impl NetPopup {
    pub fn toggle_at(&mut self, right_px: i32, y_px: i32, mon: Mon) {
        if self.open {
            self.open = false;
            return;
        }
        self.open = true;
        self.right_px = right_px;
        self.y_px = y_px;
        self.mon = mon;
        self.seen_focus = false;
        self.serial += 1;
    }

    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, s: &NetState) {
        if !self.open {
            return;
        }
        // Rows: header, details, graph, drops, buttons.
        let mut lines: Vec<(String, String)> = Vec::new();
        match s.link {
            Link::Offline => lines.push(("status".into(), "no network connection".into())),
            _ => {
                if !s.adapter.is_empty() {
                    lines.push(("adapter".into(), s.adapter.clone()));
                }
                if s.link == Link::Wifi {
                    lines.push((
                        "network".into(),
                        s.ssid.clone().unwrap_or_else(|| "(name hidden by Windows)".into()),
                    ));
                    if let Some(q) = s.signal {
                        lines.push(("signal".into(), format!("{q}%")));
                    }
                }
                if s.link_mbps > 0 {
                    lines.push(("link".into(), format!("{} Mb/s", s.link_mbps)));
                }
                lines.push((
                    "ping".into(),
                    match (s.ping, s.avg_ping()) {
                        (Some(p), Some(a)) => format!("{p} ms  (avg {a} ms)"),
                        (None, Some(a)) => format!("no reply  (avg {a} ms)"),
                        _ => "no reply".into(),
                    },
                ));
                lines.push(("loss".into(), format!("{:.0}% over the last minute", s.loss_pct())));
                lines.push((
                    "traffic".into(),
                    format!("down {}  up {}", rate(s.rx_bps), rate(s.tx_bps)),
                ));
            }
        }
        let drops: Vec<String> = s
            .drops
            .iter()
            .rev()
            .take(5)
            .map(|d| {
                let t = d.at.format("%H:%M:%S");
                match d.lasted {
                    Some(l) => format!("{t}  dropped for {}", dur(l)),
                    None => format!("{t}  down now"),
                }
            })
            .collect();
        let row_h = 18.0;
        let height = 40.0
            + lines.len() as f32 * row_h
            + 48.0
            + 22.0
            + drops.len().max(1) as f32 * row_h
            + 40.0;

        let sc = self.mon.scale;
        let x_px = self.right_px - (WIDTH * sc).round() as i32;
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(true)
            .with_position(egui::pos2(x_px as f32 / sc, self.y_px as f32 / sc))
            .with_inner_size([WIDTH, height]);
        let id = ViewportId::from_hash_of(("cowbar-network", self.serial));
        appbar::place_popup(TITLE, self.mon, x_px, self.y_px, WIDTH, height);
        let mut close = false;
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            let rect = ui.max_rect();
            let p = ui.painter().clone();
            p.rect_filled(rect, 0.0, pal.base);
            p.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0, pal.surface1),
                egui::StrokeKind::Inside,
            );
            match ui.input(|i| i.viewport().focused) {
                Some(true) => self.seen_focus = true,
                Some(false) if self.seen_focus => close = true,
                _ => {}
            }
            if ui.input(|i| i.viewport().close_requested())
                || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                close = true;
            }

            let (head, level) = summary(s);
            let col = [pal.teal, pal.yellow, pal.red][level as usize];
            let mut y = rect.top() + 12.0;
            let x = rect.left() + 14.0;
            p.text(egui::pos2(x, y), Align2::LEFT_TOP, &head, FontId::monospace(14.0), col);
            let state = ["stable", "unstable", "interrupted"][level as usize];
            p.text(
                egui::pos2(rect.right() - 14.0, y),
                Align2::RIGHT_TOP,
                state,
                FontId::monospace(12.0),
                col,
            );
            y += 28.0;
            for (k, v) in &lines {
                p.text(egui::pos2(x, y), Align2::LEFT_TOP, k, FontId::monospace(12.0), pal.subtext);
                p.text(
                    egui::pos2(x + 70.0, y),
                    Align2::LEFT_TOP,
                    v,
                    FontId::monospace(12.0),
                    pal.text,
                );
                y += row_h;
            }

            // Ping graph: one bar per second, misses in red.
            y += 6.0;
            let g = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(WIDTH - 28.0, 34.0));
            p.rect_filled(g, 3.0, pal.surface0);
            let bw = g.width() / HISTORY as f32;
            let top = s.history.iter().flatten().copied().max().unwrap_or(50).max(50) as f32;
            let start = HISTORY - s.history.len();
            for (i, v) in s.history.iter().enumerate() {
                let bx = g.left() + (start + i) as f32 * bw;
                let (h, c) = match v {
                    Some(ms) => ((*ms as f32 / top).clamp(0.06, 1.0) * (g.height() - 4.0), {
                        if *ms > 150 { pal.yellow } else { pal.teal }
                    }),
                    None => (g.height() - 4.0, pal.red),
                };
                p.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(bx + 0.5, g.bottom() - 2.0 - h),
                        egui::pos2(bx + bw - 0.5, g.bottom() - 2.0),
                    ),
                    0.0,
                    c,
                );
            }
            y = g.bottom() + 10.0;

            p.text(
                egui::pos2(x, y),
                Align2::LEFT_TOP,
                "recent drops",
                FontId::monospace(12.0),
                pal.subtext,
            );
            y += 20.0;
            if drops.is_empty() {
                p.text(egui::pos2(x, y), Align2::LEFT_TOP, "none", FontId::monospace(12.0), pal.text);
                y += row_h;
            }
            for d in &drops {
                p.text(egui::pos2(x, y), Align2::LEFT_TOP, d, FontId::monospace(12.0), pal.text);
                y += row_h;
            }

            // Buttons.
            y += 6.0;
            let bw = (WIDTH - 28.0 - 8.0) / 2.0;
            for (n, (label, target)) in [
                ("Wi-Fi networks", "ms-availablenetworks:"),
                ("Network settings", "ms-settings:network"),
            ]
            .iter()
            .enumerate()
            {
                let b = egui::Rect::from_min_size(
                    egui::pos2(x + n as f32 * (bw + 8.0), y),
                    egui::vec2(bw, 24.0),
                );
                let r = ui.interact(b, ui.scope_id().with(("netbtn", n)), Sense::click());
                p.rect_filled(b, 3.0, if r.hovered() { pal.surface1 } else { pal.surface0 });
                p.text(b.center(), Align2::CENTER_CENTER, *label, FontId::monospace(12.0), pal.text);
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open(target);
                    close = true;
                }
            }
        });
        if close {
            self.open = false;
        }
    }
}
