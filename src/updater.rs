use crate::{AppEvent, Shared};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default)]
pub struct Update {
    pub version: String,
    pub url: String,
    pub sha_url: Option<String>,
    /// GitHub'ın yüklenen dosya için kendi hesapladığı özet.
    pub sha: Option<String>,
    pub notes: String,
}

#[derive(Clone, Default)]
pub struct UpdState {
    pub available: Option<Update>,
    pub checking: bool,
    pub installing: bool,
    pub last: Option<String>,
}

fn parse(v: &str) -> Vec<u32> {
    v.trim_start_matches(['v', 'V']).split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn newer(remote: &str, local: &str) -> bool {
    let (a, b) = (parse(remote), parse(local));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

fn agent() -> ureq::Agent {
    crate::net::agent_with(Duration::from_secs(30), "Ada-Updater")
}

pub fn check(repo: &str) -> Result<Option<Update>, String> {
    let repo = repo.trim().trim_start_matches("https://github.com/").trim_end_matches('/');
    if !repo.contains('/') {
        return Err("Depo \"kullanıcı/ad\" biçiminde olmalı".into());
    }
    let j: serde_json::Value = agent()
        .get(&format!("https://api.github.com/repos/{repo}/releases/latest"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "Bu depoda yayınlanmış sürüm yok".to_string(),
            _ => "GitHub'a ulaşılamadı".to_string(),
        })?
        .into_json()
        .map_err(|e| e.to_string())?;
    let tag = j["tag_name"].as_str().unwrap_or_default().to_string();
    if !newer(&tag, VERSION) {
        return Ok(None);
    }
    let assets = j["assets"].as_array().cloned().unwrap_or_default();
    let exe = assets.iter().find(|a| a["name"].as_str().map(|n| n.to_lowercase().ends_with(".exe")).unwrap_or(false)).ok_or("Sürümde .exe dosyası yok")?;
    let name = exe["name"].as_str().unwrap_or_default().to_lowercase();
    let sha = assets
        .iter()
        .find(|a| a["name"].as_str().map(|n| n.to_lowercase() == format!("{name}.sha256")).unwrap_or(false))
        .and_then(|a| a["browser_download_url"].as_str().map(str::to_string));
    Ok(Some(Update {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url: exe["browser_download_url"].as_str().unwrap_or_default().to_string(),
        sha_url: sha,
        sha: exe["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_lowercase),
        notes: j["body"].as_str().unwrap_or_default().chars().take(400).collect(),
    }))
}

pub fn run(shared: Arc<Shared>) {
    std::thread::sleep(Duration::from_secs(20));
    let mut waited = u64::MAX;
    loop {
        let (repo, auto) = {
            let c = shared.cfg.lock().unwrap();
            (c.update_repo.clone(), c.auto_update)
        };
        let force = shared.update_check.swap(false, Ordering::AcqRel);
        if !repo.trim().is_empty() && (force || (auto && waited >= 600)) {
            waited = 0;
            shared.update.lock().unwrap().checking = true;
            crate::notify();
            let r = check(&repo);
            let mut u = shared.update.lock().unwrap();
            u.checking = false;
            match r {
                Ok(Some(up)) => {
                    let first = u.available.as_ref().map(|a| a.version != up.version).unwrap_or(true);
                    u.last = Some(format!("Yeni sürüm: {}", up.version));
                    u.available = Some(up.clone());
                    drop(u);
                    if first {
                        shared.events.lock().unwrap().push(AppEvent::Info(format!("Ada {} hazır · Ayarlar > Genel'den güncelle", up.version)));
                    }
                }
                Ok(None) => {
                    u.available = None;
                    u.last = Some(format!("Güncel ({VERSION})"));
                }
                Err(e) => u.last = Some(e),
            }
            crate::notify();
        }
        std::thread::sleep(Duration::from_secs(2));
        waited = waited.saturating_add(2);
    }
}

fn sha256_hex(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::*;
    unsafe {
        let mut out = [0u8; 32];
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out).ok().ok()?;
        Some(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

pub fn install(shared: Arc<Shared>, up: Update) {
    shared.update.lock().unwrap().installing = true;
    crate::notify();
    std::thread::spawn(move || {
        let res = (|| -> Result<(), String> {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let dir = exe.parent().map(PathBuf::from).ok_or("Klasör bulunamadı")?;
            let r = agent().get(&up.url).call().map_err(|_| "İndirilemedi".to_string())?;
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 200 << 20), &mut data).map_err(|e| e.to_string())?;
            if data.len() < 100_000 || &data[..2] != b"MZ" {
                return Err("İndirilen dosya geçersiz".into());
            }
            let have = sha256_hex(&data);
            if up.sha.is_some() && have != up.sha {
                return Err("Doğrulama tutmadı, kurulmadı".into());
            }
            if let Some(su) = &up.sha_url {
                let want = agent().get(su).call().ok().and_then(|r| r.into_string().ok()).unwrap_or_default();
                let want = want.split_whitespace().next().unwrap_or("").to_lowercase();
                if have.as_deref() != Some(want.as_str()) {
                    return Err("Doğrulama tutmadı, kurulmadı".into());
                }
            }
            let new = dir.join("ada.new.exe");
            let old = dir.join("ada.old.exe");
            let put = |p: &PathBuf| {
                let mut f = std::fs::File::create(p)?;
                std::io::Write::write_all(&mut f, &data)?;
                f.sync_all()
            };
            put(&new).map_err(|_| "Klasöre yazılamadı (yönetici izni gerekebilir)".to_string())?;
            if !crate::guard::try_exe(&new, &up.version) {
                let _ = std::fs::remove_file(&new);
                return Err("Yeni sürüm bu bilgisayarda açılmadı".into());
            }
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
            if let Err(e) = std::fs::rename(&new, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(e.to_string());
            }
            std::process::Command::new(&exe).arg("--updated").spawn().map_err(|e| e.to_string())?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                crate::config::save_json("guncellendi.json", &up.version);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(crate::main_hwnd(), crate::WM_APP_QUIT, None, None);
                }
            }
            Err(e) => {
                let mut u = shared.update.lock().unwrap();
                u.installing = false;
                u.last = Some(e.clone());
                drop(u);
                shared.events.lock().unwrap().push(AppEvent::Info(format!("Güncelleme olmadı: {e}")));
                crate::notify();
            }
        }
    });
}

pub fn on_start() -> Option<String> {
    let v: String = crate::config::load_json("guncellendi.json");
    if !v.is_empty() {
        let _ = std::fs::remove_file(crate::config::data_dir().join("guncellendi.json"));
        return Some(v);
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn surum_karsilastirma() {
        assert!(super::newer("v0.2.0", "0.1.0"));
        assert!(!super::newer("0.1.0", "0.1.0"));
        assert!(super::newer("1.0", "0.9.9"));
    }
}
