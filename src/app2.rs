use crate::app::{App, PillMode, Tab, T_LAYOUT, T_WEB, TOP_GAP};
use crate::gfx::Rect;
use crate::platform;
use crate::AppEvent;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SLEEP_MIN: [u64; 6] = [0, 15, 30, 45, 60, 90];
const DND_MIN: [u64; 5] = [0, 30, 60, 120, 24 * 60];

impl App {
    pub fn drain_events(&mut self) {
        let evs: Vec<AppEvent> = std::mem::take(&mut *self.shared.events.lock().unwrap());
        for e in evs {
            match e {
                AppEvent::DownloadDone(name, path) => self.notify_action("İndirme tamamlandı", &format!("{name} · açmak için tıkla"), '\u{E896}', path),
                AppEvent::Privacy(text, icon) => {
                    if self.cfg.privacy_dots {
                        self.flash(&text, icon);
                    }
                }
                AppEvent::OcrDone(text) => {
                    if text.trim().is_empty() {
                        self.notify_user("Metin bulunamadı", "Seçtiğin alanda okunabilir yazı yok", '\u{E8D2}');
                    } else {
                        crate::clip::set_text(&text);
                        self.edit_mut(crate::pages::ID_TR_IN, true).set(&text);
                        self.cfg.ai_mode = 2;
                        self.ai_web = None;
                        self.user_hidden = false;
                        self.apply_visibility();
                        self.set_tab(Tab::Assist);
                        self.set_expanded(true);
                        self.pinned = true;
                        self.save_cfg();
                    }
                }
                AppEvent::RecDone(path) => {
                    self.recorder = None;
                    self.apply_capture_affinity();
                    if let Some(p) = path {
                        self.notify_action("Ekran kaydı kaydedildi", "Videoyu açmak için tıkla", '\u{E714}', p);
                    }
                }
                AppEvent::Flash(s, i) => self.flash(&s, i),
                AppEvent::Info(s) => self.notify_user("Ada", &s, '\u{E946}'),
                AppEvent::Converted(body, path) => self.notify_action("Dönüştürüldü", &format!("{body} · açmak için tıkla"), '\u{E8AB}', path),
            }
        }
    }

    pub fn raw_key(&mut self, lp: LPARAM) {
        use windows::Win32::UI::Input::*;
        unsafe {
            let hdr = std::mem::size_of::<RAWINPUTHEADER>() as u32;
            let mut size = 0u32;
            GetRawInputData(HRAWINPUT(lp.0 as _), RID_INPUT, None, &mut size, hdr);
            if size == 0 || size > 256 {
                return;
            }
            let mut buf = vec![0u8; size as usize];
            if GetRawInputData(HRAWINPUT(lp.0 as _), RID_INPUT, Some(buf.as_mut_ptr() as *mut _), &mut size, hdr) != size {
                return;
            }
            let ri = &*(buf.as_ptr() as *const RAWINPUT);
            if ri.header.dwType != RIM_TYPEKEYBOARD.0 {
                return;
            }
            let kb = ri.data.keyboard;
            let up = kb.Flags as u32 & RI_KEY_BREAK != 0;
            let vk = kb.VKey;
            if vk == VK_CAPITAL.0 {
                if !up && !self.caps_down {
                    self.caps_down = true;
                    self.caps = !self.caps;
                    if self.cfg.key_notices {
                        let t = if self.caps { "Caps Lock açık" } else { "Caps Lock kapalı" };
                        self.flash(t, '\u{E765}');
                    }
                } else if up {
                    self.caps_down = false;
                }
            } else if up && [VK_SHIFT.0, VK_LSHIFT.0, VK_RSHIFT.0, VK_MENU.0, VK_LMENU.0, VK_RMENU.0, VK_SPACE.0, VK_LWIN.0, VK_CONTROL.0].contains(&vk) {
                SetTimer(self.hwnd, T_LAYOUT, 350, None);
            }
        }
    }

    pub fn tick_extras(&mut self) {
        crate::audio::watch_volume(self.hwnd);
        if let Some((_, ac)) = platform::battery() {
            if self.last_ac == Some(false) && ac && self.cfg.charge_anim {
                self.charging = Some(Instant::now());
                self.dirty = true;
            }
            self.last_ac = Some(ac);
        }
        if platform::awake_expired() {
            self.flash("Uyanık kalma süresi bitti", '\u{E708}');
        }
        // Bir dakika hiçbir şey açık değilse çizim önbellekleri boşaltılır.
        if self.expanded || crate::dockpop::pop_open() {
            self.idle_ticks = 0;
        } else {
            self.idle_ticks += 1;
            if self.idle_ticks == 60 {
                crate::gfx::trim();
            }
        }
        if self.sleep_at.map(|t| Instant::now() >= t).unwrap_or(false) {
            self.sleep_at = None;
            let playing = {
                let m = self.shared.media.lock().unwrap();
                m.active && m.playing
            };
            if playing {
                let _ = self.media_tx.send(crate::media::MediaCmd::PlayPause);
            }
            self.notify_user("Uyku zamanlayıcı", "Müzik durduruldu. İyi geceler!", '\u{E708}');
        }
        if let Some(t) = self.dnd_until {
            if Instant::now() >= t {
                self.dnd_until = None;
                let n = std::mem::take(&mut self.dnd_missed);
                if n > 0 {
                    self.notify_user("Rahatsız etme bitti", &format!("Bu sürede {n} bildirim geldi"), '\u{E708}');
                }
            }
        }
        let now = chrono::Local::now().naive_local();
        let soon: Vec<crate::ics::CalEvent> = {
            let c = self.shared.calendar.lock().unwrap();
            c.events.iter().filter(|e| !e.all_day && e.start > now && e.start - now <= chrono::Duration::minutes(10)).cloned().collect()
        };
        for e in soon {
            if !self.cal_notified.contains(&e.uid) {
                self.cal_notified.push(e.uid.clone());
                let mins = (e.start - now).num_minutes().max(1);
                let body = format!("{} · {mins} dk sonra", e.title);
                match e.link.clone() {
                    Some(l) => self.notify_action("Toplantı yaklaşıyor", &format!("{body} · katılmak için tıkla"), '\u{EC92}', l),
                    None => self.notify_user("Toplantı yaklaşıyor", &body, '\u{EC92}'),
                }
            }
        }
        if self.cfg.follow_mouse && !self.expanded && !self.cfg.pos_locked {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let cur = platform::monitor_rect_at(pt.x, pt.y);
            let mine = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
            if cur != mine {
                let fx = (self.anchor.0 - mine.left) as f32 / (mine.right - mine.left).max(1) as f32;
                let dy = self.anchor.1 - mine.top;
                self.anchor = (cur.left + ((cur.right - cur.left) as f32 * fx) as i32, cur.top + dy);
                self.place_window();
            }
        }
        if self.flash.as_ref().map(|f| f.2.elapsed().as_millis() > 1700).unwrap_or(false) {
            self.flash = None;
        }
        if self.water_alert.map(|t| t.elapsed().as_millis() > crate::water::WATER_ALERT_MS + 100).unwrap_or(false) && !(self.hovered && self.pill_mode == PillMode::Water) {
            self.water_alert = None;
            self.apply_visibility();
        }
        if self.lowbat.as_ref().map(|b| b.3.elapsed().as_millis() > crate::water::LOWBAT_MS + 100).unwrap_or(false) {
            self.lowbat = None;
            self.apply_visibility();
        }
        if self.goal_alert.as_ref().map(|g| g.at.elapsed().as_millis() > crate::water::GOAL_ALERT_MS + 100).unwrap_or(false) {
            self.goal_alert = None;
            self.apply_visibility();
        }
    }

    pub fn apply_web(&mut self) {
        let settled = self.expanded && self.open.pos > 0.97 && (self.h.pos - self.h.target).abs() < 2.0 && (self.w.pos - self.w.target).abs() < 2.0;
        let visible = unsafe { IsWindowVisible(self.hwnd).as_bool() };
        match self.web_req.clone().filter(|_| settled && visible) {
            Some((key, url, r)) => {
                let s = self.scale;
                let x = self.win.0 + (r.left * s).round() as i32;
                let y = self.win.1 + (r.top * s).round() as i32;
                let w = ((r.right - r.left) * s).round() as i32;
                let h = ((r.bottom - r.top) * s).round() as i32;
                crate::web::show(self.hwnd, &key, &url, x, y, w, h, (28.0 * s) as i32, self.th.t.bg.1, self.th.t.dark);
                if !self.web_timer {
                    self.web_timer = true;
                    unsafe {
                        SetTimer(self.hwnd, T_WEB, 200, None);
                    }
                }
            }
            None => crate::web::hide(),
        }
    }

    pub fn web_area(&mut self, key: &str, url: &str, r: Rect) {
        self.web_req = Some((key.to_string(), url.to_string(), r));
    }

    pub fn mixer_list(&mut self) -> Vec<crate::audio::AppVol> {
        if self.mixer.0.map(|t| t.elapsed() > Duration::from_millis(900)).unwrap_or(true) {
            self.mixer = (Some(Instant::now()), crate::audio::sessions());
        }
        self.mixer.1.clone()
    }

    pub fn output_list(&mut self) -> Vec<crate::audio::Output> {
        if self.outputs.0.map(|t| t.elapsed() > Duration::from_secs(3)).unwrap_or(true) {
            self.outputs = (Some(Instant::now()), crate::audio::outputs());
        }
        self.outputs.1.clone()
    }

    pub fn set_position(&mut self, k: u8) {
        let mon = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
        let d = platform::monitor_dpi_at(self.anchor.0, self.anchor.1) as f32 / 96.0;
        let top = mon.top + (TOP_GAP * d) as i32;
        let side = (240.0 * d) as i32;
        self.anchor = match k {
            1 => (mon.left + side, top),
            2 => (mon.right - side, top),
            3 => ((mon.left + mon.right) / 2, (mon.top + mon.bottom) / 2 - (120.0 * d) as i32),
            _ => ((mon.left + mon.right) / 2, top),
        };
        self.cfg.pos = Some(self.anchor);
        self.save_cfg();
        self.place_window();
    }

    pub fn context_menu(&mut self) {
        crate::extras::dark_menus(self.th.t.dark);
        let outs = crate::audio::outputs();
        let rec_hk = self.hotkey_name(crate::app::HK_RECORD);
        let hide_hk = self.hotkey_name(crate::app::HK_HIDE);
        let pick_hk = self.hotkey_name(crate::app::HK_PICK);
        let ocr_hk = self.hotkey_name(crate::app::HK_OCR);
        let cmd = unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let item = |m: HMENU, id: usize, text: &str, checked: bool| {
                let h = HSTRING::from(crate::i18n::trs(text));
                let _ = AppendMenuW(m, if checked { MF_STRING | MF_CHECKED } else { MF_STRING }, id, &h);
            };
            let sub = |m: HMENU, s: HMENU, text: &str| {
                let h = HSTRING::from(crate::i18n::trs(text));
                let _ = AppendMenuW(m, MF_POPUP, s.0 as usize, &h);
            };
            let sep = |m: HMENU| {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            };
            item(m, 1, "Ayarlar…", false);
            sep(m);
            let pos = CreatePopupMenu().unwrap_or_default();
            item(pos, 10, "Orta üst", false);
            item(pos, 11, "Sol üst", false);
            item(pos, 12, "Sağ üst", false);
            item(pos, 13, "Ekranın ortası", false);
            sep(pos);
            item(pos, 14, "Konumu kilitle", self.cfg.pos_locked);
            item(pos, 15, "Fareyle başka ekrana geç", self.cfg.follow_mouse);
            sub(m, pos, "Konum");
            let size = CreatePopupMenu().unwrap_or_default();
            for (i, v) in [80u8, 90, 100, 115, 130].iter().enumerate() {
                item(size, 20 + i, &format!("%{v}"), self.cfg.ui_scale == *v);
            }
            sub(m, size, "Boyut");
            let th = CreatePopupMenu().unwrap_or_default();
            for (i, t) in crate::theme::THEMES.iter().enumerate() {
                item(th, 30 + i, t.name, self.cfg.theme as usize == i);
            }
            sep(th);
            item(th, 49, "Vurgu rengi duvar kağıdından", self.cfg.wall_accent);
            sub(m, th, "Tema");
            let look = CreatePopupMenu().unwrap_or_default();
            item(look, 50, "Çentik görünümü (üst kenardayken)", self.cfg.notch);
            item(look, 51, "Ekran görüntüsü ve kayıtlarda gizle", self.cfg.hide_in_capture);
            item(look, 52, "Müzikte albüm kapağı renkleri", self.cfg.art_colors);
            sub(m, look, "Görünüm");
            let so = CreatePopupMenu().unwrap_or_default();
            for (i, o) in outs.iter().enumerate().take(20) {
                item(so, 60 + i, &o.name, o.default);
            }
            if outs.is_empty() {
                let _ = AppendMenuW(so, MF_STRING | MF_GRAYED, 0, &HSTRING::from(crate::i18n::trs("Ses cihazı bulunamadı")));
            }
            sub(m, so, "Ses çıkışı");
            let sl = CreatePopupMenu().unwrap_or_default();
            let left = self.sleep_at.map(|t| t.saturating_duration_since(Instant::now()).as_secs() / 60 + 1);
            for (i, mn) in SLEEP_MIN.iter().enumerate() {
                let label = if *mn == 0 { "Kapalı".to_string() } else if *mn < 60 { format!("{mn} dakika sonra") } else { format!("{} saat sonra", *mn as f32 / 60.0).replace(".5", ",5") };
                item(sl, 80 + i, &label, (*mn == 0 && left.is_none()) || false);
            }
            let sl_title = match left {
                Some(m) => format!("Uyku zamanlayıcı ({m} dk kaldı)"),
                None => "Uyku zamanlayıcı".into(),
            };
            sub(m, sl, &sl_title);
            let dn = CreatePopupMenu().unwrap_or_default();
            let dleft = self.dnd_until.filter(|t| *t > Instant::now()).map(|t| t.saturating_duration_since(Instant::now()).as_secs() / 60 + 1);
            for (i, mn) in DND_MIN.iter().enumerate() {
                let label = match mn {
                    0 => "Kapalı".to_string(),
                    m if *m >= 24 * 60 => "Ben kapatana kadar".to_string(),
                    m if *m < 60 => format!("{m} dakika"),
                    m => format!("{} saat", m / 60),
                };
                item(dn, 90 + i, &label, *mn == 0 && dleft.is_none());
            }
            let dn_title = match dleft {
                Some(m) if m < 24 * 60 - 1 => format!("Rahatsız etme ({m} dk kaldı)"),
                Some(_) => "Rahatsız etme (açık)".into(),
                None => "Rahatsız etme".into(),
            };
            sub(m, dn, &dn_title);
            sep(m);
            let rec = if self.recorder.is_some() { format!("Kaydı durdur\t{rec_hk}") } else { format!("Ekranı kaydet\t{rec_hk}") };
            item(m, 100, &rec, false);
            item(m, 104, "Ekran görüntüsü (alan)", false);
            item(m, 102, &format!("Ekrandan metin oku\t{ocr_hk}"), false);
            item(m, 103, "QR kod okut", false);
            item(m, 101, &format!("Renk seç\t{pick_hk}"), false);
            sep(m);
            item(m, 110, "Açık tut", self.pinned);
            item(m, 111, &format!("Gizle (yukarı fırlat)\t{hide_hk}"), false);
            item(m, 113, "Orta üste al", false);
            sep(m);
            item(m, 112, "Çıkış", false);
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, 0, self.hwnd, None);
            let _ = DestroyMenu(m);
            r.0 as usize
        };
        match cmd {
            0 => {}
            1 => {
                self.user_hidden = false;
                self.apply_visibility();
                self.set_tab(Tab::Settings);
                self.set_expanded(true);
                self.pinned = true;
            }
            10..=13 => self.set_position((cmd - 10) as u8),
            14 => {
                self.cfg.pos_locked = !self.cfg.pos_locked;
                self.save_cfg();
            }
            15 => {
                self.cfg.follow_mouse = !self.cfg.follow_mouse;
                self.save_cfg();
            }
            20..=24 => {
                self.cfg.ui_scale = [80u8, 90, 100, 115, 130][cmd - 20];
                self.save_cfg();
                self.apply_scale();
            }
            30..=48 => {
                if cmd - 30 < crate::theme::THEMES.len() {
                    self.cfg.theme = (cmd - 30) as u8;
                    self.save_cfg();
                }
            }
            49 => {
                self.cfg.wall_accent = !self.cfg.wall_accent;
                if self.cfg.wall_accent {
                    self.cfg.accent = None;
                    self.cfg.wall_color = crate::extras::wallpaper_color();
                }
                self.save_cfg();
            }
            50 => {
                self.cfg.notch = !self.cfg.notch;
                self.save_cfg();
                if self.cfg.notch {
                    self.center_top();
                } else {
                    self.place_window();
                }
            }
            51 => {
                self.cfg.hide_in_capture = !self.cfg.hide_in_capture;
                self.save_cfg();
                self.apply_capture_affinity();
            }
            52 => {
                self.cfg.art_colors = !self.cfg.art_colors;
                self.save_cfg();
            }
            60..=79 => {
                if let Some(o) = outs.get(cmd - 60) {
                    if crate::audio::set_default_output(&o.id) {
                        self.flash(&format!("Ses çıkışı: {}", o.name), '\u{E7F5}');
                    }
                    self.outputs.0 = None;
                }
            }
            80..=85 => {
                let mn = SLEEP_MIN[cmd - 80];
                self.sleep_at = if mn == 0 { None } else { Some(Instant::now() + Duration::from_secs(mn * 60)) };
                if mn > 0 {
                    self.flash(&format!("Müzik {mn} dk sonra duracak"), '\u{E708}');
                }
            }
            90..=94 => {
                let mn = DND_MIN[cmd - 90];
                if mn == 0 {
                    self.dnd_until = Some(Instant::now());
                } else {
                    self.dnd_until = Some(Instant::now() + Duration::from_secs(mn * 60));
                    self.flash("Rahatsız etme açık", '\u{E708}');
                }
            }
            100 => self.toggle_recording(),
            101 => self.start_tool(3),
            102 => self.start_tool(1),
            103 => self.start_tool(2),
            104 => self.start_capture(0, 200),
            110 => {
                self.pinned = !self.pinned;
                if self.pinned {
                    self.set_expanded(true);
                }
            }
            111 => {
                self.set_expanded(false);
                self.stowed = true;
                self.tucked = true;
            }
            112 => unsafe { PostQuitMessage(0) },
            113 => self.center_top(),
            _ => {}
        }
        let _ = PillMode::Idle;
        self.dirty = true;
    }
}

use crate::gfx::{rect, rgba, Align};
use crate::theme::{GREEN, ORANGE, RED};

impl App {
    pub fn draw_pill_extra(&mut self, r: Rect) {
        let th = self.th;
        let (l, t, rt) = (r.left, r.top, r.right);
        let h = r.bottom - r.top;
        let cy = t + h / 2.0;
        match self.pill_mode {
            PillMode::Water => self.draw_water_pill(r),
            PillMode::LowBat => self.draw_lowbat_pill(r),
            PillMode::Goal => self.draw_goal_pill(r),
            PillMode::Flash => {
                let (text, icon) = self.flash.as_ref().map(|f| (f.0.clone(), f.1)).unwrap_or_default();
                let caps_on = text.starts_with("Caps Lock açık");
                let col = if caps_on { rgba(th.t.accent2, 1.0) } else { th.acc(1.0) };
                self.gfx.icon(icon, rect(l + 10.0, t, 24.0, h), 13.0, col);
                self.gfx.text(&text, rect(l + 38.0, t, rt - l - 50.0, h), 12.5, 600, th.text(1.0), Align::Left);
            }
            PillMode::Charging => {
                let p = self.charging.map(|c| c.elapsed().as_secs_f32()).unwrap_or(9.0);
                let (pct, _) = platform::battery().unwrap_or((100, true));
                self.set_continuous();
                let bw = 34.0;
                let br = rect(l + 12.0, cy - 7.0, bw, 14.0);
                self.gfx.stroke_rr(br, 3.5, th.text(0.8), 1.4);
                self.gfx.fill_rr(rect(br.right + 1.5, cy - 3.0, 2.5, 6.0), 1.0, th.text(0.8));
                let fill = (pct as f32 / 100.0) * (0.4 + 0.6 * (p / 1.1).min(1.0));
                self.gfx.fill_rr(rect(br.left + 2.0, br.top + 2.0, ((bw - 4.0) * fill).max(2.0), 10.0), 2.0, rgba(GREEN, 1.0));
                let sx = br.left + ((p * 1.4) % 1.0) * bw;
                self.gfx.fill_rr(rect(sx.min(br.right - 4.0), br.top + 2.0, 3.0, 10.0), 1.5, rgba([1.0; 3], 0.45));
                self.gfx.icon('\u{E945}', rect(br.left, t, bw, h), 9.0, th.text(1.0));
                self.gfx.text("Şarj oluyor", rect(l + 58.0, t, 120.0, h), 12.5, 600, th.text(1.0), Align::Left);
                self.gfx.text(&format!("%{pct}"), rect(rt - 60.0, t, 48.0, h), 13.0, 700, rgba(GREEN, 1.0), Align::Right);
            }
            PillMode::Recording => {
                let secs = self.recorder.as_ref().map(|r| r.started.elapsed().as_secs()).unwrap_or(0);
                let pulse = 0.5 + 0.5 * (self.t * 3.0).sin().abs();
                self.set_continuous();
                self.gfx.circle(l + 18.0, cy, 5.0, rgba(RED, pulse));
                self.gfx.text(&format!("{:02}:{:02}", secs / 60, secs % 60), rect(l + 30.0, t, 60.0, h), 13.5, 700, th.text(1.0), Align::Left);
                let sr = rect(rt - 66.0, t + 6.0, 56.0, h - 12.0);
                self.gfx.fill_rr(sr, (h - 12.0) / 2.0, rgba(RED, 0.25));
                self.gfx.text("Durdur", sr, 11.0, 650, th.text(1.0), Align::Center);
            }
            PillMode::Job => {
                let jobs = self.shared.jobs.lock().unwrap().clone();
                let Some(j) = jobs.first().cloned() else { return };
                let rx = l + 20.0;
                self.gfx.ring(rx, cy, 8.5, th.ov(0.18), 2.6);
                match j.frac {
                    Some(f) => self.gfx.arc(rx, cy, 8.5, 0.0, 360.0 * f.clamp(0.0, 1.0), th.acc(1.0), 2.6),
                    None => {
                        self.set_continuous();
                        self.gfx.arc(rx, cy, 8.5, (self.t * 300.0) % 360.0, 90.0, th.acc(1.0), 2.6);
                    }
                }
                let icon = match j.kind {
                    crate::extras::JobKind::Download => '\u{E896}',
                    crate::extras::JobKind::Copy => '\u{E8C8}',
                    crate::extras::JobKind::Archive => '\u{F012}',
                };
                self.gfx.icon(icon, rect(rx - 8.0, t, 16.0, h), 8.0, th.text(0.9));
                let mut right = rt - 12.0;
                if let Some(f) = j.frac {
                    let s = format!("%{:.0}", f * 100.0);
                    self.gfx.text(&s, rect(right - 40.0, t, 40.0, h), 12.5, 700, th.acc(1.0), Align::Right);
                    right -= 46.0;
                }
                if let Some(sp) = j.speed {
                    let s = crate::extras::fmt_speed(sp);
                    let w = self.gfx.measure(&s, 11.5, 500);
                    self.gfx.text(&s, rect(right - w, t, w + 2.0, h), 11.5, 500, th.muted(1.0), Align::Left);
                    right -= w + 8.0;
                }
                let more = if jobs.len() > 1 { format!(" +{}", jobs.len() - 1) } else { String::new() };
                self.gfx.text(&format!("{}{more}", j.name), rect(rx + 16.0, t, right - rx - 20.0, h), 12.0, 550, th.text(1.0), Align::Left);
            }
            PillMode::Meeting => {
                let Some(m) = self.meeting_now() else { return };
                let now = chrono::Local::now().naive_local();
                let mins = (m.start - now).num_minutes();
                let when = if mins > 0 { format!("{mins} dk") } else { "Şimdi".into() };
                self.gfx.icon('\u{E8F2}', rect(l + 10.0, t, 24.0, h), 13.0, th.acc(1.0));
                let label_w = if m.link.is_some() { 64.0 } else { 0.0 };
                self.gfx.text_raw(&m.title, rect(l + 38.0, t, rt - l - 100.0 - label_w, h), 12.0, 600, th.text(1.0), Align::Left);
                let ww = self.gfx.measure(&when, 12.0, 700);
                self.gfx.text(&when, rect(rt - 12.0 - label_w - ww, t, ww + 2.0, h), 12.0, 700, rgba(if mins <= 1 { ORANGE } else { th.accent }, 1.0), Align::Left);
                if m.link.is_some() {
                    let jr = rect(rt - 66.0, t + 6.0, 56.0, h - 12.0);
                    self.gfx.fill_rr(jr, (h - 12.0) / 2.0, th.acc(1.0));
                    self.gfx.text("Katıl", jr, 11.0, 700, th.on_acc(), Align::Center);
                }
            }
            _ => {}
        }
    }
}
