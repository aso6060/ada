use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static ENABLED: AtomicBool = AtomicBool::new(false);

const WM_MQ_DOWN: u32 = WM_APP + 70;
const WM_MQ_MOVE: u32 = WM_APP + 71;
const WM_MQ_UP: u32 = WM_APP + 72;
const WM_MQ_CANCEL: u32 = WM_APP + 73;

static WND: AtomicIsize = AtomicIsize::new(0);
static CUR: AtomicU64 = AtomicU64::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);
static DOWN: AtomicBool = AtomicBool::new(false);
static THREAD: std::sync::Once = std::sync::Once::new();

fn pack(p: POINT) -> u64 {
    ((p.x as u32 as u64) << 32) | p.y as u32 as u64
}
fn unpack(v: u64) -> POINT {
    POINT { x: (v >> 32) as u32 as i32, y: v as u32 as i32 }
}

thread_local! {
    static START: Cell<Option<POINT>> = const { Cell::new(None) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static BUF: Cell<(HDC, HBITMAP, *mut u32, i32, i32)> = const { Cell::new((HDC(std::ptr::null_mut()), HBITMAP(std::ptr::null_mut()), std::ptr::null_mut(), 0, 0)) };
    static PLACED: Cell<bool> = const { Cell::new(false) };
}

pub fn set_enabled(on: bool) {
    let was = ENABLED.swap(on, Ordering::Relaxed);
    if on {
        THREAD.call_once(|| {
            std::thread::spawn(|| unsafe { run() });
        });
    } else if was {
        post(WM_MQ_CANCEL, 0);
    }
}

fn post(msg: u32, v: u64) {
    let w = WND.load(Ordering::Relaxed);
    if w != 0 {
        unsafe {
            let _ = PostMessageW(HWND(w as *mut _), msg, WPARAM(v as usize), LPARAM(0));
        }
    }
}

pub fn on_mouse(msg: u32, pt: POINT) {
    match msg {
        WM_LBUTTONDOWN => {
            DOWN.store(true, Ordering::Relaxed);
            post(WM_MQ_DOWN, pack(pt));
        }
        WM_MOUSEMOVE if DOWN.load(Ordering::Relaxed) => {
            CUR.store(pack(pt), Ordering::Relaxed);
            if !PENDING.swap(true, Ordering::AcqRel) {
                post(WM_MQ_MOVE, 0);
            }
        }
        WM_LBUTTONUP => {
            DOWN.store(false, Ordering::Relaxed);
            post(WM_MQ_UP, pack(pt));
        }
        _ => {}
    }
}

unsafe fn tell_fences(phase: usize, a: POINT, b: POINT) {
    *crate::fences::MARQUEE_RECT.lock().unwrap() = RECT { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x), bottom: a.y.max(b.y) };
    if let Some(h) = crate::fences::msg_hwnd() {
        let _ = PostMessageW(h, crate::fences::WM_FENCE_MARQUEE, WPARAM(phase), LPARAM(0));
    }
}

unsafe fn on_desktop(pt: POINT) -> bool {
    let h = WindowFromPoint(pt);
    if h.0.is_null() {
        return false;
    }
    let mut buf = [0u16; 64];
    let n = GetClassNameW(h, &mut buf) as usize;
    matches!(String::from_utf16_lossy(&buf[..n]).as_str(), "Progman" | "WorkerW" | "SHELLDLL_DefView" | "SysListView32")
}

unsafe fn run() {
    let hinst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
    let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: w!("AdaMarquee"), ..Default::default() };
    RegisterClassW(&wc);
    let owner = FindWindowW(w!("Progman"), None).unwrap_or_default();
    let Ok(h) = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("AdaMarquee"),
        w!(""),
        WS_POPUP,
        0,
        0,
        1,
        1,
        owner,
        None,
        hinst,
        None,
    ) else {
        return;
    };
    WND.store(h.0 as isize, Ordering::Relaxed);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        DispatchMessageW(&msg);
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MQ_DOWN => {
            let pt = unpack(wp.0 as u64);
            let desk = ENABLED.load(Ordering::Relaxed) && on_desktop(pt);
            START.set(if desk { Some(pt) } else { None });
            ACTIVE.set(false);
            if desk {
                tell_fences(2, pt, pt);
            }
        }
        WM_MQ_MOVE => {
            PENDING.store(false, Ordering::Release);
            let Some(s) = START.get() else { return LRESULT(0) };
            let pt = unpack(CUR.load(Ordering::Relaxed));
            if !ACTIVE.get() {
                if (pt.x - s.x).abs() < 4 && (pt.y - s.y).abs() < 4 {
                    return LRESULT(0);
                }
                ACTIVE.set(true);
            }
            draw(h, s, pt);
            tell_fences(0, s, pt);
        }
        WM_MQ_UP => {
            if ACTIVE.get() {
                if let Some(s) = START.get() {
                    tell_fences(1, s, unpack(wp.0 as u64));
                }
            }
            finish(h);
        }
        WM_MQ_CANCEL => finish(h),
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(0)
}

unsafe fn finish(h: HWND) {
    START.set(None);
    PLACED.set(false);
    if ACTIVE.replace(false) {
        let _ = ShowWindow(h, SW_HIDE);
    }
    let (dc, bmp, ..) = BUF.get();
    if !dc.0.is_null() {
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bmp);
    }
    BUF.set((HDC(std::ptr::null_mut()), HBITMAP(std::ptr::null_mut()), std::ptr::null_mut(), 0, 0));
}

unsafe fn surface(w: i32, h: i32) -> Option<(HDC, *mut u32, i32)> {
    let (dc, bmp, bits, cw, ch) = BUF.get();
    if !dc.0.is_null() && cw >= w && ch >= h {
        return Some((dc, bits, cw));
    }
    if !dc.0.is_null() {
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bmp);
    }
    let (nw, nh) = ((w + 256).max(cw), (h + 256).max(ch));
    let sdc = GetDC(None);
    let mdc = CreateCompatibleDC(sdc);
    ReleaseDC(None, sdc);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: nw, biHeight: -nh, biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let mut p = std::ptr::null_mut();
    let Ok(b) = CreateDIBSection(mdc, &bi, DIB_RGB_COLORS, &mut p, None, 0) else {
        let _ = DeleteDC(mdc);
        BUF.set((HDC(std::ptr::null_mut()), HBITMAP(std::ptr::null_mut()), std::ptr::null_mut(), 0, 0));
        return None;
    };
    SelectObject(mdc, b);
    BUF.set((mdc, b, p as *mut u32, nw, nh));
    Some((mdc, p as *mut u32, nw))
}

unsafe fn draw(h: HWND, a: POINT, b: POINT) {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (w, ht) = ((a.x - b.x).abs().max(1), (a.y - b.y).abs().max(1));
    let Some((mdc, bits, stride)) = surface(w, ht) else { return };
    let c = GetSysColor(COLOR_HIGHLIGHT);
    let (r, g, bl) = (c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff);
    let pm = |al: u32| (al << 24) | ((r * al / 255) << 16) | ((g * al / 255) << 8) | (bl * al / 255);
    let (fill, edge) = (pm(0x48), pm(0xff));
    for yy in 0..ht {
        let row = std::slice::from_raw_parts_mut(bits.add((yy * stride) as usize), w as usize);
        if yy == 0 || yy == ht - 1 {
            row.fill(edge);
        } else {
            row.fill(fill);
            row[0] = edge;
            row[w as usize - 1] = edge;
        }
    }
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
    let pos = POINT { x, y };
    let size = SIZE { cx: w, cy: ht };
    let src = POINT { x: 0, y: 0 };
    let _ = UpdateLayeredWindow(h, None, Some(&pos), Some(&size), mdc, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
    if !PLACED.replace(true) {
        let anchor = FindWindowW(w!("AdaFence"), None).ok().or_else(|| FindWindowW(w!("Progman"), None).ok());
        let after = anchor.map(|f| GetWindow(f, GW_HWNDPREV).unwrap_or_default()).filter(|p| !p.0.is_null() && *p != h);
        let _ = SetWindowPos(h, after.unwrap_or(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}
