use crate::config::{data_dir, load_json, save_json};
use serde::{Deserialize, Serialize};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

struct Open;
impl Open {
    fn new() -> Option<Self> {
        for _ in 0..8 {
            unsafe {
                if OpenClipboard(None).is_ok() {
                    return Some(Open);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        None
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn put(format: u32, bytes: &[u8]) {
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return };
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            return;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        let _ = SetClipboardData(format, HANDLE(h.0));
    }
}

fn wide_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(Some(0)).flat_map(|u| u.to_le_bytes()).collect()
}

pub fn set_text(s: &str) {
    let Some(_o) = Open::new() else { return };
    unsafe {
        let _ = EmptyClipboard();
    }
    put(CF_UNICODETEXT.0 as u32, &wide_bytes(s));
}

pub fn get_text() -> Option<String> {
    let _o = Open::new()?;
    unsafe { read_text() }
}

unsafe fn read_text() -> Option<String> {
    let h = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
    let g = HGLOBAL(h.0);
    let p = GlobalLock(g) as *const u16;
    if p.is_null() {
        return None;
    }
    let max = GlobalSize(g) / 2;
    let mut n = 0;
    while n < max && *p.add(n) != 0 {
        n += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
    let _ = GlobalUnlock(g);
    Some(s)
}

unsafe fn read_files() -> Option<Vec<String>> {
    let h = GetClipboardData(CF_HDROP.0 as u32).ok()?;
    let d = HDROP(h.0);
    let n = DragQueryFileW(d, 0xFFFF_FFFF, None);
    let mut v = Vec::new();
    for i in 0..n {
        let len = DragQueryFileW(d, i, None) as usize;
        let mut buf = vec![0u16; len + 1];
        DragQueryFileW(d, i, Some(&mut buf));
        v.push(String::from_utf16_lossy(&buf[..len]));
    }
    Some(v)
}

unsafe fn read_dib() -> Option<(u32, u32, Vec<u8>)> {
    let h = GetClipboardData(CF_DIB.0 as u32).ok()?;
    let g = HGLOBAL(h.0);
    let p = GlobalLock(g) as *const u8;
    if p.is_null() {
        return None;
    }
    let size = GlobalSize(g);
    let data = std::slice::from_raw_parts(p, size).to_vec();
    let _ = GlobalUnlock(g);
    if data.len() < 40 {
        return None;
    }
    let rd32 = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
    let hdr = rd32(0) as usize;
    let w = rd32(4) as i32;
    let hh = rd32(8) as i32;
    let bpp = u16::from_le_bytes([data[14], data[15]]);
    let comp = rd32(16);
    let clr_used = rd32(32) as usize;
    if w <= 0 || hh == 0 || !(bpp == 32 || bpp == 24) {
        return None;
    }
    let (w, top_down, h) = (w as usize, hh < 0, hh.unsigned_abs() as usize);
    let mut off = hdr + clr_used * 4;
    if comp == 3 && hdr == 40 {
        off += 12;
    }
    let stride = (w * bpp as usize).div_ceil(32) * 4;
    if data.len() < off + stride * h {
        return None;
    }
    let mut out = vec![0u8; w * h * 4];
    let mut any_alpha = false;
    for y in 0..h {
        let sy = if top_down { y } else { h - 1 - y };
        let row = &data[off + sy * stride..];
        for x in 0..w {
            let d = (y * w + x) * 4;
            if bpp == 32 {
                out[d..d + 4].copy_from_slice(&row[x * 4..x * 4 + 4]);
                any_alpha |= row[x * 4 + 3] != 0;
            } else {
                out[d..d + 3].copy_from_slice(&row[x * 3..x * 3 + 3]);
                out[d + 3] = 255;
            }
        }
    }
    if bpp == 32 && !any_alpha {
        for px in out.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }
    Some((w as u32, h as u32, out))
}

pub fn set_files(paths: &[String]) {
    let Some(_o) = Open::new() else { return };
    unsafe {
        let _ = EmptyClipboard();
    }
    put(CF_HDROP.0 as u32, &hdrop_bytes(paths));
}

pub fn hdrop_bytes(paths: &[String]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&20u32.to_le_bytes());
    b.extend_from_slice(&[0u8; 12]);
    b.extend_from_slice(&1u32.to_le_bytes());
    for p in paths {
        b.extend(wide_bytes(p));
    }
    b.extend_from_slice(&[0, 0]);
    b
}

pub fn set_image(w: u32, h: u32, px: &[u8]) {
    let Some(_o) = Open::new() else { return };
    unsafe {
        let _ = EmptyClipboard();
    }
    put(CF_DIB.0 as u32, &dib_bytes(w, h, px));
}

fn dib_bytes(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(40 + px.len());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&(w * h * 4).to_le_bytes());
    b.extend_from_slice(&[0u8; 16]);
    let stride = (w * 4) as usize;
    for y in (0..h as usize).rev() {
        b.extend_from_slice(&px[y * stride..(y + 1) * stride]);
    }
    b
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ClipKind {
    #[default]
    Text,
    Link,
    Image,
    Files,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct ClipItem {
    pub id: u64,
    pub kind: ClipKind,
    pub text: String,
    pub files: Vec<String>,
    pub img: String,
    pub img_hash: u64,
    pub pinned: bool,
    pub time: i64,
    #[serde(default)]
    pub secret: bool,
}

pub struct ClipStore {
    pub items: Vec<ClipItem>,
    next_id: u64,
    pub dirty: bool,
}

const MAX_ITEMS: usize = 200;

fn img_dir() -> std::path::PathBuf {
    let d = data_dir().join("pano_resimleri");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn is_link(s: &str) -> bool {
    let t = s.trim();
    !t.contains(char::is_whitespace) && (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www."))
}

impl ClipStore {
    pub fn load() -> Self {
        let items: Vec<ClipItem> = load_json("pano.json");
        let next_id = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        Self { items, next_id, dirty: false }
    }

    pub fn save(&mut self) {
        if self.dirty {
            self.dirty = false;
            save_json("pano.json", &self.items);
        }
    }

    pub fn capture(&mut self, keep_secret: bool) -> bool {
        let Some(_o) = Open::new() else { return false };
        unsafe {
            let mut secret = is_password_manager(GetClipboardOwner().ok());
            for (k, name) in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory")].into_iter().enumerate() {
                let f = RegisterClipboardFormatW(name);
                if f != 0 && IsClipboardFormatAvailable(f).is_ok() {
                    if k == 1 {
                        if let Ok(h) = GetClipboardData(f) {
                            let g = HGLOBAL(h.0);
                            let p = GlobalLock(g) as *const u32;
                            let v = if p.is_null() { 1 } else { *p };
                            let _ = GlobalUnlock(g);
                            if v == 0 {
                                secret = true;
                            }
                        }
                    } else {
                        secret = true;
                    }
                }
            }
            if secret {
                if !keep_secret || IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
                    return false;
                }
                let Some(t) = read_text() else { return false };
                if t.trim().is_empty() {
                    return false;
                }
                let Some(enc) = protect(&t) else { return false };
                let pos = self.items.iter().position(|i| i.secret && unprotect(&i.text).as_deref() == Some(t.as_str()));
                let now = chrono::Local::now().timestamp();
                return self.push_or_raise(pos, ClipItem { kind: ClipKind::Text, text: enc, secret: true, time: now, ..Default::default() });
            }
            let now = chrono::Local::now().timestamp();
            if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
                if let Some(files) = read_files() {
                    if !files.is_empty() {
                        let pos = self.items.iter().position(|i| i.kind == ClipKind::Files && i.files == files);
                        return self.push_or_raise(pos, ClipItem { kind: ClipKind::Files, files, time: now, ..Default::default() });
                    }
                }
            }
            if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
                if let Some(t) = read_text() {
                    if t.trim().is_empty() {
                        return false;
                    }
                    let kind = if is_link(&t) { ClipKind::Link } else { ClipKind::Text };
                    let pos = self.items.iter().position(|i| matches!(i.kind, ClipKind::Text | ClipKind::Link) && i.text == t);
                    return self.push_or_raise(pos, ClipItem { kind, text: t, time: now, ..Default::default() });
                }
            }
            if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
                if let Some((w, h, px)) = read_dib() {
                    let mut hash: u64 = 0xcbf29ce484222325 ^ ((w as u64) << 32 | h as u64);
                    for b in px.iter().step_by(97) {
                        hash = (hash ^ *b as u64).wrapping_mul(0x100000001b3);
                    }
                    let pos = self.items.iter().position(|i| i.kind == ClipKind::Image && i.img_hash == hash);
                    if pos.is_some() {
                        return self.push_or_raise(pos, ClipItem::default());
                    }
                    let id = self.next_id;
                    let path = img_dir().join(format!("{id}.png")).to_string_lossy().to_string();
                    if crate::img::save_png(&path, w, h, &px) {
                        return self.push_or_raise(
                            None,
                            ClipItem { kind: ClipKind::Image, img: path, img_hash: hash, text: format!("{w}×{h}"), time: now, ..Default::default() },
                        );
                    }
                }
            }
        }
        false
    }

    fn push_or_raise(&mut self, pos: Option<usize>, mut item: ClipItem) -> bool {
        if let Some(p) = pos {
            let mut it = self.items.remove(p);
            it.time = chrono::Local::now().timestamp();
            self.items.insert(0, it);
        } else {
            item.id = self.next_id;
            self.next_id += 1;
            self.items.insert(0, item);
            self.trim();
        }
        self.dirty = true;
        true
    }

    fn trim(&mut self) {
        while self.items.iter().filter(|i| !i.pinned).count() > MAX_ITEMS {
            if let Some(p) = self.items.iter().rposition(|i| !i.pinned) {
                let it = self.items.remove(p);
                if !it.img.is_empty() {
                    let _ = std::fs::remove_file(&it.img);
                }
            }
        }
    }

    pub fn copy(&mut self, id: u64) {
        let Some(it) = self.items.iter().find(|i| i.id == id).cloned() else { return };
        match it.kind {
            ClipKind::Text | ClipKind::Link if it.secret => {
                if let Some(t) = unprotect(&it.text) {
                    set_secret_text(&t);
                }
            }
            ClipKind::Text | ClipKind::Link => set_text(&it.text),
            ClipKind::Files => set_files(&it.files),
            ClipKind::Image => {
                if let Some(w) = crate::img::wic() {
                    if let Some((iw, ih, px)) = crate::img::decode_file(&w, &it.img, 0) {
                        set_image(iw, ih, &px);
                    }
                }
            }
        }
    }

    pub fn toggle_pin(&mut self, id: u64) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.pinned = !i.pinned;
            self.dirty = true;
        }
    }

    pub fn delete(&mut self, id: u64) {
        if let Some(p) = self.items.iter().position(|i| i.id == id) {
            let it = self.items.remove(p);
            if !it.img.is_empty() {
                let _ = std::fs::remove_file(&it.img);
            }
            self.dirty = true;
        }
    }

    pub fn clear(&mut self) {
        let (keep, drop): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items).into_iter().partition(|i| i.pinned);
        for it in drop {
            if !it.img.is_empty() {
                let _ = std::fs::remove_file(&it.img);
            }
        }
        self.items = keep;
        self.dirty = true;
    }
}

const PASSWORD_MANAGERS: [&str; 12] = [
    "keepass", "keepassxc", "1password", "bitwarden", "lastpass", "dashlane", "enpass", "nordpass", "roboform", "keeper", "protonpass", "passwordsafe",
];

unsafe fn is_password_manager(owner: Option<HWND>) -> bool {
    let Some(h) = owner.filter(|h| !h.0.is_null()) else { return false };
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid));
    crate::audio::process_name(pid).map(|n| PASSWORD_MANAGERS.contains(&n.to_lowercase().replace([' ', '-'], "").as_str())).unwrap_or(false)
}

pub fn protect(s: &str) -> Option<String> {
    use windows::Win32::Security::Cryptography::*;
    unsafe {
        let data = s.as_bytes();
        let inp = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&inp, w!("Ada"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize);
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let _ = LocalFree(HLOCAL(out.pbData as _));
        Some(format!("dp:{hex}"))
    }
}

pub fn unprotect(s: &str) -> Option<String> {
    use windows::Win32::Security::Cryptography::*;
    let hex = s.strip_prefix("dp:")?;
    let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
    unsafe {
        let inp = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&inp, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(out.pbData as _));
        String::from_utf8(v).ok()
    }
}

pub fn set_secret_text(s: &str) {
    let Some(_o) = Open::new() else { return };
    unsafe {
        let _ = EmptyClipboard();
        put(CF_UNICODETEXT.0 as u32, &wide_bytes(s));
        let f = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if f != 0 {
            put(f, &[0u8; 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sifreleme() {
        let enc = super::protect("gizli parola 123").unwrap();
        assert!(enc.starts_with("dp:") && !enc.contains("gizli"));
        assert_eq!(super::unprotect(&enc).as_deref(), Some("gizli parola 123"));
    }
}
