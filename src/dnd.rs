use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_DRAG: u32 = WM_APP + 30;
pub const WM_APP_DROP: u32 = WM_APP + 31;

pub static DROPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub static INTERNAL_DRAG: Mutex<Option<Vec<String>>> = Mutex::new(None);
static GHOST_HWND: AtomicIsize = AtomicIsize::new(0);
static GHOST_OFF: Mutex<(i32, i32)> = Mutex::new((0, 0));

pub fn internal_keys() -> Vec<String> {
    INTERNAL_DRAG.lock().unwrap().clone().unwrap_or_default()
}

pub fn is_internal_drag() -> bool {
    INTERNAL_DRAG.lock().unwrap().is_some()
}

pub fn pack(x: i32, y: i32) -> LPARAM {
    LPARAM((((y as i64) << 32) | (x as u32 as i64)) as isize)
}

pub fn unpack(lp: LPARAM) -> (i32, i32) {
    let v = lp.0 as i64;
    ((v & 0xffff_ffff) as u32 as i32, (v >> 32) as i32)
}

fn files_of(obj: &IDataObject) -> Vec<String> {
    let fmt = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let mut out = Vec::new();
    unsafe {
        let Ok(mut med) = obj.GetData(&fmt) else { return out };
        let hdrop = HDROP(med.u.hGlobal.0);
        let n = DragQueryFileW(hdrop, u32::MAX, None);
        for i in 0..n {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            out.push(String::from_utf16_lossy(&buf[..len]));
        }
        ReleaseStgMedium(&mut med);
    }
    out
}

#[implement(IDropTarget)]
struct Target {
    hwnd: isize,
    fence: bool,
    has_files: Cell<bool>,
    internal: Cell<bool>,
}

impl Target {
    fn deliver(&self, msg: u32, wp: usize, pt: &POINTL) {
        unsafe {
            let h = HWND(self.hwnd as _);
            if self.fence {
                let _ = SendMessageW(h, msg, WPARAM(wp), pack(pt.x, pt.y));
            } else {
                let _ = PostMessageW(h, msg, WPARAM(wp), pack(pt.x, pt.y));
            }
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, obj: Option<&IDataObject>, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        let int = self.fence && is_internal_drag();
        self.internal.set(int);
        let ok = if int {
            true
        } else {
            obj.map(|o| unsafe {
                let fmt = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
                o.QueryGetData(&fmt) == S_OK
            })
            .unwrap_or(false)
        };
        self.has_files.set(ok);
        unsafe {
            *eff = if !ok {
                DROPEFFECT_NONE
            } else if int {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_COPY
            };
        }
        if ok {
            self.deliver(WM_APP_DRAG, 1, pt);
        }
        Ok(())
    }
    fn DragOver(&self, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        move_ghost();
        let ok = self.has_files.get();
        let int = self.internal.get();
        unsafe {
            *eff = if !ok {
                DROPEFFECT_NONE
            } else if int {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_COPY
            };
        }
        if ok {
            self.deliver(WM_APP_DRAG, 1, pt);
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.internal.set(false);
        self.has_files.set(false);
        self.deliver(WM_APP_DRAG, 0, &POINTL::default());
        Ok(())
    }
    fn Drop(&self, obj: Option<&IDataObject>, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        let int = self.fence && is_internal_drag();
        let files = if int {
            internal_keys()
        } else {
            obj.map(files_of).unwrap_or_default()
        };
        unsafe {
            *eff = if files.is_empty() {
                DROPEFFECT_NONE
            } else if int {
                DROPEFFECT_MOVE
            } else {
                DROPEFFECT_COPY
            };
        }
        self.internal.set(false);
        self.has_files.set(false);
        if files.is_empty() {
            self.deliver(WM_APP_DRAG, 0, pt);
        } else {
            *DROPPED.lock().unwrap() = files;
            self.deliver(WM_APP_DROP, if int { 1 } else { 0 }, pt);
        }
        Ok(())
    }
}

pub fn register(hwnd: HWND) {
    let t: IDropTarget = Target { hwnd: hwnd.0 as isize, fence: false, has_files: Cell::new(false), internal: Cell::new(false) }.into();
    unsafe {
        let _ = RegisterDragDrop(hwnd, &t);
    }
}

pub fn register_fence(hwnd: HWND) {
    let t: IDropTarget = Target { hwnd: hwnd.0 as isize, fence: true, has_files: Cell::new(false), internal: Cell::new(false) }.into();
    unsafe {
        let _ = RegisterDragDrop(hwnd, &t);
    }
}

pub fn unregister(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

fn move_ghost() {
    let raw = GHOST_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    let (ox, oy) = *GHOST_OFF.lock().unwrap();
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            let _ = SetWindowPos(HWND(raw as _), HWND_TOPMOST, pt.x - ox, pt.y - oy, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

unsafe extern "system" fn ghost_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn draw_digit(buf: &mut [u32], stride: i32, w: i32, h: i32, ox: i32, oy: i32, d: u8, col: u32) {
    const FONT: [[u8; 5]; 11] = [
        [0b111, 0b101, 0b101, 0b101, 0b111],
        [0b010, 0b110, 0b010, 0b010, 0b111],
        [0b111, 0b001, 0b111, 0b100, 0b111],
        [0b111, 0b001, 0b111, 0b001, 0b111],
        [0b101, 0b101, 0b111, 0b001, 0b001],
        [0b111, 0b100, 0b111, 0b001, 0b111],
        [0b111, 0b100, 0b111, 0b101, 0b111],
        [0b111, 0b001, 0b010, 0b010, 0b010],
        [0b111, 0b101, 0b111, 0b101, 0b111],
        [0b111, 0b101, 0b111, 0b001, 0b111],
        [0b000, 0b010, 0b111, 0b010, 0b000],
    ];
    let g = &FONT[(d as usize).min(10)];
    for (ry, row) in g.iter().enumerate() {
        for rx in 0..3 {
            if (row >> (2 - rx)) & 1 != 0 {
                for sy in 0..2 {
                    for sx in 0..2 {
                        let px = ox + rx * 2 + sx;
                        let py = oy + ry as i32 * 2 + sy;
                        if px >= 0 && px < w && py >= 0 && py < h {
                            buf[(py * stride + px) as usize] = col;
                        }
                    }
                }
            }
        }
    }
}

fn spawn_ghost(icon: Option<(u32, u32, &[u8])>, count: usize, scale: f32, accent: [f32; 3]) -> Option<HWND> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(ghost_proc), hInstance: hinst, lpszClassName: w!("AdaDragGhost"), ..Default::default() };
        let _ = RegisterClassW(&wc);

        let sz = (56.0 * scale).round().clamp(40.0, 96.0) as i32;
        let pad = (8.0 * scale).round() as i32;
        let cw = sz + pad * 2;
        let ch = sz + pad * 2;

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let (ox, oy) = (cw / 2, ch / 2);

        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("AdaDragGhost"),
            w!(""),
            WS_POPUP,
            pt.x - ox,
            pt.y - oy,
            cw,
            ch,
            None,
            None,
            hinst,
            None,
        )
        .ok()?;

        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(sdc);
        let _ = ReleaseDC(None, sdc);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: cw,
                biHeight: -ch,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(mdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mdc);
            let _ = DestroyWindow(h);
            return None;
        };
        let old = SelectObject(mdc, bmp);
        let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (cw * ch) as usize);
        slice.fill(0);

        let rad = 10.0 * scale;
        let tile_l = (pad / 2) as f32;
        let tile_t = (pad / 2) as f32;
        let tile_r = (cw - pad / 2) as f32;
        let tile_b = (ch - pad / 2) as f32;
        for y in 0..ch {
            for x in 0..cw {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;
                let dx = (tile_l + rad - fx).max(0.0).max(fx - (tile_r - rad));
                let dy = (tile_t + rad - fy).max(0.0).max(fy - (tile_b - rad));
                let dist = (dx * dx + dy * dy).sqrt() - rad;
                if dist <= 0.5 {
                    let aa = (0.5 - dist).clamp(0.0, 1.0);
                    let edge = dist > -1.2;
                    let a = ((if edge { 95.0 } else { 58.0 }) * aa) as u32;
                    let c = if edge { a } else { 32 * a / 255 };
                    slice[(y * cw + x) as usize] = (a << 24) | (c << 16) | (c << 8) | c;
                }
            }
        }

        if let Some((iw, ih, data)) = icon {
            if iw > 0 && ih > 0 && data.len() >= (iw * ih * 4) as usize {
                for y in 0..sz {
                    let sy = ((y as f32 + 0.5) * ih as f32 / sz as f32 - 0.5).clamp(0.0, (ih - 1) as f32);
                    let y0 = sy.floor() as u32;
                    let y1 = (y0 + 1).min(ih - 1);
                    let fy = sy - y0 as f32;
                    for x in 0..sz {
                        let sx = ((x as f32 + 0.5) * iw as f32 / sz as f32 - 0.5).clamp(0.0, (iw - 1) as f32);
                        let x0 = sx.floor() as u32;
                        let x1 = (x0 + 1).min(iw - 1);
                        let fx = sx - x0 as f32;

                        let sample = |xx: u32, yy: u32| -> [f32; 4] {
                            let idx = ((yy * iw + xx) * 4) as usize;
                            [data[idx] as f32, data[idx + 1] as f32, data[idx + 2] as f32, data[idx + 3] as f32]
                        };
                        let c00 = sample(x0, y0);
                        let c10 = sample(x1, y0);
                        let c01 = sample(x0, y1);
                        let c11 = sample(x1, y1);
                        let mut s = [0.0f32; 4];
                        for k in 0..4 {
                            let top = c00[k] * (1.0 - fx) + c10[k] * fx;
                            let bot = c01[k] * (1.0 - fx) + c11[k] * fx;
                            s[k] = (top * (1.0 - fy) + bot * fy) * 0.88;
                        }
                        let dst_idx = ((y + pad) * cw + (x + pad)) as usize;
                        let dp = slice[dst_idx];
                        let da = ((dp >> 24) & 0xff) as f32;
                        let dr = ((dp >> 16) & 0xff) as f32;
                        let dg = ((dp >> 8) & 0xff) as f32;
                        let db = (dp & 0xff) as f32;
                        let inv = 1.0 - (s[3] / 255.0);
                        let oa = (s[3] + da * inv).clamp(0.0, 255.0) as u32;
                        let or = (s[2] + dr * inv).clamp(0.0, 255.0) as u32;
                        let og = (s[1] + dg * inv).clamp(0.0, 255.0) as u32;
                        let ob = (s[0] + db * inv).clamp(0.0, 255.0) as u32;
                        slice[dst_idx] = (oa << 24) | (or << 16) | (og << 8) | ob;
                    }
                }
            }
        }

        if count > 1 {
            let digits: Vec<u8> = if count > 99 {
                vec![9, 9, 10]
            } else if count >= 10 {
                vec![(count / 10) as u8, (count % 10) as u8]
            } else {
                vec![count as u8]
            };
            let br = (11.0 * scale).round().max(10.0) as i32;
            let bw = (digits.len() as i32 * 8 + 10).max(br * 2);
            let bh = (br * 2).max(18);
            let bx1 = cw - 2;
            let by1 = ch - 2;
            let bx0 = (bx1 - bw).max(0);
            let by0 = (by1 - bh).max(0);
            let cr = bh as f32 / 2.0;
            let ar = (accent[0].clamp(0.0, 1.0) * 255.0) as u32;
            let ag = (accent[1].clamp(0.0, 1.0) * 255.0) as u32;
            let ab = (accent[2].clamp(0.0, 1.0) * 255.0) as u32;
            for y in by0..by1 {
                for x in bx0..bx1 {
                    let fx = x as f32 + 0.5;
                    let fy = y as f32 + 0.5;
                    let dx = (bx0 as f32 + cr - fx).max(0.0).max(fx - (bx1 as f32 - cr));
                    let dy = (by0 as f32 + cr - fy).max(0.0).max(fy - (by1 as f32 - cr));
                    let dist = (dx * dx + dy * dy).sqrt() - cr;
                    if dist <= 0.5 {
                        let aa = (0.5 - dist).clamp(0.0, 1.0);
                        let a = (240.0 * aa) as u32;
                        let r = ar * a / 255;
                        let g = ag * a / 255;
                        let b = ab * a / 255;
                        slice[(y * cw + x) as usize] = (a << 24) | (r << 16) | (g << 8) | b;
                    }
                }
            }
            let total_w = digits.len() as i32 * 8 - 2;
            let mut tx = bx0 + (bw - total_w) / 2;
            let ty = by0 + (bh - 10) / 2;
            for d in digits {
                draw_digit(slice, cw, cw, ch, tx, ty, d, 0xFFFF_FFFF);
                tx += 8;
            }
        }

        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let pos = POINT { x: pt.x - ox, y: pt.y - oy };
        let size = SIZE { cx: cw, cy: ch };
        let src = POINT { x: 0, y: 0 };
        let _ = UpdateLayeredWindow(h, None, Some(&pos), Some(&size), mdc, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        let _ = SetWindowPos(h, HWND_TOPMOST, pos.x, pos.y, cw, ch, SWP_NOACTIVATE | SWP_SHOWWINDOW);

        SelectObject(mdc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mdc);

        *GHOST_OFF.lock().unwrap() = (ox, oy);
        GHOST_HWND.store(h.0 as isize, Ordering::Release);
        Some(h)
    }
}

fn destroy_ghost(h: Option<HWND>) {
    GHOST_HWND.store(0, Ordering::Release);
    if let Some(h) = h {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, esc: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        move_ghost();
        if esc.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _e: DROPEFFECT) -> HRESULT {
        move_ghost();
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

fn make_data_object(paths: &[String]) -> Option<IDataObject> {
    unsafe {
        let mut pidls = Vec::new();
        for p in paths {
            let mut pidl = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.push(pidl as *const Common::ITEMIDLIST);
            }
        }
        let obj = if !pidls.is_empty() {
            SHCreateShellItemArrayFromIDLists(&pidls).ok().and_then(|arr| arr.BindToHandler(None, &BHID_DataObject).ok())
        } else {
            None
        };
        for p in pidls {
            CoTaskMemFree(Some(p as *const _));
        }
        obj
    }
}

pub fn drag_out(paths: &[String], allow_move: bool) -> Option<bool> {
    unsafe {
        let obj = make_data_object(paths)?;
        let src: IDropSource = Source.into();
        let allowed = if allow_move { DROPEFFECT_COPY | DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
        let mut eff = DROPEFFECT_NONE;
        let hr = DoDragDrop(&obj, &src, allowed, &mut eff);
        Some(hr == DRAGDROP_S_DROP && eff.0 & DROPEFFECT_MOVE.0 != 0)
    }
}

pub fn drag_fence(keys: &[String], icon: Option<(u32, u32, &[u8])>, scale: f32, accent: [f32; 3]) {
    if keys.is_empty() {
        return;
    }
    let real: Vec<String> = keys.iter().filter(|k| !k.starts_with("::")).cloned().collect();
    let obj = make_data_object(&real)
        .or_else(|| make_data_object(keys))
        .or_else(|| unsafe { SHCreateDataObject(None, None, None).ok() });
    let Some(obj) = obj else { return };

    *INTERNAL_DRAG.lock().unwrap() = Some(keys.to_vec());
    let ghost = spawn_ghost(icon, keys.len(), scale, accent);
    unsafe {
        let src: IDropSource = Source.into();
        let allowed = if real.is_empty() { DROPEFFECT_MOVE } else { DROPEFFECT_MOVE | DROPEFFECT_COPY };
        let mut eff = DROPEFFECT_NONE;
        let _ = DoDragDrop(&obj, &src, allowed, &mut eff);
    }
    destroy_ghost(ghost);
    *INTERNAL_DRAG.lock().unwrap() = None;
}
