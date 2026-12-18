use crate::i18n::tr;
use crate::app::App;
use crate::gfx::{inset, rect, rgba, Align, Rect};
use crate::scores::State;
use crate::theme::{GREEN, RED};
use crate::ui::*;
use crate::widgets::{hex3, mix3, Btn, HotKind};
use chrono::{Datelike, Local, TimeZone, Timelike};
use std::sync::atomic::Ordering;

pub const ID_SEARCH: u32 = 10;
pub const ID_ASK: u32 = 11;
pub const ID_TR_IN: u32 = 12;
pub const ID_AI_Q: u32 = 13;
pub const ID_CITY: u32 = 14;
pub const ID_CAL_IN: u32 = 15;
pub const ID_TIMER_IN: u32 = 16;
pub const ID_NOTE: u32 = 17;
pub const ID_CLIP_SEARCH: u32 = 19;
pub const ID_GEMINI_KEY: u32 = 20;
pub const S_VOL: u32 = 100;
pub const S_BRIGHT: u32 = 101;
pub const S_OPACITY: u32 = 102;
pub const S_UISCALE: u32 = 103;
pub const S_PILLSCALE: u32 = 104;
pub const SC_SPORT: u32 = 200;
pub const SC_CLIP: u32 = 201;
pub const SC_SETTINGS: u32 = 205;
pub const SC_CHAT: u32 = 206;
pub const SC_TASKS: u32 = 207;
pub const SC_LYRICS: u32 = 209;
pub const SC_TEAMS: u32 = 211;

pub fn fmt_time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn ago(ts: i64) -> String {
    let d = (Local::now().timestamp() - ts).max(0);
    if d < 60 {
        "az önce".into()
    } else if d < 3600 {
        format!("{} dk önce", d / 60)
    } else if d < 86400 {
        format!("{} sa önce", d / 3600)
    } else {
        format!("{} gün önce", d / 86400)
    }
}

pub const TEAM_COLORS: [(&str, u32, u32); 4] = [
    ("Galatasaray", 0xA90432, 0xFDB912),
    ("Fenerbahçe", 0x163962, 0xFFED00),
    ("Beşiktaş", 0x1A1A1A, 0xF2F2F2),
    ("Trabzonspor", 0x7A1E35, 0x5AB4E5),
];

pub fn team_colors(name: &str) -> Option<(u32, u32)> {
    TEAM_COLORS.iter().find(|t| t.0 == name).map(|t| (t.1, t.2))
}

impl App {
    pub fn empty_state(&mut self, c: Rect, icon: char, colors: (u32, u32), title: &str, sub: &str) {
        let th = self.th;
        let cy = (c.top + c.bottom) / 2.0 - 34.0;
        let mid = (c.left + c.right) / 2.0;
        self.icon_tile(rect(mid - 22.0, cy - 22.0, 44.0, 44.0), icon, colors, 1.0);
        self.gfx.text(title, rect(c.left, cy + 30.0, c.right - c.left, 22.0), 14.0, 650, th.text(0.95), Align::Center);
        self.gfx.text_wrap(sub, rect(c.left + 40.0, cy + 54.0, c.right - c.left - 80.0, 40.0), 12.0, 400, th.muted(1.0), Align::Center);
    }

    pub fn soft_card(&mut self, r: Rect) {
        let th = self.th;
        self.gfx.fill_rr_grad(r, 16.0, th.ov(0.075), th.ov(0.035));
        self.gfx.stroke_rr(inset(r, 0.5), 16.0, th.ov(0.06), 1.0);
    }

    pub fn round_btn(&mut self, cx: f32, cy: f32, rad: f32, icon: char, primary: bool) -> bool {
        let th = self.th;
        let r = rect(cx - rad, cy - rad, rad * 2.0, rad * 2.0);
        let hov = self.mouse_in(r);
        let pressed = hov && self.ui.down;
        let k = if pressed { 0.94 } else if hov { 1.04 } else { 1.0 };
        let rr = rad * k;
        if primary {
            let top = mix3(th.accent, [1.0; 3], 0.12);
            let bot = mix3(th.accent, [0.0; 3], 0.18);
            self.gfx.fill_rr_grad(rect(cx - rr, cy - rr, rr * 2.0, rr * 2.0), rr, rgba(top, 1.0), rgba(bot, 1.0));
            self.gfx.icon(icon, r, rad * 0.72, th.on_acc());
        } else {
            self.gfx.circle(cx, cy, rr, th.ov(if hov { 0.14 } else { 0.08 }));
            self.gfx.icon(icon, r, rad * 0.62, th.text(0.95));
        }
        self.hot(r, 0, HotKind::Button);
        self.take_click(r)
    }

    pub fn bar_col(&mut self, r: Rect, f: f32, col: [f32; 3]) {
        let th = self.th;
        let h = r.bottom - r.top;
        self.gfx.fill_rr(r, h / 2.0, th.ov(0.12));
        let w = ((r.right - r.left) * f.clamp(0.0, 1.0)).max(h);
        self.gfx.fill_rr_grad(Rect { right: r.left + w, ..r }, h / 2.0, rgba(mix3(col, [1.0; 3], 0.15), 1.0), rgba(col, 1.0));
    }

    pub fn spark_dot(&mut self, hist: &[f32], gr: Rect, col: [f32; 3], max: f32) {
        if hist.len() < 2 {
            return;
        }
        let n = crate::sysmon::HIST as f32;
        let off = n - hist.len() as f32;
        let pts: Vec<(f32, f32)> = hist
            .iter()
            .enumerate()
            .map(|(j, v)| {
                let fx = (off + j as f32) / (n - 1.0);
                (gr.left + fx * (gr.right - gr.left), gr.bottom - 3.0 - (v / max.max(0.001)).clamp(0.0, 1.0) * (gr.bottom - gr.top - 6.0))
            })
            .collect();
        for w in pts.windows(2) {
            let (x0, y0) = w[0];
            let (x1, y1) = w[1];
            let steps = ((x1 - x0) / 1.5).ceil().max(1.0) as i32;
            for k in 0..steps {
                let t = k as f32 / steps as f32;
                let x = x0 + (x1 - x0) * t;
                let y = y0 + (y1 - y0) * t;
                self.gfx.line(x, y, x, gr.bottom, rgba(col, 0.10), 1.5);
            }
        }
        self.gfx.polyline(&pts, rgba(col, 0.95), 2.0);
        let (lx, ly) = *pts.last().unwrap();
        self.gfx.circle(lx, ly, 3.0, rgba(col, 1.0));
    }

    pub fn page_weather(&mut self, c: Rect) {
        let th = self.th;
        let geo = self.shared.geo.lock().unwrap().take();
        if let Some(g) = geo {
            match g {
                Some(p) => {
                    self.cfg.weather_place = Some(p);
                    self.save_cfg();
                    self.shared.weather_refresh.store(true, Ordering::Release);
                    self.edit_mut(ID_CITY, false).clear();
                    self.weather_edit = false;
                    self.set_focus(None);
                }
                None => self.notify_user("Hava", "Şehir bulunamadı", '\u{E706}'),
            }
        }
        let w = self.shared.weather.lock().unwrap().clone();
        if !w.loaded {
            self.empty_state(c, '\u{E706}', crate::app::Tab::Weather.colors(), "Hava durumu alınıyor…", "");
            return;
        }
        if w.error && w.hours.is_empty() {
            self.empty_state(c, '\u{E706}', crate::app::Tab::Weather.colors(), "Hava durumu alınamadı", "İnternet bağlantını kontrol et.");
            return;
        }
        let hero = rect(c.left, c.top, 250.0, c.bottom - c.top - 6.0);
        let (c1, c2) = if w.day { (hex3(0x4A90E2), hex3(0x2B5DA8)) } else { (hex3(0x33306B), hex3(0x1C1A40)) };
        self.gfx.fill_rr_grad(hero, 20.0, rgba(c1, 0.95), rgba(c2, 0.95));
        let white = rgba([1.0; 3], 1.0);
        let soft = rgba([1.0; 3], 0.75);
        self.gfx.icon('\u{E707}', rect(hero.left + 14.0, hero.top + 12.0, 16.0, 20.0), 11.0, soft);
        self.gfx.text(&w.place, rect(hero.left + 32.0, hero.top + 12.0, 150.0, 20.0), 12.5, 650, white, Align::Left);
        let chg = rect(hero.right - 78.0, hero.top + 10.0, 66.0, 24.0);
        let hov = self.mouse_in(chg);
        self.gfx.fill_rr(chg, 12.0, rgba([1.0; 3], if hov { 0.28 } else { 0.16 }));
        self.gfx.text(if self.weather_edit { "Kapat" } else { "Değiştir" }, chg, 11.0, 600, white, Align::Center);
        self.hot(chg, 0, HotKind::Button);
        if self.take_click(chg) {
            self.weather_edit = !self.weather_edit;
            if self.weather_edit {
                self.set_focus(Some(ID_CITY));
            } else {
                self.set_focus(None);
            }
        }
        let (emo, desc) = crate::weather::describe(w.code, w.day);
        self.gfx.emoji(emo, rect(hero.left + 10.0, hero.top + 46.0, 76.0, 70.0), 48.0);
        self.gfx.text(&self.cfg.fmt_temp(w.temp), rect(hero.left + 92.0, hero.top + 42.0, 150.0, 56.0), 46.0, 750, white, Align::Left);
        self.gfx.text(desc, rect(hero.left + 94.0, hero.top + 98.0, 150.0, 20.0), 13.0, 600, soft, Align::Left);
        if self.weather_edit {
            let f = rect(hero.left + 12.0, hero.bottom - 92.0, hero.right - hero.left - 24.0, 36.0);
            let (submit, _) = self.text_field(ID_CITY, f, "Şehir yaz, Enter", false, false);
            if submit {
                let q = self.edit_text(ID_CITY).trim().to_string();
                if !q.is_empty() {
                    let sh = self.shared.clone();
                    std::thread::spawn(move || {
                        let r = crate::weather::geocode(&q);
                        *sh.geo.lock().unwrap() = Some(r);
                        crate::notify();
                    });
                }
            }
            let mine = rect(hero.left + 12.0, hero.bottom - 48.0, hero.right - hero.left - 24.0, 34.0);
            let hv = self.mouse_in(mine);
            self.gfx.fill_rr(mine, 17.0, rgba([1.0; 3], if hv { 0.26 } else { 0.15 }));
            self.gfx.text("📍  Konumumu kullan", mine, 12.0, 600, white, Align::Center);
            self.hot(mine, 0, HotKind::Button);
            if self.take_click(mine) {
                self.cfg.weather_place = None;
                self.weather_edit = false;
                self.set_focus(None);
                self.save_cfg();
                self.shared.weather_refresh.store(true, Ordering::Release);
            }
        } else {
            let stats = [("Hissedilen", self.cfg.fmt_temp(w.feels)), ("Nem", format!("%{:.0}", w.humidity)), ("Rüzgâr", format!("{:.0} km/s", w.wind))];
            let sw = (hero.right - hero.left - 24.0) / 3.0;
            let sy = hero.bottom - 70.0;
            self.gfx.fill_rr(rect(hero.left + 12.0, sy, hero.right - hero.left - 24.0, 56.0), 14.0, rgba([1.0; 3], 0.12));
            for (i, (k, v)) in stats.iter().enumerate() {
                let x = hero.left + 12.0 + i as f32 * sw;
                self.gfx.text(k, rect(x, sy + 8.0, sw, 16.0), 10.5, 500, soft, Align::Center);
                self.gfx.text(v, rect(x, sy + 26.0, sw, 20.0), 13.0, 700, white, Align::Center);
            }
        }

        let x = hero.right + 12.0;
        let rw = c.right - x;
        let hr = rect(x, c.top, rw, 104.0);
        self.soft_card(hr);
        let hn = w.hours.len().min(8);
        if hn > 0 {
            let cw = (rw - 12.0) / hn as f32;
            for (i, h) in w.hours.iter().take(hn).enumerate() {
                let hx = hr.left + 6.0 + i as f32 * cw;
                if i == 0 {
                    self.gfx.fill_rr(rect(hx + 3.0, hr.top + 6.0, cw - 6.0, 92.0), 12.0, th.acc(0.22));
                }
                let lab = if i == 0 { "Şimdi" } else { h.label.as_str() };
                self.gfx.text(lab, rect(hx, hr.top + 12.0, cw, 16.0), 11.0, if i == 0 { 700 } else { 500 }, th.muted(1.0), Align::Center);
                let (e, _) = crate::weather::describe(h.code, h.day);
                self.gfx.emoji(e, rect(hx, hr.top + 32.0, cw, 30.0), 19.0);
                self.gfx.text(&self.cfg.fmt_temp(h.temp), rect(hx, hr.top + 66.0, cw, 18.0), 13.0, 700, th.text(1.0), Align::Center);
                if h.pop >= 30.0 {
                    self.gfx.text(&format!("💧{:.0}", h.pop), rect(hx, hr.top + 84.0, cw, 12.0), 9.0, 500, rgba([0.5, 0.75, 1.0], 1.0), Align::Center);
                }
            }
        }
        let dr = rect(x, hr.bottom + 10.0, rw, c.bottom - hr.bottom - 16.0);
        self.soft_card(dr);
        let n = w.days.len().min(5);
        if n > 0 {
            let rh = (dr.bottom - dr.top - 8.0) / n as f32;
            let (gmin, gmax) = w.days.iter().take(n).fold((f32::MAX, f32::MIN), |a, d| (a.0.min(d.min), a.1.max(d.max)));
            let span = (gmax - gmin).max(1.0);
            for (i, d) in w.days.iter().take(n).enumerate() {
                let y = dr.top + 4.0 + i as f32 * rh;
                let lab = if i == 0 { "Bugün" } else { d.label.as_str() };
                self.gfx.text(lab, rect(dr.left + 16.0, y, 70.0, rh), 12.0, 600, th.text(0.95), Align::Left);
                let (e, _) = crate::weather::describe(d.code, true);
                self.gfx.emoji(e, rect(dr.left + 84.0, y, 26.0, rh), 15.0);
                self.gfx.text(&format!("{:.0}°", d.min), rect(dr.left + 116.0, y, 36.0, rh), 12.0, 500, th.muted(1.0), Align::Right);
                let bl = dr.left + 160.0;
                let bw = dr.right - 56.0 - bl;
                let track = rect(bl, y + rh / 2.0 - 2.5, bw, 5.0);
                self.gfx.fill_rr(track, 2.5, th.ov(0.1));
                let x1 = bl + (d.min - gmin) / span * bw;
                let x2 = bl + (d.max - gmin) / span * bw;
                self.gfx.fill_rr_grad(rect(x1, track.top, (x2 - x1).max(6.0), 5.0), 2.5, rgba([0.45, 0.78, 1.0], 1.0), rgba([1.0, 0.72, 0.35], 1.0));
                self.gfx.text(&format!("{:.0}°", d.max), rect(dr.right - 50.0, y, 36.0, rh), 12.0, 700, th.text(1.0), Align::Left);
            }
        }
    }

    fn team_chip(&mut self, r: Rect, name: &str, short: &str) -> bool {
        let th = self.th;
        let on = self.cfg.teams.iter().any(|t| t == name);
        let hov = self.mouse_in(r);
        let h = r.bottom - r.top;
        let (c1, c2) = team_colors(name).map(|(a, b)| (hex3(a), hex3(b))).unwrap_or((th.accent, mix3(th.accent, [1.0; 3], 0.4)));
        if on {
            self.gfx.fill_rr_grad(r, h / 2.0, rgba(mix3(c1, [1.0; 3], 0.08), 0.95), rgba(c1, 0.95));
            self.gfx.stroke_rr(inset(r, 1.0), h / 2.0 - 1.0, rgba(c2, 0.9), 2.0);
        } else {
            self.gfx.fill_rr(r, h / 2.0, th.ov(if hov { 0.13 } else { 0.07 }));
        }
        let bx = r.left + h / 2.0;
        let by = (r.top + r.bottom) / 2.0;
        self.gfx.circle(bx, by, 8.0, rgba(c1, 1.0));
        self.gfx.fill_rr(rect(bx, by - 8.0, 8.0, 16.0), 0.0, rgba(c2, 1.0));
        self.gfx.circle(bx, by, 8.0, rgba([0.0; 3], 0.0));
        self.gfx.ring(bx, by, 8.0, rgba([1.0; 3], 0.5), 1.0);
        let fg = if on { if c1[0] * 0.3 + c1[1] * 0.59 + c1[2] * 0.11 > 0.6 { rgba([0.05; 3], 1.0) } else { rgba([1.0; 3], 1.0) } } else { th.text(0.92) };
        let label = if short.is_empty() { name } else { short };
        self.gfx.text(label, rect(bx + 13.0, r.top, r.right - bx - 34.0, h), 12.0, 650, fg, Align::Left);
        self.gfx.icon(if on { '\u{E73E}' } else { '\u{E710}' }, rect(r.right - 26.0, r.top, 18.0, h), 10.0, fg);
        self.hot(r, 0, HotKind::Button);
        if self.take_click(r) {
            if on {
                self.cfg.teams.retain(|t| t != name);
            } else {
                self.cfg.teams.push(name.to_string());
            }
            self.save_cfg();
            return true;
        }
        false
    }

    pub fn other_teams(&self) -> Vec<String> {
        let s = self.shared.scores.lock().unwrap();
        let mut v: Vec<String> = Vec::new();
        for m in s.matches.iter().filter(|m| m.league == "Süper Lig") {
            for t in [&m.home, &m.away] {
                if !v.contains(t) && team_colors(t).is_none() {
                    v.push(t.clone());
                }
            }
        }
        for t in &self.cfg.teams {
            if !v.contains(t) && team_colors(t).is_none() {
                v.push(t.clone());
            }
        }
        v.sort();
        v
    }

    pub fn team_picker(&mut self, x: f32, y: f32, w: f32, with_others: bool) -> f32 {
        let th = self.th;
        let cw = (w - 3.0 * 8.0) / 4.0;
        for (i, (_, name, short)) in crate::scores::BIG4.iter().enumerate() {
            let r = rect(x + i as f32 * (cw + 8.0), y, cw, 34.0);
            let _ = short;
            self.team_chip(r, name, name);
        }
        if !with_others {
            return 34.0;
        }
        let others = self.other_teams();
        if others.is_empty() {
            return 34.0;
        }
        self.gfx.text("Diğer takımlar", rect(x + 2.0, y + 44.0, 200.0, 18.0), 11.5, 650, th.muted(1.0), Align::Left);
        let cw = (w - 3.0 * 8.0) / 4.0;
        for (i, name) in others.iter().enumerate() {
            let r = rect(x + (i % 4) as f32 * (cw + 8.0), y + 66.0 + (i / 4) as f32 * 38.0, cw, 32.0);
            self.team_chip(r, name, name);
        }
        66.0 + others.len().div_ceil(4) as f32 * 38.0
    }

    pub fn page_sport(&mut self, c: Rect) {
        let th = self.th;
        if let Some(i) = self.segmented(rect(c.left, c.top, 250.0, 32.0), &["Takımlarım", "Tüm maçlar"], if self.sport_mine_only { 0 } else { 1 }) {
            self.sport_mine_only = i == 0;
            self.sport_pick = false;
        }
        let pick = rect(c.right - 142.0, c.top, 142.0, 32.0);
        if self.button_icon(pick, Some(if self.sport_pick { '\u{E73E}' } else { '\u{E8FA}' }), if self.sport_pick { "Tamam" } else { "Takım seç" }, if self.sport_pick { Btn::Accent } else { Btn::Normal }) {
            self.sport_pick = !self.sport_pick;
            self.reset_scroll(SC_TEAMS);
        }
        let body = rect(c.left, c.top + 44.0, c.right - c.left, c.bottom - c.top - 46.0);
        if self.sport_pick {
            self.gfx.text("Seçtiğin takımların maçı başlayınca skor adada canlı görünür, gol olunca haber verilir.", rect(body.left + 2.0, body.top, body.right - body.left, 18.0), 11.5, 400, th.muted(1.0), Align::Left);
            let lr = rect(body.left, body.top + 26.0, body.right - body.left, body.bottom - body.top - 26.0);
            let off = self.begin_scroll(SC_TEAMS, lr);
            let h = self.team_picker(lr.left, lr.top - off, lr.right - lr.left - 8.0, true);
            self.end_scroll(SC_TEAMS, lr, h + 6.0);
            return;
        }
        let sc = self.shared.scores.lock().unwrap().clone();
        let teams = self.cfg.teams.clone();
        let mut list: Vec<crate::scores::Match> = sc.matches.iter().filter(|m| !self.sport_mine_only || m.is_mine(&teams)).cloned().collect();
        list.sort_by_key(|m| (m.state != State::Live, !m.is_mine(&teams), m.state == State::Post, m.start));
        if list.is_empty() {
            let (t, s) = if !sc.loaded {
                ("Maçlar yükleniyor…", "")
            } else if sc.error {
                ("Skorlara ulaşılamadı", "İnternet bağlantını kontrol et.")
            } else if self.sport_mine_only && teams.is_empty() {
                ("Henüz takım seçmedin", "Sağ üstteki \"Takım seç\" ile GS, FB, BJK, TS ya da istediğin takımı işaretle.")
            } else {
                ("Yakında maç yok", "Önümüzdeki günlerde takımlarının maçı görünmüyor.")
            };
            self.empty_state(body, '\0', crate::app::Tab::Sport.colors(), t, s);
            return;
        }
        let rh = 52.0;
        let off = self.begin_scroll(SC_SPORT, body);
        let today = Local::now().date_naive();
        for (i, m) in list.iter().enumerate() {
            let r = rect(body.left, body.top + i as f32 * (rh + 6.0) - off, body.right - body.left - 8.0, rh);
            if r.bottom < body.top || r.top > body.bottom {
                continue;
            }
            let mine = m.is_mine(&teams);
            self.gfx.fill_rr(r, 14.0, if mine { th.acc(0.16) } else { th.ov(0.05) });
            if mine {
                self.gfx.fill_rr(rect(r.left, r.top + 12.0, 3.5, rh - 24.0), 1.75, th.acc(1.0));
            }
            let sx = r.left + 14.0;
            match m.state {
                State::Live => {
                    let pulse = 0.6 + 0.4 * (self.t * 3.0).sin().abs();
                    let badge = rect(sx, r.top + 9.0, 62.0, 18.0);
                    self.gfx.fill_rr(badge, 9.0, rgba(RED, 0.85 * pulse + 0.15));
                    self.gfx.text("CANLI", badge, 9.5, 800, rgba([1.0; 3], 1.0), Align::Center);
                    let clk = if m.detail == "İY" { "Devre arası".to_string() } else { m.clock.clone() };
                    self.gfx.text(&clk, rect(sx, r.top + 28.0, 90.0, 16.0), 11.0, 650, rgba(GREEN, 1.0), Align::Left);
                    self.set_continuous();
                }
                State::Post => {
                    self.gfx.text("Bitti", rect(sx, r.top + 8.0, 90.0, 18.0), 11.5, 650, th.muted(1.0), Align::Left);
                    self.gfx.text(&format!("{} {}", m.start.day(), tr(AYLAR[m.start.month0() as usize])), rect(sx, r.top + 27.0, 90.0, 16.0), 10.5, 400, th.muted(0.8), Align::Left);
                }
                State::Pre => {
                    let d = m.start.date_naive();
                    let day = if d == today {
                        "Bugün".to_string()
                    } else if Some(d) == today.succ_opt() {
                        "Yarın".to_string()
                    } else {
                        GUNLER_UZUN[m.start.weekday().num_days_from_monday() as usize].to_string()
                    };
                    self.gfx.text(&day, rect(sx, r.top + 8.0, 90.0, 18.0), 11.5, 650, th.text(0.95), Align::Left);
                    self.gfx.text(&m.start.format("%H:%M").to_string(), rect(sx, r.top + 27.0, 90.0, 16.0), 11.0, 500, th.muted(1.0), Align::Left);
                }
            }
            let mid = r.left + 100.0 + (r.right - r.left - 100.0 - 110.0) / 2.0;
            let my = r.top + 6.0;
            let wh = |n: &str| if teams.iter().any(|t| t == n) { 750 } else { 550 };
            self.gfx.text_raw(&m.home, rect(mid - 190.0, my, 150.0, 26.0), 13.0, wh(&m.home), th.text(1.0), Align::Right);
            let score = if m.state == State::Pre { "–".to_string() } else { format!("{}  –  {}", m.hs, m.as_) };
            let sb = rect(mid - 34.0, my + 1.0, 68.0, 24.0);
            if m.state != State::Pre {
                self.gfx.fill_rr(sb, 8.0, th.ov(0.1));
            }
            self.gfx.text(&score, sb, 14.0, 750, th.text(1.0), Align::Center);
            self.gfx.text_raw(&m.away, rect(mid + 40.0, my, 150.0, 26.0), 13.0, wh(&m.away), th.text(1.0), Align::Left);
            self.gfx.text(m.league, rect(mid - 120.0, r.top + 31.0, 240.0, 14.0), 10.0, 500, th.muted(0.85), Align::Center);
            if let Some((c1, c2)) = team_colors(&m.home) {
                self.gfx.circle(mid - 200.0, my + 13.0, 4.0, rgba(hex3(c1), 1.0));
                self.gfx.circle(mid - 200.0, my + 13.0, 1.6, rgba(hex3(c2), 1.0));
            }
            if let Some((c1, c2)) = team_colors(&m.away) {
                self.gfx.circle(mid + 200.0, my + 13.0, 4.0, rgba(hex3(c1), 1.0));
                self.gfx.circle(mid + 200.0, my + 13.0, 1.6, rgba(hex3(c2), 1.0));
            }
        }
        self.end_scroll(SC_SPORT, body, list.len() as f32 * (rh + 6.0));
    }

    pub fn page_media_now(&mut self, c: Rect) {
        let th = self.th;
        let m = self.shared.media.lock().unwrap().clone();
        if !m.active {
            self.empty_state(c, I_MUSIC, crate::app::Tab::Media.colors(), "Şu an bir şey çalmıyor", "Spotify, YouTube ya da herhangi bir oynatıcıda bir şey başlat; burada görünür.");
            return;
        }
        self.sync_art(m.art_ver, m.art.clone());
        let side = c.bottom - c.top - 8.0;
        let ar = rect(c.left, c.top + 2.0, side, side);
        if let Some((_, bmp)) = &self.art {
            let bmp = bmp.clone();
            self.gfx.fill_rr(inset(ar, -3.0), 22.0, rgba([0.0; 3], 0.18));
            self.gfx.image_rr(&bmp, ar, 20.0);
        } else {
            self.icon_tile(ar, I_MUSIC, crate::app::Tab::Media.colors(), 1.0);
        }
        let x = ar.right + 20.0;
        let w = c.right - x;
        let app_w = self.gfx.measure(&m.app, 10.5, 650) + 20.0;
        let chip = rect(x, c.top + 2.0, app_w, 22.0);
        self.gfx.fill_rr(chip, 11.0, th.acc(0.2));
        self.gfx.text(&m.app, chip, 10.5, 650, th.acc(1.0), Align::Center);
        let has_lyrics = m.lyrics.as_ref().map(|l| !l.synced.is_empty() || !l.plain.is_empty()).unwrap_or(false);
        if has_lyrics {
            let lb = rect(c.right - 92.0, c.top, 92.0, 26.0);
            if self.button_icon(lb, Some('\u{E8D2}'), "Sözler", Btn::Chip(self.show_lyrics)) {
                self.show_lyrics = !self.show_lyrics;
            }
        } else {
            self.show_lyrics = false;
        }
        if self.show_lyrics {
            let lr = rect(x, c.top + 34.0, w, c.bottom - c.top - 36.0);
            self.lyrics_view(lr, &m);
            return;
        }
        self.gfx.text_raw(&m.title, rect(x, c.top + 32.0, w, 26.0), 18.0, 750, th.text(1.0), Align::Left);
        let artist = if m.artist.is_empty() { tr("Bilinmeyen sanatçı").into_owned() } else { m.artist.clone() };
        self.gfx.text_raw(&artist, rect(x, c.top + 58.0, w, 20.0), 13.0, 500, th.muted(1.0), Align::Left);
        let pos = m.live_position();
        let dur = m.duration;
        let pb = rect(x, c.top + 94.0, w, 6.0);
        if dur > 0.0 {
            let hit = Rect { top: pb.top - 8.0, bottom: pb.bottom + 8.0, ..pb };
            let hov = self.mouse_in(hit);
            let f = (pos / dur).clamp(0.0, 1.0) as f32;
            self.bar_col(pb, f, th.accent);
            if hov {
                self.gfx.circle(pb.left + (pb.right - pb.left) * f, (pb.top + pb.bottom) / 2.0, 7.0, rgba([1.0; 3], 1.0));
            }
            self.hot(hit, 0, HotKind::Button);
            if self.take_click(hit) {
                if let Some(mp) = self.ui.mouse {
                    let f = ((mp.0 - pb.left) / (pb.right - pb.left)).clamp(0.0, 1.0);
                    let _ = self.media_tx.send(crate::media::MediaCmd::Seek(f));
                    let mut mm = self.shared.media.lock().unwrap();
                    mm.position = f as f64 * mm.duration;
                    mm.stamp = Some(std::time::Instant::now());
                }
            }
            self.gfx.text(&fmt_time(pos), rect(pb.left, pb.bottom + 4.0, 80.0, 16.0), 10.5, 500, th.muted(1.0), Align::Left);
            self.gfx.text(&fmt_time(dur), rect(pb.right - 80.0, pb.bottom + 4.0, 80.0, 16.0), 10.5, 500, th.muted(1.0), Align::Right);
            if m.playing {
                self.set_continuous();
            }
        }
        let cy = c.top + 152.0;
        let cx = x + 80.0;
        if self.round_btn(cx - 56.0, cy, 20.0, I_PREV, false) {
            let _ = self.media_tx.send(crate::media::MediaCmd::Prev);
        }
        if self.round_btn(cx, cy, 27.0, if m.playing { I_PAUSE } else { I_PLAY }, true) {
            let _ = self.media_tx.send(crate::media::MediaCmd::PlayPause);
            let mut mm = self.shared.media.lock().unwrap();
            mm.position = mm.live_position();
            mm.stamp = Some(std::time::Instant::now());
            mm.playing = !mm.playing;
        }
        if self.round_btn(cx + 56.0, cy, 20.0, I_NEXT, false) {
            let _ = self.media_tx.send(crate::media::MediaCmd::Next);
        }
        let (v, muted) = self.volume.get().unwrap_or((0.0, false));
        let vx = cx + 100.0;
        if self.icon_button(rect(vx, cy - 15.0, 30.0, 30.0), if muted || v == 0.0 { I_MUTE } else { I_VOL }, Btn::Ghost) {
            self.volume.toggle_mute();
        }
        if let Some(nv) = self.slider(S_VOL, rect(vx + 36.0, cy - 10.0, c.right - vx - 36.0, 20.0), v) {
            self.volume.set(nv);
        }
    }

    fn lyrics_view(&mut self, body: Rect, m: &crate::media::MediaInfo) {
        let th = self.th;
        let Some(l) = m.lyrics.clone() else { return };
        if !l.synced.is_empty() {
            let pos = m.live_position();
            let cur = l.line_at(pos);
            let lh = 26.0;
            let target = cur.map(|i| i as f32).unwrap_or(-1.0) * lh;
            let e = self.scrolls.entry(SC_LYRICS).or_insert((target, target));
            e.1 = target;
            let dt = self.frame_dt;
            e.0 += (e.1 - e.0) * (1.0 - (-dt * 10.0).exp());
            let off = e.0;
            if (e.0 - e.1).abs() > 0.2 || m.playing {
                self.set_continuous();
            }
            self.gfx.clip(body);
            let mid = (body.top + body.bottom) / 2.0 - lh / 2.0;
            for (i, (_, txt)) in l.synced.iter().enumerate() {
                let y = mid + i as f32 * lh - off;
                if y < body.top - lh || y > body.bottom {
                    continue;
                }
                let is_cur = Some(i) == cur;
                let dist = ((y - mid).abs() / (body.bottom - body.top) * 2.0).min(1.0);
                let a = if is_cur { 1.0 } else { 0.55 - 0.35 * dist };
                let t = if txt.is_empty() { "♪" } else { txt.as_str() };
                self.gfx.text_raw(t, rect(body.left, y, body.right - body.left, lh), if is_cur { 15.0 } else { 12.5 }, if is_cur { 750 } else { 500 }, th.text(a), Align::Left);
            }
            self.gfx.unclip();
        } else {
            let lh = 20.0;
            let off = self.begin_scroll(SC_LYRICS + 1000, body);
            for (i, line) in l.plain.iter().enumerate() {
                let y = body.top + i as f32 * lh - off;
                if y > body.bottom || y + lh < body.top {
                    continue;
                }
                self.gfx.text_raw(line, rect(body.left, y, body.right - body.left, lh), 12.0, 400, th.text(0.85), Align::Left);
            }
            self.end_scroll(SC_LYRICS + 1000, body, l.plain.len() as f32 * lh);
        }
    }

    pub fn page_agenda(&mut self, c: Rect) {
        let th = self.th;
        let d = self.cal_day;
        let week0 = d - chrono::Duration::days(d.weekday().num_days_from_monday() as i64);
        self.gfx.text(&format!("{} {}", tr(AYLAR[week0.month0() as usize]), week0.year()), rect(c.left + 2.0, c.top, 200.0, 26.0), 15.0, 750, th.text(1.0), Align::Left);
        if self.icon_button(rect(c.right - 128.0, c.top, 30.0, 26.0), '\u{E76B}', Btn::Ghost) {
            self.cal_day = d - chrono::Duration::days(7);
        }
        if self.button(rect(c.right - 94.0, c.top, 60.0, 26.0), "Bugün", Btn::Normal) {
            self.cal_day = Local::now().date_naive();
        }
        if self.icon_button(rect(c.right - 30.0, c.top, 30.0, 26.0), '\u{E76C}', Btn::Ghost) {
            self.cal_day = d + chrono::Duration::days(7);
        }
        let today = Local::now().date_naive();
        let gap = 8.0;
        let dw = (c.right - c.left - 6.0 * gap) / 7.0;
        for i in 0..7 {
            let day = week0 + chrono::Duration::days(i);
            let r = rect(c.left + i as f32 * (dw + gap), c.top + 36.0, dw, 58.0);
            let sel = day == self.cal_day;
            let hov = self.mouse_in(r);
            if sel {
                self.gfx.fill_rr_grad(r, 16.0, th.acc(1.0), rgba(mix3(th.accent, [0.0; 3], 0.2), 1.0));
            } else {
                self.gfx.fill_rr(r, 16.0, th.ov(if hov { 0.12 } else { 0.06 }));
            }
            if day == today && !sel {
                self.gfx.stroke_rr(inset(r, 1.0), 15.0, th.acc(0.9), 1.5);
            }
            let fg = if sel { th.on_acc() } else { th.text(0.95) };
            let fg2 = if sel { th.on_acc() } else { th.muted(1.0) };
            self.gfx.text(GUNLER[i as usize], rect(r.left, r.top + 8.0, dw, 16.0), 10.5, 600, fg2, Align::Center);
            self.gfx.text(&day.day().to_string(), rect(r.left, r.top + 24.0, dw, 22.0), 17.0, 750, fg, Align::Center);
            let (any, open) = self.tasks.has_day(day);
            if any {
                let dc = if sel { th.on_acc() } else if open { rgba(th.t.accent2, 1.0) } else { th.muted(0.7) };
                self.gfx.circle((r.left + r.right) / 2.0, r.bottom - 7.0, 2.4, dc);
            }
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                self.cal_day = day;
            }
        }
        let f = rect(c.left, c.top + 106.0, c.right - c.left - 52.0, 38.0);
        let (submit, _) = self.text_field(ID_CAL_IN, f, "Ekle: 14:30 toplantı · cuma kira öde · 10dk çay · yarın 9:00 spor", false, false);
        let add = self.round_btn(c.right - 19.0, f.top + 19.0, 19.0, '\u{E710}', true);
        if submit || add {
            let t = self.edit_text(ID_CAL_IN).trim().to_string();
            if !t.is_empty() {
                self.add_agenda(&t);
                self.edit_mut(ID_CAL_IN, false).clear();
            }
        }
        let list = self.tasks.for_day(self.cal_day);
        let evs: Vec<crate::ics::CalEvent> = {
            let day = self.cal_day;
            let cal = self.shared.calendar.lock().unwrap();
            cal.events.iter().filter(|e| e.start.date() == day || (e.all_day && e.start.date() <= day && e.end.date() > day)).cloned().collect()
        };
        let today_key = today.format("%Y-%m-%d").to_string();
        let hm = Local::now().format("%H:%M").to_string();
        let mut open: Vec<(crate::stores::Task, bool)> = Vec::new();
        if self.cal_day == today {
            let mut od: Vec<crate::stores::Task> = self.tasks.list.iter().filter(|t| !t.done && t.date < today_key).cloned().collect();
            od.sort_by(|a, b| (&a.date, &a.time).cmp(&(&b.date, &b.time)));
            open.extend(od.into_iter().map(|t| (t, true)));
        }
        open.extend(list.iter().filter(|t| !t.done).cloned().map(|t| {
            let late = t.date < today_key || (t.date == today_key && !t.time.is_empty() && t.time < hm);
            (t, late)
        }));
        let done: Vec<crate::stores::Task> = list.iter().filter(|t| t.done).cloned().collect();
        let lr = rect(c.left, c.top + 156.0, c.right - c.left, c.bottom - c.top - 158.0);
        if open.is_empty() && done.is_empty() && evs.is_empty() {
            let msg = if self.cal_day == today { "Bugün için bir şey yok. Yukarıdan ekleyebilirsin." } else { "Bu gün için bir şey yok." };
            self.gfx.text(msg, lr, 12.5, 400, th.muted(0.9), Align::Center);
            return;
        }
        let rowh = 40.0;
        let step = rowh + 6.0;
        let off = self.begin_scroll(SC_TASKS, lr);
        let mut y = lr.top - off;
        for e in evs.iter() {
            let r = rect(lr.left, y, lr.right - lr.left - 8.0, rowh);
            y += step;
            self.gfx.fill_rr(r, 12.0, th.acc(0.1));
            self.gfx.icon('\u{E787}', rect(r.left + 10.0, r.top, 20.0, rowh), 12.0, th.acc(1.0));
            let tb = rect(r.left + 42.0, r.top + 9.0, 50.0, 22.0);
            let time = if e.all_day { "Tüm gün".to_string() } else { e.start.format("%H:%M").to_string() };
            self.gfx.fill_rr(tb, 11.0, th.acc(0.22));
            self.gfx.text(&time, tb, 10.5, 700, th.acc(1.0), Align::Center);
            let place = if e.place.is_empty() { String::new() } else { format!(" · {}", e.place) };
            let lw = if e.link.is_some() { 70.0 } else { 0.0 };
            self.gfx.text(&format!("{}{place}", e.title), rect(r.left + 102.0, r.top, r.right - r.left - 112.0 - lw, rowh), 12.5, 550, th.text(0.95), Align::Left);
            if let Some(l) = e.link.clone() {
                if self.button(rect(r.right - 68.0, r.top + 7.0, 60.0, 26.0), "Katıl", Btn::Accent) {
                    crate::platform::open(&l);
                }
            }
        }
        let open_n = open.len();
        let done_n = done.len();
        let show_done = self.todo_done_open;
        let mut rows = open;
        if show_done {
            rows.extend(done.into_iter().map(|t| (t, false)));
        }
        let mut count = evs.len() + rows.len() + if done_n > 0 { 1 } else { 0 };
        let mut toggle_y: Option<f32> = None;
        for (i, (t, late)) in rows.iter().enumerate() {
            if i == open_n && done_n > 0 {
                toggle_y = Some(y);
                y += step;
            }
            let r = rect(lr.left, y, lr.right - lr.left - 8.0, rowh);
            y += step;
            if r.bottom < lr.top || r.top > lr.bottom {
                continue;
            }
            let hov = self.mouse_in(r);
            let late = *late && !t.done;
            self.gfx.fill_rr(r, 12.0, if late { rgba(RED, if hov { 0.16 } else { 0.1 }) } else { th.ov(if hov { 0.09 } else { 0.05 }) });
            let cb = rect(r.left + 10.0, r.top + 10.0, 20.0, 20.0);
            if t.done {
                self.gfx.circle(cb.left + 10.0, cb.top + 10.0, 10.0, th.acc(1.0));
                self.gfx.icon('\u{E73E}', cb, 10.0, th.on_acc());
            } else {
                let rc = if late { rgba(RED, 0.8) } else { th.ov(if self.mouse_in(cb) { 0.6 } else { 0.35 }) };
                self.gfx.ring(cb.left + 10.0, cb.top + 10.0, 9.0, rc, 1.6);
            }
            self.hot(cb, 0, HotKind::Button);
            if self.take_click(cb) {
                self.tasks.toggle(t.id);
            }
            let mut tx = r.left + 42.0;
            let badge = if late && t.date != today_key {
                chrono::NaiveDate::parse_from_str(&t.date, "%Y-%m-%d").map(|d| format!("{} {}", d.day(), tr(AYLAR[d.month0() as usize]).chars().take(3).collect::<String>())).unwrap_or_default()
            } else {
                t.time.clone()
            };
            if !badge.is_empty() {
                let tb = rect(tx, r.top + 9.0, 56.0, 22.0);
                let col = if late { rgba(RED, 0.22) } else { th.acc(if t.done { 0.1 } else { 0.22 }) };
                self.gfx.fill_rr(tb, 11.0, col);
                self.gfx.text(&badge, tb, 11.0, 700, if late { rgba(RED, 1.0) } else { th.acc(if t.done { 0.5 } else { 1.0 }) }, Align::Center);
                tx += 66.0;
            }
            let tc = if late { rgba(RED, 0.95) } else { th.text(if t.done { 0.42 } else { 0.95 }) };
            self.gfx.text_raw(&t.text, rect(tx, r.top, r.right - tx - 40.0, rowh), 12.5, 500, tc, Align::Left);
            if t.done {
                let tw = self.gfx.measure_raw(&t.text, 12.5, 500).min(r.right - tx - 40.0);
                self.gfx.line(tx, r.top + rowh / 2.0 + 0.5, tx + tw, r.top + rowh / 2.0 + 0.5, th.text(0.42), 1.0);
            }
            if hov && self.icon_button(rect(r.right - 34.0, r.top + 6.0, 28.0, 28.0), '\u{E74D}', Btn::Ghost) {
                self.tasks.delete(t.id);
            }
        }
        if done_n > 0 && toggle_y.is_none() {
            toggle_y = Some(y);
        }
        if let Some(ty) = toggle_y {
            let r = rect(lr.left, ty, lr.right - lr.left - 8.0, 32.0);
            if self.mouse_in(r) {
                self.gfx.fill_rr(r, 10.0, th.ov(0.06));
            }
            let arrow = if show_done { '\u{E70E}' } else { '\u{E70D}' };
            self.gfx.icon(arrow, rect(r.left + 10.0, r.top, 20.0, 32.0), 10.0, th.muted(1.0));
            self.gfx.text(&format!("{done_n} tamamlandı"), rect(r.left + 36.0, r.top, 200.0, 32.0), 11.5, 650, th.muted(1.0), Align::Left);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                self.todo_done_open = !self.todo_done_open;
            }
        }
        if done_n == 0 {
            count = count.max(1);
        }
        self.end_scroll(SC_TASKS, lr, count as f32 * step);
    }

    fn add_agenda(&mut self, t: &str) {
        if let Some((d, rest)) = parse_day(t, Local::now().date_naive()) {
            if !rest.trim().is_empty() {
                self.tasks.add(&rest, d);
                self.cal_day = d;
                let when = format!("{} {} {}", d.day(), tr(AYLAR[d.month0() as usize]), tr(GUNLER_UZUN[d.weekday().num_days_from_monday() as usize]));
                self.notify_user("Eklendi", &format!("{when} · {}", crate::stores::split_time(&rest).1), '\u{EC92}');
                return;
            }
        }
        let low = t.to_lowercase();
        let relative = ["dk", "dak", "saat", "sa ", "sn", "min", "hour", "sec"].iter().any(|k| low.contains(k));
        if relative {
            if let Some((at, msg)) = crate::stores::parse_reminder(t) {
                if let Some(dt) = Local.timestamp_opt(at, 0).single() {
                    self.tasks.add(&format!("{:02}:{:02} {}", dt.hour(), dt.minute(), msg), dt.date_naive());
                    self.cal_day = dt.date_naive();
                    self.notify_user("Eklendi", &format!("{} {:02}:{:02} · {msg}", if dt.date_naive() == Local::now().date_naive() { "Bugün" } else { "Yarın" }, dt.hour(), dt.minute()), '\u{EC92}');
                    return;
                }
            }
        }
        self.tasks.add(t, self.cal_day);
    }

    pub fn page_timer(&mut self, c: Rect) {
        let th = self.th;
        let mid = (c.left + c.right) / 2.0;
        if let Some(i) = self.segmented(rect(mid - 140.0, c.top, 280.0, 32.0), &["Zamanlayıcı", "Kronometre"], self.timer_mode as usize) {
            self.timer_mode = i as u8;
        }
        if self.timer_mode == 0 {
            let rem = self.cd.remaining();
            let done = self.cd.done_at.is_some();
            let big = if done { "00:00".to_string() } else { crate::stores::fmt_clock(rem, false) };
            let col = if done { rgba(th.t.accent2, 0.6 + 0.4 * (self.t * 5.0).sin().abs()) } else { th.text(1.0) };
            self.gfx.text(&big, rect(c.left, c.top + 42.0, c.right - c.left, 60.0), 52.0, 750, col, Align::Center);
            let frac = if self.cd.total > 0.0 { (rem / self.cd.total) as f32 } else { 0.0 };
            self.bar_col(rect(mid - 180.0, c.top + 108.0, 360.0, 6.0), frac, th.accent);
            if self.cd.running() || done {
                self.set_continuous();
            }
            let presets: [(f64, &str); 6] = [(1.0, "1 dk"), (5.0, "5 dk"), (10.0, "10 dk"), (15.0, "15 dk"), (25.0, "25 dk"), (60.0, "1 saat")];
            let pw = 62.0;
            let row_w = 6.0 * pw + 5.0 * 8.0 + 12.0 + 150.0;
            let mut x = mid - row_w / 2.0;
            for (m, label) in presets {
                let sel = (self.cd.total - m * 60.0).abs() < 0.5;
                if self.button(rect(x, c.top + 128.0, pw, 32.0), label, Btn::Chip(sel)) {
                    self.cd.start(m * 60.0);
                }
                x += pw + 8.0;
            }
            let f = rect(x + 4.0, c.top + 128.0, 150.0, 32.0);
            let (submit, _) = self.text_field(ID_TIMER_IN, f, "Özel: 7:30, 90sn", false, false);
            if submit {
                let t = self.edit_text(ID_TIMER_IN);
                match crate::stores::parse_duration(&t) {
                    Some(s) if s >= 1.0 => {
                        self.cd.start(s);
                        self.edit_mut(ID_TIMER_IN, false).clear();
                        self.set_focus(None);
                    }
                    _ => self.notify_user("Sayaç", "Süreyi anlayamadım. Örnek: 7:30 ya da 12", '\u{E916}'),
                }
            }
            let cy = c.top + 206.0;
            if self.round_btn(mid - 72.0, cy, 22.0, '\u{E72C}', false) {
                self.cd.reset();
            }
            if self.round_btn(mid, cy, 30.0, if self.cd.running() { I_PAUSE } else { I_PLAY }, true) {
                self.cd.toggle();
            }
            if self.round_btn(mid + 72.0, cy, 22.0, '\u{E710}', false) {
                self.cd.add(60.0);
            }
            self.tip(rect(mid + 50.0, cy - 22.0, 44.0, 44.0), "1 dakika ekle");
            self.tip(rect(mid - 94.0, cy - 22.0, 44.0, 44.0), "Sıfırla");
        } else {
            let el = self.sw.elapsed();
            let running = self.sw.start.is_some();
            let s = crate::stores::fmt_clock(el, true);
            self.gfx.text(&s, rect(c.left, c.top + 42.0, c.right - c.left, 60.0), 52.0, 750, th.text(1.0), Align::Center);
            if running {
                self.set_continuous();
            }
            let laps = self.sw.laps.clone();
            if laps.is_empty() {
                self.gfx.text("Tur eklemek için bayrağa bas", rect(c.left, c.top + 112.0, c.right - c.left, 40.0), 12.0, 400, th.muted(0.9), Align::Center);
            } else {
                let n = laps.len();
                let show = n.min(4);
                let cw = 132.0;
                let mut x = mid - (show as f32 * (cw + 8.0) - 8.0) / 2.0;
                for i in 0..show {
                    let prev = laps.get(i + 1).copied().unwrap_or(0.0);
                    let r = rect(x, c.top + 112.0, cw, 44.0);
                    self.gfx.fill_rr(r, 12.0, th.ov(if i == 0 { 0.1 } else { 0.05 }));
                    self.gfx.text(&format!("Tur {}", n - i), rect(r.left, r.top + 5.0, cw, 16.0), 10.5, 600, th.muted(1.0), Align::Center);
                    self.gfx.text(&format!("+{}", crate::stores::fmt_clock(laps[i] - prev, true)), rect(r.left, r.top + 21.0, cw, 18.0), 12.5, 700, th.acc(1.0), Align::Center);
                    x += cw + 8.0;
                }
            }
            let cy = c.top + 206.0;
            if self.round_btn(mid - 72.0, cy, 22.0, '\u{E72C}', false) {
                self.sw.reset();
            }
            if self.round_btn(mid, cy, 30.0, if running { I_PAUSE } else { I_PLAY }, true) {
                self.sw.toggle();
            }
            if self.round_btn(mid + 72.0, cy, 22.0, '\u{E7C1}', false) && running {
                self.sw.lap();
            }
            self.tip(rect(mid + 50.0, cy - 22.0, 44.0, 44.0), "Tur");
            self.tip(rect(mid - 94.0, cy - 22.0, 44.0, 44.0), "Sıfırla");
        }
    }

    pub fn page_notes(&mut self, c: Rect) {
        let th = self.th;
        let n = self.notes.list.len();
        let idx = self.note_sel.and_then(|id| self.notes.list.iter().position(|x| x.id == id));
        let mut go: Option<usize> = None;
        if n > 1 {
            if self.icon_button(rect(c.left, c.top, 30.0, 30.0), '\u{E76B}', Btn::Normal) {
                go = Some(idx.map(|i| if i == 0 { n - 1 } else { i - 1 }).unwrap_or(0));
            }
            if self.icon_button(rect(c.left + 36.0, c.top, 30.0, 30.0), '\u{E76C}', Btn::Normal) {
                go = Some(idx.map(|i| (i + 1) % n).unwrap_or(0));
            }
        }
        let tx = if n > 1 { c.left + 78.0 } else { c.left + 2.0 };
        let title = idx.map(|i| self.notes.list[i].title()).unwrap_or_else(|| tr("Yeni not").into_owned());
        self.gfx.text_raw(&title, rect(tx, c.top, 300.0, 18.0), 13.5, 700, th.text(1.0), Align::Left);
        let sub = match idx {
            Some(i) => format!("Not {} / {}", i + 1, n),
            None if n == 0 => "Henüz not yok".to_string(),
            None => format!("{n} not"),
        };
        self.gfx.text(&sub, rect(tx, c.top + 17.0, 300.0, 14.0), 10.5, 500, th.muted(1.0), Align::Left);
        if self.button_icon(rect(c.right - 196.0, c.top, 104.0, 30.0), Some('\u{E710}'), "Yeni not", Btn::Accent) {
            self.notes.maybe_save(true);
            let id = self.notes.new_note();
            self.note_sel = Some(id);
            self.edit_mut(ID_NOTE, true).clear();
            self.set_focus(Some(ID_NOTE));
        }
        if self.icon_button(rect(c.right - 84.0, c.top, 38.0, 30.0), '\u{E8C8}', Btn::Normal) {
            crate::clip::set_text(&self.edit_text(ID_NOTE));
            self.notify_user("Not kopyalandı", "", '\u{E8C8}');
        }
        self.tip(rect(c.right - 84.0, c.top, 38.0, 30.0), "Kopyala");
        let del = rect(c.right - 38.0, c.top, 38.0, 30.0);
        if self.icon_button(del, '\u{E74D}', Btn::Normal) {
            if let Some(id) = self.note_sel {
                self.notes.delete(id);
                self.notes.maybe_save(true);
                go = if self.notes.list.is_empty() { None } else { Some(0) };
                if go.is_none() {
                    self.note_sel = None;
                    self.edit_mut(ID_NOTE, true).clear();
                }
            }
        }
        self.tip(del, "Sil");
        if let Some(i) = go {
            self.notes.maybe_save(true);
            if let Some(nn) = self.notes.list.get(i).cloned() {
                self.note_sel = Some(nn.id);
                self.edit_mut(ID_NOTE, true).set(&nn.text);
            }
        }
        let er = rect(c.left, c.top + 40.0, c.right - c.left, c.bottom - c.top - 64.0);
        let (_, changed) = self.text_field(ID_NOTE, er, "Aklına geleni yaz… Otomatik kaydedilir.", true, false);
        if changed {
            let t = self.edit_text(ID_NOTE);
            match self.note_sel {
                Some(id) if self.notes.list.iter().any(|n| n.id == id) => self.notes.update(id, &t),
                _ => {
                    let id = self.notes.new_note();
                    self.note_sel = Some(id);
                    self.notes.update(id, &t);
                }
            }
        }
        let words = self.edit_text(ID_NOTE).split_whitespace().count();
        self.gfx.text(&format!("{words} kelime"), rect(c.left + 4.0, c.bottom - 22.0, 200.0, 18.0), 11.0, 500, th.muted(0.9), Align::Left);
        let saved = if self.notes.dirty.is_some() { "Kaydediliyor…" } else { "✓ Kaydedildi" };
        self.gfx.text(saved, rect(c.right - 204.0, c.bottom - 22.0, 200.0, 18.0), 11.0, 500, th.muted(0.9), Align::Right);
    }
}

fn fold_tr(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'ı' | 'i' | 'î' => 'i',
            'ğ' => 'g',
            'ü' | 'û' => 'u',
            'ş' => 's',
            'ö' => 'o',
            'ç' => 'c',
            'â' => 'a',
            c => c,
        })
        .filter(|c| c.is_alphanumeric() || *c == '/' || *c == '.')
        .collect()
}

pub fn parse_day(text: &str, today: chrono::NaiveDate) -> Option<(chrono::NaiveDate, String)> {
    use chrono::Duration as D;
    let words: Vec<&str> = text.split_whitespace().collect();
    let f: Vec<String> = words.iter().map(|w| fold_tr(w)).collect();
    const DAYS: [(&str, u32); 7] = [("pazartesi", 0), ("cumartesi", 5), ("carsamba", 2), ("persembe", 3), ("sali", 1), ("cuma", 4), ("pazar", 6)];
    const MONTHS: [&str; 12] = ["oca", "sub", "mar", "nis", "may", "haz", "tem", "agu", "eyl", "eki", "kas", "ara"];
    const DAYS_EN: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    const MONTHS_EN: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let mut used = vec![false; words.len()];
    let mut date: Option<chrono::NaiveDate> = None;
    let next_week = f.iter().position(|w| w.starts_with("haftaya") || w == "gelecekhafta");
    let next_en = f.iter().zip(f.iter().skip(1)).position(|(a, b)| a == "next" && (b == "week" || DAYS_EN.contains(&b.as_str())));
    if let Some(i) = next_en {
        used[i] = true;
        if f[i + 1] == "week" {
            used[i + 1] = true;
        }
    }
    let next_week = next_week.or(next_en);
    for i in 0..f.len() {
        if date.is_some() {
            break;
        }
        let w = f[i].as_str();
        if w.starts_with("bugun") || w == "today" {
            date = Some(today);
            used[i] = true;
        } else if w.starts_with("yarindan") && f.get(i + 1).map(|x| x.starts_with("sonra")).unwrap_or(false) {
            date = Some(today + D::days(2));
            used[i] = true;
            used[i + 1] = true;
        } else if w.starts_with("yarin") || w == "tomorrow" {
            date = Some(today + D::days(1));
            used[i] = true;
        } else if (w == "obur" || w == "obursu") && f.get(i + 1).map(|x| x.starts_with("gun")).unwrap_or(false) {
            date = Some(today + D::days(2));
            used[i] = true;
            used[i + 1] = true;
        } else if let Some(wd) = DAYS.iter().find(|(d, _)| w.starts_with(d)).map(|d| d.1).or_else(|| DAYS_EN.iter().position(|d| w == *d).map(|i| i as u32)) {
            let cur = today.weekday().num_days_from_monday();
            let mut ahead = (wd as i64 - cur as i64).rem_euclid(7);
            if next_week.is_some() {
                ahead += 7;
            }
            date = Some(today + D::days(ahead));
            used[i] = true;
            if f.get(i + 1).map(|x| x.starts_with("gun")).unwrap_or(false) {
                used[i + 1] = true;
            }
            if i > 0 && f[i - 1] == "on" {
                used[i - 1] = true;
            }
        } else if let Ok(n) = w.parse::<i64>() {
            let nx = f.get(i + 1).map(String::as_str).unwrap_or("");
            let after = f.get(i + 2).map(|x| x.starts_with("sonra")).unwrap_or(false);
            let unit = match nx {
                "day" | "days" => 1,
                "week" | "weeks" => 7,
                _ => 0,
            };
            if unit > 0 && i > 0 && f[i - 1] == "in" && (1..=365).contains(&(n * unit)) {
                date = Some(today + D::days(n * unit));
                used[i - 1] = true;
                used[i] = true;
                used[i + 1] = true;
            } else if (1..=365).contains(&n) && nx.starts_with("gun") && after {
                date = Some(today + D::days(n));
                used[i] = true;
                used[i + 1] = true;
                used[i + 2] = true;
            } else if (1..=52).contains(&n) && nx.starts_with("hafta") && after {
                date = Some(today + D::days(7 * n));
                used[i] = true;
                used[i + 1] = true;
                used[i + 2] = true;
            } else if (1..=31).contains(&n) && nx.len() >= 3 {
                if let Some(m) = MONTHS.iter().position(|m| nx.starts_with(m)).or_else(|| MONTHS_EN.iter().position(|m| nx.starts_with(m))) {
                    let mut d = chrono::NaiveDate::from_ymd_opt(today.year(), m as u32 + 1, n as u32);
                    if let Some(x) = d {
                        if x < today {
                            d = chrono::NaiveDate::from_ymd_opt(today.year() + 1, m as u32 + 1, n as u32);
                        }
                    }
                    if d.is_some() {
                        date = d;
                        used[i] = true;
                        used[i + 1] = true;
                    }
                }
            }
        } else if w.contains('/') || w.matches('.').count() == 2 {
            let p: Vec<&str> = w.split(['/', '.']).filter(|x| !x.is_empty()).collect();
            if p.len() >= 2 {
                if let (Ok(d), Ok(m)) = (p[0].parse::<u32>(), p[1].parse::<u32>()) {
                    let y = p.get(2).and_then(|y| y.parse::<i32>().ok()).map(|y| if y < 100 { 2000 + y } else { y });
                    let mut dt = chrono::NaiveDate::from_ymd_opt(y.unwrap_or(today.year()), m, d);
                    if y.is_none() {
                        if let Some(x) = dt {
                            if x < today {
                                dt = chrono::NaiveDate::from_ymd_opt(today.year() + 1, m, d);
                            }
                        }
                    }
                    if dt.is_some() {
                        date = dt;
                        used[i] = true;
                    }
                }
            }
        }
    }
    if date.is_none() {
        if let Some(i) = next_week {
            date = Some(today + D::days(7));
            used[i] = true;
        }
    } else if let Some(i) = next_week {
        used[i] = true;
    }
    let d = date?;
    let rest: Vec<&str> = words.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, w)| *w).collect();
    Some((d, rest.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::parse_day;
    use chrono::NaiveDate;

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    #[test]
    fn gunler() {
        let t = d(2026, 12, 16);
        assert_eq!(parse_day("cuma kira öde", t), Some((d(2026, 12, 18), "kira öde".into())));
        assert_eq!(parse_day("yarın 9:00 spor", t), Some((d(2026, 12, 17), "9:00 spor".into())));
        assert_eq!(parse_day("Çarşamba toplantı", t), Some((t, "toplantı".into())));
        assert_eq!(parse_day("haftaya pazartesi dişçi", t), Some((d(2026, 12, 28), "dişçi".into())));
        assert_eq!(parse_day("3 gün sonra fatura", t), Some((d(2026, 12, 19), "fatura".into())));
        assert_eq!(parse_day("15 mart doğum günü", t), Some((d(2027, 3, 15), "doğum günü".into())));
        assert_eq!(parse_day("20/12 sınav", t), Some((d(2026, 12, 20), "sınav".into())));
        assert_eq!(parse_day("14.30 toplantı", t), None);
        assert_eq!(parse_day("cumartesi pazar", t).map(|x| x.0), Some(d(2026, 12, 19)));
        assert_eq!(parse_day("süt al", t), None);
        assert_eq!(parse_day("friday rent", t), Some((d(2026, 12, 18), "rent".into())));
        assert_eq!(parse_day("tomorrow 9:00 gym", t), Some((d(2026, 12, 17), "9:00 gym".into())));
        assert_eq!(parse_day("next monday dentist", t), Some((d(2026, 12, 28), "dentist".into())));
        assert_eq!(parse_day("next week report", t), Some((d(2026, 12, 23), "report".into())));
        assert_eq!(parse_day("in 3 days bill", t), Some((d(2026, 12, 19), "bill".into())));
        assert_eq!(parse_day("15 march birthday", t), Some((d(2027, 3, 15), "birthday".into())));
        assert_eq!(parse_day("buy milk", t), None);
    }
}
