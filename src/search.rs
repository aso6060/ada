use crate::{notify, Shared};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    App,
    Setting,
    File,
    Folder,
    Calc,
    Web,
}

#[derive(Clone)]
pub struct Entry {
    pub kind: EntryKind,
    pub name: String,
    pub target: String,
    pub detail: String,
    key: String,
}

#[derive(Default)]
pub struct Index {
    pub ready: bool,
    pub items: Vec<Entry>,
}

const SETTINGS: [(&str, &str); 34] = [
    ("Ekran", "ms-settings:display"),
    ("Ses", "ms-settings:sound"),
    ("Bildirimler", "ms-settings:notifications"),
    ("Güç ve pil", "ms-settings:powersleep"),
    ("Pil tasarrufu", "ms-settings:batterysaver"),
    ("Depolama", "ms-settings:storagesense"),
    ("Bluetooth ve cihazlar", "ms-settings:bluetooth"),
    ("Yazıcılar", "ms-settings:printers"),
    ("Fare", "ms-settings:mousetouchpad"),
    ("Dokunmatik yüzey", "ms-settings:devices-touchpad"),
    ("Wi-Fi", "ms-settings:network-wifi"),
    ("Ağ ve internet", "ms-settings:network"),
    ("VPN", "ms-settings:network-vpn"),
    ("Uçak modu", "ms-settings:network-airplanemode"),
    ("Kişiselleştirme", "ms-settings:personalization"),
    ("Arka plan", "ms-settings:personalization-background"),
    ("Renkler", "ms-settings:colors"),
    ("Temalar", "ms-settings:themes"),
    ("Görev çubuğu", "ms-settings:taskbar"),
    ("Uygulamalar", "ms-settings:appsfeatures"),
    ("Varsayılan uygulamalar", "ms-settings:defaultapps"),
    ("Başlangıç uygulamaları", "ms-settings:startupapps"),
    ("Hesaplar", "ms-settings:accounts"),
    ("Oturum açma seçenekleri", "ms-settings:signinoptions"),
    ("Tarih ve saat", "ms-settings:dateandtime"),
    ("Dil ve bölge", "ms-settings:regionlanguage"),
    ("Klavye", "ms-settings:keyboard"),
    ("Oyun modu", "ms-settings:gaming-gamemode"),
    ("Erişilebilirlik", "ms-settings:easeofaccess"),
    ("Gizlilik ve güvenlik", "ms-settings:privacy"),
    ("Windows Update", "ms-settings:windowsupdate"),
    ("Windows Güvenliği", "ms-settings:windowsdefender"),
    ("Gece ışığı", "ms-settings:nightlight"),
    ("Hakkında (sistem bilgisi)", "ms-settings:about"),
];

pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' => 'u',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            c => c.to_lowercase().next().unwrap_or(c),
        })
        .collect()
}

fn entry(kind: EntryKind, name: String, target: String, detail: String) -> Entry {
    let key = fold(&name);
    Entry { kind, name, target, detail, key }
}

fn apps() -> Vec<Entry> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<_, IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else { return out };
        let Ok(en) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut items = [None];
            let mut n = 0u32;
            if en.Next(&mut items, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(it) = items[0].take() else { break };
            let name = it.GetDisplayName(SIGDN_NORMALDISPLAY).ok().map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                s
            });
            let parse = it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                s
            });
            if let (Some(n), Some(p)) = (name, parse) {
                if n.is_empty() || p.is_empty() {
                    continue;
                }
                let l = n.to_lowercase();
                if l.contains("uninstall") || l.contains("kaldır") || l.ends_with(".url") {
                    continue;
                }
                out.push(entry(EntryKind::App, n, format!("shell:AppsFolder\\{p}"), "Uygulama".into()));
            }
        }
    }
    out
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<Entry>) {
    if out.len() > 40_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.starts_with('$') || name.eq_ignore_ascii_case("node_modules") || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        let parent = dir.to_string_lossy().to_string();
        if ft.is_dir() {
            out.push(entry(EntryKind::Folder, name, p.to_string_lossy().to_string(), parent));
            if depth > 0 {
                walk(&p, depth - 1, out);
            }
        } else {
            out.push(entry(EntryKind::File, name, p.to_string_lossy().to_string(), parent));
        }
    }
}

pub fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

pub fn run(shared: Arc<Shared>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    loop {
        let mut items = apps();
        for (n, t) in SETTINGS {
            let mut e = entry(EntryKind::Setting, n.to_string(), t.to_string(), "Ayar".into());
            let en = crate::i18n::tr(n);
            if en != n {
                e.key = format!("{} {}", fold(&en), e.key);
            }
            items.push(e);
        }
        let mut files = Vec::new();
        for id in [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos] {
            if let Some(p) = known(&id) {
                walk(&p, 3, &mut files);
            }
        }
        items.extend(files);
        {
            let mut ix = shared.search.lock().unwrap();
            ix.items = items;
            ix.ready = true;
        }
        notify();
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
}

pub fn query(ix: &Index, q: &str) -> Vec<Entry> {
    let q = q.trim();
    let mut out: Vec<Entry> = Vec::new();
    if q.is_empty() {
        return out;
    }
    if let Some(v) = calc(q) {
        let s = fmt_num(v);
        out.push(Entry { kind: EntryKind::Calc, name: format!("= {s}"), target: s, detail: "Sonuç · kopyalamak için Enter".into(), key: String::new() });
    }
    let fq = fold(q);
    let mut scored: Vec<(i32, &Entry)> = Vec::new();
    for e in &ix.items {
        let s = if e.key == fq {
            1000
        } else if e.key.starts_with(&fq) {
            800 - e.key.len() as i32
        } else if e.key.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&fq)) {
            600 - e.key.len() as i32
        } else if e.key.contains(&fq) {
            400 - e.key.len() as i32
        } else {
            continue;
        };
        let bonus = match e.kind {
            EntryKind::App => 120,
            EntryKind::Setting => 80,
            EntryKind::Folder => 10,
            _ => 0,
        };
        scored.push((s + bonus, e));
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut seen = std::collections::HashSet::new();
    for (_, e) in scored {
        if e.kind == EntryKind::App && !seen.insert(e.key.clone()) {
            continue;
        }
        out.push(e.clone());
        if out.len() >= 7 {
            break;
        }
    }
    out.push(Entry {
        kind: EntryKind::Web,
        name: format!("Web'de ara: {q}"),
        target: format!("https://www.google.com/search?q={}", crate::ai::urlencode(q)),
        detail: "Google".into(),
        key: String::new(),
    });
    out
}

pub fn fmt_num(v: f64) -> String {
    if v.fract().abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{:.8}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if crate::i18n::en() { s.to_string() } else { s.replace('.', ",") }
    }
}

pub fn calc(s: &str) -> Option<f64> {
    let s = s.replace(',', ".").replace('×', "*").replace('÷', "/").replace('x', "*");
    if !s.chars().any(|c| "+-*/^%()".contains(c)) || !s.chars().all(|c| c.is_ascii_digit() || " .+-*/^%()".contains(c)) {
        return None;
    }
    let toks: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut p = Parser { t: toks, i: 0 };
    let v = p.expr()?;
    if p.i != p.t.len() || !v.is_finite() {
        return None;
    }
    Some(v)
}

struct Parser {
    t: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.t.get(self.i).copied()
    }
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(c) = self.peek() {
            if c == '+' || c == '-' {
                self.i += 1;
                let r = self.term()?;
                v = if c == '+' { v + r } else { v - r };
            } else {
                break;
            }
        }
        Some(v)
    }
    fn term(&mut self) -> Option<f64> {
        let mut v = self.pow()?;
        while let Some(c) = self.peek() {
            if c == '*' || c == '/' {
                self.i += 1;
                let r = self.pow()?;
                v = if c == '*' { v * r } else { v / r };
            } else {
                break;
            }
        }
        Some(v)
    }
    fn pow(&mut self) -> Option<f64> {
        let b = self.unary()?;
        if self.peek() == Some('^') {
            self.i += 1;
            let e = self.pow()?;
            return Some(b.powf(e));
        }
        Some(b)
    }
    fn unary(&mut self) -> Option<f64> {
        if self.peek() == Some('-') {
            self.i += 1;
            return Some(-self.unary()?);
        }
        if self.peek() == Some('+') {
            self.i += 1;
        }
        let mut v = self.atom()?;
        if self.peek() == Some('%') {
            self.i += 1;
            v /= 100.0;
        }
        Some(v)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.peek() == Some('(') {
            self.i += 1;
            let v = self.expr()?;
            if self.peek() != Some(')') {
                return None;
            }
            self.i += 1;
            return Some(v);
        }
        let st = self.i;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '.' {
                self.i += 1;
            } else {
                break;
            }
        }
        self.t[st..self.i].iter().collect::<String>().parse().ok()
    }
}
