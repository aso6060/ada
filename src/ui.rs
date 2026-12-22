use crate::anim::smoothstep;
use crate::app::{App, PillMode, Tab, EXP_W, HEADER_H};
use crate::gfx::{inset, rect, rgba, Align, Rect};
use crate::theme::{GREEN, ORANGE, RED};
use crate::widgets::{mix3, HotKind};
use chrono::{Datelike, Local};

pub const I_PLAY: char = '\u{E768}';
pub const I_PAUSE: char = '\u{E769}';
pub const I_PREV: char = '\u{E892}';
pub const I_NEXT: char = '\u{E893}';
pub const I_VOL: char = '\u{E767}';
pub const I_MUTE: char = '\u{E74F}';
pub const I_MUSIC: char = '\u{E7F6}';

pub const AYLAR: [&str; 12] = ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];
pub const GUNLER: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];
pub const GUNLER_UZUN: [&str; 7] = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi", "Pazar"];

pub fn temp_color(t: f32) -> [f32; 3] {
    if t < 60.0 {
        GREEN
    } else if t < 80.0 {
        ORANGE
    } else {
        RED
    }
}

impl App {
    pub fn draw(&mut self, radius: f32) {
        if self.ghost && self.open.pos < 0.01 && self.drop_hover.is_none() {
            return;
        }
        let isl = self.island;
        let th = self.th;
        let o = self.open.pos.clamp(0.0, 1.0);

        let top = mix3(th.t.pill.0, th.t.bg.0, o);
        let bot = mix3(th.t.pill.1, th.t.bg.1, o);
        let pa = th.alpha.max(0.96);
        let a = pa + (th.alpha - pa) * o;
        let (top, bot) = if self.pill_mode == PillMode::Music && self.cfg.art_colors && self.art_color.is_some() && o < 1.0 {
            let tint = self.music_tint();
            let k = 0.22 * (1.0 - o);
            (mix3(top, tint, k), mix3(bot, tint, k * 0.6))
        } else {
            (top, bot)
        };
        if self.notch_on {
            let rr = radius.min((isl.bottom - isl.top) / 2.0);
            let body = Rect { top: isl.top - rr, ..isl };
            self.gfx.fill_rr_grad(body, rr, rgba(top, a), rgba(bot, a));
            let fl = ((isl.bottom - isl.top) * 0.5).clamp(0.0, 10.0);
            let c = rgba(top, a);
            if fl >= 2.0 {
                for side in [-1.0f32, 1.0] {
                    let x0 = if side < 0.0 { isl.left } else { isl.right };
                    let mut pts = vec![(x0, isl.top), (x0, isl.top + fl)];
                    for i in 0..=10 {
                        let ang = (i as f32 / 10.0) * std::f32::consts::FRAC_PI_2;
                        pts.push((x0 + side * fl - side * fl * ang.cos(), isl.top + fl - fl * ang.sin()));
                    }
                    self.gfx.polygon(&pts, c);
                }
            }
        } else {
            self.gfx.fill_rr_grad(isl, radius, rgba(top, a), rgba(bot, a));
            let edge = if th.t.dark { 0.05 + 0.06 * o } else { 0.14 };
            self.gfx.stroke_rr(inset(isl, 0.5), radius, th.ov(edge), 1.0);
        }

        if self.pill_mode == PillMode::Tucked && o < 0.01 {
            return;
        }

        self.gfx.clip(isl);
        let a_pill = 1.0 - smoothstep(0.0, 0.3, o);
        let a_exp = smoothstep(0.45, 1.0, o);
        if a_pill > 0.01 {
            self.ui.enabled = false;
            self.gfx.alpha = a_pill;
            let ps = self.cfg.pill_scale.clamp(70, 160) as f32 / 100.0;
            let cx = (isl.left + isl.right) / 2.0;
            let (w, h) = ((isl.right - isl.left) / ps, (isl.bottom - isl.top) / ps);
            let r = Rect { left: cx - w / 2.0, top: isl.top, right: cx + w / 2.0, bottom: isl.top + h };
            if (ps - 1.0).abs() > 0.01 {
                self.gfx.transform(Some((ps, cx, isl.top)));
            }
            self.draw_pill(r);
            self.gfx.transform(None);
        }
        if a_exp > 0.01 {
            self.gfx.alpha = a_exp;
            self.ui.enabled = a_exp > 0.6 && self.expanded;
            let x0 = (isl.left + isl.right) / 2.0 - EXP_W / 2.0;
            let y0 = isl.top;
            self.draw_header(x0, y0);
            let c = rect(x0 + 18.0, y0 + HEADER_H, EXP_W - 36.0, self.tab_h());
            match self.tab {
                Tab::Weather => self.page_weather(c),
                Tab::Sport => self.page_sport(c),
                Tab::Media => self.page_media(c),
                Tab::Agenda => self.page_agenda(c),
                Tab::Timer => self.page_timer(c),
                Tab::Water => self.page_water(c),
                Tab::Notes => self.page_notes(c),
                Tab::Assist => self.page_assist(c),
                Tab::Clip => self.page_clip(c),
                Tab::Capture => self.page_capture(c),
                Tab::Device => self.page_device(c),
                Tab::Find => self.page_find(c),
                Tab::Tasks => self.page_tasks(c),
                Tab::Shelf => self.page_shelf(c),
                Tab::Notices => self.page_notices(c),
                Tab::Screen => self.page_screen(c),
                Tab::Walls => self.page_walls(c),
                Tab::Demo => self.page_demo(c),
                Tab::Settings => self.page_settings(c),
            }
            self.draw_tooltip();
        }
        self.gfx.alpha = 1.0;
        self.ui.enabled = false;
        self.gfx.unclip();
    }

    fn pill_weather(&mut self, right: f32, t: f32, h: f32) -> f32 {
        let w = self.shared.weather.lock().unwrap().clone();
        if !w.loaded || (w.error && w.hours.is_empty()) {
            return 0.0;
        }
        let (emo, _) = crate::weather::describe(w.code, w.day);
        let temp = self.cfg.fmt_temp(w.temp);
        let tw = self.gfx.measure(&temp, 13.0, 600);
        let ps = self.cfg.pill_scale.clamp(70, 160) as f32 / 100.0;
        let cx = (self.island.left + self.island.right) / 2.0;
        let to_s = |x: f32, y: f32| (cx + (x - cx) * ps, self.island.top + (y - self.island.top) * ps);
        let (x0, y0) = to_s(right - tw - 24.0, t);
        let (x1, y1) = to_s(right + 4.0, t + h);
        self.pill_weather_r = Rect { left: x0, top: y0, right: x1, bottom: y1 };
        self.gfx.text(&temp, rect(right - tw, t, tw + 2.0, h), 13.0, 600, self.th.text(0.95), Align::Left);
        self.gfx.emoji(emo, rect(right - tw - 22.0, t, 20.0, h), 13.0);
        tw + 24.0
    }

    fn draw_pill(&mut self, isl: Rect) {
        let th = self.th;
        let (l, t, r, b) = (isl.left, isl.top, isl.right, isl.bottom);
        let h = b - t;
        let cy = t + h / 2.0;
        let accent = th.accent;
        let now = Local::now();
        self.pill_weather_r = Rect::default();
        let clock = if self.cfg.show_seconds { now.format("%H:%M:%S").to_string() } else { now.format("%H:%M").to_string() };
        let (l, r) = if self.privacy_dots_on() {
            let (mic, cam) = {
                let p = self.shared.privacy.lock().unwrap();
                (!p.mic.is_empty(), !p.cam.is_empty())
            };
            let x = r - 12.0;
            if cam {
                self.gfx.circle(x, cy - if mic { 4.0 } else { 0.0 }, 3.0, rgba(GREEN, 1.0));
            }
            if mic {
                self.gfx.circle(x, cy + if cam { 4.0 } else { 0.0 }, 3.0, rgba(ORANGE, 1.0));
            }
            (l, r - 14.0)
        } else {
            (l, r)
        };
        match self.pill_mode {
            PillMode::Tucked => {}
            PillMode::Flash | PillMode::Water | PillMode::LowBat | PillMode::Goal | PillMode::Charging | PillMode::Recording | PillMode::Job | PillMode::Meeting => {
                self.draw_pill_extra(rect(l, t, r - l, h));
            }
            PillMode::Peek => {
                let (text, icon) = self.peek.as_ref().map(|p| (p.0.clone(), p.2)).unwrap_or_default();
                let ir = rect(l + 8.0, t + 6.0, h - 12.0, h - 12.0);
                self.gfx.fill_rr_grad(ir, (h - 12.0) * 0.3, th.acc(1.0), rgba(mix3(accent, [0.0; 3], 0.25), 1.0));
                if icon == '\u{E7FC}' {
                    self.ball(l + 8.0 + (h - 12.0) / 2.0, cy, 6.5, rgba([1.0; 3], 1.0));
                } else {
                    self.gfx.icon(icon, ir, 11.0, th.on_acc());
                }
                self.gfx.text(&text, rect(l + h + 4.0, t, r - l - h - 16.0, h), 12.5, 550, th.text(1.0), Align::Left);
            }
            PillMode::Volume => {
                let (v, _muted, icon) = match (self.bright_osd, self.vol) {
                    (Some((bv, bt)), Some((_, _, vt))) if bt > vt => (bv, false, '\u{E706}'),
                    (Some((bv, _)), None) => (bv, false, '\u{E706}'),
                    (_, Some((v, m, _))) => (v, m, if m || v == 0.0 { I_MUTE } else { I_VOL }),
                    _ => (0.0, false, I_VOL),
                };
                self.gfx.icon(icon, rect(l + 12.0, t, 24.0, h), 14.0, th.text(1.0));
                let bar = rect(l + 44.0, cy - 3.0, (r - l) - 100.0, 6.0);
                self.gfx.fill_rr(bar, 3.0, th.ov(0.18));
                let fw = (bar.right - bar.left) * v;
                self.gfx.fill_rr(Rect { right: bar.left + fw.max(6.0), ..bar }, 3.0, rgba(self.osd_col(), 1.0));
                self.gfx.text(&format!("{}", (v * 100.0).round()), rect(r - 50.0, t, 38.0, h), 13.0, 600, th.text(1.0), Align::Right);
            }
            PillMode::Timer => {
                let extra = self.running_timers_count().saturating_sub(1);
                let (label, frac, done) = if let Some(cd) = self.active_timer() {
                    let rem = cd.remaining();
                    let done = cd.done_at.is_some();
                    let txt = if done { "Süre doldu!".to_string() } else { crate::stores::fmt_clock(rem, false) };
                    (txt, if cd.total > 0.0 { (rem / cd.total) as f32 } else { 0.0 }, done)
                } else {
                    (crate::stores::fmt_clock(self.sw.elapsed(), false), 1.0, false)
                };
                self.gfx.fill_rr(rect(l + 18.0, b - 5.0, r - l - 36.0, 2.5), 1.25, th.ov(0.12));
                self.gfx.fill_rr(rect(l + 18.0, b - 5.0, ((r - l - 36.0) * frac).max(2.5), 2.5), 1.25, th.acc(1.0));
                self.gfx.icon('\u{E916}', rect(l + 10.0, t, 22.0, h), 13.0, th.acc(1.0));
                let col = if done {
                    let p = 0.5 + 0.5 * (self.t * 6.0).sin().abs();
                    self.set_continuous();
                    rgba(th.t.accent2, p)
                } else {
                    th.text(1.0)
                };
                let right_pad = if extra > 0 { 40.0 } else { 10.0 };
                self.gfx.text(&label, rect(l + 30.0, t, r - l - 30.0 - right_pad, h), 15.0, 650, col, Align::Center);
                if extra > 0 {
                    let br = rect(r - 38.0, t + 7.0, 28.0, h - 14.0);
                    self.gfx.fill_rr(br, 7.0, th.acc(0.24));
                    self.gfx.text(&format!("+{extra}"), br, 10.5, 750, th.acc(1.0), Align::Center);
                }
            }
            PillMode::Match => {
                if let Some(m) = self.live_mine() {
                    let pulse = 0.55 + 0.45 * (self.t * 3.0).sin().abs();
                    self.gfx.circle(l + 14.0, cy, 3.8, rgba(RED, pulse));
                    self.set_continuous();
                    let mid = (l + r) / 2.0 - 8.0;
                    let hs = if m.home_short.is_empty() { m.home.clone() } else { m.home_short.clone() };
                    let as_ = if m.away_short.is_empty() { m.away.clone() } else { m.away_short.clone() };
                    self.team_logo(rect(mid - 108.0, cy - 9.0, 18.0, 18.0), &m.home_id, &m.home);
                    self.gfx.text(&hs, rect(mid - 86.0, t, 54.0, h), 12.5, 650, th.text(1.0), Align::Right);
                    self.gfx.text(&format!("{} - {}", m.hs, m.as_), rect(mid - 30.0, t, 60.0, h), 14.5, 750, th.text(1.0), Align::Center);
                    self.gfx.text(&as_, rect(mid + 32.0, t, 54.0, h), 12.5, 650, th.text(1.0), Align::Left);
                    self.team_logo(rect(mid + 90.0, cy - 9.0, 18.0, 18.0), &m.away_id, &m.away);
                    let clk = if m.detail == "İY" { "İY".to_string() } else { m.clock };
                    self.gfx.text(&clk, rect(r - 48.0, t, 38.0, h), 11.5, 650, rgba(GREEN, 1.0), Align::Right);
                }
            }
            PillMode::Music => {
                let (title, artist, playing, art_ver, art, lyric) = {
                    let m = self.shared.media.lock().unwrap();
                    let pos = m.live_position();
                    let lyric = if self.cfg.pill_lyrics {
                        m.lyrics.as_ref().and_then(|l| l.line_at(pos).map(|i| l.synced[i].1.clone())).filter(|s| !s.is_empty())
                    } else {
                        None
                    };
                    (m.title.clone(), m.artist.clone(), m.playing, m.art_ver, m.art.clone(), lyric)
                };
                self.sync_art(art_ver, art);
                self.gfx.text(&clock, rect(l + 15.0, t, 80.0, h), 13.0, 650, th.text(1.0), Align::Left);
                let cw = self.gfx.measure(&clock, 13.0, 650);
                let ax = l + 15.0 + cw + 10.0;
                let ar = rect(ax, t + 7.0, h - 14.0, h - 14.0);
                if let Some((_, bmp, bw, bh)) = &self.art {
                    let (bmp, bw, bh) = (bmp.clone(), *bw as f32, *bh as f32);
                    let s = bw.min(bh);
                    let src = rect((bw - s) / 2.0, (bh - s) / 2.0, s, s);
                    self.gfx.image_rr_src(&bmp, ar, 5.0, Some(src));
                } else {
                    self.gfx.fill_rr(ar, 5.0, th.ov(0.12));
                    self.gfx.icon(I_MUSIC, ar, 10.0, th.text(0.8));
                }
                let ww = self.pill_weather(r - 15.0, t, h);
                let bx = r - 15.0 - ww - (if ww > 0.0 { 10.0 } else { 0.0 }) - 18.0;
                for i in 0..4 {
                    let fi = i as f32;
                    let amp = if playing && self.cfg.music_bars {
                        0.35 + 0.65 * (0.5 + 0.5 * (self.t * (5.0 + fi * 1.7) + fi * 1.3).sin()) * (0.6 + 0.4 * (self.t * 2.3 + fi).sin().abs())
                    } else {
                        0.25
                    };
                    let bh = 4.0 + 11.0 * amp;
                    self.gfx.fill_rr(rect(bx + fi * 4.5, cy - bh / 2.0, 2.8, bh), 1.4, rgba(self.music_tint(), 1.0));
                }
                if playing && self.cfg.music_bars {
                    self.set_continuous();
                }
                let label = match lyric {
                    Some(l) => {
                        self.set_continuous();
                        l
                    }
                    None if artist.is_empty() => title,
                    None => format!("{title} · {artist}"),
                };
                let tx = ar.right + 9.0;
                self.gfx.text_raw(&label, rect(tx, t, bx - 10.0 - tx, h), 12.0, 500, th.text(0.88), Align::Left);
            }
            PillMode::Idle if self.idle_empty => {}
            PillMode::Idle => {
                let temp = if self.cfg.pill_temps { self.shared.sys.lock().unwrap().cpu_temp } else { None };
                let bat = crate::platform::battery().filter(|b| b.0 <= 20 && !b.1);
                self.gfx.text(&clock, rect(l + 15.0, t, 90.0, h), 14.0, 650, th.text(1.0), Align::Left);
                let mut right = r - 15.0;
                let ww = self.pill_weather(right, t, h);
                if ww > 0.0 {
                    right -= ww + 12.0;
                }
                if let Some(tc) = temp {
                    let s = format!("{:.0}°", tc);
                    let tw = self.gfx.measure(&s, 12.0, 600);
                    self.gfx.text(&s, rect(right - tw, t, tw + 2.0, h), 12.0, 600, th.muted(1.0), Align::Left);
                    self.gfx.icon('\u{E9D9}', rect(right - tw - 18.0, t, 16.0, h), 10.0, rgba(temp_color(tc), 1.0));
                    right -= tw + 30.0;
                }
                if let Some((p, _)) = bat {
                    self.gfx.text(&format!("%{p}"), rect(right - 34.0, t, 34.0, h), 12.0, 600, rgba(RED, 1.0), Align::Right);
                    right -= 46.0;
                }
                if self.dnd_active() {
                    self.gfx.icon('\u{E708}', rect(right - 18.0, t, 18.0, h), 11.0, th.muted(1.0));
                    right -= 24.0;
                }
                let unread = self.unread_notices();
                if unread > 0 {
                    let br = rect(right - 24.0, cy - 9.0, 24.0, 18.0);
                    self.gfx.fill_rr(br, 9.0, rgba(RED, 0.9));
                    self.gfx.text(&unread.min(99).to_string(), br, 10.5, 700, rgba([1.0; 3], 1.0), Align::Center);
                    right -= 30.0;
                }
                if self.shared.update.lock().unwrap().available.is_some() {
                    self.gfx.icon('\u{E895}', rect(right - 20.0, t, 20.0, h), 12.0, th.acc(1.0));
                }
            }
        }
    }

    pub fn sync_art(&mut self, ver: u64, art: Option<std::sync::Arc<(u32, u32, Vec<u8>)>>) {
        if self.art.as_ref().map(|a| a.0) == Some(ver) {
            return;
        }
        self.art_color = art.as_ref().and_then(|a| crate::extras::dominant(&a.2, a.0, a.1)).map(|c| (ver, c));
        self.art = art.and_then(|a| self.gfx.make_bitmap(a.0, a.1, &a.2).map(|b| (ver, b, a.0, a.1)));
    }

    fn draw_header(&mut self, x0: f32, y0: f32) {
        let th = self.th;
        let now = Local::now();
        self.pill_weather_r = Rect::default();
        self.gfx.text(&now.format("%H:%M").to_string(), rect(x0 + 22.0, y0 + 10.0, 80.0, 20.0), 16.0, 750, th.text(1.0), Align::Left);
        let date = format!("{} {}", now.day(), crate::i18n::tr(AYLAR[now.month0() as usize]));
        self.gfx.text(&date, rect(x0 + 22.0, y0 + 29.0, 84.0, 16.0), 11.0, 500, th.muted(1.0), Align::Left);

        let tabs = self.visible_tabs();
        let lw = self.gfx.measure(self.tab.name(), 12.5, 650) + 14.0;
        let avail = EXP_W - 112.0 - 52.0;
        let n = tabs.len() as f32;
        let sel_w = if tabs.contains(&self.tab) { lw } else { 0.0 };
        let ts = ((avail - sel_w - (n - 1.0) * 5.0) / n).clamp(18.0, 28.0);
        let gap = if ts < 28.0 { 5.0 } else { 6.0 };
        let total = n * (ts + gap) - gap + sel_w;
        let mut x = x0 + 112.0 + ((avail - total) / 2.0).max(0.0);
        let ty = y0 + 12.0;
        for t in tabs {
            let sel = self.tab == t;
            let full = rect(x - 3.0, ty - 3.0, ts + 6.0 + if sel { lw } else { 0.0 }, ts + 6.0);
            let hov = self.mouse_in(full);
            let rr = (ts + 6.0) / 2.0 * 0.62;
            if sel {
                self.gfx.fill_rr(full, rr, th.ov(0.11));
            } else if hov {
                self.gfx.fill_rr(full, rr, th.ov(0.07));
            }
            let lift = if hov && !sel { 1.0 } else { 0.0 };
            let alpha = if sel || hov { 1.0 } else { 0.8 };
            self.icon_tile(rect(x, ty - lift, ts, ts), t.icon(), t.colors(), alpha);
            if sel {
                self.gfx.text(t.name(), rect(x + ts + 8.0, ty, lw, ts), 12.5, 650, th.text(1.0), Align::Left);
            } else {
                self.tip(full, t.name());
            }
            self.hot(full, 0, HotKind::Button);
            if self.take_click(full) {
                self.set_tab(t);
            }
            x += ts + gap + if sel { lw } else { 0.0 };
        }
        let pin = rect(x0 + EXP_W - 48.0, y0 + 12.0, 30.0, 28.0);
        let ic = if self.pinned { '\u{E840}' } else { '\u{E718}' };
        if self.icon_button(pin, ic, if self.pinned { crate::widgets::Btn::Chip(true) } else { crate::widgets::Btn::Ghost }) {
            self.pinned = !self.pinned;
        }
        self.tip(pin, if self.pinned { "Açık tutuluyor" } else { "Açık tut" });
    }
}
