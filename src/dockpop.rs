use crate::dock::Opts;
use crate::gfx::{inset, rect, rgba, Align, Gfx, Rect};
use crate::Shared;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_DOCKCMD: u32 = WM_APP + 52;
pub static DOCK_SHOWN: AtomicBool = AtomicBool::new(true);
static ASLEEP: AtomicBool = AtomicBool::new(false);

pub fn is_asleep() -> bool {
    ASLEEP.load(Ordering::Relaxed)
}

pub fn follow(shown: f32) {
    S.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(t) = s.as_mut().and_then(|st| st.tray.as_mut()) {
                if (t.shown - shown).abs() > 0.0005 {
                    t.slide(shown);
                }
            }
        }
    });
}

pub fn tray_rect() -> Option<RECT> {
    S.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().and_then(|st| st.tray.as_ref().map(|t| t.rect_px))))
}

/// Dock başka ekrana geçince saat kutusu da geçer.
pub fn relocate() {
    hide();
    S.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(st) = s.as_mut() {
                let o = st.o;
                if let Some(t) = st.tray.as_mut() {
                    t.place(&o);
                    t.draw(&st.shared, &o, true);
                }
            }
        }
    });
}

pub fn set_asleep(on: bool) {
    ASLEEP.store(on, Ordering::Relaxed);
    S.with(|s| {
        if let Ok(s) = s.try_borrow() {
            if let Some(t) = s.as_ref().and_then(|st| st.tray.as_ref()) {
                unsafe {
                    let _ = ShowWindow(t.hwnd, if on { SW_HIDE } else { SW_SHOWNOACTIVATE });
                }
            }
        }
    });
}
const WM_APP_APPS: u32 = WM_APP + 1;
const WM_APP_ICON: u32 = WM_APP + 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_APP_VSYNC: u32 = WM_APP + 53;
static ANIM: AtomicBool = AtomicBool::new(false);
static VSYNC_PENDING: AtomicBool = AtomicBool::new(false);
static PUMP: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
thread_local! {
    static LAST_FRAME: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

pub fn request_anim() {
    ANIM.store(true, Ordering::Release);
    let t = PUMP.get_or_init(|| {
        std::thread::spawn(|| loop {
            if !ANIM.load(Ordering::Acquire) {
                std::thread::park();
                continue;
            }
            if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_err() {
                std::thread::sleep(std::time::Duration::from_millis(7));
            }
            if !VSYNC_PENDING.swap(true, Ordering::AcqRel) {
                unsafe {
                    let _ = PostMessageW(crate::main_hwnd(), WM_APP_VSYNC, WPARAM(0), LPARAM(0));
                }
            }
        })
        .thread()
        .clone()
    });
    t.unpark();
}

pub fn on_vsync() {
    VSYNC_PENDING.store(false, Ordering::Release);
    let now = Instant::now();
    let dt = LAST_FRAME.with(|l| {
        let d = l.get().map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(1.0 / 60.0);
        l.set(Some(now));
        d.clamp(0.001, 0.05)
    });
    let a = crate::dock::anim_tick(dt);
    let b = S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return true };
        let Some(st) = s.as_mut() else { return false };
        let shared = st.shared.clone();
        let o = st.o;
        let mut busy = false;
        if let Some(t) = st.tray.as_mut() {
            busy |= t.step(dt);
            t.draw(&shared, &o, false);
        }
        if let Some(p) = st.pop.as_mut() {
            if p.visible && (p.open_t < 1.0 || p.dirty) {
                p.open_t = (p.open_t + dt / 0.16).min(1.0);
                p.dirty = false;
                p.draw(&o, &shared);
                busy |= p.open_t < 1.0;
            }
        }
        busy
    });
    let c = crate::panel::anim_tick(dt);
    if !a && !b && !c {
        ANIM.store(false, Ordering::Release);
        LAST_FRAME.with(|l| l.set(None));
    }
}
const T_TICK: usize = 1;
const T_CARET: usize = 2;

unsafe fn force_foreground(h: HWND) {
    // Deneme kopyası, çalışan kullanıcının odağını almaz.
    if std::env::var_os("ADA_KOPYA").is_some() {
        return;
    }
    let _ = SetForegroundWindow(h);
    if GetForegroundWindow() != h {
        let fg = GetForegroundWindow();
        let ft = GetWindowThreadProcessId(fg, None);
        let me = windows::Win32::System::Threading::GetCurrentThreadId();
        if ft != 0 && ft != me {
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, ft, true);
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, ft, false);
        }
    }
    let _ = SetFocus(h);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Start,
    Control,
    Tray,
}

#[derive(Clone)]
struct TrayApp {
    pid: u32,
    path: String,
    name: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct AppEntry {
    name: String,
    id: String,
    stem: String,
}

#[derive(Clone)]
struct Recent {
    name: String,
    path: String,
    time: SystemTime,
}

static APPS: Mutex<Option<Vec<AppEntry>>> = Mutex::new(None);
static SCANNING: AtomicBool = AtomicBool::new(false);
const APPS_CACHE: &str = "baslat_uygulamalar.json";
static RECENT: Mutex<Option<Vec<Recent>>> = Mutex::new(None);
static RECENT_BUSY: AtomicBool = AtomicBool::new(false);

fn refresh_recent() {
    if RECENT_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let r = recent_files();
        *RECENT.lock().unwrap() = Some(r);
        RECENT_BUSY.store(false, Ordering::Release);
        if let Some(h) = pop_hwnd() {
            unsafe {
                let _ = PostMessageW(h, WM_APP_APPS, WPARAM(0), LPARAM(0));
            }
        }
    });
}
static ICON_PX: Mutex<Option<HashMap<String, Option<(u32, u32, Vec<u8>)>>>> = Mutex::new(None);

#[derive(Clone, PartialEq, Debug)]
enum Act {
    App(String),
    File(String),
    Url(String),
    Copy(String),
    Cmd(String),
    AllApps,
    Back,
    Web,
    Power,
    Settings,
    UserFolder,
    Wifi,
    WifiMore,
    Bt,
    BtMore,
    Night,
    Cast,
    A11y,
    Media(u8),
    Mute,
    Vol,
    Bright,
    OpenAda,
    TrayApp(usize),
}

struct Tray {
    hwnd: HWND,
    gfx: Gfx,
    size: (f32, f32),
    scale: f32,
    rect_px: RECT,
    mouse: Option<(f32, f32)>,
    tracking: bool,
    zones: Vec<(Rect, u8)>,
    hv: [f32; 6],
    last: String,
    shown: f32,
    edge: i32,
    st_wifi: Option<bool>,
    st_net: u8,
    st_bat: Option<(u8, bool)>,
    st_vol: Option<(f32, bool)>,
    st_unread: usize,
    vol: crate::platform::Volume,
}

/// Başlat aramasındaki bir satır.
#[derive(Clone)]
struct Found {
    act: Act,
    name: String,
    detail: String,
    icon: std::result::Result<String, char>,
}

struct Pop {
    hwnd: HWND,
    gfx: Gfx,
    kind: Kind,
    visible: bool,
    closed_at: Option<(Instant, Kind)>,
    size: (f32, f32),
    scale: f32,
    mouse: Option<(f32, f32)>,
    tracking: bool,
    hits: Vec<(Rect, Act)>,
    down: Option<Act>,
    slider: Option<(Act, Rect)>,
    query: String,
    found: Option<(String, Vec<Found>)>,
    qall: bool,
    caret_on: bool,
    home: Vec<AppEntry>,
    sel: usize,
    all: bool,
    scroll: f32,
    recent: Vec<Recent>,
    bitmaps: HashMap<String, Option<ID2D1Bitmap>>,
    art: Option<(u64, ID2D1Bitmap)>,
    vol: crate::platform::Volume,
    bright: Option<f32>,
    anchor: RECT,
    open_t: f32,
    dirty: bool,
    apps_bg: Vec<TrayApp>,
    c_nl: Option<bool>,
    c_vol: Option<(f32, bool)>,
    c_bat: Option<(u8, bool)>,
}

struct State {
    shared: Arc<Shared>,
    o: Opts,
    tray: Option<Tray>,
    pop: Option<Pop>,
}

thread_local! {
    static S: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn post_main(wp: usize, lp: isize) {
    unsafe {
        let _ = PostMessageW(crate::main_hwnd(), WM_APP_DOCKCMD, WPARAM(wp), LPARAM(lp));
    }
}

fn shell_open(target: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL);
    }
}

fn run_hidden(exe: &str, args: &[&str]) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(exe).args(args).creation_flags(0x0800_0000).spawn();
}

fn primary() -> (RECT, RECT, f32) {
    unsafe {
        let mon = crate::dock::home_monitor();
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (mi.rcMonitor, mi.rcWork, dx.max(96) as f32 / 96.0)
    }
}

fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'ı' => 'i',
            'ğ' => 'g',
            'ü' => 'u',
            'ş' => 's',
            'ö' => 'o',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn on_color(c: [f32; 3]) -> [f32; 3] {
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if l > 0.62 {
        [0.08, 0.08, 0.10]
    } else {
        [1.0, 1.0, 1.0]
    }
}

fn ago(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=59 => "az önce".into(),
        60..=3599 => format!("{} dk önce", s / 60),
        3600..=86399 => format!("{} sa önce", s / 3600),
        86400..=172799 => "dün".into(),
        _ => {
            let dt: chrono::DateTime<chrono::Local> = t.into();
            dt.format("%d.%m.%Y").to_string()
        }
    }
}

fn scan_apps() {
    if SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    if APPS.lock().unwrap().is_none() {
        let cached: Vec<AppEntry> = crate::config::load_json(APPS_CACHE);
        if !cached.is_empty() {
            *APPS.lock().unwrap() = Some(cached);
        }
    }
    std::thread::spawn(|| {
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let list = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            read_apps().unwrap_or_default()
        };
        if !list.is_empty() {
            crate::config::save_json(APPS_CACHE, &list);
        }
        *APPS.lock().unwrap() = Some(list);
        SCANNING.store(false, Ordering::Release);
        if let Some(h) = pop_hwnd() {
            unsafe {
                let _ = PostMessageW(h, WM_APP_APPS, WPARAM(0), LPARAM(0));
            }
        }
    });
}

static POP_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn pop_hwnd() -> Option<HWND> {
    let v = POP_HWND.load(Ordering::Relaxed);
    (v != 0).then_some(HWND(v as _))
}

unsafe fn read_apps() -> Result<Vec<AppEntry>> {
    let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
    let en: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let skip = ["uninstall", "kaldır", "readme", "help", "yardım", "documentation", "website", "web site", "release notes", "license"];
    loop {
        let mut arr = [None];
        let mut n = 0u32;
        if en.Next(&mut arr, Some(&mut n)).is_err() || n == 0 {
            break;
        }
        let Some(it) = arr[0].take() else { break };
        let name = it.GetDisplayName(SIGDN_NORMALDISPLAY).ok().map(|p| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as _));
            s
        });
        let id = it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().map(|p| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as _));
            s
        });
        let (Some(name), Some(id)) = (name, id) else { continue };
        let low = name.to_lowercase();
        if name.is_empty() || skip.iter().any(|k| low.contains(k)) || low.ends_with(".url") || low.ends_with(".txt") || low.ends_with(".pdf") {
            continue;
        }
        if !seen.insert(low.clone()) {
            continue;
        }
        let last = id.rsplit(['\\', '/']).next().unwrap_or(&id).to_lowercase();
        let stem = last.strip_suffix(".exe").unwrap_or(&last).to_string();
        out.push(AppEntry { name, id, stem });
    }
    out.sort_by_key(|a| fold(&a.name));
    Ok(out)
}

fn app_exe(id: &str) -> Option<String> {
    if !id.to_lowercase().ends_with(".exe") {
        return None;
    }
    if id.contains(":\\") {
        return Some(id.to_string());
    }
    let rest = id.strip_prefix('{')?;
    let (guid, path) = rest.split_once("}\\")?;
    let g = GUID::try_from(guid).ok()?;
    unsafe {
        let p = SHGetKnownFolderPath(&g, KF_FLAG_DEFAULT, None).ok()?;
        let base = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        Some(format!("{}\\{}", base?, path))
    }
}

fn desktop_shortcut(name: &str, target: &str, exe: Option<&str>) {
    unsafe {
        let Ok(sl) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return };
        match exe {
            Some(e) => {
                let _ = sl.SetPath(&HSTRING::from(e));
            }
            None => {
                let _ = sl.SetPath(w!("explorer.exe"));
                let _ = sl.SetArguments(&HSTRING::from(target));
            }
        }
        let Ok(pf) = sl.cast::<IPersistFile>() else { return };
        let Ok(desk) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) else { return };
        let dir = desk.to_string().unwrap_or_default();
        CoTaskMemFree(Some(desk.0 as *const _));
        let clean: String = name.chars().filter(|c| !"\\/:*?\"<>|".contains(*c)).collect();
        let _ = pf.Save(&HSTRING::from(format!("{dir}\\{clean}.lnk")), true);
    }
}

fn matches_exe(a: &AppEntry, stem: &str) -> bool {
    if stem.len() < 2 {
        return false;
    }
    let id = a.id.to_lowercase();
    a.stem == stem || id.contains(&format!("\\{stem}.exe")) || id.contains(&format!(".{stem}.exe")) || fold(&a.name) == stem
}

fn recent_files() -> Vec<Recent> {
    let Ok(dir) = std::env::var("APPDATA") else { return Vec::new() };
    let dir = std::path::Path::new(&dir).join(r"Microsoft\Windows\Recent");
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut lnks: Vec<(SystemTime, std::path::PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    lnks.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut out = Vec::new();
    for (t, p) in lnks.into_iter().take(40) {
        let Some(target) = resolve_lnk(&p.to_string_lossy()) else { continue };
        let tp = std::path::Path::new(&target);
        if !tp.is_file() {
            continue;
        }
        let name = tp.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        out.push(Recent { name, path: target, time: t });
        if out.len() >= 6 {
            break;
        }
    }
    out
}

fn resolve_lnk(lnk: &str) -> Option<String> {
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = sl.cast().ok()?;
        pf.Load(&HSTRING::from(lnk), STGM_READ).ok()?;
        let mut buf = [0u16; 520];
        sl.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        (!s.is_empty()).then_some(s)
    }
}

fn shell_icon(parsing: &str) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let it: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(parsing), None).ok()?;
        let f: IShellItemImageFactory = it.cast().ok()?;
        let hb = f.GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(hb, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 512 || h > 512 {
            let _ = DeleteObject(hb);
            return None;
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let n = GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(hb);
        if n == 0 {
            return None;
        }
        if px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
            for p in px.as_chunks_mut::<4>().0 {
                p[3] = 255;
            }
        } else if px.as_chunks::<4>().0.iter().any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
            for p in px.as_chunks_mut::<4>().0 {
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = (*c as u32 * a / 255) as u8;
                }
            }
        }
        Some((w as u32, h as u32, px))
    }
}

/// Simge hazırsa verir. Değilse arka planda yüklenir ve `None` döner; yazarken pencere beklemez.
fn icon_px(key: &str) -> Option<Option<(u32, u32, Vec<u8>)>> {
    if let Some(v) = ICON_PX.lock().unwrap().as_ref().and_then(|m| m.get(key)) {
        return Some(v.clone());
    }
    let mut q = ICON_Q.lock().unwrap();
    // En son istenen önce yüklenir: ekranda görünen odur.
    q.0.retain(|k| k != key);
    q.0.push(key.to_string());
    if !std::mem::replace(&mut q.1, true) {
        std::thread::spawn(icon_worker);
    }
    None
}

static ICON_Q: Mutex<(Vec<String>, bool)> = Mutex::new((Vec::new(), false));

fn icon_worker() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    loop {
        let key = {
            let mut q = ICON_Q.lock().unwrap();
            match q.0.pop() {
                Some(k) => k,
                None => {
                    q.1 = false;
                    break;
                }
            }
        };
        if ICON_PX.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&key)) {
            continue;
        }
        let v = shell_icon(&key);
        ICON_PX.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, v);
        if let Some(h) = pop_hwnd() {
            unsafe {
                let _ = PostMessageW(h, WM_APP_ICON, WPARAM(0), LPARAM(0));
            }
        }
    }
    unsafe { CoUninitialize() };
}

fn reg_sz(key: windows::Win32::System::Registry::HKEY, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::*;
    unsafe {
        let n = HSTRING::from(name);
        let mut len = 0u32;
        RegGetValueW(key, None, &n, RRF_RT_REG_SZ, None, None, Some(&mut len)).ok().ok()?;
        let mut buf = vec![0u16; (len / 2) as usize + 1];
        RegGetValueW(key, None, &n, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)).ok().ok()?;
        let e = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..e]))
    }
}

fn known_path(p: &str) -> String {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let win = env("windir");
    let map = [
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", env("ProgramW6432")),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", env("ProgramFiles(x86)")),
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", format!("{win}\\System32")),
        ("{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}", format!("{win}\\SysWOW64")),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", win),
    ];
    for (g, real) in map {
        if let Some(rest) = p.strip_prefix(g) {
            return format!("{real}{rest}");
        }
    }
    p.to_string()
}

fn tray_apps() -> Vec<TrayApp> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Registry::*;
    let mut running: HashMap<String, u32> = HashMap::new();
    let me = std::process::id();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &mut e).is_ok();
            while ok {
                if e.th32ProcessID != me {
                    if let Some(p) = crate::taskmgr::exe_path(e.th32ProcessID) {
                        running.entry(p.to_lowercase()).or_insert(e.th32ProcessID);
                    }
                }
                ok = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }
    let mut out: Vec<TrayApp> = Vec::new();
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\NotifyIconSettings"), 0, KEY_READ, &mut root).is_err() {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut name = [0u16; 128];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(root, i, PWSTR(name.as_mut_ptr()), &mut len, None, PWSTR::null(), None, None).is_err() {
                break;
            }
            i += 1;
            let mut k = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(name.as_ptr()), 0, KEY_READ, &mut k).is_err() {
                continue;
            }
            let path = reg_sz(k, "ExecutablePath").map(|p| known_path(&p));
            let tip = reg_sz(k, "InitialTooltip");
            let _ = RegCloseKey(k);
            let Some(path) = path else { continue };
            let low = path.to_lowercase();
            if low.ends_with("\\explorer.exe") || out.iter().any(|a| a.path.to_lowercase() == low) {
                continue;
            }
            let Some(&pid) = running.get(&low) else { continue };
            let stem = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let name = tip
                .map(|t| t.lines().next().unwrap_or("").trim().trim_matches(['\u{202a}', '\u{202c}']).to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or(stem);
            out.push(TrayApp { pid, path, name });
        }
        let _ = RegCloseKey(root);
    }
    if let Ok(exe) = std::env::current_exe() {
        out.insert(0, TrayApp { pid: me, path: exe.to_string_lossy().into_owned(), name: "Ada".into() });
    }
    out
}

fn pid_windows(pid: u32, visible_only: bool) -> Vec<HWND> {
    struct Ctx {
        pid: u32,
        vis: bool,
        out: Vec<HWND>,
    }
    extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            let c = &mut *(lp.0 as *mut Ctx);
            let mut p = 0u32;
            GetWindowThreadProcessId(h, Some(&mut p));
            if p == c.pid && (!c.vis || (IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map(|o| o.0.is_null()).unwrap_or(true))) {
                c.out.push(h);
            }
        }
        TRUE
    }
    let mut c = Ctx { pid, vis: visible_only, out: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut c as *mut _ as isize));
    }
    c.out
}

fn activate_app(a: &TrayApp) {
    if a.pid == std::process::id() {
        post_main(7, 0);
        return;
    }
    unsafe {
        if let Some(&h) = pid_windows(a.pid, true).first() {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return;
        }
    }
    shell_open(&a.path);
}

fn close_app(pid: u32, force: bool) {
    use windows::Win32::System::Threading::*;
    if pid == std::process::id() {
        unsafe {
            let _ = PostMessageW(crate::main_hwnd(), crate::WM_APP_QUIT, WPARAM(0), LPARAM(0));
        }
        return;
    }
    unsafe {
        if force {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        } else {
            for w in pid_windows(pid, false) {
                let _ = PostMessageW(w, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Çıkmadan önce çağrılmalı: iş parçacığı kapanırken bırakılan çizim nesneleri süreci çökertiyor.
pub fn shutdown() {
    let Some(st) = S.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take())) else { return };
    let wins = [st.tray.as_ref().map(|t| t.hwnd), st.pop.as_ref().map(|p| p.hwnd)];
    drop(st);
    for h in wins.into_iter().flatten() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    POP_HWND.store(0, Ordering::Relaxed);
}

pub fn sync(shared: &Arc<Shared>, on: bool, o: Opts) {
    if !on {
        shutdown();
        return;
    }
    S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return };
        let st = s.get_or_insert_with(|| State { shared: shared.clone(), o, tray: None, pop: None });
        st.o = o;
        if o.clock {
            if st.tray.is_none() {
                st.tray = Tray::create();
            }
            if let Some(t) = st.tray.as_mut() {
                t.refresh_status(&st.shared);
                t.place(&o);
                t.draw(&st.shared, &o, true);
            }
        } else if let Some(t) = st.tray.take() {
            unsafe {
                let _ = DestroyWindow(t.hwnd);
            }
        }
    });
    scan_apps();
    refresh_recent();
}

pub fn recover() {
    S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return };
        let Some(st) = s.as_mut() else { return };
        let (o, shared) = (st.o, st.shared.clone());
        if let Some(t) = st.tray.as_mut() {
            if t.gfx.recover() {
                t.draw(&shared, &o, true);
            }
        }
        if let Some(p) = st.pop.as_mut() {
            if p.gfx.recover() {
                p.bitmaps.clear();
                p.art = None;
                p.draw(&o, &shared);
            }
        }
    });
}

pub fn toggle(kind: Kind, anchor: RECT) {
    S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return };
        let Some(st) = s.as_mut() else { return };
        if st.pop.is_none() {
            st.pop = Pop::create();
        }
        let o = st.o;
        let shared = st.shared.clone();
        let Some(p) = st.pop.as_mut() else { return };
        if p.visible {
            let same = p.kind == kind;
            p.hide();
            if same {
                return;
            }
        } else if let Some((t, k)) = p.closed_at {
            if k == kind && t.elapsed().as_millis() < 250 {
                return;
            }
        }
        p.show(kind, anchor, &o, &shared);
    });
}

pub fn pop_open() -> bool {
    S.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().and_then(|st| st.pop.as_ref().map(|p| p.visible))).unwrap_or(false))
}

pub fn hide() {
    S.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(p) = s.as_mut().and_then(|st| st.pop.as_mut()) {
                if p.visible {
                    p.hide();
                }
            }
        }
    });
}

fn register() -> HINSTANCE {
    static DONE: AtomicBool = AtomicBool::new(false);
    unsafe {
        let hinst: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        if !DONE.swap(true, Ordering::AcqRel) {
            let cur = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(tray_proc), hInstance: hinst, lpszClassName: w!("AdaDockTray"), hCursor: cur, ..Default::default() };
            RegisterClassExW(&wc);
            let wc2 = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(pop_proc), hInstance: hinst, lpszClassName: w!("AdaDockPop"), hCursor: cur, ..Default::default() };
            RegisterClassExW(&wc2);
        }
        hinst
    }
}

extern "system" fn tray_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    enum After {
        Toggle(RECT),
        Menu(u8),
        Bell,
        Hidden(RECT),
    }
    let mut after = None;
    let r = S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return None };
        let st = s.as_mut()?;
        let o = st.o;
        let shared = st.shared.clone();
        let t = st.tray.as_mut()?;
        if t.hwnd != h {
            return None;
        }
        match msg {
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                t.mouse = Some(((lp.0 & 0xffff) as i16 as f32 / t.scale, ((lp.0 >> 16) & 0xffff) as i16 as f32 / t.scale));
                if !t.tracking {
                    t.tracking = true;
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                request_anim();
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                t.tracking = false;
                t.mouse = None;
                request_anim();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let p = ((lp.0 & 0xffff) as i16 as f32 / t.scale, ((lp.0 >> 16) & 0xffff) as i16 as f32 / t.scale);
                let z = t.zone_at(p);
                after = Some(if msg == WM_RBUTTONUP {
                    After::Menu(z.unwrap_or(3))
                } else if z == Some(5) {
                    let zr = t.zones.iter().find(|x| x.1 == 5).map(|x| x.0).unwrap_or_default();
                    let s = t.scale;
                    let r = t.rect_px;
                    After::Hidden(RECT { left: r.left + (zr.left * s) as i32, top: r.top, right: r.left + (zr.right * s) as i32, bottom: r.bottom })
                } else if z == Some(4) {
                    After::Bell
                } else {
                    After::Toggle(t.rect_px)
                });
                Some(LRESULT(0))
            }
            WM_TIMER => {
                if ASLEEP.load(Ordering::Relaxed) {
                    return Some(LRESULT(0));
                }
                t.refresh_status(&shared);
                t.draw(&shared, &o, false);
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                t.place(&o);
                t.draw(&shared, &o, true);
                None
            }
            _ => None,
        }
    });
    match after {
        Some(After::Toggle(rc)) => toggle(Kind::Control, rc),
        Some(After::Hidden(rc)) => toggle(Kind::Tray, rc),
        Some(After::Bell) => {
            hide();
            crate::quick2::keys(&[VK_LWIN, VIRTUAL_KEY(b'N' as u16)]);
        }
        Some(After::Menu(z)) => tray_menu(h, z),
        None => {}
    }
    match r {
        Some(v) => v,
        None => unsafe {
            match msg {
                WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
                _ => DefWindowProcW(h, msg, wp, lp),
            }
        },
    }
}

fn tray_menu(h: HWND, zone: u8) {
    let items: &[(&str, &str)] = match zone {
        5 => &[("Görev Yöneticisi", "ada:taskmgr"), ("Bildirim alanı ayarları", "ms-settings:taskbar")],
        0 => &[("Ağ sorunlarını gider", "ms-settings:troubleshoot"), ("-", ""), ("Wi-Fi ağları", "ada:wifi"), ("Ağ ve İnternet ayarları", "ms-settings:network")],
        1 => &[("Ses sorunlarını gider", "ms-settings:troubleshoot"), ("-", ""), ("Ses düzeyi karıştırıcısını aç", "ms-settings:apps-volume"), ("Ses ayarları", "ms-settings:sound")],
        2 => &[("Pil tasarrufu", "ms-settings:batterysaver"), ("-", ""), ("Güç ve pil ayarları", "ms-settings:powersleep")],
        4 => &[("Bildirim merkezini aç", "win:n"), ("Ada'daki bildirimler", "ada:notices"), ("-", ""), ("Bildirim ayarları", "ms-settings:notifications")],
        _ => &[("Tarih ve saati ayarla", "ms-settings:dateandtime"), ("Takvimi aç", "win:n"), ("-", ""), ("Dock ayarları", "ada:dock"), ("Görev Yöneticisi", "ada:taskmgr")],
    };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for (i, (t, _)) in items.iter().enumerate() {
            if *t == "-" {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            } else {
                let s = crate::i18n::tr(t).to_string();
                let _ = AppendMenuW(m, MF_STRING, i + 1, &HSTRING::from(s));
            }
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_RIGHTALIGN | TPM_NONOTIFY, p.x, p.y, 0, h, None).0 as usize;
        let _ = PostMessageW(h, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        let Some((_, target)) = cmd.checked_sub(1).and_then(|i| items.get(i)) else { return };
        hide();
        match *target {
            "ada:wifi" => post_main(7, 1),
            "ada:notices" => {
                let _ = PostMessageW(crate::main_hwnd(), crate::WM_APP_OPENTAB, WPARAM(4), LPARAM(0));
            }
            "ada:dock" => {
                let _ = PostMessageW(crate::main_hwnd(), crate::WM_APP_OPENTAB, WPARAM(1), LPARAM(0));
            }
            "ada:taskmgr" => crate::platform::task_manager(),
            "win:n" => crate::quick2::keys(&[VK_LWIN, VIRTUAL_KEY(b'N' as u16)]),
            t => shell_open(t),
        }
    }
}

extern "system" fn pop_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let r = S.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return None };
        let st = s.as_mut()?;
        let shared = st.shared.clone();
        let o = st.o;
        let p = st.pop.as_mut()?;
        if p.hwnd != h {
            return None;
        }
        p.handle(msg, wp, lp, &shared, &o)
    });
    match r {
        Some(v) => v,
        None => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

impl Tray {
    const W: f32 = 276.0;
    const H: f32 = 56.0;

    fn create() -> Option<Tray> {
        let hinst = register();
        let h = unsafe { CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("AdaDockTray"), w!("Ada Saat"), WS_POPUP, 0, 0, 100, 40, None, None, hinst, None).ok()? };
        let mut gfx = Gfx::new(h, 100, 40, 96.0).ok()?;
        gfx.sync = 0;
        unsafe {
            let _ = SetTimer(h, T_TICK, 1000, None);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        Some(Tray { hwnd: h, gfx, size: (Self::W, Self::H), scale: 1.0, rect_px: RECT::default(), mouse: None, tracking: false, zones: Vec::new(), hv: [0.0; 6], last: String::new(), shown: 1.0, edge: 0, st_wifi: None, st_net: 0, st_bat: None, st_vol: None, st_unread: 0, vol: crate::platform::Volume::new() })
    }

    fn place(&mut self, o: &Opts) {
        let (mon, _, s) = primary();
        let s = s * (0.35 + 0.65 * o.size.clamp(0.5, 1.3));
        self.scale = s;
        let (pw, ph) = ((Self::W * s).ceil() as i32, (Self::H * s).ceil() as i32);
        let g = ((if o.float { 8.0 } else { 0.0 }) * s) as i32;
        let dock_t = 62.0 * o.size.clamp(0.5, 1.3) / (0.35 + 0.65 * o.size.clamp(0.5, 1.3));
        let off = (((dock_t - Self::H) / 2.0).max(0.0) * s) as i32;
        let (x, y) = match o.pos {
            1 => (mon.right - pw - g - (8.0 * s) as i32, mon.top + g + off),
            2 => (mon.left + g, mon.bottom - ph - g),
            _ => (mon.right - pw - g - (8.0 * s) as i32, mon.bottom - ph - g - off),
        };
        self.rect_px = RECT { left: x, top: y, right: x + pw, bottom: y + ph };
        self.edge = if o.pos == 1 { -(y + ph - mon.top) } else { mon.bottom - y };
        let _ = self.gfx.resize(pw as u32, ph as u32, 96.0 * s);
        self.slide(self.shown);
    }

    fn slide(&mut self, shown: f32) {
        self.shown = shown;
        let r = self.rect_px;
        let dy = (self.edge as f32 * (1.0 - shown)).round() as i32;
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, r.left, r.top + dy, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE);
        }
    }

    fn zone_at(&self, p: (f32, f32)) -> Option<u8> {
        self.zones.iter().find(|(r, _)| crate::gfx::contains(*r, p)).map(|z| z.1)
    }

    fn step(&mut self, dt: f32) -> bool {
        let hz = self.mouse.and_then(|m| self.zone_at(m));
        let k = 1.0 - (-dt * 16.0).exp();
        let mut moving = false;
        let grp_hot = matches!(hz, Some(0..=2));
        for (i, v) in self.hv.iter_mut().enumerate() {
            let target = if i <= 2 {
                if grp_hot { 1.0 } else { 0.0 }
            } else if hz == Some(i as u8) {
                1.0
            } else {
                0.0
            };
            let nv = *v + (target - *v) * k;
            *v = if (nv - target).abs() < 0.01 { target } else { nv };
            moving |= *v != target;
        }
        moving
    }

    fn refresh_status(&mut self, shared: &Arc<Shared>) {
        self.st_wifi = shared.quick.lock().unwrap().wifi;
        self.st_net = crate::sysmon::net_kind();
        self.st_bat = crate::platform::battery();
        self.st_vol = crate::audio::known_level().or_else(|| self.vol.get());
        self.st_unread = {
            let seen = *shared.winnotif_seen.lock().unwrap();
            shared.winnotif.lock().unwrap().list.iter().filter(|n| n.time > seen).count()
        };
    }

    fn draw(&mut self, shared: &Arc<Shared>, o: &Opts, force: bool) {
        let _ = shared;
        let now = chrono::Local::now();
        let (wifi_st, net_k, bat, vol, unread) = (self.st_wifi, self.st_net, self.st_bat, self.st_vol, self.st_unread);
        let key = format!("{}{:?}{}{:?}{:?}{}{:?}", now.format("%H:%M%d"), wifi_st, net_k, bat, vol.map(|v| (v.0 * 100.0) as i32 + v.1 as i32 * 1000), unread, self.hv);
        if !force && key == self.last {
            return;
        }
        self.last = key;
        let (w, h) = self.size;
        let text = o.ink;
        let bg = o.glass;
        let hv = self.hv;
        let mut zones = Vec::new();
        let g = &mut self.gfx;
        g.begin();
        let body = inset(rect(0.0, 0.0, w, h), 2.0);
        let rad = (body.bottom - body.top) / 2.0;
        g.fill_rr(body, rad, rgba(bg, o.alpha));
        g.fill_rr_grad(body, rad, rgba([1.0; 3], 0.10), rgba([1.0; 3], 0.02));
        g.stroke_rr(inset(body, 0.5), rad, rgba([1.0; 3], 0.22), 1.0);
        let zr = |x: f32, wd: f32| rect(x, 7.0, wd, h - 14.0);
        let mut x = 8.0;
        let cr0 = zr(x, 32.0);
        if hv[5] > 0.01 {
            g.fill_rr(cr0, 9.0, rgba(text, 0.10 * hv[5]));
        }
        g.icon('\u{E70E}', cr0, 13.0, rgba(text, 0.85));
        zones.push((cr0, 5));
        x += 36.0;
        let wifi = match (net_k, wifi_st) {
            (2, _) => '\u{E839}',
            (1, _) => '\u{E701}',
            (_, Some(false)) => '\u{EB55}',
            _ => '\u{E774}',
        };
        let vi = match vol {
            Some((_, true)) | Some((0.0, _)) => '\u{E74F}',
            Some((v, _)) if v < 0.34 => '\u{E993}',
            Some((v, _)) if v < 0.67 => '\u{E994}',
            _ => '\u{E995}',
        };
        let mut icons: Vec<(char, [f32; 3], u8)> = vec![(wifi, text, 0), (vi, text, 1)];
        if let Some((p, ch)) = bat {
            let bi = if ch { '\u{EA93}' } else { char::from_u32(0xE850 + (p as u32 / 10).min(10)).unwrap_or('\u{E83F}') };
            let p = p as u32;
            icons.push((bi, if p <= 20 && !ch { [0.95, 0.3, 0.3] } else { text }, 2));
        }
        let step_ic = 28.0;
        let grp_r = zr(x, icons.len() as f32 * step_ic + 8.0);
        let ga = hv[0].max(hv[1]).max(hv[2]);
        if ga > 0.01 {
            g.fill_rr(grp_r, 9.0, rgba(text, 0.10 * ga));
        }
        let mut ix = x + 4.0;
        for (ic, col, z) in icons {
            let r = zr(ix, step_ic);
            g.icon(ic, r, 16.5, rgba(col, 0.88 + 0.12 * ga));
            zones.push((r, z));
            ix += step_ic;
        }
        x = grp_r.right + 2.0;
        let bell_w = 40.0;
        let cr = zr(x + 2.0, w - x - bell_w - 14.0);
        if hv[3] > 0.01 {
            g.fill_rr(cr, 8.0, rgba(text, 0.10 * hv[3]));
        }
        g.text(&now.format("%H:%M").to_string(), rect(cr.left, 8.0, cr.right - cr.left - 8.0, 21.0), 15.5, 650, rgba(text, 0.95), Align::Right);
        g.text(&now.format("%d.%m.%Y").to_string(), rect(cr.left, 29.0, cr.right - cr.left - 8.0, 18.0), 12.0, 500, rgba(text, 0.65), Align::Right);
        zones.push((cr, 3));
        let br = zr(w - bell_w - 8.0, bell_w);
        if hv[4] > 0.01 {
            g.fill_rr(br, 8.0, rgba(text, 0.10 * hv[4]));
        }
        g.icon(if unread > 0 { '\u{EA8F}' } else { '\u{E7E7}' }, br, 17.0, rgba(text, 0.9));
        if unread > 0 {
            let (bx, by) = (br.right - 9.0, br.top + 9.0);
            g.circle(bx, by, 7.0, rgba(o.accent, 1.0));
            g.text(&unread.min(9).to_string(), rect(bx - 7.0, by - 8.0, 14.0, 16.0), 9.0, 700, rgba([1.0; 3], 1.0), Align::Center);
        }
        zones.push((br, 4));
        let _ = g.end();
        self.zones = zones;
    }
}

impl Pop {
    fn create() -> Option<Pop> {
        let hinst = register();
        let h = unsafe { CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP, w!("AdaDockPop"), w!("Ada Başlat"), WS_POPUP, 0, 0, 100, 100, None, None, hinst, None).ok()? };
        POP_HWND.store(h.0 as isize, Ordering::Relaxed);
        let mut gfx = Gfx::new(h, 100, 100, 96.0).ok()?;
        gfx.sync = 0;
        Some(Pop {
            hwnd: h,
            gfx,
            kind: Kind::Start,
            visible: false,
            closed_at: None,
            size: (100.0, 100.0),
            scale: 1.0,
            mouse: None,
            tracking: false,
            hits: Vec::new(),
            down: None,
            slider: None,
            query: String::new(),
            found: None,
            qall: false,
            caret_on: true,
            home: Vec::new(),
            sel: 0,
            all: false,
            scroll: 0.0,
            recent: Vec::new(),
            bitmaps: HashMap::new(),
            art: None,
            vol: crate::platform::Volume::new(),
            bright: None,
            anchor: RECT::default(),
            open_t: 1.0,
            dirty: false,
            apps_bg: Vec::new(),
            c_nl: None,
            c_vol: None,
            c_bat: None,
        })
    }

    fn refresh_cache(&mut self) {
        self.c_nl = crate::quick2::night_light();
        self.c_vol = self.vol.get();
        self.c_bat = crate::platform::battery();
    }

    fn hide(&mut self) {
        self.visible = false;
        self.closed_at = Some((Instant::now(), self.kind));
        self.slider = None;
        unsafe {
            let _ = KillTimer(self.hwnd, T_TICK);
            let _ = KillTimer(self.hwnd, T_CARET);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn show(&mut self, kind: Kind, anchor: RECT, o: &Opts, shared: &Arc<Shared>) {
        self.kind = kind;
        self.anchor = anchor;
        self.query.clear();
        self.found = None;
        self.qall = false;
        self.sel = 0;
        self.all = false;
        self.scroll = 0.0;
        self.mouse = None;
        if kind == Kind::Start {
            self.home.clear();
            self.recent = RECENT.lock().unwrap().clone().unwrap_or_default();
            refresh_recent();
            if APPS.lock().unwrap().is_none() {
                scan_apps();
            }
        } else if kind == Kind::Tray {
            self.apps_bg = tray_apps();
        } else {
            let _ = unsafe { PostMessageW(crate::main_hwnd(), WM_APP_DOCKCMD, WPARAM(0), LPARAM(0)) };
        }
        self.refresh_cache();
        self.visible = true;
        self.open_t = 0.0;
        request_anim();
        self.layout(o, shared);
        self.draw(o, shared);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            force_foreground(self.hwnd);
            let _ = SetTimer(self.hwnd, T_TICK, 1000, None);
            if self.kind == Kind::Start {
                self.caret_on = true;
                let _ = SetTimer(self.hwnd, T_CARET, 530, None);
            }
        }
    }

    fn content_h(&self, shared: &Arc<Shared>) -> f32 {
        match self.kind {
            Kind::Start => 600.0,
            Kind::Tray => {
                let rows = self.apps_bg.len().div_ceil(5).max(1);
                16.0 + rows as f32 * 46.0 + 38.0
            }
            Kind::Control => {
                let media = shared.media.lock().unwrap().active;
                let bright = shared.quick.lock().unwrap().brightness.is_some();
                16.0 + 60.0 + 10.0 + 52.0 + 12.0 + if media { 92.0 } else { 0.0 } + 46.0 + if bright { 46.0 } else { 0.0 } + 8.0 + 52.0
            }
        }
    }

    fn layout(&mut self, o: &Opts, shared: &Arc<Shared>) {
        let (mon, work, s) = primary();
        self.scale = s;
        let w = match self.kind {
            Kind::Start => 560.0,
            Kind::Tray => 5.0 * 46.0 + 24.0,
            Kind::Control => 372.0,
        };
        let h = self.content_h(shared);
        self.size = (w, h);
        let (pw, ph) = ((w * s).ceil() as i32, (h * s).ceil() as i32);
        let gap = (10.0 * s) as i32;
        let a = self.anchor;
        let (mut x, mut y) = match o.pos {
            2 => (a.right + gap, a.top),
            3 => (a.left - pw - gap, a.top),
            1 => (if self.kind == Kind::Start { a.left - gap } else { a.right - pw }, a.bottom + gap),
            _ => (if self.kind == Kind::Start { a.left - gap } else { a.right - pw }, a.top - ph - gap),
        };
        if self.kind == Kind::Tray {
            x = (a.left + a.right) / 2 - pw / 2;
        }
        let area = if o.autohide == 0 { work } else { mon };
        x = x.clamp(area.left + gap, (area.right - pw - gap).max(area.left));
        y = y.clamp(area.top + gap, (area.bottom - ph - gap).max(area.top));
        let _ = self.gfx.resize(pw as u32, ph as u32, 96.0 * s);
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, pw, ph, SWP_NOACTIVATE);
        }
    }

    /// Dıştaki `None`: simge hâlâ yükleniyor. İçteki `None`: simgesi yok.
    fn bitmap(&mut self, key: &str) -> Option<Option<ID2D1Bitmap>> {
        if !self.bitmaps.contains_key(key) {
            let b = icon_px(key)?.and_then(|(w, h, px)| self.gfx.make_bitmap(w, h, &px));
            self.bitmaps.insert(key.to_string(), b);
        }
        self.bitmaps.get(key).cloned()
    }

    fn hov(&self, r: Rect) -> bool {
        self.mouse.map(|m| crate::gfx::contains(r, m)).unwrap_or(false)
    }

    fn draw(&mut self, o: &Opts, shared: &Arc<Shared>) {
        if !self.visible {
            return;
        }
        let (w, h) = self.size;
        let text = if o.dark { [1.0f32; 3] } else { [0.08f32; 3] };
        let bg = if o.dark { o.glass.map(|v| v * 0.85) } else { o.glass.map(|v| (v + 0.01).min(1.0)) };
        self.hits.clear();
        self.gfx.begin();
        let e = 1.0 - (1.0 - self.open_t).powi(3);
        if e < 1.0 {
            self.gfx.alpha = e;
            let (cx, cy) = match (o.pos, self.kind) {
                (1, Kind::Start) => (0.0, 0.0),
                (1, _) => (w, 0.0),
                (_, Kind::Start) => (0.0, h),
                _ => (w, h),
            };
            self.gfx.transform(Some((0.94 + 0.06 * e, cx, cy)));
        }
        let body = inset(rect(0.0, 0.0, w, h), 1.0);
        if self.kind == Kind::Tray {
            let dbg = o.glass;
            self.gfx.fill_rr(body, 18.0, rgba(dbg, o.alpha));
            self.gfx.fill_rr_grad(body, 18.0, rgba([1.0; 3], 0.10), rgba([1.0; 3], 0.02));
            self.gfx.stroke_rr(inset(body, 0.5), 18.0, rgba([1.0; 3], 0.22), 1.0);
        } else {
            self.gfx.fill_rr(body, 18.0, rgba(bg, o.alpha.max(0.94)));
            self.gfx.stroke_rr(inset(body, 0.5), 18.0, rgba(text, 0.10), 1.0);
        }
        match self.kind {
            Kind::Start => self.draw_start(o, text, shared),
            Kind::Control => self.draw_control(o, text, shared),
            Kind::Tray => self.draw_tray(o, text),
        }
        self.gfx.transform(None);
        let _ = self.gfx.end();
    }

    fn apps_filtered(&self) -> Vec<AppEntry> {
        let apps = APPS.lock().unwrap().clone().unwrap_or_default();
        if self.query.is_empty() {
            return apps;
        }
        let q = crate::search::fold(self.query.trim());
        let mut v: Vec<(i32, AppEntry)> = apps
            .into_iter()
            .filter_map(|a| {
                let s = crate::search::score(&crate::search::fold(&a.name), &q, true).or_else(|| a.stem.contains(&q).then_some(300))?;
                Some((s + crate::search::picked(&q, &a.id), a))
            })
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|x| x.1).take(6).collect()
    }

    /// Komutlar, uygulamalar, ayarlar ve dosyalar tek listede; sonda web araması.
    fn results(&mut self, shared: &Arc<Shared>) -> Vec<Found> {
        use crate::search::EntryKind as K;
        if let Some((q, v)) = &self.found {
            if *q == self.query {
                return v.clone();
            }
        }
        const MAX: usize = 9;
        let mut out: Vec<Found> = Vec::new();
        let mut rest: Vec<Found> = Vec::new();
        for e in crate::search::query(&shared.search.lock().unwrap(), &self.query) {
            let detail = crate::i18n::trs(&e.detail);
            match e.kind {
                K::Cmd if e.key == crate::search::PARTIAL => rest.push(Found { act: Act::Cmd(e.target), name: e.name, detail, icon: Err('\u{E756}') }),
                K::Cmd => out.push(Found { act: Act::Cmd(e.target), name: e.name, detail, icon: Err('\u{E756}') }),
                K::Calc => out.push(Found { act: Act::Copy(e.target), name: e.name, detail: crate::i18n::trs("Enter: kopyala"), icon: Err('\u{E8EF}') }),
                K::Web if !e.target.starts_with("https://www.google.com/search?q=") => out.push(Found { act: Act::Url(e.target), name: e.name, detail, icon: Err('\u{E774}') }),
                K::Setting => rest.push(Found { act: Act::Url(e.target), name: crate::i18n::trs(&e.name), detail, icon: Err('\u{E713}') }),
                K::File | K::Folder => {
                    let dir = e.detail.rsplit('\\').next().unwrap_or("").to_string();
                    rest.push(Found { icon: Ok(e.target.clone()), act: Act::File(e.target), name: e.name, detail: dir })
                }
                _ => {}
            }
        }
        for a in self.apps_filtered() {
            out.push(Found { icon: Ok(a.id.clone()), act: Act::App(a.id), name: a.name, detail: crate::i18n::trs("Uygulama") });
        }
        out.extend(rest);
        out.truncate(MAX - 1);
        out.push(Found { act: Act::Web, name: crate::i18n::trs(&format!("\"{}\" için web'de ara", self.query)), detail: String::new(), icon: Err('\u{E774}') });
        self.found = Some((self.query.clone(), out.clone()));
        out
    }

    fn pinned(&self, shared: &Arc<Shared>) -> Vec<AppEntry> {
        let apps = APPS.lock().unwrap().clone().unwrap_or_default();
        let mut out: Vec<AppEntry> = Vec::new();
        let add = |a: &AppEntry, out: &mut Vec<AppEntry>| {
            if out.len() < 18 && !out.iter().any(|x| x.id == a.id) {
                out.push(a.clone());
            }
        };
        let pins = crate::dock::PINS.lock().unwrap().clone();
        for p in pins {
            let stem = std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if let Some(a) = apps.iter().find(|a| matches_exe(a, &stem)) {
                add(a, &mut out);
            }
        }
        let used: Vec<String> = shared.usage.lock().unwrap().rows(7).into_iter().map(|r| r.key.to_lowercase()).collect();
        for u in used {
            let stem = u.strip_suffix(".exe").unwrap_or(&u).to_string();
            if let Some(a) = apps.iter().find(|a| matches_exe(a, &stem)) {
                add(a, &mut out);
            }
        }
        for a in apps.iter().filter(|a| !a.id.starts_with("Microsoft.AutoGenerated") && (a.id.contains('!') || a.id.to_lowercase().ends_with(".exe"))) {
            add(a, &mut out);
        }
        out
    }

    fn draw_start(&mut self, o: &Opts, text: [f32; 3], shared: &Arc<Shared>) {
        let (w, h) = self.size;
        let sr = rect(20.0, 18.0, w - 40.0, 40.0);
        self.gfx.fill_rr(sr, 20.0, rgba(text, 0.07));
        self.gfx.stroke_rr(inset(sr, 0.5), 20.0, rgba(o.accent, if self.query.is_empty() { 0.25 } else { 0.8 }), 1.0);
        self.gfx.icon('\u{E721}', rect(sr.left + 12.0, sr.top, 22.0, 40.0), 14.0, rgba(text, 0.6));
        let tr = rect(sr.left + 40.0, sr.top, sr.right - sr.left - 52.0, 40.0);
        if self.query.is_empty() {
            self.gfx.text("Uygulama ara, ya da yazıp Enter'a bas", rect(tr.left + 4.0, tr.top, tr.right - tr.left - 4.0, 40.0), 13.0, 400, rgba(text, 0.45), Align::Left);
            if self.caret_on {
                self.gfx.line(tr.left + 1.0, sr.top + 11.0, tr.left + 1.0, sr.bottom - 11.0, rgba(o.accent, 1.0), 1.5);
            }
        } else {
            let qw = self.gfx.measure_raw(&self.query, 13.5, 500);
            if self.qall {
                self.gfx.fill_rr(rect(tr.left - 3.0, sr.top + 9.0, (qw + 6.0).min(tr.right - tr.left + 3.0), sr.bottom - sr.top - 18.0), 4.0, rgba(o.accent, 0.40));
            }
            self.gfx.text_raw(&self.query, tr, 13.5, 500, rgba(text, 0.95), Align::Left);
            let cx = (tr.left + qw + 2.0).min(tr.right);
            if self.caret_on {
                self.gfx.line(cx, sr.top + 11.0, cx, sr.bottom - 11.0, rgba(o.accent, 1.0), 1.5);
            }
        }
        let foot = h - 60.0;
        let top = 74.0;
        if !self.query.is_empty() {
            self.draw_results(o, text, top, foot, shared);
        } else if self.all {
            self.draw_all(o, text, top, foot);
        } else {
            self.draw_home(o, text, top, foot, shared);
        }
        self.gfx.line(0.0, foot, w, foot, rgba(text, 0.08), 1.0);
        let user = std::env::var("USERNAME").unwrap_or_else(|_| crate::i18n::trs("Kullanıcı"));
        let ur = rect(16.0, foot + 10.0, 220.0, 40.0);
        if self.hov(ur) {
            self.gfx.fill_rr(ur, 10.0, rgba(text, 0.07));
        }
        self.gfx.fill_rr_grad(rect(ur.left + 8.0, ur.top + 6.0, 28.0, 28.0), 14.0, rgba(o.accent, 1.0), rgba(o.accent, 0.7));
        let ini: String = user.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        self.gfx.text(&ini, rect(ur.left + 8.0, ur.top + 6.0, 28.0, 28.0), 12.0, 700, rgba([1.0; 3], 1.0), Align::Center);
        self.gfx.text_raw(&user, rect(ur.left + 46.0, ur.top, 170.0, 40.0), 12.5, 600, rgba(text, 0.9), Align::Left);
        self.hits.push((ur, Act::UserFolder));
        let pr = rect(w - 54.0, foot + 10.0, 40.0, 40.0);
        let gr = rect(w - 98.0, foot + 10.0, 40.0, 40.0);
        for (r, ic, act) in [(gr, '\u{E713}', Act::Settings), (pr, '\u{E7E8}', Act::Power)] {
            if self.hov(r) {
                self.gfx.fill_rr(r, 10.0, rgba(text, 0.08));
            }
            self.gfx.icon(ic, r, 15.0, rgba(text, 0.85));
            self.hits.push((r, act));
        }
    }

    fn section_title(&mut self, t: &str, y: f32, text: [f32; 3]) {
        self.gfx.text(t, rect(28.0, y, 240.0, 24.0), 12.5, 650, rgba(text, 0.9), Align::Left);
    }

    fn draw_home(&mut self, o: &Opts, text: [f32; 3], top: f32, foot: f32, shared: &Arc<Shared>) {
        let (w, _) = self.size;
        if self.home.is_empty() {
            self.home = self.pinned(shared);
        }
        let pinned = self.home.clone();
        self.section_title("Sabitlenen ve sık kullanılanlar", top, text);
        let ar = rect(w - 150.0, top - 2.0, 126.0, 28.0);
        if self.hov(ar) {
            self.gfx.fill_rr(ar, 8.0, rgba(text, 0.08));
        }
        self.gfx.text("Tüm uygulamalar  ›", ar, 11.5, 550, rgba(text, 0.75), Align::Center);
        self.hits.push((ar, Act::AllApps));
        let cols = 6;
        let cw = (w - 40.0) / cols as f32;
        let ch = 78.0;
        let gy = top + 32.0;
        if pinned.is_empty() {
            self.gfx.text("Uygulamalar okunuyor…", rect(20.0, gy, w - 40.0, ch), 12.0, 500, rgba(text, 0.5), Align::Center);
        }
        for (i, a) in pinned.iter().enumerate() {
            let (cx, cy) = (20.0 + (i % cols) as f32 * cw, gy + (i / cols) as f32 * ch);
            let r = rect(cx + 2.0, cy, cw - 4.0, ch - 4.0);
            if self.hov(r) {
                self.gfx.fill_rr(r, 10.0, rgba(text, 0.08));
            }
            let ir = rect(cx + (cw - 34.0) / 2.0, cy + 8.0, 34.0, 34.0);
            self.draw_app_icon(&a.id, &a.name, ir, o);
            self.gfx.text_raw(&a.name, rect(cx + 4.0, cy + 46.0, cw - 8.0, 18.0), 10.5, 500, rgba(text, 0.85), Align::Center);
            self.hits.push((r, Act::App(a.id.clone())));
        }
        let ry = gy + 3.0 * ch + 10.0;
        self.section_title("Önerilenler", ry, text);
        let recent = self.recent.clone();
        if recent.is_empty() {
            self.gfx.text("Son açılan dosyalar burada görünür.", rect(28.0, ry + 30.0, w - 56.0, 40.0), 12.0, 400, rgba(text, 0.5), Align::Left);
        }
        let rw = (w - 48.0) / 2.0;
        for (i, f) in recent.iter().enumerate() {
            let (x, y) = (20.0 + (i % 2) as f32 * (rw + 8.0), ry + 30.0 + (i / 2) as f32 * 50.0);
            if y + 48.0 > foot {
                break;
            }
            let r = rect(x, y, rw, 46.0);
            if self.hov(r) {
                self.gfx.fill_rr(r, 10.0, rgba(text, 0.08));
            }
            self.draw_app_icon(&f.path, &f.name, rect(x + 10.0, y + 9.0, 28.0, 28.0), o);
            self.gfx.text_raw(&f.name, rect(x + 48.0, y + 5.0, rw - 56.0, 20.0), 12.0, 550, rgba(text, 0.9), Align::Left);
            self.gfx.text(&ago(f.time), rect(x + 48.0, y + 24.0, rw - 56.0, 16.0), 10.5, 400, rgba(text, 0.5), Align::Left);
            self.hits.push((r, Act::File(f.path.clone())));
        }
    }

    fn draw_app_icon(&mut self, key: &str, name: &str, r: Rect, o: &Opts) {
        let full = if key.contains(":\\") || key.starts_with("\\\\") { key.to_string() } else { format!("shell:AppsFolder\\{key}") };
        match self.bitmap(&full) {
            Some(Some(b)) => self.gfx.image_rr(&b, r, 6.0),
            None => self.gfx.fill_rr(r, 8.0, rgba(if o.dark { [1.0; 3] } else { [0.08; 3] }, 0.06)),
            Some(None) => {
                self.gfx.fill_rr(r, 8.0, rgba(o.accent, 0.85));
                let l: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                self.gfx.text(&l, r, 13.0, 700, rgba([1.0; 3], 1.0), Align::Center);
            }
        }
    }

    fn draw_all(&mut self, o: &Opts, text: [f32; 3], top: f32, foot: f32) {
        let (w, _) = self.size;
        self.section_title("Tüm uygulamalar", top, text);
        let br = rect(w - 110.0, top - 2.0, 86.0, 28.0);
        if self.hov(br) {
            self.gfx.fill_rr(br, 8.0, rgba(text, 0.08));
        }
        self.gfx.text("‹  Geri", br, 11.5, 550, rgba(text, 0.75), Align::Center);
        self.hits.push((br, Act::Back));
        let apps = self.apps_filtered();
        let lt = top + 32.0;
        let rh = 40.0;
        let view = foot - lt - 6.0;
        let max_scroll = (apps.len() as f32 * rh - view).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        let mut last_letter = String::new();
        for (i, a) in apps.iter().enumerate() {
            let y = lt + i as f32 * rh - self.scroll;
            if y + rh < lt || y > foot - 6.0 {
                let l = fold(&a.name).chars().next().map(|c| c.to_string()).unwrap_or_default();
                last_letter = l;
                continue;
            }
            let r = rect(20.0, y, w - 40.0, rh - 2.0);
            if self.hov(r) && self.mouse.map(|m| m.1 > lt && m.1 < foot).unwrap_or(false) {
                self.gfx.fill_rr(r, 10.0, rgba(text, 0.08));
            }
            let l = fold(&a.name).chars().next().map(|c| c.to_string()).unwrap_or_default();
            if l != last_letter {
                self.gfx.text(&l.to_uppercase(), rect(26.0, y, 20.0, rh), 11.0, 700, rgba(o.accent, 1.0), Align::Center);
                last_letter = l;
            }
            self.draw_app_icon(&a.id, &a.name, rect(54.0, y + 7.0, 26.0, 26.0), o);
            self.gfx.text_raw(&a.name, rect(92.0, y, w - 130.0, rh), 12.5, 500, rgba(text, 0.9), Align::Left);
            if y >= lt && y + rh <= foot {
                self.hits.push((r, Act::App(a.id.clone())));
            }
        }
        if max_scroll > 0.0 {
            let th = (view * view / (view + max_scroll)).max(30.0);
            let ty = lt + (view - th) * (self.scroll / max_scroll);
            self.gfx.fill_rr(rect(w - 14.0, ty, 4.0, th), 2.0, rgba(text, 0.2));
        }
    }

    fn draw_results(&mut self, o: &Opts, text: [f32; 3], top: f32, foot: f32, shared: &Arc<Shared>) {
        let (w, _) = self.size;
        let res = self.results(shared);
        self.section_title("En iyi eşleşmeler", top, text);
        let mut y = top + 32.0;
        self.sel = self.sel.min(res.len() - 1);
        for (i, a) in res.into_iter().enumerate() {
            let r = rect(20.0, y, w - 40.0, 44.0);
            if i == self.sel || self.hov(r) {
                self.gfx.fill_rr(r, 10.0, rgba(if i == self.sel { o.accent } else { text }, if i == self.sel { 0.22 } else { 0.08 }));
            }
            let ir = rect(32.0, y + 8.0, 28.0, 28.0);
            match &a.icon {
                Ok(key) => self.draw_app_icon(key, &a.name, ir, o),
                Err(c) => self.gfx.icon(*c, ir, 16.0, rgba(text, 0.8)),
            }
            self.gfx.text_raw(&a.name, rect(72.0, y, w - 240.0, 44.0), 13.0, 550, rgba(text, 0.95), Align::Left);
            self.gfx.text_raw(&a.detail, rect(w - 164.0, y, 128.0, 44.0), 11.0, 400, rgba(text, 0.45), Align::Right);
            self.hits.push((r, a.act));
            y += 46.0;
            if y + 44.0 > foot {
                break;
            }
        }
    }

    fn draw_tray(&mut self, o: &Opts, text: [f32; 3]) {
        let (w, h) = self.size;
        let list = self.apps_bg.clone();
        if list.is_empty() {
            self.gfx.text("Arka planda simge yok", rect(12.0, 12.0, w - 24.0, h - 50.0), 12.0, 500, rgba(text, 0.55), Align::Center);
        }
        let mut hovered: Option<String> = None;
        for (i, a) in list.iter().enumerate() {
            let r = rect(12.0 + (i % 5) as f32 * 46.0, 12.0 + (i / 5) as f32 * 46.0, 44.0, 44.0);
            if self.hov(r) {
                self.gfx.fill_rr(r, 10.0, rgba(text, 0.10));
                hovered = Some(a.name.clone());
            }
            self.draw_app_icon(&a.path, &a.name, inset(r, 11.0), o);
            self.hits.push((r, Act::TrayApp(i)));
        }
        if let Some(label) = hovered {
            self.gfx.line(0.0, h - 34.0, w, h - 34.0, rgba(text, 0.08), 1.0);
            self.gfx.text(&label, rect(12.0, h - 34.0, w - 24.0, 34.0), 11.0, 500, rgba(text, 0.65), Align::Center);
        }
    }

    fn start_item_menu(&mut self, a: Act) {
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let add = |id: usize, t: &str| {
                let _ = AppendMenuW(m, MF_STRING, id, &HSTRING::from(crate::i18n::trs(t)));
            };
            let sep = || {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            };
            let exe = match &a {
                Act::App(id) => app_exe(id),
                Act::File(p) => Some(p.clone()),
                _ => None,
            };
            let pinned = exe.as_ref().map(|e| crate::dock::PINS.lock().unwrap().iter().any(|p| p.eq_ignore_ascii_case(e))).unwrap_or(false);
            match &a {
                Act::App(_) => {
                    add(1, "Aç");
                    add(2, "Yönetici olarak çalıştır");
                    sep();
                    if exe.is_some() {
                        add(3, if pinned { "Dock'tan kaldır" } else { "Dock'a sabitle" });
                        add(4, "Dosya konumunu aç");
                    }
                    add(5, "Kısayolu masaüstüne ekle");
                    sep();
                    add(6, "Kaldır…");
                }
                Act::File(_) => {
                    add(1, "Aç");
                    add(7, "Birlikte aç…");
                    sep();
                    add(4, "Dosya konumunu aç");
                    add(8, "Yolu kopyala");
                }
                _ => {}
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, p.x, p.y, 0, self.hwnd, None).0 as usize;
            let _ = DestroyMenu(m);
            let target = match &a {
                Act::App(id) => format!("shell:AppsFolder\\{id}"),
                Act::File(p) => p.clone(),
                _ => return,
            };
            match cmd {
                1 => {
                    self.hide();
                    shell_open(&target);
                }
                2 => {
                    self.hide();
                    ShellExecuteW(None, w!("runas"), &HSTRING::from(exe.clone().unwrap_or(target)), None, None, SW_SHOWNORMAL);
                }
                3 => {
                    if let Some(e) = exe {
                        let mut pins = crate::dock::PINS.lock().unwrap().clone();
                        if pinned {
                            pins.retain(|p| !p.eq_ignore_ascii_case(&e));
                        } else {
                            pins.push(e);
                        }
                        *crate::dock::PINS.lock().unwrap() = pins;
                        let _ = PostMessageW(crate::main_hwnd(), crate::dock::WM_APP_DOCKSAVE, WPARAM(0), LPARAM(0));
                        self.home.clear();
                    }
                }
                4 => {
                    if let Some(e) = exe {
                        self.hide();
                        crate::platform::reveal(&e);
                    }
                }
                5 => {
                    if let Act::App(id) = &a {
                        let name = APPS.lock().unwrap().as_ref().and_then(|v| v.iter().find(|x| &x.id == id).map(|x| x.name.clone())).unwrap_or_else(|| "Uygulama".into());
                        desktop_shortcut(&name, &target, exe.as_deref());
                    }
                }
                6 => {
                    self.hide();
                    shell_open("ms-settings:appsfeatures");
                }
                7 => {
                    self.hide();
                    ShellExecuteW(None, w!("openas"), &HSTRING::from(target), None, None, SW_SHOWNORMAL);
                }
                8 => crate::clip::set_text(&target),
                _ => {}
            }
        }
    }

    fn tray_app_menu(&mut self, i: usize) {
        let Some(a) = self.apps_bg.get(i).cloned() else { return };
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            for (id, t) in [(1usize, "Aç"), (4, "Dosya konumunu aç")] {
                let s = crate::i18n::tr(t).to_string();
                let _ = AppendMenuW(m, MF_STRING, id, &HSTRING::from(s));
            }
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            for (id, t) in [(2usize, "Kapat"), (3, "Zorla kapat")] {
                let s = crate::i18n::tr(t).to_string();
                let _ = AppendMenuW(m, MF_STRING, id, &HSTRING::from(s));
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN, p.x, p.y, 0, self.hwnd, None).0;
            let _ = DestroyMenu(m);
            match cmd {
                1 => {
                    self.hide();
                    activate_app(&a);
                }
                2 => {
                    close_app(a.pid, false);
                    self.apps_bg.remove(i);
                }
                3 => {
                    close_app(a.pid, true);
                    self.apps_bg.remove(i);
                }
                4 => {
                    self.hide();
                    run_hidden("explorer.exe", &[&format!("/select,{}", a.path)]);
                }
                _ => {}
            }
        }
    }

    fn draw_control(&mut self, o: &Opts, text: [f32; 3], shared: &Arc<Shared>) {
        let (w, h) = self.size;
        let q = shared.quick.lock().unwrap().clone();
        let m = shared.media.lock().unwrap().clone();
        let pad = 16.0;
        let iw = w - 2.0 * pad;
        let mut y = pad;
        let tw = (iw - 10.0) / 2.0;
        let tiles = [
            ('\u{E701}', "Wi-Fi", q.wifi, Act::Wifi, Act::WifiMore),
            ('\u{E702}', "Bluetooth", q.bt, Act::Bt, Act::BtMore),
        ];
        for (i, (ic, name, st, act, more)) in tiles.into_iter().enumerate() {
            let r = rect(pad + i as f32 * (tw + 10.0), y, tw, 60.0);
            let on = st == Some(true);
            let main = rect(r.left, r.top, tw - 38.0, 60.0);
            let mr = rect(r.right - 38.0, r.top, 38.0, 60.0);
            self.gfx.fill_rr(r, 14.0, if on { rgba(o.slider, 0.92) } else { rgba(text, 0.07) });
            if self.hov(main) {
                self.gfx.fill_rr(main, 14.0, rgba([1.0; 3], 0.08));
            }
            if self.hov(mr) {
                self.gfx.fill_rr(mr, 14.0, rgba([1.0; 3], 0.10));
            }
            let fg = if on { on_color(o.slider) } else { text };
            self.gfx.icon(ic, rect(r.left + 12.0, r.top, 22.0, 60.0), 16.0, rgba(fg, 0.95));
            self.gfx.text(name, rect(r.left + 42.0, r.top + 11.0, tw - 84.0, 20.0), 12.5, 650, rgba(fg, 0.95), Align::Left);
            let s = match st {
                Some(true) => "Açık",
                Some(false) => "Kapalı",
                None => "Yok",
            };
            self.gfx.text(s, rect(r.left + 42.0, r.top + 30.0, tw - 84.0, 18.0), 10.5, 500, rgba(fg, 0.7), Align::Left);
            self.gfx.line(mr.left, r.top + 16.0, mr.left, r.bottom - 16.0, rgba(fg, 0.2), 1.0);
            self.gfx.icon('\u{E76C}', mr, 11.0, rgba(fg, 0.8));
            if st.is_some() {
                self.hits.push((main, act));
            }
            self.hits.push((mr, more));
        }
        y += 70.0;
        let nl = self.c_nl;
        let small = [
            ('\u{E708}', "Gece ışığı", nl.unwrap_or(false), Act::Night, nl.is_some()),
            ('\u{EC15}', "Yansıt", false, Act::Cast, true),
            ('\u{E776}', "Erişilebilirlik", false, Act::A11y, true),
        ];
        let sw = (iw - 20.0) / 3.0;
        for (i, (ic, name, on, act, avail)) in small.into_iter().enumerate() {
            let r = rect(pad + i as f32 * (sw + 10.0), y, sw, 52.0);
            self.gfx.fill_rr(r, 12.0, if on { rgba(o.slider, 0.92) } else { rgba(text, if self.hov(r) { 0.11 } else { 0.07 }) });
            let fg = if on { on_color(o.slider) } else { text };
            let a = if avail { 0.9 } else { 0.35 };
            self.gfx.icon(ic, rect(r.left, r.top + 6.0, sw, 22.0), 15.0, rgba(fg, a));
            self.gfx.text(name, rect(r.left + 4.0, r.top + 30.0, sw - 8.0, 16.0), 10.0, 550, rgba(fg, a), Align::Center);
            if avail {
                self.hits.push((r, act));
            }
        }
        y += 64.0;
        if m.active {
            let r = rect(pad, y, iw, 82.0);
            self.gfx.fill_rr(r, 14.0, rgba(text, 0.07));
            let ar = rect(r.left + 12.0, r.top + 12.0, 58.0, 58.0);
            let art = m.art.clone();
            if let Some(a) = art {
                if self.art.as_ref().map(|x| x.0) != Some(m.art_ver) {
                    self.art = self.gfx.make_bitmap(a.0, a.1, &a.2).map(|b| (m.art_ver, b));
                }
            } else {
                self.art = None;
            }
            match &self.art {
                Some((_, b)) => {
                    let sz = unsafe { b.GetSize() };
                    let s = sz.width.min(sz.height);
                    self.gfx.image_rr_src(b, ar, 10.0, Some(rect((sz.width - s) / 2.0, (sz.height - s) / 2.0, s, s)));
                }
                None => {
                    self.gfx.fill_rr(ar, 10.0, rgba(o.slider, 0.7));
                    self.gfx.icon('\u{E8D6}', ar, 20.0, rgba([1.0; 3], 0.95));
                }
            }
            let tx = ar.right + 12.0;
            let tw2 = r.right - tx - 112.0;
            self.gfx.text_raw(&if m.title.is_empty() { crate::i18n::tr("Bilinmeyen parça") } else { m.title.as_str().into() }, rect(tx, r.top + 16.0, tw2, 20.0), 12.5, 650, rgba(text, 0.95), Align::Left);
            let sub = if m.artist.is_empty() { m.app.clone() } else { m.artist.clone() };
            self.gfx.text_raw(&sub, rect(tx, r.top + 38.0, tw2, 18.0), 11.0, 450, rgba(text, 0.6), Align::Left);
            let bx = r.right - 108.0;
            let btns = [('\u{E892}', 5u8), (if m.playing { '\u{E769}' } else { '\u{E768}' }, 3u8), ('\u{E893}', 4u8)];
            for (i, (ic, cmd)) in btns.into_iter().enumerate() {
                let br = rect(bx + i as f32 * 34.0, r.top + 24.0, 32.0, 32.0);
                if self.hov(br) {
                    self.gfx.fill_rr(br, 16.0, rgba(text, 0.1));
                }
                self.gfx.icon(ic, br, if cmd == 3 { 15.0 } else { 12.0 }, rgba(text, 0.9));
                self.hits.push((br, Act::Media(cmd)));
            }
            y += 92.0;
        }
        let (v, muted) = self.c_vol.unwrap_or((0.0, false));
        let v = match &self.slider {
            Some((Act::Vol, _)) => self.slider_val().unwrap_or(v),
            _ => v,
        };
        y = self.slider_row(y, if muted || v == 0.0 { '\u{E74F}' } else { '\u{E767}' }, v, Act::Mute, Act::Vol, o, text);
        if let Some(b) = q.brightness {
            let bv = match &self.slider {
                Some((Act::Bright, _)) => self.slider_val().unwrap_or(b as f32 / 100.0),
                _ => self.bright.unwrap_or(b as f32 / 100.0),
            };
            y = self.slider_row(y, '\u{E706}', bv, Act::Bright, Act::Bright, o, text);
        }
        let _ = y;
        let fy = h - 52.0;
        self.gfx.line(0.0, fy, w, fy, rgba(text, 0.08), 1.0);
        if let Some((p, ch)) = self.c_bat {
            let bi = if ch { '\u{EA93}' } else { char::from_u32(0xE850 + (p as u32 / 10).min(10)).unwrap_or('\u{E83F}') };
            self.gfx.icon(bi, rect(pad, fy, 22.0, 52.0), 14.0, rgba(text, 0.8));
            self.gfx.text(&format!("%{p}{}", if ch { " · şarjda" } else { "" }), rect(pad + 28.0, fy, 160.0, 52.0), 11.5, 550, rgba(text, 0.75), Align::Left);
        } else {
            let now = chrono::Local::now();
            self.gfx.text(&now.format("%d.%m.%Y").to_string(), rect(pad, fy, 160.0, 52.0), 11.5, 550, rgba(text, 0.7), Align::Left);
        }
        let ar = rect(w - pad - 36.0, fy + 8.0, 36.0, 36.0);
        let sr = rect(w - pad - 78.0, fy + 8.0, 36.0, 36.0);
        for (r, ic, act) in [(sr, '\u{E713}', Act::Settings), (ar, '\u{E9E9}', Act::OpenAda)] {
            if self.hov(r) {
                self.gfx.fill_rr(r, 10.0, rgba(text, 0.08));
            }
            self.gfx.icon(ic, r, 14.0, rgba(text, 0.85));
            self.hits.push((r, act));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn slider_row(&mut self, y: f32, ic: char, v: f32, icon_act: Act, act: Act, o: &Opts, text: [f32; 3]) -> f32 {
        let (w, _) = self.size;
        let pad = 16.0;
        let ir = rect(pad, y + 4.0, 34.0, 34.0);
        if self.hov(ir) && icon_act != act {
            self.gfx.fill_rr(ir, 17.0, rgba(text, 0.08));
        }
        self.gfx.icon(ic, ir, 15.0, rgba(text, 0.9));
        if icon_act != act {
            self.hits.push((ir, icon_act));
        }
        let tr = rect(pad + 44.0, y + 4.0, w - 2.0 * pad - 96.0, 34.0);
        let cy = (tr.top + tr.bottom) / 2.0;
        let track = rect(tr.left, cy - 2.5, tr.right - tr.left, 5.0);
        self.gfx.fill_rr(track, 2.5, rgba(text, 0.15));
        let fw = (tr.right - tr.left) * v.clamp(0.0, 1.0);
        self.gfx.fill_rr(rect(tr.left, cy - 2.5, fw.max(5.0), 5.0), 2.5, rgba(o.slider, 1.0));
        self.gfx.circle(tr.left + fw, cy, 9.0, rgba([1.0; 3], 1.0));
        self.gfx.circle(tr.left + fw, cy, 5.0, rgba(o.slider, 1.0));
        self.gfx.text(&format!("{:.0}", v * 100.0), rect(tr.right + 8.0, y + 4.0, 36.0, 34.0), 12.0, 600, rgba(text, 0.75), Align::Right);
        self.hits.push((rect(tr.left - 8.0, tr.top, tr.right - tr.left + 16.0, 34.0), act));
        y + 46.0
    }

    fn slider_val(&self) -> Option<f32> {
        let (_, r) = self.slider.as_ref()?;
        let m = self.mouse?;
        Some(((m.0 - (r.left + 8.0)) / (r.right - r.left - 16.0)).clamp(0.0, 1.0))
    }

    fn act_at(&self, p: (f32, f32)) -> Option<(Rect, Act)> {
        self.hits.iter().rev().find(|(r, _)| crate::gfx::contains(*r, p)).cloned()
    }

    fn run(&mut self, a: Act, _o: &Opts, _shared: &Arc<Shared>) {
        match a {
            Act::Url(u) => {
                crate::search::remember(&self.query, &u);
                self.hide();
                shell_open(&u);
            }
            Act::Copy(s) => {
                self.hide();
                crate::clip::set_text(&s);
            }
            Act::Cmd(c) => {
                self.hide();
                crate::search::QUEUE.lock().unwrap().push(c);
                post_main(9, 0);
            }
            Act::App(id) => {
                crate::search::remember(&self.query, &id);
                self.hide();
                shell_open(&format!("shell:AppsFolder\\{id}"));
            }
            Act::File(p) => {
                crate::search::remember(&self.query, &p);
                self.hide();
                shell_open(&p);
            }
            Act::AllApps => {
                self.all = true;
                self.scroll = 0.0;
            }
            Act::Back => self.all = false,
            Act::Web => {
                let q = crate::ai::urlencode(&self.query);
                self.hide();
                shell_open(&format!("https://www.google.com/search?q={q}"));
            }
            Act::Settings => {
                self.hide();
                shell_open("ms-settings:");
            }
            Act::UserFolder => {
                self.hide();
                if let Ok(p) = std::env::var("USERPROFILE") {
                    shell_open(&p);
                }
            }
            Act::Power => self.power_menu(),
            Act::Wifi => post_main(1, 0),
            Act::Bt => post_main(2, 0),
            Act::WifiMore => {
                self.hide();
                post_main(7, 1);
            }
            Act::BtMore => {
                self.hide();
                post_main(7, 2);
            }
            Act::A11y => {
                self.hide();
                post_main(7, 3);
            }
            Act::Cast => {
                self.hide();
                crate::quick2::cast_menu();
            }
            Act::Night => {
                let _ = crate::quick2::toggle_night_light();
                self.c_nl = self.c_nl.map(|b| !b);
            }
            Act::Media(c) => post_main(c as usize, 0),
            Act::Mute => {
                self.vol.toggle_mute();
                self.c_vol = self.vol.get();
            }
            Act::OpenAda => {
                self.hide();
                post_main(7, 0);
            }
            Act::TrayApp(i) => {
                if let Some(a) = self.apps_bg.get(i).cloned() {
                    self.hide();
                    activate_app(&a);
                }
            }
            Act::Vol | Act::Bright => {}
        }
    }

    fn power_menu(&mut self) {
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let items = [(1u32, "Kilitle"), (2, "Uyku"), (3, "Oturumu kapat"), (4, "Yeniden başlat"), (5, "Bilgisayarı kapat")];
            for (id, t) in items {
                let s = crate::i18n::tr(t).to_string();
                let _ = AppendMenuW(m, MF_STRING, id as usize, &HSTRING::from(s));
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_RIGHTALIGN, p.x, p.y, 0, self.hwnd, None).0 as u32;
            let _ = DestroyMenu(m);
            if cmd == 0 {
                return;
            }
            self.hide();
            match cmd {
                1 => crate::platform::lock(),
                2 => run_hidden("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
                3 => run_hidden("shutdown.exe", &["/l"]),
                4 => run_hidden("shutdown.exe", &["/r", "/t", "0"]),
                _ => run_hidden("shutdown.exe", &["/s", "/t", "0"]),
            }
        }
    }

    fn apply_slider(&mut self, done: bool) {
        let Some((a, _)) = self.slider.clone() else { return };
        let Some(v) = self.slider_val() else { return };
        match a {
            Act::Vol => {
                self.vol.set(v);
                self.c_vol = Some((v, false));
            }
            Act::Bright => {
                self.bright = Some(v);
                if done {
                    post_main(6, (v * 100.0).round() as isize);
                }
            }
            _ => {}
        }
    }

    fn pt(&self, lp: LPARAM) -> (f32, f32) {
        ((lp.0 & 0xffff) as i16 as f32 / self.scale, ((lp.0 >> 16) & 0xffff) as i16 as f32 / self.scale)
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM, shared: &Arc<Shared>, o: &Opts) -> Option<LRESULT> {
        match msg {
            WM_ACTIVATE => {
                if (wp.0 & 0xffff) as u32 == WA_INACTIVE && self.visible && self.slider.is_none() {
                    self.hide();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                self.mouse = Some(self.pt(lp));
                if !self.tracking {
                    self.tracking = true;
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                if self.slider.is_some() {
                    self.apply_slider(false);
                }
                self.dirty = true;
                request_anim();
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                if self.slider.is_none() {
                    self.mouse = None;
                }
                self.dirty = true;
                request_anim();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let p = self.pt(lp);
                self.mouse = Some(p);
                if self.kind == Kind::Start && p.1 < 62.0 {
                    unsafe { force_foreground(self.hwnd) };
                    self.qall = false;
                    self.caret_on = true;
                }
                let hit = self.act_at(p);
                self.down = hit.as_ref().map(|h| h.1.clone());
                if let Some((r, a @ (Act::Vol | Act::Bright))) = hit {
                    self.slider = Some((a, r));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.apply_slider(false);
                }
                self.draw(o, shared);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let p = self.pt(lp);
                if self.slider.is_some() {
                    self.mouse = Some(p);
                    self.apply_slider(true);
                    self.slider = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.draw(o, shared);
                    return Some(LRESULT(0));
                }
                let down = self.down.take();
                if let Some((_, a)) = self.act_at(p) {
                    if Some(&a) == down.as_ref() {
                        self.run(a, o, shared);
                    }
                }
                if self.visible {
                    self.layout_if_needed(o, shared);
                    self.draw(o, shared);
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let p = self.pt(lp);
                match self.act_at(p) {
                    Some((_, Act::TrayApp(i))) => {
                        self.tray_app_menu(i);
                        if self.visible {
                            self.layout(o, shared);
                            self.draw(o, shared);
                        }
                    }
                    Some((_, a @ (Act::App(_) | Act::File(_)))) => {
                        self.start_item_menu(a);
                        if self.visible {
                            self.draw(o, shared);
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let d = ((wp.0 >> 16) & 0xffff) as i16 as f32;
                if self.kind == Kind::Start && self.all {
                    self.scroll -= d / 120.0 * 80.0;
                } else if self.kind == Kind::Control {
                    if let Some((v, _)) = self.c_vol {
                        let nv = (v + d / 120.0 * 0.02).clamp(0.0, 1.0);
                        self.vol.set(nv);
                        self.c_vol = Some((nv, false));
                    }
                }
                self.draw(o, shared);
                Some(LRESULT(0))
            }
            WM_CHAR => {
                if self.kind != Kind::Start {
                    return Some(LRESULT(0));
                }
                self.caret_on = true;
                let c = char::from_u32(wp.0 as u32).unwrap_or('\0');
                match c {
                    '\u{1}' => self.qall = !self.query.is_empty(),
                    '\u{3}' | '\u{18}' => {
                        if !self.query.is_empty() {
                            crate::clip::set_text(&self.query);
                            if c == '\u{18}' {
                                self.query.clear();
                                self.sel = 0;
                            }
                        }
                        self.qall = false;
                    }
                    '\u{16}' => {
                        if let Some(t) = crate::clip::get_text() {
                            let line: String = t.lines().next().unwrap_or("").trim().chars().filter(|c| !c.is_control()).collect();
                            if self.qall {
                                self.query.clear();
                            }
                            self.query.push_str(&line);
                            self.sel = 0;
                        }
                        self.qall = false;
                    }
                    '\u{8}' => {
                        if self.qall {
                            self.query.clear();
                        } else {
                            self.query.pop();
                        }
                        self.qall = false;
                        self.sel = 0;
                    }
                    '\u{7f}' => {
                        if self.qall {
                            self.query.clear();
                        } else {
                            let t = self.query.trim_end().len();
                            self.query.truncate(t);
                            let cut = self.query.rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
                            self.query.truncate(cut);
                        }
                        self.qall = false;
                        self.sel = 0;
                    }
                    '\r' | '\u{1b}' | '\t' => {}
                    c if !c.is_control() => {
                        if self.qall {
                            self.query.clear();
                            self.qall = false;
                        }
                        self.query.push(c);
                        self.sel = 0;
                    }
                    _ => {}
                }
                // Hızlı yazılan harfler tek karede toplanır.
                self.dirty = true;
                request_anim();
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                match vk {
                    VK_ESCAPE => {
                        if self.qall {
                            self.qall = false;
                        } else if !self.query.is_empty() {
                            self.query.clear();
                        } else if self.all {
                            self.all = false;
                        } else {
                            self.hide();
                            return Some(LRESULT(0));
                        }
                    }
                    VK_DOWN => self.sel += 1,
                    VK_UP => self.sel = self.sel.saturating_sub(1),
                    VK_RETURN if !self.query.is_empty() => {
                        let res = self.results(shared);
                        let a = res.get(self.sel).map(|f| f.act.clone()).unwrap_or(Act::Web);
                        self.run(a, o, shared);
                        return Some(LRESULT(0));
                    }
                    _ => return None,
                }
                self.draw(o, shared);
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == T_CARET => {
                let focused = unsafe { GetForegroundWindow() } == self.hwnd;
                self.caret_on = focused && !self.caret_on;
                self.draw(o, shared);
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.refresh_cache();
                self.layout_if_needed(o, shared);
                self.draw(o, shared);
                Some(LRESULT(0))
            }
            WM_APP_ICON => {
                self.dirty = true;
                request_anim();
                Some(LRESULT(0))
            }
            WM_APP_APPS => {
                self.found = None;
                if let Some(r) = RECENT.lock().unwrap().clone() {
                    self.recent = r;
                }
                self.draw(o, shared);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn layout_if_needed(&mut self, o: &Opts, shared: &Arc<Shared>) {
        if self.visible && (self.content_h(shared) - self.size.1).abs() > 0.5 {
            self.layout(o, shared);
        }
    }
}
