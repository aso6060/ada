use crate::{notify, Shared};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

static TR_SEQ: AtomicU64 = AtomicU64::new(0);

pub const KEY_PAGE: &str = "https://aistudio.google.com/apikey";
const BASE: &str = "https://generativelanguage.googleapis.com/v1beta/models";
const MODELS: [&str; 3] = ["gemini-flash-latest", "gemini-2.5-flash", "gemini-2.0-flash"];

pub const ASSISTANTS: [(&str, &str, Option<&str>, &str, u32); 8] = [
    ("Gemini", "https://gemini.google.com/app", None, "gemini.google.com", 0x4F7DF3),
    ("ChatGPT", "https://chatgpt.com/", Some("https://chatgpt.com/?q={q}"), "chatgpt.com", 0x10A37F),
    ("Claude", "https://claude.ai/new", Some("https://claude.ai/new?q={q}"), "claude.ai", 0xD97757),
    ("Copilot", "https://copilot.microsoft.com/", Some("https://copilot.microsoft.com/?q={q}"), "copilot.microsoft.com", 0x3B82F6),
    ("Perplexity", "https://www.perplexity.ai/", Some("https://www.perplexity.ai/search?q={q}"), "perplexity.ai", 0x20808D),
    ("DeepSeek", "https://chat.deepseek.com/", None, "deepseek.com", 0x4D6BFE),
    ("Grok", "https://grok.com/", Some("https://grok.com/?q={q}"), "grok.com", 0x4B5563),
    ("Le Chat", "https://chat.mistral.ai/chat", Some("https://chat.mistral.ai/chat?q={q}"), "mistral.ai", 0xF97316),
];

pub fn logo_path(domain: &str) -> std::path::PathBuf {
    crate::config::data_dir().join("logolar").join(format!("{domain}.png"))
}

pub fn ensure_logos() {
    std::thread::spawn(|| {
        let dir = crate::config::data_dir().join("logolar");
        let _ = std::fs::create_dir_all(&dir);
        let mut got = false;
        for (_, _, _, domain, _) in ASSISTANTS {
            let p = logo_path(domain);
            if p.metadata().map(|m| m.len() >= 64).unwrap_or(false) {
                continue;
            }
            let url = format!("https://www.google.com/s2/favicons?domain={domain}&sz=128");
            let Ok(resp) = ureq::get(&url).timeout(Duration::from_secs(10)).call() else { continue };
            let mut buf = Vec::new();
            if std::io::Read::read_to_end(&mut resp.into_reader(), &mut buf).is_err() || buf.len() < 64 || &buf[1..4] != b"PNG" {
                continue;
            }
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, &p).is_ok() {
                got = true;
            }
        }
        if got {
            notify();
        }
    });
}

pub const LANGS: [(&str, &str); 8] = [
    ("tr", "Türkçe"),
    ("en", "İngilizce"),
    ("de", "Almanca"),
    ("fr", "Fransızca"),
    ("es", "İspanyolca"),
    ("ar", "Arapça"),
    ("ru", "Rusça"),
    ("it", "İtalyanca"),
];

#[derive(Default, Clone)]
pub struct AiState {
    pub chat: Vec<(bool, String)>,
    pub busy: bool,
    pub tr_out: String,
    pub tr_busy: bool,
    pub tr_note: String,
    pub tr_src: String,
    pub test: String,
}

pub fn urlencode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push_str("%20"),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

fn gemini_timeout(key: &str, contents: Value, system: &str, secs: u64) -> Result<String, String> {
    let body = json!({
        "contents": contents,
        "systemInstruction": {"parts": [{"text": system}]},
    });
    let mut last_err = String::new();
    for m in MODELS {
        let r = ureq::post(&format!("{BASE}/{m}:generateContent"))
            .set("x-goog-api-key", key)
            .timeout(Duration::from_secs(secs))
            .send_json(body.clone());
        match r {
            Ok(resp) => {
                let v: Value = resp.into_json().map_err(|e| e.to_string())?;
                let parts = v["candidates"][0]["content"]["parts"].as_array().cloned().unwrap_or_default();
                let text: String = parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("");
                if text.is_empty() {
                    return Err("Boş cevap geldi".into());
                }
                return Ok(text);
            }
            Err(ureq::Error::Status(404, _)) => {
                last_err = format!("{m} bulunamadı");
                continue;
            }
            Err(ureq::Error::Status(code, resp)) => {
                let msg = resp
                    .into_json::<Value>()
                    .ok()
                    .and_then(|v| v["error"]["message"].as_str().map(|s| s.to_string()))
                    .unwrap_or_default();
                return Err(match code {
                    400 | 403 if msg.to_lowercase().contains("api key") => "API anahtarı geçersiz".into(),
                    429 => "Kota doldu, biraz sonra tekrar dene".into(),
                    _ => format!("HTTP {code}: {msg}"),
                });
            }
            Err(e) => return Err(format!("Bağlantı hatası: {e}")),
        }
    }
    Err(last_err)
}

fn gemini(key: &str, contents: Value, system: &str) -> Result<String, String> {
    gemini_timeout(key, contents, system, 30)
}

pub fn plain(s: &str) -> String {
    let mut out = String::new();
    for line in s.lines() {
        let l = line.trim_start_matches('#').trim_start();
        let l = if let Some(r) = l.strip_prefix("* ").or_else(|| l.strip_prefix("- ")) { format!("• {r}") } else { l.to_string() };
        out.push_str(&l.replace("**", "").replace("__", "").replace('`', ""));
        out.push('\n');
    }
    out.trim_end().to_string()
}

pub fn ask(shared: Arc<Shared>, question: String) {
    let key = shared.cfg.lock().unwrap().gemini_key.trim().to_string();
    {
        let mut a = shared.ai.lock().unwrap();
        a.chat.push((true, question));
        if key.is_empty() {
            a.chat.push((false, crate::i18n::trs("Adadan soru sormak için ücretsiz bir Gemini API anahtarı gerekiyor. Anahtarı alıp Ayarlar › Yapay zekâ bölümüne yapıştır.")));
            return;
        }
        a.busy = true;
    }
    std::thread::spawn(move || {
        let history = shared.ai.lock().unwrap().chat.clone();
        let contents: Vec<Value> = history
            .iter()
            .rev()
            .take(12)
            .rev()
            .map(|(u, t)| json!({"role": if *u {"user"} else {"model"}, "parts": [{"text": t}]}))
            .collect();
        let r = gemini(&key, Value::Array(contents), "Kısa ve net cevap ver. Kullanıcı hangi dilde yazdıysa o dilde cevapla.");
        let mut a = shared.ai.lock().unwrap();
        a.busy = false;
        a.chat.push((false, match r {
            Ok(t) => plain(&t),
            Err(e) => crate::i18n::trs(&format!("Hata: {e}")),
        }));
        drop(a);
        notify();
    });
}

pub fn translate(shared: Arc<Shared>, text: String, to: String) {
    let key = shared.cfg.lock().unwrap().gemini_key.trim().to_string();
    let seq = TR_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    shared.ai.lock().unwrap().tr_busy = true;
    std::thread::spawn(move || {
        let (out, note, src_code) = run_translate(&text, &to, &key);
        if TR_SEQ.load(Ordering::Acquire) != seq {
            return;
        }
        let mut a = shared.ai.lock().unwrap();
        a.tr_busy = false;
        a.tr_out = out;
        a.tr_note = note;
        a.tr_src = src_code;
        drop(a);
        notify();
    });
}

fn base_lang(code: &str) -> String {
    code.split(['-', '_']).next().unwrap_or(code).to_ascii_lowercase()
}

fn run_translate(text: &str, to: &str, key: &str) -> (String, String, String) {
    let mut target = to.to_string();
    if let Some((mut res, mut src)) = google_translate(text, &target).or_else(|| google_gtx(text, &target)) {
        if let Some(s) = &src {
            let bs = base_lang(s);
            if bs == target {
                let alt = if target == "tr" { "en" } else { "tr" };
                if let Some((r2, s2)) = google_translate(text, alt).or_else(|| google_gtx(text, alt)) {
                    target = alt.to_string();
                    res = r2;
                    src = s2.or(Some(bs));
                }
            }
        }
        let to_name = lang_name(&target);
        let src_code = src.as_deref().map(base_lang).unwrap_or_default();
        let note = match &src {
            Some(s) => format!("{} → {to_name}", lang_name(s)),
            None => format!("Çeviri → {to_name}"),
        };
        return (res, note, src_code);
    }
    if let Some((res, src)) = mymemory(text, &target) {
        let to_name = lang_name(&target);
        let src_code = src.as_deref().map(base_lang).unwrap_or_default();
        let note = match &src {
            Some(s) => format!("{} → {to_name}", lang_name(s)),
            None => format!("MyMemory → {to_name}"),
        };
        return (res, note, src_code);
    }
    if !key.is_empty() {
        let to_name = lang_name(&target);
        let c = json!([{"role": "user", "parts": [{"text": text}]}]);
        let sys = format!("Verilen metnin kaynak dilini otomatik algıla ve anlamını, tonunu ve satır yapısını koruyarak doğal ve doğru bir şekilde {to_name} diline çevir. Yalnızca çeviriyi yaz, başka hiçbir açıklama ekleme.");
        if let Ok(t) = gemini_timeout(key, c, &sys, 12) {
            return (t.trim().to_string(), format!("Gemini → {to_name}"), String::new());
        }
    }
    (crate::i18n::trs("Çevrilemedi (internet?)"), String::new(), String::new())
}

fn lang_name(code: &str) -> String {
    let c = code.split(['-', '_']).next().unwrap_or(code).to_ascii_lowercase();
    if let Some((_, n)) = LANGS.iter().find(|l| l.0 == c) {
        return (*n).to_string();
    }
    match c.as_str() {
        "ja" => "Japonca".into(),
        "ko" => "Korece".into(),
        "zh" => "Çince".into(),
        "pt" => "Portekizce".into(),
        "nl" => "Felemenkçe".into(),
        "pl" => "Lehçe".into(),
        "uk" => "Ukraynaca".into(),
        "el" => "Yunanca".into(),
        "az" => "Azerbaycanca".into(),
        _ => c.to_uppercase(),
    }
}

fn google_gtx(text: &str, to: &str) -> Option<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut detected: Option<String> = None;
    for chunk in split_chunks(text, 1200) {
        if chunk.trim().is_empty() {
            out.push(chunk);
            continue;
        }
        let v: Value = ureq::get("https://translate.googleapis.com/translate_a/single")
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
            .query("client", "gtx")
            .query("sl", "auto")
            .query("tl", to)
            .query("dt", "t")
            .query("q", &chunk)
            .timeout(Duration::from_secs(10))
            .call()
            .ok()?
            .into_json()
            .ok()?;
        let segs = v.get(0)?.as_array()?;
        let mut piece = String::new();
        for seg in segs {
            if let Some(s) = seg.get(0).and_then(|x| x.as_str()) {
                piece.push_str(s);
            }
        }
        if detected.is_none() {
            detected = v.get(2).and_then(|x| x.as_str()).map(|s| s.to_string());
        }
        if piece.is_empty() {
            return None;
        }
        out.push(piece);
    }
    if out.is_empty() { None } else { Some((out.join("\n"), detected)) }
}

fn split_chunks(text: &str, limit: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    for line in text.split('\n') {
        let add = if cur.is_empty() { line.len() } else { line.len() + 1 };
        if !cur.is_empty() && cur.len() + add > limit {
            chunks.push(std::mem::take(&mut cur));
        }
        if line.len() > limit {
            let mut sub = String::new();
            for word in line.split_inclusive(' ') {
                if !sub.is_empty() && sub.len() + word.len() > limit {
                    chunks.push(std::mem::take(&mut sub));
                }
                sub.push_str(word);
            }
            if !sub.is_empty() {
                cur = sub;
            }
        } else {
            if !cur.is_empty() {
                cur.push('\n');
            }
            cur.push_str(line);
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

fn google_translate(text: &str, to: &str) -> Option<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut detected: Option<String> = None;
    for chunk in split_chunks(text, 1400) {
        if chunk.trim().is_empty() {
            out.push(chunk);
            continue;
        }
        let v: Value = ureq::get("https://clients5.google.com/translate_a/t")
            .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
            .query("client", "dict-chrome-ex")
            .query("sl", "auto")
            .query("tl", to)
            .query("q", &chunk)
            .timeout(Duration::from_secs(15))
            .call()
            .ok()?
            .into_json()
            .ok()?;
        let arr = v.as_array()?;
        let mut piece = String::new();
        for item in arr {
            if let Some(pair) = item.as_array() {
                if let Some(s) = pair.first().and_then(|x| x.as_str()) {
                    piece.push_str(s);
                }
                if detected.is_none() {
                    detected = pair.get(1).and_then(|x| x.as_str()).map(|s| s.to_string());
                }
            } else if let Some(s) = item.as_str() {
                piece.push_str(s);
            }
        }
        if piece.is_empty() {
            return None;
        }
        out.push(piece);
    }
    if out.is_empty() { None } else { Some((out.join("\n"), detected)) }
}

fn mymemory(text: &str, to: &str) -> Option<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut detected: Option<String> = None;
    for chunk in split_chunks(text, 450) {
        if chunk.trim().is_empty() {
            out.push(chunk);
            continue;
        }
        let v: Value = ureq::get("https://api.mymemory.translated.net/get")
            .query("q", &chunk)
            .query("langpair", &format!("Autodetect|{to}"))
            .query("mt", "1")
            .timeout(Duration::from_secs(15))
            .call()
            .ok()?
            .into_json()
            .ok()?;
        let neural = v["matches"]
            .as_array()
            .and_then(|m| m.iter().find(|x| x["model"].as_str() == Some("neural")))
            .and_then(|x| x["translation"].as_str());
        let t = neural.or_else(|| v["responseData"]["translatedText"].as_str())?;
        if t.contains("MYMEMORY WARNING") {
            return None;
        }
        if detected.is_none() {
            detected = v["responseData"]["detectedLanguage"].as_str().map(|s| s.to_string());
        }
        out.push(t.to_string());
    }
    if out.is_empty() { None } else { Some((out.join("\n"), detected)) }
}

pub fn test_key(shared: Arc<Shared>) {
    let key = shared.cfg.lock().unwrap().gemini_key.trim().to_string();
    shared.ai.lock().unwrap().test = "Deneniyor…".into();
    std::thread::spawn(move || {
        let c = json!([{"role": "user", "parts": [{"text": "Sadece 'tamam' yaz."}]}]);
        let r = if key.is_empty() { Err("Anahtar boş".to_string()) } else { gemini(&key, c, "Kısa cevap ver.") };
        shared.ai.lock().unwrap().test = match r {
            Ok(_) => "✓ Anahtar çalışıyor".into(),
            Err(e) => format!("✗ {e}"),
        };
        notify();
    });
}
