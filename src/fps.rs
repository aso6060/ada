use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Etw::*;

const DXGI: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
const D3D9: GUID = GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9);
const NAME: &str = "AdaFpsOturumu";

pub static STATE: AtomicU8 = AtomicU8::new(0);

static COUNTS: Mutex<Option<HashMap<u32, u32>>> = Mutex::new(None);
static LAST: Mutex<Option<(Instant, HashMap<u32, u32>, HashMap<u32, f32>)>> = Mutex::new(None);

unsafe extern "system" fn on_event(rec: *mut EVENT_RECORD) {
    let Some(r) = rec.as_ref() else { return };
    let h = &r.EventHeader;
    let id = h.EventDescriptor.Id;
    let hit = (h.ProviderId == DXGI && (id == 42 || id == 55)) || (h.ProviderId == D3D9 && id == 1);
    if hit {
        if let Ok(mut c) = COUNTS.lock() {
            *c.get_or_insert_with(HashMap::new).entry(h.ProcessId).or_insert(0) += 1;
        }
    }
}

fn props(buf: &mut Vec<u8>) -> *mut EVENT_TRACE_PROPERTIES {
    let name: Vec<u16> = NAME.encode_utf16().chain(Some(0)).collect();
    let base = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
    buf.clear();
    buf.resize(base + name.len() * 2 + 16, 0);
    let p = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    unsafe {
        (*p).Wnode.BufferSize = buf.len() as u32;
        (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        (*p).Wnode.ClientContext = 1;
        (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        (*p).LoggerNameOffset = base as u32;
    }
    p
}

pub fn start() {
    if STATE.load(Ordering::Acquire) == 1 {
        return;
    }
    STATE.store(1, Ordering::Release);
    std::thread::spawn(|| unsafe {
        let name = HSTRING::from(NAME);
        let mut buf = Vec::new();
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), &name, props(&mut buf), EVENT_TRACE_CONTROL_STOP);
        let mut handle = CONTROLTRACE_HANDLE::default();
        let err = StartTraceW(&mut handle, &name, props(&mut buf));
        if err != ERROR_SUCCESS {
            STATE.store(if err == ERROR_ACCESS_DENIED { 2 } else { 3 }, Ordering::Release);
            return;
        }
        for g in [DXGI, D3D9] {
            let _ = EnableTraceEx2(handle, &g, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, 0, 0, 0, None);
        }
        let mut lf = EVENT_TRACE_LOGFILEW::default();
        let mut wname: Vec<u16> = NAME.encode_utf16().chain(Some(0)).collect();
        lf.LoggerName = PWSTR(wname.as_mut_ptr());
        lf.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        lf.Anonymous2.EventRecordCallback = Some(on_event);
        let th = OpenTraceW(&mut lf);
        if th.Value == u64::MAX {
            STATE.store(3, Ordering::Release);
            let _ = ControlTraceW(handle, &name, props(&mut buf), EVENT_TRACE_CONTROL_STOP);
            return;
        }
        let _ = ProcessTrace(&[th], None, None);
        let _ = CloseTrace(th);
        if STATE.load(Ordering::Acquire) == 1 {
            STATE.store(0, Ordering::Release);
        }
    });
}

pub fn stop() {
    if STATE.load(Ordering::Acquire) != 1 {
        return;
    }
    STATE.store(0, Ordering::Release);
    unsafe {
        let mut buf = Vec::new();
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), &HSTRING::from(NAME), props(&mut buf), EVENT_TRACE_CONTROL_STOP);
    }
}

pub fn fps_of(pid: u32) -> Option<f32> {
    let now = Instant::now();
    let counts = COUNTS.lock().ok()?.clone().unwrap_or_default();
    let mut last = LAST.lock().ok()?;
    let (t, prev, rates) = last.get_or_insert_with(|| (now, counts.clone(), HashMap::new()));
    let dt = now.duration_since(*t).as_secs_f32();
    if dt >= 0.9 {
        rates.clear();
        for (p, c) in &counts {
            let before = prev.get(p).copied().unwrap_or(0);
            rates.insert(*p, (c.saturating_sub(before)) as f32 / dt);
        }
        *t = now;
        *prev = counts;
    }
    rates.get(&pid).copied().filter(|f| *f > 0.5)
}

pub fn request_permission() {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let dom = std::env::var("USERDOMAIN").unwrap_or_default();
    let who = if dom.is_empty() { user } else { format!("{dom}\\{user}") };
    let cmd = format!("-NoProfile -WindowStyle Hidden -Command \"Add-LocalGroupMember -SID 'S-1-5-32-559' -Member '{}'\"", who.replace('\'', "''"));
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(None, w!("runas"), w!("powershell.exe"), &HSTRING::from(cmd), None, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
    }
}
