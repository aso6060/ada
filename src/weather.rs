use crate::{notify, Shared};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct Hour {
    pub label: String,
    pub temp: f32,
    pub feels: f32,
    pub humidity: f32,
    pub wind: f32,
    pub code: i32,
    pub day: bool,
    pub pop: f32,
    pub day_idx: u8,
}

#[derive(Clone, Default)]
pub struct Day {
    pub label: String,
    pub code: i32,
    pub max: f32,
    pub min: f32,
    pub pop: f32,
    pub wind: f32,
    pub uv: f32,
    pub rain: f32,
    pub sunrise: String,
    pub sunset: String,
}

#[derive(Clone, Default)]
pub struct Weather {
    pub loaded: bool,
    pub error: bool,
    pub place: String,
    pub temp: f32,
    pub feels: f32,
    pub humidity: f32,
    pub wind: f32,
    pub pressure: f32,
    pub code: i32,
    pub day: bool,
    pub hours: Vec<Hour>,
    pub all_hours: Vec<Hour>,
    pub days: Vec<Day>,
    pub alerts: Vec<(String, String)>,
    pub stamp: Option<Instant>,
}

pub fn describe(code: i32, day: bool) -> (&'static str, &'static str) {
    match code {
        0 => (if day { "☀️" } else { "🌙" }, "Açık"),
        1 => (if day { "🌤️" } else { "🌙" }, "Az bulutlu"),
        2 => ("⛅", "Parçalı bulutlu"),
        3 => ("☁️", "Kapalı"),
        45 | 48 => ("🌫️", "Sisli"),
        51 | 53 | 55 | 56 | 57 => ("🌦️", "Çisenti"),
        61 => ("🌧️", "Hafif yağmur"),
        63 => ("🌧️", "Yağmur"),
        65 => ("🌧️", "Kuvvetli yağmur"),
        66 | 67 => ("🌧️", "Dondurucu yağmur"),
        71 => ("🌨️", "Hafif kar"),
        73 => ("🌨️", "Kar"),
        75 | 77 => ("❄️", "Yoğun kar"),
        80 | 81 => ("🌦️", "Sağanak"),
        82 => ("⛈️", "Şiddetli sağanak"),
        85 | 86 => ("🌨️", "Kar sağanağı"),
        95 => ("⛈️", "Gök gürültülü fırtına"),
        96 | 99 => ("⛈️", "Dolu ile fırtına"),
        _ => ("☁️", "Bulutlu"),
    }
}

const GUN: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];

fn get(url: &str) -> Option<Value> {
    crate::net::get(url).set("User-Agent", "Ada/1.0 (masaustu)").timeout(Duration::from_secs(10)).call().ok()?.into_json().ok()
}

pub fn geocode(name: &str) -> Option<(String, f64, f64)> {
    let r = crate::net::get("https://geocoding-api.open-meteo.com/v1/search")
        .query("name", name)
        .query("count", "1")
        .query("language", "tr")
        .timeout(Duration::from_secs(10))
        .call()
        .ok()?
        .into_json::<Value>()
        .ok()?;
    let g = r.get("results")?.get(0)?;
    let label = match g.get("admin1").and_then(|v| v.as_str()) {
        Some(a) if a != g["name"].as_str().unwrap_or("") => format!("{}, {}", g["name"].as_str()?, a),
        _ => g["name"].as_str()?.to_string(),
    };
    Some((label, g["latitude"].as_f64()?, g["longitude"].as_f64()?))
}

fn ip_location() -> Option<(String, f64, f64)> {
    let d = get("https://ipwho.is/")?;
    if d.get("success").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    Some((d["city"].as_str().unwrap_or("Konumum").to_string(), d["latitude"].as_f64()?, d["longitude"].as_f64()?))
}

fn forecast(lat: f64, lon: f64) -> Option<Value> {
    crate::net::get("https://api.open-meteo.com/v1/forecast")
        .query("latitude", &lat.to_string())
        .query("longitude", &lon.to_string())
        .query("timezone", "auto")
        .query("forecast_days", "7")
        .query("current", "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day,surface_pressure")
        .query("hourly", "temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day,precipitation_probability,wind_gusts_10m")
        .query("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,wind_speed_10m_max,uv_index_max,precipitation_sum,sunrise,sunset")
        .timeout(Duration::from_secs(12))
        .call()
        .ok()?
        .into_json()
        .ok()
}

fn parse(place: &str, d: &Value) -> Option<Weather> {
    let c = d.get("current")?;
    let f = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
    let mut w = Weather {
        loaded: true,
        error: false,
        place: place.to_string(),
        temp: f(&c["temperature_2m"]),
        feels: f(&c["apparent_temperature"]),
        humidity: f(&c["relative_humidity_2m"]),
        wind: f(&c["wind_speed_10m"]),
        pressure: f(&c["surface_pressure"]),
        code: c["weather_code"].as_i64().unwrap_or(3) as i32,
        day: c["is_day"].as_i64().unwrap_or(1) == 1,
        stamp: Some(Instant::now()),
        ..Default::default()
    };
    let cur_time = c["time"].as_str().unwrap_or("");
    let h = &d["hourly"];
    let times = h["time"].as_array()?;
    let start = times.iter().position(|t| t.as_str().unwrap_or("") >= &cur_time[..cur_time.len().min(13)]).unwrap_or(0);
    let mk_hour = |i: usize, is_now: bool| -> Hour {
        let t = times[i].as_str().unwrap_or("");
        Hour {
            label: if is_now { "Şimdi".into() } else { t.get(11..13).unwrap_or("").to_string() },
            temp: f(&h["temperature_2m"][i]),
            feels: f(&h["apparent_temperature"][i]),
            humidity: f(&h["relative_humidity_2m"][i]),
            wind: f(&h["wind_speed_10m"][i]),
            code: h["weather_code"][i].as_i64().unwrap_or(3) as i32,
            day: h["is_day"][i].as_i64().unwrap_or(1) == 1,
            pop: f(&h["precipitation_probability"][i]),
            day_idx: (i / 24) as u8,
        }
    };
    for i in start..(start + 24).min(times.len()) {
        w.hours.push(mk_hour(i, i == start));
    }
    for i in (0..times.len()).step_by(3) {
        w.all_hours.push(mk_hour(i, false));
    }
    for i in start..(start + 6).min(times.len()) {
        let code = h["weather_code"][i].as_i64().unwrap_or(0) as i32;
        let pop = f(&h["precipitation_probability"][i]);
        let gust = f(&h["wind_gusts_10m"][i]);
        let hh = times[i].as_str().unwrap_or("").get(11..16).unwrap_or("").to_string();
        if (95..=99).contains(&code) {
            w.alerts.push(("storm".into(), format!("{hh} civarı gök gürültülü fırtına bekleniyor")));
        } else if [71, 73, 75, 77, 85, 86].contains(&code) && pop >= 50.0 {
            w.alerts.push(("snow".into(), format!("{hh} civarı kar bekleniyor (%{pop:.0})")));
        } else if code >= 51 && pop >= 60.0 {
            w.alerts.push(("rain".into(), format!("{hh} civarı yağmur bekleniyor (%{pop:.0})")));
        }
        if gust >= 60.0 {
            w.alerts.push(("wind".into(), format!("Kuvvetli rüzgâr: {gust:.0} km/s'ye varan hamleler")));
        }
    }
    let dd = &d["daily"];
    if let Some(days) = dd["time"].as_array() {
        for (i, t) in days.iter().enumerate() {
            let label = if i == 0 {
                "Bugün".to_string()
            } else {
                chrono::NaiveDate::parse_from_str(t.as_str().unwrap_or(""), "%Y-%m-%d")
                    .map(|d| GUN[chrono::Datelike::weekday(&d).num_days_from_monday() as usize].to_string())
                    .unwrap_or_default()
            };
            let hhmm = |v: &Value| v.as_str().and_then(|s| s.get(11..16)).unwrap_or("").to_string();
            w.days.push(Day {
                label,
                code: dd["weather_code"][i].as_i64().unwrap_or(3) as i32,
                max: f(&dd["temperature_2m_max"][i]),
                min: f(&dd["temperature_2m_min"][i]),
                pop: f(&dd["precipitation_probability_max"][i]),
                wind: f(&dd["wind_speed_10m_max"][i]),
                uv: f(&dd["uv_index_max"][i]),
                rain: f(&dd["precipitation_sum"][i]),
                sunrise: hhmm(&dd["sunrise"][i]),
                sunset: hhmm(&dd["sunset"][i]),
            });
        }
    }
    Some(w)
}

pub fn run(shared: Arc<Shared>) {
    let mut last = Instant::now() - Duration::from_secs(3600);
    loop {
        let force = shared.weather_refresh.swap(false, Ordering::AcqRel);
        if force || last.elapsed() > Duration::from_secs(15 * 60) {
            last = Instant::now();
            let place = shared.cfg.lock().unwrap().weather_place.clone();
            let loc = place.or_else(ip_location);
            let res = loc.and_then(|(name, lat, lon)| forecast(lat, lon).and_then(|d| parse(&name, &d)));
            {
                let mut w = shared.weather.lock().unwrap();
                match res {
                    Some(n) => *w = n,
                    None => {
                        w.error = true;
                        w.loaded = true;
                        last = Instant::now() - Duration::from_secs(13 * 60);
                    }
                }
            }
            notify();
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}
