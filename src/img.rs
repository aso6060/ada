use windows::core::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::Foundation::GENERIC_WRITE;

pub fn wic() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

pub fn decode_file(wic: &IWICImagingFactory, path: &str, max: u32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let h = HSTRING::from(path);
        let dec = wic.CreateDecoderFromFilename(&h, None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut hh) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut hh).ok()?;
        if w == 0 || hh == 0 {
            return None;
        }
        let s = if max > 0 { (max as f32 / w.max(hh) as f32).min(1.0) } else { 1.0 };
        let (tw, th) = (((w as f32 * s).round() as u32).max(1), ((hh as f32 * s).round() as u32).max(1));
        let src: IWICBitmapSource = if s < 1.0 {
            let sc = wic.CreateBitmapScaler().ok()?;
            sc.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
            sc.cast().ok()?
        } else {
            frame.cast().ok()?
        };
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut buf = vec![0u8; (tw * th * 4) as usize];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut buf).ok()?;
        Some((tw, th, buf))
    }
}

pub fn save_png(path: &str, w: u32, h: u32, px: &[u8]) -> bool {
    unsafe {
        let Some(wic) = wic() else { return false };
        let f = || -> Result<()> {
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or(Error::from(windows::Win32::Foundation::E_FAIL))?;
            frame.Initialize(None)?;
            frame.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut fmt)?;
            if fmt == GUID_WICPixelFormat32bppBGRA {
                frame.WritePixels(h, w * 4, px)?;
            } else {
                let mut rgb = Vec::with_capacity((w * h * 3) as usize);
                for p in px.as_chunks::<4>().0 {
                    rgb.extend_from_slice(&p[..3]);
                }
                frame.WritePixels(h, w * 3, &rgb)?;
            }
            frame.Commit()?;
            enc.Commit()?;
            Ok(())
        };
        f().is_ok()
    }
}
