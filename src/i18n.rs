use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn apply(setting: u8) {
    let l = match setting {
        1 => 0,
        2 => 1,
        _ => {
            let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
            if id & 0x3ff == 0x1f {
                0
            } else {
                1
            }
        }
    };
    LANG.store(l, Ordering::Relaxed);
}

pub fn en() -> bool {
    LANG.load(Ordering::Relaxed) == 1
}

enum Part {
    Lit(&'static str),
    Num,
    Any(bool),
}

fn parts(mut p: &'static str) -> Vec<Part> {
    let mut v = Vec::new();
    while !p.is_empty() {
        let at = [("#", 0u8), ("{}", 1), ("{=}", 2)].into_iter().filter_map(|(m, k)| p.find(m).map(|i| (i, m.len(), k))).min();
        let Some((i, n, k)) = at else {
            v.push(Part::Lit(p));
            break;
        };
        if i > 0 {
            v.push(Part::Lit(&p[..i]));
        }
        v.push(match k {
            0 => Part::Num,
            1 => Part::Any(true),
            _ => Part::Any(false),
        });
        p = &p[i + n..];
    }
    v
}

struct Dict {
    words: HashMap<&'static str, &'static str>,
    pats: Vec<(Vec<Part>, Vec<Part>)>,
}

fn dict() -> &'static Dict {
    static D: OnceLock<Dict> = OnceLock::new();
    D.get_or_init(|| {
        let (mut words, mut pats) = (HashMap::new(), Vec::new());
        for &(k, v) in crate::i18n_en::EN {
            if k.contains('#') || k.contains("{}") || k.contains("{=}") {
                pats.push((parts(k), parts(v)));
            } else {
                words.insert(k, v);
            }
        }
        Dict { words, pats }
    })
}

fn num_len(s: &str) -> usize {
    let b = s.as_bytes();
    let mut n = 0;
    while n < b.len() && (b[n].is_ascii_digit() || (n > 0 && matches!(b[n], b'.' | b',') && b.get(n + 1).is_some_and(u8::is_ascii_digit))) {
        n += 1;
    }
    n
}

fn matches(pat: &[Part], mut s: &str) -> Option<Vec<String>> {
    let mut caps = Vec::new();
    for (i, p) in pat.iter().enumerate() {
        match p {
            Part::Lit(l) => s = s.strip_prefix(l)?,
            Part::Num => {
                let n = num_len(s);
                if n == 0 {
                    return None;
                }
                caps.push(s[..n].replace(',', "."));
                s = &s[n..];
            }
            Part::Any(deep) => {
                let n = match pat.get(i + 1) {
                    Some(Part::Lit(l)) if i + 2 == pat.len() => s.strip_suffix(l)?.len(),
                    Some(Part::Lit(l)) => s.find(l)?,
                    _ => s.len(),
                };
                if n == 0 {
                    return None;
                }
                caps.push(if *deep { tr(&s[..n]).into_owned() } else { s[..n].to_string() });
                s = &s[n..];
            }
        }
    }
    s.is_empty().then_some(caps)
}

fn lookup(s: &str) -> Option<String> {
    let d = dict();
    if let Some(t) = d.words.get(s) {
        return Some(t.to_string());
    }
    for (pat, out) in &d.pats {
        if let Some(caps) = matches(pat, s) {
            let mut it = caps.into_iter();
            return Some(out.iter().map(|p| if let Part::Lit(l) = p { l.to_string() } else { it.next().unwrap_or_default() }).collect());
        }
    }
    for sep in ["\n", "\t", " · "] {
        if s.contains(sep) {
            return Some(s.split(sep).map(tr).collect::<Vec<_>>().join(sep));
        }
    }
    let core = s.trim();
    if core.len() != s.len() && !core.is_empty() {
        let at = s.len() - s.trim_start().len();
        return Some(format!("{}{}{}", &s[..at], tr(core), &s[at + core.len()..]));
    }
    if let Some(r) = s.strip_prefix('%') {
        let n = num_len(r);
        if n > 0 && !r[n..].chars().any(char::is_alphanumeric) || n > 0 && r[n..].ends_with('°') {
            return Some(format!("{}%{}", &r[..n], &r[n..]));
        }
    }
    None
}

pub fn tr(s: &str) -> Cow<'_, str> {
    if !en() || s.is_empty() {
        return Cow::Borrowed(s);
    }
    thread_local! {
        static CACHE: RefCell<HashMap<String, Option<String>>> = RefCell::new(HashMap::new());
    }
    if let Some(hit) = CACHE.with(|c| c.borrow().get(s).cloned()) {
        return hit.map_or(Cow::Borrowed(s), Cow::Owned);
    }
    let r = lookup(s);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 2000 {
            c.clear();
        }
        c.insert(s.to_string(), r.clone());
    });
    r.map_or(Cow::Borrowed(s), Cow::Owned)
}

pub fn trs(s: &str) -> String {
    tr(s).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sozluk_tutarli() {
        let mut seen = std::collections::HashSet::new();
        let count = |s: &str| s.matches('#').count() + s.matches("{}").count() + s.matches("{=}").count();
        for (k, v) in crate::i18n_en::EN {
            assert!(seen.insert(k), "yinelenen: {k}");
            assert_eq!(count(k), count(v), "yer tutucu: {k}");
        }
    }

    #[test]
    fn ceviri() {
        super::apply(2);
        assert_eq!(super::tr("Raf"), "Shelf");
        assert_eq!(super::tr("Bağlı · pil bilgisi yok"), "Connected · no battery info");
        assert_eq!(super::tr("Wi-Fi · açık"), "Wi-Fi · on");
        assert_eq!(super::tr("12 dosya"), "12 files");
        assert_eq!(super::tr("3 tamamlandı"), "3 done");
        assert_eq!(super::tr("bilinmeyen metin"), "bilinmeyen metin");
        assert_eq!(super::tr("2 sa 15 dk"), "2 h 15 min");
        assert_eq!(super::tr("ekran başında  ·  günde ort. 1 sa 5 dk"), "of screen time  ·  daily avg. 1 h 5 min");
        assert_eq!(super::tr("Ekran görüntüsü (alan)\tCtrl+Alt+S"), "Screenshot (area)\tCtrl+Alt+S");
        assert_eq!(super::tr("1,5 saat sonra"), "in 1.5 hours");
        assert_eq!(super::tr("%50"), "50%");
        assert_eq!(super::tr("%50 45°"), "50% 45°");
        assert_eq!(super::tr("Hata: API anahtarı geçersiz"), "Error: Invalid API key");
        assert_eq!(super::tr("14:00 civarı kar bekleniyor (%70)"), "Snow expected around 14:00 (70%)");
        assert_eq!(super::tr("\"hesap\" için web'de ara"), "Search the web for \"hesap\"");
        super::apply(1);
        assert_eq!(super::tr("Raf"), "Raf");
    }
}
