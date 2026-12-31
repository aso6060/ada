use crate::{notify, Shared};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_BRIGHT: u32 = WM_APP + 11;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Privacy {
    pub mic: Vec<String>,
    pub cam: Vec<String>,
}

unsafe fn reg_qword(key: HKEY, sub: &str, name: &str) -> u64 {
    let s = HSTRING::from(sub);
    let n = HSTRING::from(name);
    let mut v: u64 = 0;
    let mut sz = 8u32;
    let _ = RegGetValueW(key, &s, &n, RRF_RT_REG_QWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut sz));
    v
}

unsafe fn subkeys(key: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut h = HKEY::default();
    if RegOpenKeyExW(key, &HSTRING::from(path), 0, KEY_READ, &mut h).is_err() {
        return out;
    }
    let mut i = 0;
    loop {
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        if RegEnumKeyExW(h, i, PWSTR(buf.as_mut_ptr()), &mut n, None, PWSTR::null(), None, None).is_err() {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..n as usize]));
        i += 1;
    }
    let _ = RegCloseKey(h);
    out
}

/// Kayıt defterindeki bir dalın değişip değişmediğini, dalı okumadan söyler.
struct RegWatch {
    key: HKEY,
    ev: HANDLE,
}

impl RegWatch {
    fn new(path: &str) -> Option<Self> {
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, KEY_NOTIFY, &mut key).ok().ok()?;
            let Ok(ev) = CreateEventW(None, false, false, None) else {
                let _ = RegCloseKey(key);
                return None;
            };
            let w = Self { key, ev };
            w.arm().then_some(w)
        }
    }
    fn arm(&self) -> bool {
        unsafe { RegNotifyChangeKeyValue(self.key, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, self.ev, true).is_ok() }
    }
    /// Kurulamazsa hep `true` der; o zaman eskisi gibi her seferinde okunur.
    fn changed(&self) -> bool {
        unsafe { WaitForSingleObject(self.ev, 0) != WAIT_TIMEOUT && (self.arm() || SetEvent(self.ev).is_ok()) }
    }
}

impl Drop for RegWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.ev);
        }
    }
}

/// Bilgisayarın açılış anı (FILETIME).
fn boot_time() -> u64 {
    unsafe {
        let t = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64).saturating_sub(windows::Win32::System::SystemInformation::GetTickCount64() * 10_000)
    }
}

const STORE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore";

fn in_use(cap: &str) -> Vec<String> {
    let base = format!("{STORE}\\{cap}");
    // Kullanım sürerken elektrik kesilirse bitişi hiç yazılmaz; açılıştan eski kayıt sayılmaz.
    let boot = boot_time();
    let mut out = Vec::new();
    unsafe {
        let mut check = |path: String, name: String| {
            let start = reg_qword(HKEY_CURRENT_USER, &path, "LastUsedTimeStart");
            let stop = reg_qword(HKEY_CURRENT_USER, &path, "LastUsedTimeStop");
            if start > boot && stop == 0 && !out.contains(&name) {
                out.push(name);
            }
        };
        for k in subkeys(HKEY_CURRENT_USER, &base) {
            if k == "NonPackaged" {
                let np = format!("{base}\\NonPackaged");
                for e in subkeys(HKEY_CURRENT_USER, &np) {
                    let exe = e.rsplit('#').next().unwrap_or(&e);
                    let stem = exe.rsplit_once('.').map(|x| x.0).unwrap_or(exe);
                    check(format!("{np}\\{e}"), crate::audio::friendly(stem));
                }
            } else {
                let short = k.split('_').next().unwrap_or(&k);
                let name = short.rsplit('.').next().unwrap_or(short);
                let name = match name {
                    "WindowsCamera" => "Kamera",
                    "WindowsSoundRecorder" => "Ses Kaydedici",
                    n => n,
                };
                check(format!("{base}\\{k}"), name.to_string());
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum JobKind {
    Download,
    Copy,
    Archive,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub kind: JobKind,
    pub name: String,
    pub frac: Option<f32>,
    pub speed: Option<f64>,
}

const DL_EXT: [&str; 5] = ["crdownload", "part", "partial", "download", "opdownload"];

struct DlTrack {
    size: u64,
    at: Instant,
    speed: f64,
}

fn percent_in(title: &str) -> Option<f32> {
    let b = title.as_bytes();
    let i = title.find('%')?;
    let after: String = title[i + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
    if !after.is_empty() {
        return after.parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0));
    }
    let mut j = i;
    while j > 0 && (b[j - 1].is_ascii_digit() || b[j - 1] == b'.' || b[j - 1] == b',') {
        j -= 1;
    }
    title[j..i].replace(',', ".").parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0))
}

fn window_jobs() -> Vec<Job> {
    struct Ctx(Vec<Job>);
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        if !IsWindowVisible(h).as_bool() {
            return TRUE;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, &mut cls) as usize;
        let class = String::from_utf16_lossy(&cls[..n]);
        let mut t = [0u16; 256];
        let n = GetWindowTextW(h, &mut t) as usize;
        let title = String::from_utf16_lossy(&t[..n]);
        if title.is_empty() || !title.contains('%') {
            return TRUE;
        }
        let kind = if class == "OperationStatusWindow" {
            Some(JobKind::Copy)
        } else {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let exe = crate::audio::process_name(pid).unwrap_or_default().to_lowercase();
            if ["7zg", "7zfm", "winrar", "bandizip", "peazip", "nanazip"].contains(&exe.as_str()) {
                Some(JobKind::Archive)
            } else {
                None
            }
        };
        if let (Some(kind), Some(f)) = (kind, percent_in(&title)) {
            let name = match kind {
                JobKind::Copy => "Dosyalar taşınıyor".to_string(),
                _ => "Arşiv işleniyor".to_string(),
            };
            ctx.0.push(Job { kind, name, frac: Some(f), speed: None });
        }
        TRUE
    }
    let mut ctx = Ctx(Vec::new());
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.0
}

pub fn downloads_dir() -> Option<std::path::PathBuf> {
    crate::search::known(&windows::Win32::UI::Shell::FOLDERID_Downloads)
}

pub fn run(shared: Arc<Shared>) {
    let dl_dir = downloads_dir();
    let mut tracks: HashMap<String, DlTrack> = HashMap::new();
    let mut dl_stamp = None;
    let mut tick = 0u64;
    let watch = ["microphone", "webcam"].map(|c| RegWatch::new(&format!("{STORE}\\{c}")));
    loop {
        let mut jobs = Vec::new();
        let mut seen = Vec::new();
        // Klasör binlerce dosya olabilir; içi yalnız bir şey değişince ya da indirme sürerken okunur.
        let stamp = dl_dir.as_ref().and_then(|d| std::fs::metadata(d).ok()?.modified().ok());
        let changed = stamp != dl_stamp || !tracks.is_empty();
        dl_stamp = stamp;
        if let Some(d) = dl_dir.as_ref().filter(|_| changed) {
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let p = e.path();
                    let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                    if !DL_EXT.contains(&ext.as_str()) {
                        continue;
                    }
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    let key = p.to_string_lossy().to_string();
                    seen.push(key.clone());
                    let now = Instant::now();
                    let t = tracks.entry(key.clone()).or_insert(DlTrack { size, at: now, speed: 0.0 });
                    let dt = now.duration_since(t.at).as_secs_f64();
                    if dt >= 0.5 {
                        let inst = (size.saturating_sub(t.size)) as f64 / dt;
                        t.speed = if t.speed == 0.0 { inst } else { t.speed * 0.6 + inst * 0.4 };
                        t.size = size;
                        t.at = now;
                    }
                    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let name = if stem.starts_with("Onaylanmadı") || stem.starts_with("Unconfirmed") { "Dosya indiriliyor".to_string() } else { stem };
                    jobs.push(Job { kind: JobKind::Download, name, frac: None, speed: Some(t.speed) });
                }
            }
        }
        let done: Vec<String> = tracks.keys().filter(|k| !seen.contains(k)).cloned().collect();
        for k in done {
            tracks.remove(&k);
            let p = std::path::Path::new(&k);
            let final_path = p.with_extension("");
            if final_path.exists() {
                let name = final_path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                shared.events.lock().unwrap().push(crate::AppEvent::DownloadDone(name, final_path.to_string_lossy().to_string()));
            }
        }
        jobs.extend(window_jobs());
        {
            let mut j = shared.jobs.lock().unwrap();
            let changed = j.len() != jobs.len() || !jobs.is_empty();
            *j = jobs;
            if changed {
                notify();
            }
        }
        // Her iki izleyici de sorulur; ilki değişti diye ikincinin haberi kalmasın.
        let moved = watch.iter().fold(false, |a, w| w.as_ref().is_none_or(|w| w.changed()) | a);
        if tick == 0 || (moved && (tick.is_multiple_of(2) || watch.iter().all(|w| w.is_some()))) {
            let p = Privacy { mic: in_use("microphone"), cam: in_use("webcam") };
            let mut cur = shared.privacy.lock().unwrap();
            if *cur != p && tick == 0 {
                *cur = p;
                notify();
            } else if *cur != p {
                for m in p.mic.iter().filter(|m| !cur.mic.contains(m)) {
                    shared.events.lock().unwrap().push(crate::AppEvent::Privacy(format!("Mikrofonu kullanıyor: {m}"), '\u{E720}'));
                }
                for m in p.cam.iter().filter(|m| !cur.cam.contains(m)) {
                    shared.events.lock().unwrap().push(crate::AppEvent::Privacy(format!("Kamerayı kullanıyor: {m}"), '\u{E714}'));
                }
                *cur = p;
                notify();
            }
        }
        tick += 1;
        std::thread::sleep(Duration::from_secs(1));
    }
}

pub fn watch_brightness(hwnd_raw: isize) {
    use std::collections::HashMap as Map;
    std::thread::spawn(move || {
        let Ok(com) = wmi::COMLibrary::new() else { return };
        let Ok(con) = wmi::WMIConnection::with_namespace_path("root\\WMI", com) else { return };
        let Ok(it) = con.raw_notification::<Map<String, wmi::Variant>>("SELECT * FROM WmiMonitorBrightnessEvent") else { return };
        for ev in it.flatten() {
            if let Some(wmi::Variant::UI1(b)) = ev.get("Brightness") {
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as _), WM_APP_BRIGHT, WPARAM(*b as usize), LPARAM(0));
                }
            }
        }
    });
}

pub fn dominant(px: &[u8], w: u32, h: u32) -> Option<[f32; 3]> {
    if w == 0 || h == 0 || px.len() < (w * h * 4) as usize {
        return None;
    }
    let step = ((w * h) as f32 / 4000.0).sqrt().max(1.0) as u32;
    let mut bins = [[0f32; 4]; 24];
    let mut gray = [0f32; 4];
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let i = ((y * w + x) * 4) as usize;
            let (b, g, r) = (px[i] as f32 / 255.0, px[i + 1] as f32 / 255.0, px[i + 2] as f32 / 255.0);
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let s = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
            if s < 0.2 || mx < 0.15 {
                gray[0] += r;
                gray[1] += g;
                gray[2] += b;
                gray[3] += 1.0;
            } else {
                let d = mx - mn;
                let hue = if mx == r {
                    ((g - b) / d).rem_euclid(6.0)
                } else if mx == g {
                    (b - r) / d + 2.0
                } else {
                    (r - g) / d + 4.0
                } * 60.0;
                let k = ((hue / 15.0) as usize).min(23);
                let wgt = s * mx;
                bins[k][0] += r * wgt;
                bins[k][1] += g * wgt;
                bins[k][2] += b * wgt;
                bins[k][3] += wgt;
            }
            x += step;
        }
        y += step;
    }
    let mut best = 0;
    let mut bw = 0.0;
    for k in 0..24 {
        let s = bins[k][3] + 0.5 * (bins[(k + 23) % 24][3] + bins[(k + 1) % 24][3]);
        if s > bw {
            bw = s;
            best = k;
        }
    }
    if bw < 1.0 {
        if gray[3] == 0.0 {
            return None;
        }
        return Some([gray[0] / gray[3], gray[1] / gray[3], gray[2] / gray[3]]);
    }
    let b = bins[best];
    Some([b[0] / b[3], b[1] / b[3], b[2] / b[3]])
}

pub fn vivid(c: [f32; 3], dark: bool) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]).max(1e-3);
    let mn = c[0].min(c[1]).min(c[2]);
    let target = if dark { 0.88 } else { 0.62 };
    let k = target / mx;
    let mut o = [c[0] * k, c[1] * k, c[2] * k];
    let sat = (mx - mn) / mx;
    if sat < 0.45 {
        let avg = (o[0] + o[1] + o[2]) / 3.0;
        for v in o.iter_mut() {
            *v = (avg + (*v - avg) * 1.6).clamp(0.0, 1.0);
        }
    }
    o.map(|v| v.clamp(0.0, 1.0))
}

fn desktop_pixels() -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::*;
    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> BOOL;
    }
    unsafe {
        let h = GetShellWindow();
        if h.0.is_null() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        let (w, ht) = ((r.right - r.left).max(1), (r.bottom - r.top).max(1));
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(sdc);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -ht, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(mdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let mut out = None;
        if let Some(bmp) = bmp {
            let old = SelectObject(mdc, bmp);
            if PrintWindow(h, mdc, 2).as_bool() && !bits.is_null() {
                let n = (w * ht * 4) as usize;
                out = Some((w as u32, ht as u32, std::slice::from_raw_parts(bits as *const u8, n).to_vec()));
            }
            SelectObject(mdc, old);
            let _ = DeleteObject(bmp);
        }
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        let (w, ht, px) = out?;
        let lit = px.as_chunks::<4>().0.iter().step_by(97).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 24).count();
        if lit < 20 {
            return None;
        }
        Some((w, ht, px))
    }
}

static WALL_NEW: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);
static WALL_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn refresh_wall_async() {
    use std::sync::atomic::Ordering;
    if WALL_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        if let Some(c) = wallpaper_color() {
            *WALL_NEW.lock().unwrap() = Some(c);
        }
        WALL_BUSY.store(false, Ordering::Release);
    });
}

pub fn live_wallpaper() -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        let mut found = false;
        while ok && !found {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let f = String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase();
            found = matches!(f.as_str(), "wallpaper32.exe" | "wallpaper64.exe" | "lively.exe" | "livelywpf.exe");
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

pub fn take_wall_color() -> Option<[f32; 3]> {
    WALL_NEW.lock().unwrap().take()
}

pub fn wallpaper_color() -> Option<[f32; 3]> {
    if let Some((w, h, px)) = desktop_pixels() {
        if let Some(c) = dominant(&px, w, h) {
            return Some(c);
        }
    }
    unsafe {
        let mut buf = [0u16; 520];
        SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).ok()?;
        let n = buf.iter().position(|c| *c == 0).unwrap_or(0);
        let path = String::from_utf16_lossy(&buf[..n]);
        if path.is_empty() {
            return None;
        }
        let wic = crate::img::wic()?;
        let (w, h, px) = crate::img::decode_file(&wic, &path, 96)?;
        dominant(&px, w, h)
    }
}

pub fn layout_name() -> String {
    unsafe {
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        let hkl = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout(tid);
        let lang = (hkl.0 as usize & 0xffff) as u32;
        let mut buf = [0u16; 85];
        let n = windows::Win32::Globalization::LCIDToLocaleName(lang, Some(&mut buf), 0);
        if n <= 1 {
            return String::new();
        }
        let s = String::from_utf16_lossy(&buf[..(n - 1) as usize]);
        s.split('-').next().unwrap_or("").to_uppercase()
    }
}

pub fn foreground_exe() -> Option<String> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        crate::audio::process_name(pid).map(|s| s.to_lowercase())
    }
}

pub fn window_apps() -> Vec<String> {
    struct Ctx(Vec<String>);
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        if !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 {
            return TRUE;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return TRUE;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if let Some(n) = crate::audio::process_name(pid) {
            let n = n.to_lowercase();
            if !["ada", "explorer", "applicationframehost", "textinputhost", "systemsettings", "shellexperiencehost"].contains(&n.as_str()) && !ctx.0.contains(&n) {
                ctx.0.push(n);
            }
        }
        TRUE
    }
    let mut ctx = Ctx(Vec::new());
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.0.sort();
    ctx.0
}

pub fn dark_menus(dark: bool) {
    unsafe {
        let Ok(m) = windows::Win32::System::LibraryLoader::LoadLibraryW(w!("uxtheme.dll")) else { return };
        if let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(m, PCSTR(135 as *const u8)) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(if dark { 2 } else { 3 });
        }
        if let Some(f) = windows::Win32::System::LibraryLoader::GetProcAddress(m, PCSTR(136 as *const u8)) {
            let flush: extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

pub fn fmt_speed(b: f64) -> String {
    if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB/sn", b / 1024.0 / 1024.0)
    } else if b >= 1024.0 {
        format!("{:.0} KB/sn", b / 1024.0)
    } else {
        "bekleniyor".to_string()
    }
}
