use crate::i18n::tr;
use crate::app::{App, PillMode, Tab};
use crate::clip::ClipKind;
use crate::gfx::{inset, rect, rgba, Align, Rect};
use crate::pages::*;
use crate::platform::QuickCmd;
use crate::search::EntryKind;
use crate::theme::{GREEN, RED, SWATCHES, THEMES};
use crate::ui::*;
use crate::widgets::{hex3, mix3, Btn, HotKind};

const SC_FIND: u32 = 219;
const SC_TR_OUT: u32 = 220;

impl App {
    pub fn thumb(&mut self, path: &str, max: u32) -> Option<(windows::Win32::Graphics::Direct2D::ID2D1Bitmap, u32, u32)> {
        if !self.img_cache.contains_key(path) {
            let b = self.gfx.bitmap_from_file(path, max);
            if self.img_cache.len() > 120 {
                self.img_cache.clear();
            }
            self.img_cache.insert(path.to_string(), b);
        }
        self.img_cache.get(path).cloned().flatten()
    }

    pub fn page_assist(&mut self, c: Rect) {
        if self.assist_web(c) {
            return;
        }
        if let Some(i) = self.segmented(rect(c.left, c.top, 300.0, 32.0), &["Aç", "Sor", "Çevir"], self.cfg.ai_mode.min(2) as usize) {
            self.cfg.ai_mode = i as u8;
            self.set_focus(None);
            self.save_cfg();
        }
        let body = rect(c.left, c.top + 44.0, c.right - c.left, c.bottom - c.top - 44.0);
        match self.cfg.ai_mode {
            1 => self.ai_ask(body),
            2 => self.ai_translate(body),
            _ => self.ai_launch(body),
        }
    }

    fn ai_logo(&mut self, r: Rect, name: &str, domain: &str, col: u32) {
        let p = crate::ai::logo_path(domain);
        let ps = p.to_string_lossy().to_string();
        let h = r.bottom - r.top;
        if p.exists() {
            if let Some((b, _, _)) = self.thumb(&ps, 128) {
                self.gfx.fill_rr(r, h * 0.28, rgba([1.0; 3], 1.0));
                self.gfx.image_rr(&b, inset(r, h * 0.14), h * 0.12);
                return;
            }
        }
        let c = hex3(col);
        self.gfx.fill_rr_grad(r, h * 0.28, rgba(mix3(c, [1.0; 3], 0.15), 1.0), rgba(c, 1.0));
        let initial: String = name.chars().next().map(|c| c.to_string()).unwrap_or_default();
        self.gfx.text(&initial, r, h * 0.48, 750, rgba([1.0; 3], 1.0), Align::Center);
    }

    fn ai_launch(&mut self, b: Rect) {
        let th = self.th;
        let f = rect(b.left, b.top, b.right - b.left, 40.0);
        self.text_field(ID_AI_Q, f, "Sorunu yaz (isteğe bağlı), sonra bir asistana tıkla", false, false);
        let cols = 4.0;
        let gap = 10.0;
        let w = (b.right - b.left - gap * (cols - 1.0)) / cols;
        for (i, (name, home, qurl, domain, col)) in crate::ai::ASSISTANTS.iter().enumerate() {
            let (cx, cy) = ((i % 4) as f32, (i / 4) as f32);
            let r = rect(b.left + cx * (w + gap), b.top + 52.0 + cy * 98.0, w, 88.0);
            let hov = self.mouse_in(r);
            self.gfx.fill_rr_grad(r, 18.0, th.ov(if hov { 0.13 } else { 0.07 }), th.ov(if hov { 0.08 } else { 0.03 }));
            let mid = (r.left + r.right) / 2.0;
            let lift = if hov { 2.0 } else { 0.0 };
            self.ai_logo(rect(mid - 21.0, r.top + 12.0 - lift, 42.0, 42.0), name, domain, *col);
            self.gfx.text(name, rect(r.left + 4.0, r.top + 60.0, w - 8.0, 20.0), 12.5, 650, th.text(0.95), Align::Center);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                let q = self.edit_text(ID_AI_Q).trim().to_string();
                let embed = crate::web::available();
                let url = if q.is_empty() {
                    home.to_string()
                } else if let Some(u) = qurl {
                    u.replace("{q}", &crate::ai::urlencode(&q))
                } else {
                    crate::clip::set_text(&q);
                    self.flash("Sorun panoya kopyalandı, yapıştır", '\u{E8C8}');
                    home.to_string()
                };
                if embed {
                    self.open_ai_web(i, url);
                } else {
                    crate::platform::open(&url);
                    self.set_expanded(false);
                }
                self.edit_mut(ID_AI_Q, false).clear();
            }
        }
    }

    fn ai_ask(&mut self, b: Rect) {
        let th = self.th;
        let st = self.shared.ai.lock().unwrap().clone();
        let has_key = !self.cfg.gemini_key.trim().is_empty();
        let chat_r = rect(b.left, b.top, b.right - b.left, b.bottom - b.top - 52.0);
        if st.chat.is_empty() {
            if has_key {
                self.empty_state(chat_r, '\u{EA80}', Tab::Assist.colors(), "Ne sormak istersin?", "Kısa ve net cevaplar için aşağıya yaz, Enter'a bas.");
            } else {
                self.empty_state(chat_r, '\u{EA80}', Tab::Assist.colors(), "Önce ücretsiz bir anahtar gerekli", "Google'dan ücretsiz Gemini anahtarı al, Ayarlar › Asistan bölümüne yapıştır.");
                let bw = 170.0;
                let mid = (chat_r.left + chat_r.right) / 2.0;
                if self.button(rect(mid - bw - 6.0, chat_r.bottom - 34.0, bw, 32.0), "Ücretsiz anahtar al", Btn::Accent) {
                    crate::platform::open(crate::ai::KEY_PAGE);
                }
                if self.button(rect(mid + 6.0, chat_r.bottom - 34.0, bw, 32.0), "Ayarlara git", Btn::Normal) {
                    self.cfg.settings_sub = 5;
                    self.set_tab(Tab::Settings);
                }
            }
        } else {
            let mut layouts = Vec::new();
            let maxw = (chat_r.right - chat_r.left) * 0.78;
            let mut total = 4.0;
            for (user, text) in &st.chat {
                let l = self.gfx.layout(text, maxw - 24.0, 12.5, 400, true);
                let h = l.as_ref().map(|l| self.gfx.layout_height(l)).unwrap_or(16.0) + 16.0;
                let w = if let Some(l) = &l {
                    let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                    unsafe {
                        let _ = l.GetMetrics(&mut m);
                    }
                    m.widthIncludingTrailingWhitespace + 24.0
                } else {
                    100.0
                };
                layouts.push((*user, l, w.min(maxw), h, text.clone()));
                total += h + 8.0;
            }
            if st.busy {
                total += 34.0;
            }
            let key = st.chat.len() as f32 + if st.busy { 0.5 } else { 0.0 };
            let last_key = self.scrolls.get(&(SC_CHAT + 5000)).map(|x| x.0).unwrap_or(-1.0);
            if (last_key - key).abs() > 0.01 {
                self.scrolls.insert(SC_CHAT + 5000, (key, key));
                let max = (total - (chat_r.bottom - chat_r.top)).max(0.0);
                let cur = self.scrolls.get(&SC_CHAT).map(|x| x.0).unwrap_or(0.0);
                self.scrolls.insert(SC_CHAT, (cur, max));
            }
            let off = self.begin_scroll(SC_CHAT, chat_r);
            let mut y = chat_r.top + 4.0 - off;
            for (user, l, w, h, text) in layouts {
                let x = if user { chat_r.right - w - 8.0 } else { chat_r.left };
                let r = rect(x, y, w, h);
                if user {
                    self.gfx.fill_rr_grad(r, 14.0, th.acc(0.95), rgba(mix3(th.accent, [0.0; 3], 0.15), 0.95));
                } else {
                    self.gfx.fill_rr(r, 14.0, th.ov(0.08));
                }
                if let Some(l) = &l {
                    let col = if user { th.on_acc() } else { th.text(0.95) };
                    self.gfx.draw_layout(l, r.left + 12.0, r.top + 8.0, col);
                }
                if !user && self.mouse_in(r) {
                    let cb = rect(r.right - 30.0, r.top + 4.0, 26.0, 24.0);
                    if self.icon_button(cb, '\u{E8C8}', Btn::Normal) {
                        crate::clip::set_text(&text);
                        self.notify_user("Kopyalandı", "", '\u{E8C8}');
                    }
                }
                y += h + 8.0;
            }
            if st.busy {
                let dots = ".".repeat(1 + ((self.t * 3.0) as usize % 3));
                self.gfx.text(&format!("Düşünüyor{dots}"), rect(chat_r.left + 4.0, y, 200.0, 26.0), 12.0, 500, th.muted(1.0), Align::Left);
                self.set_continuous();
            }
            self.end_scroll(SC_CHAT, chat_r, total);
        }
        let f = rect(b.left, b.bottom - 42.0, b.right - b.left - 104.0, 40.0);
        let (submit, _) = self.text_field(ID_ASK, f, "Bir şey sor… (Enter)", false, false);
        let send = self.round_btn(f.right + 26.0, f.top + 20.0, 20.0, '\u{E724}', true);
        if (submit || send) && !st.busy {
            let q = self.edit_text(ID_ASK).trim().to_string();
            if !q.is_empty() {
                self.edit_mut(ID_ASK, false).clear();
                crate::ai::ask(self.shared.clone(), q);
            }
        }
        let nb = rect(f.right + 56.0, f.top + 4.0, 48.0, 32.0);
        if self.icon_button(nb, '\u{E8F4}', Btn::Normal) {
            self.shared.ai.lock().unwrap().chat.clear();
        }
        self.tip(nb, "Yeni sohbet");
    }

    fn ai_translate(&mut self, b: Rect) {
        let th = self.th;
        if self.cfg.translate_from == self.cfg.translate_to {
            self.cfg.translate_from = "auto".into();
        }
        let half = (b.right - b.left - 12.0) / 2.0;
        let mid = (b.left + b.right) / 2.0;
        let rx = b.left + half + 12.0;
        let card_h = b.bottom - b.top - 80.0;
        let inr = rect(b.left, b.top + 36.0, half, card_h);
        let outr = rect(rx, b.top + 36.0, half, card_h);

        let bw = half - 12.0;
        for (side, x) in [(0u8, b.left), (1u8, b.right - bw)] {
            let code = if side == 0 { &self.cfg.translate_from } else { &self.cfg.translate_to };
            let name = crate::ai::lang_name(code);
            let open = self.tr_pick == Some(side);
            let r = rect(x, b.top, bw, 28.0);
            if self.button(r, &name, if open { Btn::Accent } else { Btn::Normal }) {
                self.tr_pick = if open { None } else { Some(side) };
                self.set_focus(None);
            }
            let col = if open { th.on_acc() } else { th.muted(0.9) };
            self.gfx.icon(if open { '\u{E70E}' } else { '\u{E70D}' }, rect(r.right - 28.0, r.top, 20.0, 28.0), 9.0, col);
        }

        let st = self.shared.ai.lock().unwrap().clone();
        let sw = rect(mid - 15.0, b.top - 1.0, 30.0, 30.0);
        if self.round_btn(mid, b.top + 14.0, 14.0, '\u{E8AB}', false) {
            let old_to = std::mem::take(&mut self.cfg.translate_to);
            self.cfg.translate_to = if self.cfg.translate_from != "auto" {
                std::mem::take(&mut self.cfg.translate_from)
            } else if st.tr_src != old_to && crate::ai::LANGS.iter().any(|l| l.0 == st.tr_src) {
                st.tr_src.clone()
            } else {
                (if old_to == "tr" { "en" } else { "tr" }).to_string()
            };
            self.cfg.translate_from = old_to;
            self.save_cfg();
            self.tr_pick = None;
            if !st.tr_out.is_empty() {
                self.edit_mut(ID_TR_IN, true).set(&st.tr_out);
            }
        }
        self.tip(sw, "Dilleri değiştir");

        let mut submit = false;
        if self.tr_pick == Some(0) {
            self.lang_picker(inr, 0);
        } else {
            submit = self.text_field(ID_TR_IN, inr, "Yaz, anında çevrilsin…", true, false).0;
        }

        let now = (self.edit_text(ID_TR_IN).trim().to_string(), self.cfg.translate_from.clone(), self.cfg.translate_to.clone());
        if submit || now != self.tr_last {
            if now.0.is_empty() || (&now.1, &now.2) != (&self.tr_last.1, &self.tr_last.2) {
                self.reset_scroll(SC_TR_OUT);
            }
            self.tr_last = now.clone();
            crate::ai::translate(self.shared.clone(), now.0, now.1, now.2, !submit);
        }

        self.soft_card(outr);
        if self.tr_pick == Some(1) {
            self.lang_picker(outr, 1);
        } else if st.tr_out.is_empty() {
            let msg = if st.tr_busy { "Çevriliyor…" } else { "Çeviri burada görünecek" };
            self.gfx.text(msg, outr, 12.5, 400, th.muted(0.8), Align::Center);
        } else {
            let sr = inset(outr, 10.0);
            let off = self.begin_scroll(SC_TR_OUT, sr);
            let tw = (sr.right - sr.left - 12.0).max(40.0);
            let h = if let Some(l) = self.gfx.layout(&st.tr_out, tw, 13.0, 400, true) {
                let lh = self.gfx.layout_height(&l);
                self.gfx.draw_layout(&l, sr.left + 2.0, sr.top + 2.0 - off, th.text(if st.tr_busy { 0.7 } else { 1.0 }));
                lh + 8.0
            } else {
                0.0
            };
            self.end_scroll(SC_TR_OUT, sr, h);
        }

        let by = b.bottom - 36.0;
        let clear_r = rect(b.left, by, 34.0, 34.0);
        if self.icon_button(clear_r, '\u{E74D}', Btn::Ghost) {
            self.edit_mut(ID_TR_IN, true).clear();
        }
        self.tip(clear_r, "Temizle");
        self.gfx.text(&st.tr_note, rect(b.left + 42.0, by, half - 42.0, 34.0), 10.5, 500, th.muted(0.95), Align::Left);
        if !st.tr_out.is_empty() && self.button_icon(rect(rx, by, 106.0, 34.0), Some('\u{E8C8}'), "Kopyala", Btn::Normal) {
            crate::clip::set_text(&st.tr_out);
            self.notify_user("Çeviri kopyalandı", "", '\u{E8C8}');
        }
    }

    fn lang_picker(&mut self, r: Rect, side: u8) {
        let mut opts: Vec<&str> = crate::ai::LANGS.iter().map(|l| l.0).collect();
        if side == 0 {
            opts.insert(0, "auto");
        }
        let gap = 8.0;
        let w = (r.right - r.left - 24.0 - gap) / 2.0;
        for (i, code) in opts.into_iter().enumerate() {
            let x = r.left + 12.0 + (i % 2) as f32 * (w + gap);
            let y = r.top + 12.0 + (i / 2) as f32 * 40.0;
            let (from, to) = (&self.cfg.translate_from, &self.cfg.translate_to);
            let cur = if side == 0 { from == code } else { to == code };
            if self.button(rect(x, y, w, 32.0), &crate::ai::lang_name(code), Btn::Chip(cur)) {
                let (from, to) = (&mut self.cfg.translate_from, &mut self.cfg.translate_to);
                let (this, other) = if side == 0 { (from, to) } else { (to, from) };
                // Karşı taraftaki dil seçilirse iki dil yer değiştirir.
                if other == code {
                    *other = if this == "auto" { (if code == "tr" { "en" } else { "tr" }).to_string() } else { this.clone() };
                }
                *this = code.to_string();
                self.save_cfg();
                self.tr_pick = None;
                self.set_focus(Some(ID_TR_IN));
            }
        }
    }

    pub fn page_clip(&mut self, c: Rect) {
        let th = self.th;
        let sf = rect(c.left, c.top, c.right - c.left - 104.0, 36.0);
        self.text_field(ID_CLIP_SEARCH, sf, "Kopyaladıklarında ara", false, false);
        if self.button_icon(rect(c.right - 96.0, c.top + 2.0, 96.0, 32.0), Some('\u{E894}'), "Temizle", Btn::Ghost) {
            self.clips.clear();
        }
        self.tip(rect(c.right - 96.0, c.top + 2.0, 96.0, 32.0), "Sabitlenenler kalır");
        let q = crate::search::fold(&self.edit_text(ID_CLIP_SEARCH));
        let mut items: Vec<crate::clip::ClipItem> = self
            .clips
            .items
            .iter()
            .filter(|i| q.is_empty() || (!i.secret && crate::search::fold(&i.text).contains(&q)) || i.files.iter().any(|f| crate::search::fold(f).contains(&q)))
            .cloned()
            .collect();
        let lr = rect(c.left, c.top + 46.0, c.right - c.left, c.bottom - c.top - 48.0);
        if items.is_empty() {
            self.empty_state(lr, '\u{E16D}', Tab::Clip.colors(), "Henüz bir şey kopyalamadın", "Kopyaladığın yazı, bağlantı, resim ve dosyalar burada birikir. Tıklayınca yeniden kopyalanır.");
            return;
        }
        items.sort_by_key(|i| !i.pinned);
        let off = self.begin_scroll(SC_CLIP, lr);
        let mut y = lr.top - off;
        let mut act: Option<(u8, u64)> = None;
        for it in &items {
            let h = if it.kind == ClipKind::Image { 72.0 } else { 50.0 };
            let r = rect(lr.left, y, lr.right - lr.left - 8.0, h);
            y += h + 6.0;
            if r.bottom < lr.top || r.top > lr.bottom {
                continue;
            }
            let hov = self.mouse_in(r);
            self.gfx.fill_rr(r, 14.0, th.ov(if hov { 0.1 } else { 0.05 }));
            let (icon, colors, label) = match it.kind {
                ClipKind::Text if it.secret => ('\u{E72E}', (0x9FB0C8, 0x4A5A72), "•••••••• · parola yöneticisinden (şifreli)".to_string()),
                ClipKind::Text => ('\u{E8C4}', (0x6AAEFF, 0x2D62EA), it.text.split_whitespace().collect::<Vec<_>>().join(" ")),
                ClipKind::Link => ('\u{E71B}', (0x3FE0C8, 0x0F9488), it.text.trim().to_string()),
                ClipKind::Image => ('\u{EB9F}', (0xFF8296, 0xE5304F), format!("Resim · {}", it.text)),
                ClipKind::Files => (
                    '\u{E8B7}',
                    (0xFFC15E, 0xF07A12),
                    if it.files.len() == 1 {
                        std::path::Path::new(&it.files[0]).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                    } else {
                        format!("{} dosya", it.files.len())
                    },
                ),
            };

            let tx = if it.kind == ClipKind::Image {
                let ir = rect(r.left + 8.0, r.top + 8.0, 92.0, h - 16.0);
                if let Some((b, w, hh)) = self.thumb(&it.img.clone(), 240) {
                    self.gfx.image_cover(&b, w, hh, ir, 10.0);
                }
                ir.right + 12.0
            } else {
                self.icon_tile(rect(r.left + 10.0, r.top + 10.0, 30.0, 30.0), icon, colors, 1.0);
                r.left + 52.0
            };
            let tw = r.right - tx - if hov { 84.0 } else { 34.0 };
            let label = if it.kind == ClipKind::Image || it.secret || it.files.len() > 1 { tr(&label).into_owned() } else { label };
            self.gfx.text_raw(&label, rect(tx, r.top + (h / 2.0 - 20.0), tw, 22.0), 12.5, 550, th.text(0.95), Align::Left);
            self.gfx.text(&ago(it.time), rect(tx, r.top + h / 2.0 + 2.0, tw, 16.0), 10.5, 400, th.muted(0.9), Align::Left);
            if it.pinned && !hov {
                self.gfx.icon('\u{E840}', rect(r.right - 28.0, r.top, 20.0, h), 11.0, th.acc(1.0));
            }
            if hov {
                let by = r.top + (h - 30.0) / 2.0;
                let pr = rect(r.right - 74.0, by, 32.0, 30.0);
                if self.icon_button(pr, if it.pinned { '\u{E77A}' } else { '\u{E718}' }, Btn::Normal) {
                    act = Some((1, it.id));
                }
                self.tip(pr, if it.pinned { "Sabitlemeyi kaldır" } else { "Sabitle" });
                if self.icon_button(rect(r.right - 38.0, by, 32.0, 30.0), '\u{E74D}', Btn::Normal) {
                    act = Some((2, it.id));
                }
            }
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                act = Some((0, it.id));
            }
        }
        let total = items.iter().map(|i| if i.kind == ClipKind::Image { 78.0 } else { 56.0 }).sum::<f32>();
        self.end_scroll(SC_CLIP, lr, total);
        match act {
            Some((0, id)) => {
                self.clips.copy(id);
                self.notify_user("Yeniden kopyalandı", "", '\u{E8C8}');
            }
            Some((1, id)) => self.clips.toggle_pin(id),
            Some((2, id)) => self.clips.delete(id),
            _ => {}
        }
    }

    pub fn page_capture_main(&mut self, c: Rect) {
        let th = self.th;
        let hk = self.hotkey_name(crate::app::HK_CAPTURE);
        let cards: [(char, &str, String, u8, (u32, u32)); 3] = [
            ('\u{F407}', "Alan seç", hk, 0, (0xFF8296, 0xE5304F)),
            ('\u{E7F4}', "Tüm ekran", "Tek tıkla".to_string(), 1, (0x6AAEFF, 0x2D62EA)),
            ('\u{E737}', "Pencere", "Öndeki pencere".to_string(), 2, (0xB79BFF, 0x7445F0)),
        ];
        let gap = 12.0;
        let cw = (c.right - c.left - 2.0 * gap) / 3.0;
        for (i, (ic, title, sub, mode, colors)) in cards.iter().enumerate() {
            let r = rect(c.left + i as f32 * (cw + gap), c.top, cw, 76.0);
            let hov = self.mouse_in(r);
            self.gfx.fill_rr_grad(r, 18.0, th.ov(if hov { 0.13 } else { 0.07 }), th.ov(if hov { 0.07 } else { 0.03 }));
            self.icon_tile(rect(r.left + 14.0, r.top + 17.0, 42.0, 42.0), *ic, *colors, 1.0);
            self.gfx.text(title, rect(r.left + 68.0, r.top + 18.0, cw - 76.0, 20.0), 13.5, 700, th.text(1.0), Align::Left);
            self.gfx.text(sub, rect(r.left + 68.0, r.top + 38.0, cw - 76.0, 18.0), 11.0, 500, th.muted(1.0), Align::Left);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                let delay = if self.cfg.capture_delay { 3000 } else if *mode == 0 { 0 } else { 200 };
                self.start_capture(*mode, delay);
            }
        }
        let tr = rect(c.left, c.top + 86.0, 230.0, 32.0);
        let hov = self.mouse_in(tr);
        if hov {
            self.gfx.fill_rr(tr, 10.0, th.ov(0.06));
        }
        self.switch(rect(tr.left + 6.0, tr.top + 7.0, 34.0, 18.0), self.cfg.capture_delay);
        self.gfx.text("3 saniye beklet", rect(tr.left + 50.0, tr.top, 170.0, 32.0), 12.0, 550, th.text(0.92), Align::Left);
        self.hot(tr, 0, HotKind::Button);
        if self.take_click(tr) {
            self.cfg.capture_delay = !self.cfg.capture_delay;
            self.save_cfg();
        }
        if self.button_icon(rect(c.right - 128.0, c.top + 86.0, 128.0, 32.0), Some('\u{E838}'), "Klasörü aç", Btn::Ghost) {
            crate::platform::open(&crate::capture::shots_dir().to_string_lossy());
        }
        let shots = self.shots.clone();
        let gr = rect(c.left, c.top + 128.0, c.right - c.left, c.bottom - c.top - 130.0);
        if shots.is_empty() {
            self.gfx.fill_rr(gr, 16.0, th.ov(0.035));
            self.gfx.text("Aldığın görüntüler burada görünür. Panoya da kopyalanır.", gr, 12.0, 400, th.muted(0.9), Align::Center);
            return;
        }
        let gw = (c.right - c.left - 3.0 * 10.0) / 4.0;
        let mut remove = None;
        for (i, p) in shots.iter().take(4).enumerate() {
            let r = rect(c.left + i as f32 * (gw + 10.0), gr.top, gw, gr.bottom - gr.top);
            match self.thumb(p, 320) {
                Some((b, w, h)) => self.gfx.image_cover(&b, w, h, r, 14.0),
                None => self.gfx.fill_rr(r, 14.0, th.ov(0.08)),
            }
            if self.mouse_in(r) {
                self.gfx.fill_rr(r, 14.0, rgba([0.0; 3], 0.5));
                let bw = 30.0;
                let bx = (r.left + r.right) / 2.0 - (bw * 3.0 + 8.0) / 2.0;
                let by = (r.top + r.bottom) / 2.0 - 15.0;
                if self.icon_button(rect(bx, by, bw, 30.0), '\u{E8C8}', Btn::Normal) {
                    if let Some(w) = crate::img::wic() {
                        if let Some((iw, ih, px)) = crate::img::decode_file(&w, p, 0) {
                            crate::clip::set_image(iw, ih, &px);
                            self.notify_user("Panoya kopyalandı", "", '\u{E8C8}');
                        }
                    }
                }
                if self.icon_button(rect(bx + bw + 4.0, by, bw, 30.0), '\u{E8A7}', Btn::Normal) {
                    crate::platform::open(p);
                }
                if self.icon_button(rect(bx + 2.0 * (bw + 4.0), by, bw, 30.0), '\u{E74D}', Btn::Danger) {
                    remove = Some(p.clone());
                }
            }
        }
        if let Some(p) = remove {
            let _ = std::fs::remove_file(&p);
            self.img_cache.remove(&p);
            self.shots = crate::capture::recent(8);
        }
    }

    pub fn page_device(&mut self, c: Rect) {
        if self.device_sub != 0 {
            self.page_device_sub(c);
            return;
        }
        let th = self.th;
        let half = (c.right - c.left - 12.0) / 2.0;
        let card = rect(c.left, c.top, half, 64.0);
        self.soft_card(card);
        let (v, muted) = self.volume.get().unwrap_or((0.0, false));
        let vr = rect(card.left + 12.0, card.top + 12.0, 40.0, 40.0);
        self.icon_tile(vr, if muted || v == 0.0 { I_MUTE } else { I_VOL }, (0xFF7AB8, 0xE0337E), 1.0);
        self.hot(vr, 0, HotKind::Button);
        if self.take_click(vr) {
            self.volume.toggle_mute();
        }
        self.tip(vr, "Sessize al");
        self.gfx.text("Ses", rect(card.left + 62.0, card.top + 10.0, 100.0, 18.0), 12.0, 650, th.text(1.0), Align::Left);
        self.gfx.text(&format!("%{:.0}", v * 100.0), rect(card.right - 64.0, card.top + 10.0, 50.0, 18.0), 11.5, 600, th.muted(1.0), Align::Right);
        if let Some(nv) = self.slider(S_VOL, rect(card.left + 62.0, card.top + 32.0, half - 78.0, 22.0), v) {
            self.volume.set(nv);
        }
        let q = self.shared.quick.lock().unwrap().clone();
        let card = rect(c.left + half + 12.0, c.top, half, 64.0);
        self.soft_card(card);
        self.icon_tile(rect(card.left + 12.0, card.top + 12.0, 40.0, 40.0), '\u{E706}', (0xFFC15E, 0xFF7A45), 1.0);
        self.gfx.text("Parlaklık", rect(card.left + 62.0, card.top + 10.0, 100.0, 18.0), 12.0, 650, th.text(1.0), Align::Left);
        match q.brightness {
            Some(b) => {
                let shown = self.pending_bright.unwrap_or(b as f32 / 100.0);
                self.gfx.text(&format!("%{:.0}", shown * 100.0), rect(card.right - 64.0, card.top + 10.0, 50.0, 18.0), 11.5, 600, th.muted(1.0), Align::Right);
                if let Some(nv) = self.slider(S_BRIGHT, rect(card.left + 62.0, card.top + 32.0, half - 78.0, 22.0), shown) {
                    self.pending_bright = Some(nv);
                }
                if self.ui.active != Some(S_BRIGHT) {
                    if let Some(p) = self.pending_bright.take() {
                        let _ = self.quick_tx.send(QuickCmd::Brightness((p * 100.0).round() as u8));
                        self.shared.quick.lock().unwrap().brightness = Some((p * 100.0).round() as u8);
                    }
                }
            }
            None => {
                let msg = if q.loaded { "Bu ekranda ayarlanamıyor" } else { "Okunuyor…" };
                self.gfx.text(msg, rect(card.left + 62.0, card.top + 30.0, half - 70.0, 24.0), 11.5, 400, th.muted(1.0), Align::Left);
            }
        }
        let ty = c.top + 76.0;
        let nl = crate::quick2::night_light();
        let mut tiles: Vec<(char, &str, Option<bool>, (u32, u32), u8, u8, bool)> = vec![
            ('\u{E701}', "Wi-Fi", q.wifi, (0x6AAEFF, 0x2D62EA), 0, 1, q.wifi.is_some() || !q.loaded),
            ('\u{E702}', "Bluetooth", q.bt, (0x4CC9FF, 0x0A86CC), 1, 2, q.bt.is_some() || !q.loaded),
            ('\u{E708}', "Gece ışığı", nl, (0xFFB547, 0xF07A12), 2, 0, true),
            ('\u{E7FC}', "Oyun modu", Some(self.game), (0x3EE08F, 0x0E9F6E), 3, 0, true),
            ('\u{E776}', "Erişilebilirlik", None, (0x9FB0C8, 0x4A5A72), 4, 3, true),
            ('\u{EC15}', "Yansıt", None, (0x7FB2FF, 0x5B5CE8), 5, 4, true),
            ('\u{E72E}', "Kilitle", None, (0x9FB0C8, 0x4A5A72), 6, 0, true),
            ('\u{E9D9}', "Görev Yön.", None, (0xB79BFF, 0x7445F0), 7, 0, true),
        ];
        tiles.sort_by_key(|t| !t.6);
        let gap = 8.0;
        let nt = tiles.len() as f32;
        let tw = (c.right - c.left - (nt - 1.0) * gap) / nt;
        for (i, (ic, label, state, colors, act, sub, avail)) in tiles.iter().enumerate() {
            let r = rect(c.left + i as f32 * (tw + gap), ty, tw, 70.0);
            let on = state.unwrap_or(false);
            let hov = self.mouse_in(r) && *avail;
            if on {
                self.gfx.fill_rr_grad(r, 16.0, th.acc(0.32), th.acc(0.18));
                self.gfx.stroke_rr(inset(r, 0.5), 16.0, th.acc(0.6), 1.0);
            } else {
                self.gfx.fill_rr(r, 16.0, th.ov(if hov { 0.1 } else { 0.05 }));
            }
            let alpha = if !*avail { 0.3 } else if on || state.is_none() || hov { 1.0 } else { 0.55 };
            self.icon_tile(rect(r.left + tw / 2.0 - 15.0, r.top + 10.0, 30.0, 30.0), *ic, *colors, alpha);
            self.gfx.text(label, rect(r.left + 2.0, r.top + 46.0, tw - 4.0, 18.0), 9.5, 600, th.text(if *avail { 0.92 } else { 0.4 }), Align::Center);
            if !*avail {
                self.tip(r, "Bu bilgisayarda yok");
                continue;
            }
            let chev = rect(r.right - 22.0, r.top + 4.0, 18.0, 18.0);
            let has_chev = *sub != 0 && (*act == 0 || *act == 1);
            if has_chev {
                self.gfx.icon('\u{E76C}', chev, 9.0, th.text(if self.mouse_in(chev) { 1.0 } else { 0.5 }));
                self.hot(chev, 0, HotKind::Button);
                if self.take_click(chev) {
                    self.device_sub = *sub;
                    continue;
                }
                self.tip(chev, "Ayrıntılar");
            }
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                match act {
                    0 => {
                        let _ = self.quick_tx.send(QuickCmd::ToggleRadio(true));
                    }
                    1 => {
                        let _ = self.quick_tx.send(QuickCmd::ToggleRadio(false));
                    }
                    2 => {
                        crate::quick2::toggle_night_light();
                    }
                    3 => {
                        let g = !self.game;
                        self.set_game(g);
                    }
                    4 | 5 => self.device_sub = *sub,
                    6 => crate::platform::lock(),
                    _ => self.set_tab(Tab::Tasks),
                }
            }
        }
        let by = ty + 80.0;
        self.bt_row(rect(c.left, by, c.right - c.left, 56.0), &q);
    }

    fn bt_row(&mut self, r: Rect, q: &crate::platform::QuickState) {
        let th = self.th;
        let list: Vec<crate::platform::BtDevice> = q.bt_devices.iter().filter(|d| d.connected).cloned().collect();
        if q.bt == Some(false) || list.is_empty() {
            self.gfx.fill_rr(r, 16.0, th.ov(0.04));
            self.icon_tile(rect(r.left + 12.0, r.top + 13.0, 30.0, 30.0), '\u{E702}', (0x4CC9FF, 0x0A86CC), 0.6);
            let msg = if q.bt == Some(false) {
                "Bluetooth kapalı"
            } else if !q.loaded {
                "Bluetooth cihazları okunuyor…"
            } else if q.bt_devices.is_empty() {
                "Eşlenmiş Bluetooth cihazı yok"
            } else {
                "Şu an bağlı Bluetooth cihazı yok"
            };
            self.gfx.text(msg, rect(r.left + 54.0, r.top, 300.0, r.bottom - r.top), 12.0, 550, th.muted(1.0), Align::Left);
            let br = rect(r.right - 150.0, r.top + 12.0, 138.0, 32.0);
            if self.button_icon(br, Some('\u{E710}'), "Cihaz ekle", Btn::Ghost) {
                crate::platform::open("ms-settings:bluetooth");
            }
            return;
        }
        let n = list.len().min(3);
        let gap = 10.0;
        let w = (r.right - r.left - gap * (n as f32 - 1.0)) / n as f32;
        for (i, d) in list.iter().take(n).enumerate() {
            let cr = rect(r.left + i as f32 * (w + gap), r.top, w, r.bottom - r.top);
            self.soft_card(cr);
            let low = d.name.to_lowercase();
            let icon = if ["buds", "pods", "kulak", "head", "air", "wh-", "wf-", "jbl", "earbud"].iter().any(|k| low.contains(k)) {
                '\u{E7F6}'
            } else if low.contains("mouse") || low.contains("fare") {
                '\u{E962}'
            } else if low.contains("keyboard") || low.contains("klavye") {
                '\u{E765}'
            } else if low.contains("controller") || low.contains("gamepad") || low.contains("xbox") {
                '\u{E7FC}'
            } else {
                '\u{E702}'
            };
            self.icon_tile(rect(cr.left + 10.0, cr.top + 12.0, 32.0, 32.0), icon, (0x4CC9FF, 0x0A86CC), 1.0);
            let tx = cr.left + 52.0;
            self.gfx.text_raw(&d.name, rect(tx, cr.top + 8.0, cr.right - tx - 10.0, 18.0), 12.0, 650, th.text(1.0), Align::Left);
            match d.battery {
                Some(b) => {
                    let col = if b <= 20 { RED } else if b <= 40 { crate::theme::ORANGE } else { GREEN };
                    self.bar_col(rect(tx, cr.top + 33.0, cr.right - tx - 52.0, 6.0), b as f32 / 100.0, col);
                    self.gfx.text(&format!("%{b}"), rect(cr.right - 46.0, cr.top + 26.0, 38.0, 20.0), 11.5, 700, rgba(col, 1.0), Align::Right);
                }
                None => {
                    self.gfx.text("Bağlı · pil bilgisi yok", rect(tx, cr.top + 28.0, cr.right - tx - 10.0, 16.0), 10.5, 500, th.muted(1.0), Align::Left);
                }
            }
        }
    }

    pub fn page_find(&mut self, c: Rect) {
        let th = self.th;
        let f = rect(c.left, c.top, c.right - c.left, 46.0);
        let (submit, _) = self.text_field(ID_SEARCH, f, "        Ne arıyorsun? Uygulama, ayar, dosya ya da 12*7", false, false);
        self.gfx.icon('\u{E71E}', rect(f.left + 8.0, f.top, 30.0, 46.0), 15.0, th.acc(1.0));
        let q = self.edit_text(ID_SEARCH);
        if q != self.search_q {
            self.search_q = q.clone();
            self.search_sel = 0;
            let ix = self.shared.search.lock().unwrap();
            self.search_results = crate::search::query(&ix, &q);
        }
        if q.trim().is_empty() {
            let ready = self.shared.search.lock().unwrap().ready;
            let hk = self.hotkey_name(crate::app::HK_SEARCH);
            let hints: [(char, (u32, u32), &str, &str); 3] = [
                ('\u{E71D}', (0x6AAEFF, 0x2D62EA), "Uygulamaları aç", "\"spotify\", \"hesap\"…"),
                ('\u{E115}', (0xA8AEBB, 0x5A606E), "Windows ayarları", "\"bluetooth\", \"ekran\"…"),
                ('\u{E8EF}', (0x3EE08F, 0x0E9F6E), "Hızlı hesap", "\"250*1,18\" → Enter ile kopyala"),
            ];
            let gap = 12.0;
            let w = (c.right - c.left - 2.0 * gap) / 3.0;
            for (i, (ic, col, t, d)) in hints.iter().enumerate() {
                let r = rect(c.left + i as f32 * (w + gap), c.top + 64.0, w, 96.0);
                self.soft_card(r);
                self.icon_tile(rect(r.left + 14.0, r.top + 14.0, 34.0, 34.0), *ic, *col, 1.0);
                self.gfx.text(t, rect(r.left + 14.0, r.top + 54.0, w - 28.0, 18.0), 12.5, 700, th.text(1.0), Align::Left);
                self.gfx.text(d, rect(r.left + 14.0, r.top + 72.0, w - 28.0, 16.0), 11.0, 400, th.muted(1.0), Align::Left);
            }
            let note = if ready { format!("Her yerden açmak için: {hk}") } else { "Dizin hazırlanıyor…".to_string() };
            self.gfx.text(&note, rect(c.left, c.top + 176.0, c.right - c.left, 18.0), 11.5, 500, th.muted(0.9), Align::Center);
            return;
        }
        let results = self.search_results.clone();
        let mut run: Option<usize> = None;
        if submit && !results.is_empty() {
            run = Some(self.search_sel.min(results.len() - 1));
        }
        let lr = rect(c.left, c.top + 54.0, c.right - c.left, c.bottom - c.top - 54.0);
        let off = self.begin_scroll(SC_FIND, lr);
        for (i, e) in results.iter().enumerate() {
            let r = rect(lr.left, lr.top + 2.0 + i as f32 * 36.0 - off, lr.right - lr.left - 12.0, 34.0);
            if r.bottom < lr.top || r.top > lr.bottom {
                continue;
            }
            let sel = i == self.search_sel;
            let hov = self.mouse_in(r);
            if sel {
                self.gfx.fill_rr(r, 12.0, th.acc(0.2));
            } else if hov {
                self.gfx.fill_rr(r, 12.0, th.ov(0.08));
            }
            let (icon, col) = match e.kind {
                EntryKind::App => ('\u{E71D}', (0x6AAEFF, 0x2D62EA)),
                EntryKind::Setting => ('\u{E115}', (0xA8AEBB, 0x5A606E)),
                EntryKind::File => ('\u{E8A5}', (0xFFC15E, 0xF07A12)),
                EntryKind::Folder => ('\u{E8B7}', (0xF9D44A, 0xD49A0A)),
                EntryKind::Calc => ('\u{E8EF}', (0x3EE08F, 0x0E9F6E)),
                EntryKind::Web => ('\u{E774}', (0x4CC9FF, 0x0A86CC)),
                EntryKind::Cmd => ('\u{E756}', (0xC59BFF, 0x7A3FE0)),
            };
            self.icon_tile(rect(r.left + 6.0, r.top + 5.0, 24.0, 24.0), icon, col, 1.0);
            let name = if matches!(e.kind, EntryKind::Setting | EntryKind::Web) { tr(&e.name) } else { e.name.as_str().into() };
            self.gfx.text_raw(&name, rect(r.left + 40.0, r.top, 320.0, 34.0), 13.0, if sel { 650 } else { 500 }, th.text(1.0), Align::Left);
            self.gfx.text(&e.detail, rect(r.left + 370.0, r.top, r.right - r.left - 382.0, 34.0), 11.0, 400, th.muted(0.9), Align::Right);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                run = Some(i);
            }
        }
        self.end_scroll(SC_FIND, lr, results.len() as f32 * 36.0 + 4.0);
        if let Some(i) = run {
            let e = results[i].clone();
            match e.kind {
                EntryKind::Calc => {
                    crate::clip::set_text(&e.target);
                    self.notify_user("Sonuç kopyalandı", &e.target, '\u{E8C8}');
                }
                EntryKind::Cmd => {
                    self.edit_mut(ID_SEARCH, false).clear();
                    self.set_expanded(false);
                    self.run_command(&e.target);
                    return;
                }
                _ => {
                    crate::search::remember(&self.edit_text(ID_SEARCH), &e.target);
                    crate::platform::open(&e.target)
                }
            }
            self.edit_mut(ID_SEARCH, false).clear();
            self.set_expanded(false);
        }
    }

    pub fn page_settings(&mut self, c: Rect) {
        let th = self.th;
        let nav: [(char, &str, (u32, u32)); 9] = [
            ('\u{E790}', "Görünüm", (0xFF7AB8, 0xE0337E)),
            ('\u{E7F4}', "Ada", (0xB79BFF, 0x7445F0)),
            ('\u{E75B}', "Dock & Kutular", (0xFFB547, 0xD9771A)),
            ('\u{E8A9}', "Sekmeler", (0x6AAEFF, 0x2D62EA)),
            ('\0', "Spor", (0x3EE08F, 0x0E9F6E)),
            ('\u{EA80}', "Asistan & Takvim", (0xB79BFF, 0x5A3BD0)),
            ('\u{E765}', "Kısayollar", (0xFFC15E, 0xF07A12)),
            ('\u{E115}', "Genel", (0xA8AEBB, 0x5A606E)),
            ('\u{E9D9}', "Kontrol", (0x6AAEFF, 0x2D62EA)),
        ];
        let nw = 166.0;
        let nr = rect(c.left, c.top, nw, c.bottom - c.top - 4.0);
        self.gfx.fill_rr(nr, 18.0, th.ov(0.045));
        let sub = (self.cfg.settings_sub as usize).min(nav.len() - 1);
        for (i, (ic, name, col)) in nav.iter().enumerate() {
            let r = rect(nr.left + 6.0, nr.top + 6.0 + i as f32 * 40.0, nw - 12.0, 36.0);
            let sel = i == sub;
            let hov = self.mouse_in(r);
            if sel {
                self.gfx.fill_rr_grad(r, 12.0, th.acc(0.32), th.acc(0.2));
            } else if hov {
                self.gfx.fill_rr(r, 12.0, th.ov(0.08));
            }
            self.icon_tile(rect(r.left + 8.0, r.top + 5.5, 25.0, 25.0), *ic, *col, 1.0);
            self.gfx.text(name, rect(r.left + 42.0, r.top, nw - 56.0, 36.0), 12.0, if sel { 700 } else { 550 }, th.text(if sel { 1.0 } else { 0.85 }), Align::Left);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) && !sel {
                self.cfg.settings_sub = i as u8;
                self.reset_scroll(SC_SETTINGS);
                self.set_focus(None);
                self.save_cfg();
            }
        }
        let body = rect(c.left + nw + 16.0, c.top, c.right - c.left - nw - 16.0, c.bottom - c.top - 4.0);
        self.gfx.text(nav[sub].1, rect(body.left + 2.0, body.top, 320.0, 26.0), 17.0, 750, th.text(1.0), Align::Left);
        let inner = rect(body.left, body.top + 36.0, body.right - body.left, body.bottom - body.top - 36.0);
        let off = self.begin_scroll(SC_SETTINGS, inner);
        let r = rect(inner.left, inner.top - off, inner.right - inner.left - 12.0, 0.0);
        let h = match sub {
            0 => self.set_look(r),
            1 => self.set_island(r),
            2 => self.set_dock(r),
            3 => self.set_tabs(r),
            4 => self.set_sport(r),
            5 => self.set_ai(r),
            6 => self.set_keys(r),
            7 => self.set_general(r),
            _ => self.set_check(r),
        };
        self.end_scroll(SC_SETTINGS, inner, h + 10.0);
    }

    pub fn section(&mut self, x: f32, y: f32, w: f32, s: &str) {
        let c = self.th.muted(1.0);
        self.gfx.text(s, rect(x + 2.0, y, w, 20.0), 11.0, 700, c, Align::Left);
    }

    pub fn toggles(&mut self, r: Rect, y: f32, items: &[(&str, &str, fn(&mut crate::config::Config) -> &mut bool)]) -> f32 {
        let w = r.right - r.left;
        let mut cy = y;
        for (label, desc, get) in items {
            let rh = if desc.is_empty() { 38.0 } else { 48.0 };
            let rr = rect(r.left, cy, w, rh);
            let on = *get(&mut self.cfg);
            if self.toggle_row(rr, label, desc, on) {
                let f = get(&mut self.cfg);
                *f = !*f;
                self.save_cfg();
                if *label == "Windows açılınca başlat" {
                    crate::platform::set_autostart(self.cfg.start_with_windows);
                }
            }
            cy += rh + 4.0;
        }
        cy - y
    }

    fn set_look(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        let before = (self.cfg.wall_accent, self.cfg.notch);
        self.section(r.left, y, w, "TEMA");
        y += 24.0;
        let cols = 4usize;
        let tw = (w - (cols as f32 - 1.0) * 10.0) / cols as f32;
        for (i, t) in THEMES.iter().enumerate() {
            let rr = rect(r.left + (i % cols) as f32 * (tw + 10.0), y + (i / cols) as f32 * 82.0, tw, 72.0);
            let sel = self.cfg.theme == i as u8;
            self.gfx.fill_rr_grad(rr, 16.0, rgba(t.bg.0, 1.0), rgba(t.bg.1, 1.0));
            let pill = rect(rr.left + 12.0, rr.top + 12.0, tw - 24.0, 14.0);
            self.gfx.fill_rr(pill, 7.0, rgba(t.pill.1, 1.0));
            self.gfx.circle(rr.left + 20.0, rr.top + 19.0, 3.0, rgba(t.accent, 1.0));
            self.gfx.text(t.name, rect(rr.left + 12.0, rr.top + 40.0, tw - 24.0, 20.0), 12.0, 650, rgba(t.text, 1.0), Align::Left);
            self.gfx.circle(rr.right - 18.0, rr.top + 50.0, 6.0, rgba(t.accent, 1.0));
            if sel {
                self.gfx.stroke_rr(inset(rr, -2.0), 18.0, th.acc(1.0), 2.5);
            } else if self.mouse_in(rr) {
                self.gfx.stroke_rr(inset(rr, -1.0), 17.0, th.ov(0.3), 1.0);
            }
            self.hot(rr, 0, HotKind::Button);
            if self.take_click(rr) {
                self.cfg.theme = i as u8;
                self.save_cfg();
            }
        }
        y += THEMES.len().div_ceil(cols) as f32 * 82.0 + 8.0;
        self.section(r.left, y, w, "VURGU RENGİ");
        y += 24.0;
        let cols_sw = 13usize;
        let step = ((w - 2.0) / cols_sw as f32).min(33.5);
        let row_h = 34.0;
        let auto = rect(r.left, y, 28.0, 28.0);
        let auto_on = self.cfg.accent.is_none();
        let cur_th = &THEMES[(self.cfg.theme as usize).min(THEMES.len() - 1)];
        self.gfx.fill_rr_grad(auto, 14.0, rgba(cur_th.accent, 1.0), rgba(cur_th.accent2, 1.0));
        if auto_on {
            self.gfx.ring(auto.left + 14.0, auto.top + 14.0, 15.5, th.text(1.0), 2.0);
        }
        self.tip(auto, "Temanın rengi");
        self.hot(auto, 0, HotKind::Button);
        if self.take_click(auto) {
            self.cfg.accent = None;
            self.save_cfg();
        }
        for (i, sw) in SWATCHES.iter().enumerate() {
            let slot = i + 1;
            let cx = r.left + (slot % cols_sw) as f32 * step;
            let cy = y + (slot / cols_sw) as f32 * row_h;
            let rr = rect(cx, cy, 28.0, 28.0);
            let sel = self.cfg.accent == Some(i as u8);
            let big = self.mouse_in(rr) || sel;
            let rad = if big { 12.0 } else { 10.5 };
            self.gfx.circle(cx + 14.0, cy + 14.0, rad, rgba(*sw, 1.0));
            self.gfx.ring(cx + 14.0, cy + 14.0, rad, th.ov(0.26), 1.0);
            if sel {
                self.gfx.ring(cx + 14.0, cy + 14.0, 15.0, th.text(1.0), 2.0);
            }
            self.tip(rr, crate::theme::SWATCH_NAMES[i]);
            self.hot(rr, 0, HotKind::Button);
            if self.take_click(rr) {
                self.cfg.accent = Some(i as u8);
                self.save_cfg();
            }
        }
        let rows_sw = (SWATCHES.len() + 1).div_ceil(cols_sw);
        y += rows_sw as f32 * row_h + 10.0;
        y += self.set_osd_colors(r, y);
        self.section(r.left, y, w, "STİL VE EFEKTLER");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Çentik görünümü", "Ekranın üst kenarına yapışık MacBook benzeri çentik şekli.", |c| &mut c.notch),
                ("Müzikte albüm kapağı renkleri", "Çalan şarkının kapağına göre ada renklerini uyarlar.", |c| &mut c.art_colors),
                ("Duvar kağıdından renk al", "Ada, dock, köşe ve kutu renklerini duvar kağıdına göre ayarlar.", |c| &mut c.wall_accent),
                ("Şarj takılınca animasyon", "Şarj kablosu takıldığında üst adada şarj animasyonu gösterir.", |c| &mut c.charge_anim),
            ],
        );
        if before.0 != self.cfg.wall_accent {
            if self.cfg.wall_accent {
                self.cfg.accent = None;
                self.cfg.wall_color = crate::extras::wallpaper_color();
            }
            self.save_cfg();
        }
        if before.1 != self.cfg.notch {
            if self.cfg.notch {
                self.center_top();
            } else {
                self.place_window();
            }
        }
        y += 8.0;
        self.section(r.left, y, w, "SAYDAMLIK VE BOYUT");
        y += 24.0;
        let sliders: [(u32, &str, f32, String); 3] = [
            (S_OPACITY, "Panel opaklığı", (self.cfg.opacity as f32 - 50.0) / 50.0, format!("%{}", self.cfg.opacity)),
            (S_UISCALE, "Genel boyut", (self.cfg.ui_scale as f32 - 80.0) / 70.0, format!("%{}", self.cfg.ui_scale)),
            (S_PILLSCALE, "Küçük ada", (self.cfg.pill_scale as f32 - 70.0) / 90.0, format!("%{}", self.cfg.pill_scale)),
        ];
        for (id, label, v, val) in sliders {
            let rr = rect(r.left, y, w, 40.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            self.gfx.text(label, rect(rr.left + 14.0, y, 120.0, 40.0), 12.0, 550, th.text(0.92), Align::Left);
            self.gfx.text(&val, rect(rr.right - 60.0, y, 48.0, 40.0), 12.0, 650, th.text(1.0), Align::Right);
            if let Some(nv) = self.slider(id, rect(rr.left + 130.0, y + 10.0, w - 200.0, 20.0), v) {
                match id {
                    S_OPACITY => self.cfg.opacity = (50.0 + nv * 50.0).round() as u8,
                    S_UISCALE => self.cfg.ui_scale = ((80.0 + nv * 70.0) / 5.0).round() as u8 * 5,
                    _ => self.cfg.pill_scale = ((70.0 + nv * 90.0) / 5.0).round() as u8 * 5,
                }
                self.th = self.cfg.th();
                self.scale_dirty = true;
            }
            y += 46.0;
        }
        if self.scale_dirty && self.ui.active.is_none() {
            self.scale_dirty = false;
            self.save_cfg();
            self.apply_scale();
        }
        self.section(r.left, y, w, "ANİMASYON HIZI");
        y += 24.0;
        if let Some(i) = self.segmented(rect(r.left, y, w.min(330.0), 32.0), &["Yumuşak", "Normal", "Hızlı"], self.cfg.anim_speed as usize) {
            self.cfg.anim_speed = i as u8;
            self.save_cfg();
        }
        y + 40.0 - r.top
    }

    fn set_island(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        self.section(r.left, y, w, "FARE ÜZERİNE GELİNCE");
        y += 24.0;
        if let Some(i) = self.segmented(rect(r.left, y, w, 34.0), &["Üzerine gelince aç", "Tıklayınca aç (büyüt)", "Tıklayınca aç (sabit)"], self.cfg.hover_mode as usize) {
            self.cfg.hover_mode = i as u8;
            self.save_cfg();
        }
        y += 38.0;
        let hdesc = match self.cfg.hover_mode {
            1 => "Fareyi getirince panel açılmaz, ada hafifçe büyür; açmak için adaya tıkla.",
            2 => "Fareyi getirince hareket etmez; paneli açmak için adaya tıkla.",
            _ => "Fareyi adanın üzerine getirince panel otomatik olarak açılır.",
        };
        self.gfx.text(hdesc, rect(r.left + 2.0, y, w - 4.0, 18.0), 11.0, 450, th.muted(0.95), Align::Left);
        y += 24.0;
        if self.cfg.hover_mode == 0 {
            let d1 = self.stepper(rect(r.left, y, w, 40.0), "Açılma gecikmesi", &format!("{} ms", self.cfg.hover_delay));
            if d1 != 0 {
                self.cfg.hover_delay = (self.cfg.hover_delay as i32 + d1 * 50).clamp(0, 1500) as u32;
                self.save_cfg();
            }
            y += 46.0;
        }
        let d2 = self.stepper(rect(r.left, y, w, 40.0), "Kapanma gecikmesi", &format!("{} ms", self.cfg.collapse_delay));
        if d2 != 0 {
            self.cfg.collapse_delay = (self.cfg.collapse_delay as i32 + d2 * 50).clamp(50, 3000) as u32;
            self.save_cfg();
        }
        y += 48.0;
        let prev_shrink = self.cfg.shrink_maximized;
        y += self.toggles(
            r,
            y,
            &[
                ("Fare çıkınca kapan", "İmleç adadan ayrıldığında panel otomatik olarak küçülür.", |c| &mut c.auto_collapse),
                ("Kullanmayınca ince çizgiye dön", "İşlem yapılmadığında küçük ada üstte ince çizgiye dönüşür.", |c| &mut c.auto_hide),
                ("Tarayıcı ve büyütülmüş pencerede mini çentik", "Brave, Chrome, Opera, Edge, Firefox gibi tarayıcılarda ve büyütülmüş pencerelerde üst ada ince mini çizgiye küçülür.", |c| &mut c.shrink_maximized),
            ],
        );
        if prev_shrink != self.cfg.shrink_maximized && !self.cfg.shrink_maximized {
            self.over_max = false;
            self.tucked = false;
        }
        if self.cfg.auto_hide {
            let d = self.stepper(rect(r.left, y, w, 40.0), "İnce çizgiye dönme süresi", &format!("{} sn", self.cfg.auto_hide_delay));
            if d != 0 {
                self.cfg.auto_hide_delay = (self.cfg.auto_hide_delay as i32 + d).clamp(1, 30) as u32;
                self.save_cfg();
            }
            y += 46.0;
        }
        y += 8.0;
        self.section(r.left, y, w, "BOŞTAYKEN (ÇALAN BİR ŞEY YOKKEN)");
        y += 24.0;
        if let Some(i) = self.segmented(rect(r.left, y, w, 32.0), &["Saat", "İnce çizgi", "Boş hap", "Gizli"], self.cfg.idle_mode as usize) {
            self.cfg.idle_mode = i as u8;
            self.save_cfg();
        }
        y += 44.0;
        self.section(r.left, y, w, "KONUM VE GİZLEME");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Konumu kilitle", "Adayı fareyle yanlışlıkla sürükleyip yerini değiştirmeni engeller.", |c| &mut c.pos_locked),
                ("Fareyle başka ekrana geç", "Birden fazla monitörde imleci diğer ekrana götürünce ada oraya taşınır.", |c| &mut c.follow_mouse),
                ("Tam ekranda (oyun, video) gizle", "Yalnızca gerçek tam ekranda (oyun, F11, tam ekran video) gizler; normal tarayıcıda gizlemez.", |c| &mut c.hide_fullscreen),
                ("Tam ekranda su ve pil uyarılarını göster", "Tam ekranda gizliyken bile su içme ve düşük pil/gamepad uyarısı gösterir.", |c| &mut c.fs_alerts),
            ],
        );
        y += 6.0;
        y += self.set_hide_apps(r, y);
        y += 8.0;
        self.section(r.left, y, w, "KÜÇÜK ADADA GÖSTER");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Saniyeyi göster", "Küçük adadaki saatte saniyeleri de gösterir.", |c| &mut c.show_seconds),
                ("İşlemci sıcaklığı", "Sensör okunabiliyorsa küçük adada CPU sıcaklığını gösterir.", |c| &mut c.pill_temps),
                ("Takımımın canlı skoru", "Seçili takımlarının maçı varken canlı skoru küçük adada gösterir.", |c| &mut c.pill_scores),
                ("Şarkı sözü (varsa)", "Çalan şarkının senkronize sözlerini küçük adada kaydırır.", |c| &mut c.pill_lyrics),
                ("Müzik çubukları", "Müzik çalarken küçük adada hareketli ses çubukları gösterir.", |c| &mut c.music_bars),
                ("Ses ve parlaklık değişimi", "Ses veya ekran parlaklığı değişince üst adada çubuk gösterir.", |c| &mut c.osd),
                ("Caps Lock ve klavye düzeni", "Caps Lock veya klavye dili değişince kısa bildirim gösterir.", |c| &mut c.key_notices),
                ("Mikrofon ve kamera kullanımı", "Bir uygulama mikrofon veya kamera kullanınca gizlilik noktası gösterir.", |c| &mut c.privacy_dots),
                ("İndirme ve kopyalama ilerlemesi", "Dosya kopyalama, indirme veya arşiv işlemlerini küçük adada takip eder.", |c| &mut c.show_jobs),
                ("Tekerlekle ses ayarı", "Küçük adanın üzerindeyken fare tekerleğiyle sistem sesini değiştirir.", |c| &mut c.wheel_volume),
            ],
        );
        y - r.top
    }

    fn set_tabs(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        self.gfx.text("Kullanmadıklarını kapat, sırayı oklarla değiştir.", rect(r.left + 2.0, y, w - 110.0, 20.0), 11.5, 400, th.muted(1.0), Align::Left);
        if self.button(rect(r.right - 100.0, y - 4.0, 100.0, 28.0), "Sıfırla", Btn::Ghost) {
            self.cfg.tabs_order.clear();
            self.cfg.tabs_hidden.clear();
            self.save_cfg();
        }
        y += 30.0;
        let mut order: Vec<Tab> = self.cfg.tabs_order.iter().filter_map(|k| Tab::from_key(k)).filter(|t| *t != Tab::Settings).collect();
        for t in Tab::ALL {
            if !order.contains(&t) && t != Tab::Settings {
                order.push(t);
            }
        }
        let mut change: Option<(usize, i32)> = None;
        let mut toggle: Option<Tab> = None;
        for (i, t) in order.iter().enumerate() {
            let rr = rect(r.left, y + i as f32 * 48.0, w, 44.0);
            let hidden = self.cfg.tabs_hidden.iter().any(|h| h == t.key());
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            self.icon_tile(rect(rr.left + 10.0, rr.top + 8.0, 28.0, 28.0), t.icon(), t.colors(), if hidden { 0.35 } else { 1.0 });
            self.gfx.text(t.name(), rect(rr.left + 48.0, rr.top + 5.0, w - 180.0, 18.0), 12.5, 650, th.text(if hidden { 0.45 } else { 0.95 }), Align::Left);
            self.gfx.text(t.about(), rect(rr.left + 48.0, rr.top + 23.0, w - 180.0, 16.0), 10.5, 400, th.muted(if hidden { 0.5 } else { 0.9 }), Align::Left);
            if self.icon_button(rect(rr.right - 120.0, rr.top + 8.0, 28.0, 28.0), '\u{E70E}', Btn::Ghost) {
                change = Some((i, -1));
            }
            if self.icon_button(rect(rr.right - 90.0, rr.top + 8.0, 28.0, 28.0), '\u{E70D}', Btn::Ghost) {
                change = Some((i, 1));
            }
            let sw = rect(rr.right - 50.0, rr.top + 13.0, 36.0, 18.0);
            self.switch(sw, !hidden);
            let hit = rect(sw.left - 6.0, rr.top, 56.0, 44.0);
            self.hot(hit, 0, HotKind::Button);
            if self.take_click(hit) {
                toggle = Some(*t);
            }
        }
        if let Some((i, d)) = change {
            let j = i as i32 + d;
            if j >= 0 && (j as usize) < order.len() {
                order.swap(i, j as usize);
                self.cfg.tabs_order = order.iter().map(|t| t.key().to_string()).collect();
                self.save_cfg();
            }
        }
        if let Some(t) = toggle {
            let k = t.key().to_string();
            if let Some(p) = self.cfg.tabs_hidden.iter().position(|h| *h == k) {
                self.cfg.tabs_hidden.remove(p);
            } else {
                self.cfg.tabs_hidden.push(k);
                if t == Tab::Sport {
                    self.goal_alert = None;
                    if self.pill_pick == Some(PillMode::Match) {
                        self.pill_pick = None;
                    }
                }
                if self.tab == t {
                    self.set_tab(Tab::Settings);
                }
            }
            self.save_cfg();
        }
        y += order.len() as f32 * 48.0;
        y - r.top
    }

    fn set_sport(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        self.gfx.text_wrap(
            "Takımlarını işaretle: maçları Spor sekmesinde öne çıkar, maç sırasında skor küçük adada canlı görünür.",
            rect(r.left + 2.0, y, w - 4.0, 36.0),
            11.5,
            400,
            th.muted(1.0),
            Align::Left,
        );
        y += 42.0;
        y += self.team_picker(r.left, y, w, true) + 14.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Canlı skoru küçük adada göster", "Seçili takımlarının maçı varken skoru üst adada canlı gösterir.", |c| &mut c.pill_scores),
                ("Gol olunca haber ver", "Tuttuğun takımların maçında gol olduğunda üstten bildirim verir.", |c| &mut c.goal_alerts),
            ],
        );
        y - r.top
    }

    fn set_ai(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        self.section(r.left, y, w, "GOOGLE GEMİNİ (ASİSTAN & ÇEVİRİ)");
        y += 24.0;
        self.gfx.text_wrap(
            "\"Sor\" sekmesi ve Gemini destekli çeviri için ücretsiz API anahtarı girebilirsin. Anahtar yalnızca bu bilgisayarda saklanır.",
            rect(r.left + 2.0, y, w - 4.0, 38.0),
            11.5,
            400,
            th.muted(1.0),
            Align::Left,
        );
        y += 44.0;
        if self.edits.get(&ID_GEMINI_KEY).map(|e| e.text.is_empty() && !self.cfg.gemini_key.is_empty()).unwrap_or(true) && self.ui.focus != Some(ID_GEMINI_KEY) {
            let k = self.cfg.gemini_key.clone();
            self.edit_mut(ID_GEMINI_KEY, false).set(&k);
        }
        let show = self.show_key;
        let (_, changed) = self.text_field(ID_GEMINI_KEY, rect(r.left, y, w - 92.0, 38.0), "API anahtarını yapıştır", false, !show);
        if changed {
            self.cfg.gemini_key = self.edit_text(ID_GEMINI_KEY).trim().to_string();
            self.save_cfg();
        }
        let eye = rect(r.right - 84.0, y, 38.0, 38.0);
        if self.icon_button(eye, if show { '\u{ED1A}' } else { '\u{E7B3}' }, Btn::Normal) {
            self.show_key = !show;
        }
        self.tip(eye, if show { "Gizle" } else { "Göster" });
        let tb = rect(r.right - 40.0, y, 40.0, 38.0);
        if self.icon_button(tb, '\u{E73E}', Btn::Accent) {
            crate::ai::test_key(self.shared.clone());
        }
        self.tip(tb, "Dene");
        y += 46.0;
        let test = self.shared.ai.lock().unwrap().test.clone();
        if !test.is_empty() {
            let col = if test.starts_with('✓') { rgba(GREEN, 1.0) } else if test.starts_with('✗') { rgba(RED, 1.0) } else { th.muted(1.0) };
            self.gfx.text(&test, rect(r.left + 2.0, y, w, 20.0), 12.0, 600, col, Align::Left);
            y += 26.0;
        }
        if self.button_icon(rect(r.left, y, 200.0, 34.0), Some('\u{E774}'), "Ücretsiz anahtar al", Btn::Normal) {
            crate::platform::open(crate::ai::KEY_PAGE);
        }
        y += 50.0;
        y += self.set_calendar(r, y);
        y - r.top
    }

    fn set_general(&mut self, r: Rect) -> f32 {
        let w = r.right - r.left;
        let mut y = r.top;
        let before_cap = self.cfg.hide_in_capture;
        let before_sp = self.cfg.space_preview;
        self.section(r.left, y, w, "BAŞLANGIÇ VE SİSTEM");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Windows açılınca başlat", "Bilgisayar açıldığında Ada arka planda otomatik başlar.", |c| &mut c.start_with_windows),
                ("Açılışta orta üstte başla", "Her açılışta adayı ekranın tam orta üst konumuna yerleştirir.", |c| &mut c.start_top_center),
                ("Explorer'da Space ile hızlı önizleme", "Dosya Gezgini'nde seçili dosyaya Space basınca anında önizleme açar.", |c| &mut c.space_preview),
                ("Sıcaklık °F olarak", "Hava durumu ve sistem sıcaklıklarını Fahrenhayt biriminde gösterir.", |c| &mut c.temp_f),
            ],
        );
        if before_sp != self.cfg.space_preview {
            crate::preview::ENABLED.store(self.cfg.space_preview, std::sync::atomic::Ordering::Relaxed);
            if self.cfg.space_preview {
                crate::hooks::start(self.hwnd);
            }
        }
        y += 8.0;
        self.section(r.left, y, w, "BİLDİRİMLER");
        y += 24.0;
        let wn = self.cfg.win_notifs;
        y += self.toggles(
            r,
            y,
            &[
                ("Bildirim sesi", "Zamanlayıcı, su hatırlatıcısı ve uyarılar geldiğinde kısa ses çalar.", |c| &mut c.sounds),
                ("Windows bildirimlerini yansıt", "Windows uygulamalarının bildirimlerini Ada bildirim listesinde gösterir.", |c| &mut c.win_notifs),
                ("Oyun modunda bildirimleri ertele", "Oyun modu açıkken standart bildirimleri biriktirip çıkınca gösterir.", |c| &mut c.game_quiet),
                ("Hava durumu uyarıları", "Yağış, fırtına veya ani hava değişimlerinde önceden uyarır.", |c| &mut c.weather_alerts),
            ],
        );
        if !wn && self.cfg.win_notifs {
            let s = self.shared.clone();
            std::thread::spawn(move || crate::winnotif::run(s));
        }
        y += 8.0;
        self.section(r.left, y, w, "EKRAN KAYDI VE GİZLİLİK");
        y += 24.0;
        y += self.toggles(
            r,
            y,
            &[
                ("Ekran görüntüsü ve kayıtlarda gizle", "Ekran paylaşımı, kayıt ve ekran görüntülerinde Ada penceresini gizler.", |c| &mut c.hide_in_capture),
                ("Ekran kaydında sistem sesi", "Ekran kaydı alırken bilgisayarın hoparlör sesini de videoya dahil eder.", |c| &mut c.rec_audio),
                ("Parola kopyalarını şifreli sakla", "Şifre yöneticisi kopyalarını şifreli tutar; kapalıysa panoda hiç kaydetmez.", |c| &mut c.clip_secret_keep),
            ],
        );
        if before_cap != self.cfg.hide_in_capture {
            self.apply_capture_affinity();
        }
        y += 10.0;
        let bw = (w - 16.0) / 3.0;
        if self.button_icon(rect(r.left, y, bw, 36.0), Some('\u{E8A0}'), "Orta üste al", Btn::Normal) {
            self.center_top();
        }
        if self.button_icon(rect(r.left + bw + 8.0, y, bw, 36.0), Some('\u{E838}'), "Veri klasörü", Btn::Normal) {
            crate::platform::open(&crate::config::data_dir().to_string_lossy());
        }
        if self.button_icon(rect(r.left + 2.0 * (bw + 8.0), y, bw, 36.0), Some('\u{E7E8}'), "Çık", Btn::Danger) {
            unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
        }
        y += 50.0;
        y += self.set_general_extra(r, y);
        y - r.top
    }

    fn set_keys(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        let rows = [
            (self.hotkey_name(crate::app::HK_SEARCH), "Bul'u aç"),
            (self.hotkey_name(crate::app::HK_CAPTURE), "Alan seçip ekran görüntüsü al"),
            (self.hotkey_name(crate::app::HK_ASK), "Asistana sor"),
            (self.hotkey_name(crate::app::HK_GAME), "Oyun modu"),
            ("Esc".to_string(), "Paneli kapat"),
            ("Sürükle".to_string(), "Adayı istediğin yere taşı"),
            ("Orta tık".to_string(), "Adayı orta üste al"),
            ("Sağ tık".to_string(), "Ayarları aç"),
            ("Tekerlek".to_string(), "Küçük adadayken sesi ayarla"),
        ];
        {
            let capturing = self.ui.focus == Some(crate::app::ID_KEYCAP);
            let rr = rect(r.left, y, w, 38.0);
            self.gfx.fill_rr(rr, 12.0, if capturing { th.acc(0.18) } else { th.ov(0.05) });
            let k = if capturing { "Tuşa bas…".to_string() } else { self.hotkey_name(crate::app::HK_HIDE) };
            let kw = self.gfx.measure(&k, 11.5, 700) + 20.0;
            let kr = rect(rr.left + 10.0, rr.top + 7.0, kw, 24.0);
            self.gfx.fill_rr_grad(kr, 7.0, if capturing { th.acc(0.4) } else { th.ov(0.16) }, if capturing { th.acc(0.25) } else { th.ov(0.08) });
            self.gfx.stroke_rr(inset(kr, 0.5), 7.0, th.ov(0.12), 1.0);
            self.gfx.text(&k, kr, 11.5, 700, th.text(1.0), Align::Center);
            let desc = if capturing {
                if self.keycap_hint { "Ctrl, Alt, Shift ya da Win ile birlikte bas (F tuşları tek başına olur) · Esc iptal" } else { "Yeni kısayolu bas (fare yan/makro tuşu da olur) · Esc iptal" }
            } else if self.hide_key_err {
                "Seçtiğin tuş başka programda kullanımda; varsayılan kullanılıyor"
            } else {
                "Adayı gizle / göster"
            };
            self.gfx.text(desc, rect(rr.left + kw + 24.0, rr.top, w - kw - 210.0, 38.0), 12.0, 500, th.text(0.9), Align::Left);
            let b1 = rect(rr.right - 176.0, rr.top + 6.0, 84.0, 26.0);
            let b2 = rect(rr.right - 88.0, rr.top + 6.0, 80.0, 26.0);
            if capturing {
                if self.button(b2, "İptal", Btn::Ghost) {
                    self.set_focus(None);
                    self.keycap_hint = false;
                    self.register_hide();
                }
            } else {
                if self.button(b1, "Değiştir", Btn::Normal) {
                    self.keycap_hint = false;
                    self.begin_keycap();
                }
                if self.cfg.hide_key.is_some() && self.button(b2, "Varsayılan", Btn::Ghost) {
                    self.reset_hide_key();
                }
            }
            y += 44.0;
        }
        for (k, d) in rows {
            let rr = rect(r.left, y, w, 38.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            let kw = self.gfx.measure(&k, 11.5, 700) + 20.0;
            let kr = rect(rr.left + 10.0, rr.top + 7.0, kw, 24.0);
            self.gfx.fill_rr_grad(kr, 7.0, th.ov(0.16), th.ov(0.08));
            self.gfx.stroke_rr(inset(kr, 0.5), 7.0, th.ov(0.12), 1.0);
            self.gfx.text(&k, kr, 11.5, 700, th.text(1.0), Align::Center);
            self.gfx.text(d, rect(rr.left + kw + 24.0, rr.top, w - kw - 34.0, 38.0), 12.0, 500, th.text(0.9), Align::Left);
            y += 44.0;
        }
        y - r.top
    }
}
