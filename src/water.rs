use crate::anim::smoothstep;
use crate::app::{App, Tab, T_TRANSIENT};
use crate::gfx::{rect, rgba, Align, Rect};
use crate::platform;
use crate::widgets::{Btn, HotKind};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::SetTimer;

const WATER_TOP: [f32; 3] = [0.28, 0.84, 1.0];
const WATER_BOT: [f32; 3] = [0.06, 0.54, 0.94];
const WATER_FOAM: [f32; 3] = [0.80, 0.96, 1.0];
const GLASS_RIM: [f32; 3] = [0.86, 0.95, 1.0];

pub const WATER_ALERT_MS: u128 = 6500;
pub const LOWBAT_MS: u128 = 5500;
pub const GOAL_ALERT_MS: u128 = 7000;

#[derive(Clone)]
pub struct GoalAlert {
    pub scorer: String,
    pub scorer_id: String,
    pub home: String,
    pub home_short: String,
    pub home_id: String,
    pub away: String,
    pub away_short: String,
    pub away_id: String,
    pub hs: String,
    pub as_: String,
    pub home_scored: bool,
    pub at: Instant,
}

fn rot_pt(x: f32, y: f32, ox: f32, oy: f32, ang: f32) -> (f32, f32) {
    let (s, c) = ang.sin_cos();
    let (dx, dy) = (x - ox, y - oy);
    (ox + dx * c - dy * s, oy + dx * s + dy * c)
}

fn quad_bezier(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    (u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0, u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1)
}

impl App {
    pub fn trigger_water_alert(&mut self, preview: bool) {
        self.health.roll();
        if !preview {
            let body = if self.health.glasses >= self.health.goal {
                "Günlük hedefe ulaştın, yine de bir yudum iyi gelir".to_string()
            } else {
                format!("Bir bardak su iç ({}/{})", self.health.glasses, self.health.goal)
            };
            self.notices.push("Su", &body, '\u{E95E}');
            if !self.cfg.fs_alerts && self.game && self.cfg.game_quiet {
                self.missed += 1;
                return;
            }
            if self.dnd_active() {
                self.dnd_missed += 1;
                return;
            }
        }
        self.water_alert = Some(Instant::now());
        self.stowed = false;
        self.tucked = false;
        self.apply_visibility();
        if self.cfg.sounds {
            platform::sound(0);
        }
        unsafe {
            SetTimer(self.hwnd, T_TRANSIENT, (WATER_ALERT_MS + 150) as u32, None);
        }
        self.dirty = true;
    }

    pub fn drink_glass(&mut self) {
        self.health.roll();
        self.health.glasses = (self.health.glasses + 1).min(99);
        self.health.save();
        self.water_last = Instant::now();
        self.water_alert = None;
        self.dirty = true;
    }

    pub fn draw_water_pill(&mut self, r: Rect) {
        let th = self.th;
        let (l, t, rt) = (r.left, r.top, r.right);
        let h = r.bottom - r.top;
        let el = self.water_alert.map(|a| a.elapsed().as_secs_f32()).unwrap_or(0.0);
        self.set_continuous();

        let ax = l + 10.0;
        let ay = t + 4.0;
        let ah = (h - 8.0).max(36.0);
        let aw = 74.0;
        self.gfx.fill_rr_grad(rect(ax, ay, aw, ah), 14.0, rgba(WATER_TOP, 0.14), rgba(WATER_BOT, 0.04));

        let tilt_in = smoothstep(0.05, 0.75, el);
        let tilt_out = smoothstep(3.70, 4.45, el);
        let tilt_k = (tilt_in - tilt_out).clamp(0.0, 1.0);
        let angle = tilt_k * 0.94;

        let pour_prog = smoothstep(0.65, 3.65, el);
        let stream_in = smoothstep(0.60, 0.85, el);
        let stream_out = 1.0 - smoothstep(3.40, 3.72, el);
        let stream_a = (stream_in * stream_out).clamp(0.0, 1.0);

        let gx = ax + 53.0;
        let gy_bot = ay + ah - 4.0;
        let gy_top = ay + ah - 27.0;
        let gw_top = 18.0;
        let gw_bot = 13.5;

        let px = ax + 21.0 + tilt_k * 5.0;
        let py = ay + 17.5 - tilt_k * 2.0;

        let fill = 0.06 + 0.76 * pour_prog;
        let surf_y = gy_bot - 2.0 - (gy_bot - gy_top - 4.0) * fill;
        let wave_amp = if stream_a > 0.05 { 1.45 * stream_a } else { 0.45 * (-((el - 3.7).max(0.0)) * 1.4).exp() };

        let spout_local = (px + 10.5, py - 9.5);
        let spout = rot_pt(spout_local.0, spout_local.1, px, py, angle);
        if stream_a > 0.01 {
            let target = (gx, surf_y + 1.0);
            let ctrl = (spout.0 + (target.0 - spout.0) * 0.65, spout.1 + 1.5);
            let steps = 14usize;
            let mut left_edge = Vec::with_capacity(steps + 1);
            let mut right_edge = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let pt = quad_bezier(spout, ctrl, target, u);
                let shimmer = (u * 10.0 - el * 22.0).sin() * 0.35;
                let half_w = (1.1 + 0.85 * stream_a) * (1.0 - 0.18 * u) + shimmer * 0.25;
                left_edge.push((pt.0 - half_w, pt.1));
                right_edge.push((pt.0 + half_w, pt.1));
            }
            let mut poly = left_edge;
            for p in right_edge.into_iter().rev() {
                poly.push(p);
            }
            self.gfx.polygon(&poly, rgba(WATER_TOP, 0.88 * stream_a));

            let mut hi = Vec::with_capacity(9);
            for i in 0..=8 {
                let u = i as f32 / 8.0;
                hi.push(quad_bezier(spout, ctrl, target, u));
            }
            self.gfx.polyline(&hi, rgba(WATER_FOAM, 0.65 * stream_a), 0.9);

            for k in 0..3 {
                let fk = k as f32;
                let phase = (el * 3.4 + fk * 0.33) % 1.0;
                let dir = if k == 0 { -1.0 } else if k == 1 { 1.0 } else { -0.4 };
                let sx = gx + dir * (2.0 + phase * 6.0);
                let sy = surf_y - (phase * (1.0 - phase) * 20.0);
                let sa = (1.0 - phase) * stream_a * 0.9;
                self.gfx.circle(sx, sy, 1.2 * (1.0 - phase * 0.4), rgba(WATER_FOAM, sa));
            }
        }

        let g_tl = (gx - gw_top / 2.0, gy_top);
        let g_tr = (gx + gw_top / 2.0, gy_top);
        let g_br = (gx + gw_bot / 2.0, gy_bot);
        let g_bl = (gx - gw_bot / 2.0, gy_bot);
        self.gfx.polygon(&[g_tl, g_tr, g_br, g_bl], rgba(GLASS_RIM, 0.12));

        let glass_x = |y: f32| -> (f32, f32) {
            let f = ((y - gy_top) / (gy_bot - gy_top)).clamp(0.0, 1.0);
            let hw = (gw_top + (gw_bot - gw_top) * f) / 2.0 - 1.3;
            (gx - hw, gx + hw)
        };
        let (bl_x, br_x) = glass_x(gy_bot - 1.5);
        let (sl_x, sr_x) = glass_x(surf_y);
        let mut wpoly = Vec::with_capacity(14);
        let wsteps = 8usize;
        for i in 0..=wsteps {
            let u = i as f32 / wsteps as f32;
            let x = sl_x + (sr_x - sl_x) * u;
            let y = surf_y + (u * std::f32::consts::TAU + el * 12.0).sin() * wave_amp;
            wpoly.push((x, y));
        }
        wpoly.push((br_x, gy_bot - 1.5));
        wpoly.push((bl_x, gy_bot - 1.5));
        self.gfx.polygon(&wpoly, rgba(WATER_BOT, 0.92));

        let mut meniscus = Vec::with_capacity(wsteps + 1);
        for i in 0..=wsteps {
            let u = i as f32 / wsteps as f32;
            let x = sl_x + (sr_x - sl_x) * u;
            let y = surf_y + (u * std::f32::consts::TAU + el * 12.0).sin() * wave_amp;
            meniscus.push((x, y));
        }
        self.gfx.polyline(&meniscus, rgba(WATER_FOAM, 0.92), 1.4);

        if fill > 0.18 {
            for k in 0..3 {
                let fk = k as f32;
                let ph = (el * (0.9 + fk * 0.25) + fk * 0.37) % 1.0;
                let by = (gy_bot - 3.0) - ph * ((gy_bot - 4.0) - surf_y).max(2.0);
                let bx = gx + (fk - 1.0) * 3.2 + (el * 5.0 + fk).sin() * 0.8;
                let ba = (1.0 - ph) * 0.75;
                self.gfx.circle(bx, by, 1.0, rgba(WATER_FOAM, ba));
            }
        }

        self.gfx.polyline(&[g_tl, g_bl, g_br, g_tr], rgba(GLASS_RIM, 0.88), 1.5);
        self.gfx.line(g_bl.0 + 1.0, gy_bot - 1.2, g_br.0 - 1.0, gy_bot - 1.2, rgba(GLASS_RIM, 0.45), 1.5);
        self.gfx.line(gx - gw_top * 0.30, gy_top + 3.0, gx - gw_bot * 0.28, gy_bot - 4.0, rgba([1.0; 3], 0.38), 1.1);

        let raw_body: [(f32, f32); 8] = [
            (px - 6.5, py - 10.0),
            (px + 6.0, py - 10.0),
            (px + 10.5, py - 9.5),
            (px + 7.2, py - 5.5),
            (px + 9.0, py + 7.5),
            (px + 6.5, py + 11.5),
            (px - 6.5, py + 11.5),
            (px - 9.0, py + 7.5),
        ];
        let body: Vec<(f32, f32)> = raw_body.iter().map(|&(x, y)| rot_pt(x, y, px, py, angle)).collect();
        self.gfx.polygon(&body, rgba(GLASS_RIM, 0.20));

        let p_fill = (0.78 - 0.56 * pour_prog).clamp(0.15, 0.80);
        let p_y = py + 10.5 - p_fill * 17.0;
        let raw_pw: [(f32, f32); 4] = [
            (px - 7.3, p_y),
            (px + 7.3, p_y),
            (px + 6.0, py + 10.2),
            (px - 6.0, py + 10.2),
        ];
        let pw: Vec<(f32, f32)> = raw_pw.iter().map(|&(x, y)| rot_pt(x, y, px, py, angle)).collect();
        self.gfx.polygon(&pw, rgba(WATER_TOP, 0.78));

        let mut outline = body.clone();
        outline.push(body[0]);
        self.gfx.polyline(&outline, rgba(GLASS_RIM, 0.90), 1.4);

        let raw_handle: [(f32, f32); 5] = [
            (px - 7.2, py - 6.0),
            (px - 13.0, py - 5.0),
            (px - 14.0, py + 1.0),
            (px - 12.8, py + 6.0),
            (px - 8.2, py + 6.8),
        ];
        let handle: Vec<(f32, f32)> = raw_handle.iter().map(|&(x, y)| rot_pt(x, y, px, py, angle)).collect();
        self.gfx.polyline(&handle, rgba(GLASS_RIM, 0.85), 1.6);

        let tx = ax + aw + 10.0;
        let btn_w = 68.0;
        let tw = (rt - 12.0 - btn_w - 8.0 - tx).max(60.0);
        let sub = if self.health.glasses >= self.health.goal {
            "Günlük hedefe ulaştın!".to_string()
        } else {
            format!("Bir bardak su iç · {}/{}", self.health.glasses, self.health.goal)
        };
        self.gfx.text("Su içme zamanı!", rect(tx, t + 9.0, tw, 19.0), 13.0, 700, rgba(WATER_TOP, 1.0), Align::Left);
        self.gfx.text(&sub, rect(tx, t + 28.0, tw, 17.0), 11.5, 500, th.text(0.85), Align::Left);

        let br = rect(rt - btn_w - 10.0, t + (h - 32.0) / 2.0, btn_w, 32.0);
        let ps = self.cfg.pill_scale.clamp(70, 160) as f32 / 100.0;
        let btn_hov = self.ui.mouse.map(|m| m.0 >= self.island.right - 88.0 * ps && self.hovered).unwrap_or(false);
        self.gfx.fill_rr_grad(br, 16.0, rgba(if btn_hov { WATER_FOAM } else { WATER_TOP }, 1.0), rgba(if btn_hov { WATER_TOP } else { WATER_BOT }, 1.0));
        if btn_hov {
            self.gfx.stroke_rr(crate::gfx::inset(br, 0.5), 16.0, rgba([1.0; 3], 0.85), 1.4);
        }
        self.gfx.text("İçtim", br, 12.0, 750, rgba([0.04, 0.10, 0.16], 1.0), Align::Center);
    }

    fn draw_big_glass(&mut self, r: Rect, fill: f32) {
        let cx = (r.left + r.right) / 2.0;
        let gy_top = r.top + 8.0;
        let gy_bot = r.bottom - 8.0;
        let gw_top = (r.right - r.left).min(116.0);
        let gw_bot = gw_top * 0.74;

        let g_tl = (cx - gw_top / 2.0, gy_top);
        let g_tr = (cx + gw_top / 2.0, gy_top);
        let g_br = (cx + gw_bot / 2.0, gy_bot);
        let g_bl = (cx - gw_bot / 2.0, gy_bot);

        if fill > 0.01 {
            self.gfx.circle(cx, (gy_top + gy_bot) / 2.0 + 10.0, gw_top * 0.56, rgba(WATER_TOP, 0.12 * fill));
        }
        self.gfx.polygon(&[g_tl, g_tr, g_br, g_bl], rgba(GLASS_RIM, 0.09));

        if fill > 0.01 {
            self.set_continuous();
            let surf_y = gy_bot - 5.0 - (gy_bot - gy_top - 14.0) * fill.clamp(0.0, 1.0);
            let glass_x = |y: f32| -> (f32, f32) {
                let f = ((y - gy_top) / (gy_bot - gy_top)).clamp(0.0, 1.0);
                let hw = (gw_top + (gw_bot - gw_top) * f) / 2.0 - 3.5;
                (cx - hw, cx + hw)
            };
            let (bl_x, br_x) = glass_x(gy_bot - 4.0);
            let (sl_x, sr_x) = glass_x(surf_y);
            let steps = 16usize;
            let mut poly = Vec::with_capacity(steps + 3);
            let mut wave = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let x = sl_x + (sr_x - sl_x) * u;
                let y = surf_y + (u * std::f32::consts::TAU * 1.2 + self.t * 3.2).sin() * 2.2;
                poly.push((x, y));
                wave.push((x, y));
            }
            poly.push((br_x, gy_bot - 4.0));
            poly.push((bl_x, gy_bot - 4.0));
            self.gfx.polygon(&poly, rgba(WATER_BOT, 0.85));
            self.gfx.polyline(&wave, rgba(WATER_FOAM, 0.90), 2.2);

            for k in 0..4 {
                let fk = k as f32;
                let ph = (self.t * (0.35 + fk * 0.09) + fk * 0.27) % 1.0;
                let by = (gy_bot - 8.0) - ph * ((gy_bot - 12.0) - surf_y).max(6.0);
                let bx = cx + (fk - 1.5) * 14.0 + (self.t * 2.2 + fk).sin() * 3.0;
                self.gfx.circle(bx, by, 2.2 - ph * 0.8, rgba(WATER_FOAM, (1.0 - ph) * 0.55));
            }
        }

        self.gfx.polyline(&[g_tl, g_bl, g_br, g_tr], rgba(GLASS_RIM, 0.72), 2.4);
        self.gfx.line(g_bl.0 + 3.0, gy_bot - 3.0, g_br.0 - 3.0, gy_bot - 3.0, rgba(GLASS_RIM, 0.35), 3.0);
        self.gfx.line(cx - gw_top * 0.34, gy_top + 12.0, cx - gw_bot * 0.32, gy_bot - 16.0, rgba([1.0; 3], 0.30), 2.5);
    }

    pub fn page_water(&mut self, c: Rect) {
        self.health.roll();
        let th = self.th;
        let left_w = 248.0;
        let left = rect(c.left, c.top, left_w, c.bottom - c.top - 4.0);
        let right = rect(c.left + left_w + 14.0, c.top, c.right - c.left - left_w - 14.0, c.bottom - c.top - 4.0);

        let goal = self.health.goal.max(1);
        let target_fill = (self.health.glasses as f32 / goal as f32).clamp(0.0, 1.0);
        let k = 1.0 - (-self.frame_dt * 10.0).exp();
        self.water_fill += (target_fill - self.water_fill) * k;
        if (self.water_fill - target_fill).abs() > 0.004 {
            self.set_continuous();
        } else {
            self.water_fill = target_fill;
        }

        self.soft_card(left);
        let pad = 16.0;
        let glass_r = rect(left.left + 40.0, left.top + 16.0, left_w - 80.0, 168.0);
        self.draw_big_glass(glass_r, self.water_fill);

        let pct = ((self.health.glasses as f32 / goal as f32) * 100.0).round() as u32;
        let count_s = format!("{} / {}", self.health.glasses, goal);
        self.gfx.text(&count_s, rect(left.left, glass_r.bottom + 4.0, left_w, 30.0), 24.0, 800, th.text(1.0), Align::Center);

        let sub_s = if self.health.glasses >= goal {
            format!("Günlük hedef tamamlandı · %{pct}")
        } else {
            format!("bardak su · %{pct}")
        };
        self.gfx.text(&sub_s, rect(left.left + 10.0, glass_r.bottom + 34.0, left_w - 20.0, 18.0), 12.0, 500, th.muted(1.0), Align::Center);

        let next_s = if !self.cfg.health_on || self.health.water_every == 0 {
            "Hatırlatıcı kapalı".to_string()
        } else {
            let total = Duration::from_secs(self.health.water_every as u64 * 60);
            let rem = total.saturating_sub(self.water_last.elapsed()).as_secs();
            let mins = rem.div_ceil(60);
            format!("Sonraki hatırlatma: {mins} dk")
        };
        let pill_r = rect(left.left + pad, glass_r.bottom + 58.0, left_w - pad * 2.0, 26.0);
        self.gfx.fill_rr(pill_r, 13.0, rgba(WATER_TOP, 0.12));
        self.gfx.text(&next_s, pill_r, 11.5, 600, rgba(WATER_TOP, 0.95), Align::Center);

        let add_r = rect(left.left + pad, left.bottom - 94.0, left_w - pad * 2.0, 40.0);
        let hov = self.mouse_in(add_r);
        self.gfx.fill_rr_grad(add_r, 13.0, rgba(WATER_TOP, if hov { 1.0 } else { 0.90 }), rgba(WATER_BOT, if hov { 1.0 } else { 0.90 }));
        self.gfx.text("+1 Bardak içtim", add_r, 13.0, 750, rgba([0.04, 0.10, 0.16], 1.0), Align::Center);
        self.hot(add_r, 0, HotKind::Button);
        if self.take_click(add_r) {
            self.drink_glass();
        }

        let row2_y = left.bottom - 46.0;
        let half = (left_w - pad * 2.0 - 8.0) / 2.0;
        if self.button(rect(left.left + pad, row2_y, half, 32.0), "-1 Bardak", Btn::Normal) {
            self.health.glasses = self.health.glasses.saturating_sub(1);
            self.health.save();
        }
        if self.button(rect(left.left + pad + half + 8.0, row2_y, half, 32.0), "Sıfırla", Btn::Normal) {
            self.health.glasses = 0;
            self.health.save();
        }

        self.soft_card(right);
        let rw = right.right - right.left - 28.0;
        let rx = right.left + 14.0;
        let mut y = right.top + 14.0;

        self.section(rx, y, rw, "SU HATIRLATICI");
        y += 22.0;

        y += self.toggles(
            rect(rx, y, rw, 0.0),
            y,
            &[("Su hatırlatıcısını aç", "Belirlenen aralıklarla üst adadan su içmeni hatırlatır.", |c| &mut c.health_on)],
        );
        y += 4.0;

        self.section(rx, y, rw, "HIZLI ARALIK");
        y += 22.0;
        let presets: [u32; 8] = [5, 10, 15, 20, 30, 45, 60, 90];
        let cols = 4usize;
        let cw = (rw - (cols as f32 - 1.0) * 6.0) / cols as f32;
        for (i, &m) in presets.iter().enumerate() {
            let cr = rect(rx + (i % cols) as f32 * (cw + 6.0), y + (i / cols) as f32 * 34.0, cw, 28.0);
            let on = self.health.water_every == m;
            if self.button(cr, &format!("{m} dk"), Btn::Chip(on)) {
                self.health.water_every = m;
                self.health.save();
                self.water_last = Instant::now();
                if !self.cfg.health_on {
                    self.cfg.health_on = true;
                    self.save_cfg();
                }
            }
        }
        y += 2.0 * 34.0 + 10.0;

        let fmt_min = |m: u32| if m == 0 { "Kapalı".to_string() } else { format!("{m} dk") };
        let items = [
            ("Hatırlatma aralığı", fmt_min(self.health.water_every)),
            ("Günlük hedef", format!("{} bardak", self.health.goal)),
            ("Mola hatırlatıcısı", fmt_min(self.health.break_after)),
        ];
        for (i, (label, val)) in items.iter().enumerate() {
            let d = self.stepper(rect(rx, y, rw, 40.0), label, val);
            if d != 0 {
                let h = &mut self.health;
                match i {
                    0 => {
                        h.water_every = (h.water_every as i32 + d * 5).clamp(0, 240) as u32;
                        self.water_last = Instant::now();
                    }
                    1 => h.goal = (h.goal as i32 + d).clamp(1, 20) as u32,
                    _ => h.break_after = (h.break_after as i32 + d * 5).clamp(0, 180) as u32,
                }
                h.save();
            }
            y += 48.0;
        }
        let _ = Tab::Water;
    }

    pub fn trigger_lowbat(&mut self, device: &str, pct: u8, bt: bool, preview: bool) {
        if !preview {
            let msg = format!("{device} · %{pct}");
            self.notices.push("Pil azalıyor", &msg, if bt { '\u{E702}' } else { '\u{E850}' });
            if !self.cfg.fs_alerts && self.game && self.cfg.game_quiet {
                self.missed += 1;
                return;
            }
            if self.dnd_active() {
                self.dnd_missed += 1;
                return;
            }
        }
        self.lowbat = Some((device.to_string(), pct, bt, Instant::now()));
        self.stowed = false;
        self.tucked = false;
        self.apply_visibility();
        if self.cfg.sounds {
            platform::sound(0);
        }
        unsafe {
            SetTimer(self.hwnd, T_TRANSIENT, (LOWBAT_MS + 150) as u32, None);
        }
        self.dirty = true;
    }

    pub fn draw_lowbat_pill(&mut self, r: Rect) {
        let th = self.th;
        let Some((dev, pct, bt, at)) = self.lowbat.clone() else { return };
        let el = at.elapsed().as_secs_f32();
        self.set_continuous();
        let (l, t, rt) = (r.left, r.top, r.right);
        let h = r.bottom - r.top;
        let cy = t + h / 2.0;
        let pulse = 0.55 + 0.45 * (el * 6.5).sin().abs();
        let red = crate::theme::RED;
        let orange = crate::theme::ORANGE;

        let bx = l + 12.0;
        let bw = 34.0;
        let br = rect(bx, cy - 8.5, bw, 17.0);
        self.gfx.fill_rr(rect(bx - 4.0, cy - 12.5, bw + 11.0, 25.0), 10.0, rgba(red, 0.14 * pulse));
        self.gfx.stroke_rr(br, 4.0, rgba(red, 0.75 + 0.25 * pulse), 1.6);
        self.gfx.fill_rr(rect(br.right + 1.5, cy - 3.5, 2.8, 7.0), 1.2, rgba(red, 0.85));
        let fill = ((pct as f32 / 100.0).clamp(0.08, 1.0)) * (bw - 5.0);
        self.gfx.fill_rr(rect(br.left + 2.5, br.top + 2.5, fill.max(4.0), 12.0), 2.0, rgba(red, pulse));
        if bt {
            self.gfx.icon('\u{E702}', rect(br.left + 12.0, br.top, 20.0, 17.0), 10.0, rgba([1.0; 3], 0.92));
        }

        let tx = br.right + 14.0;
        let tw = (rt - 58.0 - tx).max(60.0);
        let title = if bt { format!("{dev} şarjı azalıyor") } else { "Şarjınız azalıyor!".to_string() };
        let sub = if bt { "Bluetooth cihazını şarja tak" } else { "Laptop pil seviyesi düşük, şarja tak" };
        self.gfx.text(&title, rect(tx, t + 6.0, tw, 18.0), 12.5, 700, rgba(orange, 1.0), Align::Left);
        self.gfx.text(sub, rect(tx, t + 24.0, tw, 16.0), 10.5, 500, th.text(0.82), Align::Left);
        self.gfx.text(&format!("%{pct}"), rect(rt - 54.0, t, 42.0, h), 14.0, 800, rgba(red, 0.75 + 0.25 * pulse), Align::Right);
    }

    pub fn trigger_goal_alert(&mut self, alert: GoalAlert, preview: bool) {
        if !preview {
            let body = format!("{} {} - {} {}", alert.home, alert.hs, alert.as_, alert.away);
            self.notices.push(&format!("GOL! {}", alert.scorer), &body, '\u{E7FC}');
            if !self.cfg.fs_alerts && self.game && self.cfg.game_quiet {
                self.missed += 1;
                return;
            }
            if self.dnd_active() {
                self.dnd_missed += 1;
                return;
            }
        }
        self.goal_alert = Some(alert);
        self.stowed = false;
        self.tucked = false;
        self.apply_visibility();
        if self.cfg.sounds {
            platform::sound(1);
        }
        unsafe {
            SetTimer(self.hwnd, T_TRANSIENT, (GOAL_ALERT_MS + 150) as u32, None);
        }
        self.dirty = true;
    }

    pub fn draw_goal_pill(&mut self, r: Rect) {
        let th = self.th;
        let Some(g) = self.goal_alert.clone() else { return };
        let el = g.at.elapsed().as_secs_f32();
        self.set_continuous();
        let (l, t, rt) = (r.left, r.top, r.right);
        let h = r.bottom - r.top;
        let w = rt - l;
        let cy = t + h / 2.0;

        let (c1, c2) = crate::pages::team_colors(&g.scorer)
            .map(|(a, b)| (crate::widgets::hex3(a), crate::widgets::hex3(b)))
            .unwrap_or(([1.0, 0.78, 0.18], th.accent));
        let gold: [f32; 3] = [1.0, 0.84, 0.24];
        let intro = smoothstep(0.0, 0.45, el);
        let pulse = 0.5 + 0.5 * (el * 7.0).sin().abs();

        self.gfx.fill_rr_grad(r, h / 2.0, rgba(c1, 0.26 * intro), rgba(c2, 0.08 * intro));
        let sweep = ((el * 0.65) % 1.4) - 0.2;
        let sx = l + sweep * w;
        self.gfx.fill_rr_grad(rect(sx - 34.0, t, 68.0, h), 18.0, rgba([1.0; 3], 0.12), rgba([1.0; 3], 0.0));

        let confetti: [[f32; 3]; 4] = [gold, c1, c2, [1.0, 1.0, 1.0]];
        for i in 0..14 {
            let fi = i as f32;
            let phase = ((el * (0.85 + (i % 4) as f32 * 0.18)) + fi * 0.19) % 1.0;
            let px = l + 24.0 + ((fi * 73.1 + phase * 26.0) % (w - 48.0).max(20.0));
            let py = t + 6.0 + phase * (h - 12.0) + (el * 6.0 + fi).sin() * 3.0;
            let a = (1.0 - (phase - 0.5).abs() * 2.0).clamp(0.0, 1.0) * 0.85;
            let col = confetti[i % confetti.len()];
            self.gfx.circle(px, py, 1.8 + (i % 3) as f32 * 0.5, rgba(col, a));
        }

        let lx = l + 32.0;
        let ring_r = 21.0 + 3.5 * (el * 5.0).sin().abs();
        self.gfx.circle(lx, cy, ring_r, rgba(c1, 0.22 * pulse));
        self.gfx.ring(lx, cy, 20.0, rgba(gold, 0.55 + 0.40 * pulse), 1.8);
        let crest_sz = 32.0 + 2.5 * (1.0 - intro).max(0.0);
        self.team_logo(rect(lx - crest_sz / 2.0, cy - crest_sz / 2.0, crest_sz, crest_sz), &g.scorer_id, &g.scorer);

        let tx = l + 64.0;
        let right_w = 56.0;
        let cw = (rt - right_w - tx).max(120.0);

        let badge = rect(tx, t + 8.0, 56.0, 18.0);
        self.gfx.fill_rr_grad(badge, 9.0, rgba(gold, 0.96), rgba([1.0, 0.62, 0.10], 0.96));
        self.gfx.text("GOOOL!", badge, 10.5, 850, rgba([0.08, 0.06, 0.02], 1.0), Align::Center);

        let scorer_txt = format!("{} ATTI!", g.scorer.to_uppercase());
        self.gfx.text(&scorer_txt, rect(badge.right + 8.0, t + 7.0, (cw - 64.0).max(60.0), 20.0), 13.0, 800, rgba([1.0; 3], 1.0), Align::Left);

        let sy = t + 32.0;
        let sh = 22.0;
        let hs_lbl = if g.home_short.is_empty() { &g.home } else { &g.home_short };
        let as_lbl = if g.away_short.is_empty() { &g.away } else { &g.away_short };
        self.team_logo(rect(tx, sy + 3.0, 16.0, 16.0), &g.home_id, &g.home);
        let h_col = if g.home_scored { rgba(gold, 1.0) } else { th.text(0.82) };
        let a_col = if !g.home_scored { rgba(gold, 1.0) } else { th.text(0.82) };
        self.gfx.text(hs_lbl, rect(tx + 20.0, sy, 52.0, sh), 12.0, if g.home_scored { 800 } else { 600 }, h_col, Align::Left);

        let sc_x = tx + 74.0;
        let hs_box = rect(sc_x, sy + 1.0, 26.0, 20.0);
        let as_box = rect(sc_x + 42.0, sy + 1.0, 26.0, 20.0);
        if g.home_scored {
            self.gfx.fill_rr(hs_box, 7.0, rgba(gold, 0.25 + 0.18 * pulse));
            self.gfx.stroke_rr(hs_box, 7.0, rgba(gold, 0.85), 1.2);
        } else {
            self.gfx.fill_rr(as_box, 7.0, rgba(gold, 0.25 + 0.18 * pulse));
            self.gfx.stroke_rr(as_box, 7.0, rgba(gold, 0.85), 1.2);
        }
        self.gfx.text(&g.hs, hs_box, 13.5, 850, if g.home_scored { rgba(gold, 1.0) } else { th.text(0.92) }, Align::Center);
        self.gfx.text("-", rect(sc_x + 26.0, sy, 16.0, sh), 12.5, 700, th.muted(0.9), Align::Center);
        self.gfx.text(&g.as_, as_box, 13.5, 850, if !g.home_scored { rgba(gold, 1.0) } else { th.text(0.92) }, Align::Center);

        self.team_logo(rect(as_box.right + 8.0, sy + 3.0, 16.0, 16.0), &g.away_id, &g.away);
        self.gfx.text(as_lbl, rect(as_box.right + 28.0, sy, 68.0, sh), 12.0, if !g.home_scored { 800 } else { 600 }, a_col, Align::Left);

        let bounce = ((el * 7.5).sin().abs()) * 6.0;
        let bx = rt - 28.0;
        let by = cy + 3.0 - bounce;
        self.gfx.circle(bx, cy + 12.0, 8.0 - bounce * 0.4, rgba([0.0; 3], 0.28));
        self.ball(bx, by, 10.5, rgba([1.0; 3], 0.96));
    }

    pub fn page_demo(&mut self, c: Rect) {
        let th = self.th;
        self.gfx.text("Deneme Merkezi", rect(c.left + 2.0, c.top, 240.0, 24.0), 16.0, 750, th.text(1.0), Align::Left);
        self.gfx.text("Birine tıkla: panel kapanır ve üstteki adada anında oynar", rect(c.left + 2.0, c.top + 24.0, c.right - c.left, 18.0), 11.5, 500, th.muted(0.95), Align::Left);

        let items: [(char, &str, &str, u8); 10] = [
            ('\x01', "Su dökme animasyonu", "Sürahiden bardağa su dökülür", 0),
            ('\u{E850}', "Laptop şarjı azalıyor", "Düşük pil uyarısı (%15)", 1),
            ('\u{E702}', "Bluetooth şarjı azalıyor", "Kulaklık düşük pil (%12)", 2),
            ('\u{E945}', "Şarj oluyor animasyonu", "Yeşil batarya dolma efekti", 3),
            ('\u{E767}', "Ses çubuğu (OSD)", "Seçili renkte ses göstergesi", 4),
            ('\u{E765}', "Caps Lock bildirimi", "Hızlı flaş uyarısı", 5),
            ('\0', "Gol bildirimi", "Canlı maç gol uyarısı", 6),
            ('\u{E753}', "Hava durumu uyarısı", "Sağanak / fırtına bildirimi", 7),
            ('\u{E916}', "Zamanlayıcı bitti", "Süre doldu bildirimi", 8),
            ('\u{E7BA}', "Mola hatırlatıcısı", "Ekran molası bildirimi", 9),
        ];

        let cols = 2usize;
        let gap = 10.0;
        let cw = (c.right - c.left - gap) / 2.0;
        let ch = 66.0;
        let y0 = c.top + 52.0;
        let mut run_id: Option<u8> = None;

        for (i, (ic, name, desc, id)) in items.iter().enumerate() {
            let x = c.left + (i % cols) as f32 * (cw + gap);
            let y = y0 + (i / cols) as f32 * (ch + 10.0);
            let r = rect(x, y, cw, ch);
            let hov = self.mouse_in(r);
            self.gfx.fill_rr_grad(r, 14.0, th.ov(if hov { 0.12 } else { 0.065 }), th.ov(if hov { 0.06 } else { 0.035 }));
            self.gfx.stroke_rr(crate::gfx::inset(r, 0.5), 14.0, if hov { th.acc(0.55) } else { th.ov(0.07) }, 1.0);
            let ir = rect(r.left + 12.0, r.top + (ch - 36.0) / 2.0, 36.0, 36.0);
            self.gfx.fill_rr(ir, 11.0, th.acc(0.16));
            self.icon_tile(ir, *ic, Tab::Demo.colors(), 1.0);
            self.gfx.text(name, rect(ir.right + 12.0, r.top + 13.0, cw - 118.0, 20.0), 12.5, 700, th.text(1.0), Align::Left);
            self.gfx.text(desc, rect(ir.right + 12.0, r.top + 34.0, cw - 118.0, 18.0), 11.0, 450, th.muted(0.95), Align::Left);
            let pr = rect(r.right - 56.0, r.top + (ch - 26.0) / 2.0, 44.0, 26.0);
            self.gfx.fill_rr(pr, 13.0, if hov { th.acc(0.95) } else { th.acc(0.22) });
            self.gfx.text("Dene", pr, 11.0, 700, if hov { th.on_acc() } else { th.acc(1.0) }, Align::Center);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                run_id = Some(*id);
            }
        }

        if let Some(id) = run_id {
            self.pinned = false;
            self.set_expanded(false);
            self.tucked = false;
            match id {
                0 => self.trigger_water_alert(true),
                1 => self.trigger_lowbat("Laptop", 15, false, true),
                2 => self.trigger_lowbat("Bluetooth Kulaklık", 12, true, true),
                3 => {
                    self.charging = Some(Instant::now());
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 3500, None);
                    }
                }
                4 => {
                    self.vol = Some((0.72, false, Instant::now()));
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 1600, None);
                    }
                }
                5 => self.flash("Caps Lock açık", '\u{E765}'),
                6 => {
                    self.trigger_goal_alert(
                        GoalAlert {
                            scorer: "Galatasaray".into(),
                            scorer_id: "432".into(),
                            home: "Galatasaray".into(),
                            home_short: "GS".into(),
                            home_id: "432".into(),
                            away: "Fenerbahçe".into(),
                            away_short: "FB".into(),
                            away_id: "436".into(),
                            hs: "2".into(),
                            as_: "1".into(),
                            home_scored: true,
                            at: Instant::now(),
                        },
                        true,
                    );
                }
                7 => {
                    self.peek = Some(("Hava uyarısı: 18:00 civarı sağanak bekleniyor".into(), Instant::now(), '\u{E753}'));
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 4600, None);
                    }
                }
                8 => {
                    self.peek = Some(("Zamanlayıcı: 10 dakikalık süre doldu".into(), Instant::now(), '\u{E916}'));
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 4600, None);
                    }
                }
                _ => {
                    self.peek = Some(("Mola: 50 dakikadır ekran başındasın. Kalk, uzağa bak.".into(), Instant::now(), '\u{E7BA}'));
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 4600, None);
                    }
                }
            }
            self.dirty = true;
        }
    }
}
