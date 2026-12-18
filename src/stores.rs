use crate::config::{load_json, save_json};
use chrono::{Duration as CDur, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub fn now_ts() -> i64 {
    Local::now().timestamp()
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub updated: i64,
}

impl Note {
    pub fn title(&self) -> String {
        let t = self.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        if t.is_empty() {
            "Başlıksız not".into()
        } else {
            t.chars().take(60).collect()
        }
    }
}

#[derive(Default)]
pub struct Notes {
    pub list: Vec<Note>,
    pub dirty: Option<Instant>,
}

impl Notes {
    pub fn load() -> Self {
        let mut list: Vec<Note> = load_json("notlar.json");
        list.sort_by(|a, b| b.updated.cmp(&a.updated));
        Self { list, dirty: None }
    }
    pub fn new_note(&mut self) -> u64 {
        let id = self.list.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        self.list.insert(0, Note { id, text: String::new(), updated: now_ts() });
        self.touch();
        id
    }
    pub fn update(&mut self, id: u64, text: &str) {
        if let Some(n) = self.list.iter_mut().find(|n| n.id == id) {
            n.text = text.to_string();
            n.updated = now_ts();
            self.touch();
        }
    }
    pub fn delete(&mut self, id: u64) {
        self.list.retain(|n| n.id != id);
        self.touch();
    }
    fn touch(&mut self) {
        self.dirty.get_or_insert(Instant::now());
    }
    pub fn maybe_save(&mut self, force: bool) {
        if let Some(t) = self.dirty {
            if force || t.elapsed().as_millis() > 600 {
                self.dirty = None;
                let keep: Vec<&Note> = self.list.iter().filter(|n| !n.text.trim().is_empty()).collect();
                save_json("notlar.json", &keep);
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Task {
    pub id: u64,
    pub date: String,
    pub time: String,
    pub text: String,
    pub done: bool,
    pub notified: bool,
}

#[derive(Default)]
pub struct Tasks {
    pub list: Vec<Task>,
}

pub fn split_time(text: &str) -> (String, String) {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        if let Some((h, m)) = parse_clock(w) {
            let rest: Vec<&str> = words.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, w)| *w).collect();
            let hhmm = format!("{h:02}:{m:02}");
            let rest = rest.join(" ");
            return (hhmm.clone(), if rest.is_empty() { hhmm } else { rest });
        }
    }
    (String::new(), text.trim().to_string())
}

fn parse_clock(w: &str) -> Option<(u32, u32)> {
    let w = w.trim_matches(|c: char| !c.is_ascii_digit() && c != ':' && c != '.');
    let (h, m) = w.split_once([':', '.'])?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if h < 24 && m < 60 && m.to_string().len() <= 2 && w.len() <= 5 {
        Some((h, m))
    } else {
        None
    }
}

impl Tasks {
    pub fn load() -> Self {
        Self { list: load_json("gorevler.json") }
    }
    fn save(&self) {
        save_json("gorevler.json", &self.list);
    }
    pub fn for_day(&self, d: NaiveDate) -> Vec<Task> {
        let key = d.format("%Y-%m-%d").to_string();
        let mut v: Vec<Task> = self.list.iter().filter(|t| t.date == key).cloned().collect();
        v.sort_by(|a, b| (a.time.is_empty(), &a.time).cmp(&(b.time.is_empty(), &b.time)));
        v
    }
    pub fn has_day(&self, d: NaiveDate) -> (bool, bool) {
        let key = d.format("%Y-%m-%d").to_string();
        let open = self.list.iter().any(|t| t.date == key && !t.done);
        let any = self.list.iter().any(|t| t.date == key);
        (any, open)
    }
    pub fn add(&mut self, text: &str, d: NaiveDate) {
        let (time, text) = split_time(text);
        if text.is_empty() {
            return;
        }
        let id = self.list.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        self.list.push(Task { id, date: d.format("%Y-%m-%d").to_string(), time, text, done: false, notified: false });
        self.save();
    }
    pub fn toggle(&mut self, id: u64) {
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            t.done = !t.done;
        }
        self.save();
    }
    pub fn delete(&mut self, id: u64) {
        self.list.retain(|t| t.id != id);
        self.save();
    }
    pub fn due(&mut self) -> Vec<String> {
        let now = Local::now();
        let today = now.format("%Y-%m-%d").to_string();
        let hm = now.format("%H:%M").to_string();
        let mut out = Vec::new();
        for t in self.list.iter_mut() {
            if !t.done && !t.notified && !t.time.is_empty() && t.date == today && t.time <= hm {
                t.notified = true;
                out.push(format!("{} {}", t.time, t.text));
            }
        }
        if !out.is_empty() {
            self.save();
        }
        out
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Reminder {
    pub id: u64,
    pub at: i64,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Event {
    pub title: String,
    pub body: String,
    pub time: i64,
    pub icon: char,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Notices {
    pub reminders: Vec<Reminder>,
    pub history: Vec<Event>,
}

impl Notices {
    pub fn load() -> Self {
        load_json("bildirimler.json")
    }
    pub fn save(&self) {
        save_json("bildirimler.json", self);
    }
    pub fn due(&mut self) -> Vec<Reminder> {
        let now = now_ts();
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.reminders).into_iter().partition(|r| r.at <= now);
        self.reminders = rest;
        if !due.is_empty() {
            self.save();
        }
        due
    }
    pub fn push(&mut self, title: &str, body: &str, icon: char) {
        self.history.insert(0, Event { title: title.into(), body: body.into(), time: now_ts(), icon });
        self.history.truncate(100);
        self.save();
    }
}

pub fn parse_reminder(text: &str) -> Option<(i64, String)> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let lw: Vec<String> = lower.split_whitespace().map(|s| s.to_string()).collect();
    let mut secs: i64 = 0;
    let mut used = vec![false; words.len()];
    let mut clock: Option<(u32, u32)> = None;
    let mut tomorrow = false;
    let unit_of = |u: &str| -> Option<i64> {
        match u.trim_end_matches(['.', ',']) {
            "sn" | "s" | "saniye" | "sec" | "secs" | "second" | "seconds" => Some(1),
            "dk" | "d" | "dak" | "dakika" | "m" | "min" | "mins" | "minute" | "minutes" => Some(60),
            "sa" | "saat" | "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600),
            _ => None,
        }
    };
    let mut i = 0;
    while i < lw.len() {
        let w = &lw[i];
        if matches!(w.as_str(), "yarın" | "yarin" | "tomorrow") {
            tomorrow = true;
            used[i] = true;
        } else if let Some(c) = parse_clock(w) {
            clock = Some(c);
            used[i] = true;
        } else {
            let digits: String = w.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                let n: i64 = digits.parse().unwrap_or(0);
                let rest = &w[digits.len()..];
                if !rest.is_empty() {
                    if let Some(u) = unit_of(rest) {
                        secs += n * u;
                        used[i] = true;
                    }
                } else if i + 1 < lw.len() {
                    if let Some(u) = unit_of(&lw[i + 1]) {
                        secs += n * u;
                        used[i] = true;
                        used[i + 1] = true;
                        i += 1;
                    }
                }
            } else if matches!(w.as_str(), "sonra" | "later" | "içinde" | "icinde" | "in" | "at" | "de" | "da" | "te" | "ta") {
                used[i] = true;
            }
        }
        i += 1;
    }
    let rest: Vec<&str> = words.iter().zip(used.iter()).filter(|(_, u)| !**u).map(|(w, _)| *w).collect();
    let msg = if rest.is_empty() { crate::i18n::trs("Hatırlatıcı") } else { rest.join(" ") };
    let now = Local::now();
    if let Some((h, m)) = clock {
        let mut d = now.date_naive();
        if tomorrow {
            d += CDur::days(1);
        }
        let mut at = Local.from_local_datetime(&d.and_time(NaiveTime::from_hms_opt(h, m, 0)?)).single()?;
        if at <= now {
            at += CDur::days(1);
        }
        return Some((at.timestamp(), msg));
    }
    if secs > 0 {
        return Some((now.timestamp() + secs, msg));
    }
    None
}

pub fn parse_duration(text: &str) -> Option<f64> {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return None;
    }
    if let Some((a, b)) = t.split_once(':') {
        let parts: Vec<&str> = t.split(':').collect();
        if parts.len() == 3 {
            let v: Vec<f64> = parts.iter().filter_map(|p| p.trim().parse().ok()).collect();
            if v.len() == 3 {
                return Some(v[0] * 3600.0 + v[1] * 60.0 + v[2]);
            }
        }
        let (m, s): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        return Some(m * 60.0 + s);
    }
    if let Ok(m) = t.replace(',', ".").parse::<f64>() {
        return if m > 0.0 { Some(m * 60.0) } else { None };
    }
    parse_reminder(&t).map(|(at, _)| (at - now_ts()) as f64).filter(|s| *s > 0.0)
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Health {
    pub day: String,
    pub glasses: u32,
    pub goal: u32,
    pub water_every: u32,
    pub break_after: u32,
    pub quiet_from: u32,
    pub quiet_to: u32,
}

impl Default for Health {
    fn default() -> Self {
        Self { day: String::new(), glasses: 0, goal: 8, water_every: 60, break_after: 50, quiet_from: 23, quiet_to: 8 }
    }
}

impl Health {
    pub fn load() -> Self {
        let mut h: Self = load_json("saglik.json");
        h.roll();
        h
    }
    pub fn save(&self) {
        save_json("saglik.json", self);
    }
    pub fn roll(&mut self) {
        let today = Local::now().format("%Y-%m-%d").to_string();
        if self.day != today {
            self.day = today;
            self.glasses = 0;
        }
    }
    pub fn quiet(&self) -> bool {
        let h = chrono::Timelike::hour(&Local::now());
        if self.quiet_from > self.quiet_to {
            h >= self.quiet_from || h < self.quiet_to
        } else {
            h >= self.quiet_from && h < self.quiet_to
        }
    }
}

#[derive(Default)]
pub struct Countdown {
    pub total: f64,
    pub left: f64,
    pub end: Option<Instant>,
    pub done_at: Option<Instant>,
}

impl Countdown {
    pub fn remaining(&self) -> f64 {
        match self.end {
            Some(e) => e.saturating_duration_since(Instant::now()).as_secs_f64(),
            None => self.left,
        }
    }
    pub fn running(&self) -> bool {
        self.end.is_some()
    }
    pub fn start(&mut self, secs: f64) {
        self.total = secs;
        self.left = secs;
        self.end = Some(Instant::now() + std::time::Duration::from_secs_f64(secs));
        self.done_at = None;
    }
    pub fn toggle(&mut self) {
        if self.end.is_some() {
            self.left = self.remaining();
            self.end = None;
        } else if self.left > 0.0 {
            self.end = Some(Instant::now() + std::time::Duration::from_secs_f64(self.left));
        } else if self.total > 0.0 {
            self.start(self.total);
        }
    }
    pub fn reset(&mut self) {
        self.end = None;
        self.left = self.total;
        self.done_at = None;
    }
    pub fn add(&mut self, s: f64) {
        if let Some(e) = self.end {
            self.end = Some(e + std::time::Duration::from_secs_f64(s));
            self.total += s;
        } else {
            self.left += s;
            self.total = self.total.max(self.left);
        }
    }
    pub fn check_done(&mut self) -> bool {
        if self.end.is_some() && self.remaining() <= 0.0 {
            self.end = None;
            self.left = 0.0;
            self.done_at = Some(Instant::now());
            return true;
        }
        false
    }
}

#[derive(Default)]
pub struct Stopwatch {
    pub start: Option<Instant>,
    pub acc: f64,
    pub laps: Vec<f64>,
}

impl Stopwatch {
    pub fn elapsed(&self) -> f64 {
        self.acc + self.start.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0)
    }
    pub fn toggle(&mut self) {
        match self.start.take() {
            Some(s) => self.acc += s.elapsed().as_secs_f64(),
            None => self.start = Some(Instant::now()),
        }
    }
    pub fn lap(&mut self) {
        if self.start.is_some() {
            self.laps.insert(0, self.elapsed());
        }
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn fmt_clock(s: f64, tenths: bool) -> String {
    let s = s.max(0.0);
    let whole = if tenths { s.floor() } else { s.ceil() } as u64;
    let base = if whole >= 3600 {
        format!("{}:{:02}:{:02}", whole / 3600, (whole / 60) % 60, whole % 60)
    } else {
        format!("{:02}:{:02}", whole / 60, whole % 60)
    };
    if tenths {
        format!("{base}.{}", ((s.fract()) * 10.0).floor() as u32)
    } else {
        base
    }
}

#[derive(Default)]
pub struct Shelf {
    pub paths: Vec<String>,
}

impl Shelf {
    pub fn load() -> Self {
        let paths: Vec<String> = load_json("raf.json");
        Self { paths: paths.into_iter().filter(|p| std::path::Path::new(p).exists()).collect() }
    }
    fn save(&self) {
        save_json("raf.json", &self.paths);
    }
    pub fn add(&mut self, v: Vec<String>) {
        for p in v {
            if !self.paths.contains(&p) {
                self.paths.push(p);
            }
        }
        self.save();
    }
    pub fn remove(&mut self, p: &str) {
        self.paths.retain(|x| x != p);
        self.save();
    }
    pub fn clear(&mut self) {
        self.paths.clear();
        self.save();
    }
}
