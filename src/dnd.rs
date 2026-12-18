use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_DRAG: u32 = WM_APP + 30;
pub const WM_APP_DROP: u32 = WM_APP + 31;

pub static DROPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());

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
    has_files: std::cell::Cell<bool>,
}

impl Target {
    fn post(&self, msg: u32, wp: usize, pt: &POINTL) {
        unsafe {
            let _ = PostMessageW(HWND(self.hwnd as _), msg, WPARAM(wp), pack(pt.x, pt.y));
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, obj: Option<&IDataObject>, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        let ok = obj.map(|o| unsafe {
            let fmt = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            o.QueryGetData(&fmt) == S_OK
        });
        self.has_files.set(ok.unwrap_or(false));
        unsafe {
            *eff = if self.has_files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        if self.has_files.get() {
            self.post(WM_APP_DRAG, 1, pt);
        }
        Ok(())
    }
    fn DragOver(&self, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *eff = if self.has_files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        if self.has_files.get() {
            self.post(WM_APP_DRAG, 1, pt);
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.post(WM_APP_DRAG, 0, &POINTL::default());
        Ok(())
    }
    fn Drop(&self, obj: Option<&IDataObject>, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> Result<()> {
        let files = obj.map(files_of).unwrap_or_default();
        unsafe {
            *eff = if files.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY };
        }
        if files.is_empty() {
            self.post(WM_APP_DRAG, 0, pt);
        } else {
            *DROPPED.lock().unwrap() = files;
            self.post(WM_APP_DROP, 0, pt);
        }
        Ok(())
    }
}

pub fn register(hwnd: HWND) {
    let t: IDropTarget = Target { hwnd: hwnd.0 as isize, has_files: std::cell::Cell::new(false) }.into();
    unsafe {
        let _ = RegisterDragDrop(hwnd, &t);
    }
}

pub fn unregister(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, esc: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if esc.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _e: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

pub fn drag_out(paths: &[String], allow_move: bool) -> Option<bool> {
    unsafe {
        let mut pidls = Vec::new();
        for p in paths {
            let mut pidl = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(p.as_str()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.push(pidl as *const Common::ITEMIDLIST);
            }
        }
        if pidls.is_empty() {
            return None;
        }
        let res = (|| -> Result<bool> {
            let arr: IShellItemArray = SHCreateShellItemArrayFromIDLists(&pidls)?;
            let obj: IDataObject = arr.BindToHandler(None, &BHID_DataObject)?;
            let src: IDropSource = Source.into();
            let allowed = if allow_move { DROPEFFECT_COPY | DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
            let mut eff = DROPEFFECT_NONE;
            let hr = DoDragDrop(&obj, &src, allowed, &mut eff);
            Ok(hr == DRAGDROP_S_DROP && eff.0 & DROPEFFECT_MOVE.0 != 0)
        })();
        for p in pidls {
            CoTaskMemFree(Some(p as *const _));
        }
        res.ok()
    }
}
