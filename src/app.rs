use crate::anim::Spring;
use crate::clip::ClipStore;
use crate::config::Config;
use crate::gfx::{contains, Gfx, Rect};
use crate::media::MediaCmd;
use crate::platform::{self, QuickCmd, Volume};
use crate::stores::*;
use crate::text::TextBuf;
use crate::theme::Th;
use crate::widgets::{HotKind, Ui};
use crate::{Shared, WM_APP_DATA, WM_APP_TRAY};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::System::Threading::AttachThreadInput;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CANVAS_W: f32 = 700.0;
pub const CANVAS_H: f32 = 640.0;
pub const EXP_W: f32 = 660.0;
pub const HEADER_H: f32 = 52.0;
pub const TOP_GAP: f32 = 8.0;

const WM_MOUSELEAVE: u32 = 0x02A3;
const T_TICK: usize = 1;
const T_COLLAPSE: usize = 2;
const T_HOVER: usize = 3;
pub const T_TRANSIENT: usize = 4;
const T_BLINK: usize = 5;
const T_CAPTURE: usize = 6;
pub const T_LAYOUT: usize = 7;
pub const T_WEB: usize = 8;

pub const HK_SEARCH: i32 = 1;
pub const HK_CAPTURE: i32 = 2;
pub const HK_GAME: i32 = 3;
pub const HK_ASK: i32 = 4;
pub const HK_RECORD: i32 = 5;
pub const HK_HIDE: i32 = 6;
pub const HK_PICK: i32 = 7;
pub const HK_OCR: i32 = 8;
pub const ID_KEYCAP: u32 = 9001;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tab {
    Weather,
    Sport,
    Media,
    Agenda,
    Timer,
    Water,
    Notes,
    Assist,
    Clip,
    Capture,
    Device,
    Find,
    Tasks,
    Shelf,
    Notices,
    Screen,
    Walls,
    Demo,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 19] = [
        Tab::Weather,
        Tab::Sport,
        Tab::Media,
        Tab::Agenda,
        Tab::Timer,
        Tab::Water,
        Tab::Notes,
        Tab::Assist,
        Tab::Clip,
        Tab::Capture,
        Tab::Device,
        Tab::Find,
        Tab::Tasks,
        Tab::Shelf,
        Tab::Notices,
        Tab::Screen,
        Tab::Walls,
        Tab::Demo,
        Tab::Settings,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Tab::Weather => "hava",
            Tab::Sport => "spor",
            Tab::Media => "medya",
            Tab::Agenda => "ajanda",
            Tab::Timer => "sayac",
            Tab::Water => "su",
            Tab::Notes => "defter",
            Tab::Assist => "asistan",
            Tab::Clip => "kopyalar",
            Tab::Capture => "yakala",
            Tab::Device => "cihaz",
            Tab::Find => "bul",
            Tab::Tasks => "gorevler",
            Tab::Shelf => "raf",
            Tab::Notices => "bildirimler",
            Tab::Screen => "ekransuresi",
            Tab::Walls => "duvar",
            Tab::Demo => "deneme",
            Tab::Settings => "ayarlar",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tab::Weather => "Hava",
            Tab::Sport => "Spor",
            Tab::Media => "Medya",
            Tab::Agenda => "Ajanda",
            Tab::Timer => "Sayaç",
            Tab::Water => "Su",
            Tab::Notes => "Defter",
            Tab::Assist => "Asistan",
            Tab::Clip => "Kopyalar",
            Tab::Capture => "Yakala",
            Tab::Device => "Hızlı kontroller",
            Tab::Find => "Bul",
            Tab::Tasks => "Görev yöneticisi",
            Tab::Shelf => "Raf",
            Tab::Notices => "Bildirimler",
            Tab::Screen => "Ekran süresi",
            Tab::Walls => "Duvar kağıdı",
            Tab::Demo => "Deneme",
            Tab::Settings => "Ayarlar",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Tab::Weather => "Şu an ve önümüzdeki günler",
            Tab::Sport => "Takımlarının maçları, canlı skor",
            Tab::Media => "Çalan müzik ya da video",
            Tab::Agenda => "Yapılacaklar ve hatırlatıcılar",
            Tab::Timer => "Zamanlayıcı ve kronometre",
            Tab::Water => "Su içme hatırlatıcısı ve takip",
            Tab::Notes => "Hızlı notlar",
            Tab::Assist => "Yapay zekâ asistanları",
            Tab::Clip => "Son kopyaladıkların",
            Tab::Capture => "Ekran görüntüsü al",
            Tab::Device => "Ses, parlaklık, bağlantılar",
            Tab::Find => "Uygulama, ayar, dosya bul",
            Tab::Tasks => "İşlemci, bellek, disk, ağ ve çalışan uygulamalar",
            Tab::Shelf => "Dosyaları beklet, dönüştür, sürükleyip bırak",
            Tab::Notices => "Windows bildirimleri",
            Tab::Screen => "Uygulama başına kullanım süresi",
            Tab::Walls => "Kategorili duvar kağıtları",
            Tab::Demo => "Animasyon ve bildirim testleri",
            Tab::Settings => "Ada'yı kişiselleştir",
        }
    }

    pub fn icon(self) -> char {
        match self {
            Tab::Weather => '\u{E706}',
            Tab::Sport => '\0',
            Tab::Media => '\u{E7F6}',
            Tab::Agenda => '\u{EC92}',
            Tab::Timer => '\u{E916}',
            Tab::Water => '\x01',
            Tab::Notes => '\u{E70F}',
            Tab::Assist => '\u{EA80}',
            Tab::Clip => '\u{E16D}',
            Tab::Capture => '\u{E722}',
            Tab::Device => '\u{E7F8}',
            Tab::Find => '\u{E71E}',
            Tab::Tasks => '\u{E9D9}',
            Tab::Shelf => '\u{E7B8}',
            Tab::Notices => '\u{EA8F}',
            Tab::Screen => '\u{E823}',
            Tab::Walls => '\u{EB9F}',
            Tab::Demo => '\u{E90F}',
            Tab::Settings => '\u{E115}',
        }
    }

    pub fn colors(self) -> (u32, u32) {
        match self {
            Tab::Weather => (0xFFC15E, 0xFF7A45),
            Tab::Sport => (0x3EE08F, 0x0E9F6E),
            Tab::Media => (0xFF7AB8, 0xE0337E),
            Tab::Agenda => (0x6AAEFF, 0x2D62EA),
            Tab::Timer => (0xFFB547, 0xF07A12),
            Tab::Water => (0x4CC9FF, 0x0A86CC),
            Tab::Notes => (0xF9D44A, 0xD49A0A),
            Tab::Assist => (0xB79BFF, 0x7445F0),
            Tab::Clip => (0x3FE0C8, 0x0F9488),
            Tab::Capture => (0xFF8296, 0xE5304F),
            Tab::Device => (0x9FB0C8, 0x4A5A72),
            Tab::Find => (0x4CC9FF, 0x0A86CC),
            Tab::Tasks => (0xB79BFF, 0x7445F0),
            Tab::Shelf => (0xFFB547, 0xD9771A),
            Tab::Notices => (0xFF8296, 0xD8325A),
            Tab::Screen => (0x6AE0B8, 0x16A37A),
            Tab::Walls => (0x7FB2FF, 0x5B5CE8),
            Tab::Demo => (0xFF9E7A, 0xE5304F),
            Tab::Settings => (0xA8AEBB, 0x5A606E),
        }
    }

    pub fn from_key(k: &str) -> Option<Tab> {
        Tab::ALL.iter().copied().find(|t| t.key() == k)
    }
}

pub const PANEL_H: f32 = 460.0;

#[derive(Clone, Copy, PartialEq)]
pub enum PillMode {
    Idle,
    Music,
    Match,
    Volume,
    Timer,
    Peek,
    Tucked,
    Flash,
    Water,
    LowBat,
    Goal,
    Charging,
    Recording,
    Job,
    Meeting,
}

struct Drag {
    start_cursor: POINT,
    start_anchor: (i32, i32),
    moved: bool,
    samples: Vec<(Instant, i32)>,
}

pub struct App {
    pub hwnd: HWND,
    pub gfx: Gfx,
    pub shared: Arc<Shared>,
    pub media_tx: Sender<MediaCmd>,
    pub quick_tx: Sender<QuickCmd>,
    pub cfg: Config,
    pub th: Th,
    pub scale: f32,
    pub anchor: (i32, i32),
    pub win: (i32, i32),
    pub w: Spring,
    pub h: Spring,
    pub radius: Spring,
    pub open: Spring,
    pub hover: Spring,
    pub expanded: bool,
    pub hovered: bool,
    pub tab: Tab,
    last: Instant,
    pub frame_dt: f32,
    pub t: f32,
    pub ui: Ui,
    pub edits: HashMap<u32, TextBuf>,
    pub scrolls: HashMap<u32, (f32, f32)>,
    drag: Option<Drag>,
    pub art: Option<(u64, ID2D1Bitmap, u32, u32)>,
    pub vol: Option<(f32, bool, Instant)>,
    pub island: Rect,
    region: (i32, i32, i32, i32, i32),
    pub dirty: bool,
    continuous: bool,
    hidden_fs: bool,
    pub user_hidden: bool,
    tracking: bool,
    pub pill_mode: PillMode,
    pub volume: Volume,
    pub pinned: bool,
    pub tucked: bool,
    last_interaction: Instant,
    pub peek: Option<(String, Instant, char)>,
    pub game: bool,
    pub missed: u32,
    last_topmost: Instant,
    high_surrogate: Option<u16>,
    pub hotkeys: Vec<(i32, String)>,
    pub hide_key_err: bool,
    pub keycap_hint: bool,
    pub prev_foreground: HWND,
    pub notes: Notes,
    pub note_sel: Option<u64>,
    pub tasks: Tasks,
    pub cal_day: chrono::NaiveDate,
    pub notices: Notices,
    pub health: Health,
    pub water_last: Instant,
    pub water_alert: Option<Instant>,
    pub water_fill: f32,
    pub active_since: Instant,
    break_last: Instant,
    pub cds: Vec<Countdown>,
    pub cd_idx: usize,
    pub sw: Stopwatch,
    pub timer_mode: u8,
    pub clips: ClipStore,
    pub last_scores: HashMap<String, (String, String)>,
    pub sport_mine_only: bool,
    pub sport_pick: bool,
    pub show_lyrics: bool,
    pub weather_edit: bool,
    pub weather_day: usize,
    pub weather_hour: Option<usize>,
    pub weather_more: bool,
    pub pill_weather_r: Rect,
    pub shots: Vec<String>,
    pub img_cache: HashMap<String, Option<(ID2D1Bitmap, u32, u32)>>,
    pub pending_bright: Option<f32>,
    pub tm: crate::taskmgr::Tm,
    pub scale_dirty: bool,
    pub drawing: bool,
    pub place_pending: bool,
    pub show_key: bool,
    capture_mode: Option<u8>,
    pub search_sel: usize,
    pub search_results: Vec<crate::search::Entry>,
    pub search_q: String,
    battery_warned: bool,
    bt_warned: Vec<String>,
    pub lowbat: Option<(String, u8, bool, Instant)>,
    pub goal_alert: Option<crate::water::GoalAlert>,
    alerted: Vec<String>,
    pub art_color: Option<(u64, [f32; 3])>,
    pub flash: Option<(String, char, Instant)>,
    pub bright_osd: Option<(f32, Instant)>,
    pub charging: Option<Instant>,
    pub last_ac: Option<bool>,
    pub caps: bool,
    pub caps_down: bool,
    pub layout: String,
    pub recorder: Option<crate::tools::Recorder>,
    pub snip_purpose: u8,
    pub qr_view: Option<(String, usize, Vec<bool>)>,
    pub stowed: bool,
    pub pill_pick: Option<PillMode>,
    pub sleep_at: Option<Instant>,
    pub dnd_until: Option<Instant>,
    pub dnd_missed: u32,
    pub mixer: (Option<Instant>, Vec<crate::audio::AppVol>),
    pub outputs: (Option<Instant>, Vec<crate::audio::Output>),
    pub ai_web: Option<usize>,
    pub cal_notified: Vec<String>,
    pub peek_action: Option<String>,
    pub idle_ticks: u32,
    pub clean_pick: [bool; 5],
    pub clean_armed: Option<Instant>,
    pub notch_on: bool,
    pub hidden_app: bool,
    pub web_req: Option<(String, String, Rect)>,
    pub web_timer: bool,
    pub running_apps: (Option<Instant>, Vec<String>),
    pub tr_last: (String, String, String),
    pub tr_pick: Option<u8>,
    pub web_start_url: String,
    dpi_burst: (Instant, u32),
    pub shelf: Shelf,
    pub shelf_sel: Vec<String>,
    pub drop_hover: Option<(f32, f32)>,
    pub drop_opened: bool,
    pub device_sub: u8,
    pub nets: (Option<Instant>, Vec<crate::quick2::Net>),
    pub drives: (Option<Instant>, Vec<crate::quick2::Drive>),
    pub wn_hidden: Vec<i64>,
    pub wn_last: i64,
    pub screen_week: bool,
    pub todo_done_open: bool,
    pub ghost: bool,
    pub idle_empty: bool,
    pub over_max: bool,
}

impl App {
    pub fn new(hwnd: HWND, shared: Arc<Shared>, media_tx: Sender<MediaCmd>, quick_tx: Sender<QuickCmd>, cfg: Config) -> windows::core::Result<Self> {
        let anchor = match (cfg.start_top_center, cfg.pos) {
            (false, Some(p)) => p,
            _ => default_anchor(),
        };
        let ui_scale = cfg.ui_scale.clamp(70, 160) as f32 / 100.0;
        let dpi = platform::monitor_dpi_at(anchor.0, anchor.1) as f32;
        let scale = fit_scale(dpi / 96.0 * ui_scale, platform::monitor_rect_at(anchor.0, anchor.1));
        let (pw, ph) = ((CANVAS_W * scale).ceil() as u32, (CANVAS_H * scale).ceil() as u32);
        unsafe {
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, pw as i32, ph as i32, SWP_NOACTIVATE);
        }
        let gfx = Gfx::new(hwnd, pw, ph, 96.0 * scale)?;
        let tab = Tab::from_key(&cfg.tab).unwrap_or(Tab::Media);
        let today = chrono::Local::now().date_naive();
        let th = cfg.th();
        let mut app = Self {
            hwnd,
            gfx,
            shared,
            media_tx,
            quick_tx,
            th,
            cfg,
            scale,
            anchor,
            win: (i32::MIN, i32::MIN),
            w: Spring::new(150.0),
            h: Spring::new(34.0),
            radius: Spring::new(17.0),
            open: Spring::new(0.0),
            hover: Spring::new(0.0),
            expanded: false,
            hovered: false,
            tab,
            last: Instant::now(),
            frame_dt: 0.016,
            t: 0.0,
            ui: Ui { enabled: false, caret_on: true, ..Default::default() },
            edits: HashMap::new(),
            scrolls: HashMap::new(),
            drag: None,
            art: None,
            vol: None,
            island: Rect::default(),
            region: (0, 0, 0, 0, 0),
            dirty: true,
            continuous: false,
            hidden_fs: false,
            user_hidden: false,
            tracking: false,
            pill_mode: PillMode::Idle,
            volume: Volume::new(),
            pinned: false,
            tucked: false,
            last_interaction: Instant::now(),
            peek: None,
            game: false,
            missed: 0,
            last_topmost: Instant::now(),
            high_surrogate: None,
            hotkeys: Vec::new(),
            hide_key_err: false,
            keycap_hint: false,
            prev_foreground: HWND::default(),
            notes: Notes::load(),
            note_sel: None,
            tasks: Tasks::load(),
            cal_day: today,
            notices: Notices::load(),
            health: Health::load(),
            water_last: Instant::now(),
            water_alert: None,
            water_fill: 0.0,
            active_since: Instant::now(),
            break_last: Instant::now(),
            cds: vec![Countdown::with_secs(1, 25.0 * 60.0)],
            cd_idx: 0,
            sw: Stopwatch::default(),
            timer_mode: 0,
            clips: ClipStore::load(),
            last_scores: HashMap::new(),
            sport_mine_only: false,
            sport_pick: false,
            show_lyrics: false,
            weather_edit: false,
            weather_day: 0,
            weather_hour: None,
            weather_more: false,
            pill_weather_r: Rect::default(),
            shots: Vec::new(),
            img_cache: HashMap::new(),
            pending_bright: None,
            tm: Default::default(),
            scale_dirty: false,
            drawing: false,
            place_pending: false,
            show_key: false,
            capture_mode: None,
            search_sel: 0,
            search_results: Vec::new(),
            search_q: String::new(),
            battery_warned: false,
            bt_warned: Vec::new(),
            lowbat: None,
            goal_alert: None,
            alerted: Vec::new(),
            art_color: None,
            flash: None,
            bright_osd: None,
            charging: None,
            last_ac: None,
            caps: unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0,
            caps_down: false,
            layout: crate::extras::layout_name(),
            recorder: None,
            snip_purpose: 0,
            qr_view: None,
            stowed: false,
            pill_pick: None,
            sleep_at: None,
            dnd_until: None,
            dnd_missed: 0,
            mixer: (None, Vec::new()),
            outputs: (None, Vec::new()),
            ai_web: None,
            cal_notified: Vec::new(),
            peek_action: None,
            idle_ticks: 0,
            clean_pick: [true, false, true, false, false],
            clean_armed: None,
            notch_on: false,
            hidden_app: false,
            web_req: None,
            web_timer: false,
            running_apps: (None, Vec::new()),
            tr_last: Default::default(),
            tr_pick: None,
            web_start_url: String::new(),
            dpi_burst: (Instant::now(), 0),
            shelf: Shelf::load(),
            shelf_sel: Vec::new(),
            drop_hover: None,
            drop_opened: false,
            device_sub: 0,
            nets: (None, Vec::new()),
            drives: (None, Vec::new()),
            wn_hidden: crate::winnotif::hidden_ids(),
            wn_last: chrono::Local::now().timestamp(),
            screen_week: false,
            todo_done_open: false,
            ghost: false,
            idle_empty: false,
            over_max: false,
        };
        app.note_sel = app.notes.list.first().map(|n| n.id);
        if let Some(n) = app.notes.list.first() {
            let t = n.text.clone();
            app.edit_mut(crate::pages::ID_NOTE, true).set(&t);
        }
        app.w.snap(60.0);
        app.h.snap(20.0);
        app.radius.snap(10.0);
        app.place_window();
        unsafe {
            SetTimer(hwnd, T_TICK, 1000, None);
            let _ = windows::Win32::System::DataExchange::AddClipboardFormatListener(hwnd);
        }
        platform::tray_add(hwnd, WM_APP_TRAY);
        app.register_hotkeys();
        crate::ai::ensure_logos();
        crate::audio::watch_volume(hwnd);
        unsafe {
            use windows::Win32::UI::Input::*;
            let dev = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
            let _ = RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
        }
        if app.cfg.wall_accent {
            crate::extras::refresh_wall_async();
        }
        app.apply_capture_affinity();
        crate::dnd::register(hwnd);
        crate::preview::ENABLED.store(app.cfg.space_preview, Ordering::Relaxed);
        if app.cfg.space_preview || app.cfg.dock_on {
            crate::hooks::start(hwnd);
        }
        if !(app.cfg.dock_on && app.cfg.dock_hide_taskbar) && app.cfg.taskbar_saved.is_some() {
            crate::dock::restore_taskbar(app.cfg.taskbar_saved.take());
            app.save_cfg();
        }
        app.sync_dock();
        if let Some(v) = crate::updater::on_start() {
            app.notify_user("Ada güncellendi", &format!("Sürüm {v}"), '\u{E895}');
        }
        if crate::guard::reopened() {
            app.notify_user("Ada", "Beklenmedik biçimde kapandı, yeniden açıldı", '\u{E72C}');
        }
        Ok(app)
    }

    fn register_hotkeys(&mut self) {
        let tries: [(i32, &[(HOT_KEY_MODIFIERS, u32, &str)]); 7] = [
            (HK_SEARCH, &[(MOD_ALT, VK_SPACE.0 as u32, "Alt+Space"), (MOD_CONTROL | MOD_ALT, VK_SPACE.0 as u32, "Ctrl+Alt+Space")]),
            (HK_CAPTURE, &[(MOD_CONTROL | MOD_ALT, 0x53, "Ctrl+Alt+S"), (MOD_ALT | MOD_SHIFT, 0x53, "Alt+Shift+S"), (MOD_WIN | MOD_ALT, 0x53, "Win+Alt+S")]),
            (HK_GAME, &[(MOD_CONTROL | MOD_ALT, 0x47, "Ctrl+Alt+G"), (MOD_ALT | MOD_SHIFT, 0x47, "Alt+Shift+G")]),
            (HK_ASK, &[(MOD_CONTROL | MOD_ALT, 0x41, "Ctrl+Alt+A"), (MOD_ALT | MOD_SHIFT, 0x41, "Alt+Shift+A")]),
            (HK_RECORD, &[(MOD_CONTROL | MOD_ALT, 0x52, "Ctrl+Alt+R"), (MOD_ALT | MOD_SHIFT, 0x52, "Alt+Shift+R")]),
            (HK_PICK, &[(MOD_CONTROL | MOD_ALT, 0x43, "Ctrl+Alt+C"), (MOD_ALT | MOD_SHIFT, 0x43, "Alt+Shift+C")]),
            (HK_OCR, &[(MOD_CONTROL | MOD_ALT, 0x4F, "Ctrl+Alt+O"), (MOD_ALT | MOD_SHIFT, 0x4F, "Alt+Shift+O")]),
        ];
        for (id, opts) in tries {
            for (m, vk, name) in opts {
                if unsafe { RegisterHotKey(self.hwnd, id, *m | MOD_NOREPEAT, *vk) }.is_ok() {
                    self.hotkeys.push((id, name.to_string()));
                    break;
                }
            }
        }
        self.register_hide();
    }

    pub fn register_hide(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HK_HIDE);
        }
        self.hotkeys.retain(|h| h.0 != HK_HIDE);
        self.hide_key_err = false;
        crate::hooks::start(self.hwnd);
        crate::hooks::set_mouse_bind(0, 0);
        if let Some((m, vk)) = self.cfg.hide_key {
            if crate::hooks::is_mouse_vk(vk) {
                crate::hooks::set_mouse_bind(m, vk);
                self.hotkeys.push((HK_HIDE, key_label(m, vk)));
                return;
            }
        }
        let mut opts: Vec<(u32, u32)> = Vec::new();
        if let Some(k) = self.cfg.hide_key {
            opts.push(k);
        }
        opts.push(((MOD_CONTROL | MOD_ALT).0, 0x49));
        opts.push(((MOD_ALT | MOD_SHIFT).0, 0x49));
        for (i, (m, vk)) in opts.into_iter().enumerate() {
            if unsafe { RegisterHotKey(self.hwnd, HK_HIDE, HOT_KEY_MODIFIERS(m) | MOD_NOREPEAT, vk) }.is_ok() {
                self.hotkeys.push((HK_HIDE, key_label(m, vk)));
                return;
            }
            if i == 0 && self.cfg.hide_key.is_some() {
                self.hide_key_err = true;
            }
        }
    }

    pub fn begin_keycap(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HK_HIDE);
        }
        crate::hooks::start(self.hwnd);
        crate::hooks::set_mouse_bind(0, 0);
        crate::hooks::set_capture(true);
        self.set_focus(Some(ID_KEYCAP));
    }

    fn keycap_key(&mut self, vk: u16) {
        if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C) {
            return;
        }
        if vk == VK_ESCAPE.0 {
            self.set_focus(None);
            self.register_hide();
            return;
        }
        let m = crate::hooks::modifiers();
        let fkey = (VK_F1.0..=VK_F24.0).contains(&vk);
        let mouse = crate::hooks::is_mouse_vk(vk as u32);
        if m == 0 && !fkey && !mouse {
            self.keycap_hint = true;
            return;
        }
        self.keycap_hint = false;
        self.cfg.hide_key = Some((m, vk as u32));
        self.save_cfg();
        self.set_focus(None);
        self.register_hide();
    }

    pub fn reset_hide_key(&mut self) {
        self.cfg.hide_key = None;
        self.save_cfg();
        self.register_hide();
    }

    pub fn hotkey_name(&self, id: i32) -> String {
        self.hotkeys.iter().find(|h| h.0 == id).map(|h| h.1.clone()).unwrap_or_else(|| "—".into())
    }

    pub fn cleanup(&mut self) {
        platform::tray_remove(self.hwnd);
        crate::dock::shutdown();
        crate::fences::shutdown();
        crate::dnd::unregister(self.hwnd);
        if self.cfg.taskbar_saved.is_some() {
            crate::dock::restore_taskbar(self.cfg.taskbar_saved.take());
        }
        self.save_all();
    }

    /// Bekleyen her şeyi yazar. Windows kapanırken de çağrılır; süreç hemen ardından sonlandırılır.
    pub fn save_all(&mut self) {
        crate::screentime::save_now(&self.shared);
        self.notes.maybe_save(true);
        self.clips.save();
        let mut c = self.cfg.clone();
        c.pos = Some(self.anchor);
        c.save();
    }

    pub fn request(&mut self) {
        self.dirty = true;
    }

    pub fn needs_frame(&self) -> bool {
        !self.is_hidden() && (self.dirty || self.continuous || self.animating())
    }

    pub fn ambient_only(&self) -> bool {
        self.continuous && !self.dirty && !self.expanded && !self.animating()
    }

    fn animating(&self) -> bool {
        [&self.w, &self.h, &self.radius, &self.open, &self.hover]
            .iter()
            .any(|s| (s.pos - s.target).abs() > 1e-3 || s.vel.abs() > 1e-3)
    }

    pub fn set_continuous(&mut self) {
        self.continuous = true;
    }

    pub fn edit_mut(&mut self, id: u32, multiline: bool) -> &mut TextBuf {
        self.edits.entry(id).or_insert_with(|| TextBuf::new(multiline))
    }

    pub fn place_window(&mut self) {
        if self.drawing {
            self.place_pending = true;
            self.dirty = true;
            return;
        }
        self.place_pending = false;
        let mon = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
        let ui_scale = self.cfg.ui_scale.clamp(70, 160) as f32 / 100.0;
        let mut dpi = platform::monitor_dpi_at(self.anchor.0, self.anchor.1) as f32;
        let real = unsafe { GetDpiForWindow(self.hwnd) } as f32;
        if real > 0.0 && self.win.0 != i32::MIN {
            dpi = real;
        }
        self.scale = fit_scale(dpi / 96.0 * ui_scale, mon);
        let (pw, ph) = ((CANVAS_W * self.scale).ceil() as i32, (CANVAS_H * self.scale).ceil() as i32);
        self.anchor.0 = self.anchor.0.clamp(mon.left + 20, mon.right - 20);
        self.anchor.1 = self.anchor.1.clamp(mon.top, mon.bottom - (40.0 * self.scale) as i32);
        let x = (self.anchor.0 - pw / 2).clamp(mon.left, (mon.right - pw).max(mon.left));
        let near_top = self.anchor.1 - mon.top <= (TOP_GAP * 1.6 * self.scale) as i32;
        let y = if near_top { mon.top } else { self.anchor.1.clamp(mon.top, (mon.bottom - ph).max(mon.top)) };
        let size_changed = self.gfx.px_w as i32 != pw || self.gfx.px_h as i32 != ph || (self.gfx.dpi - 96.0 * self.scale).abs() > 0.01;
        if (x, y) != self.win || size_changed {
            self.win = (x, y);
            unsafe {
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, pw, ph, SWP_NOACTIVATE);
            }
        }
        if size_changed {
            let _ = self.gfx.resize(pw as u32, ph as u32, 96.0 * self.scale);
            self.region = (0, 0, 0, 0, 0);
        }
        self.dirty = true;
    }

    pub fn center_top(&mut self) {
        let mon = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
        let dpi = platform::monitor_dpi_at(self.anchor.0, self.anchor.1) as f32 / 96.0;
        self.anchor = ((mon.left + mon.right) / 2, mon.top + (TOP_GAP * dpi) as i32);
        self.cfg.pos = Some(self.anchor);
        self.save_cfg();
        self.place_window();
    }

    pub fn apply_scale(&mut self) {
        self.place_window();
    }

    pub fn save_cfg(&mut self) {
        self.cfg.tab = self.tab.key().to_string();
        self.cfg.save();
        let old = self.th;
        self.th = self.cfg.th();
        *self.shared.cfg.lock().unwrap() = self.cfg.clone();
        if old.accent != self.th.accent || old.glass != self.th.glass || old.ink != self.th.ink || old.t.dark != self.th.t.dark {
            self.sync_dock();
        }
    }

    pub fn set_expanded(&mut self, e: bool) {
        if self.expanded == e {
            return;
        }
        self.expanded = e;
        self.tucked = false;
        self.last_interaction = Instant::now();
        if !e {
            self.set_focus(None);
            self.pinned = false;
            self.notes.maybe_save(true);
            self.clips.save();
        } else {
            self.on_tab_shown();
        }
        self.update_detail();
        self.dirty = true;
    }

    pub fn set_tab(&mut self, t: Tab) {
        if self.tab != t {
            self.tab = t;
            self.set_focus(None);
            self.on_tab_shown();
            self.update_detail();
            self.save_cfg();
        }
    }

    fn on_tab_shown(&mut self) {
        match self.tab {
            Tab::Device => {
                let _ = self.quick_tx.send(QuickCmd::Refresh);
            }
            Tab::Sport => self.shared.scores_refresh.store(true, Ordering::Release),
            Tab::Capture => self.shots = crate::capture::recent(8),
            Tab::Walls => {
                let w = self.shared.walls.lock().unwrap().clone();
                if w.items.is_empty() && !w.loading {
                    crate::wallpaper::load(self.shared.clone(), self.cfg.wall_cat as usize, 0);
                }
            }
            Tab::Notices => self.mark_notices_seen(),
            Tab::Weather => {
                let stale = self.shared.weather.lock().unwrap().stamp.map(|s| s.elapsed().as_secs() > 900).unwrap_or(true);
                if stale {
                    self.shared.weather_refresh.store(true, Ordering::Release);
                }
            }
            _ => {}
        }
    }

    fn update_detail(&self) {
        let on = self.expanded && self.tab == Tab::Tasks;
        self.shared.sys_detail.store(on, Ordering::Relaxed);
    }

    pub fn visible_tabs(&self) -> Vec<Tab> {
        let mut order: Vec<Tab> = self.cfg.tabs_order.iter().filter_map(|k| Tab::from_key(k)).filter(|t| *t != Tab::Settings).collect();
        for t in Tab::ALL {
            if !order.contains(&t) && t != Tab::Settings {
                order.push(t);
            }
        }
        let mut v: Vec<Tab> = order.into_iter().filter(|t| !self.cfg.tabs_hidden.iter().any(|h| h == t.key())).collect();
        v.push(Tab::Settings);
        v
    }

    pub fn panel_height(&self) -> f32 {
        HEADER_H + self.tab_h() + 14.0
    }

    pub fn tab_h(&self) -> f32 {
        PANEL_H
    }

    pub fn set_focus(&mut self, f: Option<u32>) {
        if self.ui.focus == f {
            return;
        }
        if self.ui.focus == Some(ID_KEYCAP) && f != Some(ID_KEYCAP) {
            crate::hooks::set_capture(false);
            self.ui.focus = f;
            self.register_hide();
        }
        self.ui.focus = f;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            if f.is_some() {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize));
                let fg = GetForegroundWindow();
                if fg != self.hwnd {
                    let cur = windows::Win32::System::Threading::GetCurrentThreadId();
                    let other = GetWindowThreadProcessId(fg, None);
                    let attached = other != 0 && other != cur && AttachThreadInput(cur, other, true).as_bool();
                    let _ = SetForegroundWindow(self.hwnd);
                    let _ = SetFocus(self.hwnd);
                    if attached {
                        let _ = AttachThreadInput(cur, other, false);
                    }
                }
                self.ui.caret_on = true;
                SetTimer(self.hwnd, T_BLINK, 530, None);
            } else {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
                let _ = KillTimer(self.hwnd, T_BLINK);
            }
        }
        self.dirty = true;
    }

    pub fn notify_user(&mut self, title: &str, body: &str, icon: char) {
        self.notices.push(title, body, icon);
        self.peek_action = None;
        if self.game && self.cfg.game_quiet {
            self.missed += 1;
            return;
        }
        if self.dnd_active() {
            self.dnd_missed += 1;
            return;
        }
        let text = if body.is_empty() { title.to_string() } else { format!("{}: {}", crate::i18n::tr(title), crate::i18n::tr(body)) };
        self.peek = Some((text, Instant::now(), icon));
        if self.cfg.sounds {
            platform::sound(0);
        }
        self.tucked = false;
        unsafe {
            SetTimer(self.hwnd, T_TRANSIENT, 4600, None);
        }
        self.dirty = true;
    }

    pub fn notify_action(&mut self, title: &str, body: &str, icon: char, action: String) {
        self.notify_user(title, body, icon);
        if self.peek.is_some() {
            self.peek_action = Some(action);
        }
    }

    pub fn flash(&mut self, text: &str, icon: char) {
        if self.expanded {
            return;
        }
        self.flash = Some((text.to_string(), icon, Instant::now()));
        unsafe {
            SetTimer(self.hwnd, T_TRANSIENT, 1700, None);
        }
        self.dirty = true;
    }

    pub fn dnd_active(&self) -> bool {
        self.dnd_until.map(|t| Instant::now() < t).unwrap_or(false)
    }

    pub fn music_tint(&self) -> [f32; 3] {
        match (self.cfg.art_colors, self.art_color) {
            (true, Some((_, c))) => crate::extras::vivid(c, self.th.t.dark),
            _ => self.th.accent,
        }
    }

    pub fn meeting_now(&self) -> Option<crate::ics::CalEvent> {
        let now = chrono::Local::now().naive_local();
        let c = self.shared.calendar.lock().unwrap();
        c.events
            .iter()
            .find(|e| !e.all_day && e.start - chrono::Duration::minutes(15) <= now && now <= (e.start + chrono::Duration::minutes(10)).min(e.end))
            .cloned()
    }

    pub fn active_timer(&self) -> Option<&Countdown> {
        if let Some(d) = self.cds.iter().find(|c| c.done_at.is_some()) {
            return Some(d);
        }
        self.cds
            .iter()
            .filter(|c| c.running())
            .min_by(|a, b| a.remaining().total_cmp(&b.remaining()))
    }

    pub fn running_timers_count(&self) -> usize {
        self.cds
            .iter()
            .filter(|c| c.running() || c.done_at.map(|d| d.elapsed().as_secs() < 6).unwrap_or(false))
            .count()
    }

    pub fn add_timer(&mut self) {
        if self.cds.len() >= 5 {
            return;
        }
        let id = (1u32..=99).find(|n| !self.cds.iter().any(|c| c.id == *n)).unwrap_or(1);
        self.cds.push(Countdown::with_secs(id, 5.0 * 60.0));
        self.cd_idx = self.cds.len() - 1;
    }

    pub fn remove_timer(&mut self, i: usize) {
        if self.cds.len() <= 1 || i >= self.cds.len() {
            return;
        }
        self.cds.remove(i);
        if self.cd_idx >= self.cds.len() {
            self.cd_idx = self.cds.len() - 1;
        }
    }

    pub fn activities(&self) -> Vec<PillMode> {
        let mut v = Vec::new();
        if self.recorder.is_some() {
            v.push(PillMode::Recording);
        }
        if self.cfg.show_jobs && !self.shared.jobs.lock().unwrap().is_empty() {
            v.push(PillMode::Job);
        }
        if self.running_timers_count() > 0 || self.sw.start.is_some() {
            v.push(PillMode::Timer);
        }
        if self.meeting_now().is_some() {
            v.push(PillMode::Meeting);
        }
        if self.cfg.pill_scores && self.live_mine().is_some() {
            v.push(PillMode::Match);
        }
        let m = self.shared.media.lock().unwrap();
        if m.active && m.playing {
            v.push(PillMode::Music);
        }
        v
    }

    pub fn sport_enabled(&self) -> bool {
        !self.cfg.tabs_hidden.iter().any(|h| h == Tab::Sport.key())
    }

    pub fn live_mine(&self) -> Option<crate::scores::Match> {
        if !self.sport_enabled() {
            return None;
        }
        let s = self.shared.scores.lock().unwrap();
        s.matches.iter().find(|m| m.state == crate::scores::State::Live && m.is_mine(&self.cfg.teams)).cloned()
    }

    fn check_goals(&mut self) {
        if !self.sport_enabled() {
            return;
        }
        let live: Vec<crate::scores::Match> = {
            let s = self.shared.scores.lock().unwrap();
            s.matches.iter().filter(|m| m.state == crate::scores::State::Live && m.is_mine(&self.cfg.teams)).cloned().collect()
        };
        for m in live {
            let now = (m.hs.clone(), m.as_.clone());
            if let Some(prev) = self.last_scores.insert(m.id.clone(), now.clone()) {
                let ph = prev.0.parse::<u32>().unwrap_or(0);
                let pa = prev.1.parse::<u32>().unwrap_or(0);
                let nh = now.0.parse::<u32>().unwrap_or(0);
                let na = now.1.parse::<u32>().unwrap_or(0);
                if (nh > ph || na > pa) && self.cfg.goal_alerts {
                    let home_scored = nh > ph;
                    let (scorer, scorer_id) = if home_scored {
                        (m.home.clone(), m.home_id.clone())
                    } else {
                        (m.away.clone(), m.away_id.clone())
                    };
                    self.trigger_goal_alert(
                        crate::water::GoalAlert {
                            scorer,
                            scorer_id,
                            home: m.home.clone(),
                            home_short: m.home_short.clone(),
                            home_id: m.home_id.clone(),
                            away: m.away.clone(),
                            away_short: m.away_short.clone(),
                            away_id: m.away_id.clone(),
                            hs: m.hs.clone(),
                            as_: m.as_.clone(),
                            home_scored,
                            at: Instant::now(),
                        },
                        false,
                    );
                }
            }
        }
    }

    pub fn set_game(&mut self, on: bool) {
        if self.game == on {
            return;
        }
        self.game = on;
        if on {
            self.set_expanded(false);
            self.missed = 0;
        } else if self.missed > 0 {
            let n = self.missed;
            self.missed = 0;
            self.peek = Some((format!("Oyun modundayken {n} bildirim geldi"), Instant::now(), '\u{EA8F}'));
            unsafe {
                SetTimer(self.hwnd, T_TRANSIENT, 4600, None);
            }
        }
        self.apply_visibility();
    }

    fn decide_pill(&mut self) -> (f32, f32) {
        let ps = self.cfg.pill_scale.clamp(70, 160) as f32 / 100.0;
        if self.tucked {
            self.pill_mode = PillMode::Tucked;
            return (120.0, 5.0);
        }
        let peek_on = self.peek.as_ref().map(|p| p.1.elapsed().as_millis() < 4500).unwrap_or(false);
        let water_on = self.water_alert.map(|t| t.elapsed().as_millis() < crate::water::WATER_ALERT_MS || (self.hovered && self.pill_mode == PillMode::Water)).unwrap_or(false);
        let lowbat_on = self.lowbat.as_ref().map(|b| b.3.elapsed().as_millis() < crate::water::LOWBAT_MS).unwrap_or(false);
        let goal_on = self.goal_alert.as_ref().map(|g| g.at.elapsed().as_millis() < crate::water::GOAL_ALERT_MS).unwrap_or(false);
        let flash_on = self.flash.as_ref().map(|f| f.2.elapsed().as_millis() < 1600).unwrap_or(false);
        let vol_t = self.vol.map(|v| v.2).filter(|t| t.elapsed().as_millis() < 1500);
        let br_t = self.bright_osd.map(|b| b.1).filter(|t| t.elapsed().as_millis() < 1500);
        let charging = self.charging.map(|t| t.elapsed().as_millis() < 3400).unwrap_or(false);
        let acts = self.activities();
        let mut pick = self.pill_pick.filter(|p| acts.contains(p)).or_else(|| acts.first().copied());
        if pick == Some(PillMode::Match) && self.pill_pick != Some(PillMode::Match) {
            let show_score = chrono::Local::now().timestamp().rem_euclid(15) < 10;
            if !show_score {
                pick = acts.iter().copied().find(|a| *a != PillMode::Match);
            }
        }
        self.pill_mode = if water_on {
            PillMode::Water
        } else if goal_on {
            PillMode::Goal
        } else if lowbat_on {
            PillMode::LowBat
        } else if peek_on {
            PillMode::Peek
        } else if flash_on {
            PillMode::Flash
        } else if vol_t.is_some() || br_t.is_some() {
            PillMode::Volume
        } else if charging {
            PillMode::Charging
        } else if let Some(p) = pick {
            p
        } else {
            PillMode::Idle
        };
        self.ghost = false;
        self.idle_empty = false;
        let urgent = matches!(self.pill_mode, PillMode::Water | PillMode::LowBat | PillMode::Goal | PillMode::Peek | PillMode::Flash | PillMode::Volume | PillMode::Charging);
        if self.cfg.shrink_maximized && self.over_max && !urgent && !self.hovered && !self.expanded && self.drop_hover.is_none() {
            self.pill_mode = PillMode::Tucked;
            return (120.0, 5.0);
        }
        if self.pill_mode == PillMode::Idle && !self.hovered && !self.expanded && self.drop_hover.is_none() {
            if self.cfg.idle_mode == 3 {
                self.ghost = true;
                self.pill_mode = PillMode::Tucked;
                return (120.0, 5.0);
            }
            if self.cfg.idle_mode == 1 {
                self.pill_mode = PillMode::Tucked;
                return (120.0, 5.0);
            }
            if self.cfg.idle_mode == 2 {
                self.idle_empty = true;
                return (96.0 * ps, 30.0 * ps);
            }
        }
        let (w, h) = match self.pill_mode {
            PillMode::Peek => (380.0, 36.0),
            PillMode::Water => (352.0, 56.0),
            PillMode::LowBat => (320.0, 46.0),
            PillMode::Goal => (404.0, 62.0),
            PillMode::Flash => (240.0, 34.0),
            PillMode::Volume => (250.0, 34.0),
            PillMode::Charging => (250.0, 34.0),
            PillMode::Recording => (176.0, 34.0),
            PillMode::Job => (340.0, 34.0),
            PillMode::Meeting => (340.0, 34.0),
            PillMode::Timer => (if self.running_timers_count() > 1 { 222.0 } else { 190.0 }, 34.0),
            PillMode::Match => (328.0, 34.0),
            PillMode::Music => (if self.cfg.pill_lyrics { 440.0 } else { 380.0 }, 34.0),
            PillMode::Idle | PillMode::Tucked => {
                let base = if self.cfg.show_seconds { 104.0 } else { 86.0 };
                let temps = if self.cfg.pill_temps && self.shared.sys.lock().unwrap().cpu_temp.is_some() { 62.0 } else { 0.0 };
                let temps = temps + if self.shared.weather.lock().unwrap().loaded { 66.0 } else { 0.0 };
                let bat = if platform::battery().map(|b| b.0 <= 20 && !b.1).unwrap_or(false) { 56.0 } else { 0.0 };
                let dnd = if self.dnd_active() { 24.0 } else { 0.0 };
                let extra = if self.unread_notices() > 0 { 30.0 } else { 0.0 } + if self.shared.update.lock().unwrap().available.is_some() { 26.0 } else { 0.0 };
                (base + temps + bat + dnd + extra, 34.0)
            }
        };
        let dots = if self.privacy_dots_on() { 16.0 } else { 0.0 };
        (w * ps + dots, h * ps)
    }

    pub fn privacy_dots_on(&self) -> bool {
        if !self.cfg.privacy_dots {
            return false;
        }
        let p = self.shared.privacy.lock().unwrap();
        !p.mic.is_empty() || !p.cam.is_empty()
    }

    pub fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.05);
        self.last = now;
        self.frame_dt = dt;
        self.t += dt;
        self.dirty = false;
        crate::clear_pending();

        let (pw, ph) = self.decide_pill();
        let k = self.cfg.stiffness();
        if self.expanded {
            self.w.set(EXP_W);
            self.h.set(self.panel_height());
            self.radius.set(28.0);
            self.open.set(1.0);
        } else {
            self.w.set(pw);
            self.h.set(ph);
            self.radius.set(ph / 2.0);
            self.open.set(0.0);
        }
        let dragging = self.drag.as_ref().is_some_and(|d| d.moved);
        self.hover.set(if self.hovered && !self.expanded && !dragging && !self.tucked { 1.0 } else { 0.0 });

        self.w.step(dt, k, 0.78);
        self.h.step(dt, k, 0.80);
        self.radius.step(dt, k, 0.9);
        self.open.step(dt, k * 0.9, 1.0);
        self.hover.step(dt, k * 1.4, 0.72);

        let (gw, gh) = if crate::web::visible() || self.cfg.hover_mode == 2 {
            (0.0, 0.0)
        } else if self.cfg.hover_mode == 1 {
            (36.0, 8.0)
        } else {
            (12.0, 3.0)
        };
        let w = self.w.pos + self.hover.pos * gw;
        let h = self.h.pos + self.hover.pos * gh;
        let r = self.radius.pos.min(h / 2.0).max(3.0);

        let cx_raw = (self.anchor.0 - self.win.0) as f32 / self.scale;
        let top_raw = (self.anchor.1 - self.win.1) as f32 / self.scale;
        let cx = cx_raw.clamp(w / 2.0 + 2.0, CANVAS_W - w / 2.0 - 2.0);
        let mon_top = platform::monitor_rect_at(self.anchor.0, self.anchor.1).top;
        self.notch_on = self.cfg.notch && self.win.1 == mon_top && top_raw <= TOP_GAP * 1.6 + 1.0 && self.drag.is_none();
        let compact = self.tucked || self.pill_mode == PillMode::Tucked;
        let top = if compact || self.notch_on { 0.0f32.max(top_raw - TOP_GAP) } else { top_raw }.clamp(0.0, CANVAS_H - h - 2.0);
        self.island = Rect { left: cx - w / 2.0, top, right: cx + w / 2.0, bottom: top + h };

        self.update_region(cx, top, w, h, r, gw, gh);

        std::mem::swap(&mut self.ui.prev_hot, &mut self.ui.hot);
        self.ui.hot.clear();
        self.ui.clips.clear();
        self.gfx.begin();
        self.drawing = true;
        self.continuous = false;
        self.web_req = None;
        self.draw(r);
        self.apply_web();
        self.ui.click = None;
        self.ui.rclick = None;
        self.ui.wheel = None;
        self.ui.dbl = false;
        let ended = self.gfx.end();
        self.drawing = false;
        self.after_frame();
        if self.place_pending {
            self.place_window();
        }
        if ended.is_err() {
            self.recover_gfx();
        }
    }

    fn recover_gfx(&mut self) {
        if self.gfx.recover() {
            self.art = None;
            self.img_cache.clear();
            self.region = (0, 0, 0, 0, 0);
            self.dirty = true;
        }
        crate::dock::recover();
        crate::dockpop::recover();
        crate::fences::recover();
        crate::preview::recover();
        crate::panel::recover();
    }

    fn update_region(&mut self, cx: f32, top: f32, w: f32, h: f32, r: f32, gw: f32, gh: f32) {
        let compact = (self.tucked || self.pill_mode == PillMode::Tucked) && !self.expanded;
        let tw = if compact { self.w.target.max(w) } else { (self.w.target + gw).max(w) };
        let th = if compact { self.h.target.max(h) } else { (self.h.target + gh).max(h) };
        let s = self.scale;
        let tcx = cx.clamp(tw / 2.0 + 2.0, CANVAS_W - tw / 2.0 - 2.0);
        let l = ((tcx - tw / 2.0 - 1.0) * s).floor() as i32;
        let t = if top <= TOP_GAP + 2.0 { 0 } else { ((top - 1.0) * s).floor().max(0.0) as i32 };
        let rr = ((tcx + tw / 2.0 + 1.0) * s).ceil() as i32;
        let b = if compact { ((top + th).max(4.0) * s).ceil() as i32 } else { ((top + th + 1.0) * s).ceil() as i32 };
        let rad = ((r * 2.0 + 2.0) * s) as i32;
        let wing_on = self.notch_on && !compact;
        let key = (l, t, rr, b, rad + wing_on as i32 * 10000);
        if key != self.region {
            self.region = key;
            unsafe {
                let top = if self.notch_on { t - rad } else { t };
                let rgn = CreateRoundRectRgn(l, top, rr + 1, b + 1, rad, rad);
                if wing_on {
                    let fl = (10.0 * s) as i32;
                    let wing = CreateRectRgn(l - fl, t, rr + fl + 1, t + fl + 1);
                    let _ = CombineRgn(rgn, rgn, wing, RGN_OR);
                    let _ = DeleteObject(wing);
                }
                SetWindowRgn(self.hwnd, rgn, false);
            }
        }
    }

    fn in_island(&self, p: (f32, f32)) -> bool {
        let r = self.island;
        let compact = (self.tucked || self.pill_mode == PillMode::Tucked) && !self.expanded;
        let top = if r.top <= TOP_GAP + 2.0 { 0.0 } else { r.top };
        let bot = if compact { r.top + (r.bottom - r.top).min(5.0) } else { r.bottom };
        p.0 >= r.left && p.0 <= r.right && p.1 >= top && p.1 <= bot
    }

    pub fn cursor_in_island(&self) -> bool {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let p = ((pt.x - self.win.0) as f32 / self.scale, (pt.y - self.win.1) as f32 / self.scale);
        self.in_island(p) || crate::web::contains(pt.x, pt.y)
    }

    fn client_pt(&self, lp: LPARAM) -> (f32, f32) {
        let x = (lp.0 & 0xffff) as i16 as f32;
        let y = ((lp.0 >> 16) & 0xffff) as i16 as f32;
        (x / self.scale, y / self.scale)
    }

    fn hot_at(&self, p: (f32, f32)) -> Option<(u32, HotKind)> {
        self.ui.prev_hot.iter().rev().find(|(r, _, k)| contains(*r, p) && *k != HotKind::Scroll).map(|(_, id, k)| (*id, *k))
    }

    fn scroll_at(&self, p: (f32, f32)) -> bool {
        self.ui.prev_hot.iter().any(|(r, _, k)| contains(*r, p) && matches!(k, HotKind::Scroll | HotKind::Text))
    }

    fn click(&mut self, p: (f32, f32)) {
        if !self.in_island(p) {
            return;
        }
        if !self.expanded {
            if self.stowed {
                self.stowed = false;
                self.tucked = false;
                if self.cfg.hover_mode != 0 {
                    self.set_expanded(true);
                }
                return;
            }
            match self.pill_mode {
                PillMode::Idle | PillMode::Music if contains(self.pill_weather_r, p) => {
                    self.set_tab(Tab::Weather);
                    self.set_expanded(true);
                    return;
                }
                PillMode::Water => {
                    let ps = self.cfg.pill_scale.clamp(70, 160) as f32 / 100.0;
                    if p.0 >= self.island.right - 88.0 * ps {
                        self.drink_glass();
                        self.flash(&format!("Harika! ({}/{})", self.health.glasses, self.health.goal), '\u{E73E}');
                        return;
                    }
                    self.water_alert = None;
                    self.set_tab(Tab::Water);
                    self.set_expanded(true);
                    return;
                }
                PillMode::LowBat => {
                    self.lowbat = None;
                    self.set_tab(Tab::Device);
                    self.set_expanded(true);
                    return;
                }
                PillMode::Goal => {
                    self.goal_alert = None;
                    self.set_tab(Tab::Sport);
                    self.set_expanded(true);
                    return;
                }
                PillMode::Peek if self.peek_action.is_some() => {
                    self.peek = None;
                    match self.peek_action.take() {
                        // Giriş kodu pano geçmişine yazılmaz.
                        Some(a) if a.starts_with("kopya:") => {
                            crate::clip::set_secret_text(&a[6..]);
                            self.flash("Kod kopyalandı", '\u{E8C8}');
                        }
                        Some(a) => platform::open(&a),
                        None => {}
                    }
                    return;
                }
                PillMode::Recording => {
                    self.toggle_recording();
                    return;
                }
                PillMode::Meeting => {
                    if let Some(l) = self.meeting_now().and_then(|m| m.link) {
                        platform::open(&l);
                        return;
                    }
                    self.set_tab(Tab::Agenda);
                }
                PillMode::Job => {
                    if let Some(d) = crate::extras::downloads_dir() {
                        if self.shared.jobs.lock().unwrap().iter().any(|j| j.kind == crate::extras::JobKind::Download) {
                            platform::open(&d.to_string_lossy());
                            return;
                        }
                    }
                }
                _ => {}
            }
            self.set_expanded(true);
            return;
        }
        if let Some(f) = self.ui.focus {
            let on_field = self.ui.prev_hot.iter().any(|(r, id, k)| *k == HotKind::Text && *id == f && contains(*r, p));
            if !on_field {
                self.set_focus(None);
            }
        }
        self.ui.click = Some(p);
    }

    fn hide_for_capture(&mut self, mode: u8, delay_ms: u32) {
        self.capture_mode = Some(mode);
        self.hovered = false;
        self.set_expanded(false);
        unsafe {
            let _ = KillTimer(self.hwnd, T_HOVER);
            let _ = KillTimer(self.hwnd, T_COLLAPSE);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            SetTimer(self.hwnd, T_CAPTURE, delay_ms, None);
        }
    }

    pub fn start_capture(&mut self, mode: u8, delay_ms: u32) {
        self.snip_purpose = 0;
        self.hide_for_capture(mode, delay_ms.max(220));
    }

    pub fn start_tool(&mut self, purpose: u8) {
        self.snip_purpose = purpose;
        self.hide_for_capture(if purpose == 3 { 3 } else { 0 }, 220);
    }

    pub fn toggle_recording(&mut self) {
        if let Some(r) = &self.recorder {
            r.stop();
            return;
        }
        if !crate::tools::capture_supported() {
            self.notify_user("Ekran kaydı", "Bu Windows sürümü ekran kaydını desteklemiyor", '\u{E783}');
            return;
        }
        let hm = unsafe { MonitorFromPoint(POINT { x: self.anchor.0, y: self.anchor.1 }, MONITOR_DEFAULTTONEAREST) };
        self.set_expanded(false);
        self.recorder = Some(crate::tools::start_recording(self.shared.clone(), hm, self.cfg.rec_audio));
        self.apply_capture_affinity();
        self.pill_pick = Some(PillMode::Recording);
        self.dirty = true;
    }

    pub fn apply_capture_affinity(&self) {
        unsafe {
            let a = if self.cfg.hide_in_capture || self.recorder.is_some() { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
            let _ = SetWindowDisplayAffinity(self.hwnd, a);
        }
    }

    pub fn make_qr(&mut self) {
        let text = crate::clip::get_text().unwrap_or_default();
        let text = text.trim().to_string();
        if text.is_empty() {
            self.notify_user("QR oluştur", "Önce bir yazı ya da bağlantı kopyala", '\u{ED14}');
            return;
        }
        match crate::tools::qr_encode(&text) {
            Some((w, cells)) => self.qr_view = Some((text, w, cells)),
            None => self.notify_user("QR oluştur", "Yazı QR için çok uzun", '\u{E783}'),
        }
    }

    fn do_capture(&mut self) {
        let Some(mode) = self.capture_mode.take() else { return };
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mon = crate::capture::monitor_of(pt);
        let virt = crate::capture::virtual_rect().unwrap_or(mon);
        match mode {
            3 => {
                if let Some(shot) = crate::capture::grab(virt) {
                    crate::capture::start_pick(self.hwnd, virt, shot);
                    return;
                }
            }
            0 => {
                if let Some(shot) = crate::capture::grab(virt) {
                    crate::capture::start_area(self.hwnd, virt, shot);
                    return;
                }
            }
            1 => {
                if let Some(s) = crate::capture::grab(mon) {
                    self.saved_shot(crate::capture::save(&s));
                }
            }
            _ => {
                let fg = unsafe {
                    let cand = self.prev_foreground;
                    if !cand.0.is_null() && cand != self.hwnd && IsWindowVisible(cand).as_bool() && !IsIconic(cand).as_bool() {
                        cand
                    } else {
                        let cur = GetForegroundWindow();
                        if !cur.0.is_null() && cur != self.hwnd && IsWindowVisible(cur).as_bool() && !IsIconic(cur).as_bool() {
                            cur
                        } else {
                            HWND::default()
                        }
                    }
                };
                let r = (!fg.0.is_null()).then(|| crate::capture::window_rect(fg)).flatten().unwrap_or(mon);
                if let Some(s) = crate::capture::grab(r) {
                    self.saved_shot(crate::capture::save(&s));
                }
            }
        }
        self.apply_visibility();
    }

    fn saved_shot(&mut self, path: Option<String>) {
        self.apply_visibility();
        self.shots = crate::capture::recent(8);
        match path {
            Some(_) => self.notify_user("Ekran görüntüsü", "Kaydedildi ve panoya kopyalandı", '\u{E722}'),
            None => self.notify_user("Ekran görüntüsü", "Kaydedilemedi", '\u{E783}'),
        }
    }

    fn check_fullscreen(&mut self) {
        let mon = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
        let fs_app = platform::fullscreen_app(self.hwnd, mon) && unsafe { GetForegroundWindow() } != crate::web::host();
        let hide_app = !self.cfg.hide_apps.is_empty() && crate::extras::foreground_exe().map(|e| self.cfg.hide_apps.contains(&e)).unwrap_or(false);
        if hide_app != self.hidden_app {
            self.hidden_app = hide_app;
            self.apply_visibility();
        }
        let fs = self.cfg.hide_fullscreen && fs_app;
        if fs != self.hidden_fs {
            self.hidden_fs = fs;
            self.apply_visibility();
        } else if (!fs || self.fs_alert_active()) && !self.user_hidden && !self.is_hidden() && self.last_topmost.elapsed().as_secs() >= 2 && self.ui.focus.is_none() {
            self.last_topmost = Instant::now();
            unsafe {
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            }
        }
    }

    pub fn fs_alert_active(&self) -> bool {
        if !self.cfg.fs_alerts {
            return false;
        }
        let water = self.water_alert.map(|t| t.elapsed().as_millis() < crate::water::WATER_ALERT_MS).unwrap_or(false);
        let lowbat = self.lowbat.as_ref().map(|b| b.3.elapsed().as_millis() < crate::water::LOWBAT_MS).unwrap_or(false);
        let goal = self.goal_alert.as_ref().map(|g| g.at.elapsed().as_millis() < crate::water::GOAL_ALERT_MS).unwrap_or(false);
        water || lowbat || goal
    }

    pub fn is_hidden(&self) -> bool {
        if self.capture_mode.is_some() || crate::capture::active() {
            return true;
        }
        let alert_override = self.fs_alert_active() && !self.expanded;
        (self.hidden_fs && !alert_override)
            || (self.hidden_app && !alert_override)
            || (self.game && !alert_override)
            || self.user_hidden
    }

    pub fn apply_visibility(&mut self) {
        let alert_override = self.fs_alert_active() && !self.expanded;
        let hide = self.is_hidden();
        unsafe {
            if hide {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                if alert_override {
                    let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
                }
                self.dirty = true;
            }
        }
    }

    fn tick(&mut self) {
        self.recover_gfx();
        self.check_fullscreen();
        self.notes.maybe_save(false);
        self.clips.save();

        for r in self.notices.due() {
            self.notify_user("Hatırlatıcı", &r.text, '\u{E823}');
        }
        for t in self.tasks.due() {
            self.notify_user("Görev zamanı", &t, '\u{E787}');
        }
        let mut done_cds = Vec::new();
        for c in &mut self.cds {
            if c.check_done() {
                done_cds.push((c.id, c.total));
            }
        }
        let multi = self.cds.len() > 1;
        for (id, total) in done_cds {
            let dur = crate::stores::fmt_clock(total, false);
            let title = if multi { format!("Zamanlayıcı #{id}") } else { "Zamanlayıcı".to_string() };
            self.notify_user(&title, &format!("Süre doldu ({dur})"), '\u{E916}');
            if self.cfg.sounds {
                platform::sound(1);
            }
        }

        self.health.roll();
        let idle = platform::idle_secs();
        if idle > 300.0 {
            self.active_since = Instant::now();
        }
        if self.cfg.health_on {
            let we = self.health.water_every;
            if we > 0 && self.water_last.elapsed() > Duration::from_secs(we as u64 * 60) && idle < 120.0 {
                self.water_last = Instant::now();
                self.trigger_water_alert(false);
            }
            let ba = self.health.break_after;
            if ba > 0 && self.active_since.elapsed() > Duration::from_secs(ba as u64 * 60) && self.break_last.elapsed() > Duration::from_secs(ba as u64 * 60) {
                self.break_last = Instant::now();
                let m = self.active_since.elapsed().as_secs() / 60;
                self.notify_user("Mola", &format!("{m} dakikadır ekran başındasın. Kalk, gerin, uzağa bak."), '\u{E7BA}');
            }
        }

        self.check_goals();
        self.tick_extras();
        if self.expanded && self.tab == Tab::Device && chrono::Timelike::second(&chrono::Local::now()).is_multiple_of(10) {
            let _ = self.quick_tx.send(QuickCmd::Refresh);
        }

        if let Some((p, ch)) = platform::battery() {
            if p <= 20 && !ch && !self.battery_warned {
                self.battery_warned = true;
                self.trigger_lowbat("Laptop", p, false, false);
            } else if ch || p > 25 {
                self.battery_warned = false;
            }
        }
        let bt_low: Vec<(String, u8)> = {
            let q = self.shared.quick.lock().unwrap();
            let mut out = Vec::new();
            for d in &q.bt_devices {
                if d.connected {
                    if let Some(b) = d.battery {
                        out.push((d.name.clone(), b));
                    }
                }
            }
            out
        };
        for (name, b) in bt_low {
            if b <= 20 && !self.bt_warned.contains(&name) {
                self.bt_warned.push(name.clone());
                self.trigger_lowbat(&name, b, true, false);
            } else if b > 25 {
                self.bt_warned.retain(|x| x != &name);
            }
        }

        if self.cfg.weather_alerts {
            let alerts = self.shared.weather.lock().unwrap().alerts.clone();
            let day = chrono::Local::now().format("%Y-%m-%d").to_string();
            for (k, msg) in alerts {
                let key = format!("{day}:{k}");
                if !self.alerted.contains(&key) {
                    self.alerted.push(key);
                    self.notify_user("Hava durumu uyarısı", &msg, '\u{E753}');
                }
            }
        }

        self.tick_new();
        let can_show = !self.hidden_fs && !self.hidden_app && !self.user_hidden && !self.game && self.capture_mode.is_none() && !crate::capture::active();
        if can_show {
            unsafe {
                if !IsWindowVisible(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
        let in_any = self.cursor_in_island();
        if !self.expanded && !self.hovered && can_show && self.drag.is_none() {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let mon = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
            let near_x = (pt.x - self.anchor.0).abs() <= (64.0 * self.scale) as i32;
            let near_y = pt.y >= mon.top && pt.y <= mon.top + 2;
            if near_x && near_y {
                self.stowed = false;
                self.tucked = false;
                self.hovered = true;
                unsafe {
                    let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
                }
                self.on_hover_enter();
            }
        }
        if self.hovered && !in_any && self.drag.is_none() && self.ui.active.is_none() {
            self.hovered = false;
            self.tracking = false;
            self.ui.mouse = None;
            unsafe {
                let _ = KillTimer(self.hwnd, T_HOVER);
            }
            self.schedule_collapse();
        }
        if self.expanded && self.cfg.auto_collapse && !self.pinned && self.drag.is_none() && self.ui.active.is_none() && !in_any {
            let fg = unsafe { GetForegroundWindow() };
            if self.ui.focus.is_some() && fg != self.hwnd && fg != crate::web::host() {
                self.set_focus(None);
            }
            if self.ui.focus.is_none() && self.last_interaction.elapsed().as_millis() >= self.cfg.collapse_delay.max(200) as u128 {
                self.set_expanded(false);
            }
        }
        if self.cfg.auto_hide && !self.expanded && !self.hovered && !self.tucked && self.peek.is_none() && self.drag.is_none() && self.activities().is_empty() {
            if self.last_interaction.elapsed() > Duration::from_secs(self.cfg.auto_hide_delay.max(1) as u64) {
                self.tucked = true;
            }
        } else if !self.cfg.auto_hide && !self.stowed {
            self.tucked = false;
        }
        if self.peek.as_ref().map(|p| p.1.elapsed().as_millis() > 4600).unwrap_or(false) {
            self.peek = None;
        }
        self.dirty = true;
    }

    fn on_hover_enter(&mut self) {
        self.last_interaction = Instant::now();
        unsafe {
            let _ = KillTimer(self.hwnd, T_COLLAPSE);
            let fg = GetForegroundWindow();
            if !fg.0.is_null() && fg != self.hwnd && IsWindowVisible(fg).as_bool() && !IsIconic(fg).as_bool() {
                self.prev_foreground = fg;
            }
        }
        if self.stowed {
            self.stowed = false;
            self.tucked = false;
        } else if self.tucked {
            self.tucked = false;
        }
        let interactive_alert = matches!(self.pill_mode, PillMode::Water | PillMode::LowBat | PillMode::Goal);
        if !self.expanded && self.cfg.hover_mode == 0 && !interactive_alert {
            unsafe {
                SetTimer(self.hwnd, T_HOVER, self.cfg.hover_delay.max(10), None);
            }
        }
    }

    pub fn schedule_collapse(&mut self) {
        if self.expanded && self.cfg.auto_collapse && !self.pinned && self.drag.is_none() {
            let typing = self.ui.focus.is_some() && unsafe { GetForegroundWindow() } == self.hwnd;
            if !typing {
                unsafe {
                    SetTimer(self.hwnd, T_COLLAPSE, self.cfg.collapse_delay.max(50), None);
                }
            }
        }
    }

    pub fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_MOUSEACTIVATE => {
                return Some(LRESULT(if self.ui.focus.is_some() { MA_ACTIVATE } else { MA_NOACTIVATE } as isize));
            }
            WM_DPICHANGED => {
                let now = Instant::now();
                if now.duration_since(self.dpi_burst.0) > Duration::from_secs(2) {
                    self.dpi_burst = (now, 0);
                }
                self.dpi_burst.1 += 1;
                if self.dpi_burst.1 <= 4 {
                    self.place_window();
                }
                return Some(LRESULT(0));
            }
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) == 0 {
                    let fg = unsafe { GetForegroundWindow() };
                    let mut pid = 0u32;
                    unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)); }
                    let snip = crate::audio::process_name(pid).map(|p| matches!(p.to_lowercase().as_str(), "screenclippinghost" | "snippingtool")).unwrap_or(false);
                    if fg != crate::web::host() && !snip {
                        if self.ui.focus.is_some() {
                            self.set_focus(None);
                        }
                        if !self.cursor_in_island() {
                            self.schedule_collapse();
                        }
                    }
                }
                return None;
            }
            WM_APP_DATA => {
                self.drain_events();
                self.dirty = true;
            }
            WM_CAPTURECHANGED => {
                self.ui.down = false;
                self.ui.active = None;
                self.ui.sb_grab = None;
                if self.drag.take().is_some_and(|d| d.moved) {
                    self.cfg.pos = Some(self.anchor);
                    self.save_cfg();
                }
                self.dirty = true;
            }
            WM_MOUSEMOVE => {
                let p = self.client_pt(lp);
                self.ui.mouse = Some(p);
                if !self.tracking {
                    self.tracking = true;
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                if let Some(d) = &mut self.drag {
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                    }
                    let (dx, dy) = (pt.x - d.start_cursor.x, pt.y - d.start_cursor.y);
                    let thresh = if self.expanded { 5 } else { 11 };
                    if !d.moved && (dx.abs() > thresh || dy.abs() > thresh) {
                        d.moved = true;
                    }
                    if d.moved {
                        d.samples.push((Instant::now(), pt.y));
                        if d.samples.len() > 8 {
                            d.samples.remove(0);
                        }
                        self.anchor = (d.start_anchor.0 + dx, d.start_anchor.1 + dy);
                        self.place_window();
                    }
                }
                let inside = self.in_island(p);
                if inside != self.hovered {
                    self.hovered = inside;
                    if inside {
                        self.on_hover_enter();
                    } else {
                        self.last_interaction = Instant::now();
                        unsafe {
                            let _ = KillTimer(self.hwnd, T_HOVER);
                        }
                        self.schedule_collapse();
                    }
                }
                self.dirty = true;
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.ui.mouse = None;
                self.hovered = false;
                self.last_interaction = Instant::now();
                self.update_over_max();
                unsafe {
                    let _ = KillTimer(self.hwnd, T_HOVER);
                }
                self.schedule_collapse();
                self.dirty = true;
            }
            WM_LBUTTONDOWN => {
                let p = self.client_pt(lp);
                self.ui.down = true;
                self.ui.press = Some(p);
                unsafe {
                    let _ = KillTimer(self.hwnd, T_HOVER);
                }
                if self.in_island(p) {
                    let hot = if self.expanded { self.hot_at(p) } else { None };
                    match hot {
                        Some((id, HotKind::Slider)) => {
                            self.ui.active = Some(id);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                        }
                        Some((id, HotKind::Text)) => {
                            let shift = unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
                            self.ui.active = Some(0x6000_0000 | id);
                            self.ui.text_press = Some((id, p, shift));
                            self.set_focus(Some(id));
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                        }
                        Some(_) => {}
                        None if !self.cfg.pos_locked && (self.expanded || !matches!(self.pill_mode, PillMode::Water | PillMode::LowBat | PillMode::Goal)) => {
                            let mut pt = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut pt);
                                SetCapture(self.hwnd);
                            }
                            self.drag = Some(Drag { start_cursor: pt, start_anchor: self.anchor, moved: false, samples: Vec::new() });
                        }
                        None => {}
                    }
                }
                self.dirty = true;
            }
            WM_LBUTTONDBLCLK => {
                let p = self.client_pt(lp);
                self.ui.dbl = true;
                self.ui.down = true;
                self.ui.press = Some(p);
                if self.in_island(p) && self.expanded {
                    if let Some((id, HotKind::Text)) = self.hot_at(p) {
                        self.ui.active = Some(0x6800_0000 | id);
                        self.ui.text_dbl = Some((id, p));
                        self.set_focus(Some(id));
                        self.dirty = true;
                    }
                }
            }
            WM_LBUTTONUP => {
                let p = self.client_pt(lp);
                self.ui.down = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if self.ui.active.take().is_some() {
                    self.ui.sb_grab = None;
                    self.dirty = true;
                    return Some(LRESULT(0));
                }
                match self.drag.take() {
                    Some(d) if d.moved && flick_up(&d.samples, self.scale) => {
                        self.anchor = d.start_anchor;
                        self.place_window();
                        self.stowed = true;
                        self.tucked = true;
                        self.set_expanded(false);
                    }
                    Some(d) if d.moved => {
                        let mon = platform::monitor_rect_at(self.anchor.0, self.anchor.1);
                        let def_x = (mon.left + mon.right) / 2;
                        let snap = (40.0 * self.scale) as i32;
                        if (self.anchor.0 - def_x).abs() < snap && self.anchor.1 - mon.top < snap * 2 {
                            self.anchor = (def_x, mon.top + (TOP_GAP * self.scale) as i32);
                            self.place_window();
                        }
                        self.cfg.pos = Some(self.anchor);
                        self.save_cfg();
                    }
                    _ => self.click(p),
                }
                self.dirty = true;
            }
            WM_RBUTTONUP => {
                let p = self.client_pt(lp);
                if self.in_island(p) {
                    if self.expanded && self.hot_at(p).is_some() {
                        self.ui.rclick = Some(p);
                    } else {
                        self.context_menu();
                    }
                    self.dirty = true;
                }
            }
            WM_MBUTTONUP => self.center_top(),
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL if crate::web::contains((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32) => {
                crate::web::forward_wheel(msg, wp, lp);
                return Some(LRESULT(0));
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
                let mut pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut pt);
                }
                let p = (pt.x as f32 / self.scale, pt.y as f32 / self.scale);
                if self.expanded && self.scroll_at(p) {
                    self.ui.wheel = Some((p, delta));
                } else if !self.expanded && self.activities().len() > 1 {
                    let acts = self.activities();
                    let cur = acts.iter().position(|a| *a == self.pill_mode).unwrap_or(0) as i32;
                    let n = acts.len() as i32;
                    let next = (cur + if delta < 0.0 { 1 } else { -1 }).rem_euclid(n);
                    self.pill_pick = Some(acts[next as usize]);
                } else if self.cfg.wheel_volume && !self.expanded {
                    if let Some((v, m)) = self.volume.change(delta * 0.02) {
                        self.vol = Some((v, m, Instant::now()));
                        unsafe {
                            SetTimer(self.hwnd, T_TRANSIENT, 1550, None);
                        }
                    }
                }
                self.dirty = true;
            }
            crate::hooks::WM_APP_KEYCAP => {
                if self.ui.focus == Some(ID_KEYCAP) {
                    self.keycap_key(wp.0 as u16);
                    self.dirty = true;
                }
                return Some(LRESULT(0));
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if self.ui.focus == Some(ID_KEYCAP) => {
                self.keycap_key(wp.0 as u16);
                self.dirty = true;
                return Some(LRESULT(0));
            }
            WM_SYSCHAR | WM_CHAR if self.ui.focus == Some(ID_KEYCAP) => {
                return Some(LRESULT(0));
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                if vk == VK_ESCAPE.0 {
                    if self.ui.focus.is_some() && self.tab != Tab::Find {
                        self.set_focus(None);
                    } else {
                        self.set_expanded(false);
                    }
                } else if let Some(f) = self.ui.focus {
                    if self.tab == Tab::Find && (vk == VK_UP.0 || vk == VK_DOWN.0) {
                        let n = self.search_results.len().max(1);
                        self.search_sel = if vk == VK_UP.0 { (self.search_sel + n - 1) % n } else { (self.search_sel + 1) % n };
                    } else if let Some(b) = self.edits.get_mut(&f) {
                        b.key(vk, ctrl, shift);
                    }
                    self.ui.caret_on = true;
                    self.last_interaction = Instant::now();
                }
                self.dirty = true;
            }
            WM_CHAR => {
                let u = wp.0 as u16;
                if let Some(f) = self.ui.focus {
                    let ch = if (0xD800..0xDC00).contains(&u) {
                        self.high_surrogate = Some(u);
                        None
                    } else if (0xDC00..0xE000).contains(&u) {
                        self.high_surrogate.take().and_then(|h| char::decode_utf16([h, u]).next().and_then(|r| r.ok()))
                    } else {
                        char::from_u32(u as u32)
                    };
                    if let (Some(c), Some(b)) = (ch, self.edits.get_mut(&f)) {
                        b.char_in(c);
                    }
                    self.last_interaction = Instant::now();
                    self.dirty = true;
                }
            }
            WM_HOTKEY => {
                match wp.0 as i32 {
                    HK_SEARCH => {
                        if self.expanded && self.tab == Tab::Find {
                            self.set_expanded(false);
                        } else {
                            self.user_hidden = false;
                            self.stowed = false;
                            self.tucked = false;
                            self.apply_visibility();
                            self.set_tab(Tab::Find);
                            self.set_expanded(true);
                            self.edit_mut(crate::pages::ID_SEARCH, false).clear();
                            self.set_focus(Some(crate::pages::ID_SEARCH));
                        }
                    }
                    HK_CAPTURE => self.start_capture(0, 200),
                    HK_RECORD => self.toggle_recording(),
                    HK_PICK => self.start_tool(3),
                    HK_OCR => self.start_tool(1),
                    HK_HIDE => {
                        if self.user_hidden || self.stowed {
                            self.user_hidden = false;
                            self.stowed = false;
                            self.tucked = false;
                            self.apply_visibility();
                        } else {
                            self.set_expanded(false);
                            self.stowed = true;
                            self.tucked = true;
                        }
                    }
                    HK_GAME => {
                        let g = !self.game;
                        self.set_game(g);
                    }
                    HK_ASK => {
                        if self.expanded && self.tab == Tab::Assist && self.cfg.ai_mode == 1 {
                            self.set_expanded(false);
                        } else {
                            self.user_hidden = false;
                            self.stowed = false;
                            self.tucked = false;
                            self.apply_visibility();
                            self.cfg.ai_mode = 1;
                            self.set_tab(Tab::Assist);
                            self.set_expanded(true);
                            self.set_focus(Some(crate::pages::ID_ASK));
                        }
                    }
                    _ => {}
                }
                self.dirty = true;
            }
            WM_TIMER => match wp.0 {
                T_TICK => self.tick(),
                T_COLLAPSE => unsafe {
                    let _ = KillTimer(self.hwnd, T_COLLAPSE);
                    if !self.cursor_in_island() && !self.pinned && self.drag.is_none() && self.ui.active.is_none() {
                        self.set_expanded(false);
                    }
                },
                T_HOVER => unsafe {
                    let _ = KillTimer(self.hwnd, T_HOVER);
                    let interactive_alert = matches!(self.pill_mode, PillMode::Water | PillMode::LowBat | PillMode::Goal);
                    if self.cursor_in_island() && self.drag.is_none() && !interactive_alert && !(GetKeyState(VK_LBUTTON.0 as i32) < 0) {
                        self.set_expanded(true);
                    }
                },
                T_TRANSIENT => unsafe {
                    let _ = KillTimer(self.hwnd, T_TRANSIENT);
                    if self.peek.as_ref().map(|p| p.1.elapsed().as_millis() >= 4500).unwrap_or(false) {
                        self.peek = None;
                    }
                    if self.water_alert.map(|t| t.elapsed().as_millis() >= crate::water::WATER_ALERT_MS).unwrap_or(false) && !(self.hovered && self.pill_mode == PillMode::Water) {
                        self.water_alert = None;
                    }
                    if self.lowbat.as_ref().map(|b| b.3.elapsed().as_millis() >= crate::water::LOWBAT_MS).unwrap_or(false) {
                        self.lowbat = None;
                    }
                    if self.goal_alert.as_ref().map(|g| g.at.elapsed().as_millis() >= crate::water::GOAL_ALERT_MS).unwrap_or(false) {
                        self.goal_alert = None;
                    }
                    self.apply_visibility();
                    self.last_interaction = Instant::now();
                    self.dirty = true;
                },
                T_BLINK => {
                    self.ui.caret_on = !self.ui.caret_on;
                    self.dirty = true;
                }
                T_LAYOUT => {
                    unsafe {
                        let _ = KillTimer(self.hwnd, T_LAYOUT);
                    }
                    let l = crate::extras::layout_name();
                    if !l.is_empty() && l != self.layout {
                        self.layout = l.clone();
                        if self.cfg.key_notices {
                            self.flash(&format!("Klavye: {l}"), '\u{E765}');
                        }
                    }
                }
                T_WEB => {
                    if !crate::web::visible() {
                        unsafe {
                            let _ = KillTimer(self.hwnd, T_WEB);
                        }
                        self.web_timer = false;
                    } else if !self.cursor_in_island() && self.expanded && self.cfg.auto_collapse && !self.pinned {
                        let fg = unsafe { GetForegroundWindow() };
                        if fg != crate::web::host() && fg != self.hwnd {
                            self.set_expanded(false);
                        }
                    }
                }
                T_CAPTURE => {
                    unsafe {
                        let _ = KillTimer(self.hwnd, T_CAPTURE);
                    }
                    self.do_capture();
                }
                _ => {}
            },
            crate::capture::WM_APP_SNIP => {
                self.apply_visibility();
                if wp.0 == 1 {
                    if let Some([r, g, b]) = crate::capture::take_color() {
                        let hex = format!("#{r:02X}{g:02X}{b:02X}");
                        crate::clip::set_text(&hex);
                        self.notify_user("Renk kopyalandı", &format!("{hex} · rgb({r}, {g}, {b})"), '\u{E790}');
                    }
                } else {
                    let res = crate::capture::take_result();
                    let purpose = std::mem::take(&mut self.snip_purpose);
                    match (res, purpose) {
                        (Some(s), 1) => {
                            self.flash("Metin okunuyor…", '\u{E8D2}');
                            crate::tools::ocr(self.shared.clone(), s);
                        }
                        (Some(s), 2) => match crate::tools::qr_decode(&s) {
                            Some(t) => {
                                crate::clip::set_text(&t);
                                if t.starts_with("http://") || t.starts_with("https://") {
                                    self.notify_action("QR: bağlantı", &format!("{t} · açmak için tıkla"), '\u{ED14}', t.clone());
                                } else {
                                    self.notify_user("QR okundu, kopyalandı", &t, '\u{ED14}');
                                }
                            }
                            None => self.notify_user("QR bulunamadı", "Seçtiğin alanda okunabilir bir QR kod yok", '\u{ED14}'),
                        },
                        (Some(s), _) => self.saved_shot(crate::capture::save(&s)),
                        (None, _) => {}
                    }
                }
            }
            crate::audio::WM_APP_VOL => {
                if self.cfg.osd && !self.expanded {
                    self.vol = Some((wp.0 as f32 / 1000.0, lp.0 != 0, Instant::now()));
                    self.bright_osd = None;
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 1550, None);
                    }
                }
                self.dirty = true;
            }
            crate::extras::WM_APP_BRIGHT => {
                if self.cfg.osd && !self.expanded {
                    self.bright_osd = Some((wp.0 as f32 / 100.0, Instant::now()));
                    self.vol = None;
                    unsafe {
                        SetTimer(self.hwnd, T_TRANSIENT, 1550, None);
                    }
                }
                if let Some(b) = self.shared.quick.lock().unwrap().brightness.as_mut() {
                    *b = wp.0 as u8;
                }
                self.dirty = true;
            }
            WM_INPUT => {
                self.raw_key(lp);
                return None;
            }
            WM_CLIPBOARDUPDATE => {
                if self.clips.capture(self.cfg.clip_secret_keep) {
                    self.dirty = true;
                }
            }
            WM_APP_TRAY => {
                let ev = (lp.0 & 0xffff) as u32;
                if ev == WM_LBUTTONUP {
                    if self.user_hidden {
                        self.user_hidden = false;
                        self.apply_visibility();
                    }
                    let e = !self.expanded;
                    self.set_expanded(e);
                    if e {
                        self.pinned = true;
                    }
                } else if ev == WM_RBUTTONUP {
                    self.context_menu();
                }
                self.dirty = true;
            }
            crate::dnd::WM_APP_DRAG | crate::dnd::WM_APP_DROP | crate::preview::WM_APP_PREVIEW | crate::dock::WM_APP_DOCKKEY | crate::dock::WM_APP_DOCKSAVE | crate::dockpop::WM_APP_DOCKCMD | crate::panel::WM_APP_PANEL | crate::WM_APP_OPENTAB | crate::WM_APP_QUIT => {
                self.handle_new(msg, wp, lp);
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                if msg == WM_SETTINGCHANGE && wp.0 == SPI_SETDESKWALLPAPER.0 as usize && self.cfg.wall_accent {
                    crate::extras::refresh_wall_async();
                }
                self.place_window();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn fit_scale(scale: f32, mon: RECT) -> f32 {
    let mw = (mon.right - mon.left).max(320) as f32;
    let mh = (mon.bottom - mon.top).max(240) as f32;
    scale.min(mw / CANVAS_W).min(mh / CANVAS_H).max(0.5)
}

fn flick_up(samples: &[(Instant, i32)], scale: f32) -> bool {
    let (Some(first), Some(last)) = (samples.iter().find(|s| s.0.elapsed().as_millis() <= 110), samples.last()) else { return false };
    let dt = last.0.duration_since(first.0).as_secs_f32();
    if dt < 0.01 {
        return false;
    }
    let vy = (last.1 - first.1) as f32 / dt / scale;
    vy < -1600.0 && last.0.elapsed().as_millis() < 70
}

fn default_anchor() -> (i32, i32) {
    unsafe {
        let m = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut mi);
        let r = mi.rcMonitor;
        let dpi = platform::monitor_dpi_at(r.left + 1, r.top + 1) as f32 / 96.0;
        ((r.left + r.right) / 2, r.top + (TOP_GAP * dpi) as i32)
    }
}

pub fn key_label(m: u32, vk: u32) -> String {
    let mut s = String::new();
    if m & MOD_CONTROL.0 != 0 { s.push_str("Ctrl+"); }
    if m & MOD_ALT.0 != 0 { s.push_str("Alt+"); }
    if m & MOD_SHIFT.0 != 0 { s.push_str("Shift+"); }
    if m & MOD_WIN.0 != 0 { s.push_str("Win+"); }
    let name = match vk {
        0x05 => "Fare 4 (yan tuş)".into(),
        0x06 => "Fare 5 (yan tuş)".into(),
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(|c| c.to_string()).unwrap_or_default(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x20 => "Space".into(),
        _ => unsafe {
            let sc = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
            let ext = matches!(vk, 0x21..=0x2E | 0x5B..=0x5D | 0x6F | 0x90);
            let lp = ((sc as i32) << 16) | if ext { 1 << 24 } else { 0 };
            let mut buf = [0u16; 32];
            let n = GetKeyNameTextW(lp, &mut buf);
            if n > 0 { String::from_utf16_lossy(&buf[..n as usize]) } else { format!("0x{vk:02X}") }
        },
    };
    s.push_str(&name);
    s
}
