//! Açık pencereleri ekrana yerleştirme.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plan {
    Two,
    Three,
    BigLeft,
    Grid,
}

/// Çalışma alanını `n` pencere için böler: (x, y, genişlik, yükseklik), 0–1 arası.
fn cells(plan: Plan, n: usize) -> Vec<(f32, f32, f32, f32)> {
    let cols = |k: usize| (0..k).map(|i| (i as f32 / k as f32, 0.0, 1.0 / k as f32, 1.0)).collect::<Vec<_>>();
    match plan {
        _ if n == 0 => Vec::new(),
        Plan::Two => cols(n.min(2)),
        Plan::Three => cols(n.min(3)),
        Plan::BigLeft => match n {
            1 => cols(1),
            2 => vec![(0.0, 0.0, 0.62, 1.0), (0.62, 0.0, 0.38, 1.0)],
            _ => vec![(0.0, 0.0, 0.62, 1.0), (0.62, 0.0, 0.38, 0.5), (0.62, 0.5, 0.38, 0.5)],
        },
        Plan::Grid => {
            let n = n.min(9);
            let c = (n as f32).sqrt().ceil() as usize;
            let rows = n.div_ceil(c);
            let mut out = Vec::new();
            for r in 0..rows {
                // Eksik kalan son satır boşluk bırakmadan genişler.
                let in_row = if r + 1 == rows { n - r * c } else { c };
                for i in 0..in_row {
                    out.push((i as f32 / in_row as f32, r as f32 / rows as f32, 1.0 / in_row as f32, 1.0 / rows as f32));
                }
            }
            out
        }
    }
}

pub fn arrange(plan: Plan) {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let wins: Vec<HWND> = crate::dock::app_windows(HWND::default())
            .into_iter()
            .map(|w| w.hwnd)
            .filter(|h| !IsIconic(*h).as_bool() && MonitorFromWindow(*h, MONITOR_DEFAULTTONEAREST) == mon && GetWindowLongW(*h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0)
            .collect();
        let (w, h) = ((wa.right - wa.left) as f32, (wa.bottom - wa.top) as f32);
        for (hw, c) in wins.iter().zip(cells(plan, wins.len())) {
            if IsZoomed(*hw).as_bool() {
                let _ = ShowWindow(*hw, SW_RESTORE);
            }
            // Pencerelerin görünmeyen kenar payı vardır; hesaba katılmazsa aralarında boşluk kalır.
            let (mut o, mut f) = (RECT::default(), RECT::default());
            let _ = GetWindowRect(*hw, &mut o);
            if DwmGetWindowAttribute(*hw, DWMWA_EXTENDED_FRAME_BOUNDS, &mut f as *mut _ as _, std::mem::size_of::<RECT>() as u32).is_err() {
                f = o;
            }
            let (l, t) = (wa.left + (c.0 * w).round() as i32, wa.top + (c.1 * h).round() as i32);
            let (r, b) = (wa.left + ((c.0 + c.2) * w).round() as i32, wa.top + ((c.1 + c.3) * h).round() as i32);
            let (l, t, r, b) = (l - (f.left - o.left), t - (f.top - o.top), r + (o.right - f.right), b + (o.bottom - f.bottom));
            let _ = SetWindowPos(*hw, None, l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alan_tam_dolar() {
        for plan in [Plan::Two, Plan::Three, Plan::BigLeft, Plan::Grid] {
            assert!(cells(plan, 0).is_empty());
            for n in 1..14 {
                let c = cells(plan, n);
                let area: f32 = c.iter().map(|c| c.2 * c.3).sum();
                assert!(c.len() <= n && (area - 1.0).abs() < 0.001, "{plan:?} {n}: {area}");
            }
        }
    }
}
