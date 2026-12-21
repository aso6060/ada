use std::cell::RefCell;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_SNIP: u32 = WM_APP + 3;

pub struct Shot {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

pub fn grab(r: RECT) -> Option<Shot> {
    let (w, h) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
    unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(sdc);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(mdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mdc);
            ReleaseDC(None, sdc);
            return None;
        };
        let old = SelectObject(mdc, bmp);
        if BitBlt(mdc, 0, 0, w, h, sdc, r.left, r.top, SRCCOPY | CAPTUREBLT).is_err() {
            let _ = BitBlt(mdc, 0, 0, w, h, sdc, r.left, r.top, SRCCOPY);
        }
        let _ = GdiFlush();
        let n = (w * h * 4) as usize;
        let mut px = std::slice::from_raw_parts(bits as *const u8, n).to_vec();
        for p in px.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        SelectObject(mdc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        Some(Shot { w: w as u32, h: h as u32, px })
    }
}

pub fn crop(s: &Shot, x: i32, y: i32, w: i32, h: i32) -> Shot {
    let x = x.clamp(0, s.w as i32 - 1) as usize;
    let y = y.clamp(0, s.h as i32 - 1) as usize;
    let w = (w as usize).min(s.w as usize - x).max(1);
    let h = (h as usize).min(s.h as usize - y).max(1);
    let mut px = Vec::with_capacity(w * h * 4);
    for row in y..y + h {
        let o = (row * s.w as usize + x) * 4;
        px.extend_from_slice(&s.px[o..o + w * 4]);
    }
    Shot { w: w as u32, h: h as u32, px }
}

pub fn shots_dir() -> PathBuf {
    let base = crate::search::known(&windows::Win32::UI::Shell::FOLDERID_Pictures).unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("Ada");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn save(s: &Shot) -> Option<String> {
    crate::clip::set_image(s.w, s.h, &s.px);
    let name = chrono::Local::now().format("%Y-%m-%d %H.%M.%S.png");
    let name = format!("{} {name}", crate::i18n::tr("Ekran görüntüsü"));
    let path = shots_dir().join(&name).to_string_lossy().to_string();
    if crate::img::save_png(&path, s.w, s.h, &s.px) {
        return Some(path);
    }
    let fb_dir = crate::config::data_dir().join("EkranGoruntuleri");
    let _ = std::fs::create_dir_all(&fb_dir);
    let fb = fb_dir.join(name).to_string_lossy().to_string();
    if crate::img::save_png(&fb, s.w, s.h, &s.px) {
        Some(fb)
    } else {
        None
    }
}

pub fn virtual_rect() -> Option<RECT> {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        (w > 0 && h > 0).then_some(RECT { left: x, top: y, right: x + w, bottom: y + h })
    }
}

pub fn active() -> bool {
    SNIP.with(|s| s.borrow().is_some())
}

pub fn recent(n: usize) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(shots_dir()) else { return vec![] };
    let mut v: Vec<(std::time::SystemTime, String)> = rd
        .flatten()
        .filter(|e| e.path().extension().map(|x| x.eq_ignore_ascii_case("png")).unwrap_or(false))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path().to_string_lossy().to_string())))
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.0));
    v.into_iter().take(n).map(|x| x.1).collect()
}

pub fn monitor_of(pt: POINT) -> RECT {
    crate::platform::monitor_rect_at(pt.x, pt.y)
}

pub fn window_rect(h: HWND) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_err() {
            GetWindowRect(h, &mut r).ok()?;
        }
        Some(r)
    }
}

struct Snip {
    hwnd: HWND,
    owner: HWND,
    shot: Shot,
    bright: HBITMAP,
    dim: HBITMAP,
    start: Option<POINT>,
    cur: POINT,
    pick: bool,
}

thread_local! {
    static SNIP: RefCell<Option<Snip>> = const { RefCell::new(None) };
    static RESULT: RefCell<Option<Shot>> = const { RefCell::new(None) };
    static COLOR: RefCell<Option<[u8; 3]>> = const { RefCell::new(None) };
}

pub fn take_color() -> Option<[u8; 3]> {
    COLOR.with(|r| r.borrow_mut().take())
}

pub fn start_pick(owner: HWND, mon: RECT, shot: Shot) {
    start_layer(owner, mon, shot, true);
}

pub fn take_result() -> Option<Shot> {
    RESULT.with(|r| r.borrow_mut().take())
}

unsafe fn make_hbitmap(w: u32, h: u32, px: &[u8]) -> HBITMAP {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    match CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
        Ok(b) => {
            std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
            b
        }
        Err(_) => HBITMAP::default(),
    }
}

pub fn start_area(owner: HWND, mon: RECT, shot: Shot) {
    start_layer(owner, mon, shot, false);
}

fn start_layer(owner: HWND, mon: RECT, shot: Shot, pick: bool) {
    if active() {
        finish(false);
    }
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default();
        let class = w!("AdaSnip");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(snip_proc),
            hInstance: hinst,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let dimpx: Vec<u8> = shot.px.iter().enumerate().map(|(i, b)| if i % 4 == 3 { 255 } else { (*b as u16 * 115 / 255) as u8 }).collect();
        let bright = make_hbitmap(shot.w, shot.h, &shot.px);
        let dim = make_hbitmap(shot.w, shot.h, &dimpx);
        let w = mon.right - mon.left;
        let h = mon.bottom - mon.top;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("Alan seç"),
            WS_POPUP,
            mon.left,
            mon.top,
            w,
            h,
            None,
            None,
            hinst,
            None,
        ) else {
            let _ = DeleteObject(bright);
            let _ = DeleteObject(dim);
            let _ = PostMessageW(owner, WM_APP_SNIP, WPARAM(pick as usize), LPARAM(0));
            return;
        };
        let mut cpt = POINT::default();
        let _ = GetCursorPos(&mut cpt);
        let cur = POINT { x: (cpt.x - mon.left).clamp(0, w - 1), y: (cpt.y - mon.top).clamp(0, h - 1) };
        SNIP.with(|s| *s.borrow_mut() = Some(Snip { hwnd, owner, shot, bright, dim, start: None, cur, pick }));
        let fg = GetForegroundWindow();
        let me = windows::Win32::System::Threading::GetCurrentThreadId();
        let ft = GetWindowThreadProcessId(fg, None);
        let att = ft != 0 && ft != me && windows::Win32::System::Threading::AttachThreadInput(me, ft, true).as_bool();
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, mon.left, mon.top, w, h, SWP_SHOWWINDOW);
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        if att {
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, ft, false);
        }
        let _ = UpdateWindow(hwnd);
    }
}

fn finish(ok: bool) {
    let snip = SNIP.with(|s| s.borrow_mut().take());
    if let Some(s) = snip {
        unsafe {
            if ok && s.pick {
                let (x, y) = (s.cur.x.clamp(0, s.shot.w as i32 - 1) as usize, s.cur.y.clamp(0, s.shot.h as i32 - 1) as usize);
                let i = (y * s.shot.w as usize + x) * 4;
                COLOR.with(|c| *c.borrow_mut() = Some([s.shot.px[i + 2], s.shot.px[i + 1], s.shot.px[i]]));
            } else if ok {
                if let Some(p0) = s.start {
                    let (x0, y0) = (p0.x.min(s.cur.x), p0.y.min(s.cur.y));
                    let (w, h) = ((p0.x - s.cur.x).abs(), (p0.y - s.cur.y).abs());
                    if w > 3 && h > 3 {
                        RESULT.with(|r| *r.borrow_mut() = Some(crop(&s.shot, x0, y0, w, h)));
                    }
                }
            }
            let _ = DeleteObject(s.bright);
            let _ = DeleteObject(s.dim);
            let _ = DestroyWindow(s.hwnd);
            let _ = PostMessageW(s.owner, WM_APP_SNIP, WPARAM(s.pick as usize), LPARAM(0));
        }
    }
}

extern "system" fn snip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let pt = || POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
        match msg {
            WM_LBUTTONDOWN if SNIP.with(|s| s.borrow().as_ref().map(|s| s.pick).unwrap_or(false)) => LRESULT(0),
            WM_LBUTTONDOWN => {
                let p = pt();
                SNIP.with(|s| {
                    if let Some(s) = s.borrow_mut().as_mut() {
                        s.start = Some(p);
                        s.cur = p;
                    }
                });
                SetCapture(hwnd);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let p = pt();
                SNIP.with(|s| {
                    if let Some(s) = s.borrow_mut().as_mut() {
                        s.cur = p;
                    }
                });
                let _ = InvalidateRect(hwnd, None, false);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let p = pt();
                SNIP.with(|s| {
                    if let Some(s) = s.borrow_mut().as_mut() {
                        s.cur = p;
                    }
                });
                finish(true);
                LRESULT(0)
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_CANCELMODE => {
                let _ = ReleaseCapture();
                finish(false);
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => {
                finish(false);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                SNIP.with(|s| {
                    if let Some(s) = s.borrow().as_ref() {
                        paint(hdc, s);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

unsafe fn paint(hdc: HDC, s: &Snip) {
    let (w, h) = (s.shot.w as i32, s.shot.h as i32);
    let mem = CreateCompatibleDC(hdc);
    let buf = CreateCompatibleBitmap(hdc, w, h);
    let oldb = SelectObject(mem, buf);
    let src = CreateCompatibleDC(hdc);
    let olds = SelectObject(src, if s.pick { s.bright } else { s.dim });
    let _ = BitBlt(mem, 0, 0, w, h, src, 0, 0, SRCCOPY);
    if s.pick {
        let z = 150;
        let (cx, cy) = (s.cur.x, s.cur.y);
        let mut lx = cx + 24;
        let mut ly = cy + 24;
        if lx + z + 4 > w {
            lx = cx - 24 - z;
        }
        if ly + z + 30 > h {
            ly = cy - 24 - z - 26;
        }
        let border = CreateSolidBrush(COLORREF(0x00FFFFFF));
        let _ = FillRect(mem, &RECT { left: lx - 2, top: ly - 2, right: lx + z + 2, bottom: ly + z + 2 }, border);
        let _ = DeleteObject(border);
        let _ = SetStretchBltMode(mem, COLORONCOLOR);
        let _ = StretchBlt(mem, lx, ly, z, z, src, cx - 7, cy - 7, 15, 15, SRCCOPY);
        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00000000));
        let oldp = SelectObject(mem, pen);
        let oldbr = SelectObject(mem, GetStockObject(NULL_BRUSH));
        let _ = Rectangle(mem, lx + 70, ly + 70, lx + 81, ly + 81);
        SelectObject(mem, oldp);
        SelectObject(mem, oldbr);
        let _ = DeleteObject(pen);
        let (x, y) = (cx.clamp(0, w - 1) as usize, cy.clamp(0, h - 1) as usize);
        let i = (y * s.shot.w as usize + x) * 4;
        let (r, g, b) = (s.shot.px[i + 2], s.shot.px[i + 1], s.shot.px[i]);
        let sw = CreateSolidBrush(COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16));
        let _ = FillRect(mem, &RECT { left: lx - 2, top: ly + z + 4, right: lx + 24, bottom: ly + z + 26 }, sw);
        let _ = DeleteObject(sw);
        let label: Vec<u16> = format!(" #{r:02X}{g:02X}{b:02X}   rgb({r}, {g}, {b}) ").encode_utf16().collect();
        SetBkColor(mem, COLORREF(0x00202020));
        SetTextColor(mem, COLORREF(0x00FFFFFF));
        let _ = TextOutW(mem, lx + 28, ly + z + 6, &label);
        let hint: Vec<u16> = crate::i18n::tr(" Rengi almak için tıkla  ·  Esc ile vazgeç ").encode_utf16().collect();
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(mem, &hint, &mut sz);
        let _ = TextOutW(mem, (w - sz.cx) / 2, 24, &hint);
    } else if let Some(p0) = s.start {
        let (x0, y0) = (p0.x.min(s.cur.x), p0.y.min(s.cur.y));
        let (rw, rh) = ((p0.x - s.cur.x).abs(), (p0.y - s.cur.y).abs());
        SelectObject(src, s.bright);
        let _ = BitBlt(mem, x0, y0, rw, rh, src, x0, y0, SRCCOPY);
        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FF9E5A));
        let oldp = SelectObject(mem, pen);
        let oldbr = SelectObject(mem, GetStockObject(NULL_BRUSH));
        let _ = Rectangle(mem, x0, y0, x0 + rw + 1, y0 + rh + 1);
        SelectObject(mem, oldp);
        SelectObject(mem, oldbr);
        let _ = DeleteObject(pen);
        let label: Vec<u16> = format!(" {rw} × {rh} ").encode_utf16().collect();
        SetBkColor(mem, COLORREF(0x00202020));
        SetTextColor(mem, COLORREF(0x00FFFFFF));
        let _ = TextOutW(mem, x0, (y0 - 20).max(0), &label);
    } else {
        let hint: Vec<u16> = crate::i18n::tr(" Sürükleyerek alan seç  ·  Esc ya da sağ tık ile vazgeç ").encode_utf16().collect();
        SetBkColor(mem, COLORREF(0x00202020));
        SetTextColor(mem, COLORREF(0x00FFFFFF));
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(mem, &hint, &mut sz);
        let _ = TextOutW(mem, (w - sz.cx) / 2, 24, &hint);
    }
    let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(src, olds);
    let _ = DeleteDC(src);
    SelectObject(mem, oldb);
    let _ = DeleteObject(buf);
    let _ = DeleteDC(mem);
}
