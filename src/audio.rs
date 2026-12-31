#![allow(non_snake_case)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_VOL: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 10;

fn enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

#[derive(Clone, Debug)]
pub struct AppVol {
    pub key: String,
    pub name: String,
    pub vol: f32,
    pub muted: bool,
    pub active: bool,
}

pub fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let p = String::from_utf16_lossy(&buf[..n as usize]);
        std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().to_string())
    }
}

pub fn friendly(exe: &str) -> String {
    let l = exe.to_lowercase();
    let known = [
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("spotify", "Spotify"),
        ("discord", "Discord"),
        ("telegram", "Telegram"),
        ("whatsapp", "WhatsApp"),
        ("vlc", "VLC"),
        ("steam", "Steam"),
        ("zoom", "Zoom"),
        ("ms-teams", "Teams"),
        ("teams", "Teams"),
        ("applemusic", "Apple Music"),
        ("ada", "Ada"),
        ("msedgewebview2", "Ada (web)"),
        ("aimp", "AIMP"),
        ("foobar2000", "foobar2000"),
    ];
    for (k, v) in known {
        if l == k {
            return v.to_string();
        }
    }
    let mut c = exe.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => exe.to_string(),
    }
}

fn session_volumes() -> Vec<(String, String, ISimpleAudioVolume, bool)> {
    let mut out = Vec::new();
    unsafe {
        let Some(en) = enumerator() else { return out };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else { return out };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return out };
        let Ok(list) = mgr.GetSessionEnumerator() else { return out };
        let n = list.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(c) = list.GetSession(i) else { continue };
            let state = c.GetState().unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(c2) = c.cast::<IAudioSessionControl2>() else { continue };
            let Ok(sv) = c.cast::<ISimpleAudioVolume>() else { continue };
            let (key, name) = if c2.IsSystemSoundsSession() == S_OK {
                ("#sistem".to_string(), "Sistem sesleri".to_string())
            } else {
                let pid = c2.GetProcessId().unwrap_or(0);
                if pid == std::process::id() {
                    continue;
                }
                match process_name(pid) {
                    Some(exe) if exe.to_lowercase().starts_with("msedgewebview2") => ("msedgewebview2".into(), "Web oynatıcı".into()),
                    Some(exe) => (exe.to_lowercase(), friendly(&exe)),
                    None => continue,
                }
            };
            out.push((key, name, sv, state == AudioSessionStateActive));
        }
    }
    out
}

pub fn sessions() -> Vec<AppVol> {
    let mut v: Vec<AppVol> = Vec::new();
    for (key, name, sv, active) in session_volumes() {
        let (vol, muted) = unsafe { (sv.GetMasterVolume().unwrap_or(1.0), sv.GetMute().map(|b| b.as_bool()).unwrap_or(false)) };
        match v.iter_mut().find(|a| a.key == key) {
            Some(a) => {
                a.active |= active;
                a.vol = a.vol.max(vol);
            }
            None => v.push(AppVol { key, name, vol, muted, active }),
        }
    }
    v.sort_by_key(|a| (a.key == "#sistem", !a.active, a.name.to_lowercase()));
    v
}

pub fn set_app_volume(key: &str, vol: f32) {
    for (k, _, sv, _) in session_volumes() {
        if k == key {
            unsafe {
                let _ = sv.SetMasterVolume(vol.clamp(0.0, 1.0), std::ptr::null());
                if vol > 0.0 {
                    let _ = sv.SetMute(false, std::ptr::null());
                }
            }
        }
    }
}

pub fn toggle_app_mute(key: &str) {
    let list = session_volumes();
    let muted = list.iter().find(|s| s.0 == key).map(|s| unsafe { s.2.GetMute().map(|b| b.as_bool()).unwrap_or(false) }).unwrap_or(false);
    for (k, _, sv, _) in list {
        if k == key {
            unsafe {
                let _ = sv.SetMute(!muted, std::ptr::null());
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub default: bool,
}

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

unsafe fn device_id(d: &IMMDevice) -> Option<String> {
    let p = d.GetId().ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

pub fn default_output_id() -> Option<String> {
    unsafe {
        let d = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device_id(&d)
    }
}

pub fn outputs() -> Vec<Output> {
    let mut v = Vec::new();
    unsafe {
        let Some(en) = enumerator() else { return v };
        let def = default_output_id().unwrap_or_default();
        let Ok(col) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return v };
        for i in 0..col.GetCount().unwrap_or(0) {
            let Ok(d) = col.Item(i) else { continue };
            let Some(id) = device_id(&d) else { continue };
            let name = d
                .OpenPropertyStore(STGM_READ)
                .ok()
                .and_then(|ps| ps.GetValue(&PKEY_DEVICE_FRIENDLY_NAME).ok())
                .and_then(|pv| {
                    let p = PropVariantToStringAlloc(&pv).ok()?;
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                })
                .unwrap_or_else(|| "Ses cihazı".into());
            v.push(Output { default: id == def, id, name });
        }
    }
    v
}

#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, id: PCWSTR, f: *mut *mut core::ffi::c_void) -> HRESULT;
    fn GetDeviceFormat(&self, id: PCWSTR, def: i32, f: *mut *mut core::ffi::c_void) -> HRESULT;
    fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(&self, id: PCWSTR, a: *mut core::ffi::c_void, b: *mut core::ffi::c_void) -> HRESULT;
    fn GetProcessingPeriod(&self, id: PCWSTR, def: i32, a: *mut i64, b: *mut i64) -> HRESULT;
    fn SetProcessingPeriod(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
    fn GetShareMode(&self, id: PCWSTR, m: *mut core::ffi::c_void) -> HRESULT;
    fn SetShareMode(&self, id: PCWSTR, m: *mut core::ffi::c_void) -> HRESULT;
    fn GetPropertyValue(&self, id: PCWSTR, k: *const core::ffi::c_void, v: *mut core::ffi::c_void) -> HRESULT;
    fn SetPropertyValue(&self, id: PCWSTR, k: *const core::ffi::c_void, v: *mut core::ffi::c_void) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
    fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn set_default_output(id: &str) -> bool {
    unsafe {
        let Ok(pc) = CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) else { return false };
        let h = HSTRING::from(id);
        let mut ok = true;
        for role in [eConsole, eMultimedia, eCommunications] {
            ok &= pc.SetDefaultEndpoint(PCWSTR(h.as_ptr()), role.0).is_ok();
        }
        ok
    }
}

/// İzlenen çıkışın son düzeyi: binde cinsinden ses, 0x10000 = sessiz.
static LEVEL: AtomicU32 = AtomicU32::new(u32::MAX);

fn keep_level(v: f32, muted: bool) {
    LEVEL.store((v.clamp(0.0, 1.0) * 1000.0).round() as u32 | (muted as u32) << 16, Ordering::Release);
}

/// Ses düzeyi, sistemi sormadan. İzleme kurulamadıysa `None`.
pub fn known_level() -> Option<(f32, bool)> {
    match LEVEL.load(Ordering::Acquire) {
        u32::MAX => None,
        v => Some(((v & 0xffff) as f32 / 1000.0, v >> 16 != 0)),
    }
}

#[windows::core::implement(IAudioEndpointVolumeCallback)]
struct VolWatch(isize);

impl IAudioEndpointVolumeCallback_Impl for VolWatch_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        unsafe {
            if let Some(d) = data.as_ref() {
                keep_level(d.fMasterVolume, d.bMuted.as_bool());
                let level = (d.fMasterVolume * 1000.0).round() as usize;
                let _ = PostMessageW(HWND(self.0 as _), WM_APP_VOL, WPARAM(level), LPARAM(d.bMuted.as_bool() as isize));
            }
        }
        Ok(())
    }
}

struct Watch {
    ep: IAudioEndpointVolume,
    cb: IAudioEndpointVolumeCallback,
    dev: String,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

/// Çıkış aygıtı değişince Windows haber verir; böylece her saniye sorulmaz.
#[windows::core::implement(IMMNotificationClient)]
struct DevWatch;

static DEV_CHANGED: AtomicBool = AtomicBool::new(true);

impl IMMNotificationClient_Impl for DevWatch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        DEV_CHANGED.store(true, Ordering::Release);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        DEV_CHANGED.store(true, Ordering::Release);
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Haber alınıyorsa `true`; kayıt süreç boyunca yaşar.
fn hears_devices() -> bool {
    thread_local!(static ON: bool = (|| unsafe {
        let en = enumerator()?;
        let cb: IMMNotificationClient = DevWatch.into();
        en.RegisterEndpointNotificationCallback(&cb).ok()?;
        std::mem::forget((en, cb));
        Some(())
    })().is_some());
    ON.with(|o| *o)
}

/// Saniyede bir çağrılır.
pub fn watch_volume(hwnd: HWND) {
    thread_local!(static CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let n = CALLS.with(|c| c.replace(c.get().wrapping_add(1)));
    // Ses hizmeti yeniden başlarsa haber kesilir; o yüzden ara sıra yine de bakılır.
    if hears_devices() && !DEV_CHANGED.swap(false, Ordering::AcqRel) && !n.is_multiple_of(30) {
        return;
    }
    let cur = default_output_id().unwrap_or_default();
    let same = WATCH.with(|w| w.borrow().as_ref().map(|w| w.dev == cur).unwrap_or(false));
    if same {
        return;
    }
    WATCH.with(|w| {
        if let Some(old) = w.borrow_mut().take() {
            unsafe {
                let _ = old.ep.UnregisterControlChangeNotify(&old.cb);
            }
        }
        LEVEL.store(u32::MAX, Ordering::Release);
        unsafe {
            let Some(en) = enumerator() else { return };
            let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else { return };
            let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else { return };
            let cb: IAudioEndpointVolumeCallback = VolWatch(hwnd.0 as isize).into();
            if ep.RegisterControlChangeNotify(&cb).is_ok() {
                if let (Ok(v), Ok(m)) = (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) {
                    keep_level(v, m.as_bool());
                }
                *w.borrow_mut() = Some(Watch { ep, cb, dev: cur });
            }
        }
    });
}
