use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::Once;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_KEYCAP: u32 = WM_APP + 21;

static HWND_MAIN: AtomicIsize = AtomicIsize::new(0);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static CAPTURE_AT: AtomicU64 = AtomicU64::new(0);
static MOUSE_BIND: AtomicU32 = AtomicU32::new(0);
static SWALLOW_UP: AtomicU32 = AtomicU32::new(0);
static START: Once = Once::new();

const CAPTURE_TIMEOUT_MS: u64 = 15_000;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn is_mouse_vk(vk: u32) -> bool {
    matches!(vk, 0x05 | 0x06)
}

fn post(msg: u32, wp: usize) {
    let h = HWND_MAIN.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), msg, WPARAM(wp), LPARAM(0));
        }
    }
}

fn capturing() -> bool {
    if !CAPTURE.load(Ordering::Relaxed) {
        return false;
    }
    if now_ms().saturating_sub(CAPTURE_AT.load(Ordering::Relaxed)) > CAPTURE_TIMEOUT_MS {
        CAPTURE.store(false, Ordering::Relaxed);
        return false;
    }
    true
}

fn mods_now() -> u32 {
    let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } < 0;
    let mut m = 0u32;
    if down(VK_CONTROL) {
        m |= MOD_CONTROL.0;
    }
    if down(VK_MENU) {
        m |= MOD_ALT.0;
    }
    if down(VK_SHIFT) {
        m |= MOD_SHIFT.0;
    }
    if down(VK_LWIN) || down(VK_RWIN) {
        m |= MOD_WIN.0;
    }
    m
}

pub fn modifiers() -> u32 {
    mods_now()
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let msg = wp.0 as u32;
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
            crate::fences::MARQUEE_SEL.store(false, Ordering::Release);
            crate::panel::on_mouse_down((*(lp.0 as *const MSLLHOOKSTRUCT)).pt);
        }
        if matches!(msg, WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP) && crate::marquee::ENABLED.load(Ordering::Relaxed) {
            crate::marquee::on_mouse(msg, (*(lp.0 as *const MSLLHOOKSTRUCT)).pt);
        }
        if msg == WM_XBUTTONDOWN || msg == WM_XBUTTONUP {
            let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let vk: u32 = if (info.mouseData >> 16) as u16 == XBUTTON1 { 0x05 } else { 0x06 };
            if msg == WM_XBUTTONDOWN {
                if capturing() {
                    post(WM_APP_KEYCAP, vk as usize);
                    SWALLOW_UP.store(vk, Ordering::Relaxed);
                    return LRESULT(1);
                }
                let bind = MOUSE_BIND.load(Ordering::Relaxed);
                if bind != 0 && bind & 0xFFFF == vk && (bind >> 16) == mods_now() {
                    post(WM_HOTKEY, crate::app::HK_HIDE as usize);
                    SWALLOW_UP.store(vk, Ordering::Relaxed);
                    return LRESULT(1);
                }
            } else if SWALLOW_UP.load(Ordering::Relaxed) == vk {
                SWALLOW_UP.store(0, Ordering::Relaxed);
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

static MARQUEE_KEY: AtomicU32 = AtomicU32::new(0);
static SPACE_HELD: AtomicBool = AtomicBool::new(false);
static SPACE_SWALLOWED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn kbd_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && capturing() {
        let msg = wp.0 as u32;
        let info = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let vk = info.vkCode;
        let modifier = matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C);
        if !modifier {
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                post(WM_APP_KEYCAP, vk as usize);
            }
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 {
        let info = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if info.dwExtraInfo != crate::preview::MARKER && crate::panel::on_key(down, info.vkCode) {
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 && crate::fences::MARQUEE_SEL.load(Ordering::Acquire) {
        let vk = (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode;
        if matches!(vk, 0x2E | 0x0D | 0x1B) && mods_now() == 0 && crate::preview::desktop_has_focus() {
            if wp.0 as u32 == WM_KEYDOWN {
                if let Some(h) = crate::fences::msg_hwnd() {
                    MARQUEE_KEY.store(vk, Ordering::Release);
                    crate::fences::MARQUEE_SEL.store(false, Ordering::Release);
                    let _ = PostMessageW(h, crate::fences::WM_FENCE_KEY, WPARAM(vk as usize), LPARAM(0));
                }
            }
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 && MARQUEE_KEY.load(Ordering::Acquire) != 0 {
        let vk = (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode;
        if vk == MARQUEE_KEY.load(Ordering::Acquire) {
            if wp.0 as u32 == WM_KEYUP {
                MARQUEE_KEY.store(0, Ordering::Release);
            }
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 && crate::dock::ON.load(Ordering::Relaxed) {
        let msg = wp.0 as u32;
        let info = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let vk = info.vkCode;
        if (0x31..=0x39).contains(&vk) && info.dwExtraInfo != crate::preview::MARKER && mods_now() == MOD_WIN.0 {
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                post(crate::dock::WM_APP_DOCKKEY, (vk - 0x31) as usize);
                let mk = |up: bool| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, dwExtraInfo: crate::preview::MARKER, ..Default::default() } },
                };
                SendInput(&[mk(false), mk(true)], std::mem::size_of::<INPUT>() as i32);
            }
            return LRESULT(1);
        }
    }
    if code == HC_ACTION as i32 && crate::preview::ENABLED.load(Ordering::Relaxed) {
        let msg = wp.0 as u32;
        let info = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if info.dwExtraInfo != crate::preview::MARKER {
            let vk = info.vkCode;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let repeat = if vk == 0x20 {
                if down {
                    SPACE_HELD.swap(true, Ordering::AcqRel)
                } else {
                    SPACE_HELD.store(false, Ordering::Release);
                    false
                }
            } else {
                false
            };
            if crate::preview::OPEN.load(Ordering::Acquire) {
                let act = match vk {
                    0x20 | 0x1B => Some(1),
                    0x25 | 0x26 => Some(2),
                    0x27 | 0x28 => Some(3),
                    _ => None,
                };
                if let Some(a) = act {
                    if down && !repeat {
                        post(crate::preview::WM_APP_PREVIEW, a);
                    }
                    return LRESULT(1);
                }
            } else if vk == 0x20 {
                if down {
                    if repeat && SPACE_SWALLOWED.load(Ordering::Acquire) {
                        return LRESULT(1);
                    }
                    if !repeat && mods_now() == 0 && crate::preview::shell_has_focus() {
                        SPACE_SWALLOWED.store(true, Ordering::Release);
                        post(crate::preview::WM_APP_PREVIEW, 0);
                        return LRESULT(1);
                    }
                } else if SPACE_SWALLOWED.swap(false, Ordering::AcqRel) {
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

pub fn start(hwnd: HWND) {
    HWND_MAIN.store(hwnd.0 as isize, Ordering::Relaxed);
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("hooks".into()).spawn(|| unsafe {
            let m = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0);
            let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), None, 0);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if let Ok(h) = m {
                let _ = UnhookWindowsHookEx(h);
            }
            if let Ok(h) = k {
                let _ = UnhookWindowsHookEx(h);
            }
        });
    });
}

pub fn set_capture(on: bool) {
    CAPTURE_AT.store(now_ms(), Ordering::Relaxed);
    CAPTURE.store(on, Ordering::Relaxed);
}

pub fn set_mouse_bind(mods: u32, vk: u32) {
    MOUSE_BIND.store(if vk == 0 { 0 } else { (mods << 16) | (vk & 0xFFFF) }, Ordering::Relaxed);
}
