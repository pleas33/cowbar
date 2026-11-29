//! Reminders, kept in %APPDATA%\cowbar\reminders.toml, plus read-only events from calendar links
//! (the "secret iCal address" Google, iCloud and Outlook give out) listed under [calendar].
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

/// When an all-day reminder goes off.
const ALL_DAY_AT: (u32, u32) = (9, 0);
/// How often calendar links are fetched again.
const CALENDAR_EVERY: Duration = Duration::from_secs(15 * 60);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Repeat {
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Never => Repeat::Daily,
            Repeat::Daily => Repeat::Weekly,
            Repeat::Weekly => Repeat::Monthly,
            Repeat::Monthly => Repeat::Yearly,
            Repeat::Yearly => Repeat::Never,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Repeat::Never => "once",
            Repeat::Daily => "daily",
            Repeat::Weekly => "weekly",
            Repeat::Monthly => "monthly",
            Repeat::Yearly => "yearly",
        }
    }
}

/// One reminder as stored. Dates and times are plain text so the file is easy to edit by hand.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Reminder {
    /// "2026-11-29"
    pub date: String,
    /// "15:30", or "" for all day.
    #[serde(default)]
    pub time: String,
    pub text: String,
    #[serde(default)]
    pub repeat: Repeat,
    /// The last occurrence already shown, "2026-11-29 15:30".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub seen: String,
    /// Snoozed until, "2026-11-29 15:40".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub snooze: String,
}

const DT: &str = "%Y-%m-%d %H:%M";

fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// "15:30", "15.30", "3:30pm", "3:30 PM", "9am", "15".
pub fn parse_time(s: &str) -> Option<NaiveTime> {
    let s = s.trim().to_lowercase();
    let (body, pm) = if let Some(b) = s.strip_suffix("pm") {
        (b.trim(), Some(true))
    } else if let Some(b) = s.strip_suffix("am") {
        (b.trim(), Some(false))
    } else {
        (s.as_str(), None)
    };
    let (h, m) = match body.split_once([':', '.']) {
        Some((h, m)) => (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?),
        None => (body.parse::<u32>().ok()?, 0),
    };
    let h = match pm {
        Some(pm) if (1..=12).contains(&h) => h % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

fn parse_dt(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s.trim(), DT).ok()
}

impl Reminder {
    pub fn start(&self) -> Option<NaiveDate> {
        parse_date(&self.date)
    }

    pub fn at(&self) -> Option<NaiveTime> {
        parse_time(&self.time)
    }

    fn fire_time(&self) -> NaiveTime {
        self.at()
            .unwrap_or_else(|| NaiveTime::from_hms_opt(ALL_DAY_AT.0, ALL_DAY_AT.1, 0).unwrap())
    }

    /// Does it happen on `day`?
    pub fn occurs_on(&self, day: NaiveDate) -> bool {
        let Some(start) = self.start() else { return false };
        if day < start {
            return false;
        }
        match self.repeat {
            Repeat::Never => day == start,
            Repeat::Daily => true,
            Repeat::Weekly => day.weekday() == start.weekday(),
            Repeat::Monthly => day.day() == start.day(),
            Repeat::Yearly => day.day() == start.day() && day.month() == start.month(),
        }
    }

    /// The occurrence that should be showing at `now`, if any: due, not shown yet, and (for
    /// repeating ones) from the last day, so a week away doesn't bring up a pile of old ones.
    /// A snooze that ran out counts too.
    pub fn due(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        if let Some(s) = parse_dt(&self.snooze) {
            return (s <= now).then_some(s);
        }
        let seen = parse_dt(&self.seen);
        let candidates: Vec<NaiveDate> = match self.repeat {
            Repeat::Never => self.start().into_iter().collect(),
            _ => vec![now.date(), now.date() - chrono::Days::new(1)],
        };
        candidates
            .into_iter()
            .filter(|d| self.occurs_on(*d))
            .map(|d| d.and_time(self.fire_time()))
            .filter(|occ| *occ <= now && seen.is_none_or(|s| *occ > s))
            .filter(|occ| self.repeat == Repeat::Never || now - *occ <= chrono::TimeDelta::hours(24))
            .max()
    }
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default, rename = "reminder")]
    reminders: Vec<Reminder>,
}

/// An event from a calendar link.
#[derive(Clone, PartialEq, Debug)]
pub struct Event {
    pub date: NaiveDate,
    pub time: Option<NaiveTime>,
    pub text: String,
    /// Which calendar link it came from (index into the links).
    pub source: usize,
}

/// How a calendar link is doing, for the "linked calendars" page.
#[derive(Clone, PartialEq, Debug)]
pub struct LinkStatus {
    pub url: String,
    /// The calendar's own name, with the service it's from: "Work (Google)".
    pub name: String,
    pub events: usize,
    pub loading: bool,
    pub error: Option<String>,
}

/// A pasted link made ready to download: trimmed, quotes dropped, webcal:// -> https://.
pub fn normalize_link(s: &str) -> String {
    let s = s.trim().trim_matches(|c| c == '"' || c == '\'' || c == '<' || c == '>').trim();
    match s.strip_prefix("webcal://") {
        Some(rest) => format!("https://{rest}"),
        None => s.to_string(),
    }
}

/// What's wrong with a pasted link before even trying it, in words a user can act on.
pub fn link_problem(s: &str) -> Option<String> {
    let l = normalize_link(s).to_lowercase();
    if l.is_empty() {
        return Some("paste a calendar link first".into());
    }
    if !(l.starts_with("https://") || l.starts_with("http://")) {
        return Some("that's not a link: it should start with https:// or webcal://".into());
    }
    if l.contains("calendar.google.com") && !l.contains("/ical/") {
        return Some("that's Google's web link: copy \"Secret address in iCal format\" instead".into());
    }
    if l.contains("icloud.com") && !l.contains("/published/") {
        return Some("that's an iCloud web link: use Public Calendar > Share Link on the iPhone".into());
    }
    None
}

fn service(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or(url);
    if host.contains("google") {
        "Google".into()
    } else if host.contains("icloud") {
        "iCloud".into()
    } else if host.contains("outlook") || host.contains("office365") || host.contains("live.com") {
        "Outlook".into()
    } else {
        host.trim_start_matches("www.").to_string()
    }
}

/// The calendar's own name from an .ics file.
fn ics_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("X-WR-CALNAME:"))
        .map(|n| unescape(n.trim()))
        .filter(|n| !n.is_empty())
}

/// Download and read one calendar link.
fn load_link(url: &str, source: usize) -> (LinkStatus, Vec<Event>) {
    let svc = service(url);
    let mut st = LinkStatus { url: url.to_string(), name: format!("{svc} calendar"), events: 0, loading: false, error: None };
    let Some(body) = crate::update::curl(&[&normalize_link(url)]) else {
        // iCloud answers "not found" for a few minutes after Public Calendar is turned on, and
        // for good once it's turned off (turning it on again makes a new link).
        st.error = Some(if svc == "iCloud" {
            "not live yet: wait a few min, or copy it again".into()
        } else {
            "couldn't download it: copy the link again".into()
        });
        return (st, Vec::new());
    };
    let text = String::from_utf8_lossy(&body);
    if !text.contains("BEGIN:VCALENDAR") {
        st.error = Some("that link isn't a calendar file: copy the iCal / public link".into());
        return (st, Vec::new());
    }
    if let Some(n) = ics_name(&text) {
        st.name = format!("{n} ({svc})");
    }
    let events = parse_ics(&text, source);
    st.events = events.len();
    (st, events)
}

/// Something on a day, for the calendar pop-up.
pub struct Item {
    pub time: Option<NaiveTime>,
    pub text: String,
    /// Index into the reminders (deletable), or None for a calendar event.
    pub reminder: Option<usize>,
    pub repeat: Repeat,
    /// For calendar events: which linked calendar (for its color).
    pub source: Option<usize>,
}

/// A reminder going off.
#[derive(Clone, PartialEq, Debug)]
pub struct Alert {
    pub index: usize,
    pub occurrence: NaiveDateTime,
    pub text: String,
}

pub struct Reminders {
    pub list: Vec<Reminder>,
    loaded_at: Option<SystemTime>,
    checked: Instant,
    events: Arc<Mutex<Vec<Event>>>,
    links: Arc<Mutex<Vec<String>>>,
    statuses: Arc<Mutex<Vec<LinkStatus>>>,
    refresh_now: Arc<std::sync::atomic::AtomicBool>,
}

fn path() -> std::path::PathBuf {
    crate::config::path().with_file_name("reminders.toml")
}

fn modified() -> Option<SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

impl Reminders {
    pub fn start() -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let links: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let statuses: Arc<Mutex<Vec<LinkStatus>>> = Arc::new(Mutex::new(Vec::new()));
        let refresh_now = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (ev, ln, stt, rf) = (events.clone(), links.clone(), statuses.clone(), refresh_now.clone());
        std::thread::spawn(move || {
            let mut last: Vec<String> = Vec::new();
            let mut fetched = Instant::now() - CALENDAR_EVERY;
            loop {
                let now_links = ln.lock().map(|l| l.clone()).unwrap_or_default();
                let asked = rf.swap(false, std::sync::atomic::Ordering::SeqCst);
                if now_links != last || asked || fetched.elapsed() >= CALENDAR_EVERY {
                    // Show "loading" right away, keeping what's known about each link.
                    if let Ok(mut s) = stt.lock() {
                        let old = s.clone();
                        *s = now_links
                            .iter()
                            .map(|u| {
                                let mut st = old.iter().find(|o| o.url == *u).cloned().unwrap_or(LinkStatus {
                                    url: u.clone(),
                                    name: format!("{} calendar", service(u)),
                                    events: 0,
                                    loading: true,
                                    error: None,
                                });
                                st.loading = true;
                                st
                            })
                            .collect();
                    }
                    let mut all = Vec::new();
                    let mut done = Vec::new();
                    for (i, url) in now_links.iter().enumerate() {
                        let (st, evs) = load_link(url, i);
                        all.extend(evs);
                        done.push(st);
                    }
                    if let Ok(mut g) = ev.lock() {
                        *g = all;
                    }
                    if let Ok(mut s) = stt.lock() {
                        *s = done;
                    }
                    last = now_links;
                    fetched = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        let mut r = Self {
            list: Vec::new(),
            loaded_at: None,
            checked: Instant::now(),
            events,
            links,
            statuses,
            refresh_now,
        };
        r.reload();
        r
    }

    fn reload(&mut self) {
        let text = std::fs::read_to_string(path()).unwrap_or_default();
        if let Ok(f) = toml::from_str::<File>(&text) {
            self.list = f.reminders;
        }
        self.loaded_at = modified();
    }

    fn save(&mut self) {
        let f = File { reminders: self.list.clone() };
        if let Ok(text) = toml::to_string(&f) {
            let head = "# cowbar reminders. Edit here or click the clock. date = \"YYYY-MM-DD\", \
                        time = \"HH:MM\" (\"\" = all day),\n# repeat = never | daily | weekly | monthly | yearly\n\n";
            let _ = std::fs::write(path(), format!("{head}{text}"));
        }
        self.loaded_at = modified();
    }

    /// The calendar links from the config.
    pub fn set_links(&self, links: &[String]) {
        if let Ok(mut g) = self.links.lock()
            && *g != links
        {
            *g = links.to_vec();
        }
    }

    /// How each calendar link is doing.
    pub fn statuses(&self) -> Vec<LinkStatus> {
        self.statuses.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Download the calendar links again now.
    pub fn refresh_links(&self) {
        self.refresh_now.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Calendars (by link index) with events on `day`.
    pub fn sources_on(&self, day: NaiveDate) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .events
            .lock()
            .map(|ev| ev.iter().filter(|e| e.date == day).map(|e| e.source).collect())
            .unwrap_or_default();
        v.sort();
        v.dedup();
        v
    }

    pub fn has_reminder_on(&self, day: NaiveDate) -> bool {
        self.list.iter().any(|r| r.occurs_on(day))
    }

    /// Pick up edits made to the file by hand (checked every couple of seconds).
    pub fn refresh(&mut self) {
        if self.checked.elapsed() >= Duration::from_secs(2) {
            self.checked = Instant::now();
            if modified() != self.loaded_at {
                self.reload();
            }
        }
    }

    pub fn add(&mut self, date: NaiveDate, time: Option<NaiveTime>, text: &str, repeat: Repeat) {
        // Only times still ahead go off: one added for earlier today (or a past day) doesn't
        // pop up the moment it's saved.
        let seen = Local::now().naive_local().format(DT).to_string();
        self.list.push(Reminder {
            date: date.format("%Y-%m-%d").to_string(),
            time: time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default(),
            text: text.trim().to_string(),
            repeat,
            seen,
            snooze: String::new(),
        });
        self.save();
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.list.len() {
            self.list.remove(index);
            self.save();
        }
    }

    /// Everything on `day`, by time (all-day first).
    pub fn on(&self, day: NaiveDate) -> Vec<Item> {
        let mut v: Vec<Item> = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, r)| r.occurs_on(day))
            .map(|(i, r)| Item { time: r.at(), text: r.text.clone(), reminder: Some(i), repeat: r.repeat, source: None })
            .collect();
        if let Ok(ev) = self.events.lock() {
            v.extend(ev.iter().filter(|e| e.date == day).map(|e| Item {
                time: e.time,
                text: e.text.clone(),
                reminder: None,
                repeat: Repeat::Never,
                source: Some(e.source),
            }));
        }
        v.sort_by_key(|i| i.time);
        v
    }

    /// The first reminder going off now.
    pub fn due(&self, now: NaiveDateTime) -> Option<Alert> {
        self.list.iter().enumerate().find_map(|(i, r)| {
            r.due(now).map(|occ| Alert { index: i, occurrence: occ, text: r.text.clone() })
        })
    }

    /// The user saw it: don't show this occurrence again.
    pub fn dismiss(&mut self, a: &Alert) {
        if let Some(r) = self.list.get_mut(a.index) {
            let occ = match parse_dt(&r.snooze) {
                Some(_) => parse_dt(&r.seen).unwrap_or(a.occurrence).max(a.occurrence),
                None => a.occurrence,
            };
            r.seen = occ.format(DT).to_string();
            r.snooze.clear();
            self.save();
        }
    }

    /// Show it again in `minutes`.
    pub fn snooze(&mut self, a: &Alert, minutes: i64) {
        if let Some(r) = self.list.get_mut(a.index) {
            if r.snooze.is_empty() {
                r.seen = a.occurrence.format(DT).to_string();
            }
            let until = Local::now().naive_local() + chrono::TimeDelta::minutes(minutes);
            r.snooze = until.format(DT).to_string();
            self.save();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Calendar links (iCalendar)
// ---------------------------------------------------------------------------------------------

/// Events from an .ics file, with simple repeats (FREQ=DAILY/WEEKLY/MONTHLY/YEARLY, honoring
/// COUNT and UNTIL) expanded over the next year.
pub fn parse_ics(text: &str, source: usize) -> Vec<Event> {
    // Unfold: a line starting with a space continues the one before.
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let today = Local::now().date_naive();
    let horizon = today + chrono::Days::new(366);
    let mut out = Vec::new();
    let mut cur: Option<(Option<(NaiveDate, Option<NaiveTime>)>, String, String)> = None;
    for l in &lines {
        if l == "BEGIN:VEVENT" {
            cur = Some((None, String::new(), String::new()));
            continue;
        }
        if l == "END:VEVENT" {
            if let Some((Some((date, time)), text, rule)) = cur.take() {
                let text = unescape(&text);
                for d in expand(date, &rule, today - chrono::Days::new(62), horizon) {
                    out.push(Event { date: d, time, text: text.clone(), source });
                }
            }
            continue;
        }
        let Some(ev) = cur.as_mut() else { continue };
        let Some((key, value)) = l.split_once(':') else { continue };
        let name = key.split(';').next().unwrap_or(key);
        match name {
            "DTSTART" => ev.0 = parse_ics_time(key, value),
            "SUMMARY" => ev.1 = value.to_string(),
            "RRULE" => ev.2 = value.to_string(),
            _ => {}
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("\\,", ",").replace("\\;", ";").replace("\\n", " ").replace("\\N", " ").replace("\\\\", "\\")
}

/// DTSTART: a date ("20261129", VALUE=DATE), a UTC time ("20261129T153000Z", shown in local
/// time) or a local/zoned time ("20261129T153000", taken as local).
fn parse_ics_time(key: &str, value: &str) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let v = value.trim();
    if key.contains("VALUE=DATE") && !key.contains("DATE-TIME") || v.len() == 8 {
        return NaiveDate::parse_from_str(&v[..8.min(v.len())], "%Y%m%d").ok().map(|d| (d, None));
    }
    let utc = v.ends_with('Z');
    let dt = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let local = if utc {
        chrono::Utc.from_utc_datetime(&dt).with_timezone(&Local).naive_local()
    } else {
        dt
    };
    Some((local.date(), Some(local.time())))
}

/// The dates an event falls on between `from` and `to`.
fn expand(start: NaiveDate, rule: &str, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
    let part = |k: &str| {
        rule.split(';')
            .find_map(|p| p.strip_prefix(&format!("{k}=")).map(str::to_string))
    };
    let Some(freq) = part("FREQ") else {
        return if start >= from && start <= to { vec![start] } else { vec![] };
    };
    let interval: u32 = part("INTERVAL").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    let count: Option<u32> = part("COUNT").and_then(|s| s.parse().ok());
    let until = part("UNTIL").and_then(|u| NaiveDate::parse_from_str(&u[..8.min(u.len())], "%Y%m%d").ok());
    let mut out = Vec::new();
    let mut n = 0u32;
    let mut i = 0u32;
    while n < 1000 {
        let d = match freq.as_str() {
            "DAILY" => start.checked_add_days(chrono::Days::new((i * interval) as u64)),
            "WEEKLY" => start.checked_add_days(chrono::Days::new((i * interval * 7) as u64)),
            "MONTHLY" => start.checked_add_months(chrono::Months::new(i * interval)),
            "YEARLY" => start.checked_add_months(chrono::Months::new(i * interval * 12)),
            _ => None,
        };
        i += 1;
        let Some(d) = d else { break };
        if d > to || until.is_some_and(|u| d > u) || count.is_some_and(|c| n >= c) {
            break;
        }
        n += 1;
        if d >= from {
            out.push(d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(date: &str, time: &str, repeat: Repeat) -> Reminder {
        Reminder {
            date: date.into(),
            time: time.into(),
            text: "x".into(),
            repeat,
            seen: String::new(),
            snooze: String::new(),
        }
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, DT).unwrap()
    }

    #[test]
    fn a_reminder_goes_off_once_at_its_time() {
        let mut a = r("2026-11-29", "15:30", Repeat::Never);
        assert_eq!(a.due(at("2026-11-29 15:29")), None);
        assert_eq!(a.due(at("2026-11-29 15:31")), Some(at("2026-11-29 15:30")));
        a.seen = "2026-11-29 15:30".into();
        assert_eq!(a.due(at("2026-11-29 18:00")), None);
        // Missed while the PC was off: still shown later.
        let b = r("2026-11-20", "08:00", Repeat::Never);
        assert_eq!(b.due(at("2026-11-29 10:00")), Some(at("2026-11-20 08:00")));
    }

    #[test]
    fn repeats_follow_their_pattern() {
        let w = r("2026-11-02", "", Repeat::Weekly); // a Monday, all day (09:00)
        assert!(w.occurs_on(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()));
        assert!(!w.occurs_on(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
        assert_eq!(w.due(at("2026-11-30 09:05")), Some(at("2026-11-30 09:00")));
        let y = r("2020-03-14", "", Repeat::Yearly);
        assert!(y.occurs_on(NaiveDate::from_ymd_opt(2027, 3, 14).unwrap()));
        let m = r("2026-01-31", "", Repeat::Monthly);
        assert!(!m.occurs_on(NaiveDate::from_ymd_opt(2026, 2, 28).unwrap()));
    }

    #[test]
    fn a_snooze_brings_it_back_later() {
        let mut a = r("2026-11-29", "15:30", Repeat::Never);
        a.seen = "2026-11-29 15:30".into();
        a.snooze = "2026-11-29 15:40".into();
        assert_eq!(a.due(at("2026-11-29 15:35")), None);
        assert_eq!(a.due(at("2026-11-29 15:41")), Some(at("2026-11-29 15:40")));
    }

    #[test]
    fn times_can_be_typed_many_ways() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        assert_eq!(parse_time("15:30"), t(15, 30));
        assert_eq!(parse_time("3:30pm"), t(15, 30));
        assert_eq!(parse_time("3:30 PM"), t(15, 30));
        assert_eq!(parse_time("9am"), t(9, 0));
        assert_eq!(parse_time("nope"), None);
    }

    #[test]
    fn calendar_links_are_read() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20991224\r\nSUMMARY:Christmas\r\n  eve\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20991101T100000\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nSUMMARY:Gym\\, legs\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        // Far-future dates stay outside the one-year window, so use expand directly for those.
        assert!(parse_ics(ics, 0).is_empty());
        let start = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let days = expand(start, "FREQ=WEEKLY;COUNT=3", start, start + chrono::Days::new(400));
        assert_eq!(days.len(), 3);
        assert_eq!(days[2], NaiveDate::from_ymd_opt(2026, 11, 15).unwrap());
        assert_eq!(unescape("Gym\\, legs"), "Gym, legs");
        let near = format!(
            "BEGIN:VEVENT\nDTSTART;VALUE=DATE:{}\nSUMMARY:Soon\nEND:VEVENT\n",
            (Local::now().date_naive() + chrono::Days::new(3)).format("%Y%m%d")
        );
        assert_eq!(parse_ics(&near, 0)[0].text, "Soon");
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn pasted_links_are_checked_in_plain_words() {
        assert_eq!(normalize_link("  webcal://p42-caldav.icloud.com/published/2/abc "), "https://p42-caldav.icloud.com/published/2/abc");
        assert!(link_problem("https://calendar.google.com/calendar/ical/me%40gmail.com/private-abc/basic.ics").is_none());
        assert!(link_problem("webcal://p42-caldav.icloud.com/published/2/abc").is_none());
        assert!(link_problem("https://calendar.google.com/calendar/u/0/r").unwrap().contains("Secret address"));
        assert!(link_problem("my calendar").unwrap().contains("https://"));
        assert_eq!(service("https://p42-caldav.icloud.com/x"), "iCloud");
        assert_eq!(ics_name("BEGIN:VCALENDAR\nX-WR-CALNAME:Work\n"), Some("Work".into()));
    }
}
