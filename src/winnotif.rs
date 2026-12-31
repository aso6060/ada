use crate::config::{data_dir, load_json, save_json};
use crate::Shared;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug)]
pub struct WinNote {
    pub id: i64,
    pub aumid: String,
    pub app: String,
    pub title: String,
    pub body: String,
    pub time: i64,
}

#[derive(Default, Clone)]
pub struct WinNotes {
    pub list: Vec<WinNote>,
    pub error: Option<String>,
    pub loaded: bool,
}

fn db_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let p = PathBuf::from(base).join("Microsoft").join("Windows").join("Notifications").join("wpndatabase.db");
    p.exists().then_some(p)
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn texts(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<text") {
        rest = &rest[i + 5..];
        if !rest.starts_with('>') && !rest.starts_with(' ') && !rest.starts_with('/') {
            continue;
        }
        if rest.starts_with('/') || rest.trim_start().starts_with("/>") {
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        if rest[..gt].ends_with('/') {
            rest = &rest[gt + 1..];
            continue;
        }
        rest = &rest[gt + 1..];
        let Some(end) = rest.find("</text>") else { break };
        let t = unescape(rest[..end].trim());
        if !t.is_empty() {
            out.push(t);
        }
        rest = &rest[end + 7..];
    }
    out
}

fn app_name(aumid: &str, cache: &mut HashMap<String, String>) -> String {
    if let Some(n) = cache.get(aumid) {
        return n.clone();
    }
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::*;
    let name = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(format!("shell:AppsFolder\\{aumid}")), None)
            .ok()
            .and_then(|it| it.GetDisplayName(SIGDN_NORMALDISPLAY).ok())
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                s
            })
    }
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| {
        let a = aumid.split('!').next().unwrap_or(aumid);
        let a = a.split('_').next().unwrap_or(a);
        a.rsplit(['.', '\\']).next().unwrap_or(a).to_string()
    });
    cache.insert(aumid.to_string(), name.clone());
    name
}

fn read(cache: &mut HashMap<String, String>) -> Result<Vec<WinNote>, String> {
    let src = db_path().ok_or("Windows bildirim veritabanı bulunamadı")?;
    let tmp = std::env::temp_dir().join(format!("ada_wpn_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    let dst = tmp.join("wpn.db");
    std::fs::copy(&src, &dst).map_err(|_| "Bildirim veritabanı okunamadı".to_string())?;
    for suf in ["-wal", "-shm"] {
        let s = PathBuf::from(format!("{}{suf}", src.display()));
        let d = PathBuf::from(format!("{}{suf}", dst.display()));
        if s.exists() {
            let _ = std::fs::copy(&s, &d);
        } else {
            let _ = std::fs::remove_file(&d);
        }
    }
    let mut rows: Vec<(i64, String, Vec<u8>, i64)> = Vec::new();
    crate::sqlite::query(
        &dst,
        "SELECT n.Id, h.PrimaryId, n.Payload, n.ArrivalTime FROM Notification n JOIN NotificationHandler h ON n.HandlerId = h.RecordId \
         WHERE n.Type = 'toast' ORDER BY n.ArrivalTime DESC LIMIT 80",
        |r| rows.push((r.int(0), r.text(1), r.bytes(2), r.int(3))),
    )?;
    let mut out = Vec::new();
    for (id, aumid, payload, at) in rows {
        let xml = String::from_utf8_lossy(&payload);
        let t = texts(&xml);
        if t.is_empty() {
            continue;
        }
        let title = t[0].clone();
        let body = t[1..].join(" · ");
        let time = if at > 0 { at / 10_000_000 - 11_644_473_600 } else { 0 };
        out.push(WinNote { id, app: app_name(&aumid, cache), aumid, title, body, time });
    }
    Ok(out)
}

pub fn hidden_ids() -> Vec<i64> {
    load_json("bildirim_gizli.json")
}

pub fn save_hidden(v: &[i64]) {
    save_json("bildirim_gizli.json", &v.to_vec());
}

fn stamp() -> Option<SystemTime> {
    let p = db_path()?;
    let wal = PathBuf::from(format!("{}-wal", p.display()));
    let a = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    let b = std::fs::metadata(&wal).and_then(|m| m.modified()).ok();
    a.max(b)
}

pub fn run(shared: Arc<Shared>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let _ = data_dir();
    let mut cache = HashMap::new();
    let mut last: Option<SystemTime> = None;
    loop {
        let s = stamp();
        if s != last || shared.winnotif_refresh.swap(false, std::sync::atomic::Ordering::AcqRel) {
            last = s;
            let r = read(&mut cache);
            {
                let mut w = shared.winnotif.lock().unwrap();
                w.loaded = true;
                match r {
                    Ok(v) => {
                        w.list = v;
                        w.error = None;
                    }
                    Err(e) => w.error = Some(e),
                }
            }
            crate::notify();
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
}

pub fn open_app(aumid: &str) {
    crate::platform::open(&format!("shell:AppsFolder\\{aumid}"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn gercek_veritabani_okunur() {
        // Bildirim geçmişi hiç olmayan makinede dosya bulunmaz.
        if super::db_path().is_some_and(|p| p.exists()) {
            let v = super::read(&mut Default::default()).unwrap();
            println!("bildirim sayisi: {}", v.len());
        }
    }
}
