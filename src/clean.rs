//! Temizlik: yalnız yeniden oluşturulabilen dosyalar. Hiçbir şey sorulmadan silinmez.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::*;

pub const GROUPS: [(&str, &str); 5] = [
    ("Geçici dosyalar", "İki günden eski, kullanılmayan dosyalar."),
    ("Ekran kartı önbelleği", "Yeniden oluşur; oyunlar ilk açılışta biraz yavaş başlar."),
    ("Çökme raporları", "Kapanan programların bıraktığı kayıtlar."),
    ("Tarayıcı önbelleği", "Yeniden iner; oturumların açık kalır. Açık tarayıcı atlanır."),
    ("Geri dönüşüm kutusu", "Kalıcı silinir, geri alınamaz."),
];
const BIN: usize = 4;

#[derive(Clone, Default)]
pub struct State {
    pub busy: bool,
    pub scanned: bool,
    pub sizes: [u64; 5],
    pub freed: Option<u64>,
}

static ST: Mutex<State> = Mutex::new(State { busy: false, scanned: false, sizes: [0; 5], freed: None });

pub fn state() -> State {
    ST.lock().unwrap().clone()
}

/// Dosyaları gezer. Bağlantıların (junction, symlink) içine girmez: hedefleri başka yerdedir.
fn each(dir: &Path, min_age: Duration, f: &mut dyn FnMut(&Path, u64)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() {
            continue;
        }
        if t.is_dir() {
            each(&e.path(), min_age, f);
        } else if let Ok(m) = e.metadata() {
            let newest = [m.modified().ok(), m.created().ok(), m.accessed().ok().filter(|_| !min_age.is_zero())].into_iter().flatten().max();
            let old = min_age.is_zero() || newest.and_then(|n| SystemTime::now().duration_since(n).ok()).is_some_and(|a| a >= min_age);
            if old {
                f(&e.path(), m.len());
            }
        }
    }
}

fn dirs(group: usize) -> (Vec<PathBuf>, Duration) {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return (Vec::new(), Duration::ZERO) };
    let sub = |v: &[&str]| v.iter().map(|p| local.join(p)).filter(|p| p.is_dir()).collect::<Vec<_>>();
    match group {
        0 => (sub(&["Temp"]), Duration::from_secs(48 * 3600)),
        1 => (sub(&["D3DSCache", r"NVIDIA\DXCache", r"NVIDIA\GLCache", r"AMD\DxCache", r"AMD\DxcCache", r"AMD\VkCache"]), Duration::ZERO),
        2 => (sub(&["CrashDumps", r"Microsoft\Windows\WER\ReportArchive", r"Microsoft\Windows\WER\ReportQueue"]), Duration::ZERO),
        3 => {
            let mut v = Vec::new();
            for (root, exe) in [(r"Google\Chrome\User Data", "chrome.exe"), (r"BraveSoftware\Brave-Browser\User Data", "brave.exe"), (r"Microsoft\Edge\User Data", "msedge.exe")] {
                if crate::quick2::running(exe).is_some() {
                    continue;
                }
                for prof in std::fs::read_dir(local.join(root)).into_iter().flatten().flatten() {
                    v.extend(["Cache", "Code Cache", "GPUCache"].iter().map(|c| prof.path().join(c)).filter(|p| p.is_dir()));
                }
            }
            (v, Duration::ZERO)
        }
        _ => (Vec::new(), Duration::ZERO),
    }
}

fn bin_size() -> u64 {
    let mut i = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut i) }.map(|_| i.i64Size.max(0) as u64).unwrap_or(0)
}

fn measure(group: usize) -> u64 {
    if group == BIN {
        return bin_size();
    }
    let (list, age) = dirs(group);
    let mut n = 0;
    for d in list {
        each(&d, age, &mut |_, s| n += s);
    }
    n
}

fn remove(dirs: &[PathBuf], age: Duration) -> u64 {
    let mut freed = 0;
    for d in dirs {
        // Kullanımdaki dosya silinemez; hata verirse atlanır.
        each(d, age, &mut |p, s| {
            if std::fs::remove_file(p).is_ok() {
                freed += s;
            }
        });
    }
    freed
}

fn job(f: impl FnOnce() + Send + 'static) {
    {
        let mut s = ST.lock().unwrap();
        if s.busy {
            return;
        }
        s.busy = true;
    }
    std::thread::spawn(move || {
        f();
        ST.lock().unwrap().busy = false;
        crate::notify();
    });
}

pub fn scan() {
    job(|| {
        let sizes = std::array::from_fn(measure);
        let mut s = ST.lock().unwrap();
        s.sizes = sizes;
        s.scanned = true;
    });
}

pub fn run(pick: [bool; 5]) {
    job(move || {
        let mut freed = 0;
        for (i, _) in pick.iter().enumerate().filter(|p| *p.1) {
            if i == BIN {
                let n = bin_size();
                if n > 0 && unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }.is_ok() {
                    freed += n;
                }
            } else {
                let (list, age) = dirs(i);
                freed += remove(&list, age);
            }
        }
        let sizes = std::array::from_fn(measure);
        let mut s = ST.lock().unwrap();
        s.sizes = sizes;
        s.freed = Some(freed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yalniz_eski_dosyalar_silinir() {
        let root = std::env::temp_dir().join(format!("ada_temizlik_{}", std::process::id()));
        let (in_, out) = (root.join("ic"), root.join("dis"));
        std::fs::create_dir_all(in_.join("alt")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for p in [in_.join("yeni.txt"), in_.join("alt/eski.txt"), out.join("dokunma.txt")] {
            std::fs::write(&p, "12345").unwrap();
        }
        // Klasör bağlantısı: içindeki dosya başka yerde yaşar, silinmemeli.
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(in_.join("bag")).arg(&out).output().unwrap().status.success();
        assert!(made);
        // Yaş sınırı varken yeni dosyalar kalır.
        assert_eq!(remove(&[in_.clone()], Duration::from_secs(48 * 3600)), 0);
        assert!(in_.join("yeni.txt").exists() && in_.join("alt/eski.txt").exists());
        // Sınır yokken yalnız bu klasörün dosyaları gider.
        assert_eq!(remove(&[in_.clone()], Duration::ZERO), 10);
        assert!(out.join("dokunma.txt").exists());
        std::fs::remove_dir(in_.join("bag")).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
