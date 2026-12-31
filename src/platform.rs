use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Volume {
    enumerator: Option<IMMDeviceEnumerator>,
}

impl Volume {
    pub fn new() -> Self {
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
        Self { enumerator }
    }

    fn endpoint(&self) -> Option<IAudioEndpointVolume> {
        unsafe {
            let dev = self.enumerator.as_ref()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
        }
    }

    pub fn change(&self, delta: f32) -> Option<(f32, bool)> {
        unsafe {
            let ep = self.endpoint()?;
            let cur = ep.GetMasterVolumeLevelScalar().ok()?;
            let v = (cur + delta).clamp(0.0, 1.0);
            let _ = ep.SetMasterVolumeLevelScalar(v, std::ptr::null());
            if v > 0.0 {
                let _ = ep.SetMute(false, std::ptr::null());
            }
            let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            Some((v, muted))
        }
    }
}

pub fn tray_add(hwnd: HWND, msg: u32) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: msg,
            hIcon: app_icon(GetSystemMetrics(SM_CXSMICON)).unwrap_or_else(make_icon),
            ..Default::default()
        };
        let tip: Vec<u16> = "Ada".encode_utf16().collect();
        nid.szTip[..tip.len()].copy_from_slice(&tip);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn tray_remove(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn app_icon(size: i32) -> Option<HICON> {
    unsafe {
        let hinst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let h = LoadImageW(hinst, PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok()?;
        Some(HICON(h.0))
    }
}

fn make_icon() -> HICON {
    const N: usize = 32;
    let mut px = vec![0u8; N * N * 4];
    let (x0, x1, y0, y1) = (2.0f32, 30.0f32, 10.0f32, 22.0f32);
    let r = (y1 - y0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = fx.clamp(x0 + r, x1 - r);
            let cy = (y0 + y1) / 2.0;
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let a = (r - d + 0.5).clamp(0.0, 1.0);
            let edge = ((r - d).abs() < 1.3) as u8 as f32;
            let v = (edge * 255.0 * a) as u8;
            let i = (y * N + x) * 4;
            px[i] = v;
            px[i + 1] = v;
            px[i + 2] = v;
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    unsafe {
        let color = CreateBitmap(N as i32, N as i32, 1, 32, Some(px.as_ptr() as *const _));
        let mask_bits = [0u8; N * N / 8];
        let mask = CreateBitmap(N as i32, N as i32, 1, 1, Some(mask_bits.as_ptr() as *const _));
        let info = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        icon
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn set_autostart(on: bool) {
    std::thread::spawn(move || set_autostart_now(on));
}

fn set_autostart_now(on: bool) {
    use std::os::windows::process::CommandExt;
    let ps = |script: &str| {
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .creation_flags(0x0800_0000)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let e = exe.display().to_string().replace('\'', "''");
            let script = format!(
                "$ErrorActionPreference='Stop'; $u=\"$env:USERDOMAIN\\$env:USERNAME\"; \
                 $a=New-ScheduledTaskAction -Execute '{e}' -Argument '--autostart'; \
                 $t=New-ScheduledTaskTrigger -AtLogOn -User $u; \
                 $s=New-ScheduledTaskSettingsSet -Priority 4 -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew; \
                 $p=New-ScheduledTaskPrincipal -UserId $u -LogonType Interactive -RunLevel Limited; \
                 Register-ScheduledTask -TaskName 'Ada' -Action $a -Trigger $t -Settings $s -Principal $p -Force | Out-Null"
            );
            if ps(&script) {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Ada"));
                return;
            }
            let v: Vec<u16> = format!("\"{}\" --autostart", exe.display()).encode_utf16().chain(Some(0)).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                w!("Ada"),
                REG_SZ.0,
                Some(v.as_ptr() as *const _),
                (v.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Ada"));
            ps("Unregister-ScheduledTask -TaskName 'Ada' -Confirm:$false -ErrorAction SilentlyContinue");
        }
    }
}

pub fn monitor_rect_at(x: i32, y: i32) -> RECT {
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut mi);
        mi.rcMonitor
    }
}

pub fn monitor_dpi_at(x: i32, y: i32) -> u32 {
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(m, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        dx
    }
}

pub fn fullscreen_app(own: HWND, mon: RECT) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == own || fg == GetShellWindow() || fg == GetDesktopWindow() {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(fg, &mut cls) as usize;
        let name = String::from_utf16_lossy(&cls[..n]);
        if matches!(name.as_str(), "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "ScreenClippingHost") {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if crate::audio::process_name(pid).map(|p| matches!(p.to_lowercase().as_str(), "screenclippinghost" | "snippingtool")).unwrap_or(false) {
            return false;
        }
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if IsZoomed(fg).as_bool() && ((style & WS_CAPTION.0) == WS_CAPTION.0 || (style & WS_THICKFRAME.0) != 0) {
            return false;
        }
        let mut r = RECT::default();
        let got = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            fg,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();
        if !got && GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        r.left <= mon.left && r.top <= mon.top && r.right >= mon.right && r.bottom >= mon.bottom
    }
}

pub fn open(target: &str) {
    unsafe {
        let t = HSTRING::from(target);
        if target.starts_with("shell:") {
            let args = HSTRING::from(format!("\"{target}\""));
            ShellExecuteW(None, w!("open"), w!("explorer.exe"), &args, None, SW_SHOWNORMAL);
        } else {
            ShellExecuteW(None, w!("open"), &t, None, None, SW_SHOWNORMAL);
        }
    }
}

pub fn reveal(path: &str) {
    unsafe {
        let args = HSTRING::from(format!("/select,\"{path}\""));
        ShellExecuteW(None, w!("open"), w!("explorer.exe"), &args, None, SW_SHOWNORMAL);
    }
}

pub fn lock() {
    unsafe {
        let _ = windows::Win32::System::Shutdown::LockWorkStation();
    }
}

pub fn task_manager() {
    unsafe {
        ShellExecuteW(None, w!("open"), w!("taskmgr.exe"), None, None, SW_SHOWNORMAL);
    }
}

pub fn sound(kind: u8) {
    use windows::Win32::Media::Audio::*;
    unsafe {
        let name = match kind {
            1 => w!("SystemExclamation"),
            _ => w!("SystemNotification"),
        };
        let _ = PlaySoundW(name, None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
    }
}

pub fn battery() -> Option<(u8, bool)> {
    use windows::Win32::System::Power::*;
    unsafe {
        let mut s = SYSTEM_POWER_STATUS::default();
        GetSystemPowerStatus(&mut s).ok()?;
        if s.BatteryFlag == 128 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
            return None;
        }
        Some((s.BatteryLifePercent, s.ACLineStatus == 1))
    }
}

/// Pil tasarrufu açıksa ya da Windows'ta animasyonlar kapalıysa sürekli hareketler yavaşlar.
pub fn calm() -> bool {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use windows::Win32::System::Power::*;
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let v = LAST.load(Relaxed);
    // En alt bit sonuç, gerisi ölçüm anı; beş saniyede bir yenilenir.
    if v != 0 && now.saturating_sub(v >> 1) < 5000 {
        return v & 1 == 1;
    }
    let calm = unsafe {
        let mut s = SYSTEM_POWER_STATUS::default();
        let saver = GetSystemPowerStatus(&mut s).is_ok() && s.SystemStatusFlag == 1;
        let mut anim = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut anim as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        saver || !anim.as_bool()
    };
    LAST.store(now << 1 | calm as u64, Relaxed);
    calm
}

static AWAKE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn awake() -> bool {
    AWAKE.load(std::sync::atomic::Ordering::Relaxed) != 0
}

/// Bilgisayarın uyumasını ve ekranın kapanmasını `secs` saniye engeller; `None` bırakır.
/// Arayüz iş parçacığından çağrılmalı: Windows isteği iş parçacığına bağlar.
pub fn stay_awake(secs: Option<u64>) {
    use windows::Win32::System::Power::*;
    let until = secs.map(|s| unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } + s * 1000).unwrap_or(0);
    AWAKE.store(until, std::sync::atomic::Ordering::Relaxed);
    unsafe {
        SetThreadExecutionState(if until == 0 { ES_CONTINUOUS } else { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED });
    }
}

/// Süre dolduysa bırakır ve `true` döner.
pub fn awake_expired() -> bool {
    let t = AWAKE.load(std::sync::atomic::Ordering::Relaxed);
    if t != 0 && unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } >= t {
        stay_awake(None);
        return true;
    }
    false
}

pub fn idle_secs() -> f64 {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if !GetLastInputInfo(&mut li).as_bool() {
            return 0.0;
        }
        let now = windows::Win32::System::SystemInformation::GetTickCount64() as u32;
        now.wrapping_sub(li.dwTime) as f64 / 1000.0
    }
}

impl Volume {
    pub fn get(&self) -> Option<(f32, bool)> {
        unsafe {
            let ep = self.endpoint()?;
            Some((ep.GetMasterVolumeLevelScalar().ok()?, ep.GetMute().map(|b| b.as_bool()).unwrap_or(false)))
        }
    }

    pub fn set(&self, v: f32) {
        unsafe {
            if let Some(ep) = self.endpoint() {
                let _ = ep.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
                if v > 0.0 {
                    let _ = ep.SetMute(false, std::ptr::null());
                }
            }
        }
    }

    pub fn toggle_mute(&self) {
        unsafe {
            if let Some(ep) = self.endpoint() {
                let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let _ = ep.SetMute(!m, std::ptr::null());
            }
        }
    }
}

pub enum QuickCmd {
    Refresh,
    ToggleRadio(bool),
    Brightness(u8),
}

#[derive(Default, Clone)]
pub struct QuickState {
    pub bt_devices: Vec<BtDevice>,
    pub wifi: Option<bool>,
    pub bt: Option<bool>,
    pub brightness: Option<u8>,
    pub loaded: bool,
}

pub fn quick_worker(shared: std::sync::Arc<crate::Shared>, rx: std::sync::mpsc::Receiver<QuickCmd>) {
    use windows::Devices::Radios::*;
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
    }
    let _ = Radio::RequestAccessAsync().and_then(|o| o.get());
    let com = wmi::COMLibrary::without_security().ok();
    let wmi_conn = com.and_then(|c| wmi::WMIConnection::with_namespace_path("root\\WMI", c).ok());
    let read = |shared: &crate::Shared| {
        let mut st = QuickState { loaded: true, ..Default::default() };
        if let Ok(list) = Radio::GetRadiosAsync().and_then(|o| o.get()) {
            for r in list {
                let on = r.State().map(|s| s == RadioState::On).unwrap_or(false);
                match r.Kind() {
                    Ok(k) if k == RadioKind::WiFi => st.wifi = Some(on),
                    Ok(k) if k == RadioKind::Bluetooth => st.bt = Some(on),
                    _ => {}
                }
            }
        }
        if let Some(c) = &wmi_conn {
            if let Ok(rows) = c.raw_query::<std::collections::HashMap<String, wmi::Variant>>("SELECT CurrentBrightness FROM WmiMonitorBrightness") {
                if let Some(wmi::Variant::UI1(b)) = rows.first().and_then(|r| r.get("CurrentBrightness")) {
                    st.brightness = Some(*b);
                }
            }
        }
        st.bt_devices = bt_devices();
        *shared.quick.lock().unwrap() = st;
        crate::notify();
    };
    read(&shared);
    loop {
        match rx.recv_timeout(std::time::Duration::from_secs(90)) {
            Ok(cmd) => {
                match cmd {
                    QuickCmd::Refresh => {}
                    QuickCmd::ToggleRadio(wifi) => {
                        if let Ok(list) = Radio::GetRadiosAsync().and_then(|o| o.get()) {
                            for r in list {
                                let k = r.Kind().ok();
                                if (wifi && k == Some(RadioKind::WiFi)) || (!wifi && k == Some(RadioKind::Bluetooth)) {
                                    let on = r.State().map(|s| s == RadioState::On).unwrap_or(false);
                                    let _ = r.SetStateAsync(if on { RadioState::Off } else { RadioState::On }).and_then(|o| o.get());
                                }
                            }
                        }
                    }
                    QuickCmd::Brightness(v) => {
                        use std::os::windows::process::CommandExt;
                        let _ = std::process::Command::new("powershell.exe")
                            .args([
                                "-NoProfile",
                                "-NonInteractive",
                                "-Command",
                                &format!("(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods) | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=1;Brightness={v}}}"),
                            ])
                            .creation_flags(0x0800_0000)
                            .status();
                    }
                }
                while rx.try_recv().is_ok() {}
                read(&shared);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let devs = bt_devices();
                let mut q = shared.quick.lock().unwrap();
                q.bt_devices = devs;
                q.loaded = true;
                drop(q);
                crate::notify();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

pub fn bt_devices() -> Vec<BtDevice> {
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows::Win32::Devices::Properties::*;

    const NAME: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid: 10 };
    const FRIENDLY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    const CONTAINER: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c), pid: 2 };
    const CONNECTED: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29), pid: 15 };
    const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

    let mut rows: Vec<(GUID, String, bool, bool, Option<u8>)> = Vec::new();
    unsafe {
        for en in ["BTHENUM", "BTHLE", "BTHLEDEVICE"] {
            let w: Vec<u16> = en.encode_utf16().chain(Some(0)).collect();
            let Ok(set) = SetupDiGetClassDevsW(None, PCWSTR(w.as_ptr()), None, DIGCF_ALLCLASSES | DIGCF_PRESENT) else { continue };
            let mut i = 0;
            loop {
                let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
                if SetupDiEnumDeviceInfo(set, i, &mut info).is_err() {
                    break;
                }
                i += 1;
                let prop = |key: &DEVPROPKEY| -> Option<Vec<u8>> {
                    let mut ty = DEVPROPTYPE::default();
                    let mut buf = vec![0u8; 512];
                    let mut need = 0u32;
                    SetupDiGetDevicePropertyW(set, &info, key, &mut ty, Some(&mut buf), Some(&mut need), 0).ok()?;
                    buf.truncate(need as usize);
                    Some(buf)
                };
                let Some(cont) = prop(&CONTAINER).filter(|b| b.len() >= 16) else { continue };
                let g = GUID::from_values(
                    u32::from_le_bytes([cont[0], cont[1], cont[2], cont[3]]),
                    u16::from_le_bytes([cont[4], cont[5]]),
                    u16::from_le_bytes([cont[6], cont[7]]),
                    [cont[8], cont[9], cont[10], cont[11], cont[12], cont[13], cont[14], cont[15]],
                );
                let wide = |b: Vec<u8>| -> String {
                    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                    String::from_utf16_lossy(&u)
                };
                let name = prop(&FRIENDLY).or_else(|| prop(&NAME)).map(wide).unwrap_or_default();
                let mut idb = vec![0u16; 400];
                let mut idn = 0u32;
                let main = if SetupDiGetDeviceInstanceIdW(set, &info, Some(&mut idb), Some(&mut idn)).is_ok() {
                    let id = String::from_utf16_lossy(&idb[..(idn as usize).saturating_sub(1).min(idb.len())]).to_uppercase();
                    id.starts_with("BTHENUM\\DEV_") || id.starts_with("BTHLE\\DEV_")
                } else {
                    false
                };
                let connected = prop(&CONNECTED).map(|b| b.first().map(|x| *x != 0).unwrap_or(false)).unwrap_or(false);
                let battery = prop(&BATTERY).and_then(|b| b.first().copied()).filter(|b| *b <= 100);
                rows.push((g, name, main, connected, battery));
            }
            let _ = SetupDiDestroyDeviceInfoList(set);
        }
    }
    let mut out: Vec<(GUID, BtDevice, bool)> = Vec::new();
    for (g, name, main, conn, bat) in rows {
        let e = match out.iter_mut().find(|o| o.0 == g) {
            Some(e) => e,
            None => {
                out.push((g, BtDevice::default(), false));
                out.last_mut().unwrap()
            }
        };
        if !name.is_empty() && (main || (e.1.name.is_empty() && !e.2)) {
            e.1.name = name;
            e.2 |= main;
        }
        e.1.connected |= conn;
        if let Some(b) = bat {
            e.1.battery = Some(e.1.battery.map_or(b, |x| x.max(b)));
        }
    }
    let mut v: Vec<BtDevice> = out.into_iter().filter(|o| o.2 && !o.1.name.is_empty()).map(|o| o.1).collect();
    let has_bt_pad = v.iter().any(|d| {
        d.connected
            && d.battery.is_some()
            && {
                let n = d.name.to_ascii_lowercase();
                n.contains("controller") || n.contains("xbox") || n.contains("gamepad") || n.contains("dualsense") || n.contains("dualshock")
            }
    });
    if !has_bt_pad {
        v.extend(xinput_gamepads());
    }
    v.sort_by_key(|d| (!d.connected, d.name.clone()));
    v
}

fn xinput_gamepads() -> Vec<BtDevice> {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    #[repr(C)]
    #[derive(Default)]
    struct BatInfo {
        ty: u8,
        lvl: u8,
    }
    type FnGetBat = unsafe extern "system" fn(u32, u8, *mut BatInfo) -> u32;
    let mut out = Vec::new();
    unsafe {
        let Ok(lib) = LoadLibraryW(w!("xinput1_4.dll")).or_else(|_| LoadLibraryW(w!("xinput1_3.dll"))) else {
            return out;
        };
        let Some(p) = GetProcAddress(lib, s!("XInputGetBatteryInformation")) else {
            return out;
        };
        let f: FnGetBat = std::mem::transmute(p);
        for idx in 0..4u32 {
            let mut bi = BatInfo::default();
            if f(idx, 0, &mut bi) == 0 && (bi.ty == 2 || bi.ty == 3) {
                let pct = match bi.lvl {
                    0 => 5,
                    1 => 15,
                    2 => 55,
                    _ => 95,
                };
                let name = if idx == 0 { "Gamepad".to_string() } else { format!("Gamepad #{}", idx + 1) };
                out.push(BtDevice { name, connected: true, battery: Some(pct) });
            }
        }
    }
    out
}
