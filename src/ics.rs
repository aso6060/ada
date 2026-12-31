use crate::{notify, Shared};
use chrono::{Datelike, Duration as CDur, Local, NaiveDate, NaiveDateTime, TimeZone};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct CalEvent {
    pub uid: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    pub title: String,
    pub place: String,
    pub link: Option<String>,
}

#[derive(Default, Clone)]
pub struct Calendar {
    pub events: Vec<CalEvent>,
    pub error: Option<String>,
    pub loaded: bool,
}

fn parse_dt(v: &str, params: &str) -> Option<(NaiveDateTime, bool)> {
    let v = v.trim();
    if v.len() == 8 || params.contains("VALUE=DATE") && !v.contains('T') {
        let d = NaiveDate::parse_from_str(&v[..8], "%Y%m%d").ok()?;
        return Some((d.and_hms_opt(0, 0, 0)?, true));
    }
    let utc = v.ends_with('Z');
    let dt = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    if utc {
        let local = chrono::Utc.from_utc_datetime(&dt).with_timezone(&Local);
        Some((local.naive_local(), false))
    } else {
        Some((dt, false))
    }
}

fn find_link(s: &str) -> Option<String> {
    for host in ["meet.google.com", "teams.microsoft.com", "teams.live.com", "zoom.us", "webex.com", "whereby.com"] {
        if let Some(i) = s.find(host) {
            let start = s[..i].rfind("https://").unwrap_or(i);
            let link: String = s[start..].chars().take_while(|c| !c.is_whitespace() && !"<>\"\\,".contains(*c)).collect();
            let link = if link.starts_with("http") { link } else { format!("https://{link}") };
            return Some(link);
        }
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\")
}

pub fn parse(text: &str, from: NaiveDate, to: NaiveDate) -> Vec<CalEvent> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(&raw[1..]);
        } else {
            lines.push(raw.to_string());
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<Vec<(String, String, String)>> = None;
    for l in lines {
        if l == "BEGIN:VEVENT" {
            cur = Some(Vec::new());
            continue;
        }
        if l == "END:VEVENT" {
            if let Some(props) = cur.take() {
                expand(&props, from, to, &mut out);
            }
            continue;
        }
        if let Some(p) = cur.as_mut() {
            if let Some((k, v)) = l.split_once(':') {
                let (name, params) = k.split_once(';').unwrap_or((k, ""));
                p.push((name.to_uppercase(), params.to_uppercase(), v.to_string()));
            }
        }
    }
    out.sort_by_key(|e| e.start);
    out
}

fn expand(props: &[(String, String, String)], from: NaiveDate, to: NaiveDate, out: &mut Vec<CalEvent>) {
    let get = |n: &str| props.iter().find(|p| p.0 == n);
    let Some((start, all_day)) = get("DTSTART").and_then(|p| parse_dt(&p.2, &p.1)) else { return };
    let end = get("DTEND").and_then(|p| parse_dt(&p.2, &p.1)).map(|x| x.0).unwrap_or(start + CDur::hours(1));
    if get("STATUS").map(|p| p.2.eq_ignore_ascii_case("CANCELLED")).unwrap_or(false) {
        return;
    }
    let title = unescape(&get("SUMMARY").map(|p| p.2.clone()).unwrap_or_else(|| "Etkinlik".into()));
    let place = unescape(&get("LOCATION").map(|p| p.2.clone()).unwrap_or_default());
    let desc = get("DESCRIPTION").map(|p| p.2.clone()).unwrap_or_default();
    let url = get("URL").map(|p| p.2.clone()).unwrap_or_default();
    let link = find_link(&place).or_else(|| find_link(&desc)).or_else(|| find_link(&url));
    let uid = get("UID").map(|p| p.2.clone()).unwrap_or_else(|| title.clone());
    let dur = end - start;
    let make = |s: NaiveDateTime| CalEvent { uid: format!("{uid}@{s}"), start: s, end: s + dur, all_day, title: title.clone(), place: place.clone(), link: link.clone() };
    let in_range = |s: NaiveDateTime| s.date() <= to && (s + dur).date() >= from;
    if let Some(rr) = get("RRULE").map(|p| p.2.to_uppercase()) {
        let part = |k: &str| rr.split(';').find_map(|x| x.strip_prefix(&format!("{k}=")).map(|s| s.to_string()));
        let freq = part("FREQ").unwrap_or_default();
        let interval: i64 = part("INTERVAL").and_then(|x| x.parse().ok()).unwrap_or(1).max(1);
        let count: Option<usize> = part("COUNT").and_then(|x| x.parse().ok());
        let until = part("UNTIL").and_then(|x| parse_dt(&x, "")).map(|x| x.0);
        let byday: Vec<u32> = part("BYDAY")
            .map(|s| {
                s.split(',')
                    .filter_map(|d| match d.trim_start_matches(|c: char| c == '-' || c == '+' || c.is_ascii_digit()) {
                        "MO" => Some(0),
                        "TU" => Some(1),
                        "WE" => Some(2),
                        "TH" => Some(3),
                        "FR" => Some(4),
                        "SA" => Some(5),
                        "SU" => Some(6),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let exdates: Vec<NaiveDate> = props.iter().filter(|p| p.0 == "EXDATE").flat_map(|p| p.2.split(',').filter_map(|v| parse_dt(v, &p.1)).map(|x| x.0.date()).collect::<Vec<_>>()).collect();
        let mut n = 0usize;
        let mut s = start;
        let mut guard = 0;
        while s.date() <= to && guard < 3000 {
            guard += 1;
            if until.map(|u| s > u).unwrap_or(false) || count.map(|c| n >= c).unwrap_or(false) {
                break;
            }
            let occ: Vec<NaiveDateTime> = if freq == "WEEKLY" && !byday.is_empty() {
                let monday = s.date() - CDur::days(s.weekday().num_days_from_monday() as i64);
                byday.iter().map(|d| (monday + CDur::days(*d as i64)).and_time(start.time())).filter(|x| *x >= start).collect()
            } else {
                vec![s]
            };
            for o in occ {
                if until.map(|u| o > u).unwrap_or(false) || count.map(|c| n >= c).unwrap_or(false) {
                    break;
                }
                n += 1;
                if in_range(o) && !exdates.contains(&o.date()) {
                    out.push(make(o));
                }
            }
            s = match freq.as_str() {
                "DAILY" => s + CDur::days(interval),
                "WEEKLY" => s + CDur::weeks(interval),
                "MONTHLY" => s.checked_add_months(chrono::Months::new(interval as u32)).unwrap_or(s + CDur::days(31)),
                "YEARLY" => s.checked_add_months(chrono::Months::new(12 * interval as u32)).unwrap_or(s + CDur::days(366)),
                _ => break,
            };
        }
    } else if in_range(start) {
        out.push(make(start));
    }
}

pub fn run(shared: Arc<Shared>) {
    loop {
        let url = shared.cfg.lock().unwrap().ics_url.trim().to_string();
        if !url.is_empty() {
            let url = if let Some(r) = url.strip_prefix("webcal://") { format!("https://{r}") } else { url };
            let today = Local::now().date_naive();
            let res = crate::net::get(&url).timeout(Duration::from_secs(20)).call().map_err(|e| e.to_string()).and_then(|r| r.into_string().map_err(|e| e.to_string()));
            let mut c = shared.calendar.lock().unwrap();
            match res {
                Ok(t) if t.contains("BEGIN:VCALENDAR") => {
                    c.events = parse(&t, today - CDur::days(1), today + CDur::days(45));
                    c.error = None;
                }
                Ok(_) => c.error = Some("Bağlantı bir takvim (ICS) değil".into()),
                Err(e) => c.error = Some(format!("Takvim alınamadı: {e}")),
            }
            c.loaded = true;
            drop(c);
            notify();
        } else {
            *shared.calendar.lock().unwrap() = Calendar::default();
        }
        for _ in 0..900 {
            std::thread::sleep(Duration::from_secs(1));
            if shared.cal_refresh.swap(false, Ordering::AcqRel) {
                break;
            }
        }
    }
}
