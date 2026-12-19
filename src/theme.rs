use crate::gfx::rgba;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

pub type C3 = [f32; 3];

const fn h(c: u32) -> C3 {
    [((c >> 16) & 0xff) as f32 / 255.0, ((c >> 8) & 0xff) as f32 / 255.0, (c & 0xff) as f32 / 255.0]
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub bg: (C3, C3),
    pub pill: (C3, C3),
    pub accent: C3,
    pub accent2: C3,
    pub text: C3,
    pub muted: C3,
    pub dark: bool,
}

pub const THEMES: [Theme; 12] = [
    Theme { name: "Ametist", bg: (h(0x221A36), h(0x33244A)), pill: (h(0x0F0C18), h(0x171225)), accent: h(0x9D7BFF), accent2: h(0xFF9E7A), text: h(0xF1EEF9), muted: h(0xA69CC2), dark: true },
    Theme { name: "Buzul", bg: (h(0x0F1E2B), h(0x16334A)), pill: (h(0x070F17), h(0x0C1824)), accent: h(0x4FB8F0), accent2: h(0xFFCF5C), text: h(0xEAF3F9), muted: h(0x93AFC2), dark: true },
    Theme { name: "Çam", bg: (h(0x12221C), h(0x1B3528)), pill: (h(0x08110D), h(0x0D1A14)), accent: h(0x5BD18B), accent2: h(0xF2C14E), text: h(0xEBF5EE), muted: h(0x98B9A3), dark: true },
    Theme { name: "Kehribar", bg: (h(0x2E1D14), h(0x48291A)), pill: (h(0x140C08), h(0x20130C)), accent: h(0xFFA64D), accent2: h(0xFF6B6B), text: h(0xFFF3E8), muted: h(0xD3B29A), dark: true },
    Theme { name: "Grafit", bg: (h(0x17181C), h(0x222329)), pill: (h(0x08090B), h(0x101114)), accent: h(0x8FA8FF), accent2: h(0xFF9E7A), text: h(0xEDEDF2), muted: h(0x9C9DAA), dark: true },
    Theme { name: "Gece Yarısı", bg: (h(0x020203), h(0x08080A)), pill: (h(0x000000), h(0x000000)), accent: h(0x6AA8FF), accent2: h(0xFF9E7A), text: h(0xFFFFFF), muted: h(0xA0A2AE), dark: true },
    Theme { name: "Kar", bg: (h(0xFAFAFC), h(0xECEEF4)), pill: (h(0xFFFFFF), h(0xF0F1F6)), accent: h(0x5B6CFF), accent2: h(0xE86A3C), text: h(0x1B1D26), muted: h(0x666A7C), dark: false },
    Theme { name: "Yakut", bg: (h(0x2A1216), h(0x441A22)), pill: (h(0x13080A), h(0x1E0C10)), accent: h(0xFF4D5A), accent2: h(0xFFB84D), text: h(0xFFF0F2), muted: h(0xCF9BA2), dark: true },
    Theme { name: "Okyanus", bg: (h(0x0D1833), h(0x142A54)), pill: (h(0x060B18), h(0x0B152B)), accent: h(0x3B82F6), accent2: h(0x38BDF8), text: h(0xEDF4FF), muted: h(0x93A8CE), dark: true },
    Theme { name: "Gül", bg: (h(0x2B1424), h(0x441E38)), pill: (h(0x140911), h(0x200E1B)), accent: h(0xF472B6), accent2: h(0xFDA4AF), text: h(0xFFF0F8), muted: h(0xCFA0BC), dark: true },
    Theme { name: "Zeytin", bg: (h(0x221F12), h(0x35301B)), pill: (h(0x100E08), h(0x1A170D)), accent: h(0xEAB308), accent2: h(0x84CC16), text: h(0xFAF8EC), muted: h(0xC6BF96), dark: true },
    Theme { name: "Krem", bg: (h(0xFAF7F0), h(0xEFE8DA)), pill: (h(0xFFFDF8), h(0xF5EFE2)), accent: h(0xD97706), accent2: h(0xDC2626), text: h(0x241E16), muted: h(0x756857), dark: false },
];

pub const SWATCHES: [C3; 24] = [
    h(0x9D7BFF), h(0x4F8DFF), h(0x2EC4C4), h(0x5BD18B), h(0xB4D84A), h(0xFFCF5C),
    h(0xFFA64D), h(0xFF7062), h(0xFF5C93), h(0xD675F5), h(0xB5B8C8), h(0xFFFFFF),
    h(0xE53935), h(0x9B1B30), h(0xF4511E), h(0xFFD600), h(0x22C55E), h(0x15803D),
    h(0x38BDF8), h(0x1D4ED8), h(0x7C3AED), h(0x8D5524), h(0x6B7280), h(0x141418),
];

pub const SWATCH_NAMES: [&str; 24] = [
    "Lavanta", "Mavi", "Turkuaz", "Nane Yeşili", "Fıstık Yeşili", "Sarı",
    "Turuncu", "Mercan", "Pembe", "Lila", "Gümüş", "Beyaz",
    "Kırmızı", "Bordo", "Koyu Turuncu", "Altın Sarısı", "Yeşil", "Koyu Yeşil",
    "Açık Mavi", "Lacivert", "Mor", "Kahverengi", "Gri", "Siyah",
];

pub const RED: C3 = h(0xFF5A5A);
pub const GREEN: C3 = h(0x4CD97A);
pub const ORANGE: C3 = h(0xFFB840);

#[derive(Clone, Copy)]
pub struct Th {
    pub t: Theme,
    pub accent: C3,
    pub alpha: f32,
    pub glass: C3,
    pub ink: C3,
}

pub fn tone(c: C3, l: f32) -> C3 {
    let mx = c[0].max(c[1]).max(c[2]).max(1e-3);
    let n = [c[0] / mx, c[1] / mx, c[2] / mx];
    n.map(|v| ((v * 0.65 + 0.35) * l).clamp(0.0, 1.0))
}

pub fn mix(a: C3, b: C3, k: f32) -> C3 {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

impl Th {
    pub fn text(&self, a: f32) -> D2D1_COLOR_F {
        rgba(self.t.text, a)
    }
    pub fn muted(&self, a: f32) -> D2D1_COLOR_F {
        rgba(self.t.muted, a)
    }
    pub fn acc(&self, a: f32) -> D2D1_COLOR_F {
        rgba(self.accent, a)
    }
    pub fn ov(&self, a: f32) -> D2D1_COLOR_F {
        if self.t.dark {
            rgba([1.0, 1.0, 1.0], a)
        } else {
            rgba(h(0x140A28), a * 0.6)
        }
    }
    pub fn icon(&self) -> C3 {
        let [r, g, b] = self.accent;
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let mut l = (mx + mn) / 2.0;
        let d = mx - mn;
        let mut s = if d < 1e-4 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
        let mut hdeg = if d < 1e-4 {
            0.0
        } else if mx == r {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if mx == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        hdeg = (hdeg + 28.0).rem_euclid(360.0);
        if self.t.dark {
            l = l.clamp(0.72, 0.82);
            s = s.min(0.9);
        } else {
            l = l.min(0.48);
        }
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - ((hdeg / 60.0).rem_euclid(2.0) - 1.0).abs());
        let m = l - c / 2.0;
        let (r1, g1, b1) = match (hdeg / 60.0) as i32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        [r1 + m, g1 + m, b1 + m]
    }
    pub fn on_acc(&self) -> D2D1_COLOR_F {
        let c = self.accent;
        let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
        if l > 0.63 {
            rgba([0.07, 0.07, 0.07], 1.0)
        } else {
            rgba([1.0, 1.0, 1.0], 1.0)
        }
    }
}
