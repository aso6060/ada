use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};

pub type Rect = D2D_RECT_F;
pub type Color = D2D1_COLOR_F;

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { left: x, top: y, right: x + w, bottom: y + h }
}

pub fn rgba(c: [f32; 3], a: f32) -> Color {
    Color { r: c[0], g: c[1], b: c[2], a }
}

pub fn inset(r: Rect, d: f32) -> Rect {
    Rect { left: r.left + d, top: r.top + d, right: r.right - d, bottom: r.bottom - d }
}

pub fn contains(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom
}

pub fn intersect(a: Rect, b: Rect) -> Rect {
    Rect { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Single,
    Wrap,
    Icon,
    Emoji,
    Symbol,
    Plain,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub const FONT: &str = "Segoe UI Variable Text";
pub const ICONS: &str = "Segoe Fluent Icons";

pub struct Gfx {
    hwnd: HWND,
    device: ID3D11Device,
    lost: bool,
    fails: u8,
    retry_at: Option<Instant>,
    born: Instant,
    pub swapchain: IDXGISwapChain2,
    pub frame_wait: HANDLE,
    pub dc: ID2D1DeviceContext,
    pub factory: ID2D1Factory1,
    dwrite: IDWriteFactory,
    dcomp: IDCompositionDevice,
    target: Option<IDCompositionTarget>,
    visual: IDCompositionVisual,
    brush: ID2D1SolidColorBrush,
    round_stroke: Option<ID2D1StrokeStyle>,
    formats: HashMap<(u32, u32, Align, Kind), IDWriteTextFormat>,
    widths: HashMap<(u64, u32, u32), f32>,
    pub wic: Option<IWICImagingFactory>,
    pub px_w: u32,
    pub px_h: u32,
    pub dpi: f32,
    pub alpha: f32,
    pub sync: u32,
}

const SC_FLAGS: u32 = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32;

fn device_lost(c: HRESULT) -> bool {
    [D2DERR_RECREATE_TARGET, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DRIVER_INTERNAL_ERROR].contains(&c)
}

/// Bütün pencereler tek ekran kartı aygıtını paylaşır. Her pencere kendi
/// aygıtını açınca sürücü her biri için ayrı iş parçacıkları ve bellek ayırıyordu.
#[derive(Clone)]
struct Dev {
    device: ID3D11Device,
    dxgi: IDXGIDevice,
    dxgi_factory: IDXGIFactory2,
    factory: ID2D1Factory1,
    d2d: ID2D1Device,
    dcomp: IDCompositionDevice,
    dwrite: IDWriteFactory,
    wic: Option<IWICImagingFactory>,
}

// Süreç kapanırken kendiliğinden bırakılırsa sürücü kilitlenebiliyor; bu yüzden
// yalnızca `shutdown` bırakır.
thread_local! {
    static DEV: RefCell<Option<ManuallyDrop<Dev>>> = const { RefCell::new(None) };
}

impl Dev {
    fn create() -> Result<Self> {
        unsafe {
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
            let open = |kind, flags| -> Result<ID3D11Device> {
                let mut d: Option<ID3D11Device> = None;
                D3D11CreateDevice(None, kind, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut d), None, None)?;
                d.ok_or_else(|| E_FAIL.into())
            };
            let device = open(D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS)
                .or_else(|_| open(D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_BGRA_SUPPORT))
                .or_else(|_| open(D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT))?;
            let dxgi: IDXGIDevice = device.cast()?;
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            // DXGI fabrikası, silinmeyi bekleyen bir yüzey varken bırakılırsa süreci 0x87A ile
            // kapatıyor. Birer başvuru hiç bırakılmaz; kapanış sırası ne olursa olsun çökmez.
            std::mem::forget(dxgi_factory.clone());
            if let Ok(f) = dxgi.GetAdapter().and_then(|a| a.GetParent::<IDXGIFactory>()) {
                std::mem::forget(f);
            }
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&D2D1_FACTORY_OPTIONS::default()))?;
            Ok(Self {
                d2d: factory.CreateDevice(&dxgi)?,
                dcomp: DCompositionCreateDevice(&dxgi)?,
                dxgi_factory,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok(),
                device,
                dxgi,
                factory,
            })
        }
    }

    fn current() -> Result<Self> {
        DEV.with(|c| {
            let mut c = c.borrow_mut();
            if let Some(d) = c.as_ref() {
                if unsafe { d.device.GetDeviceRemovedReason() }.is_ok() {
                    return Ok(Dev::clone(d));
                }
            }
            if let Some(old) = c.take() {
                drop(ManuallyDrop::into_inner(old));
            }
            let d = Dev::create()?;
            *c = Some(ManuallyDrop::new(d.clone()));
            Ok(d)
        })
    }
}

/// Paylaşılan aygıtı bırakır. Bütün pencereler kapandıktan sonra çağrılmalı.
pub fn shutdown() {
    if let Some(d) = DEV.with(|c| c.borrow_mut().take()) {
        drop(ManuallyDrop::into_inner(d));
    }
}

/// Uzun süre boşta kalınca çizim önbelleklerini Windows'a geri verir.
pub fn trim() {
    DEV.with(|c| {
        if let Some(d) = c.borrow().as_ref() {
            unsafe {
                d.d2d.ClearResources(0);
                if let Ok(x) = d.dxgi.cast::<IDXGIDevice3>() {
                    x.Trim();
                }
            }
        }
    });
    unsafe {
        // HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: 1, Flags: 0 }
        let info = [1u32, 0u32];
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some(&info as *const _ as *const _), std::mem::size_of_val(&info));
    }
}

// Ekran kartı nesneleri sırayla bırakılmalı: hedef yüzey swapchain'den sonra
// serbest kalırsa DXGI süreci 0x87A istisnasıyla sonlandırıyor.
impl Drop for Gfx {
    fn drop(&mut self) {
        self.release();
        unsafe {
            let _ = CloseHandle(self.frame_wait);
        }
    }
}

impl Gfx {
    pub fn new(hwnd: HWND, px_w: u32, px_h: u32, dpi: f32) -> Result<Self> {
        unsafe {
            let dev = Dev::current()?;
            let Dev { device, dxgi, dxgi_factory, factory, d2d, dcomp, dwrite, wic } = dev;

            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: px_w,
                Height: px_h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: SC_FLAGS,
                ..Default::default()
            };
            let sc1 = dxgi_factory.CreateSwapChainForComposition(&dxgi, &desc, None)?;
            let swapchain: IDXGISwapChain2 = sc1.cast()?;
            swapchain.SetMaximumFrameLatency(1)?;
            let frame_wait = swapchain.GetFrameLatencyWaitableObject();

            let dc = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = dcomp.CreateVisual()?;
            visual.SetContent(&swapchain)?;
            target.SetRoot(&visual)?;
            dcomp.Commit()?;

            let brush = dc.CreateSolidColorBrush(&Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?;
            let rprops = D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, ..Default::default() };
            let round_stroke = { let f: &ID2D1Factory = &factory; f }.CreateStrokeStyle(&rprops, None).ok();

            let mut g = Self {
                hwnd,
                device,
                lost: false,
                fails: 0,
                retry_at: None,
                born: Instant::now(),
                swapchain,
                frame_wait,
                dc,
                factory,
                dwrite,
                dcomp,
                target: Some(target),
                visual,
                brush,
                round_stroke,
                formats: HashMap::new(),
                widths: HashMap::with_capacity(256),
                wic,
                px_w,
                px_h,
                dpi,
                alpha: 1.0,
                sync: 1,
            };
            g.bind_target()?;
            Ok(g)
        }
    }

    fn release(&mut self) {
        unsafe {
            self.dc.SetTarget(None);
            if let Some(t) = self.target.take() {
                let _ = self.visual.SetContent(None);
                let _ = t.SetRoot(None);
                drop(t);
                let _ = self.dcomp.Commit();
            }
            if let Ok(ctx) = self.device.GetImmediateContext() {
                ctx.ClearState();
                ctx.Flush();
            }
        }
    }

    pub fn is_lost(&self) -> bool {
        self.lost || unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    /// Ekran kartı sıfırlandıysa her şeyi yeniden kurar. `true` dönerse eski
    /// bitmap'ler geçersizdir; çağıran onları atıp yeniden çizmelidir.
    pub fn recover(&mut self) -> bool {
        if !self.is_lost() || self.retry_at.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            return false;
        }
        let again = self.born.elapsed() < Duration::from_secs(10);
        self.lost = true;
        self.retry_at = Some(Instant::now());
        self.release();
        if again {
            // Aynı aygıtla kurulan pencere hemen yine bozulduysa sorun aygıttadır.
            shutdown();
        }
        let Ok(mut g) = Gfx::new(self.hwnd, self.px_w, self.px_h, self.dpi) else { return false };
        g.sync = self.sync;
        *self = g;
        true
    }

    fn bind_target(&mut self) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: self.dpi,
                dpiY: self.dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bmp = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.dc.SetTarget(&bmp);
            self.dc.SetDpi(self.dpi, self.dpi);
        }
        Ok(())
    }

    pub fn resize(&mut self, px_w: u32, px_h: u32, dpi: f32) -> Result<()> {
        if px_w == self.px_w && px_h == self.px_h && dpi == self.dpi {
            return Ok(());
        }
        unsafe {
            self.dc.SetTarget(None);
            if let Err(e) = self.swapchain.ResizeBuffers(2, px_w, px_h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(SC_FLAGS as i32)) {
                self.lost |= device_lost(e.code());
                let _ = self.bind_target();
                return Err(e);
            }
        }
        self.px_w = px_w;
        self.px_h = px_h;
        self.dpi = dpi;
        self.bind_target()
    }

    pub fn begin(&mut self) {
        unsafe {
            self.dc.BeginDraw();
            self.dc.Clear(Some(&Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        self.alpha = 1.0;
    }

    pub fn end(&mut self) -> Result<()> {
        let r = unsafe { self.dc.EndDraw(None, None).and_then(|_| self.swapchain.Present(self.sync, DXGI_PRESENT(0)).ok()) };
        match &r {
            Ok(_) => self.fails = 0,
            Err(e) => {
                self.fails = self.fails.saturating_add(1);
                self.lost |= device_lost(e.code()) || self.fails >= 3;
            }
        }
        r
    }

    fn set(&self, c: Color) {
        unsafe {
            self.brush.SetColor(&Color { a: c.a * self.alpha, ..c });
        }
    }

    pub fn fill_rr(&self, r: Rect, radius: f32, c: Color) {
        self.set(c);
        unsafe {
            self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush);
        }
    }

    pub fn stroke_rr(&self, r: Rect, radius: f32, c: Color, w: f32) {
        self.set(c);
        unsafe {
            self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush, w, None);
        }
    }

    /// Yüzeyde saydam delik açar; altındaki canlı pencere görüntüsü oradan görünür.
    pub fn punch(&self, r: Rect, radius: f32) {
        unsafe {
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.brush.SetColor(&Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
            self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush);
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }

    pub fn fill_rect(&self, r: Rect, c: Color) {
        self.set(c);
        unsafe { self.dc.FillRectangle(&r, &self.brush) }
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, c: Color) {
        self.set(c);
        unsafe {
            self.dc.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &self.brush);
        }
    }

    pub fn ring(&self, cx: f32, cy: f32, r: f32, c: Color, w: f32) {
        self.set(c);
        unsafe {
            self.dc.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &self.brush, w, None);
        }
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        self.set(c);
        unsafe {
            self.dc.DrawLine(D2D_POINT_2F { x: x0, y: y0 }, D2D_POINT_2F { x: x1, y: y1 }, &self.brush, w, None);
        }
    }

    pub fn polyline(&self, pts: &[(f32, f32)], c: Color, w: f32) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geo.Open() else { return };
            sink.BeginFigure(D2D_POINT_2F { x: pts[0].0, y: pts[0].1 }, D2D1_FIGURE_BEGIN_HOLLOW);
            for p in &pts[1..] {
                sink.AddLine(D2D_POINT_2F { x: p.0, y: p.1 });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.set(c);
            self.dc.DrawGeometry(&geo, &self.brush, w, None);
        }
    }

    pub fn polygon(&self, pts: &[(f32, f32)], c: Color) {
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geo.Open() else { return };
            sink.BeginFigure(D2D_POINT_2F { x: pts[0].0, y: pts[0].1 }, D2D1_FIGURE_BEGIN_FILLED);
            for p in &pts[1..] {
                sink.AddLine(D2D_POINT_2F { x: p.0, y: p.1 });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.set(c);
            self.dc.FillGeometry(&geo, &self.brush, None);
        }
    }

    pub fn fill_rr_grad(&self, r: Rect, radius: f32, top: Color, bottom: Color) {
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Color { a: top.a * self.alpha, ..top } },
                D2D1_GRADIENT_STOP { position: 1.0, color: Color { a: bottom.a * self.alpha, ..bottom } },
            ];
            let Ok(coll) = { let rt: &ID2D1RenderTarget = &self.dc; rt }.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: r.left, y: r.top },
                endPoint: D2D_POINT_2F { x: r.left, y: r.bottom },
            };
            let Ok(b) = self.dc.CreateLinearGradientBrush(&props, None, &coll) else { return };
            self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b);
        }
    }

    pub fn arc(&self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, c: Color, w: f32) {
        if sweep.abs() < 0.2 {
            return;
        }
        if sweep >= 359.8 {
            self.ring(cx, cy, r, c, w);
            return;
        }
        let pt = |a: f32| {
            let rad = (a - 90.0).to_radians();
            D2D_POINT_2F { x: cx + r * rad.cos(), y: cy + r * rad.sin() }
        };
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geo.Open() else { return };
            sink.BeginFigure(pt(start), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: pt(start + sweep),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > 180.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.set(c);
            match &self.round_stroke {
                Some(style) => self.dc.DrawGeometry(&geo, &self.brush, w, style),
                None => self.dc.DrawGeometry(&geo, &self.brush, w, None),
            }
        }
    }

    pub fn clip(&self, r: Rect) {
        unsafe { self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
    }

    pub fn unclip(&self) {
        unsafe { self.dc.PopAxisAlignedClip() }
    }

    pub fn transform(&self, scale: Option<(f32, f32, f32)>) {
        let m = match scale {
            Some((s, cx, cy)) => windows::Foundation::Numerics::Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: cx - s * cx, M32: cy - s * cy },
            None => identity(),
        };
        unsafe { self.dc.SetTransform(&m) }
    }

    fn format(&mut self, size: f32, weight: u32, align: Align, kind: Kind) -> Option<IDWriteTextFormat> {
        let key = ((size * 10.0) as u32, weight, align, kind);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        unsafe {
            let family = HSTRING::from(match kind {
                Kind::Icon => ICONS,
                Kind::Emoji => "Segoe UI Emoji",
                Kind::Symbol => "Segoe UI Symbol",
                _ => FONT,
            });
            let f = self
                .dwrite
                .CreateTextFormat(&family, None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("tr-TR"))
                .ok()?;
            let _ = f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if kind == Kind::Wrap {
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            } else if kind == Kind::Plain {
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            } else {
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                if kind == Kind::Single {
                    if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&f) {
                        let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                        let _ = f.SetTrimming(&trim, &sign);
                    }
                }
            }
            self.formats.insert(key, f.clone());
            Some(f)
        }
    }

    pub fn text(&mut self, s: &str, r: Rect, size: f32, weight: u32, c: Color, align: Align) {
        let s = crate::i18n::tr(s);
        self.text_impl(&s, r, size, weight, c, align, Kind::Single)
    }

    pub fn text_raw(&mut self, s: &str, r: Rect, size: f32, weight: u32, c: Color, align: Align) {
        self.text_impl(s, r, size, weight, c, align, Kind::Single)
    }

    pub fn text_wrap_raw(&mut self, s: &str, r: Rect, size: f32, weight: u32, c: Color, align: Align) {
        self.text_impl(s, r, size, weight, c, align, Kind::Wrap)
    }

    pub fn text_wrap(&mut self, s: &str, r: Rect, size: f32, weight: u32, c: Color, align: Align) {
        let s = crate::i18n::tr(s);
        self.text_impl(&s, r, size, weight, c, align, Kind::Wrap)
    }

    pub fn icon(&mut self, glyph: char, r: Rect, size: f32, c: Color) {
        if r.right <= r.left {
            return;
        }
        let Some(f) = self.format(size, 400, Align::Center, Kind::Icon) else { return };
        let mut buf = [0u16; 2];
        let wide = glyph.encode_utf16(&mut buf);
        self.set(c);
        unsafe {
            self.dc.DrawText(wide, &f, &r, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    pub fn symbol(&mut self, s: &str, r: Rect, size: f32, c: Color) {
        self.text_impl(s, r, size, 400, c, Align::Center, Kind::Symbol)
    }

    pub fn emoji(&mut self, s: &str, r: Rect, size: f32) {
        self.text_impl(s, r, size, 400, Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, Align::Center, Kind::Emoji)
    }

    fn text_impl(&mut self, s: &str, r: Rect, size: f32, weight: u32, c: Color, align: Align, kind: Kind) {
        if s.is_empty() || r.right <= r.left {
            return;
        }
        let Some(f) = self.format(size, weight, align, kind) else { return };
        self.set(c);
        let opts = if kind == Kind::Emoji {
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP
        } else {
            D2D1_DRAW_TEXT_OPTIONS_CLIP
        };
        if s.len() <= 128 {
            let mut buf = [0u16; 128];
            let mut n = 0usize;
            for u in s.encode_utf16() {
                buf[n] = u;
                n += 1;
            }
            unsafe {
                self.dc.DrawText(&buf[..n], &f, &r, &self.brush, opts, DWRITE_MEASURING_MODE_NATURAL);
            }
        } else {
            let wide: Vec<u16> = s.encode_utf16().collect();
            unsafe {
                self.dc.DrawText(&wide, &f, &r, &self.brush, opts, DWRITE_MEASURING_MODE_NATURAL);
            }
        }
    }

    pub fn measure(&mut self, s: &str, size: f32, weight: u32) -> f32 {
        let s = crate::i18n::tr(s);
        self.measure_raw(&s, size, weight)
    }

    pub fn measure_raw(&mut self, s: &str, size: f32, weight: u32) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in s.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        let key = (h, (size * 10.0) as u32, weight);
        if let Some(&w) = self.widths.get(&key) {
            return w;
        }
        let Some(l) = self.layout(s, 4000.0, size, weight, false) else { return 0.0 };
        let w = unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.widthIncludingTrailingWhitespace
        };
        if self.widths.len() >= 512 {
            self.widths.clear();
        }
        self.widths.insert(key, w);
        w
    }

    pub fn layout(&mut self, s: &str, w: f32, size: f32, weight: u32, wrap: bool) -> Option<IDWriteTextLayout> {
        let f = self.format(size, weight, Align::Left, if wrap { Kind::Wrap } else { Kind::Plain })?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let l = self.dwrite.CreateTextLayout(&wide, &f, w.max(1.0), 100000.0).ok()?;
            Some(l)
        }
    }

    pub fn layout_height(&self, l: &IDWriteTextLayout) -> f32 {
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.height
        }
    }

    pub fn draw_layout(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: Color) {
        self.set(c);
        unsafe {
            self.dc.DrawTextLayout(D2D_POINT_2F { x, y }, l, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    pub fn caret_at(&self, l: &IDWriteTextLayout, pos16: u32) -> (f32, f32, f32) {
        unsafe {
            let (mut x, mut y) = (0f32, 0f32);
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            let _ = l.HitTestTextPosition(pos16, false, &mut x, &mut y, &mut m);
            (x, y, m.height)
        }
    }

    pub fn hit_at(&self, l: &IDWriteTextLayout, x: f32, y: f32) -> u32 {
        unsafe {
            let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            let _ = l.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m);
            m.textPosition + if trailing.as_bool() { m.length } else { 0 }
        }
    }

    pub fn make_bitmap(&self, w: u32, h: u32, px: &[u8]) -> Option<ID2D1Bitmap> {
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            self.dc
                .CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &props)
                .ok()
                .and_then(|b| b.cast::<ID2D1Bitmap>().ok())
        }
    }

    pub fn bitmap_from_file(&self, path: &str, max: u32) -> Option<(ID2D1Bitmap, u32, u32)> {
        let (w, h, px) = crate::img::decode_file(self.wic.as_ref()?, path, max)?;
        Some((self.make_bitmap(w, h, &px)?, w, h))
    }

    pub fn image(&self, bmp: &ID2D1Bitmap, r: Rect) {
        unsafe {
            self.dc.DrawBitmap(bmp, Some(&r), self.alpha, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        }
    }

    pub fn image_rr(&self, bmp: &ID2D1Bitmap, r: Rect, radius: f32) {
        self.image_rr_src(bmp, r, radius, None)
    }

    pub fn image_rr_src(&self, bmp: &ID2D1Bitmap, r: Rect, radius: f32, src: Option<Rect>) {
        unsafe {
            let Ok(geo) = self.factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }) else {
                return;
            };
            let geo: ID2D1Geometry = geo.into();
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity: self.alpha,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&params, None);
            self.dc.DrawBitmap(
                bmp,
                Some(&r),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                src.as_ref().map(|s| s as *const Rect),
                None,
            );
            self.dc.PopLayer();
            let mut params = params;
            std::mem::ManuallyDrop::drop(&mut params.geometricMask);
        }
    }

    pub fn image_cover(&self, bmp: &ID2D1Bitmap, iw: u32, ih: u32, r: Rect, radius: f32) {
        let (bw, bh) = (r.right - r.left, r.bottom - r.top);
        let (iw, ih) = (iw as f32, ih as f32);
        let s = (bw / iw).max(bh / ih);
        let (cw, ch) = (bw / s, bh / s);
        let src = Rect { left: (iw - cw) / 2.0, top: (ih - ch) / 2.0, right: (iw + cw) / 2.0, bottom: (ih + ch) / 2.0 };
        self.image_rr_src(bmp, r, radius, Some(src));
    }
}

fn identity() -> windows::Foundation::Numerics::Matrix3x2 {
    windows::Foundation::Numerics::Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Kapanış çökmesi (0x87A) DXGI fabrikasının son bırakılışında oluyordu.
    /// Aygıt tümüyle bırakılınca iki fabrikada da bizim dışımızda bir başvuru kalmalı.
    #[test]
    fn dxgi_fabrikasi_hic_son_kez_birakilmaz() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let d = Dev::create().unwrap();
            let own: IUnknown = d.dxgi_factory.cast().unwrap();
            let parent: IUnknown = d.dxgi.GetAdapter().unwrap().GetParent::<IDXGIFactory>().unwrap().cast().unwrap();
            drop(d);
            for f in [own, parent] {
                let v = Interface::vtable(&f);
                (v.AddRef)(f.as_raw());
                let left = (v.Release)(f.as_raw());
                assert!(left >= 2, "fabrikayı yalnız test tutuyor: {left}");
            }
        }
    }

    fn threads() -> usize {
        use windows::Win32::System::Diagnostics::ToolHelp::*;
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
            let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
            let (mut n, me) = (0, std::process::id());
            let mut ok = Thread32First(snap, &mut e).is_ok();
            while ok {
                n += (e.th32OwnerProcessID == me) as usize;
                ok = Thread32Next(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
            n
        }
    }

    #[test]
    fn pencereler_tek_aygiti_paylasir() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let mk = || CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), None, WS_POPUP, -6000, -6000, 200, 60, None, None, None, None).unwrap();
            let before = threads();
            let mut v: Vec<Gfx> = Vec::new();
            let mut one = 0;
            for i in 0..8 {
                let mut g = Gfx::new(mk(), 200, 60, 96.0).unwrap();
                g.begin();
                g.fill_rect(rect(0.0, 0.0, 50.0, 50.0), rgba([1.0, 0.0, 0.0], 1.0));
                g.end().unwrap();
                v.push(g);
                if i == 0 {
                    one = threads();
                }
            }
            let all = threads();
            println!("is parcacigi: once {before}, 1 pencere {one}, 8 pencere {all}");
            assert!(v.windows(2).all(|p| p[0].device == p[1].device));
            assert!(all <= one + 4, "her pencere yeni iş parçacığı açıyor: {one} -> {all}");
            let sep: Vec<Dev> = (0..8).map(|_| Dev::create().unwrap()).collect();
            println!("ayri aygitlarla 8 pencere: {}", threads());
            drop(sep);
            // Bir pencere onarılırken ötekiler çizmeye devam etmeli.
            v[0].lost = true;
            assert!(v[0].recover());
            for g in v.iter_mut() {
                g.begin();
                g.end().unwrap();
            }
            trim();
            v[3].begin();
            v[3].end().unwrap();
            let hs: Vec<HWND> = v.iter().map(|g| g.hwnd).collect();
            drop(v);
            shutdown();
            for h in hs {
                let _ = DestroyWindow(h);
            }
        }
    }

    #[test]
    fn bozulan_cizim_kendini_onarir() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, w!("STATIC"), None, WS_POPUP, -6000, -6000, 200, 60, None, None, None, None).unwrap();
            let mut g = Gfx::new(h, 200, 60, 96.0).unwrap();
            g.begin();
            g.end().unwrap();
            assert!(!g.recover());
            // Eski yüzey dururken aynı pencereye yenisi kurulamaz; recover() önce bırakmalı.
            assert!(Gfx::new(h, 200, 60, 96.0).is_err());
            g.dc.SetTarget(None);
            for _ in 0..3 {
                g.begin();
                assert!(g.end().is_err());
            }
            assert!(g.is_lost() && g.recover() && !g.is_lost());
            g.begin();
            g.end().unwrap();
            drop(g);
            shutdown();
            let _ = DestroyWindow(h);
        }
    }
}
