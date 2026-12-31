//! Bekçi: küçük ikinci süreç. Ada beklenmedik biçimde kapanırsa görev çubuğunu
//! ve masaüstü simgelerini geri getirir, çökmeyse Ada'yı yeniden açar.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

const ARG: &str = "--bekci";
const VIA: &str = "--bekci-ac";
const TRY: &str = "--sinama";
const TRY_OK: i32 = 42;
const ENV: &str = "ADA_COKME";

/// Tek kopya kilidi. `ADA_KOPYA` ile açılan deneme kopyası, kurulu Ada'yla çakışmaz.
pub fn mutex_name() -> HSTRING {
    let extra = std::env::var("ADA_KOPYA").map(|v| format!("_{v}")).unwrap_or_default();
    HSTRING::from(format!("Local\\Ada_DinamikAda_Tek{extra}"))
}

#[derive(Debug, PartialEq)]
enum Next {
    Nothing,
    Restore,
    Restart(u32),
    /// Üst üste çöküyor: geri getir, yeni kurulmuş sürümse bir öncekine dön.
    GiveUp,
}

/// Üst üste üç çökmeden sonra vazgeçilir; bir dakikadan uzun yaşadıysa sayaç sıfırlanır.
fn decide(code: u32, lived: Duration, before: u32) -> Next {
    if code == 0 {
        return Next::Nothing;
    }
    let crashed = code == 101 || code >= 0xC000_0000;
    let row = if lived > Duration::from_secs(60) { 0 } else { before };
    match crashed {
        true if row < 3 => Next::Restart(row + 1),
        true => Next::GiveUp,
        false => Next::Restore,
    }
}

fn crashes() -> u32 {
    std::env::var(ENV).ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// Bu açılış bir çökmeden sonra bekçi tarafından mı yapıldı?
pub fn reopened() -> bool {
    crashes() > 0
}

fn open(what: &str, pid: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = std::process::Command::new(exe).args([what, pid]).creation_flags(DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0).spawn();
}

/// Bekçi, hemen kapanan bir ara süreçle açılır; Ada "işlem ağacını sonlandır" ile
/// kapatılınca bekçi ağaçta görünmez, görev çubuğunu geri getirebilir.
pub fn start() {
    open(VIA, &std::process::id().to_string());
}

/// Yeni indirilen dosya bu bilgisayarda açılıyor mu ve beklenen sürüm mü?
pub fn try_exe(exe: &Path, version: &str) -> bool {
    let Ok(mut c) = std::process::Command::new(exe).args([TRY, version]).spawn() else { return false };
    let t = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(s)) => return s.code() == Some(TRY_OK),
            Ok(None) if t.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = c.kill();
                return false;
            }
        }
    }
}

/// Güncelleme açılamıyorsa eski dosyayı yerine koyar. Eski dosya, yeni sürüm 20 sn yaşayınca silinir.
fn roll_back(exe: &Path) -> bool {
    let (old, bad) = (exe.with_file_name("ada.old.exe"), exe.with_file_name("ada.bozuk.exe"));
    if !old.exists() {
        return false;
    }
    let _ = std::fs::remove_file(&bad);
    if std::fs::rename(exe, &bad).is_err() {
        return false;
    }
    let ok = std::fs::rename(&old, exe).is_ok();
    if !ok {
        let _ = std::fs::rename(&bad, exe);
    }
    ok
}

/// Süreç bekçi olarak açıldıysa işini yapar ve `true` döner.
pub fn run_if_guard() -> bool {
    let mut a = std::env::args().skip(1);
    let (what, val) = (a.next().unwrap_or_default(), a.next().unwrap_or_default());
    match what.as_str() {
        ARG => {
            if let Ok(pid) = val.parse() {
                watch(pid);
            }
        }
        VIA => open(ARG, &val),
        TRY => std::process::exit(if crate::updater::newer(&val, crate::updater::VERSION) { 1 } else { TRY_OK }),
        _ => return false,
    }
    true
}

fn another_running() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &mutex_name()) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

fn watch(pid: u32) {
    let code = unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return };
        // Bekçi günlerce yalnızca bekler; açılışta dokunduğu sayfaları geri verir.
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        let born = Instant::now();
        WaitForSingleObject(p, INFINITE);
        let mut code = 0u32;
        let _ = GetExitCodeProcess(p, &mut code);
        let _ = CloseHandle(p);
        (code, born.elapsed())
    };
    let next = decide(code.0, code.1, crashes());
    if next == Next::Nothing || another_running() {
        return;
    }
    let c = crate::config::Config::load();
    if c.dock_on && c.dock_hide_taskbar || c.taskbar_saved.is_some() {
        crate::dock::restore_taskbar(c.taskbar_saved);
    }
    if c.fences_on && c.fences_hide_icons {
        crate::fences::show_win_icons();
    }
    log(&format!("Ada kapandı, kod 0x{:X}, {} sn açık kaldı: {next:?}", code.0, code.1.as_secs()));
    let Ok(exe) = std::env::current_exe() else { return };
    let again = match next {
        Next::Restart(n) => n,
        Next::GiveUp if roll_back(&exe) => {
            log("Yeni sürüm açılamadı, bir öncekine dönüldü");
            0
        }
        _ => return,
    };
    std::thread::sleep(Duration::from_millis(600));
    let _ = std::process::Command::new(exe).env(ENV, again.to_string()).spawn();
}

/// `%APPDATA%\Ada\cokme.log` dosyasına bir satır ekler; dosya 64 KB'ı aşınca baştan başlar.
pub fn log(line: &str) {
    use std::io::Write;
    let p = crate::config::data_dir().join("cokme.log");
    let fresh = std::fs::metadata(&p).map(|m| m.len() > 65_536).unwrap_or(true);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!fresh).truncate(fresh).open(p) {
        let _ = writeln!(f, "{} v{} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn karar() {
        let (kisa, uzun) = (Duration::from_secs(5), Duration::from_secs(600));
        assert_eq!(decide(0, kisa, 0), Next::Nothing);
        // Görev Yöneticisi'nden sonlandırma: geri getir ama yeniden açma.
        assert_eq!(decide(1, uzun, 0), Next::Restore);
        assert_eq!(decide(0xC000_0409, kisa, 0), Next::Restart(1));
        assert_eq!(decide(0xC000_0005, kisa, 2), Next::Restart(3));
        assert_eq!(decide(0xC000_0005, kisa, 3), Next::GiveUp);
        assert_eq!(decide(0xC000_0005, uzun, 3), Next::Restart(1));
        // Oturum kapanırken Windows'un verdiği kod çökme değildir.
        assert_eq!(decide(0x4001_0004, uzun, 0), Next::Restore);
    }

    #[test]
    fn acilmayan_surum_geri_alinir() {
        let d = std::env::temp_dir().join(format!("ada-geri-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("ada.exe");
        std::fs::write(&exe, "yeni").unwrap();
        assert!(!roll_back(&exe));
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "yeni");
        std::fs::write(d.join("ada.old.exe"), "eski").unwrap();
        assert!(roll_back(&exe));
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "eski");
        assert_eq!(std::fs::read_to_string(d.join("ada.bozuk.exe")).unwrap(), "yeni");
        // Program olmayan dosya denemeyi geçemez.
        assert!(!try_exe(&exe, "1.0.0"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
