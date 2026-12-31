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
    Cmd,
}

#[derive(Clone)]
pub struct Entry {
    pub kind: EntryKind,
    pub name: String,
    pub target: String,
    pub detail: String,
    pub key: String,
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
    let (partial, full): (Vec<_>, Vec<_>) = commands(q).into_iter().partition(|e| e.key == PARTIAL);
    out.extend(full);
    if let Some(v) = calc(q) {
        let s = fmt_num(v);
        out.push(Entry { kind: EntryKind::Calc, name: format!("= {s}"), target: s, detail: "Sonuç · kopyalamak için Enter".into(), key: String::new() });
    }
    let fq = fold(q);
    let mut scored: Vec<(i32, &Entry)> = Vec::new();
    for e in &ix.items {
        let Some(s) = score(&e.key, &fq, matches!(e.kind, EntryKind::App | EntryKind::Setting)) else { continue };
        let bonus = match e.kind {
            EntryKind::App => 120,
            EntryKind::Setting => 80,
            EntryKind::Folder => 10,
            _ => 0,
        };
        scored.push((s + bonus + picked(&fq, &e.target), e));
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut seen = std::collections::HashSet::new();
    for (_, e) in scored {
        if e.kind == EntryKind::App && !seen.insert(e.key.clone()) {
            continue;
        }
        out.push(e.clone());
        if out.len() >= 8 {
            break;
        }
    }
    out.extend(partial);
    out.push(Entry {
        kind: EntryKind::Web,
        name: format!("Web'de ara: {q}"),
        target: format!("https://www.google.com/search?q={}", crate::ai::urlencode(q)),
        detail: "Google".into(),
        key: String::new(),
    });
    out
}

/// Adın aramaya ne kadar uyduğu; uymuyorsa `None`. `loose` ise baş harfler ve tek harf hatası da sayılır.
pub fn score(key: &str, q: &str, loose: bool) -> Option<i32> {
    let len = key.len() as i32;
    let words = || key.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    if key == q {
        return Some(1000);
    }
    if key.starts_with(q) {
        return Some(800 - len);
    }
    if words().any(|w| w.starts_with(q)) {
        return Some(600 - len);
    }
    if key.contains(q) {
        return Some(400 - len);
    }
    if !loose {
        return None;
    }
    let n = q.chars().count();
    if n >= 2 && words().filter_map(|w| w.chars().next()).collect::<String>().starts_with(q) {
        return Some(380 - len);
    }
    if n >= 4 && words().any(|w| near(w, q)) {
        return Some(200 - len);
    }
    None
}

/// `q`, sözcüğün başına en çok bir harf hatasıyla uyuyor mu? (eksik, fazla, yanlış ya da yer değişmiş)
fn near(word: &str, q: &str) -> bool {
    let (w, q): (Vec<char>, Vec<char>) = (word.chars().collect(), q.chars().collect());
    if w.first() != q.first() {
        return false;
    }
    let i = w.iter().zip(&q).take_while(|(a, b)| a == b).count();
    let (rw, rq) = (&w[i..], &q[i..]);
    let pre = |a: &[char], b: &[char]| a.len() >= b.len() && a[..b.len()] == *b;
    if rq.is_empty() {
        return true;
    }
    pre(rw, &rq[1..])
        || (!rw.is_empty() && (pre(&rw[1..], &rq[1..]) || pre(&rw[1..], rq)))
        || (rw.len() > 1 && rq.len() > 1 && rw[0] == rq[1] && rw[1] == rq[0] && pre(&rw[2..], &rq[2..]))
}

/// Aynı harflerle daha önce seçilen sonuç öne geçer.
type Picks = std::collections::HashMap<String, (String, u32)>;
static PICKS: std::sync::Mutex<Option<Picks>> = std::sync::Mutex::new(None);
const PICKS_FILE: &str = "arama_secimleri.json";

pub fn picked(fq: &str, target: &str) -> i32 {
    let mut g = PICKS.lock().unwrap();
    let p = g.get_or_insert_with(|| crate::config::load_json(PICKS_FILE));
    p.get(fq).filter(|(t, _)| t == target).map(|(_, n)| 300 + 100 * (*n).min(5) as i32).unwrap_or(0)
}

pub fn remember(q: &str, target: &str) {
    let fq = fold(q.trim());
    if fq.is_empty() || target.starts_with("ada:") {
        return;
    }
    let mut g = PICKS.lock().unwrap();
    let p = g.get_or_insert_with(|| crate::config::load_json(PICKS_FILE));
    if p.len() > 400 {
        p.retain(|_, v| v.1 > 1);
    }
    let e = p.entry(fq).or_insert_with(|| (target.to_string(), 0));
    if e.0 == target {
        e.1 += 1;
    } else {
        *e = (target.to_string(), 1);
    }
    crate::config::save_json(PICKS_FILE, p);
}

/// Başlat menüsünden uygulamaya giden "ada:" komutları.
pub static QUEUE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn cmd(name: String, target: String, detail: &str) -> Entry {
    Entry { kind: EntryKind::Cmd, name, target, detail: detail.into(), key: String::new() }
}

/// "10", "10 dk", "1 saat", "90 sn" gibi bir süreyi saniyeye çevirir; birim yoksa dakika.
fn duration(s: &str) -> Option<u64> {
    let s = s.trim();
    let end = s.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(s.len());
    let n: f64 = s[..end].replace(',', ".").parse().ok()?;
    let mul = match s[end..].trim() {
        "" | "dk" | "dakika" | "min" | "m" | "minutes" => 60.0,
        "sn" | "saniye" | "s" | "sec" | "seconds" => 1.0,
        "sa" | "saat" | "h" | "hour" | "hours" => 3600.0,
        _ => return None,
    };
    let v = (n * mul).round();
    (1.0..=86_400.0).contains(&v).then_some(v as u64)
}

fn date_sum(fq: &str) -> Option<String> {
    let rest = ["bugun", "today"].iter().find_map(|w| fq.strip_prefix(w))?.trim();
    let (sign, rest) = match rest.chars().next()? {
        '+' => (1, &rest[1..]),
        '-' => (-1, &rest[1..]),
        _ => return None,
    };
    let rest = rest.trim();
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let n: i64 = rest[..end].parse().ok()?;
    let days = match rest[end..].trim() {
        "" | "gun" | "day" | "days" => n,
        "hafta" | "week" | "weeks" => n.checked_mul(7)?,
        _ => return None,
    };
    let d = chrono::Local::now().date_naive().checked_add_signed(chrono::Duration::try_days(sign * days)?)?;
    use chrono::Datelike;
    const DAYS: [&str; 7] = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi", "Pazar"];
    Some(format!("{} {}", d.format("%d.%m.%Y"), crate::i18n::tr(DAYS[d.weekday().num_days_from_monday() as usize])))
}

/// Tam yazılmamış komutun işareti.
pub const PARTIAL: &str = "yarim";

pub fn commands(q: &str) -> Vec<Entry> {
    use crate::i18n::trs;
    let q = q.trim();
    let fq = fold(q);
    let (head, rest) = q.split_once(char::is_whitespace).map(|(h, r)| (fold(h), r.trim())).unwrap_or((fq.clone(), ""));
    let mut out = Vec::new();
    if let Some(s) = date_sum(&fq) {
        out.push(Entry { kind: EntryKind::Calc, name: format!("= {s}"), target: s, detail: "Sonuç · kopyalamak için Enter".into(), key: String::new() });
        return out;
    }
    let timer = if matches!(head.as_str(), "sayac" | "zamanlayici" | "timer" | "geri") { duration(&fold(rest)) } else if fq.chars().any(char::is_alphabetic) { duration(&fq) } else { None };
    if let Some(s) = timer {
        out.push(cmd(format!("{} · {}", trs("Zamanlayıcı kur"), crate::stores::fmt_clock(s as f64, false)), format!("ada:sayac:{s}"), "Ada"));
    }
    const SITES: [(&str, &str, &str); 9] = [
        ("yt", "YouTube", "https://www.youtube.com/results?search_query="),
        ("youtube", "YouTube", "https://www.youtube.com/results?search_query="),
        ("gh", "GitHub", "https://github.com/search?q="),
        ("github", "GitHub", "https://github.com/search?q="),
        ("wiki", "Vikipedi", "https://tr.wikipedia.org/w/index.php?search="),
        ("harita", "Google Haritalar", "https://www.google.com/maps/search/"),
        ("maps", "Google Haritalar", "https://www.google.com/maps/search/"),
        ("gorsel", "Google Görseller", "https://www.google.com/search?udm=2&q="),
        ("steam", "Steam", "https://store.steampowered.com/search/?term="),
    ];
    if !rest.is_empty() {
        if let Some((_, name, url)) = SITES.iter().find(|s| s.0 == head.trim_start_matches('!')) {
            out.push(Entry { kind: EntryKind::Web, name: format!("{name}: {rest}"), target: format!("{url}{}", crate::ai::urlencode(rest)), detail: trs(name), key: String::new() });
        }
        // Gün ya da saat geçen bir cümle ajandaya eklenebilir: "yarın 15:00 dişçi".
        let clock = q.split_whitespace().any(|w| w.split_once(':').is_some_and(|(h, m)| m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60)));
        let day = crate::pages::parse_day(q, chrono::Local::now().date_naive()).is_some_and(|(_, r)| !r.trim().is_empty());
        if clock || day {
            out.push(cmd(format!("{}: {q}", trs("Ajandaya ekle")), format!("ada:ekle:{q}"), "Ajanda"));
        }
    }
    const WORDS: [(&[&str], &str, &str); 4] = [
        (&["kilitle", "lock"], "Bilgisayarı kilitle", "ada:kilit"),
        (&["uyanik kal", "stay awake"], "Bir saat uyanık kal", "ada:uyanik:3600"),
        (&["temizlik", "temizle", "clean up"], "Temizlik", "ada:temizlik"),
        (&["pano", "clipboard"], "Kopyaladıkların", "ada:pano"),
    ];
    for (keys, name, target) in WORDS {
        if fq.chars().count() >= 3 && keys.iter().any(|k| k.starts_with(&fq)) {
            let mut e = cmd(trs(name), target.into(), "Ada");
            // Sözcük yarımken uygulamaların önüne geçmez; "kil" + Enter bilgisayarı kilitlemesin.
            if !keys.contains(&fq.as_str()) {
                e.key = PARTIAL.into();
            }
            out.push(e);
        }
    }
    out
}

/// Bildirimdeki giriş kodu: "doğrulama kodunuz 482913" → 482913.
pub fn code_in(text: &str) -> Option<String> {
    let f = fold(text);
    if !["kod", "code", "sifre", "otp", "pin", "dogrulama", "verif", "parola"].iter().any(|k| f.contains(k)) {
        return None;
    }
    let toks: Vec<&str> = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|t| !t.is_empty()).collect();
    let digits = |t: &str| t.len() >= 4 && t.len() <= 8 && t.bytes().all(|b| b.is_ascii_digit());
    // "123 456" ve "123-456" biçimleri de tek koddur.
    if let Some(w) = toks.windows(2).find(|w| w.iter().all(|t| t.len() == 3 && t.bytes().all(|b| b.is_ascii_digit()))) {
        return Some(w.concat());
    }
    if let Some(t) = toks.iter().find(|t| t.len() == 7 && t.as_bytes()[3] == b'-' && digits(&t.replace('-', ""))) {
        return Some(t.replace('-', ""));
    }
    // Yıl gibi görünen dört haneli sayı kod sayılmaz.
    toks.iter().find(|t| digits(t) && !(t.len() == 4 && (t.starts_with("19") || t.starts_with("20")))).map(|t| t.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puanlama() {
        assert!(score("brave", "brave", true) > score("brave browser", "bra", true));
        assert!(score("visual studio code", "vsc", true).is_some());
        // Eksik, fazla, yanlış ve yer değişmiş harf
        for q in ["disord", "disccord", "discorf", "dicsord"] {
            assert!(score("discord", q, true).is_some(), "{q}");
            assert!(score("discord", q, false).is_none(), "{q}");
        }
        assert!(score("steam", "spotify", true).is_none());
        assert!(score("steam", "stxyz", true).is_none());
    }

    #[test]
    fn komutlar() {
        let first = |q: &str| commands(q).first().map(|e| e.target.clone()).unwrap_or_default();
        assert_eq!(first("sayaç 10"), "ada:sayac:600");
        assert_eq!(first("timer 90 sn"), "ada:sayac:90");
        assert_eq!(first("1,5 saat"), "ada:sayac:5400");
        assert_eq!(first("yt lo-fi beats"), format!("https://www.youtube.com/results?search_query={}", crate::ai::urlencode("lo-fi beats")));
        assert_eq!(first("yarın 15:00 dişçi"), "ada:ekle:yarın 15:00 dişçi");
        assert_eq!(first("kilitle"), "ada:kilit");
        assert_eq!(commands("bugün + 90").len(), 1);
        // Yarım komut hiçbir zaman ilk sırada değil.
        let ix = Index { items: vec![Entry { kind: EntryKind::File, name: "kilo.txt".into(), target: "x".into(), detail: String::new(), key: "kilo.txt".into() }], ready: true };
        let v = query(&ix, "kil");
        assert_eq!((v[0].target.as_str(), v[1].target.as_str()), ("x", "ada:kilit"));
        for q in ["10", "brave", "5+5", "a", "", "steam"] {
            assert!(commands(q).is_empty(), "{q}: {:?}", first(q));
        }
        let d = chrono::Local::now().date_naive() + chrono::Duration::days(90);
        assert!(first("bugün + 90").starts_with(&d.format("%d.%m.%Y").to_string()));
        assert!(date_sum("bugun + 99999999999999").is_none());
    }

    #[test]
    fn giris_kodu() {
        let c = |s: &str| code_in(s).unwrap_or_default();
        assert_eq!(c("Doğrulama kodunuz: 482913. Kimseyle paylaşmayın."), "482913");
        assert_eq!(c("G-482913 is your Google verification code"), "");
        assert_eq!(c("Your code is 123 456"), "123456");
        assert_eq!(c("Steam Guard code: 123-456"), "123456");
        assert_eq!(c("Toplantı 2026 yılında"), "");
        assert_eq!(c("Şifreniz 2026 yılında değişti"), "");
        assert_eq!(c("Kargonuz 482913 numarayla yolda"), "");
    }
}
