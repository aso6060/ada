use crate::{notify, Shared};
use chrono::{DateTime, Duration as CDur, Local, Utc};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Copy)]
pub enum State {
    Live,
    Pre,
    Post,
}

#[derive(Clone)]
pub struct Match {
    pub id: String,
    pub home: String,
    pub away: String,
    pub home_id: String,
    pub away_id: String,
    pub home_short: String,
    pub away_short: String,
    pub hs: String,
    pub as_: String,
    pub state: State,
    pub clock: String,
    pub detail: String,
    pub start: DateTime<Local>,
    pub league: &'static str,
}

impl Match {
    pub fn is_mine(&self, teams: &[String]) -> bool {
        teams.iter().any(|t| *t == self.home || *t == self.away)
    }
}

#[derive(Clone, Default)]
pub struct Scores {
    pub matches: Vec<Match>,
    pub team_ids: HashMap<String, String>,
    pub error: bool,
    pub loaded: bool,
}

pub const LEAGUES: [(&str, &str); 4] = [
    ("tur.1", "Süper Lig"),
    ("uefa.champions", "Şampiyonlar Ligi"),
    ("uefa.europa", "Avrupa Ligi"),
    ("uefa.europa.conf", "Konferans Ligi"),
];

pub const BIG4: [(&str, &str, &str); 4] = [
    ("galatasaray", "Galatasaray", "GS"),
    ("fenerbah", "Fenerbahçe", "FB"),
    ("besiktas", "Beşiktaş", "BJK"),
    ("trabzon", "Trabzonspor", "TS"),
];

const BIG4_IDS: [(&str, &str); 4] = [
    ("Galatasaray", "432"),
    ("Fenerbahçe", "436"),
    ("Beşiktaş", "1895"),
    ("Trabzonspor", "997"),
];

pub fn team_logo_path(id: &str) -> PathBuf {
    crate::config::data_dir().join("logolar").join(format!("team_{id}.png"))
}

pub fn known_team_id(name: &str) -> Option<&'static str> {
    BIG4_IDS.iter().find(|(n, _)| *n == name).map(|(_, id)| *id)
}

fn league_label(slug: &str) -> Option<&'static str> {
    match slug {
        "tur.1" => Some("Süper Lig"),
        "uefa.champions" | "uefa.champions_qual" => Some("Şampiyonlar Ligi"),
        "uefa.europa" | "uefa.europa_qual" => Some("Avrupa Ligi"),
        "uefa.europa.conf" | "uefa.europa.conf_qual" => Some("Konferans Ligi"),
        "tur.cup" => Some("Türkiye Kupası"),
        "tur.super_cup" => Some("Süper Kupa"),
        _ => None,
    }
}

fn norm_tr(s: &str) -> String {
    s.to_lowercase()
        .replace('ş', "s")
        .replace('ç', "c")
        .replace('ğ', "g")
        .replace('ı', "i")
        .replace('İ', "i")
        .replace('ö', "o")
        .replace('ü', "u")
}

fn team_name(display: &str, abbr: &str) -> (String, String, bool) {
    let l = norm_tr(display);
    for (k, name, short) in BIG4 {
        if l.contains(k) {
            return (name.to_string(), short.to_string(), true);
        }
    }
    let fixes = [
        ("goztepe", "Göztepe"),
        ("kasimpasa", "Kasımpaşa"),
        ("basaksehir", "Başakşehir"),
        ("istanbul bb", "Başakşehir"),
        ("rizespor", "Ç. Rizespor"),
        ("eyupspor", "Eyüpspor"),
        ("karagumruk", "Karagümrük"),
        ("genclerbirli", "Gençlerbirliği"),
        ("kocaelispor", "Kocaelispor"),
        ("gaziantep", "Gaziantep FK"),
        ("antalyaspor", "Antalyaspor"),
        ("konyaspor", "Konyaspor"),
        ("kayserispor", "Kayserispor"),
        ("alanyaspor", "Alanyaspor"),
        ("samsunspor", "Samsunspor"),
        ("amed", "Amed SFK"),
        ("erzurum", "Erzurumspor"),
        ("corum", "Çorum FK"),
        ("hatayspor", "Hatayspor"),
        ("sivasspor", "Sivasspor"),
        ("bodrum", "Bodrum FK"),
        ("adana demir", "Adana Demirspor"),
    ];
    for (k, b) in fixes {
        if l.contains(k) {
            return (b.to_string(), abbr.to_string(), true);
        }
    }
    (display.to_string(), abbr.to_string(), false)
}

fn parse_date(s: &str) -> DateTime<Local> {
    DateTime::parse_from_rfc3339(s)
        .or_else(|_| DateTime::parse_from_rfc3339(&s.replace('Z', ":00Z")))
        .map(|d| d.with_timezone(&Utc).with_timezone(&Local))
        .unwrap_or_else(|_| Local::now())
}

fn parse_event(e: &Value, league: &'static str, filter_turkish: bool) -> Option<Match> {
    let comp = &e["competitions"][0];
    let cs = comp["competitors"].as_array()?;
    let (mut h, mut a) = (None, None);
    for c in cs {
        if c["homeAway"] == "home" {
            h = Some(c);
        } else {
            a = Some(c);
        }
    }
    let (Some(h), Some(a)) = (h, a) else { return None };
    let ht = &h["team"];
    let at = &a["team"];
    let (hn, hsn, hp) = team_name(
        ht["shortDisplayName"].as_str().or_else(|| ht["displayName"].as_str()).unwrap_or(""),
        ht["abbreviation"].as_str().unwrap_or(""),
    );
    let (an, asn, ap) = team_name(
        at["shortDisplayName"].as_str().or_else(|| at["displayName"].as_str()).unwrap_or(""),
        at["abbreviation"].as_str().unwrap_or(""),
    );
    if filter_turkish && !(hp || ap) {
        return None;
    }
    let st = if comp["status"].is_object() { &comp["status"] } else { &e["status"] };
    let state = match st["type"]["state"].as_str().unwrap_or("") {
        "in" => State::Live,
        "post" => State::Post,
        _ => State::Pre,
    };
    let detail = match st["type"]["shortDetail"].as_str().unwrap_or("") {
        "FT" => "MS".to_string(),
        "HT" => "İY".to_string(),
        "Postponed" => "Ertelendi".to_string(),
        "AET" => "UZ".to_string(),
        s => s.to_string(),
    };
    let score_of = |c: &Value| {
        c["score"]
            .as_str()
            .or_else(|| c["score"]["displayValue"].as_str())
            .unwrap_or("0")
            .to_string()
    };
    Some(Match {
        id: e["id"].as_str().unwrap_or("").to_string(),
        home: hn,
        away: an,
        home_id: ht["id"].as_str().unwrap_or("").to_string(),
        away_id: at["id"].as_str().unwrap_or("").to_string(),
        home_short: hsn,
        away_short: asn,
        hs: score_of(h),
        as_: score_of(a),
        state,
        clock: st["displayClock"].as_str().unwrap_or("").to_string(),
        detail,
        start: e["date"].as_str().map(parse_date).unwrap_or_else(Local::now),
        league,
    })
}

fn fetch_scoreboard(agent: &ureq::Agent, league: &str, lname: &'static str, day: chrono::NaiveDate) -> Option<Vec<Match>> {
    let url = format!("https://site.api.espn.com/apis/site/v2/sports/soccer/{league}/scoreboard?dates={}", day.format("%Y%m%d"));
    let v: Value = agent.get(&url).call().ok()?.into_json().ok()?;
    let domestic = league == "tur.1";
    let mut out = Vec::new();
    for e in v["events"].as_array()? {
        if let Some(m) = parse_event(e, lname, !domestic) {
            out.push(m);
        }
    }
    Some(out)
}

fn fetch_team_schedule(agent: &ureq::Agent, team_id: &str) -> Option<Vec<Match>> {
    let url = format!("https://site.api.espn.com/apis/site/v2/sports/soccer/all/teams/{team_id}/schedule?fixture=true");
    let v: Value = agent.get(&url).call().ok()?.into_json().ok()?;
    let now = Local::now();
    let max_dt = now + CDur::days(60);
    let min_dt = now - CDur::days(2);
    let mut out = Vec::new();
    for e in v["events"].as_array()? {
        let slug = e["league"]["slug"].as_str().unwrap_or("");
        let Some(lname) = league_label(slug) else { continue };
        if let Some(m) = parse_event(e, lname, false) {
            if m.start >= min_dt && m.start <= max_dt {
                out.push(m);
            }
        }
    }
    Some(out)
}

fn fetch_superlig_teams(agent: &ureq::Agent) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = BIG4_IDS.iter().map(|(n, id)| ((*n).to_string(), (*id).to_string())).collect();
    let Ok(resp) = agent.get("https://site.api.espn.com/apis/site/v2/sports/soccer/tur.1/teams").call() else {
        return map;
    };
    let Ok(v) = resp.into_json::<Value>() else {
        return map;
    };
    if let Some(arr) = v["sports"][0]["leagues"][0]["teams"].as_array() {
        for item in arr {
            let t = &item["team"];
            let id = t["id"].as_str().unwrap_or("");
            let raw = t["shortDisplayName"].as_str().or_else(|| t["displayName"].as_str()).unwrap_or("");
            if !id.is_empty() && !raw.is_empty() {
                let (name, _, _) = team_name(raw, t["abbreviation"].as_str().unwrap_or(""));
                map.insert(name, id.to_string());
            }
        }
    }
    map
}

fn download_logos(agent: &ureq::Agent, ids: &[String]) -> bool {
    let dir = crate::config::data_dir().join("logolar");
    let _ = std::fs::create_dir_all(&dir);
    let mut got = false;
    let mut seen = HashSet::new();
    for id in ids {
        if id.is_empty() || !seen.insert(id.as_str()) {
            continue;
        }
        let p = team_logo_path(id);
        if p.exists() {
            continue;
        }
        let url = format!("https://a.espncdn.com/i/teamlogos/soccer/500/{id}.png");
        let Ok(resp) = agent.get(&url).call() else { continue };
        let mut buf = Vec::new();
        if std::io::Read::read_to_end(&mut resp.into_reader(), &mut buf).is_err() || buf.len() < 64 || &buf[1..4] != b"PNG" {
            continue;
        }
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, &p).is_ok() {
            got = true;
        }
    }
    got
}

pub fn run(shared: Arc<Shared>) {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .user_agent("Ada/0.2")
        .build();
    let mut team_ids = fetch_superlig_teams(&agent);
    let mut sb_cache: Vec<((&'static str, chrono::NaiveDate), Vec<Match>)> = Vec::new();
    let mut sched_cache: HashMap<String, Vec<Match>> = HashMap::new();
    let mut last_full: Option<std::time::Instant> = None;
    let mut last_teams: Vec<String> = Vec::new();
    loop {
        let today = Local::now().date_naive();
        let sel_teams = shared.cfg.lock().unwrap().teams.clone();
        let teams_changed = sel_teams != last_teams;
        let full = teams_changed || last_full.is_none_or(|t| t.elapsed() >= Duration::from_secs(300));
        if team_ids.len() <= 4 {
            team_ids = fetch_superlig_teams(&agent);
        }
        let days: Vec<chrono::NaiveDate> = if full { (-1..=5).map(|d| today + CDur::days(d)).collect() } else { vec![today] };
        let mut ok = true;
        for (code, name) in LEAGUES {
            for d in &days {
                match fetch_scoreboard(&agent, code, name, *d) {
                    Some(ms) => {
                        sb_cache.retain(|(k, _)| *k != (code, *d));
                        sb_cache.push(((code, *d), ms));
                    }
                    None => ok = false,
                }
            }
        }
        sb_cache.retain(|((_, d), _)| *d >= today - CDur::days(1) && *d <= today + CDur::days(6));
        if full {
            let mut target_ids: Vec<String> = sel_teams
                .iter()
                .filter_map(|name| team_ids.get(name).cloned().or_else(|| known_team_id(name).map(str::to_string)))
                .collect();
            if target_ids.is_empty() {
                target_ids = BIG4_IDS.iter().map(|(_, id)| (*id).to_string()).collect();
            }
            target_ids.sort();
            target_ids.dedup();
            sched_cache.retain(|k, _| target_ids.contains(k));
            for tid in &target_ids {
                if let Some(ms) = fetch_team_schedule(&agent, tid) {
                    sched_cache.insert(tid.clone(), ms);
                }
            }
            last_full = Some(std::time::Instant::now());
            last_teams = sel_teams;
        }
        let mut by_id: HashMap<String, Match> = HashMap::new();
        for ms in sched_cache.values() {
            for m in ms {
                if !m.id.is_empty() {
                    by_id.insert(m.id.clone(), m.clone());
                }
            }
        }
        for (_, ms) in &sb_cache {
            for m in ms {
                if !m.id.is_empty() {
                    by_id.insert(m.id.clone(), m.clone());
                }
            }
        }
        for m in by_id.values() {
            if !m.home_id.is_empty() {
                team_ids.entry(m.home.clone()).or_insert_with(|| m.home_id.clone());
            }
            if !m.away_id.is_empty() {
                team_ids.entry(m.away.clone()).or_insert_with(|| m.away_id.clone());
            }
        }
        let mut all: Vec<Match> = by_id.into_values().collect();
        all.sort_by(|a, b| {
            let ka = (a.state != State::Live, a.state == State::Post, a.start);
            let kb = (b.state != State::Live, b.state == State::Post, b.start);
            ka.cmp(&kb)
        });
        let mut logo_ids: Vec<String> = team_ids.values().cloned().collect();
        for m in &all {
            logo_ids.push(m.home_id.clone());
            logo_ids.push(m.away_id.clone());
        }
        {
            let mut s = shared.scores.lock().unwrap();
            s.matches = all;
            s.team_ids = team_ids.clone();
            s.error = !ok && s.matches.is_empty();
            s.loaded = true;
        }
        notify();
        if download_logos(&agent, &logo_ids) {
            notify();
        }
        let live = shared.scores.lock().unwrap().matches.iter().any(|m| m.state == State::Live);
        let wait = if live { 30 } else { 300 };
        for _ in 0..wait {
            std::thread::sleep(Duration::from_secs(1));
            if shared.scores_refresh.swap(false, std::sync::atomic::Ordering::AcqRel) {
                break;
            }
        }
    }
}
