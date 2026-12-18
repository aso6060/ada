use crate::{notify, Shared};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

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
            if p.exists() {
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

fn gemini(key: &str, contents: Value, system: &str) -> Result<String, String> {
    let body = json!({
        "contents": contents,
        "systemInstruction": {"parts": [{"text": system}]},
    });
    let mut last_err = String::new();
    for m in MODELS {
        let r = ureq::post(&format!("{BASE}/{m}:generateContent"))
            .set("x-goog-api-key", key)
            .timeout(Duration::from_secs(60))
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
    shared.ai.lock().unwrap().tr_busy = true;
    std::thread::spawn(move || {
        let lang = LANGS.iter().find(|l| l.0 == to).map(|l| l.1).unwrap_or("İngilizce");
        let (out, note) = if !key.is_empty() {
            let c = json!([{"role": "user", "parts": [{"text": text}]}]);
            match gemini(&key, c, &format!("Verilen metni {lang} diline çevir. Sadece çeviriyi yaz, açıklama ekleme.")) {
                Ok(t) => (t.trim().to_string(), "Çeviri: Gemini".to_string()),
                Err(e) => (crate::i18n::trs(&format!("Hata: {e}")), String::new()),
            }
        } else {
            (mymemory(&text, &to).unwrap_or_else(|| crate::i18n::trs("Çevrilemedi (internet?)")), "Çeviri: MyMemory (ücretsiz, günlük sınırlı). Gemini anahtarı girersen daha iyi çevirir.".to_string())
        };
        let mut a = shared.ai.lock().unwrap();
        a.tr_busy = false;
        a.tr_out = out;
        a.tr_note = note;
        drop(a);
        notify();
    });
}

fn mymemory(text: &str, to: &str) -> Option<String> {
    let tr_chars = text.chars().any(|c| "çğıöşüÇĞİÖŞÜ".contains(c));
    let src = if to == "tr" { "en" } else if tr_chars || to != "tr" { "tr" } else { "en" };
    let mut out = Vec::new();
    for chunk in text.split("\n\n") {
        let chunk: String = chunk.chars().take(480).collect();
        if chunk.trim().is_empty() {
            continue;
        }
        let v: Value = ureq::get("https://api.mymemory.translated.net/get")
            .query("q", &chunk)
            .query("langpair", &format!("{src}|{to}"))
            .timeout(Duration::from_secs(20))
            .call()
            .ok()?
            .into_json()
            .ok()?;
        out.push(v["responseData"]["translatedText"].as_str()?.to_string());
    }
    Some(out.join("\n\n"))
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
