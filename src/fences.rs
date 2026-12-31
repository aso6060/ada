use crate::gfx::{inset, rect, rgba, Align, Gfx, Rect};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_MOVE};
use windows::Win32::System::Registry::*;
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
const WM_FENCE_ADD_EXT: u32 = WM_APP + 66;
pub static MARQUEE_SEL: AtomicBool = AtomicBool::new(false);
static TRASHED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static ADDED_EXT: Mutex<Vec<(u32, Vec<String>)>> = Mutex::new(Vec::new());
pub static MARQUEE_RECT: Mutex<RECT> = Mutex::new(RECT { left: 0, top: 0, right: 0, bottom: 0 });

pub fn msg_hwnd() -> Option<HWND> {
    let v = MSG_HWND.load(Ordering::Relaxed);
    (v != 0).then_some(HWND(v as _))
}
const T_SCAN: usize = 1;
const T_REBUILD: usize = 2;
const T_BIN_ICON: usize = 3;

const RECYCLE: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
const STORE: &str = "kutular.json";

const TITLE_H: f32 = 30.0;
const PAD: f32 = 8.0;
const RADIUS: f32 = 10.0;
const GAP: f32 = 10.0;
const BORDER: f32 = 6.0;

const SIZES: [(f32, f32, f32); 3] = [(32.0, 76.0, 74.0), (44.0, 86.0, 88.0), (60.0, 100.0, 104.0)];
const HIDDEN_EXTS: [&str; 4] = [".lnk", ".url", ".appref-ms", ".website"];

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

#[derive(Clone)]
enum EditTarget {
    FenceTitle,
    Item(String),
}

#[derive(Clone)]
struct InlineEdit {
    target: EditTarget,
    text: String,
    cursor: usize,
    sel_end: usize,
}

impl InlineEdit {
    fn new(target: EditTarget, text: String, sel_end: usize) -> Self {
        let len = text.chars().count();
        let se = sel_end.min(len);
        Self { target, text, cursor: se, sel_end: se }
    }

    fn byte_idx(&self, ci: usize) -> usize {
        self.text.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(self.text.len())
    }

    fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    fn delete_selection(&mut self) -> bool {
        if self.sel_end > 0 {
            let b = self.byte_idx(self.sel_end);
            self.text.drain(..b);
            self.cursor = 0;
            self.sel_end = 0;
            return true;
        }
        false
    }

    fn insert_str(&mut self, s: &str, max_chars: usize) {
        self.delete_selection();
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        let room = max_chars.saturating_sub(self.char_len());
        if room == 0 {
            return;
        }
        let add: String = clean.chars().take(room).collect();
        let added = add.chars().count();
        let b = self.byte_idx(self.cursor);
        self.text.insert_str(b, &add);
        self.cursor += added;
    }

    fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor > 0 {
            let b0 = self.byte_idx(self.cursor - 1);
            let b1 = self.byte_idx(self.cursor);
            self.text.drain(b0..b1);
            self.cursor -= 1;
        }
    }

    fn delete_fwd(&mut self) {
        if self.delete_selection() {
            return;
        }
        let len = self.char_len();
        if self.cursor < len {
            let b0 = self.byte_idx(self.cursor);
            let b1 = self.byte_idx(self.cursor + 1);
            self.text.drain(b0..b1);
        }
    }

    fn move_left(&mut self) {
        if self.sel_end > 0 {
            self.cursor = 0;
            self.sel_end = 0;
        } else if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    fn move_right(&mut self) {
        if self.sel_end > 0 {
            self.cursor = self.sel_end;
            self.sel_end = 0;
        } else if self.cursor < self.char_len() {
            self.cursor += 1;
        }
    }

    fn move_home(&mut self) {
        self.sel_end = 0;
        self.cursor = 0;
    }

    fn move_end(&mut self) {
        self.sel_end = 0;
        self.cursor = self.char_len();
    }

    fn select_all(&mut self) {
        let len = self.char_len();
        self.sel_end = len;
        self.cursor = len;
    }

    fn display(&self) -> String {
        if self.sel_end > 0 {
            let b = self.byte_idx(self.sel_end);
            format!("[{}]{}", &self.text[..b], &self.text[b..])
        } else {
            let b = self.byte_idx(self.cursor);
            format!("{}|{}", &self.text[..b], &self.text[b..])
        }
    }
}

static PIX: Mutex<Option<HashMap<String, (u32, u32, Vec<u8>)>>> = Mutex::new(None);
static ICON_TX: Mutex<Option<Sender<(String, u32)>>> = Mutex::new(None);
static ICON_POSTED: AtomicBool = AtomicBool::new(false);
static MSG_HWND: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_MSG: AtomicU32 = AtomicU32::new(0);
static HID: AtomicBool = AtomicBool::new(false);

enum Act {
    Menu(HWND, Option<usize>, POINT),
    Drag(Vec<String>, Option<(u32, u32, Vec<u8>)>, f32, [f32; 3]),
    Open(Vec<String>),
    Trash(Vec<String>, bool),
    Properties(HWND, Vec<String>),
    Pos(HWND, i32, i32, i32, i32),
    MoveTo(HWND, i32, i32),
    Focus(HWND),
    Restore(HWND),
}

thread_local! {
    static M: RefCell<Option<Mgr>> = const { RefCell::new(None) };
    static ACTS: RefCell<Vec<Act>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_CM: RefCell<Option<(Option<IContextMenu3>, Option<IContextMenu2>)>> = const { RefCell::new(None) };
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
    edit: Option<InlineEdit>,
    down: Option<(i32, i32, String, Instant)>,
    last_click: Option<(String, Instant)>,
    tracking: bool,
    mv: Option<(i32, i32, i32, i32, bool)>,
    last_autoscroll: Option<Instant>,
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
    recent_target: Option<(u32, Instant)>,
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
        let s = m.fences.first().map(|f| f.scale).unwrap_or_else(|| unsafe { GetDpiForSystem() } as f32 / 96.0);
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

/// Bekçi süreci için: simgeleri Ada'nın gizleyip gizlemediğine bakmadan gösterir.
pub fn show_win_icons() {
    set_win_icons(true);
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
    let mut v = 0u32;
    let mut len = 4u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, sub, &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut len)) }
        .ok()
        .ok()
        .map(|_| v)
}

fn reg_hkcr_str(sub: &str, name: Option<&str>) -> Option<String> {
    let mut buf = [0u16; 260];
    let mut len = (buf.len() * 2) as u32;
    let hsub = HSTRING::from(sub);
    let hname = name.map(HSTRING::from);
    let pname = hname.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
    let r = unsafe { RegGetValueW(HKEY_CLASSES_ROOT, &hsub, pname, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)) };
    if r.is_ok() {
        let chars = (len as usize / 2).saturating_sub(1);
        let s = String::from_utf16_lossy(&buf[..chars.min(buf.len())]);
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

fn reg_hkcr_exists(sub: &str) -> bool {
    let mut hk = HKEY::default();
    let r = unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &HSTRING::from(sub), 0, KEY_READ, &mut hk) };
    if r.is_ok() {
        unsafe {
            let _ = RegCloseKey(hk);
        }
        true
    } else {
        false
    }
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

fn user_desktop_dir() -> Option<PathBuf> {
    crate::search::known(&FOLDERID_Desktop).or_else(|| desktop_dirs().into_iter().next())
}

fn entry_for(p: &Path, dir: bool) -> Entry {
    let file = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = file.to_lowercase();
    let name = if !dir && HIDDEN_EXTS.iter().any(|x| lower.ends_with(x)) {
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

fn invalidate_icon(key: &str) {
    if let Some(m) = PIX.lock().unwrap().as_mut() {
        let suffix = format!("|{key}");
        m.retain(|k, _| !k.ends_with(&suffix));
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

fn handle_cm_msg(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    ACTIVE_CM.with(|cell| {
        let Ok(g) = cell.try_borrow() else { return None };
        let (cm3, cm2) = g.as_ref()?;
        unsafe {
            if let Some(c3) = cm3 {
                let mut res = LRESULT(0);
                if c3.HandleMenuMsg2(msg, wp, lp, Some(&mut res)).is_ok() {
                    return Some(res);
                }
            } else if let Some(c2) = cm2 {
                if msg != WM_MENUCHAR && c2.HandleMenuMsg(msg, wp, lp).is_ok() {
                    return Some(LRESULT(0));
                }
            }
        }
        None
    })
}

extern "system" fn fence_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        if let Some(res) = handle_cm_msg(msg, wp, lp) {
            return res;
        }
    }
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
                    m.key(wp.0 as u16, false, false, false);
                });
                LRESULT(0)
            }
            WM_FENCE_TRASHED => {
                let done = std::mem::take(&mut *TRASHED.lock().unwrap());
                invalidate_icon(RECYCLE);
                with_mgr(|m| {
                    for k in &done {
                        m.pending.remove(k);
                    }
                    m.clear_bin_bmps();
                    m.rescan();
                });
                let _ = SetTimer(h, T_BIN_ICON, 300, None);
                LRESULT(0)
            }
            WM_FENCE_ADD_EXT => {
                let batches = std::mem::take(&mut *ADDED_EXT.lock().unwrap());
                with_mgr(|m| {
                    let mut any = false;
                    for (fid, paths) in batches {
                        if let Some(idx) = m.fences.iter().position(|f| f.cfg.id == fid) {
                            for p in paths {
                                if !m.fences.iter().any(|f| f.cfg.items.iter().any(|k| k.eq_ignore_ascii_case(&p))) {
                                    m.fences[idx].cfg.items.push(p);
                                    any = true;
                                }
                            }
                        }
                    }
                    if any {
                        m.changed();
                    }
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
                    T_BIN_ICON => {
                        invalidate_icon(RECYCLE);
                        with_mgr(|m| {
                            m.clear_bin_bmps();
                            m.redraw_all();
                        });
                    }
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

pub fn recover() {
    M.with(|m| {
        let Ok(mut m) = m.try_borrow_mut() else { return };
        let Some(mg) = m.as_mut() else { return };
        let o = mg.o;
        for f in &mut mg.fences {
            if f.gfx.recover() {
                f.bmps.clear();
                f.draw(&o);
            }
        }
    });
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
                Act::Trash(paths, permanent) => trash(paths, permanent),
                Act::Properties(h, keys) => show_properties(h, keys),
                Act::Drag(keys, pix, scale, accent) => {
                    with_mgr(|m| m.redraw_all());
                    let icon_ref = pix.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice()));
                    crate::dnd::drag_fence(&keys, icon_ref, scale, accent);
                    with_mgr(|m| m.clear_drag_ui());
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
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        f();
        CoUninitialize();
    });
}

fn launch(file: &str, args: Option<String>) {
    let p = Path::new(file);
    let dir = if p.is_dir() { None } else { p.parent().filter(|d| d.is_dir()).map(|d| HSTRING::from(d.as_os_str())) };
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

fn open_virtual(key: &str) {
    unsafe {
        let mut pidl = std::ptr::null_mut();
        if SHParseDisplayName(&HSTRING::from(key), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
            let mut ei = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC,
                lpIDList: pidl as *mut _,
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            let ok = ShellExecuteExW(&mut ei).is_ok();
            CoTaskMemFree(Some(pidl as *const _));
            if ok {
                return;
            }
        }
    }
    launch("explorer.exe", Some(key.to_string()));
}

fn open_items(keys: Vec<String>) {
    for key in keys {
        shell_thread(move || {
            if key.starts_with("::") {
                open_virtual(&key);
            } else {
                launch(&key, None);
            }
        });
    }
}

fn show_properties(h: HWND, keys: Vec<String>) {
    if keys.is_empty() {
        return;
    }
    if keys.len() == 1 && !keys[0].starts_with("::") {
        let k = keys[0].clone();
        shell_thread(move || {
            let file = HSTRING::from(k.as_str());
            let mut ei = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_INVOKEIDLIST,
                lpVerb: w!("properties"),
                lpFile: PCWSTR(file.as_ptr()),
                nShow: SW_SHOW.0,
                ..Default::default()
            };
            unsafe {
                let _ = ShellExecuteExW(&mut ei);
            }
        });
        return;
    }
    if let Some(cm) = build_context_menu(h, &keys) {
        unsafe {
            let cmi = CMINVOKECOMMANDINFOEX {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                fMask: SEE_MASK_UNICODE,
                hwnd: h,
                lpVerb: s!("properties"),
                lpVerbW: w!("properties"),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            let _ = AllowSetForegroundWindow(u32::MAX);
            let _ = cm.InvokeCommand(&cmi as *const _ as *const CMINVOKECOMMANDINFO);
        }
    }
}

fn trash(paths: Vec<String>, permanent: bool) {
    shell_thread(move || {
        let mut from: Vec<u16> = Vec::new();
        for p in &paths {
            from.extend(p.encode_utf16());
            from.push(0);
        }
        from.push(0);
        let flags = if permanent {
            FOF_WANTNUKEWARNING.0 as u16
        } else {
            (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING).0 as u16
        };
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

fn open_terminal_at(dir: PathBuf) {
    shell_thread(move || {
        let ds = dir.to_string_lossy().into_owned();
        let wt = HSTRING::from("wt.exe");
        let wt_args = HSTRING::from(format!("-d \"{ds}\""));
        let mut ei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(wt.as_ptr()),
            lpParameters: PCWSTR(wt_args.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if unsafe { ShellExecuteExW(&mut ei) }.is_err() {
            launch("powershell.exe", Some(format!("-NoExit -Command \"Set-Location -LiteralPath '{ds}'\"")));
        }
    });
}


fn preferred_drop_effect_fmt() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

fn clipboard_has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() }
}

fn clipboard_read_text(h: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(h).is_err() {
            return None;
        }
        let out = (|| {
            let hd = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let ptr = GlobalLock(HGLOBAL(hd.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0;
            while *ptr.add(len) != 0 && len < 260 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(hd.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        out
    }
}

fn clipboard_set_files(h: HWND, paths: &[String], cut: bool) -> bool {
    let real: Vec<&String> = paths.iter().filter(|p| !p.starts_with("::")).collect();
    if real.is_empty() {
        return false;
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in &real {
        wide.extend(p.encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let df_size = std::mem::size_of::<DROPFILES>();
    let total = df_size + wide.len() * 2;
    unsafe {
        if OpenClipboard(h).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = (|| -> Option<()> {
            let hg = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total).ok()?;
            let ptr = GlobalLock(hg) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(hg);
                return None;
            }
            let df = ptr as *mut DROPFILES;
            (*df).pFiles = df_size as u32;
            (*df).fWide = TRUE;
            std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(df_size), wide.len() * 2);
            let _ = GlobalUnlock(hg);
            if SetClipboardData(CF_HDROP.0 as u32, HANDLE(hg.0)).is_err() {
                let _ = GlobalFree(hg);
                return None;
            }

            let fmt = preferred_drop_effect_fmt();
            if fmt != 0 {
                if let Ok(he) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4) {
                    let ep = GlobalLock(he) as *mut u32;
                    if !ep.is_null() {
                        *ep = if cut { DROPEFFECT_MOVE.0 } else { DROPEFFECT_COPY.0 };
                        let _ = GlobalUnlock(he);
                        if SetClipboardData(fmt, HANDLE(he.0)).is_err() {
                            let _ = GlobalFree(he);
                        }
                    } else {
                        let _ = GlobalFree(he);
                    }
                }
            }
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

fn clipboard_get_files(h: HWND) -> Option<(Vec<String>, bool)> {
    unsafe {
        if OpenClipboard(h).is_err() {
            return None;
        }
        let res = (|| {
            let hd = GetClipboardData(CF_HDROP.0 as u32).ok()?;
            let hdrop = HDROP(hd.0);
            let n = DragQueryFileW(hdrop, u32::MAX, None);
            let mut out = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                out.push(String::from_utf16_lossy(&buf[..len]));
            }
            let mut cut = false;
            let fmt = preferred_drop_effect_fmt();
            if fmt != 0 {
                if let Ok(he) = GetClipboardData(fmt) {
                    let ep = GlobalLock(HGLOBAL(he.0)) as *const u32;
                    if !ep.is_null() {
                        cut = (*ep & DROPEFFECT_MOVE.0) != 0 && (*ep & DROPEFFECT_COPY.0) == 0;
                        let _ = GlobalUnlock(HGLOBAL(he.0));
                    }
                }
            }
            Some((out, cut))
        })();
        let _ = CloseClipboard();
        res
    }
}

fn clipboard_clear(h: HWND) {
    unsafe {
        if OpenClipboard(h).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}


fn build_context_menu(h: HWND, keys: &[String]) -> Option<IContextMenu> {
    if keys.is_empty() {
        return None;
    }
    unsafe {
        let mut pidls = Vec::new();
        for k in keys {
            let mut pidl = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(k.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.push(pidl as *const Common::ITEMIDLIST);
            }
        }
        if pidls.is_empty() {
            return None;
        }
        let mut cm: Option<IContextMenu> = SHCreateShellItemArrayFromIDLists(&pidls)
            .ok()
            .and_then(|arr| arr.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject).ok());

        if cm.is_none() && pidls.len() == 1 {
            let mut child = std::ptr::null_mut();
            if let Ok(parent) = SHBindToParent::<IShellFolder>(pidls[0], Some(&mut child)) {
                if !child.is_null() {
                    let arr = [child as *const Common::ITEMIDLIST];
                    cm = parent.GetUIObjectOf::<_, IContextMenu>(h, &arr, None).ok();
                }
            }
        }
        for p in pidls {
            CoTaskMemFree(Some(p as *const _));
        }
        cm
    }
}

fn shell_cmd_verb(cm: &IContextMenu, offset: usize) -> String {
    let mut buf = [0u16; 128];
    let ok = unsafe { cm.GetCommandString(offset, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), buf.len() as u32) }.is_ok();
    if ok {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        return String::from_utf16_lossy(&buf[..n]).to_lowercase();
    }
    let mut abuf = [0u8; 128];
    if unsafe { cm.GetCommandString(offset, GCS_VERBA, None, PSTR(abuf.as_mut_ptr()), abuf.len() as u32) }.is_ok() {
        let n = abuf.iter().position(|&c| c == 0).unwrap_or(abuf.len());
        return String::from_utf8_lossy(&abuf[..n]).to_lowercase();
    }
    String::new()
}


#[derive(Clone)]
struct NewEntry {
    label: String,
    base: String,
    ext: String,
    kind: NewKind,
}

#[derive(Clone)]
enum NewKind {
    Folder,
    Shortcut,
    Bytes(&'static [u8]),
    Template(Option<PathBuf>),
}

const EMPTY_ZIP: &[u8] = &[0x50, 0x4B, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const EMPTY_RTF: &[u8] = b"{\\rtf1\\ansi\\deff0}\r\n";
const EMPTY_BMP: &[u8] = &[
    0x42, 0x4D, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x13, 0x0B, 0x00, 0x00, 0x13, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0x00,
];

fn find_shellnew_template(ext: &str) -> Option<Option<PathBuf>> {
    let prog = reg_hkcr_str(ext, None);
    let mut keys = vec![format!("{ext}\\ShellNew")];
    if let Some(p) = prog {
        keys.insert(0, format!("{ext}\\{p}\\ShellNew"));
    }
    for k in keys {
        if !reg_hkcr_exists(&k) {
            continue;
        }
        if let Some(fnm) = reg_hkcr_str(&k, Some("FileName")) {
            let p = PathBuf::from(&fnm);
            if p.is_file() {
                return Some(Some(p));
            }
            if let Ok(wr) = std::env::var("SystemRoot") {
                let cand = PathBuf::from(wr).join("ShellNew").join(&fnm);
                if cand.is_file() {
                    return Some(Some(cand));
                }
            }
            return Some(None);
        }
        if reg_hkcr_str(&k, Some("NullFile")).is_some() {
            return Some(None);
        }
    }
    None
}

fn new_menu_entries() -> Vec<NewEntry> {
    let mut out = vec![
        NewEntry { label: crate::i18n::trs("Klasör"), base: crate::i18n::trs("Yeni klasör"), ext: String::new(), kind: NewKind::Folder },
        NewEntry { label: crate::i18n::trs("Kısayol"), base: String::new(), ext: String::new(), kind: NewKind::Shortcut },
        NewEntry { label: crate::i18n::trs("Metin Belgesi"), base: crate::i18n::trs("Yeni Metin Belgesi"), ext: ".txt".into(), kind: NewKind::Bytes(b"") },
        NewEntry { label: crate::i18n::trs("Zengin Metin Belgesi"), base: crate::i18n::trs("Yeni Zengin Metin Belgesi"), ext: ".rtf".into(), kind: NewKind::Bytes(EMPTY_RTF) },
        NewEntry { label: crate::i18n::trs("Sıkıştırılmış (zip) Klasör"), base: crate::i18n::trs("Yeni Sıkıştırılmış Klasör"), ext: ".zip".into(), kind: NewKind::Bytes(EMPTY_ZIP) },
        NewEntry { label: crate::i18n::trs("Bit Eşlem Resmi"), base: crate::i18n::trs("Yeni Bit Eşlem Resmi"), ext: ".bmp".into(), kind: NewKind::Bytes(EMPTY_BMP) },
    ];
    for (ext, label, base) in [
        (".docx", "Microsoft Word Belgesi", "Yeni Microsoft Word Belgesi"),
        (".xlsx", "Microsoft Excel Çalışma Sayfası", "Yeni Microsoft Excel Çalışma Sayfası"),
        (".pptx", "Microsoft PowerPoint Sunusu", "Yeni Microsoft PowerPoint Sunusu"),
    ] {
        if let Some(tpl) = find_shellnew_template(ext) {
            out.push(NewEntry { label: crate::i18n::trs(label), base: crate::i18n::trs(base), ext: ext.into(), kind: NewKind::Template(tpl) });
        }
    }
    out
}

fn unique_path(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{base}{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let p = dir.join(format!("{base} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{base}_{}{ext}", SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)))
}


const C_OPEN: usize = 1;
const C_LOCATE: usize = 2;
const C_UNFENCE: usize = 3;
const C_TRASH: usize = 4;
const C_COPY: usize = 5;
const C_CUT: usize = 6;
const C_ITEM_RENAME: usize = 7;
const C_PROPS: usize = 8;

const C_NEW_FENCE: usize = 10;
const C_RENAME_FENCE: usize = 11;
const C_ROLL: usize = 12;
const C_SORT_NAME: usize = 13;
const C_DELETE_FENCE: usize = 14;
const C_DESKTOP: usize = 15;
const C_REFRESH: usize = 16;
const C_PASTE: usize = 17;
const C_TERMINAL: usize = 18;
const C_SORT_SIZE: usize = 25;
const C_SORT_DATE: usize = 26;
const C_SORT_TYPE: usize = 27;

const C_SIZE: usize = 20;
const C_NEW_ITEM: usize = 40;
const C_MOVE: usize = 100;

const SHELL_MIN: u32 = 1000;
const SHELL_MAX: u32 = 29999;

struct MenuInfo {
    fence_id: u32,
    key: Option<String>,
    keys: Vec<String>,
    desk_item: bool,
    catch_all: bool,
    rolled: bool,
    icon: u8,
    others: Vec<(usize, String)>,
}

fn append_box_controls(menu: HMENU, info: &MenuInfo, add: &impl Fn(HMENU, usize, &str, MENU_ITEM_FLAGS), sep: &impl Fn(HMENU)) {
    unsafe {
        add(menu, C_NEW_FENCE, "Yeni kutu", MENU_ITEM_FLAGS(0));
        add(menu, C_RENAME_FENCE, "Kutuyu yeniden adlandır", MENU_ITEM_FLAGS(0));
        add(menu, C_ROLL, if info.rolled { "Kutuyu aç" } else { "Kutuyu katla" }, MENU_ITEM_FLAGS(0));
        if let Ok(sub) = CreatePopupMenu() {
            add(sub, C_SORT_NAME, "Ada göre", MENU_ITEM_FLAGS(0));
            add(sub, C_SORT_SIZE, "Boyuta göre", MENU_ITEM_FLAGS(0));
            add(sub, C_SORT_DATE, "Değiştirme tarihine göre", MENU_ITEM_FLAGS(0));
            add(sub, C_SORT_TYPE, "Öğe türüne göre", MENU_ITEM_FLAGS(0));
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Sıralama ölçütü")));
        }
        if let Ok(sub) = CreatePopupMenu() {
            for (i, s) in ["Küçük", "Orta", "Büyük"].iter().enumerate() {
                add(sub, C_SIZE + i, s, if info.icon as usize == i { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
            }
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Simge boyutu")));
        }
        sep(menu);
        add(menu, C_REFRESH, "Yenile", MENU_ITEM_FLAGS(0));
        add(menu, C_DELETE_FENCE, "Kutuyu sil", if info.catch_all { MF_GRAYED } else { MENU_ITEM_FLAGS(0) });
    }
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
    let new_entries = if info.key.is_none() { new_menu_entries() } else { Vec::new() };
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;

    let mut shell_cm: Option<IContextMenu> = None;

    let cmd = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |m: HMENU, id: usize, s: &str, flags: MENU_ITEM_FLAGS| {
            let _ = AppendMenuW(m, MF_STRING | flags, id, &HSTRING::from(crate::i18n::trs(s)));
        };
        let sep = |m: HMENU| {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        };

        if let Some(k) = &info.key {
            let mut used_shell = false;
            if let Some(cm) = build_context_menu(h, &info.keys) {
                let mut flags = CMF_NORMAL | CMF_EXPLORE | CMF_CANRENAME;
                if shift {
                    flags |= CMF_EXTENDEDVERBS;
                }
                if cm.QueryContextMenu(menu, 0, SHELL_MIN, SHELL_MAX, flags).is_ok() {
                    let cm3: Option<IContextMenu3> = cm.cast().ok();
                    let cm2: Option<IContextMenu2> = cm.cast().ok();
                    ACTIVE_CM.with(|c| *c.borrow_mut() = Some((cm3, cm2)));
                    shell_cm = Some(cm);
                    used_shell = true;
                }
            }
            if !used_shell {
                let n = info.keys.len();
                if n > 1 {
                    add(menu, 0, &format!("{n} öğe seçili"), MF_GRAYED);
                    sep(menu);
                }
                add(menu, C_OPEN, if n > 1 { "Hepsini aç" } else { "Aç" }, MENU_ITEM_FLAGS(0));
                if !k.starts_with("::") {
                    add(menu, C_LOCATE, "Dosya konumunu aç", MENU_ITEM_FLAGS(0));
                    sep(menu);
                    add(menu, C_CUT, "Kes", MENU_ITEM_FLAGS(0));
                    add(menu, C_COPY, "Kopyala", MENU_ITEM_FLAGS(0));
                    if n == 1 {
                        add(menu, C_ITEM_RENAME, "Yeniden adlandır", MENU_ITEM_FLAGS(0));
                    }
                    if info.desk_item {
                        add(menu, C_TRASH, "Sil (Geri Dönüşüm Kutusu'na)", MENU_ITEM_FLAGS(0));
                    }
                    sep(menu);
                    add(menu, C_PROPS, "Özellikler", MENU_ITEM_FLAGS(0));
                }
            }

            sep(menu);
            if !info.others.is_empty() {
                if let Ok(sub) = CreatePopupMenu() {
                    for (j, name) in &info.others {
                        let _ = AppendMenuW(sub, MF_STRING, C_MOVE + j, &HSTRING::from(name.as_str()));
                    }
                    let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Şu kutuya taşı")));
                }
            }
            if !k.starts_with("::") && (!info.catch_all || !info.desk_item) {
                add(menu, C_UNFENCE, "Kutudan çıkar", MENU_ITEM_FLAGS(0));
            }
            if let Ok(sub) = CreatePopupMenu() {
                append_box_controls(sub, &info, &add, &sep);
                let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Kutu ayarları")));
            }
        } else {
            if let Ok(sub) = CreatePopupMenu() {
                for (idx, ne) in new_entries.iter().enumerate() {
                    if idx == 2 {
                        sep(sub);
                    }
                    let _ = AppendMenuW(sub, MF_STRING, C_NEW_ITEM + idx, &HSTRING::from(ne.label.as_str()));
                }
                let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Yeni")));
            }
            add(menu, C_PASTE, "Yapıştır", if clipboard_has_files() { MENU_ITEM_FLAGS(0) } else { MF_GRAYED });
            sep(menu);
            if let Ok(sub) = CreatePopupMenu() {
                add(sub, C_SORT_NAME, "Ada göre", MENU_ITEM_FLAGS(0));
                add(sub, C_SORT_SIZE, "Boyuta göre", MENU_ITEM_FLAGS(0));
                add(sub, C_SORT_DATE, "Değiştirme tarihine göre", MENU_ITEM_FLAGS(0));
                add(sub, C_SORT_TYPE, "Öğe türüne göre", MENU_ITEM_FLAGS(0));
                let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Sıralama ölçütü")));
            }
            if let Ok(sub) = CreatePopupMenu() {
                for (i, s) in ["Küçük", "Orta", "Büyük"].iter().enumerate() {
                    add(sub, C_SIZE + i, s, if info.icon as usize == i { MF_CHECKED } else { MENU_ITEM_FLAGS(0) });
                }
                let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(crate::i18n::trs("Simge boyutu")));
            }
            add(menu, C_REFRESH, "Yenile", MENU_ITEM_FLAGS(0));
            sep(menu);
            add(menu, C_DESKTOP, "Masaüstü klasörünü aç", MENU_ITEM_FLAGS(0));
            add(menu, C_TERMINAL, "Terminalde aç", MENU_ITEM_FLAGS(0));
            sep(menu);
            add(menu, C_NEW_FENCE, "Yeni kutu", MENU_ITEM_FLAGS(0));
            add(menu, C_RENAME_FENCE, "Kutuyu yeniden adlandır", MENU_ITEM_FLAGS(0));
            add(menu, C_ROLL, if info.rolled { "Kutuyu aç" } else { "Kutuyu katla" }, MENU_ITEM_FLAGS(0));
            add(menu, C_DELETE_FENCE, "Kutuyu sil", if info.catch_all { MF_GRAYED } else { MENU_ITEM_FLAGS(0) });
        }

        let _ = SetForegroundWindow(h);
        let r = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, None);
        ACTIVE_CM.with(|c| *c.borrow_mut() = None);
        let _ = DestroyMenu(menu);
        r.0 as usize
    };

    if cmd == 0 {
        return;
    }

    if cmd >= SHELL_MIN as usize && cmd <= SHELL_MAX as usize {
        if let Some(cm) = shell_cm {
            let offset = cmd - SHELL_MIN as usize;
            let verb = shell_cmd_verb(&cm, offset);
            if verb == "rename" && info.keys.len() == 1 && !info.keys[0].starts_with("::") {
                let k = info.keys[0].clone();
                with_mgr(|m| m.start_item_rename(h, &k));
                return;
            }
            with_mgr(|m| m.mark_target(info.fence_id));
            let ddirs = desktop_dirs();
            let dir_pb = info
                .keys
                .first()
                .filter(|k| !k.starts_with("::"))
                .and_then(|k| Path::new(k).parent().map(Path::to_path_buf))
                .or_else(user_desktop_dir);
            let ext_watch = dir_pb.as_ref().and_then(|d| {
                let on_desk = ddirs.iter().any(|dd| dd.as_os_str().eq_ignore_ascii_case(d.as_os_str()));
                if on_desk {
                    return None;
                }
                let before: HashSet<String> = std::fs::read_dir(d)
                    .ok()?
                    .flatten()
                    .map(|e| e.path().to_string_lossy().to_lowercase())
                    .collect();
                Some((d.clone(), before, info.fence_id))
            });
            let dir_w = dir_pb.as_ref().map(|d| HSTRING::from(d.as_os_str()));
            let dir_a = dir_pb
                .as_ref()
                .and_then(|d| std::ffi::CString::new(d.to_string_lossy().as_bytes()).ok());
            unsafe {
                let mut mask = SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE;
                if shift {
                    mask |= CMIC_MASK_SHIFT_DOWN;
                }
                if ctrl {
                    mask |= CMIC_MASK_CONTROL_DOWN;
                }
                let cmi = CMINVOKECOMMANDINFOEX {
                    cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                    fMask: mask,
                    hwnd: h,
                    lpVerb: PCSTR(offset as *const u8),
                    lpVerbW: PCWSTR(offset as *const u16),
                    lpDirectory: dir_a.as_ref().map_or(PCSTR::null(), |s| PCSTR(s.as_ptr() as *const u8)),
                    lpDirectoryW: dir_w.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
                    nShow: SW_SHOWNORMAL.0,
                    ptInvoke: pt,
                    ..Default::default()
                };
                let _ = AllowSetForegroundWindow(u32::MAX);
                let _ = cm.InvokeCommand(&cmi as *const _ as *const CMINVOKECOMMANDINFO);
            }
            if let Some((dir, mut seen, fid)) = ext_watch {
                std::thread::spawn(move || unsafe {
                    let Ok(nh) = FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), FALSE, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME) else {
                        return;
                    };
                    let start = Instant::now();
                    while start.elapsed() < Duration::from_secs(120) {
                        let rem = Duration::from_secs(120).saturating_sub(start.elapsed()).as_millis().min(15_000) as u32;
                        let r = WaitForSingleObject(nh, rem);
                        if r != WAIT_OBJECT_0 {
                            continue;
                        }
                        std::thread::sleep(Duration::from_millis(250));
                        let _ = FindNextChangeNotification(nh);
                        let mut added = Vec::new();
                        if let Ok(rd) = std::fs::read_dir(&dir) {
                            for e in rd.flatten() {
                                let p = e.path();
                                let low = p.to_string_lossy().to_lowercase();
                                if seen.contains(&low) || low.ends_with(".tmp") || low.ends_with(".part") || low.ends_with(".crdownload") {
                                    continue;
                                }
                                seen.insert(low);
                                added.push(p.to_string_lossy().into_owned());
                            }
                        }
                        if !added.is_empty() {
                            ADDED_EXT.lock().unwrap().push((fid, added));
                            if let Some(mh) = msg_hwnd() {
                                let _ = PostMessageW(mh, WM_FENCE_ADD_EXT, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                    let _ = FindCloseChangeNotification(nh);
                });
            }
            let touched_bin = verb == "empty" || verb == "delete" || info.keys.iter().any(|k| k == RECYCLE);
            if let Some(mh) = msg_hwnd() {
                unsafe {
                    let _ = PostMessageW(mh, WM_FENCE_SCAN, WPARAM(0), LPARAM(0));
                    if touched_bin {
                        let _ = SetTimer(mh, T_BIN_ICON, 350, None);
                    }
                }
            }
        }
        return;
    }

    match cmd {
        C_TRASH => with_mgr(|m| m.trash_desk(info.keys.clone(), shift)),
        C_COPY => {
            clipboard_set_files(h, &info.keys, false);
        }
        C_CUT => {
            clipboard_set_files(h, &info.keys, true);
        }
        C_ITEM_RENAME => {
            if let Some(k) = info.keys.first().cloned() {
                with_mgr(|m| m.start_item_rename(h, &k));
            }
        }
        C_PROPS => {
            show_properties(h, info.keys);
        }
        C_PASTE => {
            with_mgr(|m| m.paste_into(h));
        }
        C_DESKTOP => {
            if let Some(d) = user_desktop_dir() {
                open_items(vec![d.to_string_lossy().into_owned()]);
            }
        }
        C_TERMINAL => {
            if let Some(d) = user_desktop_dir() {
                open_terminal_at(d);
            }
        }
        c if c >= C_NEW_ITEM && c < C_NEW_ITEM + new_entries.len() => {
            let ne = new_entries[c - C_NEW_ITEM].clone();
            with_mgr(|m| m.create_new_item(h, ne));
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
        let mut mg = Mgr {
            o,
            fences: Vec::new(),
            desk: scan(),
            next_id: st.next_id.max(1),
            hid: st.hid,
            msg,
            watch_stop: stop,
            pending: HashSet::new(),
            saved: RefCell::new(String::new()),
            recent_target: None,
        };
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

    fn mark_target(&mut self, fence_id: u32) {
        self.recent_target = Some((fence_id, Instant::now()));
    }

    fn active_target_idx(&mut self) -> Option<usize> {
        let (id, at) = self.recent_target?;
        if at.elapsed() > Duration::from_secs(180) {
            self.recent_target = None;
            return None;
        }
        self.fences.iter().position(|f| f.cfg.id == id)
    }

    fn distribute(&mut self) {
        let target_idx = self.active_target_idx();
        let desk: HashMap<&str, &Entry> = self.desk.iter().map(|e| (e.key.as_str(), e)).collect();
        let mut used: HashSet<String> = HashSet::new();
        let mut order: Vec<usize> = (0..self.fences.len()).filter(|&i| !self.fences[i].cfg.catch_all).collect();
        order.extend((0..self.fences.len()).filter(|&i| self.fences[i].cfg.catch_all));

        for &i in &order {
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
            f.items = items;
        }

        let mut rest: Vec<Entry> = self.desk.iter().filter(|e| !used.contains(&e.key)).cloned().collect();
        if !rest.is_empty() {
            rest.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
            let dest = target_idx
                .or_else(|| self.fences.iter().position(|f| f.cfg.catch_all))
                .or_else(|| (!self.fences.is_empty()).then_some(0));
            if let Some(di) = dest {
                for e in rest {
                    used.insert(e.key.clone());
                    self.fences[di].items.push(e);
                }
            }
        }

        for f in &mut self.fences {
            f.cfg.items = f.items.iter().map(|e| e.key.clone()).collect();
            f.items.retain(|e| !self.pending.contains(&e.key));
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

    fn clear_bin_bmps(&mut self) {
        let suffix = format!("|{RECYCLE}");
        for f in &mut self.fences {
            f.bmps.retain(|k, _| !k.ends_with(&suffix));
        }
    }

    fn clear_drag_ui(&mut self) {
        let o = self.o;
        for f in &mut self.fences {
            f.drop_at = None;
            f.hover = None;
            f.last_autoscroll = None;
            f.draw(&o);
        }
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
            fence_id: f.cfg.id,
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
        let name = crate::i18n::trs("Yeni kutu");
        let len = name.chars().count();
        let c = FenceCfg { id, name: name.clone(), x: pt.x, y: pt.y, w: (300.0 * s) as i32, h: (200.0 * s) as i32, icon: 1, ..Default::default() };
        if let Some(mut f) = Fence::create(register_classes(), c) {
            f.edit = Some(InlineEdit::new(EditTarget::FenceTitle, name, len));
            defer(Act::Focus(f.hwnd));
            self.fences.push(f);
        }
        self.changed();
    }

    fn start_item_rename(&mut self, h: HWND, key: &str) {
        if key.starts_with("::") {
            return;
        }
        let Some(i) = self.idx(h) else { return };
        let f = &mut self.fences[i];
        let Some(entry) = f.items.iter().find(|e| e.key == key) else { return };
        let text = entry.name.clone();
        let sel_end = if entry.dir {
            text.chars().count()
        } else {
            match text.rfind('.') {
                Some(dot) if dot > 0 => text[..dot].chars().count(),
                _ => text.chars().count(),
            }
        };
        f.sel = vec![key.to_string()];
        f.edit = Some(InlineEdit::new(EditTarget::Item(key.to_string()), text, sel_end));
        f.ensure_visible(key);
        let o = self.o;
        f.draw(&o);
        defer(Act::Focus(h));
    }

    fn create_new_item(&mut self, h: HWND, ne: NewEntry) {
        let Some(i) = self.idx(h) else { return };
        let Some(desk_dir) = user_desktop_dir() else { return };
        let fence_id = self.fences[i].cfg.id;
        self.mark_target(fence_id);

        if matches!(ne.kind, NewKind::Shortcut) {
            let arg = format!("appwiz.cpl,NewLinkHere {}", desk_dir.to_string_lossy());
            shell_thread(move || launch("rundll32.exe", Some(arg)));
            return;
        }

        let path = unique_path(&desk_dir, &ne.base, &ne.ext);
        let ok = match ne.kind {
            NewKind::Folder => std::fs::create_dir(&path).is_ok(),
            NewKind::Bytes(bytes) => std::fs::write(&path, bytes).is_ok(),
            NewKind::Template(Some(tpl)) => std::fs::copy(&tpl, &path).is_ok() || std::fs::write(&path, b"").is_ok(),
            NewKind::Template(None) => std::fs::write(&path, b"").is_ok(),
            NewKind::Shortcut => false,
        };
        if !ok {
            return;
        }
        let is_dir = path.is_dir();
        let entry = entry_for(&path, is_dir);
        let key = entry.key.clone();
        unsafe {
            let hp = HSTRING::from(key.as_str());
            SHChangeNotify(if is_dir { SHCNE_MKDIR } else { SHCNE_CREATE }, SHCNF_PATHW, Some(hp.as_ptr() as _), None);
        }
        if self.fences[i].cfg.rolled {
            self.toggle_roll(i);
        }
        if !self.desk.iter().any(|e| e.key == key) {
            self.desk.push(entry);
        }
        for f in &mut self.fences {
            f.cfg.items.retain(|k| k != &key);
        }
        self.fences[i].cfg.items.push(key.clone());
        self.distribute();
        self.save();
        self.start_item_rename(h, &key);
    }

    fn paste_into(&mut self, h: HWND) {
        let Some(i) = self.idx(h) else { return };
        let Some((paths, cut)) = clipboard_get_files(h) else { return };
        if paths.is_empty() {
            return;
        }
        let fence_id = self.fences[i].cfg.id;
        self.mark_target(fence_id);

        let ddirs = desktop_dirs();
        let mut move_in_fences = Vec::new();
        let mut fs_ops = Vec::new();
        for p in paths {
            let pp = Path::new(&p);
            let on_desk = pp.parent().is_some_and(|par| ddirs.iter().any(|d| d.as_os_str().eq_ignore_ascii_case(par.as_os_str())));
            if cut && on_desk {
                move_in_fences.push(p);
            } else {
                fs_ops.push(p);
            }
        }

        if !move_in_fences.is_empty() {
            let at = self.fences[i].cfg.items.len();
            self.drop_into(i, move_in_fences, at);
            if fs_ops.is_empty() {
                clipboard_clear(h);
            }
        }

        if !fs_ops.is_empty() {
            let Some(dest) = user_desktop_dir() else { return };
            let dest_str = dest.to_string_lossy().into_owned();
            shell_thread(move || {
                let mut from: Vec<u16> = Vec::new();
                for p in &fs_ops {
                    from.extend(p.encode_utf16());
                    from.push(0);
                }
                from.push(0);
                let mut to: Vec<u16> = dest_str.encode_utf16().collect();
                to.push(0);
                to.push(0);
                let flags = (FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION).0 as u16;
                let mut op = SHFILEOPSTRUCTW {
                    wFunc: if cut { FO_MOVE } else { FO_COPY },
                    pFrom: PCWSTR(from.as_ptr()),
                    pTo: PCWSTR(to.as_ptr()),
                    fFlags: flags,
                    ..Default::default()
                };
                unsafe {
                    let _ = SHFileOperationW(&mut op);
                }
                if let Some(mh) = msg_hwnd() {
                    unsafe {
                        let _ = PostMessageW(mh, WM_FENCE_SCAN, WPARAM(0), LPARAM(0));
                    }
                }
            });
            if cut {
                clipboard_clear(h);
            }
        }
    }

    fn sort_fence(&mut self, i: usize, mode: usize) {
        let f = &mut self.fences[i];
        match mode {
            C_SORT_SIZE => {
                f.items.sort_by(|a, b| {
                    let sa = if a.dir || a.key.starts_with("::") { 0 } else { std::fs::metadata(&a.key).map(|m| m.len()).unwrap_or(0) };
                    let sb = if b.dir || b.key.starts_with("::") { 0 } else { std::fs::metadata(&b.key).map(|m| m.len()).unwrap_or(0) };
                    b.dir.cmp(&a.dir).then_with(|| sb.cmp(&sa)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            C_SORT_DATE => {
                f.items.sort_by(|a, b| {
                    let ta = if a.key.starts_with("::") { SystemTime::UNIX_EPOCH } else { std::fs::metadata(&a.key).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH) };
                    let tb = if b.key.starts_with("::") { SystemTime::UNIX_EPOCH } else { std::fs::metadata(&b.key).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH) };
                    tb.cmp(&ta).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            C_SORT_TYPE => {
                f.items.sort_by(|a, b| {
                    let ea = if a.dir {
                        String::new()
                    } else {
                        Path::new(&a.key).extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
                    };
                    let eb = if b.dir {
                        String::new()
                    } else {
                        Path::new(&b.key).extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
                    };
                    b.dir.cmp(&a.dir).then_with(|| ea.cmp(&eb)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            _ => {
                f.items.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
            }
        }
        f.cfg.items = f.items.iter().map(|e| e.key.clone()).collect();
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
            C_NEW_FENCE => {
                let s = self.fences[i].scale;
                self.add_fence(pt, s);
            }
            C_RENAME_FENCE => {
                let f = &mut self.fences[i];
                let len = f.cfg.name.chars().count();
                f.edit = Some(InlineEdit::new(EditTarget::FenceTitle, f.cfg.name.clone(), len));
                defer(Act::Focus(f.hwnd));
                f.draw(&self.o);
            }
            C_ROLL => self.toggle_roll(i),
            C_SORT_NAME | C_SORT_SIZE | C_SORT_DATE | C_SORT_TYPE => self.sort_fence(i, cmd),
            C_DELETE_FENCE => {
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

    fn trash_desk(&mut self, keys: Vec<String>, permanent: bool) {
        let keys: Vec<String> = keys.into_iter().filter(|k| !k.starts_with("::") && !self.pending.contains(k) && self.desk.iter().any(|d| d.key == *k)).collect();
        if keys.is_empty() {
            return;
        }
        if !permanent {
            self.pending.extend(keys.iter().cloned());
            self.changed();
        }
        defer(Act::Trash(keys, permanent));
    }

    fn focused_fence(&self) -> Option<HWND> {
        let fg = unsafe { GetForegroundWindow() };
        self.fences.iter().find(|f| f.hwnd == fg).map(|f| f.hwnd)
    }

    fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
        let sel: Vec<String> = self.fences.iter().flat_map(|f| f.sel.iter().cloned()).collect();
        let fg = self.focused_fence();
        match VIRTUAL_KEY(vk) {
            VK_DELETE => {
                let loose: Vec<String> = sel.iter().filter(|k| !k.starts_with("::") && !self.desk.iter().any(|d| d.key == **k)).cloned().collect();
                if !loose.is_empty() {
                    for f in &mut self.fences {
                        f.cfg.items.retain(|k| !loose.contains(k));
                    }
                    self.changed();
                }
                self.trash_desk(sel, shift);
            }
            VK_RETURN if alt && !sel.is_empty() => {
                if let Some(h) = fg.or_else(|| self.fences.iter().find(|f| !f.sel.is_empty()).map(|f| f.hwnd)) {
                    defer(Act::Properties(h, sel));
                }
            }
            VK_RETURN if !sel.is_empty() => defer(Act::Open(sel)),
            VK_F2 if sel.len() == 1 && !sel[0].starts_with("::") => {
                if let Some(h) = self.fences.iter().find(|f| f.sel.contains(&sel[0])).map(|f| f.hwnd) {
                    let k = sel[0].clone();
                    self.start_item_rename(h, &k);
                }
            }
            VK_C if ctrl && !sel.is_empty() => {
                if let Some(h) = fg.or_else(|| self.fences.first().map(|f| f.hwnd)) {
                    clipboard_set_files(h, &sel, false);
                }
            }
            VK_X if ctrl && !sel.is_empty() => {
                if let Some(h) = fg.or_else(|| self.fences.first().map(|f| f.hwnd)) {
                    clipboard_set_files(h, &sel, true);
                }
            }
            VK_V if ctrl => {
                if let Some(h) = fg {
                    self.paste_into(h);
                }
            }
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
                if let Some(h) = fg {
                    if let Some(f) = self.fences.iter_mut().find(|f| f.hwnd == h && !f.cfg.rolled) {
                        f.sel = f.items.iter().map(|e| e.key.clone()).collect();
                    }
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
        let ddirs = desktop_dirs();
        let mut local = Vec::new();
        let mut external = Vec::new();
        for p in paths {
            let on_desk = p.starts_with("::")
                || Path::new(&p)
                    .parent()
                    .is_some_and(|par| ddirs.iter().any(|d| d.as_os_str().eq_ignore_ascii_case(par.as_os_str())));
            if on_desk {
                local.push(p);
            } else {
                external.push(p);
            }
        }
        if !external.is_empty() {
            let fid = self.fences[i].cfg.id;
            self.mark_target(fid);
            if let Some(dest) = user_desktop_dir() {
                let dest_str = dest.to_string_lossy().into_owned();
                shell_thread(move || {
                    let mut from: Vec<u16> = Vec::new();
                    for p in &external {
                        from.extend(p.encode_utf16());
                        from.push(0);
                    }
                    from.push(0);
                    let mut to: Vec<u16> = dest_str.encode_utf16().collect();
                    to.push(0);
                    to.push(0);
                    let mut op = SHFILEOPSTRUCTW {
                        wFunc: FO_MOVE,
                        pFrom: PCWSTR(from.as_ptr()),
                        pTo: PCWSTR(to.as_ptr()),
                        fFlags: (FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION).0 as u16,
                        ..Default::default()
                    };
                    unsafe {
                        let _ = SHFileOperationW(&mut op);
                    }
                    if let Some(mh) = msg_hwnd() {
                        unsafe {
                            let _ = PostMessageW(mh, WM_FENCE_SCAN, WPARAM(0), LPARAM(0));
                        }
                    }
                });
            }
        }
        if local.is_empty() {
            self.fences[i].drop_at = None;
            self.fences[i].hover = None;
            self.changed();
            return;
        }
        let mut at = at.min(self.fences[i].cfg.items.len());
        for p in &local {
            if let Some(pos) = self.fences[i].cfg.items.iter().position(|k| k == p) {
                if pos < at {
                    at -= 1;
                }
            }
            for f in &mut self.fences {
                f.cfg.items.retain(|k| k != p);
                f.sel.retain(|k| k != p);
            }
        }
        for (n, p) in local.iter().enumerate() {
            let pos = (at + n).min(self.fences[i].cfg.items.len());
            self.fences[i].cfg.items.insert(pos, p.clone());
        }
        self.fences[i].drop_at = None;
        self.fences[i].hover = None;
        self.fences[i].sel = local;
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
                    let th = (5.0 * f.scale) as i32;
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
                    let th = (if at.elapsed() < Duration::from_millis(90) { 10.0 } else { 5.0 } * f.scale) as i32;
                    if (x - dx).abs() > th || (y - dy).abs() > th {
                        f.down = None;
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        if f.items.iter().any(|e| e.key == key) {
                            let keys: Vec<String> = if f.sel.contains(&key) {
                                std::iter::once(&key).chain(f.sel.iter().filter(|k| **k != key)).cloned().collect()
                            } else {
                                vec![key.clone()]
                            };
                            let (isz, _, _) = SIZES[(f.cfg.icon as usize).min(2)];
                            let icon_px = (isz * f.scale).round() as u32;
                            let ck = format!("{icon_px}|{key}");
                            let pix = PIX.lock().unwrap().as_ref().and_then(|m| m.get(&ck).cloned()).filter(|(w, h, _)| *w > 0 && *h > 0);
                            defer(Act::Drag(keys, pix, f.scale, o.accent));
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
                if self.fences[i].edit.is_some() {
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
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wp.0 as u16;
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
                if self.fences[i].edit.is_some() {
                    let f = &mut self.fences[i];
                    let ed = f.edit.as_mut().unwrap();
                    match VIRTUAL_KEY(vk) {
                        VK_LEFT => ed.move_left(),
                        VK_RIGHT => ed.move_right(),
                        VK_HOME => ed.move_home(),
                        VK_END => ed.move_end(),
                        VK_DELETE => ed.delete_fwd(),
                        VK_A if ctrl => ed.select_all(),
                        VK_V if ctrl => {
                            if let Some(txt) = clipboard_read_text(h) {
                                let max_c = if matches!(ed.target, EditTarget::FenceTitle) { 40 } else { 180 };
                                ed.insert_str(&txt, max_c);
                            }
                        }
                        VK_ESCAPE => {
                            f.edit = None;
                        }
                        VK_RETURN => {
                            self.commit_edit(i);
                            return Some(LRESULT(0));
                        }
                        _ => return None,
                    }
                    self.fences[i].draw(&o);
                    return Some(LRESULT(0));
                }
                if lp.0 & (1 << 30) != 0 {
                    return None;
                }
                self.key(vk, ctrl, shift, alt).then_some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                if self.fences[i].edit.is_some() {
                    self.commit_edit(i);
                }
                let (x, y) = lparam_xy(lp);
                let f = &mut self.fences[i];
                let item = if (y as f32) < TITLE_H * f.scale { None } else { f.item_at(x, y) };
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
                let dragging = crate::dnd::internal_keys();
                let can_trash = if dragging.is_empty() {
                    true
                } else {
                    !dragging.iter().any(|k| k == RECYCLE) && dragging.iter().any(|k| !k.starts_with("::"))
                };
                let mut scrolled = false;
                let at = if wp.0 == 1 {
                    let (sx, sy) = crate::dnd::unpack(lp);
                    let mut p = POINT { x: sx, y: sy };
                    unsafe {
                        let _ = ScreenToClient(h, &mut p);
                    }
                    if !f.cfg.rolled && f.max_scroll > 0.0 {
                        let py = p.y as f32 / f.scale;
                        let top = TITLE_H + 2.0;
                        let bot = f.size.1 - PAD;
                        let ready = f.last_autoscroll.is_none_or(|t| t.elapsed() >= Duration::from_millis(35));
                        if ready {
                            let delta = if py > top && py < top + 24.0 {
                                -22.0
                            } else if py < bot && py > bot - 24.0 {
                                22.0
                            } else {
                                0.0
                            };
                            if delta != 0.0 {
                                let ns = (f.scroll + delta).clamp(0.0, f.max_scroll);
                                if ns != f.scroll {
                                    f.scroll = ns;
                                    f.last_autoscroll = Some(Instant::now());
                                    scrolled = true;
                                }
                            }
                        }
                    }
                    Some((p, f.insert_at(p.x, p.y)))
                } else {
                    f.last_autoscroll = None;
                    None
                };
                let bin = if can_trash { at.and_then(|(p, _)| f.bin_at(p.x, p.y)) } else { None };
                let at = if bin.is_some() { None } else { at.map(|(_, n)| n) };
                if at != f.drop_at || bin != f.hover || scrolled {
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
                let can_trash = !paths.iter().any(|k| k == RECYCLE) && paths.iter().any(|k| !k.starts_with("::") && self.desk.iter().any(|d| d.key == *k));
                let bin = can_trash && self.fences[i].bin_at(p.x, p.y).is_some();
                self.fences[i].drop_at = None;
                self.fences[i].hover = None;
                self.fences[i].last_autoscroll = None;
                if bin {
                    self.trash_desk(paths, false);
                } else if !paths.is_empty() {
                    self.drop_into(i, paths, at);
                } else {
                    self.fences[i].draw(&o);
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                let f = &mut self.fences[i];
                let ed = f.edit.as_mut()?;
                match wp.0 as u32 {
                    8 => ed.backspace(),
                    13 => {
                        self.commit_edit(i);
                        return Some(LRESULT(0));
                    }
                    27 => {
                        f.edit = None;
                    }
                    c if c >= 0x20 => {
                        if let Some(ch) = char::from_u32(c) {
                            let max_c = if matches!(ed.target, EditTarget::FenceTitle) { 40 } else { 180 };
                            ed.insert_str(&ch.to_string(), max_c);
                        }
                    }
                    _ => {}
                }
                self.fences[i].draw(&o);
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
        let Some(ed) = self.fences[i].edit.take() else { return };
        let t = ed.text.trim();
        match ed.target {
            EditTarget::FenceTitle => {
                if !t.is_empty() {
                    self.fences[i].cfg.name = t.to_string();
                }
                self.save();
            }
            EditTarget::Item(old_key) => {
                if !t.is_empty() && !t.chars().any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) && !t.chars().all(|c| c == '.') {
                    let old_path = Path::new(&old_key);
                    if let Some(parent) = old_path.parent() {
                        let old_file = old_path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        let old_lower = old_file.to_lowercase();
                        let hidden_ext = if !old_path.is_dir() {
                            HIDDEN_EXTS.iter().copied().find(|x| old_lower.ends_with(x))
                        } else {
                            None
                        };
                        let new_file = match hidden_ext {
                            Some(ext) if !t.to_lowercase().ends_with(ext) => format!("{t}{ext}"),
                            _ => t.to_string(),
                        };
                        if new_file != old_file {
                            let new_path = parent.join(&new_file);
                            let same_ci = new_file.eq_ignore_ascii_case(&old_file);
                            if same_ci || !new_path.exists() {
                                let is_dir = old_path.is_dir();
                                if std::fs::rename(old_path, &new_path).is_ok() {
                                    let new_key = new_path.to_string_lossy().into_owned();
                                    let new_entry = entry_for(&new_path, is_dir);
                                    for f in &mut self.fences {
                                        for k in &mut f.cfg.items {
                                            if *k == old_key {
                                                *k = new_key.clone();
                                            }
                                        }
                                        for k in &mut f.sel {
                                            if *k == old_key {
                                                *k = new_key.clone();
                                            }
                                        }
                                    }
                                    for d in &mut self.desk {
                                        if d.key == old_key {
                                            *d = new_entry.clone();
                                        }
                                    }
                                    unsafe {
                                        let ho = HSTRING::from(old_key.as_str());
                                        let hn = HSTRING::from(new_key.as_str());
                                        SHChangeNotify(
                                            if is_dir { SHCNE_RENAMEFOLDER } else { SHCNE_RENAMEITEM },
                                            SHCNF_PATHW,
                                            Some(ho.as_ptr() as _),
                                            Some(hn.as_ptr() as _),
                                        );
                                    }
                                    self.distribute();
                                    self.save();
                                }
                            }
                        }
                    }
                }
            }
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
                last_autoscroll: None,
            };
            let _ = SetWindowPos(h, HWND_BOTTOM, f.cfg.x, f.cfg.y, pw, ph, SWP_NOACTIVATE);
            f.resize(pw as u32, ph as u32);
            crate::dnd::register_fence(h);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            Some(f)
        }
    }

    fn destroy(self) {
        let h = self.hwnd;
        crate::dnd::unregister(h);
        drop(self);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }

    fn resize(&mut self, pw: u32, ph: u32) {
        if pw == 0 || ph == 0 {
            return;
        }
        let _ = self.gfx.resize(pw, ph, 96.0 * self.scale);
        self.size = (pw as f32 / self.scale, ph as f32 / self.scale);
    }

    fn ensure_visible(&mut self, key: &str) {
        if self.cfg.rolled {
            return;
        }
        let Some(pos) = self.items.iter().position(|e| e.key == key) else { return };
        let (_, cw, ch) = SIZES[(self.cfg.icon as usize).min(2)];
        let (w, h) = self.size;
        let view_h = (h - TITLE_H - 2.0 - PAD).max(1.0);
        let cols = (((w - PAD * 2.0) / cw).floor() as usize).max(1);
        let rows = self.items.len().div_ceil(cols);
        self.max_scroll = (rows as f32 * ch - view_h).max(0.0);
        let row = pos / cols;
        let top = row as f32 * ch;
        let bot = top + ch;
        if top < self.scroll {
            self.scroll = top;
        } else if bot > self.scroll + view_h {
            self.scroll = bot - view_h;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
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
        if self.cfg.rolled {
            return None;
        }
        let k = self.item_at(x, y).filter(|k| self.items.get(*k).is_some_and(|e| e.key == RECYCLE))?;
        let (r, _) = self.hits.iter().find(|(_, n)| *n == k)?;
        let (px, q) = (x as f32 / self.scale, (r.right - r.left) / 4.0);
        (px > r.left + q && px < r.right - q).then_some(k)
    }

    fn insert_at(&self, x: i32, y: i32) -> usize {
        if self.cfg.rolled {
            return self.items.len();
        }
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
        let dragging = crate::dnd::internal_keys();
        let mut hits = Vec::new();
        let mut missing: Vec<String> = Vec::new();
        let Fence { gfx: g, items, bmps, cfg, hover, sel, scroll, max_scroll, drop_at, edit, grid, .. } = &mut *self;
        g.begin();
        let body = inset(rect(0.0, 0.0, w, h), 1.0);
        g.fill_rr(body, RADIUS, rgba(bg, o.alpha));
        g.fill_rr_grad(body, RADIUS, rgba([1.0; 3], if dark { 0.07 } else { 0.25 }), rgba([1.0; 3], 0.0));
        g.stroke_rr(inset(body, 0.5), RADIUS, rgba(if dark { [1.0; 3] } else { [0.0; 3] }, if dark { 0.16 } else { 0.10 }), 1.0);

        let tr = rect(0.0, 0.0, w, TITLE_H);
        if let Some(ed) = edit.as_ref().filter(|e| matches!(e.target, EditTarget::FenceTitle)) {
            g.fill_rr(inset(tr, 5.0), 6.0, rgba(o.accent, 0.28));
            g.text_raw(&ed.display(), rect(12.0, 0.0, w - 24.0, TITLE_H), 12.5, 600, rgba(fg, 1.0), Align::Center);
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
                let is_dragged = !dragging.is_empty() && dragging.contains(&e.key);
                let prev_alpha = g.alpha;
                if is_dragged {
                    g.alpha = 0.38;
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
                if let Some(ed) = edit.as_ref().filter(|ed| matches!(&ed.target, EditTarget::Item(ek) if ek == &e.key)) {
                    let eb = rect(r.left + 1.0, ir.bottom + 2.0, cw - 2.0, (r.bottom - ir.bottom - 2.0).max(20.0));
                    g.fill_rr(eb, 4.0, rgba(o.accent, 0.36));
                    g.stroke_rr(eb, 4.0, rgba(o.accent, 0.9), 1.0);
                    g.clip(lr);
                    g.text_wrap_raw(&ed.display(), lr, 11.0, 600, rgba(fg, 1.0), Align::Center);
                    g.unclip();
                } else {
                    g.clip(lr);
                    g.text_wrap_raw(&e.name, lr, 11.0, 500, rgba(fg, 0.95), Align::Center);
                    g.unclip();
                }
                g.alpha = prev_alpha;
                hits.push((crate::gfx::intersect(r, cr), k));
            }
            if let Some(n) = *drop_at {
                let (col, row) = if n > 0 && n == items.len() && n % cols == 0 {
                    (cols, (n - 1) / cols)
                } else {
                    (n % cols, n / cols)
                };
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
