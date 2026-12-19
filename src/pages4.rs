use crate::app::{App, Tab};
use crate::gfx::{rect, rgba, Align, Rect};
use crate::taskmgr::{fmt_mem, EndState};
use crate::theme::{ORANGE, RED};
use crate::widgets::{Btn, HotKind};

pub const ID_TM_SEARCH: u32 = 42;
pub const SC_TM: u32 = 212;

impl App {
    pub fn page_tasks(&mut self, c: Rect) {
        let th = self.th;
        self.tm.tick();
        let snap = self.tm.poll();
        let s = self.shared.sys.lock().unwrap().clone();

        let gap = 8.0;
        let cw = (c.right - c.left - 4.0 * gap) / 5.0;
        let ch = 66.0;
        let mb = |b: f64| if b >= 1024.0 * 1024.0 { format!("{:.1} MB/s", b / 1048576.0) } else { format!("{:.0} KB/s", b / 1024.0) };
        let gpu_val = match (s.gpu, s.gpu_temp) {
            (Some(g), Some(t)) => format!("%{g:.0} {t:.0}°"),
            (Some(g), None) => format!("%{g:.0}"),
            _ => "—".into(),
        };
        let cpu_val = match s.cpu_temp {
            Some(t) => format!("%{:.0} {t:.0}°", s.cpu),
            None => format!("%{:.0}", s.cpu),
        };
        let ram_pct = if s.ram_total > 0.0 { s.ram_used / s.ram_total * 100.0 } else { 0.0 };
        let dmax = s.disk_hist.iter().cloned().fold(256.0f32, f32::max);
        let nmax = s.net_hist.iter().cloned().fold(64.0f32, f32::max);
        let cards: [(&str, String, &Vec<f32>, [f32; 3], f32, String); 5] = [
            ("CPU", cpu_val, &s.cpu_hist, [0.25, 0.85, 0.95], 100.0, format!("İşlemci · {:.0} süreç", snap.count)),
            ("RAM", format!("%{ram_pct:.0}"), &s.ram_hist, [0.72, 0.56, 1.0], 100.0, format!("{:.1} / {:.0} GB", s.ram_used, s.ram_total)),
            ("GPU", gpu_val, &s.gpu_hist, [0.35, 0.86, 0.55], 100.0, if s.gpu_name.is_empty() { "Ekran kartı".into() } else { s.gpu_name.clone() }),
            ("DİSK", mb(s.disk_io), &s.disk_hist, [1.0, 0.72, 0.3], dmax, "Okuma + yazma".into()),
            ("AĞ", mb(s.net.0 + s.net.1), &s.net_hist, [0.36, 0.62, 1.0], nmax, format!("↓ {}  ↑ {}", mb(s.net.0), mb(s.net.1))),
        ];
        for (i, (title, val, hist, col, max, tip)) in cards.iter().enumerate() {
            let r = rect(c.left + i as f32 * (cw + gap), c.top, cw, ch);
            self.soft_card(r);
            self.gfx.text(title, rect(r.left + 12.0, r.top + 8.0, 50.0, 18.0), 11.0, 650, th.muted(1.0), Align::Left);
            self.gfx.text(val, rect(r.left + 40.0, r.top + 7.0, cw - 52.0, 20.0), 13.0, 750, th.text(1.0), Align::Right);
            self.spark_dot(hist, rect(r.left + 10.0, r.top + 32.0, cw - 20.0, ch - 40.0), *col, *max);
            self.tip(r, tip);
        }

        let hy = c.top + ch + 10.0;
        self.gfx.text("Uygulamalar", rect(c.left + 4.0, hy, 120.0, 28.0), 13.0, 650, th.muted(1.0), Align::Left);
        let xr = rect(c.right - 30.0, hy, 30.0, 28.0);
        if self.icon_button(xr, '\u{E8A7}', Btn::Ghost) {
            crate::platform::task_manager();
        }
        self.tip(xr, "Windows Görev Yöneticisi");
        let sel = (self.tm.sort_mode as usize).min(2);
        let segr = rect(xr.left - 198.0, hy, 192.0, 28.0);
        if let Some(i) = self.segmented(segr, &["CPU", "Bellek", "Ad"], sel) {
            self.tm.sort_mode = i as u8;
            self.reset_scroll(SC_TM);
        }
        let sf = rect(c.left + 116.0, hy, segr.left - c.left - 124.0, 28.0);
        self.text_field(ID_TM_SEARCH, sf, "Uygulama ara", false, false);

        let lr = rect(c.left, hy + 34.0, c.right - c.left, c.bottom - hy - 34.0);
        if !snap.ready {
            self.gfx.text("Okunuyor…", lr, 12.0, 500, th.muted(1.0), Align::Center);
            return;
        }
        const RH: f32 = 32.0;
        let step = RH + 2.0;
        let q = self.edit_text(ID_TM_SEARCH);
        let cur_off = self.scrolls.get(&SC_TM).map(|s| s.0).unwrap_or(0.0);
        let first_vis = (cur_off / step).floor().max(0.0) as usize;
        let hold = self.mouse_in(c) || self.tm.target().is_some();
        let (rows, removed_above) = self.tm.rows(snap.rows, &q, hold, first_vis);
        if removed_above > 0 {
            let delta = removed_above as f32 * step;
            if let Some(e) = self.scrolls.get_mut(&SC_TM) {
                e.0 = (e.0 - delta).max(0.0);
                e.1 = (e.1 - delta).max(0.0);
            }
        }
        if rows.is_empty() {
            self.empty_state(lr, '\u{E721}', Tab::Tasks.colors(), "Eşleşen uygulama yok", "Başka bir ad dene.");
            return;
        }

        let off = self.begin_scroll(SC_TM, lr);
        let mut y = lr.top - off;
        let target = self.tm.target().map(str::to_string);
        enum Act {
            Ask(String),
            Confirm(usize),
            Force,
            Cancel,
        }
        let mut act: Option<Act> = None;
        for (i, r) in rows.iter().enumerate() {
            let rr = rect(lr.left, y, lr.right - lr.left - 14.0, RH);
            y += step;
            if rr.bottom < lr.top || rr.top > lr.bottom {
                continue;
            }
            let hov = self.mouse_in(rr);
            let mine = target.as_deref() == Some(r.key.as_str());
            if mine || hov {
                self.gfx.fill_rr(rr, 9.0, if mine { rgba(RED, 0.12) } else { th.ov(0.07) });
            }
            let ir = rect(rr.left + 6.0, rr.top + 5.0, 22.0, 22.0);
            let ck = format!("exeicon:{}", r.key);
            if !self.img_cache.contains_key(&ck) {
                if self.img_cache.len() > 160 {
                    self.img_cache.clear();
                }
                let bmp = r.icon.as_deref().and_then(|px| self.gfx.make_bitmap(32, 32, px)).map(|b| (b, 32, 32));
                self.img_cache.insert(ck.clone(), bmp);
            }
            match self.img_cache.get(&ck).cloned().flatten() {
                Some((b, _, _)) => self.gfx.image_rr(&b, ir, 4.0),
                None => {
                    let hue = r.key.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
                    let pal = [(0x6AAEFF, 0x2D62EA), (0xB79BFF, 0x7445F0), (0xFF9A6A, 0xE8563A), (0x3EE0B0, 0x0E9F80), (0xFFC94D, 0xE89A12)];
                    let (a1, a2) = pal[(hue % 5) as usize];
                    self.gfx.fill_rr_grad(ir, 6.0, rgba(crate::widgets::hex3(a1), 1.0), rgba(crate::widgets::hex3(a2), 1.0));
                    let l: String = r.display.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                    self.gfx.text(&l, ir, 11.0, 750, rgba([1.0; 3], 1.0), Align::Center);
                }
            }
            let tx = rr.left + 38.0;
            let name_w = rr.right - tx - 230.0;
            let name = if r.procs.len() > 1 { format!("{}  ({})", r.display, r.procs.len()) } else { r.display.clone() };
            self.gfx.text_raw(&name, rect(tx, rr.top, name_w, RH), 13.0, 550, th.text(1.0), Align::Left);
            self.tip(rect(tx, rr.top, name_w, RH), &r.key);
            let cpu_col = if r.cpu >= 50.0 { RED } else if r.cpu >= 15.0 { ORANGE } else { th.t.text };
            self.gfx.text(&format!("%{:.1}", r.cpu), rect(rr.right - 210.0, rr.top, 70.0, RH), 12.5, 600, rgba(cpu_col, 1.0), Align::Right);
            self.gfx.text(&fmt_mem(r.mem), rect(rr.right - 136.0, rr.top, 76.0, RH), 12.5, 500, th.muted(1.0), Align::Right);

            let br = rect(rr.right - 50.0, rr.top + 3.0, 44.0, 26.0);
            if r.protected {
                if hov {
                    self.gfx.icon('\u{E72E}', br, 12.0, th.muted(0.8));
                    self.tip(br, "Sistem süreci: kapatılamaz");
                }
            } else if mine {
                match &self.tm.end {
                    EndState::Confirm { .. } => {
                        if self.button(br, "Kapat", Btn::Danger) {
                            act = Some(Act::Confirm(i));
                        }
                        self.tip(br, "Kaydedilmemiş iş kaybolabilir · sağ tık: vazgeç");
                        if self.take_rclick(rr) {
                            act = Some(Act::Cancel);
                        }
                    }
                    EndState::Closing { .. } => {
                        self.gfx.text("Kapanıyor…", rect(rr.right - 92.0, rr.top, 84.0, RH), 10.5, 600, th.muted(1.0), Align::Right);
                    }
                    EndState::OfferForce { .. } => {
                        if self.button(br, "Zorla", Btn::Danger) {
                            act = Some(Act::Force);
                        }
                        self.tip(br, "Yanıt vermiyor: zorla kapat");
                    }
                    EndState::Idle => {}
                }
            } else {
                if self.icon_button(br, '\u{E711}', Btn::Normal) {
                    act = Some(Act::Ask(r.key.clone()));
                }
                self.tip(br, "Görevi sonlandır");
            }
            self.hot(rr, 0, HotKind::Button);
        }
        self.end_scroll(SC_TM, lr, rows.len() as f32 * (RH + 2.0));
        match act {
            Some(Act::Ask(k)) => self.tm.request(&k),
            Some(Act::Confirm(i)) => self.tm.confirm(&rows[i]),
            Some(Act::Force) => self.tm.force(),
            Some(Act::Cancel) => self.tm.end = EndState::Idle,
            None => {}
        }
    }
}
