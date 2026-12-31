use crate::gfx::{inset, rect, rgba, Align, Gfx, Rect};
use crate::Shared;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
const AMBER: [f32; 3] = [0.95, 0.62, 0.10];
const T_POLL: usize = 1;
const T_ANIM: usize = 2;
const T_THUMB: usize = 3;
/// Tek seferlik erken yenileme; T_POLL'un aralığını değiştirmemek için ayrı.
const T_SOON: usize = 4;
/// İmleç dock ile önizleme arasındaki boşlukta en çok bu kadar bekleyebilir.
const THUMB_GRACE: std::time::Duration = std::time::Duration::from_millis(250);
pub const WM_APP_DOCKKEY: u32 = WM_APP + 50;
pub const WM_APP_DOCKSAVE: u32 = WM_APP + 51;

pub static ON: AtomicBool = AtomicBool::new(false);
static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
pub static PINS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, PartialEq)]
pub struct Opts {
    pub pos: u8,
    pub float: bool,
    pub autohide: u8,
    pub hide_taskbar: bool,
    pub clock: bool,
    pub alpha: f32,
    pub dark: bool,
    pub accent: [f32; 3],
    pub slider: [f32; 3],
    pub size: f32,
    pub glass: [f32; 3],
    pub ink: [f32; 3],
    pub wheel: bool,
    pub follow: bool,
}

#[derive(Clone)]
struct Item {
    key: String,
    path: String,
    name: String,
    wins: Vec<HWND>,
    pinned: bool,
    active: bool,
    badge: u32,
    win_icon_first: bool,
    hung: bool,
    flash: bool,
}

struct Dock {
    hwnd: HWND,
    gfx: Gfx,
    shared: Arc<Shared>,
    o: Opts,
    scale: f32,
    items: Vec<Item>,
    icons: HashMap<String, Option<ID2D1Bitmap>>,
    mouse: Option<(f32, f32)>,
    tracking: bool,
    down: Option<(f32, f32, Option<usize>)>,
    dragging: Option<usize>,
    shown: f32,
    want_shown: bool,
    rect_px: RECT,
    size: (f32, f32),
    hits: Vec<(Rect, usize)>,
    start_r: Rect,
    clock_r: Rect,
    thumb: Option<Thumb>,
    hover_item: Option<usize>,
    appbar: bool,
    appbar_key: Option<(u8, bool, i32, RECT)>,
    cell: f32,
    hv: HashMap<String, f32>,
    bub_pos: f32,
    bub_a: f32,
    dirty: bool,
    asleep: bool,
    menu: bool,
    /// Dikkat isteyen (görev çubuğunda yanıp sönen) pencereler.
    flash: HashSet<isize>,
}

struct ThumbCard {
    id: isize,
    win: HWND,
    card: RECT,
    close: RECT,
    title: String,
}

struct Thumb {
    hwnd: HWND,
    item: usize,
    scale: f32,
    hover_card: Option<usize>,
    hover_close: Option<usize>,
    /// İmlecin dock ve önizleme dışında ilk görüldüğü an.
    away: Option<std::time::Instant>,
    cards: Vec<ThumbCard>,
}

thread_local! {
    static D: RefCell<Option<Dock>> = const { RefCell::new(None) };
}

fn mix_white(c: [f32; 3], t: f32) -> [f32; 3] {
    [c[0] + (1.0 - c[0]) * t, c[1] + (1.0 - c[1]) * t, c[2] + (1.0 - c[2]) * t]
}

fn taskbars() -> Vec<HWND> {
    let mut v = Vec::new();
    unsafe {
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
            v.push(h);
        }
        let mut prev = HWND::default();
        while let Ok(h) = FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), None) {
            if h.0.is_null() {
                break;
            }
            v.push(h);
            prev = h;
        }
    }
    v
}

fn taskbar_state() -> u32 {
    unsafe {
        let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
        SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32
    }
}

fn set_taskbar_state(st: u32) {
    unsafe {
        let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, lParam: LPARAM(st as isize), ..Default::default() };
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
            abd.hWnd = h;
        }
        SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

pub fn hide_taskbar(saved: Option<u32>) -> u32 {
    let st = saved.unwrap_or_else(taskbar_state);
    set_taskbar_state(ABS_AUTOHIDE);
    for h in taskbars() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    st
}

pub fn restore_taskbar(saved: Option<u32>) {
    if let Some(st) = saved {
        set_taskbar_state(st);
    }
    for h in taskbars() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
}

fn exe_path(pid: u32) -> Option<String> {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    static CACHE: std::sync::Mutex<Option<(Instant, HashMap<u32, Option<String>>)>> = std::sync::Mutex::new(None);
    let mut g = CACHE.lock().unwrap();
    let c = g.get_or_insert_with(|| (Instant::now(), HashMap::new()));
    if c.0.elapsed() > Duration::from_secs(60) {
        *c = (Instant::now(), HashMap::new());
    }
    c.1.entry(pid).or_insert_with(|| exe_path_raw(pid)).clone()
}

fn exe_path_raw(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

pub fn title(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut u32 as _, 4).is_ok() && v != 0 }
}

#[derive(Clone)]
pub struct WinEntry {
    pub hwnd: HWND,
    key: String,
    path: String,
    pub name: String,
    win_icon_first: bool,
}

/// Dock'un durduğu ekran. "Dock fareyi izlesin" kapalıyken ana ekran.
static HOME: Mutex<(i32, i32)> = Mutex::new((0, 0));

pub fn home_monitor() -> windows::Win32::Graphics::Gdi::HMONITOR {
    let (x, y) = *HOME.lock().unwrap();
    unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY) }
}

/// Pencere öne gelince dock beklemeden güncellenir.
pub fn poke() {
    with_dock(|d| {
        if !d.asleep {
            d.refresh();
        }
    });
}

/// Alt+Tab için simge: dock'ta varsa oradaki, yoksa pencereden okunur.
pub fn icon_for(gfx: &Gfx, w: &WinEntry) -> Option<ID2D1Bitmap> {
    if let Some(b) = with_dock(|d| d.icons.get(&w.key).cloned().flatten()).flatten() {
        return Some(b);
    }
    let it = Item { key: w.key.clone(), path: w.path.clone(), name: w.name.clone(), wins: vec![w.hwnd], pinned: false, active: false, badge: 0, win_icon_first: w.win_icon_first, hung: false, flash: false };
    load_icon(gfx, &it)
}

fn win_prop_str(h: HWND, pid: u32) -> Option<String> {
    const FMTID: GUID = GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3);
    unsafe {
        let ps: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let pk = PROPERTYKEY { fmtid: FMTID, pid };
        let pv = ps.GetValue(&pk).ok()?;
        let s = pv.to_string();
        (!s.is_empty()).then_some(s)
    }
}

pub fn app_windows(own: HWND) -> Vec<WinEntry> {
    struct Ctx(Vec<WinEntry>, HWND);
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let c = &mut *(lp.0 as *mut Ctx);
        if h == c.1 || !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 || cloaked(h) {
            return TRUE;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let owner = GetWindow(h, GW_OWNER).unwrap_or_default();
        if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return TRUE;
        }
        if !owner.0.is_null() && ex & WS_EX_APPWINDOW.0 == 0 {
            return TRUE;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return TRUE;
        }
        if let Some(e) = KNOWN.with(|k| k.borrow().get(&(h.0 as isize, pid)).filter(|e| e.0.elapsed().as_secs() < 8).map(|e| e.1.clone())) {
            c.0.push(e);
            return TRUE;
        }
        let before = c.0.len();
        let mut cls = [0u16; 64];
        let cn = GetClassNameW(h, &mut cls) as usize;
        if matches!(String::from_utf16_lossy(&cls[..cn]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return TRUE;
        }
        if let Some(p) = exe_path(pid) {
            let low = p.to_lowercase();
            if low.ends_with("\\applicationframehost.exe") {
                let t = title(h);
                let aumid = win_prop_str(h, 5);
                let key = aumid
                    .as_deref()
                    .map(|a| format!("uwp:{}", a.to_lowercase()))
                    .unwrap_or_else(|| format!("uwp:{}", t.to_lowercase()));
                let name = t.rsplit(" - ").next().unwrap_or(&t).to_string();
                c.0.push(WinEntry { hwnd: h, key, path: format!("uwp:{t}"), name, win_icon_first: true });
            } else if !low.ends_with("\\textinputhost.exe") && !low.ends_with("\\shellexperiencehost.exe") {
                let aumid = win_prop_str(h, 5);
                if let Some(a) = aumid.filter(|a| a.to_lowercase().contains("._crx_")) {
                    let t = title(h);
                    let disp = win_prop_str(h, 4).filter(|d| !d.starts_with('@')).unwrap_or_else(|| t.clone());
                    c.0.push(WinEntry {
                        hwnd: h,
                        key: format!("pwa:{}", a.to_lowercase()),
                        path: format!("pwa:{a}"),
                        name: disp,
                        win_icon_first: true,
                    });
                } else {
                    c.0.push(WinEntry { hwnd: h, key: low, name: display_name(&p), path: p, win_icon_first: false });
                }
            }
        } else {
            let t = title(h);
            c.0.push(WinEntry {
                hwnd: h,
                key: format!("pid:{pid}"),
                path: format!("pid:{pid}"),
                name: t,
                win_icon_first: true,
            });
        }
        if let Some(e) = c.0.get(before) {
            KNOWN.with(|k| k.borrow_mut().insert((h.0 as isize, pid), (std::time::Instant::now(), e.clone())));
        }
        TRUE
    }
    let mut c = Ctx(Vec::new(), own);
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut c as *mut _ as isize));
    }
    KNOWN.with(|k| {
        let mut k = k.borrow_mut();
        if k.len() > c.0.len() * 2 + 16 {
            k.retain(|_, e| e.0.elapsed().as_secs() < 8);
        }
    });
    c.0
}

type Known = HashMap<(isize, u32), (std::time::Instant, WinEntry)>;

// Her pencerenin uygulama kimliği başka sürece sorulur ve pahalıdır; dock saniyede
// üç kez baktığı için cevap birkaç saniye saklanır.
thread_local! {
    static KNOWN: RefCell<Known> = RefCell::new(HashMap::new());
}

fn display_name(path: &str) -> String {
    if let Some(t) = path.strip_prefix("uwp:") {
        return t.rsplit(" - ").next().unwrap_or(t).to_string();
    }
    let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    crate::audio::friendly(&stem)
}

pub fn exe_icon_px(path: &str, sz: i32) -> Option<Vec<u8>> {
    unsafe {
        let p: Vec<u16> = path.encode_utf16().collect();
        let mut name = [0u16; 260];
        let n = p.len().min(259);
        name[..n].copy_from_slice(&p[..n]);
        let mut ic = [HICON::default()];
        if PrivateExtractIconsW(&name, 0, sz, sz, Some(&mut ic), None, 0) == 0 || ic[0].is_invalid() {
            return None;
        }
        let px = icon_pixels(ic[0], sz);
        let _ = DestroyIcon(ic[0]);
        px
    }
}

fn icon_pixels(icon: HICON, sz: i32) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: sz, biHeight: -sz, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(dc, bmp);
        let _ = DrawIconEx(dc, 0, 0, icon, sz, sz, 0, None, DI_NORMAL);
        let px = std::slice::from_raw_parts(bits as *const u8, (sz * sz * 4) as usize).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(dc);
        let mut px = px;
        if px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
            let mut ii = ICONINFO::default();
            let mut used_mask = false;
            if GetIconInfo(icon, &mut ii).is_ok() {
                if !ii.hbmMask.is_invalid() {
                    let mdc = CreateCompatibleDC(None);
                    let mbi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: sz, biHeight: -sz, biPlanes: 1, biBitCount: 32, ..Default::default() },
                        ..Default::default()
                    };
                    let mut mbits: *mut std::ffi::c_void = std::ptr::null_mut();
                    if let Ok(mbmp) = CreateDIBSection(mdc, &mbi, DIB_RGB_COLORS, &mut mbits, None, 0) {
                        let mold = SelectObject(mdc, mbmp);
                        let white = CreateSolidBrush(COLORREF(0x00FFFFFF));
                        let _ = FillRect(mdc, &RECT { left: 0, top: 0, right: sz, bottom: sz }, white);
                        let _ = DeleteObject(white);
                        let _ = DrawIconEx(mdc, 0, 0, icon, sz, sz, 0, None, DI_MASK);
                        let mpx = std::slice::from_raw_parts(mbits as *const u8, (sz * sz * 4) as usize);
                        for (p, m) in px.as_chunks_mut::<4>().0.iter_mut().zip(mpx.as_chunks::<4>().0.iter()) {
                            if m[0] == 0 && m[1] == 0 && m[2] == 0 {
                                p[3] = 255;
                            }
                        }
                        used_mask = true;
                        SelectObject(mdc, mold);
                        let _ = DeleteObject(mbmp);
                    }
                    let _ = DeleteDC(mdc);
                }
                if !ii.hbmMask.is_invalid() {
                    let _ = DeleteObject(ii.hbmMask);
                }
                if !ii.hbmColor.is_invalid() {
                    let _ = DeleteObject(ii.hbmColor);
                }
            }
            if !used_mask {
                for p in px.as_chunks_mut::<4>().0 {
                    if p[0] | p[1] | p[2] != 0 {
                        p[3] = 255;
                    }
                }
            }
        }
        Some(px)
    }
}

fn window_icon(w: HWND) -> HICON {
    unsafe {
        for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
            let mut r = 0usize;
            let _ = SendMessageTimeoutW(w, WM_GETICON, WPARAM(kind as usize), LPARAM(0), SMTO_ABORTIFHUNG, 50, Some(&mut r));
            if r != 0 {
                return HICON(r as _);
            }
        }
        let r = GetClassLongPtrW(w, GCLP_HICON);
        if r != 0 {
            return HICON(r as _);
        }
        let r = GetClassLongPtrW(w, GCLP_HICONSM);
        if r != 0 {
            return HICON(r as _);
        }
        HICON::default()
    }
}

fn shell_icon_px(path: &str, sz: i32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let it: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let f: IShellItemImageFactory = it.cast().ok()?;
        let hb = f.GetImage(SIZE { cx: sz, cy: sz }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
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

fn msix_logo_px(path: &str, sz: u32) -> Option<(u32, u32, Vec<u8>)> {
    let low = path.to_lowercase();
    let idx = low.find("\\windowsapps\\")?;
    let after = &path[idx + "\\windowsapps\\".len()..];
    let pkg = after.split('\\').next()?;
    let root = std::path::PathBuf::from(&path[..idx + "\\windowsapps\\".len()]).join(pkg);
    let wic = crate::img::wic()?;
    let mut cands: Vec<(i32, std::path::PathBuf)> = Vec::new();
    for sub in ["Assets", "assets", "Images", "images", ""] {
        let dir = if sub.is_empty() { root.clone() } else { root.join(sub) };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if !p.extension().map(|x| x.eq_ignore_ascii_case("png")).unwrap_or(false) {
                continue;
            }
            let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            let mut score = 0i32;
            if n.contains("square44x44") || n.contains("applist") {
                score += 100;
            } else if n.contains("square150x150") || n.contains("medtile") {
                score += 70;
            } else if n.contains("storelogo") || n.contains("logo") || n.contains("icon") {
                score += 50;
            } else {
                continue;
            }
            if n.contains("targetsize-48") || n.contains("targetsize-64") || n.contains("scale-200") {
                score += 30;
            }
            if n.contains("altform-unplated") {
                score += 20;
            }
            if n.contains("lightunplated") || n.contains("contrast-white") {
                score -= 25;
            }
            cands.push((score, p));
        }
    }
    cands.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in cands.into_iter().take(6) {
        if let Some(dec) = crate::img::decode_file(&wic, &p.to_string_lossy(), sz) {
            return Some(dec);
        }
    }
    None
}

fn load_icon(gfx: &Gfx, it: &Item) -> Option<ID2D1Bitmap> {
    let sz = 64;
    unsafe {
        let mut icon = HICON::default();
        let mut owned = false;
        let find_win_icon = |wins: &[HWND]| -> HICON {
            for w in wins {
                let ic = window_icon(*w);
                if !ic.is_invalid() {
                    return ic;
                }
            }
            HICON::default()
        };
        if it.win_icon_first {
            icon = find_win_icon(&it.wins);
        }
        let is_real = !it.path.starts_with("uwp:") && !it.path.starts_with("pwa:") && !it.path.starts_with("pid:");
        let is_msix = it.path.to_lowercase().contains("\\windowsapps\\");
        if icon.is_invalid() && is_real && !is_msix {
            let mut ic = [HICON::default()];
            let p: Vec<u16> = it.path.encode_utf16().chain(std::iter::once(0)).collect();
            let mut name = [0u16; 260];
            let n = p.len().min(259);
            name[..n].copy_from_slice(&p[..n]);
            if PrivateExtractIconsW(&name, 0, sz, sz, Some(&mut ic), None, 0) > 0 && !ic[0].is_invalid() {
                icon = ic[0];
                owned = true;
            }
        }
        if !icon.is_invalid() {
            let px = icon_pixels(icon, sz);
            if owned {
                let _ = DestroyIcon(icon);
            }
            if let Some(px) = px {
                if let Some(b) = gfx.make_bitmap(sz as u32, sz as u32, &px) {
                    return Some(b);
                }
            }
        }
        if is_real && is_msix {
            if let Some((w, h, px)) = msix_logo_px(&it.path, sz as u32) {
                if let Some(b) = gfx.make_bitmap(w, h, &px) {
                    return Some(b);
                }
            }
        }
        if is_real {
            if let Some((w, h, px)) = shell_icon_px(&it.path, sz) {
                if let Some(b) = gfx.make_bitmap(w, h, &px) {
                    return Some(b);
                }
            }
            let mut ic = [HICON::default()];
            let p: Vec<u16> = it.path.encode_utf16().chain(std::iter::once(0)).collect();
            let mut name = [0u16; 260];
            let n = p.len().min(259);
            name[..n].copy_from_slice(&p[..n]);
            if PrivateExtractIconsW(&name, 0, sz, sz, Some(&mut ic), None, 0) > 0 && !ic[0].is_invalid() {
                let px = icon_pixels(ic[0], sz);
                let _ = DestroyIcon(ic[0]);
                if let Some(px) = px {
                    if let Some(b) = gfx.make_bitmap(sz as u32, sz as u32, &px) {
                        return Some(b);
                    }
                }
            }
        }
        if !it.win_icon_first {
            let ic = find_win_icon(&it.wins);
            if !ic.is_invalid() {
                if let Some(px) = icon_pixels(ic, sz) {
                    return gfx.make_bitmap(sz as u32, sz as u32, &px);
                }
            }
        }
        None
    }
}

pub fn activate(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let cur = GetCurrentThreadId();
        let other = GetWindowThreadProcessId(fg, None);
        let att = other != 0 && other != cur && AttachThreadInput(cur, other, true).as_bool();
        let _ = SetForegroundWindow(h);
        let _ = BringWindowToTop(h);
        if att {
            let _ = AttachThreadInput(cur, other, false);
        }
    }
}

/// Windows'un pencere olaylarını (açıldı, kapandı, öne geldi, yanıp sönüyor) taşıyan mesajın numarası.
fn shell_msg() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) })
}

fn launch(path: &str, args: Option<&str>) {
    launch_as(path, args, w!("open"))
}

fn launch_as(path: &str, args: Option<&str>, verb: PCWSTR) {
    if path.starts_with("uwp:") || path.starts_with("pwa:") || path.starts_with("pid:") {
        return;
    }
    unsafe {
        let a = args.map(HSTRING::from);
        ShellExecuteW(None, verb, &HSTRING::from(path), a.as_ref().map(|a| PCWSTR(a.as_ptr())).unwrap_or(PCWSTR::null()), None, SW_SHOWNORMAL);
    }
}

fn post_main(msg: u32, wp: usize) {
    unsafe {
        let _ = PostMessageW(crate::main_hwnd(), msg, WPARAM(wp), LPARAM(0));
    }
}

fn item_menu(h: HWND, it: &Item) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |id: usize, s: &str, en: bool| {
            let h = HSTRING::from(crate::i18n::trs(s));
            let _ = AppendMenuW(m, if en { MF_STRING } else { MF_STRING | MF_GRAYED }, id, PCWSTR(h.as_ptr()));
        };
        add(1, &it.name, false);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        if !it.path.starts_with("uwp:") && !it.path.starts_with("pwa:") && !it.path.starts_with("pid:") {
            add(2, "Yeni pencere", true);
            add(3, if it.pinned { "Dock'tan kaldır" } else { "Dock'a sabitle" }, true);
            add(6, "Dosya konumunu aç", true);
        }
        if !it.wins.is_empty() {
            add(4, if it.wins.len() > 1 { "Tüm pencereleri kapat" } else { "Pencereyi kapat" }, true);
            add(5, "Görevi sonlandır", true);
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN, p.x, p.y, 0, h, None);
        let _ = DestroyMenu(m);
        match cmd.0 {
            2 => launch(&it.path, None),
            3 => {
                with_dock(|d| {
                    if let Some(x) = d.items.iter_mut().find(|x| x.key == it.key) {
                        x.pinned = !it.pinned;
                    }
                    d.save_pins();
                    d.refresh();
                });
            }
            4 => {
                for w in &it.wins {
                    let _ = PostMessageW(*w, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            5 => {
                for w in &it.wins {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(*w, Some(&mut pid));
                    if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                        let _ = TerminateProcess(h, 1);
                        let _ = CloseHandle(h);
                    }
                }
            }
            6 => crate::platform::reveal(&it.path),
            _ => {}
        }
    }
}

fn dock_menu(h: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |id: usize, s: &str| {
            let h = HSTRING::from(crate::i18n::trs(s));
            let _ = AppendMenuW(m, MF_STRING, id, PCWSTR(h.as_ptr()));
        };
        add(1, "Görev Yöneticisi");
        add(2, "Dock ayarları");
        add(3, "Windows görev çubuğunu geri getir");
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        if let Ok(sub) = CreatePopupMenu() {
            for (id, s) in [(10usize, "Yan yana iki"), (11, "Üç sütun"), (12, "Büyük ve iki küçük"), (13, "Izgara")] {
                let t = HSTRING::from(crate::i18n::trs(s));
                let _ = AppendMenuW(sub, MF_STRING, id, PCWSTR(t.as_ptr()));
            }
            let t = HSTRING::from(crate::i18n::trs("Pencereleri yerleştir"));
            let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, PCWSTR(t.as_ptr()));
        }
        if crate::platform::awake() {
            add(20, "Uyanık kalmayı kapat");
        } else {
            add(21, "Bir saat uyanık kal");
            add(22, "Kapatana kadar uyanık kal");
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        add(4, "Ada'yı yeniden başlat");
        add(5, "Ada'dan çık");
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN, p.x, p.y, 0, h, None);
        let _ = DestroyMenu(m);
        match cmd.0 {
            1 => crate::platform::task_manager(),
            2 => post_main(crate::WM_APP_OPENTAB, 1),
            3 => post_main(crate::WM_APP_OPENTAB, 2),
            4 => post_main(crate::WM_APP_OPENTAB, 3),
            5 => post_main(crate::WM_APP_QUIT, 0),
            10 => crate::winlay::arrange(crate::winlay::Plan::Two),
            11 => crate::winlay::arrange(crate::winlay::Plan::Three),
            12 => crate::winlay::arrange(crate::winlay::Plan::BigLeft),
            13 => crate::winlay::arrange(crate::winlay::Plan::Grid),
            20 => crate::platform::stay_awake(None),
            21 => crate::platform::stay_awake(Some(3600)),
            22 => crate::platform::stay_awake(Some(u64::MAX / 4000)),
            _ => {}
        }
    }
}

fn with_dock<R>(f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    D.with(|d| d.try_borrow_mut().ok().and_then(|mut d| d.as_mut().map(f)))
}

pub fn recover() {
    with_dock(|d| {
        if d.gfx.recover() {
            d.icons.clear();
            d.refresh();
            d.layout();
            d.draw();
        }
    });
}

// Menü açıkken Dock ödünçte kalmamalı: yoksa fare ve zamanlayıcı mesajları
// kaybolur, dock takılı kalır.
fn right_click(h: HWND, lp: LPARAM) {
    enum Hit {
        Start,
        Item(Box<Item>),
        Empty,
    }
    let hit = with_dock(|d| {
        let p = d.pt(lp);
        d.close_thumb();
        if crate::gfx::contains(d.start_r, p) {
            return Hit::Start;
        }
        d.menu = true;
        match d.item_at(p).and_then(|i| d.items.get(i)) {
            Some(it) => Hit::Item(Box::new(it.clone())),
            None => Hit::Empty,
        }
    });
    match hit {
        Some(Hit::Start) => crate::quick2::keys(&[VK_LWIN, VIRTUAL_KEY(0x58)]),
        Some(Hit::Item(it)) => item_menu(h, &it),
        Some(Hit::Empty) => dock_menu(h),
        None => return,
    }
    with_dock(|d| {
        d.menu = false;
        d.tracking = false;
        d.sync_mouse();
        d.decide_shown();
    });
}

extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_RBUTTONUP {
        right_click(h, lp);
        return LRESULT(0);
    }
    let r = D.with(|d| {
        let Ok(mut d) = d.try_borrow_mut() else { return None };
        d.as_mut().and_then(|x| x.handle(msg, wp, lp))
    });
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

fn pt_in(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe fn paint_thumb(h: HWND, dc: HDC, t: &Thumb) {
    let mut rc = RECT::default();
    let _ = GetClientRect(h, &mut rc);
    let bg = CreateSolidBrush(COLORREF(0x00221E1C));
    FillRect(dc, &rc, bg);
    let _ = DeleteObject(bg);
    let _ = SetBkMode(dc, TRANSPARENT);
    let font = CreateFontW(-((12.0 * t.scale) as i32), 0, 0, 0, 550, 0, 0, 0, 0, 0, 0, 0, 0, w!("Segoe UI"));
    let old = SelectObject(dc, font);
    for (idx, c) in t.cards.iter().enumerate() {
        if t.hover_card == Some(idx) {
            let hb = CreateSolidBrush(COLORREF(0x00332E2B));
            let hr = RECT { left: c.card.left - 3, top: c.card.top + 3, right: c.card.right + 3, bottom: c.card.bottom - 3 };
            FillRect(dc, &hr, hb);
            let _ = DeleteObject(hb);
        }
        let mut tr = RECT { left: c.card.left + 2, top: c.close.top, right: c.close.left - 4, bottom: c.close.bottom };
        let mut txt: Vec<u16> = c.title.encode_utf16().collect();
        let _ = SetTextColor(dc, COLORREF(0x00F2F2F2));
        DrawTextW(dc, &mut txt, &mut tr, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        let xh = t.hover_close == Some(idx);
        let xbg = CreateSolidBrush(COLORREF(if xh { 0x00463AE0 } else { 0x0036312E }));
        let rgn = CreateRoundRectRgn(c.close.left, c.close.top, c.close.right + 1, c.close.bottom + 1, 8, 8);
        let _ = FillRgn(dc, rgn, xbg);
        let _ = DeleteObject(rgn);
        let _ = DeleteObject(xbg);
        let pen = CreatePen(PS_SOLID, (1.5 * t.scale).round().max(1.0) as i32, COLORREF(if xh { 0x00FFFFFF } else { 0x00C8C8C8 }));
        let oldp = SelectObject(dc, pen);
        let cx = (c.close.left + c.close.right) / 2;
        let cy = (c.close.top + c.close.bottom) / 2;
        let d = (4.0 * t.scale).round().max(3.0) as i32;
        let _ = MoveToEx(dc, cx - d, cy - d, None);
        let _ = LineTo(dc, cx + d + 1, cy + d + 1);
        let _ = MoveToEx(dc, cx + d, cy - d, None);
        let _ = LineTo(dc, cx - d - 1, cy + d + 1);
        SelectObject(dc, oldp);
        let _ = DeleteObject(pen);
    }
    SelectObject(dc, old);
    let _ = DeleteObject(font);
}

extern "system" fn thumb_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let mut drawn = false;
                D.with(|d| {
                    if let Ok(d) = d.try_borrow() {
                        if let Some(t) = d.as_ref().and_then(|dk| dk.thumb.as_ref()) {
                            paint_thumb(h, dc, t);
                            drawn = true;
                        }
                    }
                });
                if !drawn {
                    let br = CreateSolidBrush(COLORREF(0x00221E1C));
                    FillRect(dc, &ps.rcPaint, br);
                    let _ = DeleteObject(br);
                }
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
                D.with(|d| {
                    if let Ok(mut d) = d.try_borrow_mut() {
                        if let Some(dk) = d.as_mut() {
                            let hit_close = dk.thumb.as_ref().and_then(|t| t.cards.iter().position(|c| pt_in(&c.close, x, y)).map(|idx| (idx, t.cards[idx].win)));
                            if let Some((idx, w)) = hit_close {
                                let _ = PostMessageW(w, WM_CLOSE, WPARAM(0), LPARAM(0));
                                let empty = if let Some(t) = dk.thumb.as_mut() {
                                    let c = t.cards.remove(idx);
                                    let _ = DwmUnregisterThumbnail(c.id);
                                    t.cards.is_empty()
                                } else {
                                    true
                                };
                                if empty {
                                    dk.close_thumb();
                                } else {
                                    let _ = InvalidateRect(h, None, false);
                                }
                                let _ = SetTimer(HWND(DOCK_HWND.load(Ordering::Relaxed) as _), T_SOON, 180, None);
                                return;
                            }
                            let target = dk.thumb.as_ref().and_then(|t| t.cards.iter().find(|c| pt_in(&c.card, x, y)).map(|c| c.win));
                            dk.close_thumb();
                            if let Some(w) = target {
                                activate(w);
                            }
                        }
                    }
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32);
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                D.with(|d| {
                    if let Ok(mut d) = d.try_borrow_mut() {
                        if let Some(t) = d.as_mut().and_then(|dk| dk.thumb.as_mut()) {
                            let hc = t.cards.iter().position(|c| pt_in(&c.card, x, y));
                            let hx = t.cards.iter().position(|c| pt_in(&c.close, x, y));
                            if t.hover_card != hc || t.hover_close != hx {
                                t.hover_card = hc;
                                t.hover_close = hx;
                                let _ = InvalidateRect(h, None, false);
                            }
                        }
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                D.with(|d| {
                    if let Ok(mut d) = d.try_borrow_mut() {
                        if let Some(t) = d.as_mut().and_then(|dk| dk.thumb.as_mut()) {
                            t.hover_card = None;
                            t.hover_close = None;
                            let _ = InvalidateRect(h, None, false);
                        }
                    }
                });
                with_dock(|d| d.leave_thumb());
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

fn register_classes() -> HINSTANCE {
    unsafe {
        let hinst: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        let cur = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: w!("AdaDock"), hCursor: cur, ..Default::default() };
        RegisterClassExW(&wc);
        let wc2 = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(thumb_proc), hInstance: hinst, lpszClassName: w!("AdaDockThumb"), hCursor: cur, ..Default::default() };
        RegisterClassExW(&wc2);
        hinst
    }
}

pub fn sync(shared: &Arc<Shared>, on: bool, o: Opts, pins: Vec<String>) {
    *PINS.lock().unwrap() = pins;
    ON.store(on, Ordering::Release);
    crate::dockpop::sync(shared, on, o);
    D.with(|d| {
        let Ok(mut d) = d.try_borrow_mut() else { return };
        if !on {
            if let Some(dk) = d.take() {
                dk.destroy();
            }
            return;
        }
        if let Some(dk) = d.as_mut() {
            let changed = dk.o != o;
            dk.o = o;
            if changed {
                dk.layout();
            }
            dk.refresh();
            return;
        }
        let hinst = register_classes();
        let h = unsafe {
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("AdaDock"), w!("Ada Dock"), WS_POPUP, 0, 0, 100, 60, None, None, hinst, None)
        };
        let Ok(h) = h else { return };
        DOCK_HWND.store(h.0 as isize, Ordering::Relaxed);
        let Ok(mut gfx) = Gfx::new(h, 100, 60, 96.0) else { return };
        gfx.sync = 0;
        let mut dk = Dock {
            hwnd: h,
            gfx,
            shared: shared.clone(),
            o,
            scale: 1.0,
            items: Vec::new(),
            icons: HashMap::new(),
            mouse: None,
            tracking: false,
            down: None,
            dragging: None,
            shown: 1.0,
            want_shown: true,
            rect_px: RECT::default(),
            size: (100.0, 60.0),
            hits: Vec::new(),
            start_r: Rect::default(),
            clock_r: Rect::default(),
            thumb: None,
            hover_item: None,
            appbar: false,
            appbar_key: None,
            cell: Dock::CELL,
            hv: HashMap::new(),
            bub_pos: 0.0,
            bub_a: 0.0,
            dirty: true,
            asleep: false,
            menu: false,
            flash: HashSet::new(),
        };
        crate::dnd::register(h);
        unsafe {
            let _ = RegisterShellHookWindow(h);
        }
        dk.layout();
        dk.refresh();
        unsafe {
            let _ = SetTimer(h, T_POLL, 350, None);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        *d = Some(dk);
    });
}

pub fn anim_tick(dt: f32) -> bool {
    D.with(|d| {
        let Ok(mut d) = d.try_borrow_mut() else { return true };
        match d.as_mut() {
            Some(dk) => dk.step(dt),
            None => false,
        }
    })
}

pub fn shutdown() {
    crate::dockpop::shutdown();
    D.with(|d| {
        if let Some(dk) = d.try_borrow_mut().ok().and_then(|mut d| d.take()) {
            dk.destroy();
        }
    });
}

pub fn hotkey(i: usize) {
    D.with(|d| {
        if let Ok(mut d) = d.try_borrow_mut() {
            if let Some(dk) = d.as_mut() {
                dk.click_item(i);
            }
        }
    });
}

impl Dock {
    fn destroy(mut self) {
        self.close_thumb();
        self.appbar_remove();
        let h = self.hwnd;
        crate::dnd::unregister(h);
        drop(self);
        unsafe {
            let _ = DestroyWindow(h);
        }
        DOCK_HWND.store(0, Ordering::Relaxed);
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        let target = if self.want_shown { 1.0 } else { 0.0 };
        if self.shown != target {
            let k = 1.0 - (-dt * 24.0).exp();
            let nv = self.shown + (target - self.shown) * k;
            self.shown = if (nv - target).abs() < 0.004 { target } else { nv };
            self.place();
            moving |= self.shown != target;
        }
        let hover = self.mouse.and_then(|m| {
            if crate::gfx::contains(self.start_r, m) {
                Some(("__start".to_string(), self.start_r))
            } else {
                self.hits.iter().find(|(r, _)| crate::gfx::contains(*r, m)).and_then(|(r, i)| self.items.get(*i).map(|it| (it.key.clone(), *r)))
            }
        });
        let hover = if self.dragging.is_some() { None } else { hover };
        let mut changed = std::mem::take(&mut self.dirty);
        let axis = |r: Rect| if self.o.pos >= 2 { r.top } else { r.left };
        let fast = 1.0 - (-dt * 34.0).exp();
        let fade = 1.0 - (-dt * 26.0).exp();
        match &hover {
            Some((_, r)) => {
                let t = axis(*r);
                if self.bub_a < 0.02 {
                    self.bub_pos = t;
                }
                let np = self.bub_pos + (t - self.bub_pos) * fast;
                let np = if (np - t).abs() < 0.3 { t } else { np };
                let na = self.bub_a + (1.0 - self.bub_a) * fade;
                let na = if na > 0.99 { 1.0 } else { na };
                if np != self.bub_pos || na != self.bub_a {
                    changed = true;
                    moving |= np != t || na != 1.0;
                }
                self.bub_pos = np;
                self.bub_a = na;
            }
            None => {
                if self.bub_a > 0.0 {
                    let na = self.bub_a * (1.0 - fade);
                    self.bub_a = if na < 0.02 { 0.0 } else { na };
                    changed = true;
                    moving |= self.bub_a > 0.0;
                }
            }
        }
        let hover_key = hover.map(|h| h.0);
        let k = 1.0 - (-dt * 30.0).exp();
        let mut keys: Vec<String> = self.hv.keys().cloned().collect();
        if let Some(h) = &hover_key {
            if !keys.contains(h) {
                keys.push(h.clone());
            }
        }
        for key in keys {
            let t = if hover_key.as_deref() == Some(key.as_str()) { 1.0 } else { 0.0 };
            let v = self.hv.get(&key).copied().unwrap_or(0.0);
            if v == t {
                continue;
            }
            let nv = v + (t - v) * k;
            let nv = if (nv - t).abs() < 0.02 { t } else { nv };
            changed = true;
            if nv == 0.0 {
                self.hv.remove(&key);
            } else {
                self.hv.insert(key, nv);
            }
            moving |= nv != t;
        }
        if changed && !self.asleep {
            self.draw();
        }
        moving
    }

    fn vertical(&self) -> bool {
        self.o.pos >= 2
    }

    fn refresh(&mut self) {
        let pins = PINS.lock().unwrap().clone();
        let wins = app_windows(self.hwnd);
        let fg = unsafe { GetForegroundWindow() };

        let mut open_order: Vec<String> = Vec::new();
        let mut open_map: HashMap<String, (String, String, bool, Vec<HWND>)> = HashMap::new();
        for w in wins {
            if let Some(entry) = open_map.get_mut(&w.key) {
                entry.3.push(w.hwnd);
            } else {
                open_order.push(w.key.clone());
                open_map.insert(w.key, (w.path, w.name, w.win_icon_first, vec![w.hwnd]));
            }
        }

        let prev_wins = |key: &str, current: Vec<HWND>| -> Vec<HWND> {
            let mut ordered: Vec<HWND> = self
                .items
                .iter()
                .find(|x| x.key == key)
                .map(|old| old.wins.iter().copied().filter(|w| current.contains(w)).collect())
                .unwrap_or_default();
            for w in current {
                if !ordered.contains(&w) {
                    ordered.push(w);
                }
            }
            ordered
        };

        let mut items: Vec<Item> = Vec::new();
        for p in &pins {
            let key = p.to_lowercase();
            let wlist = open_map.remove(&key).map(|(_, _, _, ws)| prev_wins(&key, ws)).unwrap_or_default();
            items.push(Item { key, path: p.clone(), name: display_name(p), wins: wlist, pinned: true, active: false, badge: 0, win_icon_first: false, hung: false, flash: false });
        }
        for old in &self.items {
            if let Some((p, name, wif, ws)) = open_map.remove(&old.key) {
                let wlist = prev_wins(&old.key, ws);
                items.push(Item { key: old.key.clone(), name, path: p, wins: wlist, pinned: false, active: false, badge: 0, win_icon_first: wif, hung: false, flash: false });
            }
        }
        for key in open_order {
            if let Some((p, name, wif, ws)) = open_map.remove(&key) {
                items.push(Item { key, name, path: p, wins: ws, pinned: false, active: false, badge: 0, win_icon_first: wif, hung: false, flash: false });
            }
        }
        let seen = *self.shared.winnotif_seen.lock().unwrap();
        self.flash.retain(|w| HWND(*w as _) != fg && unsafe { IsWindow(HWND(*w as _)) }.as_bool());
        let notes = self.shared.winnotif.lock().unwrap();
        for it in items.iter_mut() {
            it.active = it.wins.contains(&fg);
            it.flash = it.wins.iter().any(|w| self.flash.contains(&(w.0 as isize)));
            it.hung = it.wins.iter().any(|w| unsafe { IsHungAppWindow(*w) }.as_bool());
            let stem = std::path::Path::new(&it.path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if stem.len() >= 3 {
                it.badge = notes.list.iter().filter(|n| n.time > seen && (n.aumid.to_lowercase().contains(&stem) || n.app.to_lowercase() == it.name.to_lowercase())).count() as u32;
            }
        }
        drop(notes);
        let mut changed = items.len() != self.items.len()
            || items.iter().zip(&self.items).any(|(a, b)| a.key != b.key || a.wins.len() != b.wins.len() || a.active != b.active || a.hung != b.hung || a.flash != b.flash || a.badge != b.badge || a.pinned != b.pinned);
        self.items = items;
        for it in self.items.clone() {
            let need = match self.icons.get(&it.key) {
                None => true,
                Some(None) => it.win_icon_first || !it.wins.is_empty(),
                Some(Some(_)) => false,
            };
            if need {
                let b = load_icon(&self.gfx, &it);
                if b.is_some() {
                    changed = true;
                }
                self.icons.insert(it.key.clone(), b);
            }
        }
        if self.hover_item.is_some_and(|i| i >= self.items.len()) {
            self.hover_item = None;
            self.close_thumb();
        }
        if changed {
            self.layout();
        }
        if changed && !self.asleep {
            self.draw();
        }
    }

    fn monitor(&self) -> (RECT, f32) {
        unsafe {
            let mon = home_monitor();
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            (mi.rcMonitor, dx.max(96) as f32 / 96.0)
        }
    }

    const CELL: f32 = 50.0;
    const THICK: f32 = 62.0;

    fn layout(&mut self) {
        let (mon, s) = self.monitor();
        let s = s * self.o.size.clamp(0.5, 1.3);
        self.scale = s;
        let gap = if self.o.float { 8.0 } else { 0.0 };
        let (mw, mh) = (mon.right - mon.left, mon.bottom - mon.top);
        let max_len = ((if self.vertical() { mh } else { mw }) as f32 / s - gap * 2.0 - 16.0).max(Self::CELL + 20.0);
        let n = self.items.len();
        let (cell, len) = if n == 0 {
            (Self::CELL, Self::CELL + 20.0)
        } else {
            let total_slots = (n + 1) as f32;
            let raw = 28.0 + total_slots * Self::CELL;
            if raw <= max_len {
                (Self::CELL, raw)
            } else {
                let c = ((max_len - 28.0) / total_slots).clamp(28.0, Self::CELL);
                (c, (28.0 + total_slots * c).min(max_len))
            }
        };
        self.cell = cell;
        let (w, h) = if self.vertical() { (Self::THICK, len) } else { (len, Self::THICK) };
        self.size = (w, h);
        let (pw, ph) = ((w * s).ceil() as i32, (h * s).ceil() as i32);
        let g = (gap * s) as i32;
        let (x, y) = match self.o.pos {
            1 => (mon.left + (mw - pw) / 2, mon.top + g),
            2 => (mon.left + g, mon.top + (mh - ph) / 2),
            3 => (mon.right - pw - g, mon.top + (mh - ph) / 2),
            _ => (mon.left + (mw - pw) / 2, mon.bottom - ph - g),
        };
        self.rect_px = RECT { left: x, top: y, right: x + pw, bottom: y + ph };
        let _ = self.gfx.resize(pw as u32, ph as u32, 96.0 * s);
        self.place();
        if self.o.autohide == 0 {
            let key = (self.o.pos, self.o.float, (s * 100.0).round() as i32, mon);
            if !self.appbar || self.appbar_key != Some(key) {
                self.appbar_set(mon);
                self.appbar_key = Some(key);
            }
        } else {
            self.appbar_remove();
            self.appbar_key = None;
        }
    }

    fn place(&mut self) {
        let r = self.rect_px;
        let (pw, ph) = (r.right - r.left, r.bottom - r.top);
        let keep = (3.0 * self.scale) as i32;
        let k = 1.0 - self.shown;
        crate::dockpop::DOCK_SHOWN.store(self.shown > 0.5, Ordering::Relaxed);
        crate::dockpop::follow(self.shown);
        let (dx, dy) = match self.o.pos {
            1 => (0, -(((ph - keep) as f32) * k) as i32),
            2 => (-(((pw - keep) as f32) * k) as i32, 0),
            3 => ((((pw - keep) as f32) * k) as i32, 0),
            _ => (0, (((ph - keep) as f32) * k) as i32),
        };
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, r.left + dx, r.top + dy, pw, ph, SWP_NOACTIVATE);
        }
    }

    fn appbar_set(&mut self, mon: RECT) {
        unsafe {
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, ..Default::default() };
            if !self.appbar {
                SHAppBarMessage(ABM_NEW, &mut abd);
                self.appbar = true;
            }
            let t = ((Self::THICK + if self.o.float { 8.0 } else { 0.0 }) * self.scale) as i32;
            abd.uEdge = match self.o.pos {
                1 => ABE_TOP,
                2 => ABE_LEFT,
                3 => ABE_RIGHT,
                _ => ABE_BOTTOM,
            };
            abd.rc = mon;
            match self.o.pos {
                1 => abd.rc.bottom = mon.top + t,
                2 => abd.rc.right = mon.left + t,
                3 => abd.rc.left = mon.right - t,
                _ => abd.rc.top = mon.bottom - t,
            }
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            SHAppBarMessage(ABM_SETPOS, &mut abd);
        }
    }

    fn appbar_remove(&mut self) {
        if self.appbar {
            unsafe {
                let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, ..Default::default() };
                SHAppBarMessage(ABM_REMOVE, &mut abd);
            }
            self.appbar = false;
        }
    }

    fn decide_shown(&mut self) {
        let cur = unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            p
        };
        let r = self.rect_px;
        let near = {
            let m = (6.0 * self.scale) as i32;
            match self.o.pos {
                1 => cur.y <= r.top + m && cur.x >= r.left && cur.x <= r.right,
                2 => cur.x <= r.left + m && cur.y >= r.top && cur.y <= r.bottom,
                3 => cur.x >= r.right - m && cur.y >= r.top && cur.y <= r.bottom,
                _ => cur.y >= r.bottom - m && cur.x >= r.left && cur.x <= r.right,
            }
        };
        let tray = crate::dockpop::tray_rect();
        let near = near
            || tray.map(|t| {
                let m = (6.0 * self.scale) as i32;
                let in_x = cur.x >= t.left;
                match self.o.pos {
                    1 => in_x && cur.y <= t.top.min(r.top) + m,
                    _ => in_x && cur.y >= t.bottom.max(r.bottom) - m,
                }
            })
            .unwrap_or(false);
        let in_tray = tray.map(|t| cur.x >= t.left && cur.x < t.right && cur.y >= t.top && cur.y < t.bottom).unwrap_or(false);
        let inside = cur.x >= r.left && cur.x < r.right && cur.y >= r.top && cur.y < r.bottom;
        let hide = match self.o.autohide {
            0 => false,
            2 => true,
            _ => self.overlapped(),
        };
        let want = !hide || near || self.menu || (self.shown > 0.5 && (inside || in_tray)) || crate::dockpop::pop_open() || self.thumb.is_some() || self.dragging.is_some();
        if want != self.want_shown {
            self.want_shown = want;
            unsafe {
                if want {
                    let _ = KillTimer(self.hwnd, T_ANIM);
                } else {
                    let _ = SetTimer(self.hwnd, T_ANIM, 16, None);
                }
            }
            crate::dockpop::request_anim();
        }
    }

    fn cursor_inside(&self) -> bool {
        unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let mut r = RECT::default();
            GetWindowRect(self.hwnd, &mut r).is_ok() && pt_in(&r, p.x, p.y)
        }
    }

    fn clear_mouse(&mut self) {
        self.tracking = false;
        self.mouse = None;
        self.hover_item = None;
        self.down = None;
        self.dragging = None;
        self.dirty = true;
        crate::dockpop::request_anim();
    }

    // WM_MOUSELEAVE her zaman gelmez (menü, UAC, ekran kilidi); durumu gerçek imleçle eşitle.
    fn sync_mouse(&mut self) {
        if self.menu || unsafe { GetCapture() } == self.hwnd || self.cursor_inside() {
            if let Some(t) = self.thumb.as_mut() {
                t.away = None;
            }
            return;
        }
        if self.mouse.is_some() || self.dragging.is_some() {
            self.clear_mouse();
        }
        self.leave_thumb();
    }

    /// İmleç dock'tan ve önizlemeden çıktıysa önizlemeyi hemen kapatır. Yalnız ikisinin
    /// arasındaki dar boşlukta kısa süre bekler; yoksa önizlemeye geçilemezdi.
    fn leave_thumb(&mut self) {
        let inside = self.cursor_inside() || self.cursor_in_thumb();
        let gap = self.cursor_in_gap();
        let Some(t) = self.thumb.as_mut() else {
            // Bekleyen açılış da iptal: imleç gittikten sonra önizleme açılmasın.
            if !inside {
                unsafe {
                    let _ = KillTimer(self.hwnd, T_THUMB);
                }
            }
            return;
        };
        if inside {
            t.away = None;
        } else if gap && t.away.get_or_insert_with(std::time::Instant::now).elapsed() < THUMB_GRACE {
            unsafe {
                let _ = SetTimer(self.hwnd, T_THUMB, 15, None);
            }
        } else {
            self.close_thumb();
        }
    }

    fn cursor_in_gap(&self) -> bool {
        let Some(t) = &self.thumb else { return false };
        unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let (mut a, mut d) = (RECT::default(), RECT::default());
            let _ = GetWindowRect(t.hwnd, &mut a);
            let _ = GetWindowRect(self.hwnd, &mut d);
            let g = match self.o.pos {
                1 => RECT { left: a.left, right: a.right, top: d.bottom, bottom: a.top },
                2 => RECT { left: d.right, right: a.left, top: a.top, bottom: a.bottom },
                3 => RECT { left: a.right, right: d.left, top: a.top, bottom: a.bottom },
                _ => RECT { left: a.left, right: a.right, top: a.bottom, bottom: d.top },
            };
            pt_in(&g, p.x, p.y)
        }
    }

    fn overlapped(&self) -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() || fg == self.hwnd || !IsZoomed(fg).as_bool() {
                return false;
            }
            let mut wr = RECT::default();
            let _ = GetWindowRect(fg, &mut wr);
            let r = self.rect_px;
            wr.left < r.right && wr.right > r.left && wr.top < r.bottom && wr.bottom > r.top
        }
    }

    fn draw(&mut self) {
        let (w, h) = self.size;
        let o = self.o;
        let vert = self.vertical();
        let text = o.ink;
        let bg = o.glass;
        let mut hits = Vec::new();
        let g = &mut self.gfx;
        g.begin();
        let body = if o.float {
            inset(rect(0.0, 0.0, w, h), 2.0)
        } else {
            match o.pos {
                1 => rect(2.0, -20.0, w - 4.0, h + 18.0),
                2 => rect(-20.0, 2.0, w + 18.0, h - 4.0),
                3 => rect(2.0, 2.0, w + 18.0, h - 4.0),
                _ => rect(2.0, 2.0, w - 4.0, h + 18.0),
            }
        };
        let rad = 22.0f32.min(((body.bottom - body.top).min(body.right - body.left)) / 2.0);
        g.fill_rr(body, rad, rgba(bg, o.alpha));
        g.fill_rr_grad(body, rad, rgba([1.0; 3], 0.10), rgba([1.0; 3], 0.02));
        g.stroke_rr(inset(body, 0.5), rad, rgba([1.0; 3], 0.22), 1.0);
        let cell = self.cell;
        let mut pos = 10.0f32;
        let slot = |p: f32| if vert { rect((w - cell) / 2.0, p, cell, cell) } else { rect(p, (h - cell) / 2.0, cell, cell) };
        let sr = slot(pos);
        let sh = self.hv.get("__start").copied().unwrap_or(0.0);
        if self.bub_a > 0.0 {
            let br = if vert { rect(sr.left, self.bub_pos, cell, cell) } else { rect(self.bub_pos, sr.top, cell, cell) };
            g.fill_rr(inset(br, 3.0), 14.0, rgba(text, 0.11 * self.bub_a));
        }
        {
            let (cx, cy) = ((sr.left + sr.right) / 2.0, (sr.top + sr.bottom) / 2.0);
            let q = (cell * 0.17).min(8.5) + 1.0 * sh;
            let gp = 1.6;
            for (dx, dy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let x = if dx < 0.0 { cx - gp / 2.0 - q } else { cx + gp / 2.0 };
                let y = if dy < 0.0 { cy - gp / 2.0 - q } else { cy + gp / 2.0 };
                g.fill_rr_grad(rect(x, y, q, q), 2.0, rgba(mix_white(o.accent, 0.25), 1.0), rgba(o.accent, 1.0));
            }
        }
        self.start_r = sr;
        if !self.items.is_empty() {
            pos += cell + 8.0;
            g.line(
                if vert { 14.0 } else { pos - 4.0 },
                if vert { pos - 4.0 } else { 14.0 },
                if vert { w - 14.0 } else { pos - 4.0 },
                if vert { pos - 4.0 } else { h - 14.0 },
                rgba(text, 0.1),
                1.0,
            );
        }
        let drag_to = self.dragging.and(self.mouse).map(|m| ((if vert { m.1 } else { m.0 }) - pos) / cell);
        let icon_pad = (cell * 0.18).min(9.0);
        for (i, it) in self.items.iter().enumerate() {
            let r = slot(pos + i as f32 * cell);
            let hv = self.hv.get(&it.key).copied().unwrap_or(0.0);
            if self.dragging == Some(i) {
                continue;
            }
            if it.active {
                g.fill_rr(inset(r, 3.0), 14.0, rgba(text, 0.10));
            } else if it.flash {
                g.fill_rr(inset(r, 3.0), 14.0, rgba(AMBER, 0.24));
            }
            let lift = 3.0 * hv;
            let (lx, ly) = match o.pos {
                1 => (0.0, lift),
                2 => (lift, 0.0),
                3 => (-lift, 0.0),
                _ => (0.0, -lift),
            };
            let ir0 = inset(r, icon_pad - 2.5 * hv);
            let ir = rect(ir0.left + lx, ir0.top + ly, ir0.right - ir0.left, ir0.bottom - ir0.top);
            match self.icons.get(&it.key).and_then(|b| b.clone()) {
                Some(b) => g.image_rr(&b, ir, 6.0),
                None => {
                    g.fill_rr(ir, 9.0, rgba(o.accent, 0.8));
                    let l: String = it.name.chars().take(1).collect::<String>().to_uppercase();
                    g.text(&l, ir, 15.0, 700, rgba([1.0; 3], 1.0), Align::Center);
                }
            }
            if !it.wins.is_empty() {
                let wdt = if it.active || it.flash { 14.0 } else { 6.0 };
                let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                let ind = match o.pos {
                    1 => rect(cx - wdt / 2.0, r.top + 1.0, wdt, 3.0),
                    2 => rect(r.left + 1.0, cy - wdt / 2.0, 3.0, wdt),
                    3 => rect(r.right - 4.0, cy - wdt / 2.0, 3.0, wdt),
                    _ => rect(cx - wdt / 2.0, r.bottom - 4.0, wdt, 3.0),
                };
                let (c, a) = match (it.active, it.flash) {
                    (true, _) => (o.accent, 1.0),
                    (_, true) => (AMBER, 1.0),
                    _ => (text, 0.5),
                };
                g.fill_rr(ind, 1.5, rgba(c, a));
            }
            if it.hung {
                let (bx, by) = (r.right - 12.0, r.bottom - 14.0);
                g.circle(bx, by, 7.5, rgba(AMBER, 1.0));
                g.text_raw("!", rect(bx - 7.0, by - 8.0, 14.0, 16.0), 10.5, 800, rgba([0.1; 3], 1.0), Align::Center);
            }
            if it.badge > 0 {
                let (bx, by) = (r.right - 12.0, r.top + 10.0);
                g.circle(bx, by, 7.5, rgba([0.92, 0.25, 0.3], 1.0));
                g.text(&it.badge.min(9).to_string(), rect(bx - 7.0, by - 8.0, 14.0, 16.0), 9.5, 700, rgba([1.0; 3], 1.0), Align::Center);
            }
            hits.push((r, i));
        }
        if let (Some(di), Some(t)) = (self.dragging, drag_to) {
            let t = t.clamp(0.0, self.items.len() as f32 - 1.0);
            let r = slot(pos + t * cell);
            g.fill_rr(inset(r, 3.0), 12.0, rgba(o.accent, 0.25));
            if let Some(b) = self.icons.get(&self.items[di].key).and_then(|b| b.clone()) {
                g.image_rr(&b, inset(r, 8.0), 6.0);
            }
        }
        pos += self.items.len() as f32 * cell + 8.0;
        if false {
            let now = chrono::Local::now();
            let cr = if vert { rect(4.0, pos, w - 8.0, 84.0) } else { rect(pos, 4.0, 88.0, h - 8.0) };
            self.clock_r = cr;
            let q = self.shared.quick.lock().unwrap().clone();
            let bat = crate::platform::battery();
            let mut st = String::new();
            if q.wifi == Some(true) {
                st.push('\u{E701}');
            }
            st.push(' ');
            st.push('\u{E767}');
            if let Some((p, ch)) = bat {
                st.push_str(&format!("  {}{}", crate::i18n::tr(&format!("%{p}")), if ch { "⚡" } else { "" }));
            }
            let (tr, dr, sr2) = if vert {
                (rect(cr.left, cr.top + 2.0, cr.right - cr.left, 20.0), rect(cr.left, cr.top + 22.0, cr.right - cr.left, 16.0), rect(cr.left, cr.top + 42.0, cr.right - cr.left, 18.0))
            } else {
                (rect(cr.left, cr.top + 6.0, 88.0, 20.0), rect(cr.left, cr.top + 26.0, 88.0, 14.0), rect(cr.left, cr.top + 40.0, 88.0, 14.0))
            };
            g.text(&now.format("%H:%M").to_string(), tr, 13.5, 650, rgba(text, 0.95), Align::Center);
            g.text(&now.format("%d.%m.%Y").to_string(), dr, 9.5, 500, rgba(text, 0.55), Align::Center);
            g.symbol(&st, sr2, 9.5, rgba(text, 0.55));
        }
        let _ = g.end();
        self.hits = hits;
    }

    fn item_at(&self, p: (f32, f32)) -> Option<usize> {
        self.hits.iter().find(|(r, _)| crate::gfx::contains(*r, p)).map(|(_, i)| *i)
    }

    fn click_item(&mut self, i: usize) {
        let Some(it) = self.items.get(i).cloned() else { return };
        let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
        // Windows görev çubuğundaki gibi: Shift yeni pencere, Ctrl+Shift yönetici olarak.
        if down(VK_SHIFT) {
            launch_as(&it.path, None, if down(VK_CONTROL) { w!("runas") } else { w!("open") });
            return;
        }
        if it.wins.is_empty() {
            launch(&it.path, None);
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if let Some(pos) = it.wins.iter().position(|w| *w == fg) {
            if it.wins.len() == 1 {
                unsafe {
                    let _ = ShowWindow(fg, SW_MINIMIZE);
                }
            } else {
                activate(it.wins[(pos + 1) % it.wins.len()]);
            }
        } else {
            activate(it.wins[0]);
        }
    }

    fn follow_mouse(&mut self) {
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        let want = if self.o.follow { (p.x, p.y) } else { (0, 0) };
        let moved = unsafe { MonitorFromPoint(POINT { x: want.0, y: want.1 }, MONITOR_DEFAULTTOPRIMARY) } != home_monitor();
        if moved && self.dragging.is_none() && !self.menu {
            *HOME.lock().unwrap() = want;
            self.close_thumb();
            self.layout();
            self.draw();
            crate::dockpop::relocate();
        }
    }

    /// Simge üstünde tekerlek: yalnız o uygulamanın sesi.
    fn wheel(&mut self, delta: i32) {
        let Some(it) = self.mouse.and_then(|m| self.item_at(m)).and_then(|i| self.items.get(i)) else { return };
        let stem = std::path::Path::new(&it.path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let Some(s) = crate::audio::sessions().into_iter().find(|s| s.key == stem) else { return };
        let v = (s.vol + delta as f32 / 120.0 * 0.05).clamp(0.0, 1.0);
        crate::audio::set_app_volume(&s.key, v);
        self.shared.events.lock().unwrap().push(crate::AppEvent::Flash(format!("{} · %{:.0}", it.name, v * 100.0), if v == 0.0 { '\u{E74F}' } else { '\u{E767}' }));
        crate::notify();
    }

    fn save_pins(&self) {
        *PINS.lock().unwrap() = self.items.iter().filter(|i| i.pinned).map(|i| i.path.clone()).collect();
        post_main(WM_APP_DOCKSAVE, 0);
    }

    fn open_thumb(&mut self, i: usize) {
        if self.thumb.as_ref().map(|t| t.item) == Some(i) {
            return;
        }
        self.close_thumb();
        let Some(it) = self.items.get(i).cloned() else { return };
        if it.wins.is_empty() {
            return;
        }
        let wins: Vec<HWND> = it.wins.iter().take(4).copied().collect();
        let s = self.scale;
        let (tw, th) = ((220.0 * s) as i32, (150.0 * s) as i32);
        let pad = (10.0 * s) as i32;
        let head = (22.0 * s) as i32;
        let w = wins.len() as i32 * (tw + pad) + pad;
        let h = th + head + pad * 2;
        let Some((cell, _)) = self.hits.iter().find(|(_, j)| *j == i).copied() else { return };
        let r = self.rect_px;
        let (cx, cy) = (r.left + ((cell.left + cell.right) / 2.0 * s) as i32, r.top + ((cell.top + cell.bottom) / 2.0 * s) as i32);
        let (x, y) = match self.o.pos {
            1 => (cx - w / 2, r.bottom + pad),
            2 => (r.right + pad, cy - h / 2),
            3 => (r.left - w - pad, cy - h / 2),
            _ => (cx - w / 2, r.top - h - pad),
        };
        unsafe {
            let hinst: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(Into::into).unwrap_or_default();
            let Ok(pop) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("AdaDockThumb"), w!(""), WS_POPUP, x, y, w, h, None, None, hinst, None) else { return };
            let pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(pop, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
            let dark = BOOL(1);
            let _ = DwmSetWindowAttribute(pop, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
            let mut cards = Vec::new();
            let xsz = (22.0 * s).round().max(18.0) as i32;
            for (k, src) in wins.iter().enumerate() {
                let Ok(id) = DwmRegisterThumbnail(pop, *src) else { continue };
                let sz = DwmQueryThumbnailSourceSize(id).unwrap_or_default();
                let (sw, sh) = (sz.cx.max(1) as f32, sz.cy.max(1) as f32);
                let k2 = (tw as f32 / sw).min(th as f32 / sh);
                let (dw, dh) = ((sw * k2) as i32, (sh * k2) as i32);
                let bx = pad + k as i32 * (tw + pad);
                let dst = RECT { left: bx + (tw - dw) / 2, top: head + pad + (th - dh) / 2, right: bx + (tw - dw) / 2 + dw, bottom: head + pad + (th - dh) / 2 + dh };
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                    rcDestination: dst,
                    opacity: 255,
                    fVisible: TRUE,
                    fSourceClientAreaOnly: FALSE,
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(id, &props);
                let close = RECT { left: bx + tw - xsz, top: pad / 2, right: bx + tw, bottom: pad / 2 + xsz };
                cards.push(ThumbCard { id, win: *src, card: RECT { left: bx, top: 0, right: bx + tw, bottom: h }, close, title: title(*src) });
            }
            self.thumb = Some(Thumb { hwnd: pop, item: i, scale: s, hover_card: None, hover_close: None, away: None, cards });
            let _ = ShowWindow(pop, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(pop, None, false);
        }
    }

    fn close_thumb(&mut self) {
        if let Some(t) = self.thumb.take() {
            unsafe {
                for c in t.cards {
                    let _ = DwmUnregisterThumbnail(c.id);
                }
                let _ = DestroyWindow(t.hwnd);
            }
        }
    }

    fn cursor_in_thumb(&self) -> bool {
        let Some(t) = &self.thumb else { return false };
        unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let mut r = RECT::default();
            let _ = GetWindowRect(t.hwnd, &mut r);
            p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
        }
    }

    fn pt(&self, lp: LPARAM) -> (f32, f32) {
        ((lp.0 & 0xffff) as i16 as f32 / self.scale, ((lp.0 >> 16) & 0xffff) as i16 as f32 / self.scale)
    }

    /// Pencere olayları; dock böylece bir sonraki taramayı beklemeden güncellenir.
    fn shell_event(&mut self, code: usize, win: isize) {
        const CREATED: usize = 1;
        const DESTROYED: usize = 2;
        const ACTIVATED: usize = 4;
        const RUDE_ACTIVATED: usize = 0x8004;
        const FLASH: usize = 0x8006;
        match code {
            FLASH if unsafe { GetForegroundWindow() }.0 as isize != win => {
                self.flash.insert(win);
            }
            DESTROYED | ACTIVATED | RUDE_ACTIVATED => {
                self.flash.remove(&win);
            }
            CREATED => {}
            _ => return,
        }
        if !self.asleep {
            self.refresh();
        }
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if msg == shell_msg() {
            self.shell_event(wp.0, lp.0);
            return Some(LRESULT(0));
        }
        match msg {
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                let p = self.pt(lp);
                self.mouse = Some(p);
                crate::dockpop::request_anim();
                if !self.tracking {
                    self.tracking = true;
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                if let Some((x, y, Some(i))) = self.down {
                    if self.dragging.is_none() && ((p.0 - x).abs() + (p.1 - y).abs()) > 8.0 && self.items.get(i).map(|x| x.pinned).unwrap_or(false) {
                        self.dragging = Some(i);
                        self.close_thumb();
                    }
                }
                let hi = self.item_at(p);
                if hi != self.hover_item {
                    self.hover_item = hi;
                    unsafe {
                        if self.thumb.is_some() {
                            match hi {
                                Some(i) if self.items.get(i).map(|x| !x.wins.is_empty()).unwrap_or(false) => self.open_thumb(i),
                                _ => {
                                    let _ = SetTimer(self.hwnd, T_THUMB, 60, None);
                                }
                            }
                        } else if hi.is_some() && self.dragging.is_none() {
                            let _ = SetTimer(self.hwnd, T_THUMB, 300, None);
                        }
                    }
                }
                self.dirty = true;
                if !self.want_shown {
                    self.decide_shown();
                }
            }
            WM_MOUSELEAVE => {
                self.clear_mouse();
                self.leave_thumb();
            }
            WM_MOUSEWHEEL if self.o.wheel => self.wheel(((wp.0 >> 16) & 0xffff) as i16 as i32),
            WM_MBUTTONUP => {
                if let Some(it) = self.item_at(self.pt(lp)).and_then(|i| self.items.get(i)) {
                    launch(&it.path, None);
                }
            }
            WM_CAPTURECHANGED => {
                self.down = None;
                self.dragging = None;
                self.dirty = true;
                crate::dockpop::request_anim();
            }
            WM_LBUTTONDOWN => {
                let p = self.pt(lp);
                self.down = Some((p.0, p.1, self.item_at(p)));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let p = self.pt(lp);
                let down = self.down.take();
                if let Some(di) = self.dragging.take() {
                    let first = self.hits.first().map(|h| if self.vertical() { h.0.top } else { h.0.left }).unwrap_or(0.0);
                    let at = (((if self.vertical() { p.1 } else { p.0 }) - first) / self.cell).floor().max(0.0) as usize;
                    let pinned_n = self.items.iter().filter(|x| x.pinned).count();
                    let to = at.min(pinned_n.saturating_sub(1));
                    let it = self.items.remove(di);
                    self.items.insert(to.min(self.items.len()), it);
                    self.save_pins();
                    self.refresh();
                    return Some(LRESULT(0));
                }
                self.close_thumb();
                if crate::gfx::contains(self.start_r, p) {
                    let s = self.scale;
                    let r = self.rect_px;
                    let a = RECT {
                        left: r.left + (self.start_r.left * s) as i32,
                        top: r.top,
                        right: r.left + (self.start_r.right * s) as i32,
                        bottom: r.bottom,
                    };
                    crate::dockpop::toggle(crate::dockpop::Kind::Start, a);
                } else if let (Some(i), Some((_, _, Some(j)))) = (self.item_at(p), down) {
                    if i == j {
                        crate::dockpop::hide();
                        self.click_item(i);
                    }
                }
                self.refresh();
            }
            WM_TIMER => match wp.0 {
                T_POLL => {
                    let (mon, _) = self.monitor();
                    let fs = crate::platform::fullscreen_app(self.hwnd, mon)
                        && unsafe {
                            let fg = GetForegroundWindow();
                            let caption = (GetWindowLongW(fg, GWL_STYLE) as u32) & WS_CAPTION.0 == WS_CAPTION.0;
                            !IsZoomed(fg).as_bool() || !caption
                        };
                    if fs != self.asleep {
                        self.asleep = fs;
                        crate::dockpop::set_asleep(fs);
                        unsafe {
                            let _ = ShowWindow(self.hwnd, if fs { SW_HIDE } else { SW_SHOWNOACTIVATE });
                        }
                        if fs {
                            self.close_thumb();
                            crate::dockpop::hide();
                        } else {
                            self.dirty = true;
                            crate::dockpop::request_anim();
                        }
                    }
                    if self.asleep {
                        return Some(LRESULT(0));
                    }
                    if self.o.hide_taskbar {
                        for h in taskbars() {
                            unsafe {
                                if IsWindowVisible(h).as_bool() {
                                    let _ = ShowWindow(h, SW_HIDE);
                                }
                            }
                        }
                    }
                    self.follow_mouse();
                    self.sync_mouse();
                    self.decide_shown();
                    self.refresh();
                }
                T_ANIM => {
                if self.want_shown {
                    unsafe {
                        let _ = KillTimer(self.hwnd, T_ANIM);
                    }
                } else {
                    self.decide_shown();
                }
            }
            T_SOON => {
                    unsafe {
                        let _ = KillTimer(self.hwnd, T_SOON);
                    }
                    if !self.asleep {
                        self.refresh();
                    }
                }
            T_THUMB => {
                    unsafe {
                        let _ = KillTimer(self.hwnd, T_THUMB);
                    }
                    if self.cursor_in_thumb() {
                        return Some(LRESULT(0));
                    }
                    if !self.cursor_inside() {
                        self.leave_thumb();
                        return Some(LRESULT(0));
                    }
                    match self.hover_item {
                        Some(i) if self.dragging.is_none() && self.items.get(i).map(|x| !x.wins.is_empty()).unwrap_or(false) => self.open_thumb(i),
                        _ => self.close_thumb(),
                    }
                }
                _ => {}
            },
            crate::dnd::WM_APP_DROP => {
                let (x, y) = crate::dnd::unpack(lp);
                let files = std::mem::take(&mut *crate::dnd::DROPPED.lock().unwrap());
                let p = ((x - self.rect_px.left) as f32 / self.scale, (y - self.rect_px.top) as f32 / self.scale);
                if let Some(i) = self.item_at(p) {
                    let args: Vec<String> = files.iter().map(|f| format!("\"{f}\"")).collect();
                    let path = self.items[i].path.clone();
                    launch(&path, Some(&args.join(" ")));
                } else {
                    let mut pins = PINS.lock().unwrap().clone();
                    for f in files.iter().filter(|f| f.to_lowercase().ends_with(".exe") || f.to_lowercase().ends_with(".lnk")) {
                        if !pins.iter().any(|p| p.eq_ignore_ascii_case(f)) {
                            pins.push(f.clone());
                        }
                    }
                    *PINS.lock().unwrap() = pins;
                    post_main(WM_APP_DOCKSAVE, 0);
                    self.refresh();
                }
            }
            crate::dnd::WM_APP_DRAG => {}
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => {
                self.layout();
                self.draw();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
