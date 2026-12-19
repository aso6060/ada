use crate::config::{load_json, save_json};
use crate::Shared;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FILE: &str = "ekran_suresi.json";
const STEP: u64 = 2;
const IDLE_LIMIT: f64 = 120.0;
const KEEP_DAYS: usize = 8;

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Usage {
    pub days: BTreeMap<String, HashMap<String, [u64; 2]>>,
    #[serde(default)]
    pub paths: HashMap<String, String>,
}

#[derive(Clone)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub fg: u64,
    pub bg: u64,
}

impl Usage {
    pub fn load() -> Self {
        load_json(FILE)
    }

    fn add(&mut self, day: &str, app: &str, idx: usize, secs: u64) {
        let d = self.days.entry(day.to_string()).or_default();
        d.entry(app.to_string()).or_insert([0, 0])[idx] += secs;
        while self.days.len() > KEEP_DAYS {
            let first = self.days.keys().next().cloned().unwrap();
            self.days.remove(&first);
        }
    }

    pub fn rows(&self, n: i64) -> Vec<Row> {
        let today = chrono::Local::now().date_naive();
        let mut sum: HashMap<String, [u64; 2]> = HashMap::new();
        for i in 0..n {
            let k = (today - chrono::Duration::days(i)).format("%Y-%m-%d").to_string();
            if let Some(d) = self.days.get(&k) {
                for (app, v) in d {
                    let e = sum.entry(app.clone()).or_insert([0, 0]);
                    e[0] += v[0];
                    e[1] += v[1];
                }
            }
        }
        let mut v: Vec<Row> = sum.into_iter().map(|(k, t)| Row { name: crate::audio::friendly(&k), key: k, fg: t[0], bg: t[1] }).collect();
        v.sort_by(|a, b| {
            (b.fg / 60)
                .cmp(&(a.fg / 60))
                .then((b.fg > 0).cmp(&(a.fg > 0)))
                .then((b.bg / 60).cmp(&(a.bg / 60)))
                .then((b.bg > 0).cmp(&(a.bg > 0)))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.key.cmp(&b.key))
        });
        v
    }

    pub fn week(&self) -> Vec<(chrono::NaiveDate, u64)> {
        let today = chrono::Local::now().date_naive();
        (0..7)
            .rev()
            .map(|i| {
                let d = today - chrono::Duration::days(i);
                let k = d.format("%Y-%m-%d").to_string();
                (d, self.days.get(&k).map(|m| m.values().map(|v| v[0]).sum()).unwrap_or(0))
            })
            .collect()
    }
}

pub fn fmt_dur(s: u64) -> String {
    let (h, m) = (s / 3600, (s % 3600) / 60);
    if h > 0 {
        format!("{h} sa {m} dk")
    } else if m > 0 {
        format!("{m} dk")
    } else if s > 0 {
        "<1 dk".into()
    } else {
        "0 dk".into()
    }
}

const SKIP: [&str; 8] = ["ada", "lockapp", "searchhost", "shellexperiencehost", "startmenuexperiencehost", "textinputhost", "logonui", "screenclippinghost"];

fn find_paths(keys: &[String]) -> HashMap<String, String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = HashMap::new();
    if keys.is_empty() {
        return out;
    }
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &mut e).is_ok();
            while ok {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let file = String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase();
                let stem = file.strip_suffix(".exe").unwrap_or(&file).to_string();
                if !out.contains_key(&stem) && keys.contains(&stem) {
                    if let Some(p) = crate::taskmgr::exe_path(e.th32ProcessID) {
                        out.insert(stem, p);
                    }
                }
                ok = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }
    for k in keys {
        if !out.contains_key(k) {
            if let Some(p) = app_path(k).or_else(|| guess_path(k)) {
                out.insert(k.clone(), p);
            }
        }
    }
    out
}

fn guess_path(k: &str) -> Option<String> {
    let env = |n: &str| std::env::var(n).ok().map(std::path::PathBuf::from);
    let file = format!("{k}.exe");
    let mut cands = Vec::new();
    if let Some(w) = env("SystemRoot") {
        cands.push(w.join("System32").join(&file));
        cands.push(w.join(&file));
    }
    if let Some(l) = env("LOCALAPPDATA") {
        cands.push(l.join("Programs").join(k).join(&file));
        cands.push(l.join(k).join(&file));
    }
    for v in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = env(v) {
            cands.push(pf.join(k).join(&file));
        }
    }
    cands.into_iter().find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
}

fn app_path(k: &str) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::*;
    let sub = HSTRING::from(format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{k}.exe"));
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        unsafe {
            let mut len = 0u32;
            if RegGetValueW(root, &sub, PCWSTR::null(), RRF_RT_REG_SZ, None, None, Some(&mut len)).ok().is_err() {
                continue;
            }
            let mut buf = vec![0u16; (len / 2) as usize + 1];
            if RegGetValueW(root, &sub, PCWSTR::null(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)).ok().is_err() {
                continue;
            }
            let e = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let p = String::from_utf16_lossy(&buf[..e]).trim_matches('"').to_string();
            if std::path::Path::new(&p).exists() {
                return Some(p);
            }
        }
    }
    None
}

fn resolve(shared: &Shared, keys: Vec<String>, tried: &mut HashSet<String>) {
    let want: Vec<String> = {
        let u = shared.usage.lock().unwrap();
        keys.into_iter().filter(|k| !u.paths.contains_key(k) && !tried.contains(k)).collect::<HashSet<_>>().into_iter().collect()
    };
    if want.is_empty() {
        return;
    }
    tried.extend(want.iter().cloned());
    let found = find_paths(&want);
    if !found.is_empty() {
        shared.usage.lock().unwrap().paths.extend(found);
        crate::notify();
    }
}

pub fn run(shared: Arc<Shared>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mut last_save = Instant::now();
    let mut tried: HashSet<String> = HashSet::new();
    let old: Vec<String> = shared.usage.lock().unwrap().days.values().flat_map(|d| d.keys().cloned()).collect();
    resolve(&shared, old, &mut tried);
    loop {
        std::thread::sleep(Duration::from_secs(STEP));
        if shared.usage_clear.swap(false, std::sync::atomic::Ordering::AcqRel) {
            let mut u = shared.usage.lock().unwrap();
            u.days.clear();
            save_json(FILE, &*u);
            continue;
        }
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let idle = crate::platform::idle_secs() > IDLE_LIMIT;
        let fg = crate::extras::foreground_exe().filter(|e| !SKIP.contains(&e.as_str()));
        let audio: Vec<String> = crate::audio::sessions().into_iter().filter(|s| s.active).map(|s| s.key.to_lowercase()).collect();
        resolve(&shared, fg.iter().chain(audio.iter()).cloned().collect(), &mut tried);
        {
            let mut u = shared.usage.lock().unwrap();
            let fg_active = match &fg {
                Some(e) if !idle || audio.contains(e) => {
                    u.add(&day, e, 0, STEP);
                    Some(e.clone())
                }
                _ => None,
            };
            for a in audio {
                if Some(&a) != fg_active.as_ref() && !SKIP.contains(&a.as_str()) && a != "explorer" {
                    u.add(&day, &a, 1, STEP);
                }
            }
            if last_save.elapsed() > Duration::from_secs(60) {
                last_save = Instant::now();
                save_json(FILE, &*u);
            }
        }
    }
}

pub fn save_now(shared: &Shared) {
    save_json(FILE, &*shared.usage.lock().unwrap());
}
