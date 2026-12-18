#![windows_subsystem = "windows"]

mod ai;
mod anim;
mod app;
mod app2;
mod audio;
mod capture;
mod clip;
mod config;
mod convert;
mod dnd;
mod dock;
mod dockpop;
mod extras;
mod fences;
mod marquee;
mod fps;
mod ics;
mod gfx;
mod hooks;
mod img;
mod media;
mod pages;
mod pages2;
mod pages3;
mod pages4;
mod pages5;
mod preview;
mod quick2;
mod screentime;
mod updater;
mod wallpaper;
mod winnotif;
mod i18n;
mod i18n_en;
mod platform;
mod scores;
mod search;
mod stores;
mod sysmon;
mod taskmgr;
mod text;
mod theme;
mod tools;
mod ui;
mod weather;
mod web;
mod widgets;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_DATA: u32 = WM_APP + 1;
pub const WM_APP_TRAY: u32 = WM_APP + 2;
pub const WM_APP_QUIT: u32 = WM_APP + 40;
pub const WM_APP_OPENTAB: u32 = WM_APP + 41;

pub enum AppEvent {
    DownloadDone(String, String),
    Privacy(String, char),
    OcrDone(String),
    RecDone(Option<String>),
    Info(String),
    Converted(String, String),
}

pub struct Shared {
    pub media: Mutex<media::MediaInfo>,
    pub sys: Mutex<sysmon::SysInfo>,
    pub scores: Mutex<scores::Scores>,
    pub cfg: Mutex<config::Config>,
    pub sys_detail: AtomicBool,
    pub weather: Mutex<weather::Weather>,
    pub weather_refresh: AtomicBool,
    pub scores_refresh: AtomicBool,
    pub geo: Mutex<Option<Option<(String, f64, f64)>>>,
    pub ai: Mutex<ai::AiState>,
    pub search: Mutex<search::Index>,
    pub quick: Mutex<platform::QuickState>,
    pub jobs: Mutex<Vec<extras::Job>>,
    pub privacy: Mutex<extras::Privacy>,
    pub events: Mutex<Vec<AppEvent>>,
    pub calendar: Mutex<ics::Calendar>,
    pub cal_refresh: AtomicBool,
    pub usage: Mutex<screentime::Usage>,
    pub usage_clear: AtomicBool,
    pub winnotif: Mutex<winnotif::WinNotes>,
    pub winnotif_refresh: AtomicBool,
    pub winnotif_seen: Mutex<i64>,
    pub walls: Mutex<wallpaper::Walls>,
    pub update: Mutex<updater::UpdState>,
    pub update_check: AtomicBool,
}

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);

pub fn notify() {
    let h = HWND_RAW.load(Ordering::Relaxed);
    if h != 0 && !PENDING.swap(true, Ordering::AcqRel) {
        unsafe {
            let _ = PostMessageW(HWND(h as _), WM_APP_DATA, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn main_hwnd() -> HWND {
    HWND(HWND_RAW.load(Ordering::Relaxed) as _)
}

pub fn clear_pending() {
    PENDING.store(false, Ordering::Release);
}

thread_local! {
    static APP: RefCell<Option<app::App>> = const { RefCell::new(None) };
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let r = APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return None };
        a.as_mut().and_then(|app| app.handle(msg, wp, lp))
    });
    match r {
        Some(v) => v,
        None => unsafe {
            match msg {
                WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
                WM_DPICHANGED => LRESULT(0),
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        },
    }
}

fn started_at_boot() -> bool {
    std::env::args().any(|a| a == "--autostart") || unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } < 180_000
}

fn worker(boot: bool, boot_delay: u64, low: bool, f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        if low {
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            }
        }
        if boot && boot_delay > 0 {
            std::thread::sleep(std::time::Duration::from_secs(boot_delay));
        }
        f();
    });
}

fn main() -> Result<()> {
    unsafe {
        let updated = std::env::args().any(|a| a == "--updated");
        let mut tries = if updated { 40 } else { 1 };
        let _mutex = loop {
            let m = CreateMutexW(None, true, w!("Local\\Ada_DinamikAda_Tek"))?;
            if GetLastError() != ERROR_ALREADY_EXISTS {
                break m;
            }
            let _ = CloseHandle(m);
            tries -= 1;
            if tries == 0 {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        };
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(20));
            let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return };
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.starts_with("ada.old") && n.ends_with(".exe") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        });
        std::panic::set_hook(Box::new(|_| {
            let c = config::Config::load();
            dock::restore_taskbar(c.taskbar_saved);
            fences::emergency_restore();
        }));
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        windows::Win32::System::Ole::OleInitialize(None)?;

        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("AdaIsland");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: platform::app_icon(GetSystemMetrics(SM_CXICON)).unwrap_or_default(),
            hIconSm: platform::app_icon(GetSystemMetrics(SM_CXSMICON)).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            class,
            w!("Ada"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            hinst,
            None,
        )?;
        HWND_RAW.store(hwnd.0 as isize, Ordering::Relaxed);

        let cfg = config::Config::load();
        i18n::apply(cfg.lang);
        let shared = Arc::new(Shared {
            media: Mutex::new(Default::default()),
            sys: Mutex::new(Default::default()),
            scores: Mutex::new(Default::default()),
            cfg: Mutex::new(cfg.clone()),
            sys_detail: AtomicBool::new(false),
            weather: Mutex::new(Default::default()),
            weather_refresh: AtomicBool::new(false),
            scores_refresh: AtomicBool::new(false),
            geo: Mutex::new(None),
            ai: Mutex::new(Default::default()),
            search: Mutex::new(Default::default()),
            quick: Mutex::new(Default::default()),
            jobs: Mutex::new(Vec::new()),
            privacy: Mutex::new(Default::default()),
            events: Mutex::new(Vec::new()),
            calendar: Mutex::new(Default::default()),
            cal_refresh: AtomicBool::new(false),
            usage: Mutex::new(screentime::Usage::load()),
            usage_clear: AtomicBool::new(false),
            winnotif: Mutex::new(Default::default()),
            winnotif_refresh: AtomicBool::new(false),
            winnotif_seen: Mutex::new(config::load_json::<i64>("bildirim_okundu.json")),
            walls: Mutex::new(Default::default()),
            update: Mutex::new(Default::default()),
            update_check: AtomicBool::new(false),
        });

        let (tx, rx) = std::sync::mpsc::channel();
        {
            let boot = started_at_boot();
            let s = shared.clone();
            worker(boot, 0, false, move || media::run(s, rx));
            let s = shared.clone();
            worker(boot, 0, true, move || screentime::run(s));
            let s = shared.clone();
            worker(boot, 8, true, move || sysmon::run(s));
            let s = shared.clone();
            worker(boot, 10, false, move || extras::run(s));
            let s = shared.clone();
            worker(boot, 15, true, move || weather::run(s));
            let s = shared.clone();
            worker(boot, 20, true, move || scores::run(s));
            let s = shared.clone();
            worker(boot, 25, true, move || ics::run(s));
            if cfg.win_notifs {
                let s = shared.clone();
                worker(boot, 30, true, move || winnotif::run(s));
            }
            let s = shared.clone();
            worker(boot, 45, true, move || search::run(s));
            let s = shared.clone();
            worker(boot, 90, true, move || updater::run(s));
        }
        extras::watch_brightness(hwnd.0 as isize);
        let (qtx, qrx) = std::sync::mpsc::channel();
        {
            let s = shared.clone();
            std::thread::spawn(move || platform::quick_worker(s, qrx));
        }

        let app = app::App::new(hwnd, shared, tx, qtx, cfg)?;
        let mut app = app;
        if let Ok(k) = std::env::var("ADA_DEMO") {
            let (k, sub) = k.split_once(':').map(|(a, b)| (a.to_string(), b.parse::<u8>().ok())).unwrap_or((k.clone(), None));
            if let Some(t) = app::Tab::from_key(&k) {
                if let Some(s) = sub {
                    match t {
                        app::Tab::Media => app.cfg.media_mode = s,
                        app::Tab::Settings => app.cfg.settings_sub = s,
                        app::Tab::Assist => app.cfg.ai_mode = s,
                        _ => {}
                    }
                }
                app.set_tab(t);
                app.set_expanded(true);
                app.pinned = true;
            } else {
                app.dnd_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(600));
                match k.as_str() {
                    "charge" => app.charging = Some(std::time::Instant::now() + std::time::Duration::from_secs(60)),
                    "caps" => app.flash = Some(("Caps Lock açık".into(), '\u{E765}', std::time::Instant::now() + std::time::Duration::from_secs(60))),
                    "notch" => {
                        app.cfg.notch = true;
                        app.center_top();
                    }
                    "web" => {
                        app.cfg.web_service = "YouTube Music".into();
                        app.cfg.media_mode = 1;
                        app.set_tab(app::Tab::Media);
                        app.set_expanded(true);
                        app.pinned = true;
                    }
                    _ => {}
                }
            }
        }
        let frame_wait = app.gfx.frame_wait;
        APP.with(|a| *a.borrow_mut() = Some(app));
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        APP.with(|a| a.borrow_mut().as_mut().unwrap().request());

        let mut msg = MSG::default();
        const AMBIENT: std::time::Duration = std::time::Duration::from_millis(50);
        let mut last_frame = std::time::Instant::now();
        loop {
            let busy = APP.with(|a| a.borrow().as_ref().map(|x| x.needs_frame()).unwrap_or(false));
            let ambient = busy && APP.with(|a| a.borrow().as_ref().map(|x| x.ambient_only()).unwrap_or(false));
            if ambient {
                let wait = AMBIENT.saturating_sub(last_frame.elapsed());
                let r = MsgWaitForMultipleObjectsEx(None, wait.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                if r == WAIT_TIMEOUT {
                    last_frame = std::time::Instant::now();
                    APP.with(|a| {
                        if let Some(app) = a.borrow_mut().as_mut() {
                            app.frame();
                        }
                    });
                    continue;
                }
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return shutdown();
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                continue;
            }
            if busy {
                let r = MsgWaitForMultipleObjectsEx(Some(&[frame_wait]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                if r == WAIT_OBJECT_0 {
                    last_frame = std::time::Instant::now();
                    APP.with(|a| {
                        if let Some(app) = a.borrow_mut().as_mut() {
                            app.frame();
                        }
                    });
                    continue;
                }
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return shutdown();
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            } else {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return shutdown();
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn shutdown() -> Result<()> {
    fps::stop();
    dock::shutdown();
    web::shutdown();
    APP.with(|a| {
        if let Some(mut app) = a.borrow_mut().take() {
            app.cleanup();
        }
    });
    std::process::exit(0);
}
