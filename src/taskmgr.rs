use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, FILETIME, HANDLE, HWND, LPARAM, WAIT_TIMEOUT, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_ACCESS_RIGHTS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};

pub const FORCE_AFTER: Duration = Duration::from_millis(3000);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ProcId {
    pub pid: u32,
    pub create_time: u64,
}

#[derive(Clone, Debug)]
struct ProcRaw {
    id: ProcId,
    image: String,
    cpu_100ns: u64,
    private_ws: u64,
}

#[derive(Clone, Debug)]
pub struct AppRow {
    pub key: String,
    pub display: String,
    pub procs: Vec<ProcId>,
    pub cpu: f32,
    pub mem: u64,
    pub protected: bool,
    pub icon: Option<Arc<Vec<u8>>>,
}

#[derive(Default, Clone)]
pub struct Snap {
    pub rows: Vec<AppRow>,
    pub count: usize,
    pub ready: bool,
}

struct Inner {
    snap: Snap,
    last_poll: Instant,
    alive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EndState {
    Idle,
    Confirm { key: String },
    Closing { key: String, procs: Vec<ProcId>, since: Instant },
    OfferForce { key: String, procs: Vec<ProcId> },
}

pub struct Tm {
    inner: Option<Arc<Mutex<Inner>>>,
    pub sort_mode: u8,
    pub end: EndState,
    order: Vec<String>,
    last_sort: Option<Instant>,
    last_mode: u8,
}

impl Default for Tm {
    fn default() -> Self {
        Self { inner: None, sort_mode: 1, end: EndState::Idle, order: Vec::new(), last_sort: None, last_mode: 1 }
    }
}

impl Tm {
    pub fn poll(&mut self) -> Snap {
        let dead = self.inner.as_ref().map(|i| !i.lock().unwrap().alive).unwrap_or(true);
        if dead {
            self.order.clear();
            self.last_sort = None;
            let inner = Arc::new(Mutex::new(Inner { snap: Snap::default(), last_poll: Instant::now(), alive: true }));
            let th = inner.clone();
            let ok = std::thread::Builder::new().name("ada-taskmgr".into()).spawn(move || sampler(th)).is_ok();
            if !ok {
                inner.lock().unwrap().alive = false;
            }
            self.inner = Some(inner);
        }
        let mut g = self.inner.as_ref().unwrap().lock().unwrap();
        g.last_poll = Instant::now();
        g.snap.clone()
    }

    pub fn tick(&mut self) {
        match &self.end {
            EndState::Closing { key, procs, since } => {
                if !any_alive(procs) {
                    self.end = EndState::Idle;
                } else if since.elapsed() >= FORCE_AFTER {
                    self.end = EndState::OfferForce { key: key.clone(), procs: procs.clone() };
                }
            }
            EndState::OfferForce { procs, .. } if !any_alive(procs) => self.end = EndState::Idle,
            _ => {}
        }
    }

    pub fn request(&mut self, key: &str) {
        self.end = EndState::Confirm { key: key.to_string() };
    }

    pub fn confirm(&mut self, row: &AppRow) {
        let asked = polite_close(&row.procs);
        if asked == 0 {
            force_end(&row.procs);
        }
        self.end = EndState::Closing { key: row.key.clone(), procs: row.procs.clone(), since: Instant::now() };
    }

    pub fn force(&mut self) {
        if let EndState::OfferForce { key, procs } = &self.end {
            force_end(procs);
            self.end = EndState::Closing { key: key.clone(), procs: procs.clone(), since: Instant::now() };
        }
    }

    pub fn target(&self) -> Option<&str> {
        match &self.end {
            EndState::Confirm { key } | EndState::Closing { key, .. } | EndState::OfferForce { key, .. } => Some(key),
            EndState::Idle => None,
        }
    }

    pub fn rows(&mut self, mut rows: Vec<AppRow>, query: &str, hold: bool, first_vis: usize) -> (Vec<AppRow>, usize) {
        let mode = self.sort_mode;
        let cmp = |a: &AppRow, b: &AppRow| match mode {
            1 => (b.mem >> 24).cmp(&(a.mem >> 24)).then_with(|| a.key.cmp(&b.key)),
            2 => a.display.to_lowercase().cmp(&b.display.to_lowercase()).then_with(|| a.key.cmp(&b.key)),
            _ => ((b.cpu / 2.0).floor() as u32)
                .cmp(&((a.cpu / 2.0).floor() as u32))
                .then((b.mem >> 24).cmp(&(a.mem >> 24)))
                .then_with(|| a.key.cmp(&b.key)),
        };
        let need_sort = self.order.is_empty()
            || self.last_mode != mode
            || (!hold && self.last_sort.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)));
        let mut removed_above = 0usize;
        let mut out = if need_sort {
            rows.sort_by(cmp);
            self.order = rows.iter().map(|r| r.key.clone()).collect();
            self.last_sort = Some(Instant::now());
            self.last_mode = mode;
            rows
        } else {
            if hold {
                self.last_sort = Some(Instant::now());
            }
            let mut map: HashMap<String, AppRow> = rows.into_iter().map(|r| (r.key.clone(), r)).collect();
            let mut v = Vec::with_capacity(map.len());
            let mut changed = false;
            for (idx, k) in self.order.iter().enumerate() {
                if let Some(r) = map.remove(k) {
                    v.push(r);
                } else {
                    changed = true;
                    if hold && idx < first_vis {
                        removed_above += 1;
                    }
                }
            }
            if !map.is_empty() {
                changed = true;
                let mut extra: Vec<AppRow> = map.into_values().collect();
                extra.sort_by(cmp);
                v.extend(extra);
            }
            if changed {
                self.order = v.iter().map(|r| r.key.clone()).collect();
            }
            v
        };
        let q = crate::search::fold(query.trim());
        if !q.is_empty() {
            out.retain(|r| crate::search::fold(&r.display).contains(&q) || r.key.contains(&q));
            removed_above = 0;
        }
        (out, removed_above)
    }
}

fn sampler(inner: Arc<Mutex<Inner>>) {
    let mut reader = ProcReader::default();
    let mut names: HashMap<String, Option<String>> = HashMap::new();
    let mut icons: HashMap<String, Option<Arc<Vec<u8>>>> = HashMap::new();
    let mut smooth: HashMap<String, f32> = HashMap::new();
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let mut prev: HashMap<ProcId, u64> = reader.read().into_iter().map(|p| (p.id, p.cpu_100ns)).collect();
    let mut prev_at = Instant::now();
    let mut wait = Duration::from_millis(300);
    loop {
        std::thread::sleep(wait);
        wait = Duration::from_millis(1000);
        if inner.lock().unwrap().last_poll.elapsed() > Duration::from_secs(3) {
            inner.lock().unwrap().alive = false;
            return;
        }
        let now = Instant::now();
        let elapsed = (now - prev_at).as_nanos() as u64 / 100;
        prev_at = now;
        let raw = reader.read();
        let mut rows = group(&prev, &raw, elapsed, cpus);
        prev = raw.iter().map(|p| (p.id, p.cpu_100ns)).collect();
        for r in &mut rows {
            let p = smooth.get(&r.key).copied().unwrap_or(r.cpu);
            let c = p * 0.65 + r.cpu * 0.35;
            r.cpu = if c < 0.5 { 0.0 } else { c };
            smooth.insert(r.key.clone(), r.cpu);
            let need_meta = !names.contains_key(&r.key) || !icons.contains_key(&r.key);
            if need_meta {
                let path = r.procs.iter().find_map(|p| exe_path(p.pid));
                names.entry(r.key.clone()).or_insert_with(|| path.as_deref().and_then(file_description));
                icons.entry(r.key.clone()).or_insert_with(|| path.as_deref().and_then(|p| crate::dock::exe_icon_px(p, 32)).map(Arc::new));
            }
            if let Some(Some(d)) = names.get(&r.key) {
                r.display = d.clone();
            }
            if let Some(ic) = icons.get(&r.key) {
                r.icon = ic.clone();
            }
        }
        let alive_keys: HashSet<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        names.retain(|k, _| alive_keys.contains(k.as_str()));
        icons.retain(|k, _| alive_keys.contains(k.as_str()));
        smooth.retain(|k, _| alive_keys.contains(k.as_str()));
        let count = raw.len();
        {
            let mut g = inner.lock().unwrap();
            g.snap = Snap { rows, count, ready: true };
        }
        crate::notify();
    }
}

fn cpu_percent(prev: u64, cur: u64, elapsed_100ns: u64, cpus: u32) -> f32 {
    if cur < prev || elapsed_100ns == 0 || cpus == 0 {
        return 0.0;
    }
    ((cur - prev) as f64 * 100.0 / (elapsed_100ns as f64 * cpus as f64)).min(100.0) as f32
}

fn group(prev: &HashMap<ProcId, u64>, cur: &[ProcRaw], elapsed: u64, cpus: u32) -> Vec<AppRow> {
    let mut by_key: HashMap<String, AppRow> = HashMap::new();
    for p in cur {
        let key = p.image.to_lowercase();
        let cpu = prev.get(&p.id).map_or(0.0, |&b| cpu_percent(b, p.cpu_100ns, elapsed, cpus));
        let protected = is_protected(&key) || p.id.pid == 4;
        let row = by_key.entry(key.clone()).or_insert_with(|| AppRow {
            display: display_fallback(&p.image),
            key,
            procs: Vec::new(),
            cpu: 0.0,
            mem: 0,
            protected: false,
            icon: None,
        });
        row.procs.push(p.id);
        row.cpu = (row.cpu + cpu).min(100.0);
        row.mem += p.private_ws;
        row.protected |= protected;
    }
    by_key.into_values().collect()
}

fn display_fallback(image: &str) -> String {
    if image.to_ascii_lowercase().ends_with(".exe") {
        image[..image.len() - 4].to_string()
    } else {
        image.to_string()
    }
}

const PROTECTED: [&str; 13] = [
    "system",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "memcompression",
    "memory compression",
    "dwm.exe",
    "fontdrvhost.exe",
    "ada.exe",
];

fn is_protected(key: &str) -> bool {
    PROTECTED.contains(&key)
}

pub fn fmt_mem(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

#[repr(C)]
struct UnicodeStr {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct SpiHead {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeStr,
    base_priority: i32,
    unique_process_id: usize,
}
const _: () = assert!(std::mem::offset_of!(SpiHead, image_name) == 56);
const _: () = assert!(std::mem::offset_of!(SpiHead, unique_process_id) == 80);

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
}
const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

#[derive(Default)]
struct ProcReader {
    buf: Vec<u64>,
}

impl ProcReader {
    fn read(&mut self) -> Vec<ProcRaw> {
        if self.buf.is_empty() {
            self.buf = vec![0; 64 * 1024];
        }
        loop {
            let bytes = (self.buf.len() * 8) as u32;
            let mut needed = 0u32;
            let st = unsafe { NtQuerySystemInformation(SYSTEM_PROCESS_INFORMATION, self.buf.as_mut_ptr().cast(), bytes, &mut needed) };
            if st == STATUS_INFO_LENGTH_MISMATCH {
                self.buf = vec![0; (needed as usize + 64 * 1024) / 8];
                continue;
            }
            if st < 0 {
                return Vec::new();
            }
            return unsafe { parse_spi(self.buf.as_ptr().cast(), bytes as usize) };
        }
    }
}

unsafe fn parse_spi(base: *const u8, len: usize) -> Vec<ProcRaw> {
    let mut out = Vec::with_capacity(400);
    let mut off = 0usize;
    loop {
        if off + std::mem::size_of::<SpiHead>() > len {
            break;
        }
        let e = &*(base.add(off) as *const SpiHead);
        let pid = e.unique_process_id as u32;
        if pid != 0 {
            let n = &e.image_name;
            let image = if n.buffer.is_null() || n.length == 0 {
                if pid == 4 {
                    "System".to_string()
                } else {
                    String::new()
                }
            } else {
                String::from_utf16_lossy(std::slice::from_raw_parts(n.buffer, n.length as usize / 2))
            };
            out.push(ProcRaw {
                id: ProcId { pid, create_time: e.create_time as u64 },
                image,
                cpu_100ns: (e.kernel_time + e.user_time) as u64,
                private_ws: e.working_set_private_size.max(0) as u64,
            });
        }
        if e.next_entry_offset == 0 {
            break;
        }
        off += e.next_entry_offset as usize;
    }
    out
}

pub fn exe_path(pid: u32) -> Option<String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let r = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    unsafe {
        let _ = CloseHandle(h);
    }
    r.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn file_description(path: &str) -> Option<String> {
    let p = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&p, None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(&p, 0, size, data.as_mut_ptr().cast()) }.ok()?;
    let block = data.as_ptr() as *const c_void;
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let lang = if unsafe { VerQueryValueW(block, windows::core::w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len) }.as_bool() && len >= 4 {
        let pair = unsafe { std::slice::from_raw_parts(ptr as *const u16, 2) };
        format!("{:04x}{:04x}", pair[0], pair[1])
    } else {
        "040904b0".to_string()
    };
    let sub = HSTRING::from(format!("\\StringFileInfo\\{lang}\\FileDescription"));
    if !unsafe { VerQueryValueW(block, &sub, &mut ptr, &mut len) }.as_bool() || len == 0 {
        return None;
    }
    let text = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize) };
    let s = String::from_utf16_lossy(text.split(|c| *c == 0).next()?).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn filetime(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

fn open_same(id: ProcId, access: PROCESS_ACCESS_RIGHTS) -> Option<HANDLE> {
    let h = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, false, id.pid) }.ok()?;
    let (mut created, mut a, mut b, mut c) = Default::default();
    let same = unsafe { GetProcessTimes(h, &mut created, &mut a, &mut b, &mut c) }.is_ok() && filetime(created) == id.create_time;
    if same {
        Some(h)
    } else {
        unsafe {
            let _ = CloseHandle(h);
        }
        None
    }
}

fn polite_close(procs: &[ProcId]) -> usize {
    struct Search {
        pids: HashSet<u32>,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let s = &mut *(lp.0 as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if s.pids.contains(&pid) && IsWindowVisible(hwnd).as_bool() {
            s.found.push(hwnd);
        }
        BOOL(1)
    }
    let mut s = Search { pids: procs.iter().map(|p| p.pid).collect(), found: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut s as *mut Search as isize));
        for &h in &s.found {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    s.found.len()
}

fn force_end(procs: &[ProcId]) {
    for &id in procs {
        if let Some(h) = open_same(id, PROCESS_TERMINATE) {
            unsafe {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
}

fn any_alive(procs: &[ProcId]) -> bool {
    procs.iter().any(|&id| match open_same(id, PROCESS_SYNCHRONIZE) {
        Some(h) => {
            let running = unsafe { WaitForSingleObject(h, 0) } == WAIT_TIMEOUT;
            unsafe {
                let _ = CloseHandle(h);
            }
            running
        }
        None => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percent_normalises_by_cpus() {
        assert_eq!(cpu_percent(0, 10_000_000, 10_000_000, 4), 25.0);
        assert_eq!(cpu_percent(5, 1, 10, 4), 0.0);
    }

    #[test]
    fn reads_processes() {
        let rows = ProcReader::default().read();
        assert!(rows.iter().any(|p| p.id.pid == std::process::id()));
    }
}
