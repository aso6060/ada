use crate::{notify, Shared};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::*;

pub const HIST: usize = 60;

#[derive(Clone, Default)]
pub struct SysInfo {
    pub cpu: f32,
    pub gpu: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub cpu_temp_src: &'static str,
    pub gpu_temp: Option<f32>,
    pub gpu_name: String,
    pub ram_used: f32,
    pub ram_total: f32,
    pub cpu_hist: Vec<f32>,
    pub gpu_hist: Vec<f32>,
    pub disk: (f32, f32),
    pub net: (f64, f64),
    pub net_hist: Vec<f32>,
    pub ram_hist: Vec<f32>,
    pub disk_io: f64,
    pub disk_hist: Vec<f32>,
    pub uptime: u64,
}

fn disk_c() -> (f32, f32) {
    unsafe {
        let (mut free, mut total) = (0u64, 0u64);
        if windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut total), Some(&mut free)).is_ok() {
            let gb = 1024.0 * 1024.0 * 1024.0;
            ((total - free) as f32 / gb, total as f32 / gb)
        } else {
            (0.0, 0.0)
        }
    }
}

fn net_bytes() -> (u64, u64) {
    use windows::Win32::NetworkManagement::IpHelper::*;
    unsafe {
        let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            return (0, 0);
        }
        let n = (*t).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), n);
        let (mut rx, mut tx) = (0u64, 0u64);
        for r in rows {
            if r.InterfaceAndOperStatusFlags._bitfield & 1 != 0 && r.OperStatus.0 == 1 && r.Type != 24 {
                rx += r.InOctets;
                tx += r.OutOctets;
            }
        }
        FreeMibTable(t as *const _);
        (rx, tx)
    }
}

/// Bağlantı türü (0 yok, 1 kablosuz, 2 kablolu). Windows değişikliği bildirir; arada son yanıt verilir.
pub fn net_kind() -> u8 {
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8};
    use windows::Win32::NetworkManagement::IpHelper::*;
    static MOVED: AtomicBool = AtomicBool::new(true);
    static KIND: AtomicU8 = AtomicU8::new(0);
    static CALLS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn moved(_: *const core::ffi::c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
        MOVED.store(true, Ordering::Release);
    }
    static HEARS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let hears = *HEARS.get_or_init(|| unsafe {
        let mut h = windows::Win32::Foundation::HANDLE::default();
        NotifyIpInterfaceChange(windows::Win32::Networking::WinSock::AF_UNSPEC, Some(moved), None, false, &mut h).is_ok()
    });
    let n = CALLS.fetch_add(1, Ordering::Relaxed);
    if !hears || MOVED.swap(false, Ordering::AcqRel) || n.is_multiple_of(15) {
        KIND.store(read_net_kind(), Ordering::Relaxed);
    }
    KIND.load(Ordering::Relaxed)
}

fn read_net_kind() -> u8 {
    use windows::Win32::NetworkManagement::IpHelper::*;
    unsafe {
        let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            return 0;
        }
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        let mut kind = 0u8;
        for r in rows {
            if r.InterfaceAndOperStatusFlags._bitfield & 1 != 0 && r.OperStatus.0 == 1 && r.MediaConnectState.0 == 1 {
                if r.Type == 6 && !matches!(r.PhysicalMediumType.0, 1 | 9 | 10) {
                    kind = 2;
                    break;
                } else if r.Type == 71 {
                    kind = 1;
                }
            }
        }
        FreeMibTable(t as *const _);
        kind
    }
}

struct Pdh {
    query: isize,
    cpu: isize,
    gpu: Option<isize>,
    disk: Option<isize>,
}

impl Pdh {
    fn new() -> Option<Self> {
        unsafe {
            let mut q = 0isize;
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            let mut cpu = 0isize;
            if PdhAddEnglishCounterW(q, w!("\\Processor Information(_Total)\\% Processor Utility"), 0, &mut cpu) != 0 {
                PdhAddEnglishCounterW(q, w!("\\Processor(_Total)\\% Processor Time"), 0, &mut cpu);
            }
            let mut gpu = 0isize;
            let gpu = (PdhAddEnglishCounterW(q, w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage"), 0, &mut gpu) == 0)
                .then_some(gpu);
            let mut disk = 0isize;
            let disk = (PdhAddEnglishCounterW(q, w!("\\PhysicalDisk(_Total)\\Disk Bytes/sec"), 0, &mut disk) == 0).then_some(disk);
            PdhCollectQueryData(q);
            Some(Self { query: q, cpu, gpu, disk })
        }
    }

    fn sample(&self) -> (f32, Option<f32>) {
        unsafe {
            PdhCollectQueryData(self.query);
            let mut v = PDH_FMT_COUNTERVALUE::default();
            let cpu = if PdhGetFormattedCounterValue(self.cpu, PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000), None, &mut v) == 0 {
                v.Anonymous.doubleValue.clamp(0.0, 100.0) as f32
            } else {
                0.0
            };
            let gpu = self.gpu.and_then(|c| gpu_usage(c));
            (cpu, gpu)
        }
    }

    fn disk_rate(&self) -> f64 {
        unsafe {
            let mut v = PDH_FMT_COUNTERVALUE::default();
            match self.disk {
                Some(c) if PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, None, &mut v) == 0 => v.Anonymous.doubleValue.max(0.0),
                _ => 0.0,
            }
        }
    }
}

unsafe fn gpu_usage(c: isize) -> Option<f32> {
    let mut size = 0u32;
    let mut count = 0u32;
    PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, None);
    if size == 0 {
        return Some(0.0);
    }
    let mut buf = vec![0u8; size as usize];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
        return None;
    }
    let mut per: HashMap<String, f64> = HashMap::new();
    for i in 0..count as usize {
        let it = &*items.add(i);
        let name = it.szName.to_string().unwrap_or_default();
        let luid = name
            .find("luid_")
            .map(|p| name[p..].split("_phys").next().unwrap_or("").to_string())
            .unwrap_or_default();
        *per.entry(luid).or_default() += it.FmtValue.Anonymous.doubleValue;
    }
    Some(per.values().cloned().fold(0.0, f64::max).clamp(0.0, 100.0) as f32)
}

type NvInit = unsafe extern "C" fn() -> i32;
type NvHandle = unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32;
type NvTemp = unsafe extern "C" fn(*mut std::ffi::c_void, i32, *mut u32) -> i32;
type NvName = unsafe extern "C" fn(*mut std::ffi::c_void, *mut u8, u32) -> i32;

struct Nvml {
    dev: *mut std::ffi::c_void,
    temp: NvTemp,
    name: String,
}

impl Nvml {
    fn load() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let init: NvInit = std::mem::transmute(GetProcAddress(lib, s!("nvmlInit_v2"))?);
            let handle: NvHandle = std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetHandleByIndex_v2"))?);
            let temp: NvTemp = std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetTemperature"))?);
            let getname: NvName = std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetName"))?);
            if init() != 0 {
                return None;
            }
            let mut dev = std::ptr::null_mut();
            if handle(0, &mut dev) != 0 {
                return None;
            }
            let mut nb = [0u8; 96];
            getname(dev, nb.as_mut_ptr(), nb.len() as u32);
            let end = nb.iter().position(|&b| b == 0).unwrap_or(nb.len());
            let name = String::from_utf8_lossy(&nb[..end])
                .replace("NVIDIA GeForce ", "")
                .replace(" Laptop GPU", "");
            Some(Self { dev, temp, name })
        }
    }

    fn temp(&self) -> Option<f32> {
        let mut t = 0u32;
        unsafe { ((self.temp)(self.dev, 0, &mut t) == 0).then_some(t as f32) }
    }
}

struct CpuTemp {
    lhm: Option<wmi::WMIConnection>,
    acpi: Option<wmi::WMIConnection>,
}

impl CpuTemp {
    fn new() -> Self {
        let Ok(com) = wmi::COMLibrary::new() else { return Self { lhm: None, acpi: None } };
        let lhm = wmi::WMIConnection::with_namespace_path("root\\LibreHardwareMonitor", com).ok();
        let acpi = wmi::WMIConnection::new(com).ok();
        Self { lhm, acpi }
    }

    fn read(&self) -> (Option<f32>, &'static str) {
        if let Some(c) = &self.lhm {
            let q = "SELECT Name, Value FROM Sensor WHERE SensorType='Temperature'";
            if let Ok(rows) = c.raw_query::<HashMap<String, wmi::Variant>>(q) {
                let mut best: Option<f32> = None;
                for r in &rows {
                    let name = match r.get("Name") {
                        Some(wmi::Variant::String(s)) => s.to_lowercase(),
                        _ => continue,
                    };
                    if name.contains("package") || name.contains("tctl") || name.contains("tdie") || name.contains("cpu") {
                        if let Some(v) = var_f32(r.get("Value")) {
                            best = Some(best.map_or(v, |b: f32| b.max(v)));
                        }
                    }
                }
                if best.is_some() {
                    return (best, "LHM");
                }
            }
        }
        if let Some(c) = &self.acpi {
            let q = "SELECT HighPrecisionTemperature FROM Win32_PerfFormattedData_Counters_ThermalZoneInformation";
            if let Ok(rows) = c.raw_query::<HashMap<String, wmi::Variant>>(q) {
                let t = rows
                    .iter()
                    .filter_map(|r| var_f32(r.get("HighPrecisionTemperature")))
                    .map(|k| k / 10.0 - 273.15)
                    .filter(|c| *c > 5.0 && *c < 125.0)
                    .fold(None, |a: Option<f32>, v| Some(a.map_or(v, |b| b.max(v))));
                if t.is_some() {
                    return (t, "ACPI");
                }
            }
        }
        (None, "")
    }
}

fn var_f32(v: Option<&wmi::Variant>) -> Option<f32> {
    Some(match v? {
        wmi::Variant::R4(f) => *f,
        wmi::Variant::R8(f) => *f as f32,
        wmi::Variant::UI4(u) => *u as f32,
        wmi::Variant::I4(i) => *i as f32,
        wmi::Variant::UI8(u) => *u as f32,
        wmi::Variant::I8(i) => *i as f32,
        wmi::Variant::String(s) => s.parse().ok()?,
        _ => return None,
    })
}

fn ram() -> (f32, f32) {
    unsafe {
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let total = m.ullTotalPhys as f32 / gb;
            let used = (m.ullTotalPhys - m.ullAvailPhys) as f32 / gb;
            (used, total)
        } else {
            (0.0, 0.0)
        }
    }
}

pub fn run(shared: Arc<Shared>) {
    let pdh = Pdh::new();
    let temps = CpuTemp::new();
    let mut nvml: Option<Nvml> = None;
    let mut nvml_tried = false;
    let mut tick = 0u64;
    let mut last_net = (net_bytes(), std::time::Instant::now());

    loop {
        let detail = shared.sys_detail.load(Ordering::Relaxed);
        let (gpu_temp_on, pill_temps) = {
            let c = shared.cfg.lock().unwrap();
            (c.gpu_temp, c.pill_temps)
        };
        let (cpu, gpu) = pdh.as_ref().map(|p| p.sample()).unwrap_or((0.0, None));
        let (used, total) = ram();

        let read_temps = detail || pill_temps;
        let (ct, src) = if read_temps && tick.is_multiple_of(2) { temps.read() } else { (None, "") };

        let mut gt = None;
        if gpu_temp_on && detail {
            if !nvml_tried {
                nvml_tried = true;
                nvml = Nvml::load();
            }
            gt = nvml.as_ref().and_then(|n| n.temp());
        }

        {
            let mut s = shared.sys.lock().unwrap();
            s.cpu = cpu;
            s.gpu = gpu;
            if ct.is_some() {
                s.cpu_temp = ct;
                s.cpu_temp_src = src;
            } else if !read_temps {
                s.cpu_temp = None;
            }
            if detail {
                s.gpu_temp = gt;
            }
            if let Some(n) = &nvml {
                s.gpu_name = n.name.clone();
            }
            s.ram_used = used;
            s.ram_total = total;
            if detail {
                let nb = net_bytes();
                let dt = last_net.1.elapsed().as_secs_f64().max(0.1);
                let rx = nb.0.saturating_sub(last_net.0 .0) as f64 / dt;
                let tx = nb.1.saturating_sub(last_net.0 .1) as f64 / dt;
                last_net = (nb, std::time::Instant::now());
                s.net = (rx, tx);
                push(&mut s.net_hist, ((rx + tx) / 1024.0) as f32);
                let dr = pdh.as_ref().map(|p| p.disk_rate()).unwrap_or(0.0);
                s.disk_io = dr;
                push(&mut s.disk_hist, (dr / 1024.0) as f32);
                if tick.is_multiple_of(10) || s.disk.1 == 0.0 {
                    s.disk = disk_c();
                }
                s.uptime = unsafe { GetTickCount64() } / 1000;
            } else {
                last_net = (net_bytes_lazy(&last_net.0, tick), std::time::Instant::now());
            }
            push(&mut s.cpu_hist, cpu);
            push(&mut s.ram_hist, if total > 0.0 { used / total * 100.0 } else { 0.0 });
            push(&mut s.gpu_hist, gpu.unwrap_or(0.0));
        }
        if detail || (pill_temps && tick.is_multiple_of(2)) {
            notify();
        }
        tick += 1;
        // Kimse bakmıyorken seyrek ölç; sayfa açılınca en geç çeyrek saniyede hızlanır.
        let mut left = if detail { 1000 } else { 2000 };
        while left > 0 && (detail || !shared.sys_detail.load(Ordering::Relaxed)) {
            std::thread::sleep(Duration::from_millis(250));
            left -= 250;
        }
    }
}

fn net_bytes_lazy(prev: &(u64, u64), tick: u64) -> (u64, u64) {
    if tick.is_multiple_of(5) {
        net_bytes()
    } else {
        *prev
    }
}

fn push(v: &mut Vec<f32>, x: f32) {
    if v.len() >= HIST {
        v.remove(0);
    }
    v.push(x);
}
