use crate::{notify, Shared};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Media::Control::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::*;

pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    Seek(f32),
}

#[derive(Clone, Default)]
pub struct MediaInfo {
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub stamp: Option<std::time::Instant>,
    pub art: Option<Arc<(u32, u32, Vec<u8>)>>,
    pub art_ver: u64,
    pub lyrics: Option<Arc<Lyrics>>,
    pub lyrics_key: String,
}

#[derive(Default)]
pub struct Lyrics {
    pub synced: Vec<(f64, String)>,
    pub plain: Vec<String>,
    pub instrumental: bool,
}

impl Lyrics {
    pub fn line_at(&self, t: f64) -> Option<usize> {
        if self.synced.is_empty() {
            return None;
        }
        let i = self.synced.partition_point(|(s, _)| *s <= t + 0.25);
        if i == 0 {
            None
        } else {
            Some(i - 1)
        }
    }
}

fn fetch_lyrics(title: &str, artist: &str, duration: f64) -> Option<Lyrics> {
    let mut req = crate::net::get("https://lrclib.net/api/get")
        .set("User-Agent", "Ada/1.0 (masaustu dinamik ada)")
        .query("track_name", title)
        .query("artist_name", artist)
        .timeout(Duration::from_secs(10));
    if duration > 0.0 {
        req = req.query("duration", &format!("{}", duration.round() as i64));
    }
    let v: serde_json::Value = match req.call() {
        Ok(r) => r.into_json().ok()?,
        Err(_) => {
            let arr: serde_json::Value = crate::net::get("https://lrclib.net/api/search")
                .set("User-Agent", "Ada/1.0 (masaustu dinamik ada)")
                .query("track_name", title)
                .query("artist_name", artist)
                .timeout(Duration::from_secs(10))
                .call()
                .ok()?
                .into_json()
                .ok()?;
            arr.get(0)?.clone()
        }
    };
    let mut l = Lyrics { instrumental: v["instrumental"].as_bool().unwrap_or(false), ..Default::default() };
    if let Some(sync) = v["syncedLyrics"].as_str() {
        for line in sync.lines() {
            let Some(rest) = line.strip_prefix('[') else { continue };
            let Some((ts, txt)) = rest.split_once(']') else { continue };
            let Some((m, s)) = ts.split_once(':') else { continue };
            let (Ok(m), Ok(s)) = (m.parse::<f64>(), s.parse::<f64>()) else { continue };
            l.synced.push((m * 60.0 + s, txt.trim().to_string()));
        }
    }
    if let Some(p) = v["plainLyrics"].as_str() {
        l.plain = p.lines().map(|s| s.to_string()).collect();
    }
    Some(l)
}

fn spawn_lyrics(shared: Arc<Shared>, key: String, title: String, artist: String, duration: f64) {
    std::thread::spawn(move || {
        let clean = clean_title(&title);
        let l = fetch_lyrics(&clean, &artist, duration).or_else(|| if clean != title { fetch_lyrics(&title, &artist, 0.0) } else { None });
        let mut m = shared.media.lock().unwrap();
        if m.lyrics_key == key {
            m.lyrics = Some(Arc::new(l.unwrap_or_default()));
            drop(m);
            notify();
        }
    });
}

fn clean_title(t: &str) -> String {
    let mut s = t.to_string();
    for (a, b) in [('(', ')'), ('[', ']')] {
        while let (Some(i), Some(j)) = (s.find(a), s.find(b)) {
            if j > i {
                s.replace_range(i..=j, "");
            } else {
                break;
            }
        }
    }
    let s = s.split(" - ").last().unwrap_or(&s).to_string();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl MediaInfo {
    pub fn live_position(&self) -> f64 {
        let mut p = self.position;
        if self.playing {
            if let Some(s) = self.stamp {
                p += s.elapsed().as_secs_f64();
            }
        }
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}

pub fn run(shared: Arc<Shared>, rx: Receiver<MediaCmd>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut mgr: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut last_key = String::new();
    let mut art_ver = 0u64;
    let mut last_sent = (String::new(), false, 0i64, 0i64);

    loop {
        if mgr.is_none() {
            mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .and_then(|op| op.get())
                .ok();
        }
        let session = mgr.as_ref().and_then(|m| m.GetCurrentSession().ok());

        let wait = {
            let playing = shared.media.lock().unwrap().playing;
            if playing { Duration::from_millis(1000) } else { Duration::from_millis(1500) }
        };
        match rx.recv_timeout(wait) {
            Ok(cmd) => {
                if let Some(s) = &session {
                    let _ = match cmd {
                        MediaCmd::PlayPause => s.TryTogglePlayPauseAsync().map(|_| ()),
                        MediaCmd::Next => s.TrySkipNextAsync().map(|_| ()),
                        MediaCmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                        MediaCmd::Seek(f) => {
                            let dur = shared.media.lock().unwrap().duration;
                            let ticks = (f as f64 * dur * 10_000_000.0) as i64;
                            s.TryChangePlaybackPositionAsync(ticks).map(|_| ())
                        }
                    };
                    std::thread::sleep(Duration::from_millis(180));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }

        let session = mgr.as_ref().and_then(|m| m.GetCurrentSession().ok());
        let Some(s) = session else {
            let mut m = shared.media.lock().unwrap();
            if m.active {
                *m = MediaInfo::default();
                last_key.clear();
                drop(m);
                notify();
            }
            continue;
        };

        let props = s.TryGetMediaPropertiesAsync().and_then(|op| op.get()).ok();
        let (title, artist) = props
            .as_ref()
            .map(|p| {
                (
                    p.Title().map(|h| h.to_string()).unwrap_or_default(),
                    p.Artist().map(|h| h.to_string()).unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        let app = s.SourceAppUserModelId().map(|h| pretty_app(&h.to_string())).unwrap_or_default();
        let playing = s
            .GetPlaybackInfo()
            .and_then(|i| i.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);

        let (mut position, mut duration) = (0.0, 0.0);
        if let Ok(tl) = s.GetTimelineProperties() {
            let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
            let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
            let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
            duration = (end - start) as f64 / 1e7;
            position = (pos - start) as f64 / 1e7;
            if playing && updated > 0 {
                let now = now_filetime();
                let delta = (now - updated) as f64 / 1e7;
                if delta > 0.0 && delta < 3600.0 {
                    position += delta;
                }
            }
        }

        let key = format!("{title}\u{1}{artist}");
        let mut art = None;
        let mut new_art = false;
        if key != last_key {
            last_key = key.clone();
            if let Some(p) = &props {
                art = load_thumbnail(p).map(Arc::new);
            }
            art_ver += 1;
            new_art = true;
        }

        let sig = (key, playing, (position / 2.0) as i64, duration as i64);
        let changed = sig != last_sent || new_art;
        {
            let mut m = shared.media.lock().unwrap();
            m.active = !title.is_empty() || playing;
            m.title = title;
            m.artist = artist;
            m.app = app;
            m.playing = playing;
            m.position = position;
            m.duration = duration;
            m.stamp = Some(std::time::Instant::now());
            if new_art {
                m.art = art;
                m.art_ver = art_ver;
                m.lyrics = None;
                m.lyrics_key = last_key.clone();
                if !m.title.is_empty() {
                    spawn_lyrics(shared.clone(), last_key.clone(), m.title.clone(), m.artist.clone(), m.duration);
                }
            }
        }
        if changed {
            last_sent = sig;
            notify();
        }
    }
}

fn now_filetime() -> i64 {
    unsafe {
        let ft = windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime();
        ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
    }
}

fn pretty_app(id: &str) -> String {
    let l = id.to_lowercase();
    for (k, v) in [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("opera", "Opera"),
        ("brave", "Brave"),
        ("zunemusic", "Medya Oynatıcı"),
        ("vlc", "VLC"),
        ("applemusic", "Apple Music"),
        ("youtube", "YouTube"),
        ("deezer", "Deezer"),
    ] {
        if l.contains(k) {
            return v.to_string();
        }
    }
    let base = id.rsplit(['\\', '!']).next().unwrap_or(id);
    base.trim_end_matches(".exe").to_string()
}

const ART_MAX: u32 = 640;

fn row_dark(buf: &[u8], w: usize, y: usize) -> bool {
    let row = &buf[y * w * 4..(y + 1) * w * 4];
    let step = (w / 24).max(1);
    let mut x = 0;
    while x < w {
        let p = &row[x * 4..x * 4 + 4];
        if p[0] > 16 || p[1] > 16 || p[2] > 16 {
            return false;
        }
        x += step;
    }
    true
}

fn load_thumbnail(p: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let r = p.Thumbnail().ok()?;
        let stream = r.OpenReadAsync().ok()?.get().ok()?;
        let unk: IUnknown = stream.cast().ok()?;
        let istream: IStream = CreateStreamOverRandomAccessStream(&unk).ok()?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let dec = wic.CreateDecoderFromStream(&istream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let (sw, sh, src): (u32, u32, IWICBitmapSource) = if w.max(h) > ART_MAX {
            let s = ART_MAX as f32 / w.max(h) as f32;
            let nw = ((w as f32 * s).round() as u32).max(1);
            let nh = ((h as f32 * s).round() as u32).max(1);
            let scaler = wic.CreateBitmapScaler().ok()?;
            scaler.Initialize(&frame, nw, nh, WICBitmapInterpolationModeHighQualityCubic).ok()?;
            (nw, nh, scaler.into())
        } else {
            (w, h, frame.into())
        };
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let mut buf = vec![0u8; (sw * sh * 4) as usize];
        conv.CopyPixels(std::ptr::null(), sw * 4, &mut buf).ok()?;
        let (uw, uh) = (sw as usize, sh as usize);
        let lim = uh / 4;
        let mut top = 0usize;
        while top < lim && row_dark(&buf, uw, top) {
            top += 1;
        }
        let mut bot = 0usize;
        while bot < lim && row_dark(&buf, uw, uh - 1 - bot) {
            bot += 1;
        }
        if top >= 4 && bot >= 4 && top.abs_diff(bot) <= 8 && uh > top + bot + 32 {
            let nh = uh - top - bot;
            let trimmed = buf[top * uw * 4..(top + nh) * uw * 4].to_vec();
            return Some((sw, nh as u32, trimmed));
        }
        Some((sw, sh, buf))
    }
}
