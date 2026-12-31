use crate::app::{App, Tab};
use crate::convert::{kind_icon, kind_of, targets, Kind};
use crate::gfx::{inset, rect, rgba, Align, Rect};
use crate::theme::{GREEN, ORANGE, RED};
use crate::widgets::{Btn, HotKind};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const SC_SHELF: u32 = 213;
pub const SC_NOTICES: u32 = 214;
pub const SC_SCREEN: u32 = 215;
pub const SC_WALLS: u32 = 216;
pub const SC_DEVSUB: u32 = 217;
pub const S_DOCKALPHA: u32 = 120;
pub const S_DOCKSIZE: u32 = 121;
pub const S_FENCEALPHA: u32 = 122;
pub const OSD_COLORS: [(&str, [f32; 3]); 24] = [
    ("Beyaz", [0.96, 0.96, 0.98]),
    ("Mavi", [0.30, 0.60, 1.0]),
    ("Turkuaz", [0.20, 0.82, 0.90]),
    ("Yeşil", [0.30, 0.85, 0.50]),
    ("Sarı", [1.0, 0.80, 0.25]),
    ("Turuncu", [1.0, 0.55, 0.25]),
    ("Pembe", [1.0, 0.42, 0.68]),
    ("Mor", [0.66, 0.50, 1.0]),
    ("Kırmızı", [0.94, 0.27, 0.27]),
    ("Bordo", [0.73, 0.11, 0.19]),
    ("Mercan", [1.0, 0.44, 0.38]),
    ("Altın Sarısı", [1.0, 0.84, 0.0]),
    ("Fıstık Yeşili", [0.64, 0.90, 0.21]),
    ("Koyu Yeşil", [0.09, 0.64, 0.29]),
    ("Açık Mavi", [0.22, 0.74, 0.97]),
    ("Lacivert", [0.15, 0.39, 0.92]),
    ("İndigo", [0.39, 0.40, 0.95]),
    ("Lila", [0.85, 0.27, 0.94]),
    ("Fuşya", [0.93, 0.28, 0.60]),
    ("Kahverengi", [0.63, 0.38, 0.14]),
    ("Gümüş", [0.80, 0.84, 0.88]),
    ("Gri", [0.42, 0.45, 0.50]),
    ("Koyu Gri", [0.22, 0.25, 0.32]),
    ("Siyah", [0.08, 0.08, 0.09]),
];
pub const ID_REPO: u32 = 43;

thread_local! {
    static PENDING_DRAG: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    static A11Y: RefCell<(Option<Instant>, [bool; 7])> = const { RefCell::new((None, [false; 7])) };
    static CONFIRM_CLEAR: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

fn file_name(p: &str) -> String {
    std::path::Path::new(p).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

fn fmt_size(b: u64) -> String {
    let f = b as f64;
    if f >= 1073741824.0 {
        format!("{:.1} GB", f / 1073741824.0)
    } else if f >= 1048576.0 {
        format!("{:.1} MB", f / 1048576.0)
    } else {
        format!("{:.0} KB", (f / 1024.0).max(1.0))
    }
}

impl App {
    pub fn sync_dock(&mut self) {
        let want_hide = self.cfg.dock_on && self.cfg.dock_hide_taskbar;
        if want_hide {
            let st = crate::dock::hide_taskbar(self.cfg.taskbar_saved);
            if self.cfg.taskbar_saved.is_none() {
                self.cfg.taskbar_saved = Some(st);
                self.save_cfg();
            }
        } else if self.cfg.taskbar_saved.is_some() {
            crate::dock::restore_taskbar(self.cfg.taskbar_saved.take());
            self.save_cfg();
        }
        if self.cfg.dock_on {
            crate::hooks::start(self.hwnd);
        }
        let th = self.th;
        let o = crate::dock::Opts {
            pos: self.cfg.dock_pos,
            float: self.cfg.dock_float,
            autohide: self.cfg.dock_autohide,
            hide_taskbar: self.cfg.dock_hide_taskbar,
            clock: self.cfg.dock_clock,
            alpha: self.cfg.dock_opacity.clamp(5, 100) as f32 / 100.0,
            dark: th.t.dark,
            accent: th.accent,
            slider: self.osd_col(),
            size: self.cfg.dock_size.clamp(55, 130) as f32 / 100.0,
            glass: th.glass,
            ink: th.ink,
            wheel: self.cfg.dock_wheel,
            follow: self.cfg.dock_follow,
        };
        crate::panel::configure(self.cfg.alt_tab, self.cfg.win_v, crate::panel::Style { glass: th.glass, ink: th.ink, accent: th.accent, dark: th.t.dark });
        crate::dock::sync(&self.shared, self.cfg.dock_on, o, self.cfg.dock_pins.clone());
        self.sync_fences();
    }

    pub fn sync_fences(&mut self) {
        use crate::theme::{mix, tone, SWATCHES};
        let th = self.th;
        let pick = self.cfg.fences_color.map(|i| SWATCHES[i as usize % SWATCHES.len()]);
        let glass = match pick {
            Some(c) if c[0].max(c[1]).max(c[2]) < 0.15 => [0.04, 0.04, 0.05],
            Some(c) if th.t.dark => tone(c, 0.17),
            Some(c) => mix([0.97; 3], tone(c, 1.0), 0.16),
            None => th.glass,
        };
        let o = crate::fences::Opts {
            hide_icons: self.cfg.fences_hide_icons,
            dark: th.t.dark,
            accent: pick.unwrap_or(th.accent),
            alpha: self.cfg.fences_opacity.clamp(10, 100) as f32 / 100.0,
            glass,
        };
        crate::fences::sync(self.cfg.fences_on, o);
    }

    pub fn unread_notices(&self) -> usize {
        if !self.cfg.win_notifs {
            return 0;
        }
        let seen = *self.shared.winnotif_seen.lock().unwrap();
        self.shared.winnotif.lock().unwrap().list.iter().filter(|n| n.time > seen && !self.wn_hidden.contains(&n.id)).count()
    }

    pub fn mark_notices_seen(&mut self) {
        let now = chrono::Local::now().timestamp();
        *self.shared.winnotif_seen.lock().unwrap() = now;
        crate::config::save_json("bildirim_okundu.json", &now);
    }

    pub fn update_over_max(&mut self) {
        self.over_max = if !self.cfg.shrink_maximized {
            false
        } else {
            unsafe {
                let fg = GetForegroundWindow();
                if fg.0.is_null() || fg == self.hwnd {
                    false
                } else {
                    let mut r = RECT::default();
                    let _ = GetWindowRect(fg, &mut r);
                    let mon = crate::platform::monitor_rect_at(self.anchor.0, self.anchor.1);
                    let on_mon = r.left < mon.right && r.right > mon.left && r.bottom > mon.top && r.top < mon.bottom;
                    if !on_mon {
                        false
                    } else if IsZoomed(fg).as_bool() && r.top <= mon.top + 8 {
                        true
                    } else {
                        let mut pid = 0u32;
                        GetWindowThreadProcessId(fg, Some(&mut pid));
                        crate::audio::process_name(pid)
                            .map(|p| {
                                matches!(
                                    p.to_lowercase().as_str(),
                                    "brave" | "chrome" | "opera" | "opera_gx" | "msedge" | "firefox" | "vivaldi" | "arc" | "zen" | "chromium" | "thorium" | "waterfox" | "librewolf" | "floorp" | "browser" | "yandex" | "comet"
                                )
                            })
                            .unwrap_or(false)
                    }
                }
            }
        };
    }

    pub fn tick_new(&mut self) {
        if self.cfg.wall_accent {
            use std::sync::atomic::AtomicU32;
            static N: AtomicU32 = AtomicU32::new(0);
            if N.fetch_add(1, Ordering::Relaxed) % 300 == 5 && !self.over_max && !crate::dockpop::is_asleep() && crate::extras::live_wallpaper() {
                crate::extras::refresh_wall_async();
            }
            if let Some(c) = crate::extras::take_wall_color() {
                let changed = self.cfg.wall_color.map(|o| (0..3).map(|i| (o[i] - c[i]).abs()).sum::<f32>() > 0.10).unwrap_or(true);
                if changed {
                    self.cfg.wall_color = Some(c);
                    self.save_cfg();
                    self.dirty = true;
                }
            }
        }
        self.update_over_max();
        if crate::preview::OPEN.load(Ordering::Acquire) && !crate::preview::shell_has_focus() {
            crate::preview::close();
        }
        if self.cfg.wall_daily {
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            if self.cfg.wall_day != today {
                self.cfg.wall_day = today;
                self.save_cfg();
                crate::wallpaper::daily(self.shared.clone(), self.cfg.wall_cat as usize);
            }
        }
        if self.cfg.win_notifs {
            let fresh: Vec<crate::winnotif::WinNote> = {
                let w = self.shared.winnotif.lock().unwrap();
                w.list.iter().filter(|n| n.time > self.wn_last).cloned().collect()
            };
            if let Some(n) = fresh.first() {
                self.wn_last = fresh.iter().map(|n| n.time).max().unwrap_or(self.wn_last);
                if !(self.expanded && self.tab == Tab::Notices) {
                    let body = if n.body.is_empty() { n.title.clone() } else { format!("{} · {}", n.title, n.body) };
                    self.flash_notice(&n.app, &body);
                    if self.peek.is_some() {
                        // Tıklayınca: giriş kodu varsa kopyalar, yoksa uygulamayı açar.
                        self.peek_action = Some(match crate::search::code_in(&format!("{} {}", n.title, n.body)) {
                            Some(c) => {
                                if let Some(p) = self.peek.as_mut() {
                                    p.0 = format!("{}: {c} · {}", n.app, crate::i18n::trs("kopyalamak için tıkla"));
                                }
                                format!("kopya:{c}")
                            }
                            None => format!("shell:AppsFolder\\{}", n.aumid),
                        });
                    }
                } else {
                    self.mark_notices_seen();
                }
            }
        }
    }

    /// Arama kutusundan gelen "ada:" komutları.
    pub fn run_command(&mut self, c: &str) {
        let Some(c) = c.strip_prefix("ada:") else { return };
        let (name, arg) = c.split_once(':').unwrap_or((c, ""));
        match name {
            "sayac" => {
                let secs: f64 = arg.parse().unwrap_or(0.0);
                if secs < 1.0 {
                    return;
                }
                let i = match self.cds.iter().position(|c| !c.running()) {
                    Some(i) => i,
                    None => {
                        let id = self.cds.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                        self.cds.push(crate::stores::Countdown::with_secs(id, secs));
                        self.cds.len() - 1
                    }
                };
                self.cds[i].start(secs);
                self.flash(&format!("Zamanlayıcı · {}", crate::stores::fmt_clock(secs, false)), '\u{E916}');
            }
            "ekle" => self.add_agenda(arg),
            "kilit" => crate::platform::lock(),
            "uyanik" => {
                crate::platform::stay_awake(arg.parse().ok());
                self.flash("Bir saat uyanık kalacak", '\u{E708}');
            }
            "temizlik" | "pano" => {
                self.user_hidden = false;
                self.apply_visibility();
                self.set_tab(if name == "pano" { Tab::Clip } else { Tab::Device });
                if name == "temizlik" {
                    self.device_sub = 6;
                }
                self.set_expanded(true);
                self.pinned = true;
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn flash_notice(&mut self, app: &str, body: &str) {
        if self.dnd_active() || (self.game && self.cfg.game_quiet) {
            return;
        }
        self.peek = Some((format!("{app}: {body}"), Instant::now(), '\u{EA8F}'));
        self.peek_action = None;
        self.tucked = false;
        unsafe {
            SetTimer(self.hwnd, crate::app::T_TRANSIENT, 4600, None);
        }
        self.dirty = true;
    }

    pub fn after_frame(&mut self) {
        if let Some(paths) = PENDING_DRAG.with(|p| p.borrow_mut().take()) {
            self.ui.down = false;
            self.ui.press = None;
            let moved = crate::dnd::drag_out(&paths, self.cfg.shelf_move);
            for p in &paths {
                if moved == Some(true) || !std::path::Path::new(p).exists() {
                    self.shelf.remove(p);
                    self.shelf_sel.retain(|x| x != p);
                }
            }
            self.dirty = true;
        }
    }

    fn screen_to_client(&self, x: i32, y: i32) -> (f32, f32) {
        let mut p = POINT { x, y };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut p);
        }
        (p.x as f32 / self.scale, p.y as f32 / self.scale)
    }

    fn drop_zones(&self) -> (Rect, Rect) {
        let isl = self.island;
        let x0 = (isl.left + isl.right) / 2.0 - crate::app::EXP_W / 2.0 + 18.0;
        let y0 = isl.top + crate::app::HEADER_H;
        let w = crate::app::EXP_W - 36.0;
        let h = self.tab_h() - 8.0;
        (rect(x0, y0, w / 2.0 - 6.0, h), rect(x0 + w / 2.0 + 6.0, y0, w / 2.0 - 6.0, h))
    }

    pub fn handle_new(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) {
        match msg {
            crate::dnd::WM_APP_DRAG => {
                if wp.0 == 1 {
                    let (x, y) = crate::dnd::unpack(lp);
                    self.drop_hover = Some(self.screen_to_client(x, y));
                    if !self.expanded || self.tab != Tab::Shelf {
                        self.user_hidden = false;
                        self.apply_visibility();
                        self.set_tab(Tab::Shelf);
                        if !self.expanded {
                            self.set_expanded(true);
                            self.drop_opened = true;
                        }
                    }
                } else {
                    self.drop_hover = None;
                    if self.drop_opened && !self.cursor_in_island() {
                        self.drop_opened = false;
                        self.schedule_collapse();
                    }
                }
            }
            crate::dnd::WM_APP_DROP => {
                let files = std::mem::take(&mut *crate::dnd::DROPPED.lock().unwrap());
                let (x, y) = crate::dnd::unpack(lp);
                let p = self.screen_to_client(x, y);
                self.drop_hover = None;
                self.drop_opened = false;
                let (_, conv) = self.drop_zones();
                self.shelf.add(files.clone());
                self.set_tab(Tab::Shelf);
                self.set_expanded(true);
                if crate::gfx::contains(conv, p) {
                    self.shelf_sel = files;
                    self.pinned = true;
                } else {
                    let n = files.len();
                    self.flash(&format!("{n} dosya rafta"), '\u{E7B8}');
                }
            }
            crate::preview::WM_APP_PREVIEW => match wp.0 {
                0 => match crate::preview::selected_path() {
                    Some(p) => crate::preview::show(&p),
                    None => crate::preview::resend_space(),
                },
                1 => crate::preview::close(),
                2 => crate::preview::nav(-1),
                _ => crate::preview::nav(1),
            },
            crate::panel::WM_APP_PANEL => {
                use crate::panel::Out;
                match crate::panel::handle(wp.0, lp.0) {
                    Out::None => return,
                    Out::OpenClip => crate::panel::open_clip(self.clips.items.clone()),
                    Out::Paste(id) => {
                        self.clips.copy(id);
                        crate::panel::paste();
                    }
                    Out::Delete(id) => {
                        self.clips.delete(id);
                        crate::panel::set_clips(self.clips.items.clone());
                    }
                    Out::Pin(id) => {
                        self.clips.toggle_pin(id);
                        crate::panel::set_clips(self.clips.items.clone());
                    }
                }
            }
            crate::dock::WM_APP_DOCKKEY => crate::dock::hotkey(wp.0),
            crate::dock::WM_APP_DOCKSAVE => {
                self.cfg.dock_pins = crate::dock::PINS.lock().unwrap().clone();
                self.save_cfg();
            }
            crate::dockpop::WM_APP_DOCKCMD => match wp.0 {
                0 => {
                    let _ = self.quick_tx.send(crate::platform::QuickCmd::Refresh);
                }
                1 => {
                    let _ = self.quick_tx.send(crate::platform::QuickCmd::ToggleRadio(true));
                }
                2 => {
                    let _ = self.quick_tx.send(crate::platform::QuickCmd::ToggleRadio(false));
                }
                3 => {
                    let _ = self.media_tx.send(crate::media::MediaCmd::PlayPause);
                }
                4 => {
                    let _ = self.media_tx.send(crate::media::MediaCmd::Next);
                }
                5 => {
                    let _ = self.media_tx.send(crate::media::MediaCmd::Prev);
                }
                6 => {
                    let v = lp.0.clamp(0, 100) as u8;
                    let _ = self.quick_tx.send(crate::platform::QuickCmd::Brightness(v));
                    self.shared.quick.lock().unwrap().brightness = Some(v);
                }
                9 => {
                    let q = std::mem::take(&mut *crate::search::QUEUE.lock().unwrap());
                    for c in q {
                        self.run_command(&c);
                    }
                }
                _ => {
                    self.user_hidden = false;
                    self.apply_visibility();
                    self.set_tab(Tab::Device);
                    self.device_sub = lp.0.clamp(0, 6) as u8;
                    self.set_expanded(true);
                    self.pinned = true;
                }
            },
            crate::WM_APP_OPENTAB => match wp.0 {
                0 => {
                    self.user_hidden = false;
                    self.apply_visibility();
                    self.device_sub = 0;
                    self.set_tab(Tab::Device);
                    self.set_expanded(true);
                    self.pinned = true;
                }
                1 => {
                    self.user_hidden = false;
                    self.apply_visibility();
                    self.cfg.settings_sub = 2;
                    self.set_tab(Tab::Settings);
                    self.set_expanded(true);
                    self.pinned = true;
                    self.save_cfg();
                }
                4 => {
                    self.user_hidden = false;
                    self.apply_visibility();
                    self.set_tab(Tab::Notices);
                    self.set_expanded(true);
                    self.pinned = true;
                }
                2 => {
                    self.cfg.dock_hide_taskbar = false;
                    self.save_cfg();
                    self.sync_dock();
                }
                _ => {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).arg("--updated").spawn();
                    }
                    unsafe { PostQuitMessage(0) };
                }
            },
            crate::WM_APP_QUIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
        self.dirty = true;
    }

    pub fn page_shelf(&mut self, c: Rect) {
        let th = self.th;
        let n = self.shelf.paths.len();
        self.gfx.text(&format!("Raf · {n} dosya"), rect(c.left + 2.0, c.top, 200.0, 30.0), 15.0, 750, th.text(1.0), Align::Left);
        let mv = self.cfg.shelf_move as usize;
        if let Some(i) = self.segmented(rect(c.right - 330.0, c.top, 176.0, 30.0), &["Kopyala", "Taşı"], mv) {
            self.cfg.shelf_move = i == 1;
            self.save_cfg();
        }
        self.tip(rect(c.right - 330.0, c.top, 176.0, 30.0), "Dışarı sürükleyince dosya kopyalansın mı, taşınsın mı");
        if self.button_icon(rect(c.right - 146.0, c.top, 70.0, 30.0), Some('\u{E710}'), "Ekle", Btn::Normal) {
            let picked = pick_files();
            if !picked.is_empty() {
                self.shelf.add(picked);
            }
        }
        if n > 0 && self.button(rect(c.right - 70.0, c.top, 70.0, 30.0), "Temizle", Btn::Ghost) {
            self.shelf.clear();
            self.shelf_sel.clear();
        }
        let body = rect(c.left, c.top + 40.0, c.right - c.left, c.bottom - c.top - 40.0);

        if let Some(p) = self.drop_hover {
            let (keep, conv) = self.drop_zones();
            for (r, icon, title, sub) in [(keep, '\u{E7B8}', "Rafa koy", "Dosya yerinde kalır, Ada yalnızca yerini hatırlar"), (conv, '\u{E8AB}', "Dönüştür", "Bırak, sonra biçimi seç")] {
                let on = crate::gfx::contains(r, p);
                self.gfx.fill_rr(r, 20.0, if on { th.acc(0.28) } else { th.ov(0.07) });
                self.gfx.stroke_rr(inset(r, 1.0), 19.0, if on { th.acc(0.9) } else { th.ov(0.25) }, 2.0);
                let cy = (r.top + r.bottom) / 2.0;
                self.gfx.icon(icon, rect(r.left, cy - 60.0, r.right - r.left, 50.0), 34.0, if on { th.acc(1.0) } else { th.text(0.8) });
                self.gfx.text(title, rect(r.left, cy, r.right - r.left, 26.0), 16.0, 750, th.text(1.0), Align::Center);
                self.gfx.text_wrap(sub, rect(r.left + 20.0, cy + 28.0, r.right - r.left - 40.0, 40.0), 11.0, 500, th.muted(1.0), Align::Center);
            }
            return;
        }

        if n == 0 {
            self.empty_state(body, '\u{E7B8}', Tab::Shelf.colors(), "Raf boş", "Dosyaları adanın üstüne sürükle ya da Ekle'ye bas.");
            return;
        }
        let sel: Vec<String> = self.shelf_sel.iter().filter(|p| self.shelf.paths.contains(p)).cloned().collect();
        let conv_h = if sel.is_empty() { 0.0 } else { 74.0 };
        let lr = rect(body.left, body.top, body.right - body.left, body.bottom - body.top - conv_h);
        const RH: f32 = 46.0;
        let off = self.begin_scroll(SC_SHELF, lr);
        let mut y = lr.top - off;
        let paths = self.shelf.paths.clone();
        let mut remove: Option<String> = None;
        let mut toggle: Option<String> = None;
        for p in &paths {
            let rr = rect(lr.left, y, lr.right - lr.left - 8.0, RH);
            y += RH + 4.0;
            if rr.bottom < lr.top || rr.top > lr.bottom {
                continue;
            }
            let hov = self.mouse_in(rr);
            let chosen = sel.contains(p);
            self.gfx.fill_rr(rr, 12.0, if chosen { th.acc(0.16) } else { th.ov(if hov { 0.1 } else { 0.05 }) });
            let cb = rect(rr.left + 10.0, rr.top + 13.0, 20.0, 20.0);
            if chosen {
                self.gfx.fill_rr(cb, 6.0, th.acc(1.0));
                self.gfx.icon('\u{E73E}', cb, 10.0, th.on_acc());
            } else {
                self.gfx.stroke_rr(inset(cb, 1.0), 5.0, th.ov(if self.mouse_in(cb) { 0.6 } else { 0.3 }), 1.4);
            }
            self.hot(cb, 0, HotKind::Button);
            if self.take_click(cb) {
                toggle = Some(p.clone());
            }
            let k = kind_of(p);
            let path = std::path::Path::new(p);
            let is_dir = path.is_dir();
            let ic = if is_dir { '\u{E8B7}' } else { kind_icon(k) };
            self.icon_tile(rect(rr.left + 40.0, rr.top + 8.0, 30.0, 30.0), ic, Tab::Shelf.colors(), 1.0);
            let tx = rr.left + 80.0;
            let name_w = rr.right - tx - 110.0;
            self.gfx.text_raw(&file_name(p), rect(tx, rr.top + 5.0, name_w, 20.0), 12.5, 600, th.text(1.0), Align::Left);
            let size = if is_dir { "Klasör".to_string() } else { std::fs::metadata(p).map(|m| fmt_size(m.len())).unwrap_or_else(|_| "bulunamadı".into()) };
            let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            self.gfx.text(&format!("{size} · {dir}"), rect(tx, rr.top + 25.0, name_w, 16.0), 10.0, 400, th.muted(0.9), Align::Left);
            if hov {
                let b1 = rect(rr.right - 102.0, rr.top + 9.0, 28.0, 28.0);
                let b2 = rect(rr.right - 70.0, rr.top + 9.0, 28.0, 28.0);
                let b3 = rect(rr.right - 38.0, rr.top + 9.0, 28.0, 28.0);
                if self.icon_button(b1, '\u{E8E5}', Btn::Ghost) {
                    crate::platform::open(p);
                }
                self.tip(b1, "Aç");
                if self.icon_button(b2, '\u{E838}', Btn::Ghost) {
                    crate::platform::reveal(p);
                }
                self.tip(b2, "Klasörde göster");
                if self.icon_button(b3, '\u{E711}', Btn::Ghost) {
                    remove = Some(p.clone());
                }
                self.tip(b3, "Raftan kaldır (dosya silinmez)");
            }
            self.hot(rr, 0, HotKind::Button);
            if self.ui.down && self.ui.enabled {
                if let (Some(pr), Some(m)) = (self.ui.press, self.ui.mouse) {
                    if crate::gfx::contains(rr, pr) && !crate::gfx::contains(cb, pr) && ((m.0 - pr.0).abs() + (m.1 - pr.1).abs()) > 8.0 {
                        let list = if chosen && sel.len() > 1 { sel.clone() } else { vec![p.clone()] };
                        PENDING_DRAG.with(|d| *d.borrow_mut() = Some(list));
                        self.ui.press = None;
                    }
                }
            }
            if self.ui.dbl && self.take_click(rr) {
                crate::platform::open(p);
            }
        }
        self.end_scroll(SC_SHELF, lr, paths.len() as f32 * (RH + 4.0));
        if let Some(p) = toggle {
            if let Some(i) = self.shelf_sel.iter().position(|x| *x == p) {
                self.shelf_sel.remove(i);
            } else {
                self.shelf_sel.push(p);
            }
        }
        if let Some(p) = remove {
            self.shelf.remove(&p);
            self.shelf_sel.retain(|x| *x != p);
        }
        if !sel.is_empty() {
            let cr = rect(body.left, body.bottom - conv_h + 8.0, body.right - body.left, conv_h - 8.0);
            self.soft_card(cr);
            let kinds: Vec<Kind> = sel.iter().map(|p| kind_of(p)).collect();
            let same = kinds.iter().all(|k| *k == kinds[0]);
            let label = format!("{} dosya seçili · Dönüştür:", sel.len());
            self.gfx.text(&label, rect(cr.left + 14.0, cr.top + 6.0, 300.0, 20.0), 11.5, 650, th.muted(1.0), Align::Left);
            if self.button(rect(cr.right - 92.0, cr.top + 4.0, 80.0, 24.0), "Seçimi bırak", Btn::Ghost) {
                self.shelf_sel.clear();
            }
            let ty = cr.top + 30.0;
            if !same {
                self.gfx.text("Aynı türden dosyaları seç (ör. yalnızca resimler)", rect(cr.left + 14.0, ty, cr.right - cr.left - 28.0, 28.0), 12.0, 500, rgba(ORANGE, 1.0), Align::Left);
            } else {
                let ts = targets(kinds[0]);
                if ts.is_empty() {
                    self.gfx.text("Bu dosya türü dönüştürülemiyor", rect(cr.left + 14.0, ty, 300.0, 28.0), 12.0, 500, th.muted(1.0), Align::Left);
                }
                let mut x = cr.left + 14.0;
                for (lab, code) in ts {
                    let bw = self.gfx.measure(lab, 12.0, 600) + 26.0;
                    if self.button(rect(x, ty, bw, 28.0), lab, Btn::Normal) {
                        crate::convert::start(self.shared.clone(), sel.clone(), code);
                        self.flash("Dönüştürülüyor…", '\u{E8AB}');
                        self.shelf_sel.clear();
                    }
                    x += bw + 8.0;
                }
            }
        }
    }

    pub fn page_notices(&mut self, c: Rect) {
        let th = self.th;
        self.mark_notices_seen();
        let w = self.shared.winnotif.lock().unwrap().clone();
        let list: Vec<crate::winnotif::WinNote> = w.list.iter().filter(|n| !self.wn_hidden.contains(&n.id)).cloned().collect();
        self.gfx.text("Windows bildirimleri", rect(c.left + 2.0, c.top, 260.0, 30.0), 15.0, 750, th.text(1.0), Align::Left);
        if self.icon_button(rect(c.right - 150.0, c.top, 30.0, 30.0), '\u{E72C}', Btn::Ghost) {
            self.shared.winnotif_refresh.store(true, Ordering::Release);
        }
        self.tip(rect(c.right - 150.0, c.top, 30.0, 30.0), "Yenile");
        if !list.is_empty() && self.button(rect(c.right - 112.0, c.top, 112.0, 30.0), "Tümünü temizle", Btn::Normal) {
            self.wn_hidden.extend(list.iter().map(|n| n.id));
            self.wn_hidden.sort_unstable();
            self.wn_hidden.dedup();
            let keep: Vec<i64> = self.wn_hidden.iter().rev().take(400).copied().collect();
            self.wn_hidden = keep;
            crate::winnotif::save_hidden(&self.wn_hidden);
        }
        let lr = rect(c.left, c.top + 40.0, c.right - c.left, c.bottom - c.top - 40.0);
        if !self.cfg.win_notifs {
            self.empty_state(lr, '\u{EA8F}', Tab::Notices.colors(), "Kapalı", "Ayarlar > Genel'den Windows bildirimlerini aç.");
            return;
        }
        if let Some(e) = &w.error {
            self.empty_state(lr, '\u{E783}', Tab::Notices.colors(), "Okunamadı", e);
            return;
        }
        if list.is_empty() {
            let (t, s) = if w.loaded { ("Bildirim yok", "Yeni bildirimler burada görünür.") } else { ("Okunuyor…", "") };
            self.empty_state(lr, '\u{EA8F}', Tab::Notices.colors(), t, s);
            return;
        }
        const RH: f32 = 58.0;
        let off = self.begin_scroll(SC_NOTICES, lr);
        let mut y = lr.top - off;
        let mut hide: Option<i64> = None;
        for n in &list {
            let mut rr = rect(lr.left, y, lr.right - lr.left - 8.0, RH);
            y += RH + 6.0;
            if rr.bottom < lr.top || rr.top > lr.bottom {
                continue;
            }
            let mut swipe = 0.0;
            if self.ui.down && self.ui.enabled {
                if let (Some(pr), Some(m)) = (self.ui.press, self.ui.mouse) {
                    if crate::gfx::contains(rr, pr) && (m.0 - pr.0) > 6.0 {
                        swipe = m.0 - pr.0;
                        if swipe > 140.0 {
                            hide = Some(n.id);
                            self.ui.press = None;
                        }
                    }
                }
            }
            rr.left += swipe;
            rr.right += swipe;
            let hov = self.mouse_in(rr);
            let fade = (1.0 - swipe / 200.0).clamp(0.2, 1.0);
            self.gfx.fill_rr(rr, 14.0, th.ov(if hov { 0.1 } else { 0.055 } * fade));
            let letter: String = n.app.chars().take(1).collect::<String>().to_uppercase();
            let ir = rect(rr.left + 12.0, rr.top + 12.0, 34.0, 34.0);
            self.icon_tile(ir, '\u{EA8F}', Tab::Notices.colors(), fade);
            if !letter.is_empty() {
                self.gfx.fill_rr(ir, 10.0, rgba(crate::widgets::hex3(0xD8325A), fade));
                self.gfx.text(&letter, ir, 15.0, 750, rgba([1.0; 3], fade), Align::Center);
            }
            let tx = rr.left + 58.0;
            let tw = rr.right - tx - 44.0;
            let head = format!("{}  ·  {}", n.app, crate::pages::ago(n.time));
            self.gfx.text(&head, rect(tx, rr.top + 6.0, tw, 16.0), 10.0, 600, th.muted(fade), Align::Left);
            self.gfx.text_raw(&n.title, rect(tx, rr.top + 21.0, tw, 18.0), 12.5, 650, th.text(fade), Align::Left);
            if !n.body.is_empty() {
                self.gfx.text_raw(&n.body, rect(tx, rr.top + 38.0, tw, 16.0), 11.0, 400, th.text(0.75 * fade), Align::Left);
            }
            if hov {
                let xb = rect(rr.right - 38.0, rr.top + 15.0, 28.0, 28.0);
                if self.icon_button(xb, '\u{E711}', Btn::Ghost) {
                    hide = Some(n.id);
                }
                self.tip(xb, "Kapat");
            }
            self.hot(rr, 0, HotKind::Button);
            if swipe == 0.0 && self.take_click(rr) {
                crate::winnotif::open_app(&n.aumid);
            }
        }
        self.end_scroll(SC_NOTICES, lr, list.len() as f32 * (RH + 6.0));
        if let Some(id) = hide {
            self.wn_hidden.push(id);
            crate::winnotif::save_hidden(&self.wn_hidden);
        }
    }

    pub fn page_screen(&mut self, c: Rect) {
        let th = self.th;
        let u = self.shared.usage.lock().unwrap().clone();
        let days = if self.screen_week { 7 } else { 1 };
        let rows = u.rows(days);
        let total: u64 = rows.iter().map(|r| r.fg).sum();
        if let Some(i) = self.segmented(rect(c.left, c.top, 200.0, 30.0), &["Bugün", "Son 7 gün"], self.screen_week as usize) {
            self.screen_week = i == 1;
            self.reset_scroll(SC_SCREEN);
        }
        let confirm = CONFIRM_CLEAR.with(|c| c.borrow().map(|t| t.elapsed() < Duration::from_secs(4)).unwrap_or(false));
        let dr = rect(c.right - 120.0, c.top, 120.0, 30.0);
        if self.button_icon(dr, Some('\u{E74D}'), if confirm { "Emin misin?" } else { "Verileri sil" }, if confirm { Btn::Danger } else { Btn::Ghost }) {
            if confirm {
                self.shared.usage_clear.store(true, Ordering::Release);
                self.shared.usage.lock().unwrap().days.clear();
                CONFIRM_CLEAR.with(|c| *c.borrow_mut() = None);
            } else {
                CONFIRM_CLEAR.with(|c| *c.borrow_mut() = Some(Instant::now()));
            }
        }
        let avg = if self.screen_week { format!("  ·  günde ort. {}", crate::screentime::fmt_dur(total / 7)) } else { String::new() };
        self.gfx.text(&crate::screentime::fmt_dur(total), rect(c.left + 2.0, c.top + 40.0, 260.0, 34.0), 26.0, 750, th.text(1.0), Align::Left);
        self.gfx.text(&format!("ekran başında{avg}"), rect(c.left + 4.0, c.top + 74.0, 400.0, 16.0), 11.0, 500, th.muted(1.0), Align::Left);
        let wk = u.week();
        let maxd = wk.iter().map(|d| d.1).max().unwrap_or(1).max(1);
        let gr = rect(c.right - 280.0, c.top + 40.0, 280.0, 56.0);
        let bw = (gr.right - gr.left - 6.0 * 8.0) / 7.0;
        for (i, (d, s)) in wk.iter().enumerate() {
            let x = gr.left + i as f32 * (bw + 8.0);
            let bh = ((*s as f32 / maxd as f32) * 38.0).max(3.0);
            let today = i == 6;
            self.gfx.fill_rr(rect(x, gr.top + 40.0 - bh, bw, bh), 4.0, if today { th.acc(1.0) } else { th.ov(0.25) });
            let g = crate::ui::GUNLER[chrono::Datelike::weekday(d).num_days_from_monday() as usize];
            self.gfx.text(g, rect(x - 4.0, gr.top + 42.0, bw + 8.0, 14.0), 9.0, 600, th.muted(if today { 1.0 } else { 0.7 }), Align::Center);
        }
        let lr = rect(c.left, c.top + 104.0, c.right - c.left, c.bottom - c.top - 104.0);
        if rows.is_empty() {
            self.empty_state(lr, '\u{E823}', Tab::Screen.colors(), "Henüz veri yok", "Ada çalıştıkça uygulama süreleri burada birikir.");
            return;
        }
        let maxa = rows.first().map(|r| r.fg.max(r.bg)).unwrap_or(1).max(1);
        const RH: f32 = 42.0;
        let mut new_icons = 0;
        let off = self.begin_scroll(SC_SCREEN, lr);
        let mut y = lr.top - off;
        for r in &rows {
            let rr = rect(lr.left, y, lr.right - lr.left - 8.0, RH);
            y += RH + 4.0;
            if rr.bottom < lr.top || rr.top > lr.bottom {
                continue;
            }
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            let ir = rect(rr.left + 10.0, rr.top + 7.0, 28.0, 28.0);
            let ck = format!("exeicon:{}", r.key);
            if !self.img_cache.contains_key(&ck) && new_icons < 4 {
                if let Some(path) = u.paths.get(&r.key) {
                    new_icons += 1;
                    let bmp = crate::dock::exe_icon_px(path, 32).and_then(|px| self.gfx.make_bitmap(32, 32, &px)).map(|b| (b, 32, 32));
                    self.img_cache.insert(ck.clone(), bmp);
                }
            }
            match self.img_cache.get(&ck).cloned().flatten() {
                Some((b, _, _)) => self.gfx.image_rr(&b, ir, 6.0),
                None => {
                    let letter: String = r.name.chars().take(1).collect::<String>().to_uppercase();
                    self.gfx.fill_rr(ir, 8.0, rgba(crate::widgets::hex3(0x16A37A), 0.9));
                    self.gfx.text(&letter, ir, 13.0, 750, rgba([1.0; 3], 1.0), Align::Center);
                }
            }
            let tx = rr.left + 48.0;
            self.gfx.text_raw(&r.name, rect(tx, rr.top + 3.0, 200.0, 20.0), 12.5, 600, th.text(1.0), Align::Left);
            let bar = rect(tx, rr.top + 27.0, rr.right - tx - 190.0, 6.0);
            self.gfx.fill_rr(bar, 3.0, th.ov(0.1));
            if r.fg > 0 {
                self.gfx.fill_rr(Rect { right: bar.left + (bar.right - bar.left) * (r.fg as f32 / maxa as f32).max(0.02), ..bar }, 3.0, th.acc(1.0));
            }
            self.gfx.text(&crate::screentime::fmt_dur(r.fg), rect(rr.right - 180.0, rr.top + 3.0, 170.0, 20.0), 12.0, 650, th.text(0.95), Align::Right);
            if r.bg > 0 {
                self.gfx.text(&format!("+ {} arka planda", crate::screentime::fmt_dur(r.bg)), rect(rr.right - 180.0, rr.top + 21.0, 170.0, 16.0), 10.0, 500, th.muted(1.0), Align::Right);
            }
        }
        self.end_scroll(SC_SCREEN, lr, rows.len() as f32 * (RH + 4.0));
    }

    pub fn page_walls(&mut self, c: Rect) {
        let th = self.th;
        let w = self.shared.walls.lock().unwrap().clone();
        let mut x = c.left;
        for (i, (name, _)) in crate::wallpaper::CATS.iter().enumerate() {
            let bw = self.gfx.measure(name, 12.0, 600) + 24.0;
            if self.button(rect(x, c.top, bw, 30.0), name, Btn::Chip(i == w.cat)) && (i != w.cat || w.items.is_empty()) {
                self.cfg.wall_cat = i as u8;
                self.save_cfg();
                crate::wallpaper::load(self.shared.clone(), i, 0);
                self.reset_scroll(SC_WALLS);
            }
            x += bw + 6.0;
        }
        if self.icon_button(rect(c.right - 30.0, c.top, 30.0, 30.0), '\u{E72C}', Btn::Ghost) {
            crate::wallpaper::load(self.shared.clone(), w.cat, (crate::stores::now_ts() % 997) as u32);
        }
        self.tip(rect(c.right - 30.0, c.top, 30.0, 30.0), "Başka resimler");
        let dr = rect(c.left, c.top + 38.0, c.right - c.left, 36.0);
        let lab = format!("Her gün yeni duvar kağıdı ({})", crate::wallpaper::CATS[(self.cfg.wall_cat as usize) % 8].0);
        if self.toggle_row(dr, &lab, "", self.cfg.wall_daily) {
            self.cfg.wall_daily = !self.cfg.wall_daily;
            if self.cfg.wall_daily {
                self.cfg.wall_day.clear();
            }
            self.save_cfg();
        }
        let lr = rect(c.left, c.top + 84.0, c.right - c.left, c.bottom - c.top - 84.0);
        if let Some(e) = &w.error {
            self.empty_state(lr, '\u{E783}', Tab::Walls.colors(), "Yüklenemedi", e);
            return;
        }
        if w.items.is_empty() {
            self.empty_state(lr, '\u{EB9F}', Tab::Walls.colors(), if w.loading { "Yükleniyor…" } else { "Bir kategori seç" }, "");
            return;
        }
        let cols = 3usize;
        let gap = 10.0;
        let tw = (lr.right - lr.left - 8.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        let th_ = tw * 9.0 / 16.0;
        let off = self.begin_scroll(SC_WALLS, lr);
        let mut apply: Option<crate::wallpaper::WallItem> = None;
        for (i, it) in w.items.iter().enumerate() {
            let r = rect(lr.left + (i % cols) as f32 * (tw + gap), lr.top - off + (i / cols) as f32 * (th_ + gap), tw, th_);
            if r.bottom < lr.top || r.top > lr.bottom {
                continue;
            }
            let hov = self.mouse_in(r);
            match it.thumb.as_ref().and_then(|p| self.thumb(p, 360)) {
                Some((b, iw, ih)) => self.gfx.image_cover(&b, iw, ih, r, 12.0),
                None => {
                    self.gfx.fill_rr(r, 12.0, th.ov(0.08));
                    self.gfx.icon('\u{EB9F}', r, 20.0, th.muted(0.6));
                }
            }
            if w.applying.as_deref() == Some(it.id.as_str()) {
                self.gfx.fill_rr(r, 12.0, rgba([0.0; 3], 0.55));
                self.gfx.text("Uygulanıyor…", r, 12.0, 650, rgba([1.0; 3], 1.0), Align::Center);
                self.set_continuous();
            } else if hov {
                self.gfx.stroke_rr(inset(r, 1.0), 12.0, th.acc(1.0), 2.0);
                let br = rect(r.left + 8.0, r.bottom - 34.0, r.right - r.left - 16.0, 26.0);
                self.gfx.fill_rr(br, 13.0, rgba([0.0; 3], 0.6));
                self.gfx.text("Duvar kağıdı yap", br, 11.5, 650, rgba([1.0; 3], 1.0), Align::Center);
            }
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) && w.applying.is_none() {
                apply = Some(it.clone());
            }
        }
        let rows = w.items.len().div_ceil(cols);
        self.end_scroll(SC_WALLS, lr, rows as f32 * (th_ + gap));
        if let Some(it) = apply {
            crate::wallpaper::apply(self.shared.clone(), it, false);
        }
    }

    fn sub_header(&mut self, c: Rect, title: &str) -> bool {
        let th = self.th;
        let back = self.button_icon(rect(c.left, c.top, 84.0, 30.0), Some('\u{E72B}'), "Geri", Btn::Ghost);
        self.gfx.text(title, rect(c.left + 96.0, c.top, 300.0, 30.0), 15.0, 750, th.text(1.0), Align::Left);
        if back {
            self.device_sub = 0;
            self.reset_scroll(SC_DEVSUB);
        }
        back
    }

    pub fn page_device_sub(&mut self, c: Rect) {
        let titles = ["", "Wi-Fi ağları", "Bluetooth cihazları", "Erişilebilirlik", "Ekran yansıtma", "Sürücüler", "Temizlik"];
        let sub = (self.device_sub as usize).min(6);
        if self.sub_header(c, titles[sub]) {
            return;
        }
        let body = rect(c.left, c.top + 42.0, c.right - c.left, c.bottom - c.top - 42.0);
        match sub {
            1 => self.sub_wifi(c, body),
            2 => self.sub_bt(c, body),
            3 => self.sub_a11y(body),
            4 => self.sub_cast(body),
            6 => self.sub_clean(body),
            _ => {
                if self.button_icon(rect(c.right - 110.0, c.top, 110.0, 30.0), Some('\u{EA99}'), "Temizlik", Btn::Ghost) {
                    self.device_sub = 6;
                }
                self.sub_drives(body)
            }
        }
    }

    fn sub_wifi(&mut self, c: Rect, body: Rect) {
        let th = self.th;
        let q = self.shared.quick.lock().unwrap().clone();
        let tr = rect(c.right - 150.0, c.top, 150.0, 30.0);
        let on = q.wifi.unwrap_or(false);
        if self.toggle_row(tr, "Wi-Fi", "", on) {
            let _ = self.quick_tx.send(crate::platform::QuickCmd::ToggleRadio(true));
        }
        if q.wifi.is_none() {
            self.empty_state(body, '\u{E701}', (0x6AAEFF, 0x2D62EA), "Wi-Fi donanımı yok", "Bu bilgisayarda kablosuz bağdaştırıcı bulunamadı.");
            return;
        }
        if !on {
            self.empty_state(body, '\u{E701}', (0x6AAEFF, 0x2D62EA), "Wi-Fi kapalı", "Açmak için sağ üstteki anahtarı kullan.");
            return;
        }
        if self.nets.0.map(|t| t.elapsed() > Duration::from_secs(6)).unwrap_or(true) {
            if self.nets.0.is_none() {
                crate::quick2::scan();
            }
            self.nets = (Some(Instant::now()), crate::quick2::networks());
        }
        let nets = self.nets.1.clone();
        let lr = rect(body.left, body.top, body.right - body.left, body.bottom - body.top - 40.0);
        const RH: f32 = 42.0;
        let off = self.begin_scroll(SC_DEVSUB, lr);
        let mut y = lr.top - off;
        for n in &nets {
            let rr = rect(lr.left, y, lr.right - lr.left - 8.0, RH);
            y += RH + 4.0;
            if rr.bottom < lr.top || rr.top > lr.bottom {
                continue;
            }
            let hov = self.mouse_in(rr);
            self.gfx.fill_rr(rr, 12.0, if n.connected { th.acc(0.16) } else { th.ov(if hov { 0.1 } else { 0.05 }) });
            let a = 0.35 + 0.65 * (n.signal as f32 / 100.0);
            self.gfx.icon('\u{E701}', rect(rr.left + 10.0, rr.top, 24.0, RH), 15.0, th.text(a));
            self.gfx.text_raw(&n.ssid, rect(rr.left + 44.0, rr.top, 260.0, RH), 12.5, 600, th.text(1.0), Align::Left);
            let mut info = format!("%{}", n.signal);
            if n.secure {
                info.push_str(" · güvenli");
            }
            if !n.profile.is_empty() && !n.connected {
                info.push_str(" · kayıtlı");
            }
            self.gfx.text(&info, rect(rr.left + 300.0, rr.top, 150.0, RH), 10.5, 500, th.muted(1.0), Align::Left);
            let br = rect(rr.right - 110.0, rr.top + 7.0, 100.0, 28.0);
            if n.connected {
                if self.button(br, "Bağlantıyı kes", Btn::Ghost) {
                    crate::quick2::disconnect();
                    self.nets.0 = Some(Instant::now() - Duration::from_secs(4));
                }
            } else if hov && self.button(br, "Bağlan", Btn::Accent) {
                if !crate::quick2::connect(n) && !n.profile.is_empty() {
                    self.notify_user("Wi-Fi", "Bağlanılamadı", '\u{E701}');
                }
                self.nets.0 = Some(Instant::now() - Duration::from_secs(3));
            }
        }
        self.end_scroll(SC_DEVSUB, lr, nets.len() as f32 * (RH + 4.0));
        if nets.is_empty() {
            self.gfx.text("Ağ aranıyor…", lr, 12.0, 500, th.muted(1.0), Align::Center);
        }
        let bw = (body.right - body.left - 8.0) / 2.0;
        if self.button_icon(rect(body.left, body.bottom - 32.0, bw, 32.0), Some('\u{E72C}'), "Yeniden tara", Btn::Normal) {
            crate::quick2::scan();
            self.nets.0 = Some(Instant::now() - Duration::from_secs(4));
        }
        if self.button_icon(rect(body.left + bw + 8.0, body.bottom - 32.0, bw, 32.0), Some('\u{E713}'), "Ağ ayarları", Btn::Normal) {
            crate::platform::open("ms-settings:network-wifi");
        }
    }

    fn sub_bt(&mut self, c: Rect, body: Rect) {
        let th = self.th;
        let q = self.shared.quick.lock().unwrap().clone();
        let tr = rect(c.right - 170.0, c.top, 170.0, 30.0);
        if self.toggle_row(tr, "Bluetooth", "", q.bt.unwrap_or(false)) {
            let _ = self.quick_tx.send(crate::platform::QuickCmd::ToggleRadio(false));
        }
        let lr = rect(body.left, body.top, body.right - body.left, body.bottom - body.top - 40.0);
        if q.bt.is_none() {
            self.empty_state(lr, '\u{E702}', (0x4CC9FF, 0x0A86CC), "Bluetooth yok", "Bu bilgisayarda Bluetooth bulunamadı.");
        } else if q.bt_devices.is_empty() {
            self.empty_state(lr, '\u{E702}', (0x4CC9FF, 0x0A86CC), "Eşlenmiş cihaz yok", "Aşağıdan cihaz ekleyebilirsin.");
        } else {
            let mut devs = q.bt_devices;
            devs.sort_by_key(|a| std::cmp::Reverse(a.connected));
            const RH: f32 = 46.0;
            let off = self.begin_scroll(SC_DEVSUB, lr);
            let mut y = lr.top - off;
            for d in &devs {
                let rr = rect(lr.left, y, lr.right - lr.left - 8.0, RH);
                y += RH + 4.0;
                self.gfx.fill_rr(rr, 12.0, if d.connected { th.acc(0.14) } else { th.ov(0.05) });
                self.icon_tile(rect(rr.left + 10.0, rr.top + 8.0, 30.0, 30.0), '\u{E702}', (0x4CC9FF, 0x0A86CC), if d.connected { 1.0 } else { 0.5 });
                self.gfx.text_raw(&d.name, rect(rr.left + 52.0, rr.top + 5.0, 300.0, 20.0), 12.5, 600, th.text(1.0), Align::Left);
                let st = if d.connected { "Bağlı" } else { "Eşlendi, bağlı değil" };
                self.gfx.text(st, rect(rr.left + 52.0, rr.top + 24.0, 300.0, 16.0), 10.5, 500, th.muted(1.0), Align::Left);
                if let Some(b) = d.battery {
                    let col = if b <= 20 { RED } else if b <= 40 { ORANGE } else { GREEN };
                    self.gfx.text(&format!("%{b}"), rect(rr.right - 70.0, rr.top, 60.0, RH), 12.0, 700, rgba(col, 1.0), Align::Right);
                }
            }
            self.end_scroll(SC_DEVSUB, lr, devs.len() as f32 * (RH + 4.0));
        }
        let bw = (body.right - body.left - 8.0) / 2.0;
        if self.button_icon(rect(body.left, body.bottom - 32.0, bw, 32.0), Some('\u{E710}'), "Cihaz ekle", Btn::Normal) {
            crate::platform::open("ms-settings:bluetooth");
        }
        if self.button_icon(rect(body.left + bw + 8.0, body.bottom - 32.0, bw, 32.0), Some('\u{E72C}'), "Yenile", Btn::Normal) {
            let _ = self.quick_tx.send(crate::platform::QuickCmd::Refresh);
        }
    }

    fn sub_a11y(&mut self, body: Rect) {
        let th = self.th;
        let st = A11Y.with(|a| {
            let mut a = a.borrow_mut();
            if a.0.map(|t| t.elapsed() > Duration::from_millis(1500)).unwrap_or(true) {
                a.0 = Some(Instant::now());
                for i in 0..7 {
                    a.1[i] = crate::quick2::a11y_state(i);
                }
            }
            a.1
        });
        let cols = 4usize;
        let gap = 10.0;
        let tw = (body.right - body.left - gap * (cols as f32 - 1.0)) / cols as f32;
        for (i, (name, icon)) in crate::quick2::A11Y.iter().enumerate() {
            let r = rect(body.left + (i % cols) as f32 * (tw + gap), body.top + (i / cols) as f32 * 86.0, tw, 76.0);
            let on = st[i];
            let hov = self.mouse_in(r);
            if on {
                self.gfx.fill_rr_grad(r, 16.0, th.acc(0.32), th.acc(0.18));
                self.gfx.stroke_rr(inset(r, 0.5), 16.0, th.acc(0.6), 1.0);
            } else {
                self.gfx.fill_rr(r, 16.0, th.ov(if hov { 0.1 } else { 0.05 }));
            }
            self.icon_tile(rect(r.left + tw / 2.0 - 15.0, r.top + 10.0, 30.0, 30.0), *icon, (0x9FB0C8, 0x4A5A72), if on || hov { 1.0 } else { 0.6 });
            self.gfx.text(name, rect(r.left + 4.0, r.top + 46.0, tw - 8.0, 20.0), 11.0, 600, th.text(0.92), Align::Center);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) {
                crate::quick2::a11y_toggle(i);
                A11Y.with(|a| a.borrow_mut().0 = Some(Instant::now() - Duration::from_millis(1100)));
            }
        }
        if self.button_icon(rect(body.left, body.bottom - 32.0, 220.0, 32.0), Some('\u{E776}'), "Tüm erişilebilirlik ayarları", Btn::Normal) {
            crate::platform::open("ms-settings:easeofaccess");
        }
    }

    fn sub_cast(&mut self, body: Rect) {
        let th = self.th;
        let modes = [("Yalnızca bu ekran", '\u{E7F4}', 0u32), ("Çoğalt", '\u{E8A9}', 1), ("Genişlet", '\u{E740}', 2), ("Yalnızca ikinci ekran", '\u{E7F4}', 3)];
        self.section(body.left, body.top, body.right - body.left, "EKRAN DÜZENİ");
        let gap = 10.0;
        let tw = (body.right - body.left - 3.0 * gap) / 4.0;
        for (i, (name, icon, m)) in modes.iter().enumerate() {
            let r = rect(body.left + i as f32 * (tw + gap), body.top + 24.0, tw, 80.0);
            let hov = self.mouse_in(r);
            self.gfx.fill_rr(r, 16.0, th.ov(if hov { 0.1 } else { 0.05 }));
            self.icon_tile(rect(r.left + tw / 2.0 - 15.0, r.top + 12.0, 30.0, 30.0), *icon, (0x7FB2FF, 0x5B5CE8), 1.0);
            self.gfx.text(name, rect(r.left + 4.0, r.top + 50.0, tw - 8.0, 20.0), 11.0, 600, th.text(0.92), Align::Center);
            self.hot(r, 0, HotKind::Button);
            if self.take_click(r) && !set_topology(*m) {
                self.notify_user("Ekran", "Bu düzen uygulanamadı (ikinci ekran bağlı mı?)", '\u{E7F4}');
            }
        }
        let y = body.top + 120.0;
        self.section(body.left, y, body.right - body.left, "KABLOSUZ");
        let bw = (body.right - body.left - 10.0) / 2.0;
        if self.button_icon(rect(body.left, y + 24.0, bw, 40.0), Some('\u{EC15}'), "Kablosuz ekrana bağlan", Btn::Normal) {
            crate::quick2::cast_menu();
        }
        if self.button_icon(rect(body.left + bw + 10.0, y + 24.0, bw, 40.0), Some('\u{E7F4}'), "Yansıtma menüsü (Win+P)", Btn::Normal) {
            crate::quick2::project_menu();
        }
        if self.button_icon(rect(body.left, y + 74.0, bw, 36.0), Some('\u{E713}'), "Ekran ayarları", Btn::Ghost) {
            crate::platform::open("ms-settings:display");
        }
    }

    fn sub_clean(&mut self, body: Rect) {
        let th = self.th;
        let st = crate::clean::state();
        if !st.scanned && !st.busy {
            crate::clean::scan();
        }
        let w = body.right - body.left;
        let foot = body.bottom - 40.0;
        let list = rect(body.left, body.top, w, foot - body.top - 6.0);
        let off = self.begin_scroll(SC_DEVSUB, list);
        const RH: f32 = 46.0;
        for (i, (name, note)) in crate::clean::GROUPS.iter().enumerate() {
            let r = rect(list.left, list.top + i as f32 * (RH + 6.0) - off, w - 8.0, RH);
            let label = format!("{}  ·  {}", crate::i18n::tr(name), if st.scanned { fmt_size(st.sizes[i]) } else { "…".into() });
            if self.toggle_row(r, &label, note, self.clean_pick[i]) {
                self.clean_pick[i] = !self.clean_pick[i];
                self.clean_armed = None;
            }
        }
        self.end_scroll(SC_DEVSUB, list, crate::clean::GROUPS.len() as f32 * (RH + 6.0));
        let total: u64 = st.sizes.iter().zip(self.clean_pick).filter(|x| x.1).map(|x| x.0).sum();
        let status = match (st.busy, st.freed) {
            (true, _) => "Hesaplanıyor…".to_string(),
            (_, Some(f)) => format!("{} {}", fmt_size(f), crate::i18n::tr("boşaltıldı")),
            _ => String::new(),
        };
        self.gfx.text(&status, rect(body.left + 4.0, foot, w - 230.0, 34.0), 12.0, 600, th.muted(1.0), Align::Left);
        let armed = self.clean_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
        let label = if armed { "Emin misin? Tekrar bas".to_string() } else { format!("{} · {}", crate::i18n::tr("Temizle"), fmt_size(total)) };
        if !st.busy && total > 0 && self.button(rect(body.right - 216.0, foot, 208.0, 34.0), &label, if armed { Btn::Accent } else { Btn::Normal }) {
            if armed {
                self.clean_armed = None;
                crate::clean::run(self.clean_pick);
            } else {
                self.clean_armed = Some(Instant::now());
            }
        }
    }

    fn sub_drives(&mut self, body: Rect) {
        let th = self.th;
        if self.drives.0.map(|t| t.elapsed() > Duration::from_secs(5)).unwrap_or(true) {
            self.drives = (Some(Instant::now()), crate::quick2::drives());
        }
        let ds = self.drives.1.clone();
        const RH: f32 = 52.0;
        let off = self.begin_scroll(SC_DEVSUB, body);
        let mut y = body.top - off;
        for d in &ds {
            let rr = rect(body.left, y, body.right - body.left - 8.0, RH);
            y += RH + 6.0;
            let hov = self.mouse_in(rr);
            self.gfx.fill_rr(rr, 14.0, th.ov(if hov { 0.1 } else { 0.05 }));
            self.icon_tile(rect(rr.left + 12.0, rr.top + 11.0, 30.0, 30.0), if d.removable { '\u{E88E}' } else { '\u{EDA2}' }, (0x9FB0C8, 0x4A5A72), 1.0);
            self.gfx.text(&format!("{} ({})", d.label, d.root.trim_end_matches('\\')), rect(rr.left + 54.0, rr.top + 6.0, 300.0, 20.0), 12.5, 650, th.text(1.0), Align::Left);
            let used = if d.total > 0.0 { 1.0 - d.free / d.total } else { 0.0 };
            let col = if used > 0.9 { RED } else if used > 0.75 { ORANGE } else { th.accent };
            self.bar_col(rect(rr.left + 54.0, rr.top + 33.0, rr.right - rr.left - 230.0, 6.0), used as f32, col);
            self.gfx.text(&format!("{:.0} GB boş / {:.0} GB", d.free, d.total), rect(rr.right - 170.0, rr.top, 160.0, RH), 11.5, 600, th.muted(1.0), Align::Right);
            self.hot(rr, 0, HotKind::Button);
            if self.take_click(rr) {
                crate::platform::open(&d.root);
            }
            self.tip(rr, "Dosya Gezgini'nde aç");
        }
        self.end_scroll(SC_DEVSUB, body, ds.len() as f32 * (RH + 6.0));
    }

    pub fn set_dock(&mut self, r: Rect) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = r.top;
        let before = (self.cfg.dock_on, self.cfg.dock_pos, self.cfg.dock_float, self.cfg.dock_autohide, self.cfg.dock_hide_taskbar, self.cfg.dock_clock, self.cfg.dock_opacity, self.cfg.dock_size, self.cfg.dock_wheel, self.cfg.dock_follow);
        self.gfx.text_wrap(
            "Dock, Windows görev çubuğunun yerine geçer: sabitlenmiş ve açık uygulamalar, canlı önizleme, Win+1…9. Ada kapanırsa ya da çökerse görev çubuğu geri gelir.",
            rect(r.left + 2.0, y, w - 4.0, 40.0),
            11.5,
            500,
            th.muted(1.0),
            Align::Left,
        );
        y += 48.0;
        y += self.toggles(r, y, &[("Dock'u aç", "Ekran kenarında sabitlenmiş ve açık uygulamaları gösteren çubuk açar.", |c| &mut c.dock_on)]);
        if self.cfg.dock_on {
            y += 6.0;
            self.section(r.left, y, w, "KONUM");
            y += 24.0;
            if let Some(i) = self.segmented(rect(r.left, y, w, 32.0), &["Alt", "Üst", "Sol", "Sağ"], self.cfg.dock_pos as usize) {
                self.cfg.dock_pos = i as u8;
            }
            y += 42.0;
            self.section(r.left, y, w, "BİÇİM");
            y += 24.0;
            if let Some(i) = self.segmented(rect(r.left, y, w, 32.0), &["Kenara asılı", "Yüzen"], self.cfg.dock_float as usize) {
                self.cfg.dock_float = i == 1;
            }
            y += 42.0;
            self.section(r.left, y, w, "OTOMATİK GİZLEN");
            y += 24.0;
            if let Some(i) = self.segmented(rect(r.left, y, w, 32.0), &["Asla", "Pencere büyüyünce", "Her zaman"], self.cfg.dock_autohide as usize) {
                self.cfg.dock_autohide = i as u8;
            }
            y += 44.0;
            let rr = rect(r.left, y, w, 40.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            self.gfx.text("Saydamlık", rect(rr.left + 14.0, y, 120.0, 40.0), 12.0, 550, th.text(0.92), Align::Left);
            let op = self.cfg.dock_opacity.clamp(5, 100);
            self.gfx.text(&format!("%{}", 100 - op), rect(rr.right - 60.0, y, 48.0, 40.0), 12.0, 650, th.text(1.0), Align::Right);
            if let Some(nv) = self.slider(S_DOCKALPHA, rect(rr.left + 130.0, y + 10.0, w - 200.0, 20.0), (100 - op) as f32 / 95.0) {
                self.cfg.dock_opacity = (100.0 - nv * 95.0).round().clamp(5.0, 100.0) as u8;
            }
            y += 50.0;
            let rr = rect(r.left, y, w, 40.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            self.gfx.text("Boyut", rect(rr.left + 14.0, y, 120.0, 40.0), 12.0, 550, th.text(0.92), Align::Left);
            let sz = self.cfg.dock_size.clamp(55, 130);
            self.gfx.text(&format!("%{sz}"), rect(rr.right - 60.0, y, 48.0, 40.0), 12.0, 650, th.text(1.0), Align::Right);
            if let Some(nv) = self.slider(S_DOCKSIZE, rect(rr.left + 130.0, y + 10.0, w - 200.0, 20.0), (sz as f32 - 55.0) / 75.0) {
                self.cfg.dock_size = ((55.0 + nv * 75.0) / 5.0).round() as u8 * 5;
            }
            y += 50.0;
            y += self.toggles(
                r,
                y,
                &[
                    ("Windows görev çubuğunu gizle", "Dock açıkken Windows görev çubuğunu gizler; Ada kapanınca geri gelir.", |c| &mut c.dock_hide_taskbar),
                    ("Saat ve durum", "Sağ altta saat, ağ, ses, pil ve bildirim simgelerini gösterir.", |c| &mut c.dock_clock),
                    ("Tekerlekle uygulama sesi", "Dock'ta bir simgenin üstünde tekerleği çevirince yalnız o uygulamanın sesi değişir.", |c| &mut c.dock_wheel),
                    ("Dock fareyi izlesin", "Birden fazla monitörde dock, imlecin olduğu ekrana geçer.", |c| &mut c.dock_follow),
                ],
            );
            y += 6.0;
            self.gfx.text_wrap(
                "İpucu: uygulamayı sabitlemek için dock'ta sağ tıkla. Bir dosyayı uygulamanın üstüne bırakırsan onunla açılır; .exe ya da kısayolu boşluğa bırakırsan sabitlenir.",
                rect(r.left + 2.0, y, w - 4.0, 40.0),
                11.0,
                500,
                th.muted(0.9),
                Align::Left,
            );
            y += 46.0;
        }
        let after = (self.cfg.dock_on, self.cfg.dock_pos, self.cfg.dock_float, self.cfg.dock_autohide, self.cfg.dock_hide_taskbar, self.cfg.dock_clock, self.cfg.dock_opacity, self.cfg.dock_size, self.cfg.dock_wheel, self.cfg.dock_follow);
        if before != after {
            self.save_cfg();
            self.sync_dock();
        }
        y += self.set_fences(r, y);
        y - r.top
    }

    fn set_fences(&mut self, r: Rect, top: f32) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let mut y = top + 10.0;
        let before = (self.cfg.fences_on, self.cfg.fences_hide_icons, self.cfg.fences_opacity);
        self.section(r.left, y, w, "MASAÜSTÜ KUTULARI");
        y += 24.0;
        self.gfx.text_wrap(
            "Masaüstündeki dosyaları taşınabilir kutularda toplar. Kutuyu başlığından sürükle, kenarından boyutlandır; başlığa tek tıklayınca katlanır. Kutuya atanmamış her şey \"Masaüstü\" kutusunda kalır.",
            rect(r.left + 2.0, y, w - 4.0, 54.0),
            11.5,
            500,
            th.muted(1.0),
            Align::Left,
        );
        y += 60.0;
        y += self.toggles(r, y, &[("Masaüstü kutularını aç", "Masaüstü dosyalarını taşınabilir ve katlanabilir kutularda toplar.", |c| &mut c.fences_on)]);
        if self.cfg.fences_on {
            y += self.toggles(r, y, &[("Windows masaüstü simgelerini gizle", "Asıl masaüstü simgelerini gizleyip yalnızca kutuları gösterir.", |c| &mut c.fences_hide_icons)]);
            y += 4.0;
            let rr = rect(r.left, y, w, 40.0);
            self.gfx.fill_rr(rr, 12.0, th.ov(0.05));
            self.gfx.text("Saydamlık", rect(rr.left + 14.0, y, 120.0, 40.0), 12.0, 550, th.text(0.92), Align::Left);
            let op = self.cfg.fences_opacity.clamp(10, 100);
            self.gfx.text(&format!("%{}", 100 - op), rect(rr.right - 60.0, y, 48.0, 40.0), 12.0, 650, th.text(1.0), Align::Right);
            if let Some(nv) = self.slider(S_FENCEALPHA, rect(rr.left + 130.0, y + 10.0, w - 200.0, 20.0), (100 - op) as f32 / 90.0) {
                self.cfg.fences_opacity = (100.0 - nv * 90.0).round().clamp(10.0, 100.0) as u8;
            }
            y += 48.0;
            {
                use crate::theme::{SWATCHES, SWATCH_NAMES};
                let before_c = self.cfg.fences_color;
                self.gfx.text("Renk", rect(r.left + 2.0, y, 120.0, 20.0), 12.0, 550, th.text(0.92), Align::Left);
                y += 24.0;
                let cols_sw = 13usize;
                let step = ((w - 2.0) / cols_sw as f32).min(33.5);
                let row_h = 34.0;
                let auto = rect(r.left, y, 28.0, 28.0);
                self.gfx.fill_rr_grad(auto, 14.0, rgba(th.accent, 1.0), rgba(th.glass, 1.0));
                self.gfx.icon('\u{E790}', auto, 11.5, th.text(0.9));
                if self.cfg.fences_color.is_none() {
                    self.gfx.ring(auto.left + 14.0, auto.top + 14.0, 15.5, th.text(1.0), 2.0);
                }
                self.tip(auto, "Otomatik: ada ve dock ile aynı renk");
                self.hot(auto, 0, crate::widgets::HotKind::Button);
                if self.take_click(auto) {
                    self.cfg.fences_color = None;
                }
                for (i, sw) in SWATCHES.iter().enumerate() {
                    let slot = i + 1;
                    let cx = r.left + (slot % cols_sw) as f32 * step;
                    let cy = y + (slot / cols_sw) as f32 * row_h;
                    let rr = rect(cx, cy, 28.0, 28.0);
                    let sel = self.cfg.fences_color == Some(i as u8);
                    let big = self.mouse_in(rr) || sel;
                    let rad = if big { 12.0 } else { 10.5 };
                    self.gfx.circle(cx + 14.0, cy + 14.0, rad, rgba(*sw, 1.0));
                    self.gfx.ring(cx + 14.0, cy + 14.0, rad, th.ov(0.26), 1.0);
                    if sel {
                        self.gfx.ring(cx + 14.0, cy + 14.0, 15.0, th.text(1.0), 2.0);
                    }
                    self.tip(rr, SWATCH_NAMES[i]);
                    self.hot(rr, 0, crate::widgets::HotKind::Button);
                    if self.take_click(rr) {
                        self.cfg.fences_color = Some(i as u8);
                    }
                }
                if before_c != self.cfg.fences_color {
                    self.save_cfg();
                    self.sync_fences();
                }
                let rows_sw = (SWATCHES.len() + 1).div_ceil(cols_sw);
                y += rows_sw as f32 * row_h + 10.0;
            }
            if self.button_icon(rect(r.left, y, 170.0, 34.0), Some('\u{E710}'), "Yeni kutu oluştur", Btn::Accent) {
                crate::fences::new_fence();
            }
            y += 44.0;
            self.gfx.text_wrap(
                "İpucu: kutuda sağ tıkla → yeni kutu, yeniden adlandır, simge boyutu. Simgeleri kutular arasında sürükleyebilirsin; Ada kapanınca Windows simgeleri geri gelir.",
                rect(r.left + 2.0, y, w - 4.0, 40.0),
                11.0,
                500,
                th.muted(0.9),
                Align::Left,
            );
            y += 46.0;
        }
        let after = (self.cfg.fences_on, self.cfg.fences_hide_icons, self.cfg.fences_opacity);
        if before != after {
            self.save_cfg();
            self.sync_fences();
        }
        y - top
    }

    pub fn osd_col(&self) -> [f32; 3] {
        match self.cfg.osd_color {
            0 => self.th.accent,
            i => OSD_COLORS[(i as usize - 1).min(OSD_COLORS.len() - 1)].1,
        }
    }

    pub fn set_osd_colors(&mut self, r: Rect, mut y: f32) -> f32 {
        let w = r.right - r.left;
        let y0 = y;
        let th = self.th;
        self.section(r.left, y, w, "SES VE PARLAKLIK ÇUBUĞU RENGİ");
        y += 24.0;
        let before = self.cfg.osd_color;
        let cols_sw = 13usize;
        let step = ((w - 2.0) / cols_sw as f32).min(33.5);
        let row_h = 34.0;
        for i in 0..=OSD_COLORS.len() {
            let cx = r.left + (i % cols_sw) as f32 * step;
            let cy = y + (i / cols_sw) as f32 * row_h;
            let rr = rect(cx, cy, 28.0, 28.0);
            let sel = self.cfg.osd_color as usize == i;
            let big = self.mouse_in(rr) || sel;
            let (name, col) = if i == 0 { ("Temanın rengi", th.accent) } else { OSD_COLORS[i - 1] };
            if i == 0 {
                self.gfx.fill_rr_grad(inset(rr, if big { 2.0 } else { 3.5 }), 12.5, rgba(th.accent, 1.0), rgba(th.t.accent2, 1.0));
            } else {
                let rad = if big { 12.0 } else { 10.5 };
                self.gfx.circle(cx + 14.0, cy + 14.0, rad, rgba(col, 1.0));
                self.gfx.ring(cx + 14.0, cy + 14.0, rad, th.ov(0.26), 1.0);
            }
            if sel {
                self.gfx.ring(cx + 14.0, cy + 14.0, 15.0, th.text(1.0), 2.0);
            }
            self.tip(rr, name);
            self.hot(rr, 0, HotKind::Button);
            if self.take_click(rr) {
                self.cfg.osd_color = i as u8;
            }
        }
        if self.cfg.osd_color != before {
            self.save_cfg();
            self.sync_dock();
        }
        let rows_sw = (OSD_COLORS.len() + 1).div_ceil(cols_sw);
        y += rows_sw as f32 * row_h + 10.0;
        y - y0
    }

    pub fn set_general_extra(&mut self, r: Rect, mut y: f32) -> f32 {
        let th = self.th;
        let w = r.right - r.left;
        let y0 = y;
        self.section(r.left, y, w, "DİL");
        y += 24.0;
        if let Some(i) = self.segmented(rect(r.left, y, w, 32.0), &["Windows'u takip et", "Türkçe", "English"], self.cfg.lang as usize) {
            self.cfg.lang = i as u8;
            crate::i18n::apply(self.cfg.lang);
            self.save_cfg();
        }
        y += 42.0;
        self.section(r.left, y, w, "KLAVYE PANELLERİ");
        y += 24.0;
        let before = (self.cfg.alt_tab, self.cfg.win_v);
        y += self.toggles(
            r,
            y,
            &[
                ("Alt+Tab'ı Ada göstersin", "Canlı önizlemeler; yazınca süzer, 1–9 ile gider, Del ile kapatır.", |c| &mut c.alt_tab),
                ("Win+V'yi Ada göstersin", "Kopyaladıklarını listeler, seçileni yazdığın yere yapıştırır.", |c| &mut c.win_v),
            ],
        );
        y += 6.0;
        if before != (self.cfg.alt_tab, self.cfg.win_v) {
            self.save_cfg();
            self.sync_dock();
        }
        self.section(r.left, y, w, &format!("GÜNCELLEME · SÜRÜM {}", crate::updater::VERSION));
        y += 24.0;
        let f = rect(r.left, y, w - 130.0, 34.0);
        if !self.edits.contains_key(&ID_REPO) {
            let v = self.cfg.update_repo.clone();
            self.edit_mut(ID_REPO, false).set(&v);
        }
        let (submit, _) = self.text_field(ID_REPO, f, "GitHub deposu: kullanıcı/ada", false, false);
        let save = self.button(rect(r.right - 122.0, y, 122.0, 34.0), "Kaydet ve denetle", Btn::Normal);
        if submit || save {
            self.cfg.update_repo = self.edit_text(ID_REPO).trim().to_string();
            self.save_cfg();
            self.shared.update_check.store(true, Ordering::Release);
            self.set_focus(None);
        }
        y += 42.0;
        y += self.toggles(r, y, &[("Otomatik denetle (10 dk)", "GitHub deposunda yeni sürüm olup olmadığını düzenli kontrol eder.", |c| &mut c.auto_update)]);
        let u = self.shared.update.lock().unwrap().clone();
        let status = if u.installing {
            "Kuruluyor…".to_string()
        } else if u.checking {
            "Denetleniyor…".to_string()
        } else {
            u.last.clone().unwrap_or_else(|| if self.cfg.update_repo.is_empty() { "Depo ayarlanmadı".into() } else { "Henüz denetlenmedi".into() })
        };
        let rr = rect(r.left, y, w, 38.0);
        self.gfx.fill_rr(rr, 12.0, th.ov(0.04));
        self.gfx.text(&status, rect(rr.left + 14.0, y, w - 160.0, 38.0), 11.5, 500, th.text(0.9), Align::Left);
        if let Some(up) = u.available.clone() {
            if !u.installing && self.button(rect(rr.right - 140.0, y + 5.0, 134.0, 28.0), &format!("{} sürümüne geç", up.version), Btn::Accent) {
                crate::updater::install(self.shared.clone(), up);
            }
        } else if !u.checking && !self.cfg.update_repo.is_empty() && self.button(rect(rr.right - 112.0, y + 5.0, 106.0, 28.0), "Şimdi denetle", Btn::Normal) {
            self.shared.update_check.store(true, Ordering::Release);
        }
        y += 46.0;
        y - y0
    }
}

fn set_topology(m: u32) -> bool {
    use windows::Win32::Devices::Display::*;
    let flag = match m {
        0 => SDC_TOPOLOGY_INTERNAL,
        1 => SDC_TOPOLOGY_CLONE,
        2 => SDC_TOPOLOGY_EXTEND,
        _ => SDC_TOPOLOGY_EXTERNAL,
    };
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | flag) == 0 }
}

fn pick_files() -> Vec<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    let mut out = Vec::new();
    unsafe {
        let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else { return out };
        let _ = dlg.SetOptions(FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM);
        let _ = dlg.SetTitle(windows::core::w!("Rafa ekle"));
        if dlg.Show(None).is_err() {
            return out;
        }
        let Ok(arr) = dlg.GetResults() else { return out };
        for i in 0..arr.GetCount().unwrap_or(0) {
            if let Ok(it) = arr.GetItemAt(i) {
                if let Ok(p) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                    out.push(p.to_string().unwrap_or_default());
                    CoTaskMemFree(Some(p.0 as *const _));
                }
            }
        }
    }
    out
}
