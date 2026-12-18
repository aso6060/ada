use crate::{notify, Shared};
use chrono::{DateTime, Duration as CDur, Local, Utc};
use serde_json::Value;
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

fn team_name(display: &str, abbr: &str) -> (String, String, bool) {
    let l = display.to_lowercase().replace('ş', "s").replace('ç', "c");
    for (k, name, short) in BIG4 {
        if l.contains(k) {
            return (name.to_string(), short.to_string(), true);
        }
    }
    let fixes = [
        ("Goztepe", "Göztepe"),
        ("Kasimpasa", "Kasımpaşa"),
        ("Basaksehir", "Başakşehir"),
        ("Istanbul Basaksehir", "Başakşehir"),
        ("Istanbul BB", "Başakşehir"),
        ("Rizespor", "Rizespor"),
        ("Caykur Rizespor", "Ç. Rizespor"),
        ("Eyupspor", "Eyüpspor"),
        ("Fatih Karagumruk", "Karagümrük"),
        ("Genclerbirligi", "Gençlerbirliği"),
        ("Kocaelispor", "Kocaelispor"),
        ("Gaziantep FK", "Gaziantep FK"),
        ("Antalyaspor", "Antalyaspor"),
        ("Konyaspor", "Konyaspor"),
        ("Kayserispor", "Kayserispor"),
        ("Alanyaspor", "Alanyaspor"),
        ("Samsunspor", "Samsunspor"),
        ("Amed SFK", "Amed SFK"),
    ];
    let mut name = display.to_string();
    let mut turkish = false;
    for (a, b) in fixes {
        if display == a {
            name = b.to_string();
            turkish = true;
        }
    }
    (name, abbr.to_string(), turkish)
}

fn fetch(agent: &ureq::Agent, league: &str, lname: &'static str, day: chrono::NaiveDate) -> Option<Vec<Match>> {
    let url = format!("https://site.api.espn.com/apis/site/v2/sports/soccer/{league}/scoreboard?dates={}", day.format("%Y%m%d"));
    let domestic = league == "tur.1";
    let v: Value = agent.get(&url).call().ok()?.into_json().ok()?;
    let mut out = Vec::new();
    for e in v["events"].as_array()? {
        let comp = &e["competitions"][0];
        let cs = comp["competitors"].as_array()?;
        let (mut h, mut a) = (None, None);
        for c in cs {
            if c["homeAway"] == "home" {
                h = Some(c)
            } else {
                a = Some(c)
            }
        }
        let (Some(h), Some(a)) = (h, a) else { continue };
        let (hn, hsn, hp) = team_name(
            h["team"]["shortDisplayName"].as_str().unwrap_or(""),
            h["team"]["abbreviation"].as_str().unwrap_or(""),
        );
        let (an, asn, ap) = team_name(
            a["team"]["shortDisplayName"].as_str().unwrap_or(""),
            a["team"]["abbreviation"].as_str().unwrap_or(""),
        );
        if !domestic && !(hp || ap) {
            continue;
        }
        let st = &e["status"];
        let state = match st["type"]["state"].as_str().unwrap_or("") {
            "in" => State::Live,
            "post" => State::Post,
            _ => State::Pre,
        };
        let detail = st["type"]["shortDetail"].as_str().unwrap_or("").to_string();
        let detail = match detail.as_str() {
            "FT" => "MS".to_string(),
            "HT" => "İY".to_string(),
            "Postponed" => "Ertelendi".to_string(),
            "AET" => "UZ".to_string(),
            _ => detail,
        };
        let start = e["date"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(&s.replace("Z", ":00Z")).ok().or_else(|| DateTime::parse_from_rfc3339(s).ok()))
            .map(|d| d.with_timezone(&Utc).with_timezone(&Local))
            .unwrap_or_else(Local::now);
        out.push(Match {
            id: e["id"].as_str().unwrap_or("").to_string(),
            home: hn,
            away: an,
            home_short: hsn,
            away_short: asn,
            hs: h["score"].as_str().unwrap_or("0").to_string(),
            as_: a["score"].as_str().unwrap_or("0").to_string(),
            state,
            clock: st["displayClock"].as_str().unwrap_or("").to_string(),
            detail,
            start,
            league: lname,
        });
    }
    Some(out)
}

pub fn run(shared: Arc<Shared>) {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .user_agent("Ada/0.2")
        .build();
    let mut cache: Vec<((&'static str, chrono::NaiveDate), Vec<Match>)> = Vec::new();
    let mut last_full: Option<std::time::Instant> = None;
    loop {
        let today = Local::now().date_naive();
        let full = last_full.is_none_or(|t| t.elapsed() >= Duration::from_secs(300));
        let days: Vec<chrono::NaiveDate> = if full { (-1..=6).map(|d| today + CDur::days(d)).collect() } else { vec![today] };
        let mut ok = true;
        for (code, name) in LEAGUES {
            for d in &days {
                match fetch(&agent, code, name, *d) {
                    Some(ms) => {
                        cache.retain(|(k, _)| *k != (code, *d));
                        cache.push(((code, *d), ms));
                    }
                    None => ok = false,
                }
            }
        }
        if full {
            last_full = Some(std::time::Instant::now());
        }
        cache.retain(|((_, d), _)| *d >= today - CDur::days(1) && *d <= today + CDur::days(6));
        let mut all: Vec<Match> = cache.iter().flat_map(|(_, m)| m.clone()).collect();
        all.sort_by(|a, b| {
            let ka = (a.state != State::Live, a.state == State::Post, a.start);
            let kb = (b.state != State::Live, b.state == State::Post, b.start);
            ka.cmp(&kb)
        });
        all.dedup_by(|a, b| a.id == b.id);
        {
            let mut s = shared.scores.lock().unwrap();
            s.matches = all;
            s.error = !ok && s.matches.is_empty();
            s.loaded = true;
        }
        notify();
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
