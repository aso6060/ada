use crate::theme::{mix, tone, Th, SWATCHES, THEMES};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
            anim_speed: 1,
            theme: 0,
            accent: None,
            opacity: 96,
            ui_scale: 100,
            pill_scale: 100,
            temp_f: false,
            weather_place: None,
            gemini_key: String::new(),
            translate_to: "en".into(),
            tabs_hidden: Vec::new(),
            tabs_order: Vec::new(),
            tab: "medya".into(),
            settings_sub: 0,
            ai_mode: 0,
            notch: false,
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
            shrink_maximized: false,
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
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let p = base.join("Ada");
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn load_json<T: for<'de> Deserialize<'de> + Default>(name: &str) -> T {
    std::fs::read_to_string(data_dir().join(name))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_json<T: Serialize>(name: &str, v: &T) {
    let dir = data_dir();
    if let Ok(s) = serde_json::to_string(v) {
        let tmp = dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(name));
        }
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
