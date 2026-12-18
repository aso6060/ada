use crate::{AppEvent, Shared};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Graphics::Imaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Image,
    Audio,
    Video,
    Pdf,
    Doc,
    Sheet,
    Slides,
    Other,
}

pub fn ext_of(p: &str) -> String {
    Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn kind_of(p: &str) -> Kind {
    match ext_of(p).as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "webp" | "heic" | "heif" | "ico" | "jfif" | "avif" => Kind::Image,
        "mp3" | "wav" | "m4a" | "flac" | "aac" | "wma" | "ogg" | "opus" | "aiff" => Kind::Audio,
        "mp4" | "mov" | "mkv" | "avi" | "wmv" | "webm" | "m4v" | "3gp" => Kind::Video,
        "pdf" => Kind::Pdf,
        "doc" | "docx" | "rtf" | "odt" | "txt" | "md" => Kind::Doc,
        "xls" | "xlsx" | "ods" | "csv" => Kind::Sheet,
        "ppt" | "pptx" | "odp" => Kind::Slides,
        _ => Kind::Other,
    }
}

pub fn targets(k: Kind) -> &'static [(&'static str, &'static str)] {
    match k {
        Kind::Image => &[("PNG", "png"), ("JPG", "jpg"), ("TIFF", "tiff"), ("BMP", "bmp"), ("Tek PDF", "pdf")],
        Kind::Audio => &[("MP3", "mp3"), ("M4A", "m4a"), ("WAV", "wav"), ("FLAC", "flac")],
        Kind::Video => &[("MP4", "mp4"), ("Küçük MP4", "mp4s"), ("Sadece ses", "mp3")],
        Kind::Pdf => &[("Word", "docx"), ("Metin", "txt"), ("Sayfa resimleri", "png")],
        Kind::Doc => &[("PDF", "pdf"), ("Word", "docx"), ("Metin", "txt"), ("RTF", "rtf"), ("Resimler", "png")],
        Kind::Sheet => &[("PDF", "pdf"), ("Excel", "xlsx"), ("CSV", "csv")],
        Kind::Slides => &[("PDF", "pdf"), ("PowerPoint", "pptx"), ("Resimler", "png")],
        Kind::Other => &[],
    }
}

pub fn kind_icon(k: Kind) -> char {
    match k {
        Kind::Image => '\u{EB9F}',
        Kind::Audio => '\u{E8D6}',
        Kind::Video => '\u{E714}',
        Kind::Pdf => '\u{EA90}',
        Kind::Doc => '\u{E8A5}',
        Kind::Sheet => '\u{E80A}',
        Kind::Slides => '\u{E7F4}',
        Kind::Other => '\u{E7C3}',
    }
}

pub fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut i = 1;
    while p.exists() {
        p = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    p
}

fn split(p: &str) -> (PathBuf, String) {
    let pp = Path::new(p);
    (pp.parent().map(Path::to_path_buf).unwrap_or_default(), pp.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "dosya".into()))
}

pub fn win_path(p: &str) -> HSTRING {
    HSTRING::from(p.replace('/', "\\"))
}

fn push(shared: &Shared, ev: AppEvent) {
    shared.events.lock().unwrap().push(ev);
    crate::notify();
}

pub fn start(shared: Arc<Shared>, files: Vec<String>, target: &'static str) {
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let kind = files.first().map(|f| kind_of(f)).unwrap_or(Kind::Other);
        let res: std::result::Result<PathBuf, String> = if kind == Kind::Image && target == "pdf" {
            images_to_pdf(&files)
        } else {
            let mut last = Err("Dönüştürülecek dosya yok".to_string());
            for f in &files {
                last = one(f, kind_of(f), target);
                if last.is_err() {
                    break;
                }
            }
            last
        };
        match res {
            Ok(p) => {
                let n = files.len();
                let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let body = if n > 1 { format!("{n} dosya · {name}") } else { name };
                push(&shared, AppEvent::Converted(body, p.to_string_lossy().to_string()));
            }
            Err(e) => push(&shared, AppEvent::Info(format!("Dönüştürülemedi: {e}"))),
        }
    });
}

fn one(src: &str, kind: Kind, target: &str) -> std::result::Result<PathBuf, String> {
    let (dir, stem) = split(src);
    match (kind, target) {
        (Kind::Image, t) => image(src, &unique(&dir, &stem, t), t),
        (Kind::Audio | Kind::Video, t) => media(src, &dir, &stem, t),
        (Kind::Pdf, "png") => pdf_pages(src, &dir, &stem),
        (Kind::Doc, "png") => {
            let tmp = std::env::temp_dir().join(format!("ada_{}.pdf", crate::stores::now_ts()));
            office(src, Kind::Doc, &tmp, "pdf")?;
            let r = pdf_pages(&tmp.to_string_lossy(), &dir, &stem);
            let _ = std::fs::remove_file(&tmp);
            r
        }
        (Kind::Pdf, t) => {
            let out = unique(&dir, &stem, t);
            office(src, Kind::Doc, &out, t).map(|_| out)
        }
        (k @ (Kind::Doc | Kind::Sheet | Kind::Slides), t) => {
            if t == "png" && k == Kind::Slides {
                let out = unique(&dir, &format!("{stem} {}", crate::i18n::tr("slaytlar")), "d");
                let out = out.with_extension("");
                office(src, k, &out, "png").map(|_| out)
            } else if t == "csv" {
                let out = unique(&dir, &stem, "csv");
                office(src, k, &out, "csv").map(|_| out)
            } else {
                let out = unique(&dir, &stem, t);
                office(src, k, &out, t).map(|_| out)
            }
        }
        _ => Err("Bu dosya türü desteklenmiyor".into()),
    }
}

fn encode(path: &Path, w: u32, h: u32, px: &[u8], fmt: &str) -> Result<()> {
    unsafe {
        let wic = crate::img::wic().ok_or(Error::from(windows::Win32::Foundation::E_FAIL))?;
        let container = match fmt {
            "jpg" | "jpeg" => GUID_ContainerFormatJpeg,
            "tiff" | "tif" => GUID_ContainerFormatTiff,
            "bmp" => GUID_ContainerFormatBmp,
            _ => GUID_ContainerFormatPng,
        };
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&container, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag = None;
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or(Error::from(windows::Win32::Foundation::E_FAIL))?;
        frame.Initialize(bag.as_ref())?;
        frame.SetSize(w, h)?;
        let alpha = container == GUID_ContainerFormatPng || container == GUID_ContainerFormatTiff;
        let mut pf = if alpha { GUID_WICPixelFormat32bppBGRA } else { GUID_WICPixelFormat24bppBGR };
        frame.SetPixelFormat(&mut pf)?;
        if pf == GUID_WICPixelFormat32bppBGRA {
            let mut v = px.to_vec();
            for p in v.as_chunks_mut::<4>().0 {
                let a = p[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            frame.WritePixels(h, w * 4, &v)?;
        } else {
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for p in px.as_chunks::<4>().0 {
                let ia = 255 - p[3] as u32;
                for c in &p[..3] {
                    rgb.push((*c as u32 + ia).min(255) as u8);
                }
            }
            frame.WritePixels(h, w * 3, &rgb)?;
        }
        frame.Commit()?;
        enc.Commit()?;
        Ok(())
    }
}

pub fn decode(src: &str, max: u32) -> Option<(u32, u32, Vec<u8>)> {
    let wic = crate::img::wic()?;
    crate::img::decode_file(&wic, src, max)
}

fn image(src: &str, out: &Path, fmt: &str) -> std::result::Result<PathBuf, String> {
    let (w, h, px) = decode(src, 0).ok_or("Resim okunamadı")?;
    encode(out, w, h, &px, fmt).map_err(|e| e.message().to_string())?;
    Ok(out.to_path_buf())
}

pub fn save_image(out: &Path, w: u32, h: u32, px: &[u8], fmt: &str) -> bool {
    encode(out, w, h, px, fmt).is_ok()
}

fn images_to_pdf(files: &[String]) -> std::result::Result<PathBuf, String> {
    let (dir, stem) = split(&files[0]);
    let out = unique(&dir, if files.len() > 1 { "Resimler" } else { &stem }, "pdf");
    let mut pages = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let Some((w, h, px)) = decode(f, 2600) else { continue };
        let tmp = std::env::temp_dir().join(format!("ada_pdf_{}_{i}.jpg", std::process::id()));
        if encode(&tmp, w, h, &px, "jpg").is_ok() {
            if let Ok(b) = std::fs::read(&tmp) {
                pages.push((w, h, b));
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }
    if pages.is_empty() {
        return Err("Resimler okunamadı".into());
    }
    std::fs::write(&out, pdf_from_jpegs(&pages)).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn pdf_from_jpegs(pages: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut b: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs: Vec<usize> = Vec::new();
    let n = pages.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    offs.push(b.len());
    b.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offs.push(b.len());
    b.extend_from_slice(format!("2 0 obj\n<< /Type /Pages /Kids [{}] /Count {n} >>\nendobj\n", kids.join(" ")).as_bytes());
    for (i, (w, h, jpg)) in pages.iter().enumerate() {
        let (po, co, io) = (3 + i * 3, 4 + i * 3, 5 + i * 3);
        let (pw, ph) = (*w as f32 * 72.0 / 150.0, *h as f32 * 72.0 / 150.0);
        offs.push(b.len());
        b.extend_from_slice(
            format!("{po} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 {io} 0 R >> >> /Contents {co} 0 R >>\nendobj\n").as_bytes(),
        );
        let content = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q");
        offs.push(b.len());
        b.extend_from_slice(format!("{co} 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n", content.len()).as_bytes());
        offs.push(b.len());
        b.extend_from_slice(
            format!("{io} 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpg.len()).as_bytes(),
        );
        b.extend_from_slice(jpg);
        b.extend_from_slice(b"\nendstream\nendobj\n");
    }
    let xref = b.len();
    b.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).as_bytes());
    for o in &offs {
        b.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    b.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len() + 1).as_bytes());
    b
}

fn media(src: &str, dir: &Path, stem: &str, target: &str) -> std::result::Result<PathBuf, String> {
    use windows::Media::MediaProperties::*;
    use windows::Media::Transcoding::*;
    use windows::Storage::*;
    let run = || -> Result<PathBuf> {
        let file = StorageFile::GetFileFromPathAsync(&win_path(src))?.get()?;
        let folder = StorageFolder::GetFolderFromPathAsync(&win_path(&dir.to_string_lossy()))?.get()?;
        let (ext, profile) = match target {
            "mp3" => ("mp3", MediaEncodingProfile::CreateMp3(AudioEncodingQuality::High)?),
            "m4a" => ("m4a", MediaEncodingProfile::CreateM4a(AudioEncodingQuality::High)?),
            "wav" => ("wav", MediaEncodingProfile::CreateWav(AudioEncodingQuality::High)?),
            "flac" => ("flac", MediaEncodingProfile::CreateFlac(AudioEncodingQuality::High)?),
            "mp4s" => ("mp4", MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD720p)?),
            _ => ("mp4", MediaEncodingProfile::CreateMp4(VideoEncodingQuality::Auto)?),
        };
        let name = if target == "mp4s" { format!("{stem} {}.{ext}", crate::i18n::tr("küçük")) } else { format!("{stem}.{ext}") };
        let out = folder.CreateFileAsync(&HSTRING::from(name), CreationCollisionOption::GenerateUniqueName)?.get()?;
        let path = PathBuf::from(out.Path()?.to_string());
        let tr = MediaTranscoder::new()?;
        tr.SetHardwareAccelerationEnabled(true)?;
        let prep = tr.PrepareFileTranscodeAsync(&file, &out, &profile)?.get()?;
        if !prep.CanTranscode()? {
            let _ = out.DeleteAsync(StorageDeleteOption::PermanentDelete).and_then(|o| o.get());
            return Err(Error::new(windows::Win32::Foundation::E_FAIL, "Bu dosya oynatılamıyor ya da biçimi desteklenmiyor"));
        }
        prep.TranscodeAsync()?.get()?;
        Ok(path)
    };
    run().map_err(|e| {
        let m = e.message().to_string();
        if m.is_empty() {
            "Dosya dönüştürülemedi".to_string()
        } else {
            m
        }
    })
}

fn pdf_pages(src: &str, dir: &Path, stem: &str) -> std::result::Result<PathBuf, String> {
    use windows::Data::Pdf::*;
    use windows::Storage::*;
    let run = || -> Result<PathBuf> {
        let file = StorageFile::GetFileFromPathAsync(&win_path(src))?.get()?;
        let doc = PdfDocument::LoadFromFileAsync(&file)?.get()?;
        let sub = unique(dir, &format!("{stem} {}", crate::i18n::tr("sayfalar")), "x").with_extension("");
        std::fs::create_dir_all(&sub).map_err(|_| Error::from(windows::Win32::Foundation::E_ACCESSDENIED))?;
        let folder = StorageFolder::GetFolderFromPathAsync(&win_path(&sub.to_string_lossy()))?.get()?;
        for i in 0..doc.PageCount()? {
            let page = doc.GetPage(i)?;
            let size = page.Size()?;
            let out = folder.CreateFileAsync(&HSTRING::from(format!("{} {:03}.png", stem, i + 1)), CreationCollisionOption::ReplaceExisting)?.get()?;
            let stream = out.OpenAsync(FileAccessMode::ReadWrite)?.get()?;
            let opts = PdfPageRenderOptions::new()?;
            opts.SetDestinationWidth((size.Width * 2.0).max(800.0) as u32)?;
            page.RenderWithOptionsToStreamAsync(&stream, &opts)?.get()?;
            let _ = stream.Close();
        }
        Ok(sub)
    };
    run().map_err(|e| if e.message().is_empty() { "PDF okunamadı (parolalı olabilir)".to_string() } else { e.message().to_string() })
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn soffice() -> Option<PathBuf> {
    for base in [std::env::var_os("ProgramFiles"), std::env::var_os("ProgramFiles(x86)")].into_iter().flatten() {
        let p = PathBuf::from(base).join("LibreOffice").join("program").join("soffice.exe");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn run_ps(script: &str) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(0x0800_0000)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn office(src: &str, kind: Kind, out: &Path, target: &str) -> std::result::Result<(), String> {
    let s = ps_quote(src);
    let o = ps_quote(&out.to_string_lossy());
    let script = match (kind, target) {
        (Kind::Sheet, "csv") => format!(
            "$ErrorActionPreference='Stop';$x=New-Object -ComObject Excel.Application;$x.DisplayAlerts=$false;try{{$b=$x.Workbooks.Open({s},0,$true);$base={o};$base=$base.Substring(0,$base.Length-4);$i=0;foreach($sh in $b.Worksheets){{$i++;$sh.Copy();$n=$x.ActiveWorkbook;$f=if($b.Worksheets.Count -gt 1){{$base+' - '+$sh.Name+'.csv'}}else{{$base+'.csv'}};$n.SaveAs($f,6);$n.Close($false)}};$b.Close($false)}}finally{{$x.Quit()}}"
        ),
        (Kind::Sheet, t) => {
            let act = if t == "pdf" { format!("$b.ExportAsFixedFormat(0,{o})") } else { format!("$b.SaveAs({o},51)") };
            format!("$ErrorActionPreference='Stop';$x=New-Object -ComObject Excel.Application;$x.DisplayAlerts=$false;try{{$b=$x.Workbooks.Open({s},0,$true);{act};$b.Close($false)}}finally{{$x.Quit()}}")
        }
        (Kind::Slides, t) => {
            let code = match t {
                "pdf" => 32,
                "png" => 18,
                _ => 24,
            };
            format!("$ErrorActionPreference='Stop';$p=New-Object -ComObject PowerPoint.Application;try{{$d=$p.Presentations.Open({s},$true,$false,$false);$d.SaveAs({o},{code});$d.Close()}}finally{{$p.Quit()}}")
        }
        (_, t) => {
            let code = match t {
                "pdf" => 17,
                "docx" => 16,
                "txt" => 7,
                "rtf" => 6,
                _ => 16,
            };
            format!("$ErrorActionPreference='Stop';$w=New-Object -ComObject Word.Application;$w.Visible=$false;$w.DisplayAlerts=0;try{{$d=$w.Documents.Open({s},$false,$true,$false);$d.SaveAs2({o},{code});$d.Close($false)}}finally{{$w.Quit()}}")
        }
    };
    if run_ps(&script) && (out.exists() || (kind == Kind::Sheet && target == "csv")) {
        return Ok(());
    }
    let Some(so) = soffice() else { return Err("Microsoft Office ya da LibreOffice gerekli".into()) };
    let filter = match (kind, target) {
        (_, "txt") => "txt:Text",
        (Kind::Pdf, "docx") => "docx:MS Word 2007 XML",
        (_, "docx") => "docx",
        (_, "rtf") => "rtf",
        (_, "xlsx") => "xlsx",
        (_, "pptx") => "pptx",
        (_, "csv") => "csv",
        _ => "pdf",
    };
    let tmpdir = std::env::temp_dir().join(format!("ada_lo_{}", crate::stores::now_ts()));
    let _ = std::fs::create_dir_all(&tmpdir);
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(so);
    if kind == Kind::Pdf {
        cmd.arg("--infilter=writer_pdf_import");
    }
    let ok = cmd
        .args(["--headless", "--convert-to", filter, "--outdir"])
        .arg(&tmpdir)
        .arg(src)
        .creation_flags(0x0800_0000)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let produced = std::fs::read_dir(&tmpdir).ok().and_then(|mut d| d.next()).and_then(|e| e.ok()).map(|e| e.path());
    let res = match (ok, produced) {
        (true, Some(p)) => std::fs::copy(&p, out).map(|_| ()).map_err(|e| e.to_string()),
        _ => Err("Dosya açılamadı (parolalı ya da bozuk olabilir)".into()),
    };
    let _ = std::fs::remove_dir_all(&tmpdir);
    res
}
