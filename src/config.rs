use crate::theme::{mix, tone, Th, SWATCHES, THEMES};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub start_top_center: bool,
    pub pos: Option<(i32, i32)>,
    pub auto_collapse: bool,
    pub hover_mode: u8,
    pub hover_delay: u32,
    pub collapse_delay: u32,
    pub wheel_volume: bool,
    pub show_seconds: bool,
    pub pill_scores: bool,
    pub teams: Vec<String>,
    pub goal_alerts: bool,
    pub health_on: bool,
    pub capture_delay: bool,
    pub pill_temps: bool,
    pub pill_lyrics: bool,
    pub hide_fullscreen: bool,
    pub fs_alerts: bool,
    pub start_with_windows: bool,
    pub gpu_temp: bool,
    pub music_bars: bool,
    pub sounds: bool,
    pub game_quiet: bool,
    pub weather_alerts: bool,
    pub auto_hide: bool,
    pub auto_hide_delay: u32,
    pub anim_speed: u8,
    pub theme: u8,
    pub accent: Option<u8>,
    pub opacity: u8,
    pub ui_scale: u8,
    pub pill_scale: u8,
    pub temp_f: bool,
    pub weather_place: Option<(String, f64, f64)>,
    pub gemini_key: String,
    pub translate_from: String,
    pub translate_to: String,
    pub tabs_hidden: Vec<String>,
    pub tabs_order: Vec<String>,
    pub tab: String,
    pub settings_sub: u8,
    pub ai_mode: u8,
    pub notch: bool,
    pub art_colors: bool,
    pub wall_accent: bool,
    #[serde(default)]
    pub wall_color: Option<[f32; 3]>,
    pub charge_anim: bool,
    pub osd: bool,
    pub key_notices: bool,
    pub privacy_dots: bool,
    pub show_jobs: bool,
    pub hide_apps: Vec<String>,
    pub follow_mouse: bool,
    pub pos_locked: bool,
    pub hide_in_capture: bool,
    pub hide_key: Option<(u32, u32)>,
    pub rec_audio: bool,
    pub ics_url: String,
    pub media_mode: u8,
    pub web_service: String,
    pub clip_secret_keep: bool,
    pub idle_mode: u8,
    pub shrink_maximized: bool,
    pub space_preview: bool,
    pub win_notifs: bool,
    pub shelf_move: bool,
    pub dock_on: bool,
    pub dock_pins: Vec<String>,
    pub dock_pos: u8,
    pub dock_float: bool,
    pub dock_autohide: u8,
    pub dock_hide_taskbar: bool,
    pub dock_clock: bool,
    pub dock_opacity: u8,
    pub osd_color: u8,
    pub dock_size: u8,
    pub taskbar_saved: Option<u32>,
    pub fences_on: bool,
    pub fences_hide_icons: bool,
    pub fences_opacity: u8,
    #[serde(default)]
    pub fences_color: Option<u8>,
    pub wall_daily: bool,
    pub wall_cat: u8,
    pub wall_day: String,
    pub update_repo: String,
    pub auto_update: bool,
    pub lang: u8,
    pub alt_tab: bool,
    pub win_v: bool,
    pub dock_wheel: bool,
    pub dock_follow: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            start_top_center: true,
            pos: None,
            auto_collapse: true,
            hover_mode: 0,
            hover_delay: 150,
            collapse_delay: 150,
            wheel_volume: true,
            show_seconds: false,
            pill_scores: true,
            teams: vec!["Galatasaray".into(), "Fenerbahçe".into(), "Beşiktaş".into(), "Trabzonspor".into()],
            goal_alerts: true,
            health_on: false,
            capture_delay: false,
            pill_temps: true,
            pill_lyrics: false,
            hide_fullscreen: true,
            fs_alerts: true,
            start_with_windows: false,
            gpu_temp: true,
            music_bars: true,
            sounds: true,
            game_quiet: true,
            weather_alerts: true,
            auto_hide: false,
            auto_hide_delay: 3,
            anim_speed: 0,
            theme: 0,
            accent: None,
            opacity: 95,
            ui_scale: 100,
            pill_scale: 100,
            temp_f: false,
            weather_place: None,
            gemini_key: String::new(),
            translate_from: "tr".into(),
            translate_to: "en".into(),
            tabs_hidden: Vec::new(),
            tabs_order: Vec::new(),
            tab: "medya".into(),
            settings_sub: 0,
            ai_mode: 0,
            notch: true,
            art_colors: true,
            wall_accent: false,
            wall_color: None,
            charge_anim: true,
            osd: true,
            key_notices: true,
            privacy_dots: true,
            show_jobs: true,
            hide_apps: Vec::new(),
            follow_mouse: false,
            pos_locked: false,
            hide_in_capture: false,
            hide_key: None,
            rec_audio: true,
            ics_url: String::new(),
            media_mode: 0,
            web_service: String::new(),
            clip_secret_keep: true,
            idle_mode: 0,
            shrink_maximized: true,
            space_preview: true,
            win_notifs: true,
            shelf_move: false,
            dock_on: false,
            dock_pins: Vec::new(),
            dock_pos: 0,
            dock_float: true,
            dock_autohide: 1,
            dock_hide_taskbar: true,
            dock_clock: true,
            dock_opacity: 30,
            osd_color: 0,
            dock_size: 78,
            taskbar_saved: None,
            fences_on: false,
            fences_hide_icons: true,
            fences_opacity: 55,
            fences_color: None,
            wall_daily: false,
            wall_cat: 1,
            wall_day: String::new(),
            update_repo: "aso6060/ada".into(),
            auto_update: true,
            lang: 0,
            alt_tab: true,
            win_v: true,
            dock_wheel: true,
            dock_follow: false,
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let p = base.join("Ada");
    let _ = std::fs::create_dir_all(&p);
    p
}

/// Okunamayan ve kopyası da alınamayan dosyalar; üzerlerine yazmadan önce kenara çekilir.
static UNREAD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn aside(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".bozuk");
    PathBuf::from(s)
}

/// Bozuk dosyada sağlam kalanı alır: listenin okunabilen öğelerini, ayarların okunabilen alanlarını.
fn salvage<T: for<'de> Deserialize<'de> + Default>(s: &str) -> T {
    use serde_json::Value;
    // Metin üzerinden okunur; `from_value` her tür için ikinci bir okuyucu üretip dosyayı 200 KB büyütüyordu.
    let read = |v: Value| serde_json::from_str::<T>(&v.to_string());
    let fits = |v: Value| read(v).is_ok();
    let v = match serde_json::from_str::<Value>(s) {
        Ok(Value::Array(a)) => Value::Array(a.into_iter().filter(|x| fits(Value::Array(vec![x.clone()]))).collect()),
        Ok(Value::Object(m)) => Value::Object(m.into_iter().filter(|(k, x)| fits(Value::Object([(k.clone(), x.clone())].into_iter().collect()))).collect()),
        _ => return T::default(),
    };
    read(v).unwrap_or_default()
}

fn load_from<T: for<'de> Deserialize<'de> + Default>(p: &Path) -> T {
    let mut tries = 0;
    let raw = loop {
        match std::fs::read(p) {
            Ok(b) => break b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
            // Virüs tarayıcısı ya da yedekleme dosyayı bir an tutmuş olabilir.
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            Err(_) => {
                UNREAD.lock().unwrap().push(p.to_path_buf());
                return T::default();
            }
        }
    };
    let s = String::from_utf8_lossy(&raw);
    let s = s.trim_start_matches('\u{FEFF}');
    match serde_json::from_str(s) {
        Ok(v) => v,
        Err(_) => {
            // Bir sonraki kayıt bu dosyanın üstüne yazacak; önce aslı saklanır.
            if std::fs::copy(p, aside(p)).is_err() {
                UNREAD.lock().unwrap().push(p.to_path_buf());
            }
            salvage(s)
        }
    }
}

/// Önce yan dosyaya, diske indiğinden emin olarak yazar; elektrik kesilse bile eskisi ya da yenisi tam kalır.
fn save_to(p: &Path, s: &str) -> std::io::Result<()> {
    use std::io::Write;
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(s.as_bytes())?;
    f.sync_all()?;
    drop(f);
    UNREAD.lock().unwrap().retain(|u| u != p || std::fs::rename(p, aside(p)).is_err());
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, p) {
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

pub fn load_json<T: for<'de> Deserialize<'de> + Default>(name: &str) -> T {
    load_from(&data_dir().join(name))
}

pub fn save_json<T: Serialize>(name: &str, v: &T) {
    if let Ok(s) = serde_json::to_string(v) {
        let _ = save_to(&data_dir().join(name), &s);
    }
}

impl Config {
    pub fn load() -> Self {
        let mut c: Self = load_json("config.json");
        if c.update_repo.trim().is_empty() {
            c.update_repo = "aso6060/ada".into();
        }
        c
    }

    pub fn save(&self) {
        save_json("config.json", self);
    }

    pub fn th(&self) -> Th {
        let mut t = THEMES[(self.theme as usize).min(THEMES.len() - 1)];
        let wc = if self.wall_accent { self.wall_color } else { None };
        let wall = wc.map(|c| crate::extras::vivid(c, t.dark));
        let accent = self.accent.map(|i| SWATCHES[(i as usize) % SWATCHES.len()]).or(wall).unwrap_or(t.accent);
        let mut glass = if t.dark { [0.10, 0.10, 0.12] } else { [0.96, 0.96, 0.97] };
        let mut ink = if t.dark { [1.0; 3] } else { [0.08; 3] };
        if let Some(c) = wc {
            if t.dark {
                t.bg = (tone(c, 0.15), tone(c, 0.22));
                t.pill = (tone(c, 0.05), tone(c, 0.08));
                t.muted = mix(t.text, tone(c, 0.9), 0.45);
                glass = tone(c, 0.13);
                ink = mix([1.0; 3], tone(c, 1.0), 0.22);
            } else {
                t.bg = (mix([1.0; 3], tone(c, 1.0), 0.06), mix([1.0; 3], tone(c, 1.0), 0.13));
                t.pill = (mix([1.0; 3], tone(c, 1.0), 0.04), mix([1.0; 3], tone(c, 1.0), 0.09));
                glass = mix([0.97; 3], tone(c, 1.0), 0.12);
            }
        }
        Th { t, accent, alpha: (self.opacity as f32 / 100.0).clamp(0.5, 1.0), glass, ink }
    }

    pub fn stiffness(&self) -> f32 {
        match self.anim_speed {
            0 => 170.0,
            2 => 560.0,
            _ => 330.0,
        }
    }

    pub fn fmt_temp(&self, c: f32) -> String {
        if self.temp_f {
            format!("{:.0}°F", c * 9.0 / 5.0 + 32.0)
        } else {
            format!("{:.0}°", c)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ada-kayit-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn bozuk_dosya_saklanir_saglam_kisim_kurtulur() {
        let d = dir("bozuk");
        let p = d.join("ayar.json");
        // Bir alanın türü yanlış: yalnız o alan varsayılana döner.
        std::fs::write(&p, "\u{FEFF}{\"hover_delay\":777,\"auto_collapse\":\"evet\"}").unwrap();
        let c: Config = load_from(&p);
        assert_eq!(c.hover_delay, 777);
        assert_eq!(c.auto_collapse, Config::default().auto_collapse);
        save_to(&p, "{}").unwrap();
        assert!(std::fs::read_to_string(aside(&p)).unwrap().contains("777"));

        let l = d.join("liste.json");
        std::fs::write(&l, "[1,2,\"üç\",4]").unwrap();
        assert_eq!(load_from::<Vec<i64>>(&l), [1, 2, 4]);

        // Elektrik kesintisinin bıraktığı sıfırlarla dolu dosya.
        std::fs::write(&l, [0u8; 64]).unwrap();
        assert!(load_from::<Vec<i64>>(&l).is_empty());
        assert_eq!(std::fs::read(aside(&l)).unwrap().len(), 64);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn kilitli_dosyanin_ustune_yazilmaz() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = dir("kilit");
        let p = d.join("n.json");
        std::fs::write(&p, "[7]").unwrap();
        let hold = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(load_from::<Vec<i64>>(&p).is_empty());
        drop(hold);
        save_to(&p, "[8]").unwrap();
        assert_eq!(std::fs::read_to_string(aside(&p)).unwrap(), "[7]");
        assert_eq!(load_from::<Vec<i64>>(&p), [8]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn kayit_ana_donguyu_bekletmez() {
        let d = dir("hiz");
        let t = std::time::Instant::now();
        for i in 0..20 {
            save_to(&d.join("h.json"), &i.to_string().repeat(4000)).unwrap();
        }
        println!("kayit basina {:?}", t.elapsed() / 20);
        assert!(t.elapsed().as_millis() < 20 * 100);
        std::fs::remove_dir_all(d).unwrap();
    }
}
