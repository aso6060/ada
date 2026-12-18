use crate::app::App;
use crate::gfx::{inset, rect, rgba, Align, Rect};
use crate::theme::{GREEN, ORANGE, RED};
use crate::widgets::{Btn, HotKind};
use std::sync::atomic::Ordering;

pub const ID_ICS: u32 = 41;
const S_APPVOL: u32 = 300;

pub const SERVICES: [(&str, &str, Option<&str>, &str, u32, bool); 7] = [
    ("YouTube Music", "https://music.youtube.com/", None, "music.youtube.com", 0xFF0033, false),
    ("YouTube", "https://www.youtube.com/", None, "youtube.com", 0xFF0000, false),
    ("Spotify", "https://open.spotify.com/", Some("spotify:"), "spotify.com", 0x1DB954, true),
    ("SoundCloud", "https://soundcloud.com/discover", None, "soundcloud.com", 0xFF5500, false),
    ("Deezer", "https://www.deezer.com/", None, "deezer.com", 0xA238FF, false),
    ("Apple Music", "https://music.apple.com/", None, "music.apple.com", 0xFA2D48, true),
    ("Radyo", "https://radio.garden/", None, "radio.garden", 0x2FBF71, false),
];

impl App {
    pub fn page_media(&mut self, c: Rect) {
        if let Some(i) = self.segmented(rect(c.left, c.top, 330.0, 30.0), &["Çalan", "Servisler", "Ses"], self.cfg.media_mode.min(2) as usize) {
            self.cfg.media_mode = i as u8;
            self.save_cfg();
        }
        let body = rect(c.left, c.top + 40.0, c.right - c.left, c.bottom - c.top - 40.0);
        match self.cfg.media_mode {
            1 => self.media_services(body),
            2 => self.media_mixer(body),
            _ => self.page_media_now(body),
        }
    }

    fn media_services(&mut self, b: Rect) {
        let th = self.th;
        if !crate::web::available() {
            self.empty_state(b, '\u{E774}', (0x6AAEFF, 0x2D62EA), "WebView2 bulunamadı", "Gömülü oynatıcı için Microsoft Edge WebView2 Runtime gerekiyor. Windows 11'de normalde yüklüdür.");
            return;
        }
        let cur = SERVICES.iter().position(|s| s.0 == self.cfg.web_service);
        let mut x = b.left;
        let mut clicked = None;
        let text_w: Vec<f32> = SERVICES.iter().map(|s| self.gfx.measure(s.0, 11.5, 600)).collect();
        let pad = ((b.right - b.left - text_w.iter().sum::<f32>() - 6.0 * (SERVICES.len() - 1) as f32) / SERVICES.len() as f32).clamp(30.0, 44.0);
        for (i, s) in SERVICES.iter().enumerate() {
            let w = text_w[i] + pad;
            let r = rect(x, b.top, w, 30.0);
            let sel = cur == Some(i);
            let hov = self.mouse_in(r);
            self.gfx.fill_rr(r, 15.0, if sel { th.acc(0.28) } else { th.ov(if hov { 0.12 } else { 0.06 }) });
            self.service_logo(rect(r.left + 8.0, r.top + 6.0, 18.0, 18.0), s.3, s.4, s.0);
            self.gfx.text(s.0, rect(r.left + 30.0, r.top, w - 30.0, 30.0), 11.5, if sel { 700 } else { 600 }, th.text(if sel { 1.0 } else { 0.85 }), Align::Left);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                clicked = Some(i);
            }
            x += w + 6.0;
        }
        if let Some(i) = clicked {
            if cur == Some(i) {
                crate::web::navigate(&format!("music:{}", SERVICES[i].0), SERVICES[i].1);
            }
            self.cfg.web_service = SERVICES[i].0.to_string();
            self.save_cfg();
        }
        let Some(i) = SERVICES.iter().position(|s| s.0 == self.cfg.web_service) else {
            let r = rect(b.left, b.top + 44.0, b.right - b.left, b.bottom - b.top - 44.0);
            self.gfx.fill_rr(r, 18.0, th.ov(0.04));
            self.gfx.text("Bir servis seç: ada içinde açılır, panel kapansa da müzik çalmaya devam eder.", r, 12.5, 500, th.muted(1.0), Align::Center);
            return;
        };
        let s = SERVICES[i];
        let key = format!("music:{}", s.0);
        let ty = b.top + 40.0;
        if self.icon_button(rect(b.left, ty, 30.0, 26.0), '\u{E72B}', Btn::Ghost) {
            crate::web::back(&key);
        }
        self.tip(rect(b.left, ty, 30.0, 26.0), "Geri");
        if self.icon_button(rect(b.left + 34.0, ty, 30.0, 26.0), '\u{E72C}', Btn::Ghost) {
            crate::web::reload(&key);
        }
        self.tip(rect(b.left + 34.0, ty, 30.0, 26.0), "Yenile");
        if s.5 {
            self.gfx.text("Bu servis korumalı içerik kullanır; çalmazsa uygulamada aç.", rect(b.left + 72.0, ty, 340.0, 26.0), 11.0, 500, rgba(ORANGE, 1.0), Align::Left);
        }
        let mut rx = b.right;
        if self.button_icon(rect(rx - 110.0, ty, 110.0, 26.0), Some('\u{E8A7}'), "Tarayıcıda", Btn::Ghost) {
            let u = crate::web::url(&key).unwrap_or_else(|| s.1.to_string());
            crate::platform::open(&u);
        }
        rx -= 116.0;
        if let Some(app) = s.2 {
            if self.button_icon(rect(rx - 110.0, ty, 110.0, 26.0), Some('\u{E7F6}'), "Uygulamada", Btn::Ghost) {
                crate::platform::open(app);
            }
            rx -= 116.0;
        }
        if crate::web::is_open(&key) {
            if self.icon_button(rect(rx - 30.0, ty, 30.0, 26.0), '\u{E711}', Btn::Ghost) {
                crate::web::close(&key);
                self.cfg.web_service.clear();
                self.save_cfg();
                return;
            }
            self.tip(rect(rx - 30.0, ty, 30.0, 26.0), "Kapat (müziği durdurur)");
        }
        let area = rect(b.left, ty + 34.0, b.right - b.left, b.bottom - ty - 36.0);
        self.gfx.fill_rr(area, 16.0, th.ov(0.05));
        match crate::web::error() {
            Some(e) => self.gfx.text(&format!("Açılamadı: {e}"), area, 12.0, 500, rgba(RED, 1.0), Align::Center),
            None => {
                if !crate::web::ready(&key) {
                    self.gfx.text("Yükleniyor…", area, 12.0, 500, th.muted(1.0), Align::Center);
                }
                self.web_area(&key, s.1, area);
            }
        }
    }

    fn service_logo(&mut self, r: Rect, domain: &str, col: u32, name: &str) {
        let p = crate::ai::logo_path(domain);
        if p.exists() {
            if let Some((bmp, _, _)) = self.thumb(&p.to_string_lossy(), 64) {
                self.gfx.image_rr(&bmp, r, 4.0);
                return;
            }
        }
        let c = crate::widgets::hex3(col);
        self.gfx.fill_rr(r, 5.0, rgba(c, 1.0));
        let ch: String = name.chars().take(1).collect();
        self.gfx.text(&ch, r, (r.bottom - r.top) * 0.6, 800, rgba([1.0; 3], 1.0), Align::Center);
    }

    fn media_mixer(&mut self, b: Rect) {
        let th = self.th;
        let apps = self.mixer_list();
        let outs = self.output_list();
        let list_h = b.bottom - b.top - 84.0;
        let lr = rect(b.left, b.top, b.right - b.left, list_h);
        if apps.is_empty() {
            self.gfx.fill_rr(lr, 16.0, th.ov(0.04));
            self.gfx.text("Şu an ses çıkaran bir uygulama yok.", lr, 12.5, 500, th.muted(1.0), Align::Center);
        } else {
            let rowh = 40.0;
            for (i, a) in apps.iter().enumerate().take(((list_h + 4.0) / (rowh + 4.0)) as usize) {
                let r = rect(lr.left, lr.top + i as f32 * (rowh + 4.0), lr.right - lr.left, rowh);
                self.gfx.fill_rr(r, 12.0, th.ov(if a.active { 0.07 } else { 0.04 }));
                if a.active {
                    self.gfx.circle(r.left + 12.0, r.top + rowh / 2.0, 3.0, rgba(GREEN, 1.0));
                }
                self.gfx.text(&a.name, rect(r.left + 22.0, r.top, 150.0, rowh), 12.5, 600, th.text(if a.muted { 0.5 } else { 0.95 }), Align::Left);
                let mr = rect(r.left + 176.0, r.top + 6.0, 28.0, 28.0);
                if self.icon_button(mr, if a.muted || a.vol == 0.0 { crate::ui::I_MUTE } else { crate::ui::I_VOL }, Btn::Ghost) {
                    crate::audio::toggle_app_mute(&a.key);
                    self.mixer.0 = None;
                }
                let sr = rect(r.left + 214.0, r.top + 10.0, r.right - r.left - 270.0, 20.0);
                if let Some(nv) = self.slider(S_APPVOL + i as u32, sr, a.vol) {
                    crate::audio::set_app_volume(&a.key, nv);
                    if let Some(x) = self.mixer.1.get_mut(i) {
                        x.vol = nv;
                    }
                }
                self.gfx.text(&format!("{:.0}", a.vol * 100.0), rect(r.right - 48.0, r.top, 36.0, rowh), 12.0, 650, th.muted(1.0), Align::Right);
            }
        }
        let oy = b.bottom - 76.0;
        self.gfx.text("Ses çıkışı", rect(b.left + 2.0, oy, 200.0, 20.0), 11.0, 700, th.muted(1.0), Align::Left);
        let mut x = b.left;
        let mut y = oy + 24.0;
        for o in outs.iter() {
            let w = (self.gfx.measure(&o.name, 11.5, 600) + 40.0).min(b.right - b.left);
            if x + w > b.right {
                x = b.left;
                y += 34.0;
                if y > b.bottom - 26.0 {
                    break;
                }
            }
            let r = rect(x, y, w, 28.0);
            if self.button_icon(r, Some(if o.name.to_lowercase().contains("kulak") || o.name.to_lowercase().contains("head") { '\u{E7F6}' } else { '\u{E7F5}' }), &o.name, Btn::Chip(o.default)) && !o.default {
                if crate::audio::set_default_output(&o.id) {
                    self.flash(&format!("Ses çıkışı: {}", o.name), '\u{E7F5}');
                }
                self.outputs.0 = None;
            }
            x += w + 6.0;
        }
        if outs.is_empty() {
            self.gfx.text("Ses cihazı bulunamadı", rect(b.left + 2.0, oy + 24.0, 300.0, 28.0), 12.0, 500, th.muted(0.8), Align::Left);
        }
    }

    pub fn page_capture(&mut self, c: Rect) {
        let th = self.th;
        if let Some((text, n, cells)) = self.qr_view.clone() {
            let side = (c.bottom - c.top - 10.0).min(300.0);
            let qr = rect(c.left + 10.0, c.top + 4.0, side, side);
            self.gfx.fill_rr(qr, 16.0, rgba([1.0; 3], 1.0));
            let quiet = 3.0;
            let cell = (side - 24.0) / (n as f32 + quiet * 2.0 - 2.0 * (quiet - 1.0));
            let ox = qr.left + 12.0 + cell;
            let oy = qr.top + 12.0 + cell;
            let cell = (side - 24.0 - 2.0 * cell) / n as f32;
            for yy in 0..n {
                for xx in 0..n {
                    if cells[yy * n + xx] {
                        self.gfx.fill_rect(rect(ox + xx as f32 * cell, oy + yy as f32 * cell, cell + 0.4, cell + 0.4), rgba([0.0; 3], 1.0));
                    }
                }
            }
            let tx = qr.right + 22.0;
            self.gfx.text("QR kod", rect(tx, c.top + 6.0, 300.0, 24.0), 16.0, 750, th.text(1.0), Align::Left);
            self.gfx.text_raw(&text, rect(tx, c.top + 36.0, c.right - tx, 120.0), 12.0, 500, th.muted(1.0), Align::Left);
            if self.button_icon(rect(tx, c.bottom - 44.0, 120.0, 34.0), Some('\u{E72B}'), "Geri", Btn::Normal) {
                self.qr_view = None;
            }
            return;
        }
        let rec_hk = self.hotkey_name(crate::app::HK_RECORD);
        let recording = self.recorder.is_some();
        let tools: [(char, &str, String, u8, (u32, u32)); 5] = [
            ('\u{E8D2}', "Metin oku", self.hotkey_name(crate::app::HK_OCR), 1, (0x6AAEFF, 0x2D62EA)),
            ('\u{ED14}', "QR okut", "Alan seç".into(), 2, (0x3EE08F, 0x0E9F6E)),
            ('\u{E8A1}', "QR oluştur", "Panodaki yazıdan".into(), 4, (0xFFC15E, 0xF07A12)),
            ('\u{E790}', "Renk seç", self.hotkey_name(crate::app::HK_PICK), 3, (0xFF7AB8, 0xE0337E)),
            (if recording { '\u{E71A}' } else { '\u{E714}' }, if recording { "Kaydı durdur" } else { "Ekran kaydı" }, rec_hk, 5, (0xFF8296, 0xE5304F)),
        ];
        let gap = 8.0;
        let tw = (c.right - c.left - 4.0 * gap) / 5.0;
        for (i, (ic, title, sub, k, col)) in tools.iter().enumerate() {
            let r = rect(c.left + i as f32 * (tw + gap), c.top, tw, 74.0);
            let hov = self.mouse_in(r);
            self.gfx.fill_rr_grad(r, 16.0, th.ov(if hov { 0.13 } else { 0.07 }), th.ov(if hov { 0.07 } else { 0.03 }));
            self.icon_tile(rect(r.left + (tw - 30.0) / 2.0, r.top + 8.0, 30.0, 30.0), *ic, *col, 1.0);
            self.gfx.text(title, rect(r.left + 2.0, r.top + 40.0, tw - 4.0, 16.0), 11.5, 700, th.text(1.0), Align::Center);
            self.gfx.text(sub, rect(r.left + 2.0, r.top + 56.0, tw - 4.0, 14.0), 9.5, 500, th.muted(1.0), Align::Center);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                match k {
                    4 => self.make_qr(),
                    5 => self.toggle_recording(),
                    p => self.start_tool(*p),
                }
            }
        }
        let rest = rect(c.left, c.top + 86.0, c.right - c.left, c.bottom - c.top - 86.0);
        self.page_capture_main(rest);
        let _ = inset(rest, 0.0);
    }

    pub fn open_ai_web(&mut self, i: usize, url: String) {
        self.ai_web = Some(i);
        let key = format!("ai:{}", crate::ai::ASSISTANTS[i].0);
        if crate::web::is_open(&key) {
            crate::web::navigate(&key, &url);
        } else {
            self.web_start_url = url;
        }
    }

    pub fn assist_web(&mut self, c: Rect) -> bool {
        let Some(i) = self.ai_web else { return false };
        if !crate::web::available() {
            self.ai_web = None;
            return false;
        }
        let th = self.th;
        let (name, home, _, domain, col) = crate::ai::ASSISTANTS[i];
        let key = format!("ai:{name}");
        if self.icon_button(rect(c.left, c.top, 30.0, 28.0), '\u{E72B}', Btn::Ghost) {
            self.ai_web = None;
            return true;
        }
        self.tip(rect(c.left, c.top, 30.0, 28.0), "Asistanlara dön");
        self.service_logo(rect(c.left + 40.0, c.top + 4.0, 20.0, 20.0), domain, col, name);
        self.gfx.text(name, rect(c.left + 68.0, c.top, 200.0, 28.0), 13.5, 700, th.text(1.0), Align::Left);
        if self.button_icon(rect(c.right - 110.0, c.top, 110.0, 28.0), Some('\u{E8A7}'), "Tarayıcıda", Btn::Ghost) {
            crate::platform::open(&crate::web::url(&key).unwrap_or_else(|| home.to_string()));
        }
        if self.icon_button(rect(c.right - 150.0, c.top, 30.0, 28.0), '\u{E72C}', Btn::Ghost) {
            crate::web::reload(&key);
        }
        let area = rect(c.left, c.top + 36.0, c.right - c.left, c.bottom - c.top - 38.0);
        self.gfx.fill_rr(area, 16.0, th.ov(0.05));
        match crate::web::error() {
            Some(e) => self.gfx.text(&format!("Açılamadı: {e}"), area, 12.0, 500, rgba(RED, 1.0), Align::Center),
            None => {
                if !crate::web::ready(&key) {
                    self.gfx.text("Yükleniyor… İlk açılışta hesabına giriş yapman gerekebilir.", area, 12.0, 500, th.muted(1.0), Align::Center);
                }
                let url = if self.web_start_url.is_empty() { home.to_string() } else { self.web_start_url.clone() };
                self.web_area(&key, &url, area);
            }
        }
        true
    }

    pub fn set_features(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        let before = (self.cfg.wall_accent, self.cfg.hide_in_capture, self.cfg.notch);
        self.section(r.left, y, w, "GÖRÜNÜM");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Çentik görünümü (ekranın üstündeyken)", |c| &mut c.notch),
                ("Müzikte albüm kapağı renkleri", |c| &mut c.art_colors),
                ("Renkleri duvar kağıdından otomatik al (ada, dock, köşe, kutular)", |c| &mut c.wall_accent),
                ("Şarj takılınca animasyon", |c| &mut c.charge_anim),
            ],
        );
        y += 8.0;
        self.section(r.left, y, w, "KÜÇÜK ADADA GÖSTER");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Ses ve parlaklık değişimi", |c| &mut c.osd),
                ("Caps Lock ve klavye düzeni", |c| &mut c.key_notices),
                ("Mikrofon/kamera kullanımı", |c| &mut c.privacy_dots),
                ("İndirme, kopyalama, arşiv ilerlemesi", |c| &mut c.show_jobs),
                ("Oyunlarda FPS (gizlenmek yerine)", |c| &mut c.game_fps),
            ],
        );
        if self.cfg.game_fps {
            let st = crate::fps::STATE.load(Ordering::Relaxed);
            let (msg, col) = match st {
                1 => ("FPS ölçümü çalışıyor", GREEN),
                2 => ("FPS için izin gerekiyor (bir kez, sonra oturumu kapatıp aç)", ORANGE),
                3 => ("FPS ölçümü başlatılamadı", RED),
                _ => ("Oyun tam ekran açılınca başlar", th.accent),
            };
            let rr = rect(r.left, y, w, 38.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.04));
            self.gfx.circle(rr.left + 14.0, y + 19.0, 4.0, rgba(col, 1.0));
            self.gfx.text(msg, rect(rr.left + 26.0, y, w - 150.0, 38.0), 11.5, 500, th.text(0.9), Align::Left);
            if st != 1 && self.button(rect(rr.right - 112.0, y + 5.0, 106.0, 28.0), "İzin ver", Btn::Normal) {
                crate::fps::request_permission();
            }
            y += 46.0;
        }
        y += 8.0;
        self.section(r.left, y, w, "DAVRANIŞ");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Fareyle başka ekrana geç", |c| &mut c.follow_mouse),
                ("Konumu kilitle", |c| &mut c.pos_locked),
                ("Ekran görüntüsü ve kayıtlarda gizle", |c| &mut c.hide_in_capture),
                ("Ekran kaydında sistem sesi", |c| &mut c.rec_audio),
            ],
        );
        if before.0 != self.cfg.wall_accent {
            if self.cfg.wall_accent {
                self.cfg.accent = None;
                self.cfg.wall_color = crate::extras::wallpaper_color();
            }
            self.save_cfg();
        }
        if before.1 != self.cfg.hide_in_capture {
            self.apply_capture_affinity();
        }
        if before.2 != self.cfg.notch {
            if self.cfg.notch {
                self.center_top();
            } else {
                self.place_window();
            }
        }
        y += 8.0;
        self.section(r.left, y, w, "BU UYGULAMALAR ÖNDEYKEN GİZLEN");
        y += 24.0;
        if self.running_apps.0.map(|t| t.elapsed().as_secs() > 4).unwrap_or(true) {
            self.running_apps = (Some(std::time::Instant::now()), crate::extras::window_apps());
        }
        let mut list: Vec<(String, bool)> = self.cfg.hide_apps.iter().map(|a| (a.clone(), true)).collect();
        for a in self.running_apps.1.clone() {
            if !self.cfg.hide_apps.contains(&a) {
                list.push((a, false));
            }
        }
        let mut x = r.left;
        let mut toggle = None;
        for (name, on) in list.iter().take(24) {
            let cw = self.gfx.measure(name, 11.5, 600) + 40.0;
            if x + cw > r.right {
                x = r.left;
                y += 34.0;
            }
            if self.button_icon(rect(x, y, cw, 28.0), Some(if *on { '\u{E73E}' } else { '\u{E710}' }), name, Btn::Chip(*on)) {
                toggle = Some(name.clone());
            }
            x += cw + 6.0;
        }
        if let Some(n) = toggle {
            if let Some(p) = self.cfg.hide_apps.iter().position(|a| *a == n) {
                self.cfg.hide_apps.remove(p);
            } else {
                self.cfg.hide_apps.push(n);
            }
            self.save_cfg();
        }
        y += 38.0;
        self.gfx.text("Açık pencerelerden seçebilirsin; seçili olanlar işaretli.", rect(r.left + 2.0, y, w, 18.0), 10.5, 500, th.muted(0.8), Align::Left);
        y += 30.0;
        self.section(r.left, y, w, "TAKVİM (GOOGLE / OUTLOOK)");
        y += 24.0;
        if self.edit_text(ID_ICS).is_empty() && !self.cfg.ics_url.is_empty() && self.ui.focus != Some(ID_ICS) {
            let u = self.cfg.ics_url.clone();
            self.edit_mut(ID_ICS, false).set(&u);
        }
        let (submit, _) = self.text_field(ID_ICS, rect(r.left, y, w - 96.0, 36.0), "Gizli iCal (.ics) adresini yapıştır", false, false);
        if self.button(rect(r.right - 88.0, y, 88.0, 36.0), "Kaydet", Btn::Accent) || submit {
            self.cfg.ics_url = self.edit_text(ID_ICS).trim().to_string();
            self.save_cfg();
            self.shared.cal_refresh.store(true, Ordering::Relaxed);
            self.flash("Takvim kaydedildi", '\u{E787}');
        }
        y += 42.0;
        let cal = {
            let c = self.shared.calendar.lock().unwrap();
            (c.loaded, c.error.clone(), c.events.len())
        };
        let info = match cal {
            (_, Some(e), _) => format!("Hata: {e}"),
            (true, None, n) => format!("{n} etkinlik yüklendi. Toplantıdan 10 dk önce haber verilir."),
            _ => "Google Takvim › Ayarlar › Takvimi entegre et › \"iCal biçiminde gizli adres\". Outlook: Takvimi yayımla › ICS.".into(),
        };
        self.gfx.text(&info, rect(r.left + 2.0, y, w, 34.0), 10.5, 500, th.muted(0.9), Align::Left);
        y + 40.0 - r.top
    }

    pub fn set_check(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        let (media_on, media_app) = {
            let m = self.shared.media.lock().unwrap();
            (m.active, m.app.clone())
        };
        let (w_loaded, w_err) = {
            let wt = self.shared.weather.lock().unwrap();
            (wt.loaded, wt.error)
        };
        let sys = self.shared.sys.lock().unwrap().clone();
        let q = self.shared.quick.lock().unwrap().clone();
        let cal = {
            let c = self.shared.calendar.lock().unwrap();
            (c.loaded, c.error.clone(), c.events.len())
        };
        let fps = crate::fps::STATE.load(Ordering::Relaxed);
        let langs = ocr_langs();
        let rows: Vec<(&str, u8, String)> = vec![
            ("İnternet", if w_loaded && !w_err { 0 } else if w_loaded { 1 } else { 1 }, if w_loaded && !w_err { "Bağlı".into() } else { "Hava verisi alınamadı (bağlantı?)".into() }),
            ("Medya", if media_on { 0 } else { 1 }, if media_on { format!("Çalan uygulama: {media_app}") } else { "Şu an çalan bir şey yok".into() }),
            ("CPU sıcaklığı", if sys.cpu_temp.is_some() { 0 } else { 2 }, match sys.cpu_temp { Some(t) => format!("{t:.0}° ({})", sys.cpu_temp_src), None => "Sensör okunamadı (LibreHardwareMonitor açık olmalı)".into() }),
            ("GPU", if sys.gpu.is_some() { 0 } else { 2 }, match (sys.gpu, sys.gpu_name.is_empty()) { (Some(l), true) => format!("Yük okunuyor · %{l:.0}"), (_, false) => sys.gpu_name.clone(), (None, true) => "Bulunamadı".into() }),
            ("Parlaklık", if q.brightness.is_some() { 0 } else { 2 }, if q.brightness.is_some() { "Ayarlanabilir".into() } else { "Bu ekran desteklemiyor (harici monitör)".into() }),
            ("Bluetooth", match q.bt { Some(true) => 0, Some(false) => 1, None => 1 }, match q.bt { Some(true) => format!("Açık · {} cihaz", q.bt_devices.len()), Some(false) => "Kapalı".into(), None => "Henüz bakılmadı (Cihaz sekmesini aç)".into() }),
            ("Gömülü web (WebView2)", if crate::web::available() { 0 } else { 2 }, if crate::web::available() { "Hazır: müzik servisleri ve asistanlar ada içinde açılır".into() } else { "Yüklü değil".into() }),
            ("Ekran kaydı", if crate::tools::capture_supported() { 0 } else { 2 }, if crate::tools::capture_supported() { format!("Destekleniyor · {}", crate::tools::videos_dir().to_string_lossy()) } else { "Bu Windows sürümünde yok".into() }),
            ("Metin okuma (OCR)", if langs.is_empty() { 2 } else { 0 }, if langs.is_empty() { "Windows OCR dili yüklü değil".into() } else { langs.join(", ") }),
            ("FPS ölçümü", match fps { 1 => 0, 2 | 3 => 1, _ => if self.cfg.game_fps { 1 } else { 2 } }, match fps { 1 => "Çalışıyor".into(), 2 => "İzin gerekiyor (Özellikler'den ver)".into(), 3 => "Başlatılamadı".into(), _ => if self.cfg.game_fps { "Oyun açılınca başlar".into() } else { "Kapalı".into() } }),
            ("Takvim", match cal { (_, Some(_), _) => 1, (true, None, _) => 0, _ => 2 }, match cal { (_, Some(e), _) => e, (true, None, n) => format!("{n} etkinlik"), _ => "Bağlantı eklenmedi".into() }),
            ("Kısayollar", if self.hotkey_name(crate::app::HK_CAPTURE).is_empty() { 1 } else { 0 }, format!("Ekran görüntüsü {} · kayıt {}", self.hotkey_name(crate::app::HK_CAPTURE), self.hotkey_name(crate::app::HK_RECORD))),
        ];
        self.gfx.text("Ada'nın kullandığı Windows özellikleri bu bilgisayarda çalışıyor mu?", rect(r.left + 2.0, y, w, 18.0), 11.0, 500, th.muted(1.0), Align::Left);
        y += 26.0;
        for (name, st, desc) in rows {
            let rr = rect(r.left, y, w, 40.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.045));
            let (col, ic) = match st {
                0 => (GREEN, '\u{E73E}'),
                1 => (ORANGE, '\u{E7BA}'),
                _ => ([0.55, 0.57, 0.62], '\u{E711}'),
            };
            self.gfx.circle(rr.left + 18.0, y + 20.0, 9.0, rgba(col, 0.22));
            self.gfx.icon(ic, rect(rr.left + 9.0, y + 11.0, 18.0, 18.0), 9.0, rgba(col, 1.0));
            self.gfx.text(name, rect(rr.left + 36.0, y, 160.0, 40.0), 12.0, 650, th.text(1.0), Align::Left);
            self.gfx.text(&desc, rect(rr.left + 196.0, y, w - 204.0, 40.0), 11.0, 500, th.muted(1.0), Align::Left);
            y += 44.0;
        }
        y + 4.0 - r.top
    }
}

fn ocr_langs() -> Vec<String> {
    use std::sync::OnceLock;
    static L: OnceLock<Vec<String>> = OnceLock::new();
    L.get_or_init(crate::tools::ocr_languages).clone()
}
