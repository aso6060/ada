use crate::gfx::{rect, rgba, Align, Gfx};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_PREVIEW: u32 = WM_APP + 32;
pub const MARKER: usize = 0xADA0_5BAC;

pub static ENABLED: AtomicBool = AtomicBool::new(false);
pub static OPEN: AtomicBool = AtomicBool::new(false);

enum Content {
    Image(ID2D1Bitmap, u32, u32),
    Text(String),
    Info(String),
}

struct Preview {
    hwnd: HWND,
    gfx: Gfx,
    files: Vec<PathBuf>,
    idx: usize,
    content: Content,
    size: (f32, f32),
}

thread_local! {
    static PV: RefCell<Option<Preview>> = const { RefCell::new(None) };
}

const IMG: [&str; 13] = ["png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "webp", "ico", "heic", "heif", "jfif", "avif"];
const TXT: [&str; 34] = [
    "txt", "md", "log", "ini", "cfg", "conf", "toml", "yaml", "yml", "json", "xml", "csv", "tsv", "html", "htm", "css", "js", "ts", "tsx", "jsx", "rs", "py", "c", "h",
    "cpp", "hpp", "cs", "java", "go", "kt", "swift", "sh", "ps1", "bat",
];

pub fn shell_has_focus() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let cls = class_of(fg);
        if !matches!(cls.as_str(), "CabinetWClass" | "ExploreWClass" | "Progman" | "WorkerW") {
            return false;
        }
        let tid = GetWindowThreadProcessId(fg, None);
        let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(tid, &mut gi).is_ok() {
            let fc = class_of(gi.hwndFocus);
            if fc == "Edit" || fc.contains("RichEdit") || fc == "ComboBox" || !gi.hwndCaret.0.is_null() {
                return false;
            }
            if fc == "Windows.UI.Input.InputSite.WindowClass" {
                return false;
            }
        }
        true
    }
}

pub fn desktop_has_focus() -> bool {
    matches!(class_of(unsafe { GetForegroundWindow() }).as_str(), "Progman" | "WorkerW")
}

fn class_of(h: HWND) -> String {
    if h.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub fn selected_path() -> Option<String> {
    unsafe {
        let fg = GetForegroundWindow();
        let cls = class_of(fg);
        let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let mut cands: Vec<IDispatch> = Vec::new();
        if cls == "Progman" || cls == "WorkerW" {
            let mut h = 0i32;
            let d = sw.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?;
            cands.push(d);
        } else {
            let n = sw.Count().unwrap_or(0);
            for i in 0..n {
                let Ok(d) = sw.Item(&VARIANT::from(i)) else { continue };
                let Ok(wb) = d.cast::<IWebBrowserApp>() else { continue };
                if wb.HWND().map(|h| h.0 == fg.0 as isize).unwrap_or(false) {
                    cands.push(d);
                }
            }
        }
        for d in cands {
            let Ok(sp) = d.cast::<IServiceProvider>() else { continue };
            let Ok(sb) = sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) else { continue };
            let Ok(sv) = sb.QueryActiveShellView() else { continue };
            if let Ok(vw) = sv.GetWindow() {
                if !IsWindowVisible(vw).as_bool() {
                    continue;
                }
            }
            let Ok(fv) = sv.cast::<IFolderView2>() else { continue };
            let Ok(arr) = fv.GetSelection(false) else { continue };
            if arr.GetCount().unwrap_or(0) == 0 {
                continue;
            }
            let Ok(it) = arr.GetItemAt(0) else { continue };
            if let Ok(p) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

pub fn resend_space() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let mk = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_SPACE, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, dwExtraInfo: MARKER, ..Default::default() } },
    };
    unsafe {
        SendInput(&[mk(false), mk(true)], std::mem::size_of::<INPUT>() as i32);
    }
}

fn siblings(p: &Path) -> Vec<PathBuf> {
    let Some(dir) = p.parent() else { return vec![p.to_path_buf()] };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|x| x.is_file() && !is_hidden(x)).collect())
        .unwrap_or_default();
    v.sort_by_key(|x| x.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());
    if !v.iter().any(|x| x == p) {
        v.push(p.to_path_buf());
    }
    v
}

fn is_hidden(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(p).map(|m| m.file_attributes() & 0x6 != 0).unwrap_or(false)
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn fmt_size(b: u64) -> String {
    let f = b as f64;
    if f >= 1073741824.0 {
        format!("{:.1} GB", f / 1073741824.0)
    } else if f >= 1048576.0 {
        format!("{:.1} MB", f / 1048576.0)
    } else if f >= 1024.0 {
        format!("{:.0} KB", f / 1024.0)
    } else {
        format!("{b} bayt")
    }
}

fn pdf_first(p: &Path) -> Option<PathBuf> {
    use windows::Data::Pdf::*;
    use windows::Storage::*;
    let out = std::env::temp_dir().join(format!("ada_onizleme_{}.png", std::process::id()));
    let r = (|| -> Result<()> {
        let f = StorageFile::GetFileFromPathAsync(&crate::convert::win_path(&p.to_string_lossy()))?.get()?;
        let doc = PdfDocument::LoadFromFileAsync(&f)?.get()?;
        let page = doc.GetPage(0)?;
        let folder = StorageFolder::GetFolderFromPathAsync(&crate::convert::win_path(&std::env::temp_dir().to_string_lossy()))?.get()?;
        let of = folder.CreateFileAsync(&HSTRING::from(out.file_name().unwrap().to_string_lossy().as_ref()), CreationCollisionOption::ReplaceExisting)?.get()?;
        let st = of.OpenAsync(FileAccessMode::ReadWrite)?.get()?;
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth(1200)?;
        page.RenderWithOptionsToStreamAsync(&st, &opts)?.get()?;
        st.Close()?;
        Ok(())
    })();
    r.ok().map(|_| out)
}

fn load(gfx: &Gfx, p: &Path) -> Content {
    let e = ext(p);
    let as_image = |path: &Path| gfx.bitmap_from_file(&path.to_string_lossy(), 1800).map(|(b, w, h)| Content::Image(b, w, h));
    if IMG.contains(&e.as_str()) {
        if let Some(c) = as_image(p) {
            return c;
        }
    }
    if e == "pdf" {
        if let Some(c) = pdf_first(p).and_then(|t| as_image(&t)) {
            return c;
        }
    }
    if TXT.contains(&e.as_str()) {
        if let Ok(f) = std::fs::File::open(p) {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(f, 48 * 1024), &mut buf);
            let s = String::from_utf8_lossy(&buf).replace('\t', "    ").replace('\r', "");
            let s: String = s.lines().take(60).collect::<Vec<_>>().join("\n");
            return Content::Text(s);
        }
    }
    let meta = std::fs::metadata(p).ok();
    let size = meta.as_ref().map(|m| fmt_size(m.len())).unwrap_or_default();
    let when = meta
        .and_then(|m| m.modified().ok())
        .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default();
    let note = if matches!(e.as_str(), "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx") {
        "Bu tür için Windows önizleyicisi gerekir"
    } else {
        "Önizleme yok"
    };
    Content::Info(format!("{size}  ·  {when}\n{note}"))
}

extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            close();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

fn create() -> Option<HWND> {
    unsafe {
        let hinst: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?.into();
        let class = w!("AdaPreview");
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).ok()?, ..Default::default() };
        RegisterClassExW(&wc);
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, class, w!("Ada önizleme"), WS_POPUP, 0, 0, 10, 10, None, None, hinst, None).ok()
    }
}

pub fn show(path: &str) {
    let p = PathBuf::from(path);
    let files = siblings(&p);
    let idx = files.iter().position(|x| *x == p).unwrap_or(0);
    PV.with(|pv| {
        let mut pv = pv.borrow_mut();
        if pv.is_none() {
            let Some(h) = create() else { return };
            let Ok(gfx) = Gfx::new(h, 400, 300, 96.0) else { return };
            *pv = Some(Preview { hwnd: h, gfx, files: Vec::new(), idx: 0, content: Content::Info(String::new()), size: (400.0, 300.0) });
        }
        let v = pv.as_mut().unwrap();
        v.files = files;
        v.idx = idx;
        v.refresh();
    });
    OPEN.store(true, Ordering::Release);
}

pub fn nav(delta: i32) {
    PV.with(|pv| {
        if let Some(v) = pv.borrow_mut().as_mut() {
            if v.files.is_empty() {
                return;
            }
            let n = v.files.len() as i32;
            v.idx = ((v.idx as i32 + delta).rem_euclid(n)) as usize;
            v.refresh();
        }
    });
}

pub fn shutdown() {
    if let Some(v) = PV.with(|pv| pv.try_borrow_mut().ok().and_then(|mut pv| pv.take())) {
        let h = v.hwnd;
        drop(v);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub fn recover() {
    PV.with(|pv| {
        let Ok(mut pv) = pv.try_borrow_mut() else { return };
        if let Some(v) = pv.as_mut() {
            if v.gfx.recover() {
                v.content = Content::Info(String::new());
                if OPEN.load(Ordering::Acquire) && !v.files.is_empty() {
                    v.refresh();
                }
            }
        }
    });
}

pub fn close() {
    OPEN.store(false, Ordering::Release);
    PV.with(|pv| {
        if let Ok(mut pv) = pv.try_borrow_mut() {
            if let Some(v) = pv.as_ref() {
                unsafe {
                    let _ = ShowWindow(v.hwnd, SW_HIDE);
                }
            }
            if let Some(v) = pv.as_mut() {
                v.content = Content::Info(String::new());
            }
        }
    });
}

impl Preview {
    fn refresh(&mut self) {
        let p = self.files[self.idx].clone();
        self.content = load(&self.gfx, &p);
        unsafe {
            let fg = GetForegroundWindow();
            let mon = windows::Win32::Graphics::Gdi::MonitorFromWindow(fg, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST);
            let mut mi = windows::Win32::Graphics::Gdi::MONITORINFO { cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32, ..Default::default() };
            let _ = windows::Win32::Graphics::Gdi::GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            let mut dx = 0u32;
            let mut dy = 0u32;
            let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let s = dx.max(96) as f32 / 96.0;
            let (mw, mh) = ((wa.right - wa.left) as f32 / s * 0.72, (wa.bottom - wa.top) as f32 / s * 0.78);
            let head = 46.0;
            let (w, h) = match &self.content {
                Content::Image(_, iw, ih) => {
                    let k = (mw / *iw as f32).min((mh - head) / *ih as f32).min(1.0);
                    ((*iw as f32 * k).max(320.0), *ih as f32 * k + head)
                }
                Content::Text(_) => (mw.min(820.0), mh.min(620.0)),
                Content::Info(_) => (420.0, 200.0),
            };
            self.size = (w + 24.0, h + 24.0);
            let (pw, ph) = ((self.size.0 * s).ceil() as i32, (self.size.1 * s).ceil() as i32);
            let x = wa.left + ((wa.right - wa.left) - pw) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - ph) / 2;
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, pw, ph, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = self.gfx.resize(pw as u32, ph as u32, 96.0 * s);
        }
        self.draw();
    }

    fn draw(&mut self) {
        let (w, h) = self.size;
        let name = self.files[self.idx].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let count = format!("{} / {}", self.idx + 1, self.files.len());
        let g = &mut self.gfx;
        g.begin();
        let body = rect(8.0, 8.0, w - 16.0, h - 16.0);
        g.fill_rr(body, 18.0, rgba([0.09, 0.09, 0.11], 0.97));
        g.stroke_rr(body, 18.0, rgba([1.0; 3], 0.08), 1.0);
        g.text_raw(&name, rect(26.0, 16.0, w - 150.0, 26.0), 13.5, 650, rgba([1.0; 3], 0.95), Align::Left);
        g.text(&count, rect(w - 130.0, 16.0, 104.0, 26.0), 11.5, 500, rgba([1.0; 3], 0.5), Align::Right);
        let area = rect(20.0, 52.0, w - 40.0, h - 72.0);
        match &self.content {
            Content::Image(b, iw, ih) => {
                let (aw, ah) = (area.right - area.left, area.bottom - area.top);
                let k = (aw / *iw as f32).min(ah / *ih as f32);
                let (dw, dh) = (*iw as f32 * k, *ih as f32 * k);
                let r = rect(area.left + (aw - dw) / 2.0, area.top + (ah - dh) / 2.0, dw, dh);
                let b = b.clone();
                g.image_rr(&b, r, 10.0);
            }
            Content::Text(t) => {
                g.fill_rr(area, 10.0, rgba([1.0; 3], 0.04));
                g.text_wrap_raw(t, rect(area.left + 12.0, area.top + 10.0, area.right - area.left - 24.0, area.bottom - area.top - 20.0), 11.5, 400, rgba([1.0; 3], 0.85), Align::Left);
            }
            Content::Info(t) => {
                g.icon('\u{E7C3}', rect(area.left, area.top, 56.0, 56.0), 30.0, rgba([1.0; 3], 0.7));
                g.text_wrap(t, rect(area.left + 66.0, area.top + 6.0, area.right - area.left - 70.0, 60.0), 12.0, 500, rgba([1.0; 3], 0.7), Align::Left);
            }
        }
        g.text("Space / Esc: kapat   ·   ← →: diğer dosya", rect(20.0, h - 30.0, w - 40.0, 16.0), 10.0, 500, rgba([1.0; 3], 0.35), Align::Center);
        let _ = g.end();
    }
}
