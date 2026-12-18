use crate::capture::Shot;
use crate::{notify, AppEvent, Shared};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use windows::core::*;

fn ocr_blocking(s: &Shot) -> Result<String> {
    use windows::Graphics::Imaging::*;
    use windows::Media::Ocr::OcrEngine;
    let (w, h, px) = if s.h < 120 {
        let k = 3u32;
        let (nw, nh) = (s.w * k, s.h * k);
        let mut out = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let si = (((y / k) * s.w + x / k) * 4) as usize;
                let di = ((y * nw + x) * 4) as usize;
                out[di..di + 4].copy_from_slice(&s.px[si..si + 4]);
            }
        }
        (nw, nh, out)
    } else {
        (s.w, s.h, s.px.clone())
    };
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let buf = windows::Security::Cryptography::CryptographicBuffer::CreateFromByteArray(&px)?;
    let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buf, BitmapPixelFormat::Bgra8, w as i32, h as i32, BitmapAlphaMode::Premultiplied)?;
    let res = engine.RecognizeAsync(&bmp)?.get()?;
    let mut lines = Vec::new();
    for l in res.Lines()? {
        lines.push(l.Text()?.to_string());
    }
    Ok(lines.join("\n"))
}

pub fn ocr(shared: Arc<Shared>, s: Shot) {
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        let text = ocr_blocking(&s).unwrap_or_default();
        shared.events.lock().unwrap().push(AppEvent::OcrDone(text));
        notify();
    });
}

pub fn ocr_languages() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(list) = windows::Media::Ocr::OcrEngine::AvailableRecognizerLanguages() {
        for l in list {
            if let Ok(n) = l.DisplayName() {
                v.push(n.to_string());
            }
        }
    }
    v
}

pub fn qr_decode(s: &Shot) -> Option<String> {
    let (w, h) = (s.w as usize, s.h as usize);
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let i = (y * w + x) * 4;
        let (b, g, r) = (s.px[i] as u32, s.px[i + 1] as u32, s.px[i + 2] as u32);
        ((r * 30 + g * 59 + b * 11) / 100) as u8
    });
    for g in img.detect_grids() {
        if let Ok((_, content)) = g.decode() {
            return Some(content);
        }
    }
    None
}

pub fn qr_encode(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let w = code.width();
    let cells = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
    Some((w, cells))
}

pub struct Recorder {
    pub started: Instant,
    stop: Arc<AtomicBool>,
}

impl Recorder {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub fn videos_dir() -> std::path::PathBuf {
    let base = crate::search::known(&windows::Win32::UI::Shell::FOLDERID_Videos).unwrap_or_else(|| std::path::PathBuf::from("."));
    let d = base.join("Ada");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn capture_supported() -> bool {
    windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

pub fn start_recording(shared: Arc<Shared>, monitor: windows::Win32::Graphics::Gdi::HMONITOR, audio: bool) -> Recorder {
    let stop = Arc::new(AtomicBool::new(false));
    let st = stop.clone();
    let hm = monitor.0 as isize;
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        let name = chrono::Local::now().format("%Y-%m-%d %H.%M.%S.mp4");
        let name = format!("{} {name}", crate::i18n::tr("Ekran kaydı"));
        let path = videos_dir().join(name).to_string_lossy().to_string();
        let res = unsafe { record(windows::Win32::Graphics::Gdi::HMONITOR(hm as _), &path, audio, &st) };
        let out = match res {
            Ok(()) => Some(path),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                shared.events.lock().unwrap().push(AppEvent::Info(format!("Kayıt başarısız: {}", e.message())));
                None
            }
        };
        shared.events.lock().unwrap().push(AppEvent::RecDone(out));
        notify();
    });
    Recorder { started: Instant::now(), stop }
}

fn qpc_100ns() -> i64 {
    use windows::Win32::System::Performance::*;
    let (mut c, mut f) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    ((c as i128 * 10_000_000) / f.max(1) as i128) as i64
}

struct Loopback {
    client: windows::Win32::Media::Audio::IAudioClient,
    cap: windows::Win32::Media::Audio::IAudioCaptureClient,
    rate: u32,
    channels: u16,
    float: bool,
    bits: u16,
}

unsafe fn loopback() -> Option<Loopback> {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
    let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).ok()?;
    let fmt = client.GetMixFormat().ok()?;
    let f = *fmt;
    let mut float = f.wFormatTag == 3;
    if f.wFormatTag == 0xFFFE {
        let ext = *(fmt as *const WAVEFORMATEXTENSIBLE);
        let sub = ext.SubFormat;
        float = sub == windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    }
    let (rate, channels, bits) = (f.nSamplesPerSec, f.nChannels, f.wBitsPerSample);
    let ok = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 10_000_000, 0, fmt, None).is_ok();
    CoTaskMemFree(Some(fmt as *const _));
    if !ok || !(rate == 44100 || rate == 48000) || (!float && bits != 16) {
        return None;
    }
    let cap: IAudioCaptureClient = client.GetService().ok()?;
    client.Start().ok()?;
    Some(Loopback { client, cap, rate, channels, float, bits })
}

unsafe fn record(hmon: windows::Win32::Graphics::Gdi::HMONITOR, path: &str, want_audio: bool, stop: &AtomicBool) -> Result<()> {
    use windows::Graphics::Capture::*;
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::WinRT::Direct3D11::*;
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

    let mut dev: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;
    D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, None, D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
    let dev = dev.ok_or_else(|| Error::from(windows::Win32::Foundation::E_FAIL))?;
    let ctx = ctx.ok_or_else(|| Error::from(windows::Win32::Foundation::E_FAIL))?;
    let dxgi: IDXGIDevice = dev.cast()?;
    let wdev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = interop.CreateForMonitor(hmon)?;
    let size = item.Size()?;
    let (w, h) = ((size.Width as u32) & !1, (size.Height as u32) & !1);
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&wdev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsCursorCaptureEnabled(true);
    let _ = session.SetIsBorderRequired(false);

    MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 2)?;
    let attrs = attrs.ok_or_else(|| Error::from(windows::Win32::Foundation::E_FAIL))?;
    attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &attrs)?;
    let fps = 30u32;
    let size64 = ((w as u64) << 32) | h as u64;
    let vout = MFCreateMediaType()?;
    vout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    vout.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
    vout.SetUINT32(&MF_MT_AVG_BITRATE, (w * h * fps / 8).clamp(4_000_000, 24_000_000))?;
    vout.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    vout.SetUINT64(&MF_MT_FRAME_SIZE, size64)?;
    vout.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)?;
    vout.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
    let vs = writer.AddStream(&vout)?;
    let vin = MFCreateMediaType()?;
    vin.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    vin.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
    vin.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    vin.SetUINT64(&MF_MT_FRAME_SIZE, size64)?;
    vin.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)?;
    vin.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
    vin.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
    writer.SetInputMediaType(vs, &vin, None)?;

    let mut audio = if want_audio { loopback() } else { None };
    let mut astream = 0u32;
    if let Some(a) = &audio {
        let aout = MFCreateMediaType()?;
        aout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        aout.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        aout.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        aout.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, a.rate)?;
        aout.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        aout.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24000)?;
        let ain = MFCreateMediaType()?;
        ain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        ain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        ain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        ain.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, a.rate)?;
        ain.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        ain.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        ain.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, a.rate * 4)?;
        match writer.AddStream(&aout).and_then(|s| writer.SetInputMediaType(s, &ain, None).map(|_| s)) {
            Ok(s) => astream = s,
            Err(_) => audio = None,
        }
    }
    writer.BeginWriting()?;

    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.Width as u32,
        Height: size.Height as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    dev.CreateTexture2D(&desc, None, Some(&mut staging))?;
    let staging = staging.ok_or_else(|| Error::from(windows::Win32::Foundation::E_FAIL))?;

    session.StartCapture()?;
    let t0 = qpc_100ns();
    let frame_dur = 10_000_000i64 / fps as i64;
    let mut last_v: i64 = -frame_dur;
    let mut a_written: u64 = 0;
    let row = (w * 4) as usize;
    let mut pcm: Vec<i16> = Vec::new();
    while !stop.load(Ordering::Acquire) {
        if let Ok(frame) = pool.TryGetNextFrame() {
            let t = frame.SystemRelativeTime().map(|x| x.Duration).unwrap_or_else(|_| qpc_100ns()) - t0;
            if t >= last_v + frame_dur - 20_000 && t >= 0 {
                let surf = frame.Surface()?;
                let access: IDirect3DDxgiInterfaceAccess = surf.cast()?;
                let tex: ID3D11Texture2D = access.GetInterface()?;
                ctx.CopyResource(&staging, &tex);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                let buf = MFCreateMemoryBuffer((row * h as usize) as u32)?;
                let mut p: *mut u8 = std::ptr::null_mut();
                buf.Lock(&mut p, None, None)?;
                for y in 0..h as usize {
                    std::ptr::copy_nonoverlapping((map.pData as *const u8).add(y * map.RowPitch as usize), p.add(y * row), row);
                }
                buf.Unlock()?;
                ctx.Unmap(&staging, 0);
                buf.SetCurrentLength((row * h as usize) as u32)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buf)?;
                sample.SetSampleTime(t)?;
                sample.SetSampleDuration(frame_dur)?;
                writer.WriteSample(vs, &sample)?;
                last_v = t;
            }
        }
        if let Some(a) = &audio {
            pcm.clear();
            loop {
                let n = a.cap.GetNextPacketSize().unwrap_or(0);
                if n == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if a.cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                    break;
                }
                let ch = a.channels as usize;
                let silent = flags & 2 != 0;
                for i in 0..frames as usize {
                    for c in 0..2 {
                        let src = c.min(ch - 1);
                        let v = if silent {
                            0
                        } else if a.float {
                            let f = *(data as *const f32).add(i * ch + src);
                            (f.clamp(-1.0, 1.0) * 32767.0) as i16
                        } else {
                            *(data as *const i16).add(i * ch + src)
                        };
                        pcm.push(v);
                    }
                }
                let _ = a.cap.ReleaseBuffer(frames);
                let _ = a.bits;
            }
            let now_frames = ((qpc_100ns() - t0).max(0) as u64 * a.rate as u64) / 10_000_000;
            let have = a_written + (pcm.len() / 2) as u64;
            if now_frames > have + (a.rate as u64 / 10) {
                pcm.extend(std::iter::repeat_n(0i16, ((now_frames - have) * 2) as usize));
            }
            if !pcm.is_empty() {
                let bytes = pcm.len() * 2;
                let buf = MFCreateMemoryBuffer(bytes as u32)?;
                let mut p: *mut u8 = std::ptr::null_mut();
                buf.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, bytes);
                buf.Unlock()?;
                buf.SetCurrentLength(bytes as u32)?;
                let frames = (pcm.len() / 2) as u64;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buf)?;
                sample.SetSampleTime((a_written * 10_000_000 / a.rate as u64) as i64)?;
                sample.SetSampleDuration((frames * 10_000_000 / a.rate as u64) as i64)?;
                writer.WriteSample(astream, &sample)?;
                a_written += frames;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = session.Close();
    let _ = pool.Close();
    if let Some(a) = &audio {
        let _ = a.client.Stop();
    }
    if last_v < 0 {
        return Err(Error::new(windows::Win32::Foundation::E_FAIL, "Görüntü alınamadı"));
    }
    writer.Finalize()?;
    let _ = MFShutdown();
    Ok(())
}
