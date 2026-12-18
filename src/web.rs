use std::cell::RefCell;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

struct View {
    key: String,
    ctrl: ICoreWebView2Controller,
    wv: ICoreWebView2,
}

#[derive(Default)]
struct Web {
    host: HWND,
    env: Option<ICoreWebView2Environment>,
    env_pending: bool,
    views: Vec<View>,
    creating: Vec<(String, String)>,
    current: Option<String>,
    rect: (i32, i32, i32, i32, i32),
    visible: bool,
    error: Option<String>,
    bg: (u8, u8, u8),
    dark: bool,
}

thread_local! {
    static WEB: RefCell<Web> = RefCell::new(Web::default());
}

pub fn available() -> bool {
    unsafe {
        let mut v = PWSTR::null();
        let ok = GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut v).is_ok() && !v.is_null();
        if !v.is_null() {
            windows::Win32::System::Com::CoTaskMemFree(Some(v.0 as *const _));
        }
        ok
    }
}

extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_ACTIVATE as isize),
            WM_SETFOCUS => {
                focus_current();
                LRESULT(0)
            }
            WM_ACTIVATE if (wp.0 & 0xffff) != 0 => {
                focus_current();
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ERASEBKGND => LRESULT(1),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn ensure_host(owner: HWND) -> HWND {
    WEB.with(|w| {
        let mut w = w.borrow_mut();
        if !w.host.0.is_null() {
            return w.host;
        }
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default();
            let class = w!("AdaWeb");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(host_proc),
                hInstance: hinst,
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: CreateSolidBrush(COLORREF(0x00141016)),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            w.host = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, class, w!("Ada web"), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, owner, None, hinst, None).unwrap_or_default();
        }
        w.host
    })
}

fn create_env() {
    let dir = crate::config::data_dir().join("web");
    let _ = std::fs::create_dir_all(&dir);
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
        let pending = WEB.with(|w| {
            let mut w = w.borrow_mut();
            w.env_pending = false;
            match (res, env) {
                (Ok(()), Some(e)) => {
                    w.env = Some(e);
                    std::mem::take(&mut w.creating)
                }
                (r, _) => {
                    w.error = Some(format!("Web görünümü açılamadı ({})", r.err().map(|e| e.message()).unwrap_or_default()));
                    Vec::new()
                }
            }
        });
        for (k, u) in pending {
            create_view(&k, &u);
        }
        crate::notify();
        Ok(())
    }));
    unsafe {
        if let Err(e) = CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(dir.as_os_str()), None, &handler) {
            WEB.with(|w| {
                let mut w = w.borrow_mut();
                w.env_pending = false;
                w.error = Some(format!("WebView2 bulunamadı: {}", e.message()));
            });
        }
    }
}

fn create_view(key: &str, url: &str) {
    let (env, host) = WEB.with(|w| {
        let mut w = w.borrow_mut();
        if !w.creating.iter().any(|c| c.0 == key) {
            w.creating.push((key.to_string(), url.to_string()));
        }
        (w.env.clone(), w.host)
    });
    let Some(env) = env else { return };
    let k = key.to_string();
    let u = url.to_string();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |res, ctrl| {
        WEB.with(|w| w.borrow_mut().creating.retain(|c| c.0 != k));
        let Some(ctrl) = ctrl.filter(|_| res.is_ok()) else {
            WEB.with(|w| w.borrow_mut().error = Some("Sayfa açılamadı".into()));
            return Ok(());
        };
        unsafe {
            let wv = ctrl.CoreWebView2()?;
            let (bg, dark, rect) = WEB.with(|w| {
                let w = w.borrow();
                (w.bg, w.dark, w.rect)
            });
            if let Ok(c2) = ctrl.cast::<ICoreWebView2Controller2>() {
                let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: bg.0, G: bg.1, B: bg.2 });
            }
            if let Ok(s) = wv.Settings() {
                let _ = s.SetIsStatusBarEnabled(false);
                let _ = s.SetAreDevToolsEnabled(false);
            }
            let nw = NewWindowRequestedEventHandler::create(Box::new(|sender, args| {
                if let (Some(wv), Some(a)) = (sender, args) {
                    let mut p = PWSTR::null();
                    if a.Uri(&mut p).is_ok() && !p.is_null() {
                        let uri = p.to_string().unwrap_or_default();
                        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                        if !uri.is_empty() && uri != "about:blank" {
                            let _ = a.SetHandled(true);
                            let _ = wv.Navigate(&HSTRING::from(uri));
                        }
                    }
                }
                Ok(())
            }));
            let mut tok = windows::Win32::System::WinRT::EventRegistrationToken::default();
            let _ = wv.add_NewWindowRequested(&nw, &mut tok);
            if let Ok(w13) = wv.cast::<ICoreWebView2_13>() {
                if let Ok(p) = w13.Profile() {
                    let _ = p.SetPreferredColorScheme(if dark { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK } else { COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT });
                }
            }
            let _ = ctrl.SetBounds(RECT { left: 0, top: 0, right: rect.2.max(10), bottom: rect.3.max(10) });
            fit_zoom(&k, &ctrl, host, rect.2.max(10));
            let _ = wv.Navigate(&HSTRING::from(u.as_str()));
            WEB.with(|w| {
                let mut w = w.borrow_mut();
                let cur = w.current.clone();
                let _ = ctrl.SetIsVisible(cur.as_deref() == Some(k.as_str()));
                w.views.push(View { key: k.clone(), ctrl, wv });
            });
        }
        crate::notify();
        Ok(())
    }));
    unsafe {
        let _ = env.CreateCoreWebView2Controller(host, &handler);
    }
}

const MIN_CSS_W: f64 = 1000.0;

fn fit_zoom(key: &str, ctrl: &ICoreWebView2Controller, host: HWND, w: i32) {
    let zoom = if key.starts_with("music:") {
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(host) }.max(96) as f64 / 96.0;
        ((w as f64 / dpi) / MIN_CSS_W).clamp(0.5, 1.0)
    } else {
        1.0
    };
    unsafe {
        let _ = ctrl.SetZoomFactor(zoom);
    }
}

pub fn show(owner: HWND, key: &str, url: &str, x: i32, y: i32, w: i32, h: i32, radius: i32, bg: [f32; 3], dark: bool) {
    let host = ensure_host(owner);
    let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    let (need_env, need_view, rect_changed, was_visible, switched) = WEB.with(|wb| {
        let mut wb = wb.borrow_mut();
        wb.bg = (to8(bg[0]), to8(bg[1]), to8(bg[2]));
        wb.dark = dark;
        let has = wb.views.iter().any(|v| v.key == key) || wb.creating.iter().any(|c| c.0 == key);
        let r = (x, y, w, h, radius);
        let changed = wb.rect != r;
        wb.rect = r;
        let switched = wb.current.as_deref() != Some(key);
        wb.current = Some(key.to_string());
        (wb.env.is_none() && !wb.env_pending, !has, changed, wb.visible, switched)
    });
    if need_env {
        WEB.with(|wb| {
            let mut wb = wb.borrow_mut();
            wb.env_pending = true;
            wb.error = None;
            wb.creating.push((key.to_string(), url.to_string()));
        });
        create_env();
    } else if need_view {
        let ready = WEB.with(|wb| wb.borrow().env.is_some());
        if ready {
            create_view(key, url);
        } else {
            WEB.with(|wb| wb.borrow_mut().creating.push((key.to_string(), url.to_string())));
        }
    }
    unsafe {
        if rect_changed || !was_visible {
            let _ = SetWindowPos(host, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius, radius);
            SetWindowRgn(host, rgn, true);
            WEB.with(|wb| {
                for v in &wb.borrow().views {
                    let _ = v.ctrl.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h });
                    fit_zoom(&v.key, &v.ctrl, host, w);
                }
            });
        }
        if switched || !was_visible {
            WEB.with(|wb| {
                for v in &wb.borrow().views {
                    let _ = v.ctrl.SetIsVisible(v.key == key);
                }
            });
        }
    }
    WEB.with(|wb| wb.borrow_mut().visible = true);
}

fn focus_current() {
    let ctrl = WEB.with(|w| {
        let Ok(w) = w.try_borrow() else { return None };
        let cur = w.current.clone()?;
        w.views.iter().find(|v| v.key == cur).map(|v| v.ctrl.clone())
    });
    if let Some(c) = ctrl {
        unsafe {
            let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

pub fn contains(x: i32, y: i32) -> bool {
    WEB.with(|w| {
        let w = w.borrow();
        w.visible && x >= w.rect.0 && y >= w.rect.1 && x < w.rect.0 + w.rect.2 && y < w.rect.1 + w.rect.3
    })
}

pub fn forward_wheel(msg: u32, wp: WPARAM, lp: LPARAM) {
    unsafe {
        let pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
        let target = WindowFromPoint(pt);
        let host = WEB.with(|w| w.borrow().host);
        if !target.0.is_null() && (target == host || IsChild(host, target).as_bool()) {
            let _ = PostMessageW(target, msg, wp, lp);
        }
    }
}

pub fn hide() {
    WEB.with(|wb| {
        let mut wb = wb.borrow_mut();
        if wb.visible {
            wb.visible = false;
            unsafe {
                let _ = ShowWindow(wb.host, SW_HIDE);
            }
        }
    });
}

pub fn visible() -> bool {
    WEB.with(|wb| wb.borrow().visible)
}

pub fn host() -> HWND {
    WEB.with(|wb| wb.borrow().host)
}

pub fn error() -> Option<String> {
    WEB.with(|wb| wb.borrow().error.clone())
}

pub fn ready(key: &str) -> bool {
    WEB.with(|wb| wb.borrow().views.iter().any(|v| v.key == key))
}

pub fn is_open(key: &str) -> bool {
    WEB.with(|wb| {
        let wb = wb.borrow();
        wb.views.iter().any(|v| v.key == key) || wb.creating.iter().any(|c| c.0 == key)
    })
}

fn with_view<R>(key: &str, f: impl FnOnce(&View) -> R) -> Option<R> {
    WEB.with(|wb| wb.borrow().views.iter().find(|v| v.key == key).map(f))
}

pub fn navigate(key: &str, url: &str) {
    with_view(key, |v| unsafe {
        let _ = v.wv.Navigate(&HSTRING::from(url));
    });
}

pub fn back(key: &str) {
    with_view(key, |v| unsafe {
        let mut b = BOOL(0);
        if v.wv.CanGoBack(&mut b).is_ok() && b.as_bool() {
            let _ = v.wv.GoBack();
        }
    });
}

pub fn reload(key: &str) {
    with_view(key, |v| unsafe {
        let _ = v.wv.Reload();
    });
}

pub fn url(key: &str) -> Option<String> {
    with_view(key, |v| unsafe {
        let mut p = PWSTR::null();
        if v.wv.Source(&mut p).is_ok() && !p.is_null() {
            let s = p.to_string().ok();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            s
        } else {
            None
        }
    })
    .flatten()
}

pub fn close(key: &str) {
    WEB.with(|wb| {
        let mut wb = wb.borrow_mut();
        if let Some(i) = wb.views.iter().position(|v| v.key == key) {
            let v = wb.views.remove(i);
            unsafe {
                let _ = v.ctrl.Close();
            }
        }
        wb.creating.retain(|c| c.0 != key);
        if wb.current.as_deref() == Some(key) {
            wb.current = None;
        }
    });
}

pub fn shutdown() {
    WEB.with(|wb| {
        let mut wb = wb.borrow_mut();
        for v in wb.views.drain(..) {
            unsafe {
                let _ = v.ctrl.Close();
            }
        }
    });
}
