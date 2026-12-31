//! Klavyeyle açılan panel: Alt+Tab pencere geçişi ve Win+V pano listesi.
//! Panel odak almaz; tuşlar klavye kancasından gelir, böylece yapıştırma
//! doğrudan yazılan uygulamaya gider.

use crate::clip::{ClipItem, ClipKind};
use crate::gfx::{contains, inset, rect, rgba, Align, Gfx, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering::*};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_PANEL: u32 = WM_APP + 80;

const CLOSED: u8 = 0;
const SWITCH: u8 = 1;
const CLIP: u8 = 2;

const OP_SWITCH: usize = 1;
const OP_CLIP: usize = 2;
const OP_NEXT: usize = 3;
const OP_PREV: usize = 4;
const OP_COMMIT: usize = 5;
const OP_CANCEL: usize = 6;
const OP_DELETE: usize = 7;
const OP_KEY: usize = 8;
const OP_BACK: usize = 9;
const OP_UP: usize = 10;
const OP_DOWN: usize = 11;
const OP_PIN: usize = 12;
const OP_FILTER: usize = 13;
const OP_PICK: usize = 14;
const OP_HOVER: usize = 15;
const OP_CLOSE_AT: usize = 16;
const OP_SCROLL: usize = 17;

static MODE: AtomicU8 = AtomicU8::new(CLOSED);
static SWITCH_ON: AtomicBool = AtomicBool::new(false);
static CLIP_ON: AtomicBool = AtomicBool::new(false);
static ALIVE: AtomicU64 = AtomicU64::new(0);
static HELD: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
/// Son yutulan tuş basışının anı.
static EATEN: AtomicU64 = AtomicU64::new(0);
static AREA: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];

/// Basılı tutulan tuşun iki tekrarı arasındaki en uzun süre (Windows'un en ağır ayarı 1 sn).
const REPEAT_GAP: u64 = 1200;
const T_BEAT: usize = 1;
const T_SHOW: usize = 2;
/// Alt+Tab'a kısa basış paneli hiç göstermeden geçer.
const SHOW_DELAY: u32 = 110;

#[derive(Clone, Copy)]
pub struct Style {
    pub glass: [f32; 3],
    pub ink: [f32; 3],
    pub accent: [f32; 3],
    pub dark: bool,
}

/// Panelin uygulamadan istediği iş.
pub enum Out {
    None,
    OpenClip,
    Paste(u64),
    Delete(u64),
    Pin(u64),
}

struct Win {
    hwnd: HWND,
    title: String,
    app: String,
    icon: Option<ID2D1Bitmap>,
    min: bool,
    aspect: f32,
}

struct Panel {
    hwnd: HWND,
    gfx: Gfx,
    style: Style,
    mode: u8,
    visible: bool,
    scale: f32,
    size: (f32, f32),
    wins: Vec<Win>,
    clips: Vec<ClipItem>,
    pics: HashMap<u64, Option<(ID2D1Bitmap, u32, u32)>>,
    query: String,
    filter: u8,
    sel: usize,
    scroll: f32,
    cards: Vec<(Rect, Rect)>,
    thumbs: Vec<isize>,
    hl: Rect,
    open_t: f32,
    dirty: bool,
    fg: HWND,
    mouse0: (i32, i32),
}

thread_local! {
    static P: RefCell<Option<Panel>> = const { RefCell::new(None) };
    static STYLE: std::cell::Cell<Option<Style>> = const { std::cell::Cell::new(None) };
    static RECENT: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

fn post(op: usize, v: isize) {
    unsafe {
        let _ = PostMessageW(crate::main_hwnd(), WM_APP_PANEL, WPARAM(op), LPARAM(v));
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, dwExtraInfo: crate::preview::MARKER, ..Default::default() },
        },
    }
}

fn send(keys: &[INPUT]) {
    unsafe {
        SendInput(keys, std::mem::size_of::<INPUT>() as i32);
    }
}

fn held(vk: u32) -> bool {
    HELD[(vk as usize >> 5) & 7].load(Relaxed) & (1 << (vk & 31)) != 0
}

fn set_held(vk: u32, on: bool) {
    let (w, b) = (&HELD[(vk as usize >> 5) & 7], 1u32 << (vk & 31));
    if on {
        w.fetch_or(b, Relaxed);
    } else {
        w.fetch_and(!b, Relaxed);
    }
}

/// Klavye kancasından çağrılır; `true` dönerse tuş yutulur.
pub fn on_key(down: bool, vk: u32) -> bool {
    let is_alt = matches!(vk, 0x12 | 0xA4 | 0xA5);
    let mut mode = MODE.load(Acquire);
    // Arayüz takıldıysa klavye kilitli kalmasın.
    if mode != CLOSED && unsafe { GetTickCount64() }.saturating_sub(ALIVE.load(Relaxed)) > 1500 {
        MODE.store(CLOSED, Release);
        mode = CLOSED;
    }
    if !down {
        if mode == SWITCH && is_alt {
            MODE.store(CLOSED, Release);
            post(OP_COMMIT, 0);
            return false;
        }
        let h = held(vk);
        set_held(vk, false);
        return h;
    }
    if matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return false;
    }
    let m = crate::hooks::modifiers();
    let (alt, shift, ctrl, win) = (m & MOD_ALT.0 != 0, m & MOD_SHIFT.0 != 0, m & MOD_CONTROL.0 != 0, m & MOD_WIN.0 != 0);
    let again = held(vk);
    let now = unsafe { GetTickCount64() };
    let eat = match mode {
        SWITCH => {
            match vk {
                0x09 => post(if shift { OP_PREV } else { OP_NEXT }, 0),
                0x25 => post(OP_PREV, 0),
                0x27 => post(OP_NEXT, 0),
                0x26 => post(OP_UP, 0),
                0x28 => post(OP_DOWN, 0),
                0x1B => post(OP_CANCEL, 1),
                0x0D => post(OP_COMMIT, 0),
                0x2E if !again => post(OP_DELETE, 0),
                0x08 => post(OP_BACK, 0),
                _ => post(OP_KEY, vk as isize),
            }
            true
        }
        _ if vk == 0x09 && alt && !ctrl && !win && SWITCH_ON.load(Relaxed) && !crate::dockpop::is_asleep() => {
            if mode == CLOSED || !again {
                open_from_hook(SWITCH, OP_SWITCH, shift as isize);
            }
            true
        }
        _ if vk == 0x56 && m == MOD_WIN.0 && CLIP_ON.load(Relaxed) => {
            if !again {
                if mode == CLIP {
                    post(OP_CANCEL, 0);
                } else {
                    open_from_hook(CLIP, OP_CLIP, 0);
                }
            }
            true
        }
        CLIP if win || alt => {
            post(OP_CANCEL, 0);
            false
        }
        CLIP => {
            match vk {
                0x26 => post(OP_UP, 0),
                0x28 => post(OP_DOWN, 0),
                0x1B => post(OP_CANCEL, 1),
                0x0D if !again => post(OP_COMMIT, 0),
                0x2E if !again => post(OP_DELETE, 0),
                0x09 => post(OP_FILTER, if shift { -1 } else { 1 }),
                0x08 => post(OP_BACK, ctrl as isize),
                0x50 if ctrl => post(OP_PIN, 0),
                _ if !ctrl => post(OP_KEY, vk as isize),
                _ => {}
            }
            true
        }
        // Panel tuş hâlâ basılıyken kapandı; tekrarları alttaki uygulamaya düşmesin (Enter gönderir, Tab atlar).
        _ if again && now.saturating_sub(EATEN.load(Relaxed)) < REPEAT_GAP => true,
        _ => {
            set_held(vk, false);
            false
        }
    };
    if eat {
        set_held(vk, true);
        EATEN.store(now, Relaxed);
    }
    eat
}

fn open_from_hook(mode: u8, op: usize, v: isize) {
    ALIVE.store(unsafe { GetTickCount64() }, Relaxed);
    MODE.store(mode, Release);
    // Tuşu yuttuğumuz için uygulama yalnız Alt/Win görür; boş tuş menünün açılmasını önler.
    send(&[key_input(0xE8, false), key_input(0xE8, true)]);
    post(op, v);
}

/// Fare kancasından: pano listesi açıkken dışarı tıklanınca kapanır.
pub fn on_mouse_down(pt: POINT) {
    if MODE.load(Acquire) == CLIP {
        let a = |i: usize| AREA[i].load(Relaxed);
        if pt.x < a(0) || pt.y < a(1) || pt.x >= a(2) || pt.y >= a(3) {
            post(OP_CANCEL, 0);
        }
    }
}

pub fn configure(alt_tab: bool, win_v: bool, style: Style) {
    SWITCH_ON.store(alt_tab, Relaxed);
    CLIP_ON.store(win_v, Relaxed);
    STYLE.set(Some(style));
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| unsafe {
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
    });
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if h.0.is_null() {
        return;
    }
    let root = GetAncestor(h, GA_ROOTOWNER);
    let id = if root.0.is_null() { h.0 } else { root.0 } as isize;
    RECENT.with(|r| {
        if let Ok(mut r) = r.try_borrow_mut() {
            r.retain(|x| *x != id);
            r.insert(0, id);
            r.truncate(64);
        }
    });
    crate::dock::poke();
}

fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    P.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

pub fn recover() {
    with(|p| {
        if p.gfx.recover() {
            p.pics.clear();
            p.wins.iter_mut().for_each(|w| w.icon = None);
            p.draw();
        }
    });
}

pub fn shutdown() {
    MODE.store(CLOSED, Release);
    if let Some(mut p) = P.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        p.drop_thumbs();
        let h = p.hwnd;
        drop(p);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub fn anim_tick(dt: f32) -> bool {
    with(|p| p.step(dt)).unwrap_or(false)
}

pub fn set_clips(items: Vec<ClipItem>) {
    with(|p| {
        p.clips = items;
        p.clamp();
        p.draw();
    });
}

/// Pano listesini açar. Öğeler uygulamadan gelir.
pub fn open_clip(items: Vec<ClipItem>) {
    if MODE.load(Acquire) != CLIP {
        return;
    }
    ensure();
    with(|p| p.open_clip(items));
}

fn ensure() {
    P.with(|c| {
        let Ok(mut c) = c.try_borrow_mut() else { return };
        if c.is_none() {
            *c = Panel::create();
        }
        if c.is_none() {
            MODE.store(CLOSED, Release);
        }
    });
}

pub fn handle(op: usize, v: isize) -> Out {
    match op {
        OP_SWITCH => {
            ensure();
            with(|p| p.open_switch(v != 0));
            return Out::None;
        }
        OP_CLIP => return Out::OpenClip,
        _ => {}
    }
    // Pencereyi öne getirmek başka süreçlere mesaj gönderir; panel ödünçteyken yapılmaz.
    let mut go = None;
    let out = with(|p| p.op(op, v, &mut go)).unwrap_or(Out::None);
    if let Some(h) = go {
        let last = unsafe { GetLastActivePopup(h) };
        crate::dock::activate(if unsafe { IsWindowVisible(last) }.as_bool() { last } else { h });
    }
    out
}

pub fn paste() {
    let mut k = Vec::new();
    for vk in [0x10u16, 0x11, 0x12, 0x5B, 0x5C] {
        if unsafe { GetAsyncKeyState(vk as i32) } < 0 {
            k.push(key_input(vk, true));
        }
    }
    k.extend([key_input(0x11, false), key_input(0x56, false), key_input(0x56, true), key_input(0x11, true)]);
    send(&k);
}

extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = || {
        let (x, y) = ((lp.0 & 0xffff) as i16 as f32, ((lp.0 >> 16) & 0xffff) as i16 as f32);
        with(|p| {
            let q = (x / p.scale, y / p.scale);
            p.cards.iter().position(|c| contains(c.0, q)).map(|i| (i, contains(p.close_btn(i), q)))
        })
        .flatten()
    };
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if let Some((i, _)) = at() {
                post(OP_HOVER, i as isize);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            match at() {
                Some((i, true)) => post(OP_CLOSE_AT, i as isize),
                Some((i, false)) => post(OP_PICK, i as isize),
                None => {}
            }
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            if let Some((i, _)) = at() {
                post(OP_CLOSE_AT, i as isize);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            post(OP_SCROLL, ((wp.0 >> 16) & 0xffff) as i16 as isize);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == T_SHOW {
                unsafe {
                    let _ = KillTimer(h, T_SHOW);
                }
                with(|p| p.reveal());
            } else {
                ALIVE.store(unsafe { GetTickCount64() }, Relaxed);
                match with(|p| (p.mode, p.fg)) {
                    // Alt'ın bırakıldığı an kaçtıysa (yönetici penceresi, kilit ekranı) burada yakalanır.
                    Some((SWITCH, _)) if unsafe { GetAsyncKeyState(0x12) } >= 0 => {
                        MODE.store(CLOSED, Release);
                        post(OP_COMMIT, 0);
                    }
                    Some((CLIP, fg)) if unsafe { GetForegroundWindow() } != fg => post(OP_CANCEL, 0),
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

fn icon_of(kind: ClipKind) -> char {
    match kind {
        ClipKind::Text => '\u{E8D2}',
        ClipKind::Link => '\u{E71B}',
        ClipKind::Image => '\u{E91B}',
        ClipKind::Files => '\u{E8B7}',
    }
}

/// Pencereleri en son kullanılandan başlayarak sıralar; hiç öne gelmemişler sona kalır.
fn by_recent<T>(v: &mut [T], recent: &[isize], id: impl Fn(&T) -> isize) {
    v.sort_by_key(|x| recent.iter().position(|r| *r == id(x)).unwrap_or(usize::MAX));
}

/// Kartları satırlara dizer: (satır, x, genişlik) ve en geniş satır.
fn flow(widths: &[f32], gap: f32, max: f32) -> (Vec<(usize, f32)>, Vec<f32>) {
    let (mut out, mut rows) = (Vec::new(), vec![0.0f32]);
    for w in widths {
        let cur = rows.last_mut().unwrap();
        let x = if *cur > 0.0 { *cur + gap } else { 0.0 };
        if x + w > max && *cur > 0.0 {
            rows.push(*w);
            out.push((rows.len() - 1, 0.0));
        } else {
            *cur = x + w;
            out.push((rows.len() - 1, x));
        }
    }
    (out, rows)
}

impl Panel {
    const PAD: f32 = 16.0;
    const FOOT: f32 = 34.0;
    const ROW: f32 = 46.0;
    const VIEW: f32 = 8.0 * Self::ROW;

    fn create() -> Option<Panel> {
        unsafe {
            let hinst: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(Into::into).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst,
                lpszClassName: w!("AdaPanel"),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("AdaPanel"), w!("Ada Panel"), WS_POPUP, 0, 0, 100, 100, None, None, hinst, None).ok()?;
            let mut gfx = Gfx::new(h, 100, 100, 96.0).ok()?;
            gfx.sync = 0;
            Some(Panel {
                hwnd: h,
                gfx,
                style: STYLE.get()?,
                mode: CLOSED,
                visible: false,
                scale: 1.0,
                size: (100.0, 100.0),
                wins: Vec::new(),
                clips: Vec::new(),
                pics: HashMap::new(),
                query: String::new(),
                filter: 0,
                sel: 0,
                scroll: 0.0,
                cards: Vec::new(),
                thumbs: Vec::new(),
                hl: Rect::default(),
                open_t: 1.0,
                dirty: false,
                fg: HWND::default(),
                mouse0: (0, 0),
            })
        }
    }

    fn begin(&mut self, mode: u8) {
        self.drop_thumbs();
        self.mode = mode;
        self.visible = false;
        self.query.clear();
        self.filter = 0;
        self.sel = 0;
        self.scroll = 0.0;
        self.cards.clear();
        if let Some(s) = STYLE.get() {
            self.style = s;
        }
        unsafe {
            self.fg = GetForegroundWindow();
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            self.mouse0 = (p.x, p.y);
            ALIVE.store(GetTickCount64(), Relaxed);
            SetTimer(self.hwnd, T_BEAT, 100, None);
        }
    }

    fn open_switch(&mut self, back: bool) {
        self.begin(SWITCH);
        let mut list = crate::dock::app_windows(self.hwnd);
        RECENT.with(|r| by_recent(&mut list, &r.borrow(), |w| w.hwnd.0 as isize));
        self.wins = list
            .into_iter()
            .take(30)
            .map(|w| {
                let min = unsafe { IsIconic(w.hwnd) }.as_bool();
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(w.hwnd, &mut r) };
                let aspect = if min { 1.5 } else { (r.right - r.left).max(1) as f32 / (r.bottom - r.top).max(1) as f32 };
                Win { hwnd: w.hwnd, title: crate::dock::title(w.hwnd), icon: crate::dock::icon_for(&self.gfx, &w), app: w.name, min, aspect }
            })
            .collect();
        let n = self.wins.len();
        if n > 0 {
            // İlk pencere şu an öndeyse ikincisi seçilir; masaüstündeyken ilk pencere.
            let first_is_front = self.wins[0].hwnd == self.fg || unsafe { GetAncestor(self.fg, GA_ROOTOWNER) } == self.wins[0].hwnd;
            self.sel = if back { n - 1 } else { (first_is_front as usize).min(n - 1) };
        }
        unsafe {
            SetTimer(self.hwnd, T_SHOW, SHOW_DELAY, None);
        }
    }

    fn open_clip(&mut self, items: Vec<ClipItem>) {
        self.begin(CLIP);
        self.clips = items;
        self.pics.clear();
        self.reveal();
    }

    fn reveal(&mut self) {
        if self.mode == CLOSED || self.visible {
            return;
        }
        self.visible = true;
        self.open_t = 0.0;
        self.layout();
        self.hl = self.cards.get(self.sel).map(|c| c.0).unwrap_or_default();
        self.draw();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        crate::dockpop::request_anim();
    }

    fn close(&mut self) {
        self.drop_thumbs();
        self.mode = CLOSED;
        self.visible = false;
        self.wins.clear();
        self.clips.clear();
        self.pics.clear();
        self.cards.clear();
        MODE.store(CLOSED, Release);
        unsafe {
            let _ = KillTimer(self.hwnd, T_BEAT);
            let _ = KillTimer(self.hwnd, T_SHOW);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn drop_thumbs(&mut self) {
        for t in self.thumbs.drain(..) {
            unsafe {
                let _ = DwmUnregisterThumbnail(t);
            }
        }
    }

    /// Aramaya uyan öğelerin sıraları.
    fn matches(&self) -> Vec<usize> {
        let q = crate::search::fold(&self.query);
        if self.mode == SWITCH {
            return (0..self.wins.len()).filter(|i| q.is_empty() || crate::search::fold(&format!("{} {}", self.wins[*i].app, self.wins[*i].title)).contains(&q)).collect();
        }
        let mut v: Vec<usize> = (0..self.clips.len())
            .filter(|i| {
                let c = &self.clips[*i];
                let kind = match self.filter {
                    1 => c.kind == ClipKind::Text,
                    2 => c.kind == ClipKind::Link,
                    3 => c.kind == ClipKind::Image,
                    4 => c.kind == ClipKind::Files,
                    _ => true,
                };
                kind && (q.is_empty() || (!c.secret && crate::search::fold(&format!("{} {}", c.text, c.files.join(" "))).contains(&q)))
            })
            .collect();
        v.sort_by_key(|i| !self.clips[*i].pinned);
        v
    }

    fn clamp(&mut self) {
        self.sel = self.sel.min(self.matches().len().saturating_sub(1));
    }

    fn op(&mut self, op: usize, v: isize, go: &mut Option<HWND>) -> Out {
        if self.mode == CLOSED {
            return Out::None;
        }
        let m = self.matches();
        let n = m.len();
        let clip_id = |p: &Panel, i: usize| m.get(i).map(|k| p.clips[*k].id);
        match op {
            OP_CANCEL => {
                // Esc önce aramayı siler, boşken kapatır.
                if v == 1 && !self.query.is_empty() {
                    self.query.clear();
                    self.sel = 0;
                } else {
                    self.close();
                    return Out::None;
                }
            }
            OP_COMMIT | OP_PICK => {
                let i = if op == OP_PICK { v as usize } else { self.sel };
                if self.mode == SWITCH {
                    *go = m.get(i).map(|k| self.wins[*k].hwnd);
                    self.close();
                    return Out::None;
                }
                let id = clip_id(self, i);
                self.close();
                return id.map(Out::Paste).unwrap_or(Out::None);
            }
            OP_NEXT if n > 0 => self.sel = (self.sel + 1) % n,
            OP_PREV if n > 0 => self.sel = (self.sel + n - 1) % n,
            OP_UP | OP_DOWN if n > 0 => {
                if self.mode == CLIP {
                    self.sel = if op == OP_UP { (self.sel + n - 1) % n } else { (self.sel + 1) % n };
                } else {
                    self.sel = self.neighbour(op == OP_DOWN);
                }
            }
            OP_HOVER => {
                let mut p = POINT::default();
                let _ = unsafe { GetCursorPos(&mut p) };
                // Panel imlecin altında açılınca gelen sahte hareket seçimi değiştirmesin.
                if (p.x, p.y) == self.mouse0 || v as usize == self.sel {
                    return Out::None;
                }
                self.mouse0 = (p.x, p.y);
                self.sel = (v as usize).min(n.saturating_sub(1));
                self.dirty = true;
                crate::dockpop::request_anim();
                return Out::None;
            }
            OP_DELETE | OP_CLOSE_AT => {
                let i = if op == OP_CLOSE_AT { v as usize } else { self.sel };
                if self.mode == CLIP {
                    return clip_id(self, i).map(Out::Delete).unwrap_or(Out::None);
                }
                if let Some(k) = m.get(i) {
                    let w = self.wins.remove(*k);
                    unsafe {
                        let _ = PostMessageW(w.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                self.clamp();
            }
            OP_PIN => return clip_id(self, self.sel).map(Out::Pin).unwrap_or(Out::None),
            OP_FILTER => {
                self.filter = (self.filter as isize + v).rem_euclid(5) as u8;
                self.sel = 0;
                self.scroll = 0.0;
            }
            OP_BACK => {
                if v != 0 {
                    self.query.clear();
                } else {
                    self.query.pop();
                }
                self.sel = 0;
            }
            OP_SCROLL => {
                if self.mode == CLIP {
                    self.scroll -= v as f32 / 120.0 * Self::ROW * 2.0;
                } else if n > 0 {
                    self.sel = if v > 0 { (self.sel + n - 1) % n } else { (self.sel + 1) % n };
                }
                self.layout();
                self.draw();
                return Out::None;
            }
            OP_KEY => {
                let vk = v as u32;
                let digit = match vk {
                    0x31..=0x39 => Some((vk - 0x31) as usize),
                    0x61..=0x69 => Some((vk - 0x61) as usize),
                    _ => None,
                };
                if let (Some(d), true) = (digit, self.query.is_empty()) {
                    return if d < n { self.op(OP_PICK, d as isize, go) } else { Out::None };
                }
                if let Some(c) = char_of(vk, self.fg) {
                    if !(c == ' ' && self.query.is_empty()) {
                        self.query.push(c);
                        self.sel = 0;
                        self.scroll = 0.0;
                        // Yazmaya başlayan kısa basış değildir.
                        self.reveal();
                    }
                }
            }
            _ => {}
        }
        if self.mode == CLIP && matches!(op, OP_UP | OP_DOWN | OP_KEY | OP_BACK | OP_FILTER | OP_CANCEL) {
            let y = self.sel as f32 * Self::ROW;
            self.scroll = self.scroll.clamp((y + Self::ROW - Self::VIEW).max(0.0), y);
        }
        if self.visible {
            self.layout();
            self.draw();
            crate::dockpop::request_anim();
        }
        Out::None
    }

    /// Alt+Tab ızgarasında bir üst/alt satırdaki en yakın kart.
    fn neighbour(&self, down: bool) -> usize {
        let Some(cur) = self.cards.get(self.sel).map(|c| c.0) else { return self.sel };
        let cx = (cur.left + cur.right) / 2.0;
        self.cards
            .iter()
            .enumerate()
            .filter(|(_, c)| if down { c.0.top > cur.top + 1.0 } else { c.0.top < cur.top - 1.0 })
            .min_by_key(|(_, c)| (((c.0.top - cur.top).abs() * 1000.0) as i64, ((c.0.left + c.0.right) / 2.0 - cx).abs() as i64))
            .map(|x| x.0)
            .unwrap_or(self.sel)
    }

    fn close_btn(&self, i: usize) -> Rect {
        let c = self.cards.get(i).map(|c| c.0).unwrap_or_default();
        if self.mode == CLIP { Rect::default() } else { rect(c.right - 28.0, c.top + 6.0, 22.0, 22.0) }
    }

    fn layout(&mut self) {
        let (mx, my) = self.mouse0;
        let mon = crate::platform::monitor_rect_at(mx, my);
        let s = crate::platform::monitor_dpi_at(mx, my).max(96) as f32 / 96.0;
        self.scale = s;
        let (mw, mh) = ((mon.right - mon.left) as f32 / s, (mon.bottom - mon.top) as f32 / s);
        let m = self.matches();
        self.cards.clear();
        if self.mode == CLIP {
            let w = 440.0f32.min(mw - 40.0);
            self.scroll = self.scroll.clamp(0.0, (m.len() as f32 * Self::ROW - Self::VIEW).max(0.0));
            self.size = (w, 58.0 + Self::VIEW + Self::FOOT + 6.0);
            for i in 0..m.len() {
                let r = rect(10.0, 58.0 + i as f32 * Self::ROW - self.scroll, w - 20.0, Self::ROW - 2.0);
                self.cards.push((r, r));
            }
        } else {
            let mut th = 138.0f32;
            loop {
                let ws: Vec<f32> = m.iter().map(|k| (th * self.wins[*k].aspect).clamp(th * 0.8, th * 1.9) + 16.0).collect();
                let (pos, rows) = flow(&ws, 8.0, mw * 0.84);
                let ch = th + 42.0;
                let h = rows.len() as f32 * (ch + 8.0) - 8.0;
                if h > mh * 0.74 && th > 56.0 {
                    th *= 0.85;
                    continue;
                }
                let inner = rows.iter().copied().fold(320.0f32, f32::max);
                self.size = (inner + Self::PAD * 2.0, h.max(ch) + Self::PAD + 8.0 + Self::FOOT);
                for (i, (row, x)) in pos.iter().enumerate() {
                    let left = Self::PAD + (inner - rows[*row]) / 2.0 + x;
                    let c = rect(left, Self::PAD + *row as f32 * (ch + 8.0), ws[i], ch);
                    let (bw, a) = (ws[i] - 16.0, self.wins[m[i]].aspect);
                    let (iw, ih) = if bw / a <= th { (bw, bw / a) } else { (th * a, th) };
                    self.cards.push((c, rect(c.left + 8.0 + (bw - iw) / 2.0, c.top + 34.0 + (th - ih) / 2.0, iw, ih)));
                }
                break;
            }
        }
        let (pw, ph) = ((self.size.0 * s).ceil() as i32, (self.size.1 * s).ceil() as i32);
        let _ = self.gfx.resize(pw as u32, ph as u32, 96.0 * s);
        let (x, y) = (mon.left + (mon.right - mon.left - pw) / 2, mon.top + (mon.bottom - mon.top - ph) / 2);
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, pw, ph, SWP_NOACTIVATE);
        }
        for (i, v) in [x, y, x + pw, y + ph].into_iter().enumerate() {
            AREA[i].store(v, Relaxed);
        }
        if self.mode == SWITCH {
            self.place_thumbs(&m);
        }
    }

    fn place_thumbs(&mut self, m: &[usize]) {
        self.drop_thumbs();
        for (i, k) in m.iter().enumerate() {
            let w = &self.wins[*k];
            if w.min {
                continue;
            }
            let r = self.cards[i].1;
            let s = self.scale;
            unsafe {
                let Ok(id) = DwmRegisterThumbnail(self.hwnd, w.hwnd) else { continue };
                let p = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                    rcDestination: RECT { left: (r.left * s).round() as i32, top: (r.top * s).round() as i32, right: (r.right * s).round() as i32, bottom: (r.bottom * s).round() as i32 },
                    opacity: 255,
                    fVisible: TRUE,
                    fSourceClientAreaOnly: FALSE,
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(id, &p);
                self.thumbs.push(id);
            }
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        if !self.visible {
            return false;
        }
        let mut busy = false;
        if self.open_t < 1.0 {
            self.open_t = (self.open_t + dt / 0.12).min(1.0);
            busy = true;
        }
        if let Some(t) = self.cards.get(self.sel).map(|c| c.0) {
            let k = 1.0 - (-dt * 26.0).exp();
            let h = &mut self.hl;
            let far = (t.left - h.left).abs() + (t.top - h.top).abs() + (t.right - h.right).abs() + (t.bottom - h.bottom).abs();
            if far > 0.5 {
                for (a, b) in [(&mut h.left, t.left), (&mut h.top, t.top), (&mut h.right, t.right), (&mut h.bottom, t.bottom)] {
                    *a += (b - *a) * k;
                }
                busy = true;
            } else {
                *h = t;
            }
        }
        if busy || std::mem::take(&mut self.dirty) {
            self.draw();
        }
        busy
    }

    fn draw(&mut self) {
        if !self.visible {
            return;
        }
        let (w, h) = self.size;
        let st = self.style;
        let text = if st.dark { st.ink } else { [0.08; 3] };
        self.gfx.begin();
        self.gfx.alpha = 1.0 - (1.0 - self.open_t).powi(3);
        let body = inset(rect(0.0, 0.0, w, h), 1.0);
        self.gfx.fill_rr(body, 20.0, rgba(st.glass.map(|v| v * if st.dark { 0.85 } else { 1.0 }), 0.96));
        self.gfx.stroke_rr(inset(body, 0.5), 20.0, rgba(text, 0.12), 1.0);
        let m = self.matches();
        if self.mode == CLIP {
            self.draw_clips(&m, text);
        } else {
            self.draw_switch(&m, text);
        }
        let _ = self.gfx.end();
    }

    fn footer(&mut self, hint: &str, text: [f32; 3]) {
        let (w, h) = self.size;
        let r = rect(Self::PAD + 4.0, h - Self::FOOT, w - Self::PAD * 2.0 - 8.0, Self::FOOT - 4.0);
        self.gfx.text(hint, r, 11.0, 400, rgba(text, 0.5), Align::Center);
    }

    fn draw_switch(&mut self, m: &[usize], text: [f32; 3]) {
        let acc = self.style.accent;
        if m.is_empty() {
            let (w, h) = self.size;
            self.gfx.text(if self.query.is_empty() { "Açık pencere yok" } else { "Eşleşen pencere yok" }, rect(0.0, 0.0, w, h - Self::FOOT), 13.0, 500, rgba(text, 0.55), Align::Center);
        } else {
            self.gfx.fill_rr(self.hl, 12.0, rgba(acc, 0.24));
            self.gfx.stroke_rr(inset(self.hl, 0.75), 12.0, rgba(acc, 0.95), 1.5);
        }
        for (i, k) in m.iter().enumerate() {
            let (c, t) = self.cards[i];
            let win = &self.wins[*k];
            let (icon, title, min) = (win.icon.clone(), win.title.clone(), win.min);
            if let Some(b) = &icon {
                self.gfx.image(b, rect(c.left + 9.0, c.top + 8.0, 18.0, 18.0));
            }
            let sel = i == self.sel;
            let tr = rect(c.left + 33.0, c.top + 4.0, c.right - c.left - if sel { 66.0 } else { 41.0 }, 26.0);
            self.gfx.text_raw(&title, tr, 12.0, if sel { 600 } else { 500 }, rgba(text, if sel { 1.0 } else { 0.8 }), Align::Left);
            if sel {
                let x = self.close_btn(i);
                self.gfx.fill_rr(x, 7.0, rgba(text, 0.12));
                self.gfx.icon('\u{E711}', x, 9.0, rgba(text, 0.9));
            }
            if min {
                self.gfx.fill_rr(t, 8.0, rgba(text, 0.06));
                if let Some(b) = &icon {
                    let (cx, cy) = ((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0);
                    self.gfx.image(b, rect(cx - 20.0, cy - 20.0, 40.0, 40.0));
                }
            } else {
                self.gfx.punch(t, 8.0);
            }
        }
        if self.query.is_empty() {
            self.footer("Yaz: süz  ·  1–9: git  ·  Del: kapat", text);
        } else {
            let q = format!("\u{201C}{}\u{201D}", self.query);
            let (w, h) = self.size;
            self.gfx.text_raw(&q, rect(0.0, h - Self::FOOT, w, Self::FOOT - 4.0), 13.0, 600, rgba(acc, 1.0), Align::Center);
        }
    }

    fn draw_clips(&mut self, m: &[usize], text: [f32; 3]) {
        let (w, h) = self.size;
        let acc = self.style.accent;
        let sr = rect(14.0, 12.0, w - 28.0, 36.0);
        self.gfx.fill_rr(sr, 18.0, rgba(text, 0.07));
        self.gfx.stroke_rr(inset(sr, 0.5), 18.0, rgba(acc, if self.query.is_empty() { 0.25 } else { 0.8 }), 1.0);
        self.gfx.icon('\u{E721}', rect(sr.left + 10.0, sr.top, 22.0, 36.0), 13.0, rgba(text, 0.6));
        let tr = rect(sr.left + 38.0, sr.top, w - 170.0, 36.0);
        if self.query.is_empty() {
            self.gfx.text("Kopyaladıklarında ara", tr, 12.5, 400, rgba(text, 0.45), Align::Left);
        } else {
            let q = self.query.clone();
            self.gfx.text_raw(&q, tr, 13.0, 550, rgba(text, 0.95), Align::Left);
        }
        let name = ["Tümü", "Metin", "Bağlantı", "Görsel", "Dosya"][self.filter as usize % 5];
        self.gfx.text(name, rect(sr.right - 90.0, sr.top, 78.0, 36.0), 11.5, 600, rgba(acc, 1.0), Align::Right);
        let view = rect(0.0, 56.0, w, Self::VIEW + 2.0);
        if m.is_empty() {
            self.gfx.text(if self.clips.is_empty() { "Henüz bir şey kopyalamadın" } else { "Eşleşen kopya yok" }, view, 12.5, 500, rgba(text, 0.5), Align::Center);
        }
        self.gfx.clip(view);
        if !m.is_empty() {
            self.gfx.fill_rr(self.hl, 11.0, rgba(acc, 0.22));
        }
        for (i, k) in m.iter().enumerate() {
            let c = self.cards[i].0;
            if c.bottom < view.top || c.top > view.bottom {
                continue;
            }
            let it = self.clips[*k].clone();
            let box_ = rect(c.left + 8.0, c.top + 5.0, 34.0, 34.0);
            let pic = if it.kind == ClipKind::Image { self.pics.entry(it.id).or_insert_with(|| self.gfx.bitmap_from_file(&it.img, 96)).clone() } else { None };
            match pic {
                Some((b, iw, ih)) => self.gfx.image_cover(&b, iw, ih, box_, 7.0),
                None => {
                    self.gfx.fill_rr(box_, 9.0, rgba(text, 0.07));
                    self.gfx.icon(if it.secret { '\u{E72E}' } else { icon_of(it.kind) }, box_, 14.0, rgba(text, 0.75));
                }
            }
            let line = if it.secret {
                "••••••••".to_string()
            } else {
                match it.kind {
                    ClipKind::Files => it.files.iter().map(|f| f.rsplit('\\').next().unwrap_or(f)).collect::<Vec<_>>().join(", "),
                    ClipKind::Image => format!("{} · {}", crate::i18n::trs("Görsel"), it.text),
                    _ => it.text.split_whitespace().take(40).collect::<Vec<_>>().join(" "),
                }
            };
            self.gfx.text_raw(&line, rect(c.left + 52.0, c.top + 3.0, c.right - c.left - 96.0, 22.0), 12.5, 500, rgba(text, 0.95), Align::Left);
            self.gfx.text(&crate::pages::ago(it.time), rect(c.left + 52.0, c.top + 23.0, 200.0, 16.0), 10.5, 400, rgba(text, 0.5), Align::Left);
            if it.pinned {
                self.gfx.icon('\u{E840}', rect(c.right - 48.0, c.top, 20.0, Self::ROW - 2.0), 11.0, rgba(acc, 1.0));
            }
            if i < 9 && self.query.is_empty() {
                self.gfx.text_raw(&(i + 1).to_string(), rect(c.right - 28.0, c.top, 18.0, Self::ROW - 2.0), 11.0, 600, rgba(text, 0.4), Align::Center);
            }
        }
        self.gfx.unclip();
        self.gfx.line(0.0, h - Self::FOOT - 2.0, w, h - Self::FOOT - 2.0, rgba(text, 0.07), 1.0);
        self.footer("Enter: yapıştır  ·  Tab: tür  ·  Ctrl+P: sabitle  ·  Del: sil", text);
    }
}

/// Tuşu, yazılan uygulamanın klavye düzenine göre harfe çevirir.
fn char_of(vk: u32, fg: HWND) -> Option<char> {
    if vk == 0x20 {
        return Some(' ');
    }
    let c = unsafe {
        let tid = GetWindowThreadProcessId(fg, None);
        MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, GetKeyboardLayout(tid))
    };
    // En üst bit ölü tuştur (^ gibi); tek başına harf üretmez.
    let c = char::from_u32(c).filter(|c| !c.is_control() && *c != '\0')?;
    Some(match c {
        'I' => 'ı',
        'İ' => 'i',
        c => c.to_lowercase().next().unwrap_or(c),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn son_kullanilan_once() {
        let mut v = vec![10isize, 20, 30, 40];
        by_recent(&mut v, &[30, 99, 10], |x| *x);
        assert_eq!(v, [30, 10, 20, 40]);
    }

    #[test]
    fn kartlar_satira_sigar() {
        let (pos, rows) = flow(&[100.0, 100.0, 100.0], 10.0, 215.0);
        assert_eq!(pos, [(0, 0.0), (0, 110.0), (1, 0.0)]);
        assert_eq!(rows, [210.0, 100.0]);
        // Tek kart ekrandan genişse bile yerleşir, sonsuz döngü olmaz.
        assert_eq!(flow(&[500.0], 10.0, 215.0).1, [500.0]);
    }

    #[test]
    fn basili_tus_izlenir() {
        set_held(0x56, true);
        assert!(held(0x56) && !held(0x57));
        set_held(0x56, false);
        assert!(!held(0x56));
    }

    #[test]
    fn basili_enter_yapistirdiktan_sonra_sizmaz() {
        const ENTER: u32 = 0x0D;
        ALIVE.store(unsafe { GetTickCount64() }, Relaxed);
        MODE.store(CLIP, Release);
        assert!(on_key(true, ENTER));
        MODE.store(CLOSED, Release);
        assert!(on_key(true, ENTER) && on_key(true, ENTER));
        assert!(on_key(false, ENTER));
        // Yeni basış uygulamanındır.
        assert!(!on_key(true, ENTER) && !on_key(false, ENTER));
        // Bırakma olayı kaybolduysa (kilit ekranı gibi) tuş ölü kalmaz.
        set_held(ENTER, true);
        EATEN.store(0, Relaxed);
        assert!(!on_key(true, ENTER) && !on_key(false, ENTER));
    }

    /// Elle bakmak için: `ADA_GORUNTU=klasör cargo test panel_goruntusu -- --ignored`
    #[test]
    #[ignore]
    fn panel_goruntusu() {
        use windows::Win32::Graphics::Gdi::*;
        let dir = std::env::var("ADA_GORUNTU").unwrap();
        let shot = |name: &str| unsafe {
            for _ in 0..30 {
                with(|p| p.step(0.016));
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            let a: Vec<i32> = AREA.iter().map(|v| v.load(Relaxed)).collect();
            let (w, h) = (a[2] - a[0], a[3] - a[1]);
            let (sc, dc) = (GetDC(None), CreateCompatibleDC(None));
            let bmp = CreateCompatibleBitmap(sc, w, h);
            let old = SelectObject(dc, bmp);
            BitBlt(dc, 0, 0, w, h, sc, a[0], a[1], SRCCOPY).unwrap();
            let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u8; (w * h * 4) as usize];
            GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
            px.chunks_mut(4).for_each(|p| p[3] = 255);
            SelectObject(dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(dc);
            ReleaseDC(None, sc);
            assert!(crate::img::save_png(&format!("{dir}/{name}.png"), w as u32, h as u32, &px));
        };
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = windows::Win32::System::Ole::OleInitialize(None);
        }
        STYLE.set(Some(Style { glass: [0.13, 0.10, 0.08], ink: [1.0; 3], accent: [0.90, 0.55, 0.25], dark: true }));
        ensure();
        let t = std::time::Instant::now();
        with(|p| p.open_switch(false));
        println!("pencere listesi: {} ms, {} pencere", t.elapsed().as_millis(), with(|p| p.wins.len()).unwrap());
        with(|p| p.reveal());
        shot("alttab");
        with(|p| p.close());
        let now = chrono::Local::now().timestamp();
        let mk = |id, kind, text: &str, pinned, secret| ClipItem { id, kind, text: text.into(), pinned, secret, time: now - id as i64 * 400, ..Default::default() };
        let mut v = vec![
            mk(1, ClipKind::Text, "Yarın saat üçte dişçi randevusu var, unutma", false, false),
            mk(2, ClipKind::Link, "https://github.com/aso6060/ada", true, false),
            mk(3, ClipKind::Text, "gizli", false, true),
            mk(4, ClipKind::Files, "", false, false),
        ];
        v[3].files = vec!["C:\\a\\rapor.pdf".into(), "C:\\a\\butce.xlsx".into()];
        MODE.store(CLIP, Release);
        open_clip(v);
        shot("winv");
        assert!(matches!(handle(OP_DOWN, 0), Out::None));
        assert!(matches!(handle(OP_COMMIT, 0), Out::Paste(1)));
        assert_eq!(MODE.load(Acquire), CLOSED);
        shutdown();
        crate::gfx::shutdown();
    }
}
