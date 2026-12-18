use crate::config::data_dir;
use crate::{AppEvent, Shared};
use std::path::PathBuf;
use std::sync::Arc;

pub const CATS: [(&str, &str); 8] = [
    ("Sakin", "minimalism"),
    ("Doğa", "nature"),
    ("Uzay", "space"),
    ("Şehir", "city"),
    ("Dağ", "mountains"),
    ("Deniz", "ocean"),
    ("Soyut", "abstract"),
    ("Hayvan", "animals"),
];

#[derive(Clone, Default)]
pub struct WallItem {
    pub id: String,
    pub thumb_url: String,
    pub full_url: String,
    pub thumb: Option<String>,
}

#[derive(Clone, Default)]
pub struct Walls {
    pub cat: usize,
    pub items: Vec<WallItem>,
    pub loading: bool,
    pub applying: Option<String>,
    pub error: Option<String>,
}

fn dir(sub: &str) -> PathBuf {
    let d = data_dir().join("duvar").join(sub);
    let _ = std::fs::create_dir_all(&d);
    d
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(25)).user_agent("Ada/0.1").build()
}

fn screen() -> (u32, u32) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe { (GetSystemMetrics(SM_CXSCREEN).max(640) as u32, GetSystemMetrics(SM_CYSCREEN).max(480) as u32) }
}

fn fetch_list(cat: usize, page: u32) -> Result<Vec<WallItem>, String> {
    let (w, h) = screen();
    let q = CATS[cat % CATS.len()].1;
    let url = format!("https://wallhaven.cc/api/v1/search?q={q}&categories=100&purity=100&sorting=random&seed=ada{page}&atleast={w}x{h}&ratios=landscape");
    let wh = agent().get(&url).call().ok().and_then(|r| r.into_json::<serde_json::Value>().ok());
    let mut v: Vec<WallItem> = wh
        .as_ref()
        .and_then(|j| j["data"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    Some(WallItem {
                        id: format!("wh_{}", x["id"].as_str()?),
                        thumb_url: x["thumbs"]["small"].as_str()?.to_string(),
                        full_url: x["path"].as_str()?.to_string(),
                        thumb: None,
                    })
                })
                .take(18)
                .collect()
        })
        .unwrap_or_default();
    if v.is_empty() {
        let p = (page as usize + cat * 7) % 30 + 1;
        let j: serde_json::Value = agent()
            .get(&format!("https://picsum.photos/v2/list?page={p}&limit=18"))
            .call()
            .map_err(|_| "Galeriye bağlanılamadı".to_string())?
            .into_json()
            .map_err(|e| e.to_string())?;
        v = j
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        let id = x["id"].as_str()?.to_string();
                        Some(WallItem {
                            thumb_url: format!("https://picsum.photos/id/{id}/320/180"),
                            full_url: format!("https://picsum.photos/id/{id}/{w}/{h}"),
                            id: format!("ps_{id}"),
                            thumb: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    if v.is_empty() {
        Err("Bu kategoride resim bulunamadı".into())
    } else {
        Ok(v)
    }
}

fn download(url: &str, to: &PathBuf) -> bool {
    if to.exists() {
        return true;
    }
    let Ok(r) = agent().get(url).call() else { return false };
    let mut buf = Vec::new();
    if std::io::Read::read_to_end(&mut r.into_reader().take(40 << 20), &mut buf).is_err() || buf.len() < 512 {
        return false;
    }
    let tmp = to.with_extension("part");
    std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, to).is_ok()
}

use std::io::Read as _;

pub fn load(shared: Arc<Shared>, cat: usize, page: u32) {
    {
        let mut w = shared.walls.lock().unwrap();
        w.cat = cat;
        w.loading = true;
        w.error = None;
        w.items.clear();
    }
    crate::notify();
    std::thread::spawn(move || {
        match fetch_list(cat, page) {
            Ok(items) => {
                shared.walls.lock().unwrap().items = items.clone();
                crate::notify();
                let td = dir("kucuk");
                for it in items {
                    let p = td.join(format!("{}.jpg", it.id));
                    if download(&it.thumb_url, &p) {
                        let mut w = shared.walls.lock().unwrap();
                        if let Some(x) = w.items.iter_mut().find(|x| x.id == it.id) {
                            x.thumb = Some(p.to_string_lossy().to_string());
                        }
                        drop(w);
                        crate::notify();
                    }
                }
            }
            Err(e) => shared.walls.lock().unwrap().error = Some(e),
        }
        shared.walls.lock().unwrap().loading = false;
        crate::notify();
    });
}

fn cover(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let s = (dw as f32 / sw as f32).max(dh as f32 / sh as f32);
    let (cw, ch) = (dw as f32 / s, dh as f32 / s);
    let (ox, oy) = ((sw as f32 - cw) / 2.0, (sh as f32 - ch) / 2.0);
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    let px = |x: u32, y: u32, c: usize| src[((y.min(sh - 1) * sw + x.min(sw - 1)) * 4) as usize + c] as f32;
    for y in 0..dh {
        let fy = oy + (y as f32 + 0.5) / s - 0.5;
        let y0 = fy.floor().max(0.0) as u32;
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..dw {
            let fx = ox + (x as f32 + 0.5) / s - 0.5;
            let x0 = fx.floor().max(0.0) as u32;
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);
            let o = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                let a = px(x0, y0, c) * (1.0 - tx) + px(x0 + 1, y0, c) * tx;
                let b = px(x0, y0 + 1, c) * (1.0 - tx) + px(x0 + 1, y0 + 1, c) * tx;
                out[o + c] = (a * (1.0 - ty) + b * ty).round() as u8;
            }
        }
    }
    out
}

fn set_desktop(path: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, windows::core::w!("Control Panel\\Desktop"), 0, KEY_SET_VALUE, &mut key).is_ok() {
            for (n, v) in [(windows::core::w!("WallpaperStyle"), "10"), (windows::core::w!("TileWallpaper"), "0")] {
                let w: Vec<u16> = v.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = RegSetValueExW(key, n, 0, REG_SZ, Some(std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2)));
            }
            let _ = RegCloseKey(key);
        }
        let h = HSTRING::from(path);
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(h.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE).is_ok()
    }
}

pub fn apply(shared: Arc<Shared>, item: WallItem, quiet: bool) {
    shared.walls.lock().unwrap().applying = Some(item.id.clone());
    crate::notify();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let ext = if item.full_url.ends_with(".png") { "png" } else { "jpg" };
        let raw = dir("ham").join(format!("{}.{ext}", item.id));
        let ok = download(&item.full_url, &raw)
            && (|| {
                let (sw, sh, px) = crate::convert::decode(&raw.to_string_lossy(), 0)?;
                let (dw, dh) = screen();
                let out = cover(&px, sw, sh, dw, dh);
                let ad = dir("uygulanan");
                if let Ok(rd) = std::fs::read_dir(&ad) {
                    for e in rd.flatten() {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
                let dst = ad.join(format!("ada_{}.jpg", crate::stores::now_ts()));
                (crate::convert::save_image(&dst, dw, dh, &out, "jpg") && set_desktop(&dst.to_string_lossy())).then_some(())
            })()
            .is_some();
        if let Ok(rd) = std::fs::read_dir(dir("ham")) {
            let mut v: Vec<_> = rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
            v.sort();
            while v.len() > 12 {
                let _ = std::fs::remove_file(v.remove(0).1);
            }
        }
        shared.walls.lock().unwrap().applying = None;
        if !ok {
            shared.events.lock().unwrap().push(AppEvent::Info("Duvar kağıdı uygulanamadı".into()));
        } else if !quiet {
            shared.events.lock().unwrap().push(AppEvent::Info("Duvar kağıdı değişti".into()));
        }
        crate::notify();
    });
}

pub fn daily(shared: Arc<Shared>, cat: usize) {
    std::thread::spawn(move || {
        let page = (crate::stores::now_ts() / 86400) as u32;
        if let Ok(items) = fetch_list(cat, page) {
            let i = (crate::stores::now_ts() as usize / 7) % items.len();
            apply(shared, items[i].clone(), true);
        }
    });
}
