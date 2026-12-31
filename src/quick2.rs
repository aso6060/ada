use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default)]
pub struct Net {
    pub ssid: String,
    pub profile: String,
    pub signal: u32,
    pub secure: bool,
    pub connected: bool,
}

struct Wlan(HANDLE);
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, None);
        }
    }
}

fn wlan() -> Option<(Wlan, GUID)> {
    unsafe {
        let mut ver = 0u32;
        let mut h = HANDLE::default();
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
            return None;
        }
        let w = Wlan(h);
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) != 0 || list.is_null() {
            return None;
        }
        let n = (*list).dwNumberOfItems;
        let g = if n > 0 { Some((*list).InterfaceInfo[0].InterfaceGuid) } else { None };
        WlanFreeMemory(list as _);
        g.map(|g| (w, g))
    }
}

pub fn scan() {
    if let Some((w, g)) = wlan() {
        unsafe {
            WlanScan(w.0, &g, None, None, None);
        }
    }
}

pub fn networks() -> Vec<Net> {
    let Some((w, g)) = wlan() else { return Vec::new() };
    let mut out: Vec<Net> = Vec::new();
    unsafe {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        if WlanGetAvailableNetworkList(w.0, &g, 0, None, &mut list) != 0 || list.is_null() {
            return out;
        }
        let n = (*list).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts((*list).Network.as_ptr(), n);
        for it in items {
            let len = (it.dot11Ssid.uSSIDLength as usize).min(32);
            let ssid = String::from_utf8_lossy(&it.dot11Ssid.ucSSID[..len]).to_string();
            if ssid.is_empty() {
                continue;
            }
            let pl = it.strProfileName.iter().position(|c| *c == 0).unwrap_or(0);
            let profile = String::from_utf16_lossy(&it.strProfileName[..pl]);
            let connected = it.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0;
            if let Some(e) = out.iter_mut().find(|x| x.ssid == ssid) {
                e.signal = e.signal.max(it.wlanSignalQuality);
                e.connected |= connected;
                if e.profile.is_empty() {
                    e.profile = profile;
                }
                continue;
            }
            out.push(Net { ssid, profile, signal: it.wlanSignalQuality, secure: it.bSecurityEnabled.as_bool(), connected });
        }
        WlanFreeMemory(list as _);
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    out
}

pub fn connect(n: &Net) -> bool {
    if n.profile.is_empty() {
        crate::platform::open("ms-availablenetworks:");
        return false;
    }
    let Some((w, g)) = wlan() else { return false };
    unsafe {
        let prof = HSTRING::from(n.profile.as_str());
        let p = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(prof.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_any,
            dwFlags: 0,
        };
        WlanConnect(w.0, &g, &p, None) == 0
    }
}

pub fn disconnect() {
    if let Some((w, g)) = wlan() {
        unsafe {
            WlanDisconnect(w.0, &g, None);
        }
    }
}

const NL_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate");

fn reg_read_bin(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<Vec<u8>> {
    unsafe {
        let mut len = 0u32;
        RegGetValueW(root, key, name, RRF_RT_REG_BINARY, None, None, Some(&mut len)).ok().ok()?;
        let mut buf = vec![0u8; len as usize];
        RegGetValueW(root, key, name, RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr() as _), Some(&mut len)).ok().ok()?;
        buf.truncate(len as usize);
        Some(buf)
    }
}

fn reg_write(root: HKEY, key: PCWSTR, name: PCWSTR, kind: REG_VALUE_TYPE, data: &[u8]) -> bool {
    unsafe {
        let mut h = HKEY::default();
        if RegCreateKeyExW(root, key, 0, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut h, None).is_err() {
            return false;
        }
        let ok = RegSetValueExW(h, name, 0, kind, Some(data)).is_ok();
        let _ = RegCloseKey(h);
        ok
    }
}

fn reg_dword(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut v = 0u32;
        let mut len = 4u32;
        RegGetValueW(root, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut len)).ok().ok()?;
        Some(v)
    }
}

pub fn night_light() -> Option<bool> {
    let d = reg_read_bin(HKEY_CURRENT_USER, NL_KEY, w!("Data"))?;
    (d.len() > 24).then(|| d[18] == 0x15)
}

pub fn toggle_night_light() -> bool {
    let Some(d) = reg_read_bin(HKEY_CURRENT_USER, NL_KEY, w!("Data")) else {
        crate::platform::open("ms-settings:nightlight");
        return false;
    };
    if d.len() < 25 {
        crate::platform::open("ms-settings:nightlight");
        return false;
    }
    let on = d[18] == 0x15;
    let mut n: Vec<u8> = if on {
        let mut v = d[..22].to_vec();
        v.extend_from_slice(&d[24..]);
        v[18] = 0x13;
        v
    } else {
        let mut v = d[..22].to_vec();
        v.extend_from_slice(&[0x10, 0x00]);
        v.extend_from_slice(&d[22..]);
        v[18] = 0x15;
        v
    };
    for i in 10..15 {
        if n[i] != 0xff {
            n[i] += 1;
            break;
        }
    }
    reg_write(HKEY_CURRENT_USER, NL_KEY, w!("Data"), REG_BINARY, &n)
}

pub fn running(exe: &str) -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let l = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                if String::from_utf16_lossy(&e.szExeFile[..l]).eq_ignore_ascii_case(exe) {
                    found = Some(e.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

fn kill(pid: u32) {
    use windows::Win32::System::Threading::*;
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = CloseHandle(h);
        }
    }
}

pub const A11Y: [(&str, char); 7] = [
    ("Büyüteç", '\u{E71E}'),
    ("Ekran okuyucu", '\u{E7F5}'),
    ("Ekran klavyesi", '\u{E765}'),
    ("Yapışkan tuşlar", '\u{E92E}'),
    ("Yüksek karşıtlık", '\u{E706}'),
    ("Renk filtresi", '\u{E790}'),
    ("Koyu mod", '\u{E708}'),
];

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const COLORFILTER: PCWSTR = w!("Software\\Microsoft\\ColorFiltering");

pub fn a11y_state(i: usize) -> bool {
    unsafe {
        match i {
            0 => running("Magnify.exe").is_some(),
            1 => running("Narrator.exe").is_some(),
            2 => running("osk.exe").is_some(),
            3 => {
                let mut sk = STICKYKEYS { cbSize: std::mem::size_of::<STICKYKEYS>() as u32, ..Default::default() };
                SystemParametersInfoW(SPI_GETSTICKYKEYS, sk.cbSize, Some(&mut sk as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && sk.dwFlags.0 & SKF_STICKYKEYSON.0 != 0
            }
            4 => {
                let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
                SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, Some(&mut hc as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && hc.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0
            }
            5 => reg_dword(HKEY_CURRENT_USER, COLORFILTER, w!("Active")) == Some(1),
            _ => reg_dword(HKEY_CURRENT_USER, PERSONALIZE, w!("AppsUseLightTheme")) == Some(0),
        }
    }
}

fn launch(exe: &str) {
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(exe), None, None, SW_SHOWNORMAL);
    }
}

pub fn a11y_toggle(i: usize) {
    unsafe {
        match i {
            0..=2 => {
                let exe = ["Magnify.exe", "Narrator.exe", "osk.exe"][i];
                match running(exe) {
                    Some(pid) => kill(pid),
                    None => launch(exe),
                }
            }
            3 => {
                let mut sk = STICKYKEYS { cbSize: std::mem::size_of::<STICKYKEYS>() as u32, ..Default::default() };
                if SystemParametersInfoW(SPI_GETSTICKYKEYS, sk.cbSize, Some(&mut sk as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() {
                    sk.dwFlags.0 ^= SKF_STICKYKEYSON.0;
                    let _ = SystemParametersInfoW(SPI_SETSTICKYKEYS, sk.cbSize, Some(&mut sk as *mut _ as _), SPIF_SENDCHANGE);
                }
            }
            4 => {
                let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
                if SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, Some(&mut hc as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() {
                    hc.dwFlags.0 ^= HCF_HIGHCONTRASTON.0;
                    hc.lpszDefaultScheme = PWSTR::null();
                    let _ = SystemParametersInfoW(SPI_SETHIGHCONTRAST, hc.cbSize, Some(&mut hc as *mut _ as _), SPIF_SENDCHANGE | SPIF_UPDATEINIFILE);
                }
            }
            5 => {
                reg_write(HKEY_CURRENT_USER, COLORFILTER, w!("HotkeyEnabled"), REG_DWORD, &1u32.to_le_bytes());
                keys(&[VK_LWIN, VK_CONTROL, VIRTUAL_KEY(0x43)]);
            }
            _ => {
                let v: u32 = if a11y_state(6) { 1 } else { 0 };
                reg_write(HKEY_CURRENT_USER, PERSONALIZE, w!("AppsUseLightTheme"), REG_DWORD, &v.to_le_bytes());
                reg_write(HKEY_CURRENT_USER, PERSONALIZE, w!("SystemUsesLightTheme"), REG_DWORD, &v.to_le_bytes());
                let s = HSTRING::from("ImmersiveColorSet");
                let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
            }
        }
    }
}

pub fn keys(vks: &[VIRTUAL_KEY]) {
    let mut v: Vec<INPUT> = Vec::new();
    let mk = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } },
    };
    for k in vks {
        v.push(mk(*k, false));
    }
    for k in vks.iter().rev() {
        v.push(mk(*k, true));
    }
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn project_menu() {
    keys(&[VK_LWIN, VIRTUAL_KEY(0x50)]);
}

pub fn cast_menu() {
    keys(&[VK_LWIN, VIRTUAL_KEY(0x4B)]);
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub root: String,
    pub label: String,
    pub free: f64,
    pub total: f64,
    pub removable: bool,
}

pub fn drives() -> Vec<Drive> {
    use windows::Win32::Storage::FileSystem::*;
    let mut out = Vec::new();
    unsafe {
        let mask = GetLogicalDrives();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let root = format!("{}:\\", (b'A' + i as u8) as char);
            let h = HSTRING::from(root.as_str());
            let t = GetDriveTypeW(&h);
            if !(2..=4).contains(&t) {
                continue;
            }
            let (mut free, mut total) = (0u64, 0u64);
            if GetDiskFreeSpaceExW(&h, None, Some(&mut total), Some(&mut free)).is_err() || total == 0 {
                continue;
            }
            let mut name = [0u16; 128];
            let _ = GetVolumeInformationW(&h, Some(&mut name), None, None, None, None);
            let l = name.iter().position(|c| *c == 0).unwrap_or(0);
            let label = String::from_utf16_lossy(&name[..l]);
            let gb = 1024.0 * 1024.0 * 1024.0;
            out.push(Drive {
                label: if label.is_empty() { if t == 2 { "USB sürücü".into() } else { "Yerel Disk".into() } } else { label },
                root,
                free: free as f64 / gb,
                total: total as f64 / gb,
                removable: t == 2,
            });
        }
    }
    out
}
