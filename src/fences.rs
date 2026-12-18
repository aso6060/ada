use crate::gfx::{inset, rect, rgba, Align, Gfx, Rect};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_FENCE_ICONS: u32 = WM_APP + 60;
const WM_FENCE_SCAN: u32 = WM_APP + 61;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_FENCE_RESTORE: u32 = WM_APP + 62;
pub const WM_FENCE_MARQUEE: u32 = WM_APP + 63;
pub const WM_FENCE_KEY: u32 = WM_APP + 64;
const WM_FENCE_TRASHED: u32 = WM_APP + 65;
pub static MARQUEE_SEL: AtomicBool = AtomicBool::new(false);
static TRASHED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub static MARQUEE_RECT: Mutex<RECT> = Mutex::new(RECT { left: 0, top: 0, right: 0, bottom: 0 });

pub fn msg_hwnd() -> Option<HWND> {
    let v = MSG_HWND.load(Ordering::Relaxed);
    (v != 0).then_some(HWND(v as _))
}
const T_SCAN: usize = 1;
const T_REBUILD: usize = 2;

const RECYCLE: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
const STORE: &str = "kutular.json";

const TITLE_H: f32 = 30.0;
const PAD: f32 = 8.0;
const RADIUS: f32 = 10.0;
const GAP: f32 = 10.0;
const BORDER: f32 = 6.0;

const SIZES: [(f32, f32, f32); 3] = [(32.0, 76.0, 74.0), (44.0, 86.0, 88.0), (60.0, 100.0, 104.0)];

#[derive(Clone, Copy, PartialEq)]
pub struct Opts {
    pub hide_icons: bool,
    pub dark: bool,
    pub accent: [f32; 3],
    pub alpha: f32,
    pub glass: [f32; 3],
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct FenceCfg {
    id: u32,
    name: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rolled: bool,
    catch_all: bool,
    icon: u8,
    items: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Store {
    fences: Vec<FenceCfg>,
    next_id: u32,
    hid: bool,
}

#[derive(Clone)]
struct Entry {
    key: String,
    name: String,
    dir: bool,
}

static PIX: Mutex<Option<HashMap<String, (u32, u32, Vec<u8>)>>> = Mutex::new(None);
static ICON_TX: Mutex<Option<Sender<(String, u32)>>> = Mutex::new(None);
static ICON_POSTED: AtomicBool = AtomicBool::new(false);
static MSG_HWND: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_MSG: AtomicU32 = AtomicU32::new(0);
static HID: AtomicBool = AtomicBool::new(false);

enum Act {
    Menu(HWND, Option<usize>, POINT),
    Drag(Vec<String>),
    Open(Vec<String>),
    Trash(Vec<String>),
    Pos(HWND, i32, i32, i32, i32),
    MoveTo(HWND, i32, i32),
    Focus(HWND),
    Restore(HWND),
}

thread_local! {
    static M: RefCell<Option<Mgr>> = const { RefCell::new(None) };
    static ACTS: RefCell<Vec<Act>> = const { RefCell::new(Vec::new()) };
}

fn defer(a: Act) {
    ACTS.with(|v| v.borrow_mut().push(a));
}

struct Fence {
    hwnd: HWND,
    gfx: Gfx,
    cfg: FenceCfg,
    scale: f32,
    size: (f32, f32),
    items: Vec<Entry>,
    bmps: HashMap<String, ID2D1Bitmap>,
    hits: Vec<(Rect, usize)>,
    grid: (f32, f32, f32, f32, usize),
    hover: Option<usize>,
    sel: Vec<String>,
    scroll: f32,
    max_scroll: f32,
    drop_at: Option<usize>,
    edit: Option<String>,
    down: Option<(i32, i32, String, Instant)>,
    last_click: Option<(String, Instant)>,
    tracking: bool,
    mv: Option<(i32, i32, i32, i32, bool)>,
}

struct Mgr {
    o: Opts,
    fences: Vec<Fence>,
    desk: Vec<Entry>,
    next_id: u32,
    hid: bool,
    msg: HWND,
    watch_stop: isize,
    pending: HashSet<String>,
    saved: RefCell<String>,
}

pub fn sync(on: bool, o: Opts) {
    crate::marquee::set_enabled(on && o.hide_icons);
    if on && o.hide_icons {
        crate::hooks::start(crate::main_hwnd());
    }
    M.with(|m| {
        let Ok(mut m) = m.try_borrow_mut() else { return };
        if !on {
            match m.take() {
                Some(mg) => mg.destroy(),
                None => {
                    let mut st: Store = crate::config::load_json(STORE);
                    if st.hid {
                        set_win_icons(true);
                        st.hid = false;
                        crate::config::save_json(STORE, &st);
                    }
                }
            }
            return;
        }
        if let Some(mg) = m.as_mut() {
            if mg.o != o {
                mg.o = o;
                mg.apply_hide();
                mg.redraw_all();
            }
            return;
        }
        *m = Mgr::start(o);
    });
    run_acts();
}

pub fn new_fence() {
    with_mgr(|m| {
        let s = m.fences.first().map(|f| f.scale).unwrap_or_else(|| unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0);
        let wa = work_area(&RECT::default());
        let k = (m.fences.len() as i32 % 6) * (24.0 * s) as i32;
        let pt = POINT { x: (wa.left + wa.right) / 2 - (150.0 * s) as i32 + k, y: (wa.top + wa.bottom) / 2 - (100.0 * s) as i32 + k };
        m.add_fence(pt, s);
    });
}

pub fn shutdown() {
    M.with(|m| {
        if let Ok(mut m) = m.try_borrow_mut() {
            if let Some(mg) = m.take() {
                mg.destroy();
            }
        }
    });
}

pub fn emergency_restore() {
    if HID.load(Ordering::Acquire) {
        set_win_icons(true);
    }
}

fn desktop_list() -> Option<HWND> {
    unsafe {
        let mut dv = HWND::default();
        if let Ok(pm) = FindWindowW(w!("Progman"), None) {
            dv = FindWindowExW(pm, None, w!("SHELLDLL_DefView"), None).unwrap_or_default();
        }
        if dv.is_invalid() {
            let mut w = HWND::default();
            while let Ok(n) = FindWindowExW(None, w, w!("WorkerW"), None) {
                w = n;
                if let Ok(d) = FindWindowExW(w, None, w!("SHELLDLL_DefView"), None) {
                    dv = d;
                    break;
                }
            }
        }
        if dv.is_invalid() {
            return None;
        }
        FindWindowExW(dv, None, w!("SysListView32"), None).ok()
    }
}

fn reg_dword(sub: PCWSTR, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::*;
    let mut v = 0u32;
    let mut len = 4u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, sub, &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut len)) }
        .ok()
        .ok()
        .map(|_| v)
}

fn user_hides_icons() -> bool {
    reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"), "HideIcons") == Some(1)
}

fn set_win_icons(show: bool) {
    let Some(lv) = desktop_list() else { return };
    unsafe {
        let vis = IsWindowVisible(lv).as_bool();
        if show && !vis && !user_hides_icons() {
            let _ = ShowWindow(lv, SW_SHOWNA);
        } else if !show && vis {
            let _ = ShowWindow(lv, SW_HIDE);
        }
    }
}

fn desktop_icon_shown(clsid: &str, default: bool) -> bool {
    match reg_dword(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel"), clsid.trim_start_matches("::")) {
        Some(v) => v == 0,
        None => default,
    }
}

fn desktop_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for id in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
        if let Some(p) = crate::search::known(id) {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

fn entry_for(p: &Path, dir: bool) -> Entry {
    let file = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = file.to_lowercase();
    let name = if !dir && [".lnk", ".url", ".appref-ms", ".website"].iter().any(|x| lower.ends_with(x)) {
        p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(file)
    } else {
        file
    };
    Entry { key: p.to_string_lossy().into_owned(), name, dir }
}

fn scan() -> Vec<Entry> {
    use std::os::windows::fs::MetadataExt;
    let mut out = Vec::new();
    for d in desktop_dirs() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 {
                continue;
            }
            out.push(entry_for(&e.path(), md.is_dir()));
        }
    }
    if desktop_icon_shown(RECYCLE, true) {
        out.push(Entry { key: RECYCLE.into(), name: crate::i18n::trs("Geri Dönüşüm Kutusu"), dir: true });
    }
    if desktop_icon_shown(THIS_PC, false) {
        out.push(Entry { key: THIS_PC.into(), name: crate::i18n::trs("Bu Bilgisayar"), dir: true });
    }
    out
}

fn is_app(key: &str) -> bool {
    let l = key.to_lowercase();
    [".lnk", ".url", ".exe", ".appref-ms", ".website"].iter().any(|x| l.ends_with(x))
}

fn watcher(dirs: Vec<PathBuf>, stop: isize) {
    unsafe {
        let mut hs = vec![HANDLE(stop as _)];
        for d in &dirs {
            if let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(d.as_os_str()), FALSE, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME) {
                hs.push(h);
            }
        }
        loop {
            let r = WaitForMultipleObjects(&hs, FALSE, INFINITE);
            let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if i == 0 || i >= hs.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
            for h in &hs[1..] {
                let _ = FindNextChangeNotification(*h);
            }
            let _ = PostMessageW(HWND(MSG_HWND.load(Ordering::Relaxed) as _), WM_FENCE_SCAN, WPARAM(0), LPARAM(0));
        }
        for h in &hs[1..] {
            let _ = FindCloseChangeNotification(*h);
        }
        let _ = CloseHandle(hs[0]);
    }
}

fn shell_image(key: &str, sz: u32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let it: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(key), None).ok()?;
        let f: IShellItemImageFactory = it.cast().ok()?;
        let hb = f.GetImage(SIZE { cx: sz as i32, cy: sz as i32 }, SIIGBF_BIGGERSIZEOK | SIIGBF_RESIZETOFIT).ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(hb, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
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

fn request_icon(key: &str, px: u32) {
    let mut g = ICON_TX.lock().unwrap();
    if g.is_none() {
        let (tx, rx) = channel::<(String, u32)>();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            while let Ok((key, sz)) = rx.recv() {
                let ck = format!("{sz}|{key}");
                if PIX.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&ck)) {
                    continue;
                }
                let v = shell_image(&key, sz).unwrap_or((0, 0, Vec::new()));
                PIX.lock().unwrap().get_or_insert_with(HashMap::new).insert(ck, v);
                if !ICON_POSTED.swap(true, Ordering::AcqRel) {
                    unsafe {
                        let _ = PostMessageW(HWND(MSG_HWND.load(Ordering::Relaxed) as _), WM_FENCE_ICONS, WPARAM(0), LPARAM(0));
                    }
                }
            }
        });
        *g = Some(tx);
    }
    if let Some(tx) = g.as_ref() {
        let _ = tx.send((key.to_string(), px));
    }
}

fn register_classes() -> HINSTANCE {
    unsafe {
        let hinst: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        let cur = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(fence_proc),
            hInstance: hinst,
            lpszClassName: w!("AdaFence"),
            hCursor: cur,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let wc2 = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(msg_proc), hInstance: hinst, lpszClassName: w!("AdaFenceMsg"), ..Default::default() };
        RegisterClassExW(&wc2);
        hinst
    }
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32)
}

fn win_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}

fn work_area(r: &RECT) -> RECT {
    unsafe {
        let mon = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        mi.rcWork
    }
}

extern "system" fn fence_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_WINDOWPOSCHANGING => {
                let p = lp.0 as *mut WINDOWPOS;
                if !p.is_null() && (*p).flags.0 & SWP_NOZORDER.0 == 0 {
                    (*p).hwndInsertAfter = HWND_BOTTOM;
                }
                return DefWindowProcW(h, msg, wp, lp);
            }
            _ => {}
        }
    }
    let r = M.with(|m| {
        let Ok(mut m) = m.try_borrow_mut() else { return None };
        m.as_mut().and_then(|mg| mg.handle(h, msg, wp, lp))
    });
    run_acts();
    match r {
        Some(v) => v,
        None => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

extern "system" fn msg_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let tb = TASKBAR_MSG.load(Ordering::Relaxed);
        match msg {
            WM_FENCE_ICONS => {
                ICON_POSTED.store(false, Ordering::Release);
                with_mgr(|m| m.redraw_all());
                LRESULT(0)
            }
            WM_FENCE_SCAN => {
                let _ = SetTimer(h, T_SCAN, 40, None);
                LRESULT(0)
            }
            WM_FENCE_MARQUEE => {
                let r = *MARQUEE_RECT.lock().unwrap();
                with_mgr(|m| m.marquee(wp.0, r));
                LRESULT(0)
            }
            WM_FENCE_KEY => {
                with_mgr(|m| {
                    m.key(wp.0 as u16, false);
                });
                LRESULT(0)
            }
            WM_FENCE_TRASHED => {
                let done = std::mem::take(&mut *TRASHED.lock().unwrap());
                with_mgr(|m| {
                    for k in &done {
                        m.pending.remove(k);
                    }
                    m.rescan();
                });
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                let _ = SetTimer(h, T_REBUILD, 800, None);
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = KillTimer(h, wp.0);
                match wp.0 {
                    T_SCAN => with_mgr(|m| m.rescan()),
                    T_REBUILD => with_mgr(|m| m.rebuild()),
                    _ => {}
                }
                LRESULT(0)
            }
            m if tb != 0 && m == tb => {
                let _ = SetTimer(h, T_REBUILD, 1500, None);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

fn with_mgr(f: impl FnOnce(&mut Mgr)) {
    M.with(|m| {
        if let Ok(mut m) = m.try_borrow_mut() {
            if let Some(mg) = m.as_mut() {
                f(mg);
            }
        }
    });
    run_acts();
}

fn run_acts() {
    loop {
        let acts: Vec<Act> = ACTS.with(|v| std::mem::take(&mut *v.borrow_mut()));
        if acts.is_empty() {
            return;
        }
        for a in acts {
            match a {
                Act::MoveTo(h, x, y) => unsafe {
                    let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                },
                Act::Pos(h, x, y, w, hh) => unsafe {
                    let _ = SetWindowPos(h, None, x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
                },
                Act::Focus(h) => unsafe {
                    let _ = SetForegroundWindow(h);
                    let _ = SetFocus(h);
                },
                Act::Restore(h) => unsafe {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                },
                Act::Open(keys) => open_items(keys),
                Act::Trash(paths) => trash(paths),
                Act::Drag(paths) => {
                    let _ = crate::dnd::drag_out(&paths, false);
                }
                Act::Menu(h, item, pt) => show_menu(h, item, pt),
            }
        }
    }
}

fn shell_thread(f: impl FnOnce() + Send + 'static) {
    unsafe {
        let _ = AllowSetForegroundWindow(u32::MAX);
    }
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        f();
        CoUninitialize();
    });
}

fn launch(file: &str, args: Option<String>) {
    let dir = Path::new(file).parent().filter(|p| p.is_dir()).map(|p| HSTRING::from(p.as_os_str()));
    let file = HSTRING::from(file);
    let args = args.map(HSTRING::from);
    let mut ei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut ei);
    }
}

fn open_items(keys: Vec<String>) {
    for key in keys {
        shell_thread(move || {
            if key.starts_with("::") {
                launch("explorer.exe", Some(format!("shell:{key}")));
            } else {
                launch(&key, None);
            }
        });
    }
}

fn trash(paths: Vec<String>) {
    shell_thread(move || {
        let mut from: Vec<u16> = Vec::new();
        for p in &paths {
            from.extend(p.encode_utf16());
            from.push(0);
        }
        from.push(0);
        let flags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING).0 as u16;
        let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: PCWSTR(from.as_ptr()), fFlags: flags, ..Default::default() };
        unsafe {
            let _ = SHFileOperationW(&mut op);
        }
        TRASHED.lock().unwrap().extend(paths);
        if let Some(h) = msg_hwnd() {
            unsafe {
                let _ = PostMessageW(h, WM_FENCE_TRASHED, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn open_location(key: &str) {
    if key.starts_with("::") {
        return;
    }
    let arg = format!("/select,\"{key}\"");
    shell_thread(move || launch("explorer.exe", Some(arg)));
}

const C_OPEN: usize = 1;
const C_LOCATE: usize = 2;
const C_UNFENCE: usize = 3;
const C_TRASH: usize = 4;
const C_NEW: usize = 10;
const C_RENAME: usize = 11;
const C_ROLL: usize = 12;
const C_SORT: usize = 13;
const C_DELETE: usize = 14;
const C_DESKTOP: usize = 15;
const C_REFRESH: usize = 16;
const C_SIZE: usize = 20;
const C_MOVE: usize = 100;

struct MenuInfo {
    key: Option<String>,
    keys: Vec<String>,
    desk_item: bool,
    catch_all: bool,
    rolled: bool,
    icon: u8,
    others: Vec<(usize, String)>,
}

fn show_menu(h: HWND, item: Option<usize>, pt: POINT) {
    let mut info = None;
    M.with(|m| {
        if let Ok(m) = m.try_borrow() {
            if let Some(mg) = m.as_ref() {
                info = mg.menu_info(h, item);
            }
        }
    });
    let Some(info) = info else { return };
    let cmd = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |m: HMENU, id: usize, s: &str, flags: MENU_ITEM_FLAGS| {
            let _ = AppendMenuW(m, MF_STRING | flags, id, &HSTRING::from(crate::i18n::trs(s)));
        };
        let sep = |m: HMENU| {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        };
        if let Some(k) = &info.key {
            let n = info.keys.len();
            if n > 1 {
                add(menu, 0, &format!("{n} öğe seçili"), MF_GRAYED);
                sep(menu);
            }
            add(menu, C_OPEN, if n > 1 { "Hepsini aç" } else { "Aç" }, MENU_ITEM_FLAGS(0));
            if !k.starts_with("::") {
                add(menu, C_LOCATE, "Dosya konumunu aç", MENU_ITEM_FLAGS(0));
            }
            if !info.others.is_empty() {
                if let Ok(sub) = CreatePopupMenu() {
                    for (j, name) in &info.others {
                        add(sub, C_MOVE + j, name, MENU_ITEM_FLAGS(0));
                    }
                    let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Şu kutuya taşı")));
                }
            }
            if !k.starts_with("::") && (!info.catch_all || !info.desk_item) {
                add(menu, C_UNFENCE, "Kutudan çıkar", MENU_ITEM_FLAGS(0));
            }
            if info.desk_item {
                add(menu, C_TRASH, "Sil (Geri Dönüşüm Kutusu'na)", MENU_ITEM_FLAGS(0));
            }
            sep(menu);
        }
        add(menu, C_NEW, "Yeni kutu", MENU_ITEM_FLAGS(0));
        add(menu, C_RENAME, "Yeniden adlandır", MENU_ITEM_FLAGS(0));
        add(menu, C_ROLL, if info.rolled { "Kutuyu aç" } else { "Kutuyu katla" }, MENU_ITEM_FLAGS(0));
        add(menu, C_SORT, "Ada göre sırala", MENU_ITEM_FLAGS(0));
        if let Ok(sub) = CreatePopupMenu() {
            for (i, s) in ["Küçük", "Orta", "Büyük"].iter().enumerate() {
                add(sub, C_SIZE + i, s, if info.icon as usize == i { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
            }
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Simge boyutu")));
        }
        sep(menu);
        add(menu, C_DESKTOP, "Masaüstü klasörünü aç", MENU_ITEM_FLAGS(0));
        add(menu, C_REFRESH, "Yenile", MENU_ITEM_FLAGS(0));
        add(menu, C_DELETE, "Kutuyu sil", if info.catch_all { MF_GRAYED } else { MENU_ITEM_FLAGS(0) });
        let _ = SetForegroundWindow(h);
        let r = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, None);
        let _ = DestroyMenu(menu);
        r.0 as usize
    };
    if cmd == 0 {
        return;
    }
    match cmd {
        C_TRASH => with_mgr(|m| m.trash_desk(info.keys.clone())),
        C_DESKTOP => {
            if let Some(d) = desktop_dirs().first() {
                open_items(vec![d.to_string_lossy().into_owned()]);
            }
        }
        _ => with_mgr(|m| m.command(h, info.keys.clone(), cmd, pt)),
    }
}

impl Mgr {
    fn start(o: Opts) -> Option<Mgr> {
        let hinst = register_classes();
        unsafe {
            if TASKBAR_MSG.load(Ordering::Relaxed) == 0 {
                TASKBAR_MSG.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
            }
        }
        let msg = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, w!("AdaFenceMsg"), w!("Ada Kutular"), WS_POPUP, 0, 0, 0, 0, None, None, hinst, None) }.ok()?;
        MSG_HWND.store(msg.0 as isize, Ordering::Relaxed);
        let stop = unsafe { CreateEventW(None, TRUE, FALSE, None) }.map(|h| h.0 as isize).unwrap_or(0);
        if stop != 0 {
            let dirs = desktop_dirs();
            std::thread::spawn(move || watcher(dirs, stop));
        }
        let st: Store = crate::config::load_json(STORE);
        let mut mg = Mgr { o, fences: Vec::new(), desk: scan(), next_id: st.next_id.max(1), hid: st.hid, msg, watch_stop: stop, pending: HashSet::new(), saved: RefCell::new(String::new()) };
        let mut cfgs = st.fences;
        if cfgs.is_empty() {
            cfgs = mg.first_run();
        }
        if !cfgs.iter().any(|c| c.catch_all) {
            if let Some(c) = cfgs.last_mut() {
                c.catch_all = true;
            }
        }
        for c in cfgs {
            mg.next_id = mg.next_id.max(c.id + 1);
            if let Some(f) = Fence::create(hinst, c) {
                mg.fences.push(f);
            }
        }
        mg.distribute();
        mg.apply_hide();
        mg.save();
        mg.redraw_all();
        Some(mg)
    }

    fn destroy(mut self) {
        for f in self.fences.drain(..) {
            f.destroy();
        }
        if self.hid {
            set_win_icons(true);
            HID.store(false, Ordering::Release);
        }
        unsafe {
            if self.watch_stop != 0 {
                let _ = SetEvent(HANDLE(self.watch_stop as _));
            }
            let _ = DestroyWindow(self.msg);
        }
        MSG_HWND.store(0, Ordering::Relaxed);
        let mut st: Store = crate::config::load_json(STORE);
        st.hid = false;
        crate::config::save_json(STORE, &st);
    }

    fn first_run(&mut self) -> Vec<FenceCfg> {
        let s = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let work = unsafe {
            let m = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(m, &mut mi);
            mi.rcWork
        };
        let gap = (GAP * 2.0 * s) as i32;
        let w = (360.0 * s) as i32;
        let mut x = work.left + gap;
        let y = work.top + gap;
        let mut out = Vec::new();
        let folders: Vec<String> = self.desk.iter().filter(|e| e.dir && !e.key.starts_with("::")).map(|e| e.key.clone()).collect();
        let apps: Vec<String> = self.desk.iter().filter(|e| !e.dir && is_app(&e.key)).map(|e| e.key.clone()).collect();
        let rest = self.desk.len() - folders.len() - apps.len();
        for (name, items, catch_all) in [("Klasörler", folders, false), ("Uygulamalar", apps, false), ("Masaüstü", Vec::new(), true)] {
            let n = if catch_all { rest } else { items.len() };
            if n == 0 && !catch_all {
                continue;
            }
            let (_, cw, ch) = SIZES[1];
            let cols = (((360.0 - PAD * 2.0) / cw).floor() as usize).max(1);
            let rows = n.div_ceil(cols).max(1);
            let hd = (TITLE_H + PAD * 2.0 + rows as f32 * ch).clamp(150.0, 520.0);
            let id = self.next_id;
            self.next_id += 1;
            out.push(FenceCfg { id, name: crate::i18n::trs(name), x, y, w, h: (hd * s) as i32, rolled: false, catch_all, icon: 1, items });
            x += w + gap;
        }
        out
    }

    fn save(&self) {
        let st = Store { fences: self.fences.iter().map(|f| f.cfg.clone()).collect(), next_id: self.next_id, hid: self.hid };
        let js = serde_json::to_string(&st).unwrap_or_default();
        if *self.saved.borrow() != js {
            crate::config::save_json(STORE, &st);
            *self.saved.borrow_mut() = js;
        }
    }

    fn apply_hide(&mut self) {
        if self.o.hide_icons {
            set_win_icons(false);
            HID.store(true, Ordering::Release);
            if !self.hid {
                self.hid = true;
                self.save();
            }
        } else if self.hid {
            set_win_icons(true);
            HID.store(false, Ordering::Release);
            self.hid = false;
            self.save();
        }
    }

    fn distribute(&mut self) {
        let desk: HashMap<&str, &Entry> = self.desk.iter().map(|e| (e.key.as_str(), e)).collect();
        let mut used: HashSet<String> = HashSet::new();
        let mut order: Vec<usize> = (0..self.fences.len()).filter(|&i| !self.fences[i].cfg.catch_all).collect();
        order.extend((0..self.fences.len()).filter(|&i| self.fences[i].cfg.catch_all));
        let mut first_catch = true;
        for i in order {
            let f = &mut self.fences[i];
            let mut items = Vec::new();
            for k in &f.cfg.items {
                if used.contains(k) {
                    continue;
                }
                if let Some(e) = desk.get(k.as_str()) {
                    items.push((*e).clone());
                } else if !k.starts_with("::") {
                    let p = Path::new(k);
                    match std::fs::metadata(p) {
                        Ok(md) => items.push(entry_for(p, md.is_dir())),
                        Err(_) => continue,
                    }
                } else {
                    continue;
                }
                used.insert(k.clone());
            }
            if f.cfg.catch_all && first_catch {
                first_catch = false;
                let mut rest: Vec<Entry> = self.desk.iter().filter(|e| !used.contains(&e.key)).cloned().collect();
                rest.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                for e in rest {
                    used.insert(e.key.clone());
                    items.push(e);
                }
            }
            f.cfg.items = items.iter().map(|e| e.key.clone()).collect();
            items.retain(|e| !self.pending.contains(&e.key));
            f.items = items;
            f.sel.retain(|k| f.items.iter().any(|e| e.key == *k));
            f.hover = None;
        }
    }

    fn rescan(&mut self) {
        self.desk = scan();
        self.distribute();
        self.save();
        if self.o.hide_icons {
            set_win_icons(false);
        }
        self.redraw_all();
    }

    fn rebuild(&mut self) {
        let hinst = register_classes();
        let cfgs: Vec<FenceCfg> = self.fences.iter().map(|f| f.cfg.clone()).collect();
        for f in self.fences.drain(..) {
            f.destroy();
        }
        for c in cfgs {
            if let Some(f) = Fence::create(hinst, c) {
                self.fences.push(f);
            }
        }
        self.desk = scan();
        self.distribute();
        if self.o.hide_icons {
            set_win_icons(false);
        }
        self.save();
        self.redraw_all();
    }

    fn redraw_all(&mut self) {
        let o = self.o;
        for f in &mut self.fences {
            f.draw(&o);
        }
    }

    fn idx(&self, h: HWND) -> Option<usize> {
        self.fences.iter().position(|f| f.hwnd == h)
    }

    fn menu_info(&self, h: HWND, item: Option<usize>) -> Option<MenuInfo> {
        let i = self.idx(h)?;
        let f = &self.fences[i];
        Some(MenuInfo {
            key: item.and_then(|k| f.items.get(k)).map(|e| e.key.clone()),
            keys: match item.and_then(|k| f.items.get(k)) {
                Some(e) if f.sel.contains(&e.key) => std::iter::once(&e.key).chain(f.sel.iter().filter(|k| **k != e.key)).cloned().collect(),
                Some(e) => vec![e.key.clone()],
                None => Vec::new(),
            },
            desk_item: item.and_then(|k| f.items.get(k)).is_some_and(|e| !e.key.starts_with("::") && self.desk.iter().any(|d| d.key == e.key)),
            catch_all: f.cfg.catch_all,
            rolled: f.cfg.rolled,
            icon: f.cfg.icon,
            others: self.fences.iter().enumerate().filter(|(j, _)| *j != i).map(|(j, g)| (j, g.cfg.name.clone())).collect(),
        })
    }

    fn add_fence(&mut self, pt: POINT, s: f32) {
        let id = self.next_id;
        self.next_id += 1;
        let c = FenceCfg { id, name: crate::i18n::trs("Yeni kutu"), x: pt.x, y: pt.y, w: (300.0 * s) as i32, h: (200.0 * s) as i32, icon: 1, ..Default::default() };
        if let Some(mut f) = Fence::create(register_classes(), c) {
            f.edit = Some(String::new());
            defer(Act::Focus(f.hwnd));
            self.fences.push(f);
        }
        self.changed();
    }

    fn command(&mut self, h: HWND, keys: Vec<String>, cmd: usize, pt: POINT) {
        let key = keys.first().cloned();
        let Some(i) = self.idx(h) else { return };
        match cmd {
            C_OPEN => {
                defer(Act::Open(keys));
            }
            C_LOCATE => {
                if let Some(k) = key {
                    open_location(&k);
                }
            }
            C_UNFENCE => {
                if !keys.is_empty() {
                    self.fences[i].cfg.items.retain(|x| !keys.contains(x));
                    self.fences[i].sel.clear();
                    self.changed();
                }
            }
            C_NEW => {
                let s = self.fences[i].scale;
                self.add_fence(pt, s);
            }
            C_RENAME => {
                let f = &mut self.fences[i];
                f.edit = Some(f.cfg.name.clone());
                defer(Act::Focus(f.hwnd));
                f.draw(&self.o);
            }
            C_ROLL => self.toggle_roll(i),
            C_SORT => {
                let f = &mut self.fences[i];
                f.items.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                f.cfg.items = f.items.iter().map(|e| e.key.clone()).collect();
                self.changed();
            }
            C_DELETE => {
                if !self.fences[i].cfg.catch_all {
                    let f = self.fences.remove(i);
                    f.destroy();
                    self.changed();
                }
            }
            C_REFRESH => self.rescan(),
            c if (C_SIZE..C_SIZE + 3).contains(&c) => {
                let f = &mut self.fences[i];
                f.cfg.icon = (c - C_SIZE) as u8;
                f.bmps.clear();
                f.scroll = 0.0;
                let o = self.o;
                f.draw(&o);
                self.save();
            }
            c if c >= C_MOVE => {
                let j = c - C_MOVE;
                if !keys.is_empty() && j < self.fences.len() {
                    for f in &mut self.fences {
                        f.cfg.items.retain(|x| !keys.contains(x));
                        f.sel.clear();
                    }
                    self.fences[j].cfg.items.extend(keys);
                    self.changed();
                }
            }
            _ => {}
        }
    }

    fn trash_desk(&mut self, keys: Vec<String>) {
        let keys: Vec<String> = keys.into_iter().filter(|k| !k.starts_with("::") && !self.pending.contains(k) && self.desk.iter().any(|d| d.key == *k)).collect();
        if keys.is_empty() {
            return;
        }
        self.pending.extend(keys.iter().cloned());
        self.changed();
        defer(Act::Trash(keys));
    }

    fn key(&mut self, vk: u16, ctrl: bool) -> bool {
        let sel: Vec<String> = self.fences.iter().flat_map(|f| f.sel.iter().cloned()).collect();
        match VIRTUAL_KEY(vk) {
            VK_DELETE => {
                let loose: Vec<String> = sel.iter().filter(|k| !k.starts_with("::") && !self.desk.iter().any(|d| d.key == **k)).cloned().collect();
                if !loose.is_empty() {
                    for f in &mut self.fences {
                        f.cfg.items.retain(|k| !loose.contains(k));
                    }
                    self.changed();
                }
                self.trash_desk(sel);
            }
            VK_RETURN if !sel.is_empty() => defer(Act::Open(sel)),
            VK_ESCAPE => {
                for f in &mut self.fences {
                    f.sel.clear();
                }
                self.redraw_all();
            }
            VK_F5 => self.rescan(),
            VK_A if ctrl => {
                for f in self.fences.iter_mut().filter(|f| !f.cfg.rolled) {
                    f.sel.clear();
                }
                let fg = unsafe { GetForegroundWindow() };
                if let Some(f) = self.fences.iter_mut().find(|f| f.hwnd == fg && !f.cfg.rolled) {
                    f.sel = f.items.iter().map(|e| e.key.clone()).collect();
                }
                self.redraw_all();
            }
            _ => return false,
        }
        true
    }

    fn marquee(&mut self, phase: usize, r: RECT) {
        let o = self.o;
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        for f in &mut self.fences {
            let mut next: Vec<String> = if ctrl { f.sel.clone() } else { Vec::new() };
            if phase != 2 && !f.cfg.rolled {
                let wr = win_rect(f.hwnd);
                let s = f.scale;
                for (ir, k) in &f.hits {
                    let sr = RECT {
                        left: wr.left + (ir.left * s) as i32,
                        top: wr.top + (ir.top * s) as i32,
                        right: wr.left + (ir.right * s) as i32,
                        bottom: wr.top + (ir.bottom * s) as i32,
                    };
                    let hit = sr.left < r.right && sr.right > r.left && sr.top < r.bottom && sr.bottom > r.top;
                    if let (true, Some(e)) = (hit, f.items.get(*k)) {
                        if !next.contains(&e.key) {
                            next.push(e.key.clone());
                        }
                    }
                }
            }
            if next != f.sel {
                f.sel = next;
                f.draw(&o);
            }
        }
        if phase == 1 {
            MARQUEE_SEL.store(self.fences.iter().any(|f| !f.sel.is_empty()), Ordering::Release);
        }
    }

    fn changed(&mut self) {
        self.distribute();
        self.save();
        self.redraw_all();
    }

    fn toggle_roll(&mut self, i: usize) {
        let f = &mut self.fences[i];
        f.cfg.rolled = !f.cfg.rolled;
        f.sel.clear();
        let r = win_rect(f.hwnd);
        let hh = if f.cfg.rolled { (TITLE_H * f.scale).round() as i32 } else { f.cfg.h };
        defer(Act::Pos(f.hwnd, r.left, r.top, r.right - r.left, hh));
        self.save();
    }

    fn drop_into(&mut self, i: usize, paths: Vec<String>, at: usize) {
        let mut at = at.min(self.fences[i].cfg.items.len());
        for p in &paths {
            if let Some(pos) = self.fences[i].cfg.items.iter().position(|k| k == p) {
                if pos < at {
                    at -= 1;
                }
            }
            for f in &mut self.fences {
                f.cfg.items.retain(|k| k != p);
            }
        }
        for (n, p) in paths.into_iter().enumerate() {
            let pos = (at + n).min(self.fences[i].cfg.items.len());
            self.fences[i].cfg.items.insert(pos, p);
        }
        self.fences[i].drop_at = None;
        self.changed();
    }

    fn handle(&mut self, h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let i = self.idx(h)?;
        let o = self.o;
        match msg {
            WM_NCHITTEST => {
                let (x, y) = lparam_xy(lp);
                Some(LRESULT(self.fences[i].nc_hit(x, y) as isize))
            }
            WM_NCRBUTTONUP => {
                let (x, y) = lparam_xy(lp);
                defer(Act::Menu(h, None, POINT { x, y }));
                Some(LRESULT(0))
            }
            WM_CONTEXTMENU | WM_NCRBUTTONDOWN => Some(LRESULT(0)),
            WM_GETMINMAXINFO => {
                let f = &self.fences[i];
                let mi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                mi.ptMinTrackSize = POINT { x: (150.0 * f.scale) as i32, y: (TITLE_H * f.scale) as i32 };
                Some(LRESULT(0))
            }
            WM_SIZE => {
                if wp.0 == SIZE_MINIMIZED as usize {
                    unsafe {
                        let _ = PostMessageW(h, WM_FENCE_RESTORE, WPARAM(0), LPARAM(0));
                    }
                    return Some(LRESULT(0));
                }
                let (w, hh) = ((lp.0 & 0xffff) as u32, ((lp.0 >> 16) & 0xffff) as u32);
                let f = &mut self.fences[i];
                f.resize(w, hh);
                f.draw(&o);
                Some(LRESULT(0))
            }
            WM_FENCE_RESTORE => {
                defer(Act::Restore(h));
                Some(LRESULT(0))
            }
            WM_EXITSIZEMOVE => {
                let f = &mut self.fences[i];
                let r = win_rect(h);
                f.cfg.x = r.left;
                f.cfg.y = r.top;
                f.cfg.w = r.right - r.left;
                if !f.cfg.rolled {
                    f.cfg.h = r.bottom - r.top;
                }
                self.save();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                let f = &mut self.fences[i];
                f.scale = ((wp.0 >> 16) & 0xffff) as f32 / 96.0;
                f.bmps.clear();
                let r = unsafe { *(lp.0 as *const RECT) };
                defer(Act::Pos(h, r.left, r.top, r.right - r.left, r.bottom - r.top));
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_xy(lp);
                let f = &mut self.fences[i];
                if let Some((ox, oy, sx, sy, moved)) = f.mv {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    let th = (6.0 * f.scale) as i32;
                    let moved = moved || (p.x - sx).abs() > th || (p.y - sy).abs() > th;
                    f.mv = Some((ox, oy, sx, sy, moved));
                    if moved {
                        defer(Act::MoveTo(h, p.x - ox, p.y - oy));
                    }
                    return Some(LRESULT(0));
                }
                if !f.tracking {
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    f.tracking = true;
                }
                if wp.0 & 1 == 0 {
                    f.down = None;
                }
                if let Some((dx, dy, key, at)) = f.down.clone() {
                    let th = (if at.elapsed() < Duration::from_millis(150) { 20.0 } else { 8.0 } * f.scale) as i32;
                    if (x - dx).abs() > th || (y - dy).abs() > th {
                        f.down = None;
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        if f.items.iter().any(|e| e.key == key) {
                            let keys: Vec<String> = if f.sel.contains(&key) { f.sel.clone() } else { vec![key] };
                            let paths: Vec<String> = keys.into_iter().filter(|k| !k.starts_with("::")).collect();
                            if !paths.is_empty() {
                                defer(Act::Drag(paths));
                            }
                        }
                        return Some(LRESULT(0));
                    }
                }
                let hv = f.item_at(x, y);
                if hv != f.hover {
                    f.hover = hv;
                    f.draw(&o);
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                let f = &mut self.fences[i];
                f.tracking = false;
                if f.hover.take().is_some() {
                    f.draw(&o);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = lparam_xy(lp);
                let f = &mut self.fences[i];
                if f.edit.is_some() {
                    self.commit_edit(i);
                    return Some(LRESULT(0));
                }
                let f = &mut self.fences[i];
                if (y as f32) < TITLE_H * f.scale {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    let r = win_rect(h);
                    f.mv = Some((p.x - r.left, p.y - r.top, p.x, p.y, false));
                    unsafe {
                        SetCapture(h);
                    }
                    return Some(LRESULT(0));
                }
                let hit = f.item_at(x, y);
                let key = hit.and_then(|k| f.items.get(k)).map(|e| e.key.clone());
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                defer(Act::Focus(h));
                let window = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                let twice = msg == WM_LBUTTONDBLCLK || f.last_click.as_ref().is_some_and(|(k, t)| Some(k) == key.as_ref() && t.elapsed() <= window);
                f.last_click = None;
                if let (Some(k), true, false) = (&key, twice, ctrl) {
                    f.down = None;
                    f.sel = vec![k.clone()];
                    f.draw(&o);
                    defer(Act::Open(vec![k.clone()]));
                    return Some(LRESULT(0));
                }
                f.last_click = key.clone().map(|k| (k, Instant::now()));
                match &key {
                    Some(k) if ctrl => {
                        if let Some(p) = f.sel.iter().position(|s| s == k) {
                            f.sel.remove(p);
                        } else {
                            f.sel.push(k.clone());
                        }
                    }
                    Some(k) if f.sel.contains(k) => {}
                    Some(k) => f.sel = vec![k.clone()],
                    None => f.sel.clear(),
                }
                if let Some(k) = key {
                    f.down = Some((x, y, k, Instant::now()));
                    unsafe {
                        SetCapture(h);
                    }
                }
                f.draw(&o);
                if !ctrl {
                    for (j, g) in self.fences.iter_mut().enumerate() {
                        if j != i && !g.sel.is_empty() {
                            g.sel.clear();
                            g.draw(&o);
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let f = &mut self.fences[i];
                if let Some((.., moved)) = f.mv.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if moved {
                        let r = win_rect(h);
                        f.cfg.x = r.left;
                        f.cfg.y = r.top;
                        self.save();
                    } else {
                        self.toggle_roll(i);
                    }
                    return Some(LRESULT(0));
                }
                if let Some((_, _, k, _)) = f.down.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                    if !ctrl && f.sel.len() > 1 {
                        f.sel = vec![k];
                        f.draw(&o);
                    }
                }
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                let f = &mut self.fences[i];
                f.down = None;
                if let Some((.., true)) = f.mv.take() {
                    let r = win_rect(h);
                    f.cfg.x = r.left;
                    f.cfg.y = r.top;
                    self.save();
                }
                None
            }
            WM_KEYDOWN => {
                if self.fences[i].edit.is_some() || lp.0 & (1 << 30) != 0 {
                    return None;
                }
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                self.key(wp.0 as u16, ctrl).then_some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let (x, y) = lparam_xy(lp);
                let f = &mut self.fences[i];
                let item = f.item_at(x, y);
                if let Some(e) = item.and_then(|k| f.items.get(k)) {
                    if !f.sel.contains(&e.key) {
                        f.sel = vec![e.key.clone()];
                    }
                    f.draw(&o);
                }
                let mut pt = POINT { x, y };
                unsafe {
                    let _ = ClientToScreen(h, &mut pt);
                }
                defer(Act::Menu(h, item, pt));
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let d = ((wp.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
                let f = &mut self.fences[i];
                let ns = (f.scroll - d * 60.0).clamp(0.0, f.max_scroll);
                if ns != f.scroll {
                    f.scroll = ns;
                    f.hover = None;
                    f.draw(&o);
                }
                Some(LRESULT(0))
            }
            crate::dnd::WM_APP_DRAG => {
                let f = &mut self.fences[i];
                let at = if wp.0 == 1 {
                    let (sx, sy) = crate::dnd::unpack(lp);
                    let mut p = POINT { x: sx, y: sy };
                    unsafe {
                        let _ = ScreenToClient(h, &mut p);
                    }
                    Some((p, f.insert_at(p.x, p.y)))
                } else {
                    None
                };
                let bin = at.and_then(|(p, _)| f.bin_at(p.x, p.y));
                let at = if bin.is_some() { None } else { at.map(|(_, n)| n) };
                if at != f.drop_at || bin != f.hover {
                    f.hover = bin;
                    f.drop_at = at;
                    f.draw(&o);
                }
                Some(LRESULT(0))
            }
            crate::dnd::WM_APP_DROP => {
                let paths = std::mem::take(&mut *crate::dnd::DROPPED.lock().unwrap());
                let (sx, sy) = crate::dnd::unpack(lp);
                let mut p = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(h, &mut p);
                }
                let at = self.fences[i].insert_at(p.x, p.y);
                let bin = self.fences[i].bin_at(p.x, p.y).is_some();
                if bin && paths.iter().any(|p| self.desk.iter().any(|d| d.key == *p)) {
                    self.fences[i].drop_at = None;
                    self.trash_desk(paths);
                } else if !paths.is_empty() {
                    self.drop_into(i, paths, at);
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                let f = &mut self.fences[i];
                let Some(t) = f.edit.as_mut() else { return None };
                match wp.0 as u32 {
                    8 => {
                        t.pop();
                    }
                    13 => {
                        self.commit_edit(i);
                        return Some(LRESULT(0));
                    }
                    27 => {
                        f.edit = None;
                    }
                    c if c >= 0x20 => {
                        if let Some(ch) = char::from_u32(c) {
                            if t.chars().count() < 40 {
                                t.push(ch);
                            }
                        }
                    }
                    _ => {}
                }
                f.draw(&o);
                Some(LRESULT(0))
            }
            WM_KILLFOCUS => {
                if self.fences[i].edit.is_some() {
                    self.commit_edit(i);
                }
                None
            }
            _ => None,
        }
    }

    fn commit_edit(&mut self, i: usize) {
        let f = &mut self.fences[i];
        if let Some(t) = f.edit.take() {
            let t = t.trim();
            if !t.is_empty() {
                f.cfg.name = t.to_string();
            }
            self.save();
        }
        let o = self.o;
        self.fences[i].draw(&o);
    }
}

impl Fence {
    fn create(hinst: HINSTANCE, mut cfg: FenceCfg) -> Option<Fence> {
        unsafe {
            let r = RECT { left: cfg.x, top: cfg.y, right: cfg.x + cfg.w.max(1), bottom: cfg.y + cfg.h.max(1) };
            if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() {
                let wa = work_area(&RECT::default());
                cfg.x = wa.left + 20;
                cfg.y = wa.top + 20;
            }
            let owner = FindWindowW(w!("Progman"), None).unwrap_or_default();
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                w!("AdaFence"),
                &HSTRING::from(cfg.name.as_str()),
                WS_POPUP,
                cfg.x,
                cfg.y,
                cfg.w.max(100),
                cfg.h.max(40),
                owner,
                None,
                hinst,
                None,
            )
            .ok()?;
            let scale = GetDpiForWindow(h) as f32 / 96.0;
            let ph = if cfg.rolled { (TITLE_H * scale).round() as i32 } else { cfg.h.max(40) };
            let pw = cfg.w.max(100);
            let Ok(mut gfx) = Gfx::new(h, pw as u32, ph as u32, 96.0 * scale) else {
                let _ = DestroyWindow(h);
                return None;
            };
            gfx.sync = 0;
            let mut f = Fence {
                hwnd: h,
                gfx,
                cfg,
                scale,
                size: (pw as f32 / scale, ph as f32 / scale),
                items: Vec::new(),
                bmps: HashMap::new(),
                hits: Vec::new(),
                grid: (0.0, 0.0, 1.0, 1.0, 1),
                hover: None,
                sel: Vec::new(),
                scroll: 0.0,
                max_scroll: 0.0,
                drop_at: None,
                edit: None,
                down: None,
                last_click: None,
                tracking: false,
                mv: None,
            };
            let _ = SetWindowPos(h, HWND_BOTTOM, f.cfg.x, f.cfg.y, pw, ph, SWP_NOACTIVATE);
            f.resize(pw as u32, ph as u32);
            crate::dnd::register(h);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            Some(f)
        }
    }

    fn destroy(self) {
        crate::dnd::unregister(self.hwnd);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn resize(&mut self, pw: u32, ph: u32) {
        if pw == 0 || ph == 0 {
            return;
        }
        let _ = self.gfx.resize(pw, ph, 96.0 * self.scale);
        self.size = (pw as f32 / self.scale, ph as f32 / self.scale);
    }

    fn nc_hit(&self, sx: i32, sy: i32) -> u32 {
        let r = win_rect(self.hwnd);
        let (x, y) = (sx - r.left, sy - r.top);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let b = (BORDER * self.scale) as i32;
        if self.edit.is_none() {
            let (l, rt) = (x < b, x >= w - b);
            let (t, bt) = if self.cfg.rolled { (false, false) } else { (y < b / 2, y >= h - b) };
            match (l, rt, t, bt) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => {}
            }
        }
        HTCLIENT
    }

    fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        let p = (x as f32 / self.scale, y as f32 / self.scale);
        self.hits.iter().find(|(r, _)| crate::gfx::contains(*r, p)).map(|(_, k)| *k)
    }

    fn bin_at(&self, x: i32, y: i32) -> Option<usize> {
        let k = self.item_at(x, y).filter(|k| self.items.get(*k).is_some_and(|e| e.key == RECYCLE))?;
        let (r, _) = self.hits.iter().find(|(_, n)| *n == k)?;
        let (px, q) = (x as f32 / self.scale, (r.right - r.left) / 4.0);
        (px > r.left + q && px < r.right - q).then_some(k)
    }

    fn insert_at(&self, x: i32, y: i32) -> usize {
        let (px, py) = (x as f32 / self.scale, y as f32 / self.scale);
        let (x0, top, cw, ch, cols) = self.grid;
        let n = self.items.len();
        if py < top {
            return 0;
        }
        let row = ((py - top + self.scroll) / ch).floor().max(0.0) as usize;
        let col = (((px - x0) / cw) + 0.5).floor().clamp(0.0, cols as f32) as usize;
        (row * cols + col).min(n)
    }

    fn draw(&mut self, o: &Opts) {
        let (w, h) = self.size;
        let s = self.scale;
        let dark = o.dark;
        let fg = if dark { [1.0f32; 3] } else { [0.08f32; 3] };
        let bg = if dark { o.glass.map(|v| v * 0.8) } else { o.glass };
        let (isz, cw, ch) = SIZES[(self.cfg.icon as usize).min(2)];
        let icon_px = (isz * s).round() as u32;
        let mut hits = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        let Fence { gfx: g, items, bmps, cfg, hover, sel, scroll, max_scroll, drop_at, edit, grid, .. } = &mut *self;
        g.begin();
        let body = inset(rect(0.0, 0.0, w, h), 1.0);
        g.fill_rr(body, RADIUS, rgba(bg, o.alpha));
        g.fill_rr_grad(body, RADIUS, rgba([1.0; 3], if dark { 0.07 } else { 0.25 }), rgba([1.0; 3], 0.0));
        g.stroke_rr(inset(body, 0.5), RADIUS, rgba(if dark { [1.0; 3] } else { [0.0; 3] }, if dark { 0.16 } else { 0.10 }), 1.0);

        let tr = rect(0.0, 0.0, w, TITLE_H);
        if let Some(t) = edit.as_ref() {
            g.fill_rr(inset(tr, 5.0), 6.0, rgba(o.accent, 0.28));
            g.text_raw(&format!("{t}|"), rect(12.0, 0.0, w - 24.0, TITLE_H), 12.5, 600, rgba(fg, 1.0), Align::Center);
        } else {
            g.text(&cfg.name, rect(12.0, 0.0, w - 24.0, TITLE_H), 12.5, 600, rgba(fg, 0.92), Align::Center);
        }
        if cfg.rolled {
            g.text(&items.len().to_string(), rect(w - 44.0, 0.0, 32.0, TITLE_H), 11.0, 600, rgba(fg, 0.5), Align::Right);
            g.icon('\u{E70D}', rect(10.0, 0.0, 16.0, TITLE_H), 10.0, rgba(fg, 0.5));
        } else {
            g.line(12.0, TITLE_H, w - 12.0, TITLE_H, rgba(fg, 0.10), 1.0);
            let cr = rect(PAD, TITLE_H + 2.0, w - PAD * 2.0, h - TITLE_H - 2.0 - PAD);
            let cols = (((cr.right - cr.left) / cw).floor() as usize).max(1);
            let x0 = cr.left + ((cr.right - cr.left) - cols as f32 * cw).max(0.0) / 2.0;
            let rows = items.len().div_ceil(cols);
            *max_scroll = (rows as f32 * ch - (cr.bottom - cr.top)).max(0.0);
            *scroll = scroll.clamp(0.0, *max_scroll);
            *grid = (x0, cr.top, cw, ch, cols);
            g.clip(cr);
            if items.is_empty() {
                g.text_wrap("Dosyaları buraya sürükle", inset(cr, 10.0), 11.5, 500, rgba(fg, 0.45), Align::Center);
            }
            for (k, e) in items.iter().enumerate() {
                let (col, row) = (k % cols, k / cols);
                let r = rect(x0 + col as f32 * cw, cr.top + row as f32 * ch - *scroll, cw, ch);
                if r.bottom < cr.top || r.top > cr.bottom {
                    continue;
                }
                if sel.contains(&e.key) {
                    g.fill_rr(inset(r, 2.0), 8.0, rgba(o.accent, 0.30));
                } else if *hover == Some(k) {
                    g.fill_rr(inset(r, 2.0), 8.0, rgba(fg, 0.10));
                }
                let ir = rect(r.left + (cw - isz) / 2.0, r.top + 6.0, isz, isz);
                let ck = format!("{icon_px}|{}", e.key);
                if !bmps.contains_key(&ck) {
                    let px = PIX.lock().unwrap().as_ref().and_then(|m| m.get(&ck).cloned());
                    match px {
                        Some((bw, bh, data)) if bw > 0 => {
                            if let Some(b) = g.make_bitmap(bw, bh, &data) {
                                bmps.insert(ck.clone(), b);
                            }
                        }
                        Some(_) => {}
                        None => missing.push(e.key.clone()),
                    }
                }
                match bmps.get(&ck) {
                    Some(b) => g.image_rr(b, ir, 0.0),
                    None => g.icon(if e.dir { '\u{E8B7}' } else { '\u{E7C3}' }, ir, isz * 0.6, rgba(fg, 0.55)),
                }
                let lr = rect(r.left + 3.0, ir.bottom + 4.0, cw - 6.0, r.bottom - ir.bottom - 6.0);
                g.clip(lr);
                g.text_wrap_raw(&e.name, lr, 11.0, 500, rgba(fg, 0.95), Align::Center);
                g.unclip();
                hits.push((crate::gfx::intersect(r, cr), k));
            }
            if let Some(n) = *drop_at {
                let (col, row) = (n % cols, n / cols);
                let x = x0 + col as f32 * cw;
                let y = cr.top + row as f32 * ch - *scroll;
                g.line(x, y + 8.0, x, y + ch - 8.0, rgba(o.accent, 1.0), 3.0);
            }
            g.unclip();
            if *max_scroll > 0.0 {
                let track = cr.bottom - cr.top;
                let th = (track * track / (track + *max_scroll)).max(24.0);
                let ty = cr.top + (track - th) * (*scroll / *max_scroll);
                g.fill_rr(rect(w - 5.0, ty, 3.0, th), 1.5, rgba(fg, 0.25));
            }
        }
        if drop_at.is_some() {
            g.stroke_rr(inset(body, 1.0), RADIUS, rgba(o.accent, 0.9), 2.0);
        }
        let _ = g.end();
        self.hits = hits;
        for k in missing {
            request_icon(&k, icon_px);
        }
    }
}
