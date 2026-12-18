use crate::app::App;
use crate::gfx::{contains, inset, rect, rgba, Align, Color, Rect};
use crate::text::TextBuf;

#[derive(Clone, Copy, PartialEq)]
pub enum HotKind {
    Button,
    Slider,
    Text,
    Scroll,
}

#[derive(Default)]
pub struct Ui {
    pub mouse: Option<(f32, f32)>,
    pub click: Option<(f32, f32)>,
    pub rclick: Option<(f32, f32)>,
    pub dbl: bool,
    pub wheel: Option<((f32, f32), f32)>,
    pub down: bool,
    pub press: Option<(f32, f32)>,
    pub active: Option<u32>,
    pub focus: Option<u32>,
    pub hot: Vec<(Rect, u32, HotKind)>,
    pub prev_hot: Vec<(Rect, u32, HotKind)>,
    pub clips: Vec<Rect>,
    pub enabled: bool,
    pub caret_on: bool,
    pub tooltip: Option<(String, Rect)>,
    pub scroll_offs: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Normal,
    Accent,
    Danger,
    Ghost,
    Chip(bool),
}

impl App {
    fn in_clips(&self, p: (f32, f32)) -> bool {
        self.ui.clips.iter().all(|c| contains(*c, p))
    }

    pub fn mouse_in(&self, r: Rect) -> bool {
        self.ui.enabled && self.ui.mouse.is_some_and(|p| contains(r, p) && self.in_clips(p))
    }

    pub fn take_click(&mut self, r: Rect) -> bool {
        if !self.ui.enabled {
            return false;
        }
        if let Some(p) = self.ui.click {
            if contains(r, p) && self.in_clips(p) {
                self.ui.click = None;
                self.request();
                return true;
            }
        }
        false
    }

    pub fn take_rclick(&mut self, r: Rect) -> bool {
        if !self.ui.enabled {
            return false;
        }
        if let Some(p) = self.ui.rclick {
            if contains(r, p) && self.in_clips(p) {
                self.ui.rclick = None;
                self.request();
                return true;
            }
        }
        false
    }

    pub fn hot(&mut self, r: Rect, id: u32, kind: HotKind) {
        if !self.ui.enabled {
            return;
        }
        let r = self.ui.clips.iter().fold(r, |a, c| crate::gfx::intersect(a, *c));
        if r.right > r.left && r.bottom > r.top {
            self.ui.hot.push((r, id, kind));
        }
    }

    pub fn tip(&mut self, r: Rect, s: &str) {
        if self.mouse_in(r) {
            self.ui.tooltip = Some((s.to_string(), r));
        }
    }

    pub fn button(&mut self, r: Rect, label: &str, style: Btn) -> bool {
        self.button_icon(r, None, label, style)
    }

    pub fn button_icon(&mut self, r: Rect, icon: Option<char>, label: &str, style: Btn) -> bool {
        let hov = self.mouse_in(r);
        let pressed = hov && self.ui.down;
        let th = self.th;
        let (bg, fg) = match style {
            Btn::Normal => (th.ov(if pressed { 0.2 } else if hov { 0.14 } else { 0.08 }), th.text(0.95)),
            Btn::Ghost => (th.ov(if pressed { 0.16 } else if hov { 0.1 } else { 0.0 }), th.text(0.9)),
            Btn::Accent => (th.acc(if pressed { 0.75 } else if hov { 0.95 } else { 0.85 }), th.on_acc()),
            Btn::Danger => (rgba(crate::theme::RED, if hov { 0.38 } else { 0.22 }), th.text(1.0)),
            Btn::Chip(sel) => {
                if sel {
                    (th.acc(if hov { 0.95 } else { 0.85 }), th.on_acc())
                } else {
                    (th.ov(if pressed { 0.2 } else if hov { 0.14 } else { 0.07 }), th.text(0.92))
                }
            }
        };
        let h = r.bottom - r.top;
        let rad = match style {
            Btn::Chip(_) => h / 2.0,
            _ => (h / 2.6).min(11.0),
        };
        self.gfx.fill_rr(r, rad, bg);
        match (icon, label.is_empty()) {
            (Some(ic), true) => self.gfx.icon(ic, r, (h * 0.42).min(16.0), fg),
            (Some(ic), false) => {
                let tw = self.gfx.measure(label, 12.0, 550);
                let total = tw + 22.0;
                let x = ((r.left + r.right) / 2.0 - total / 2.0).max(r.left + 6.0);
                self.gfx.icon(ic, rect(x, r.top, 16.0, h), 13.0, fg);
                self.gfx.text(label, rect(x + 22.0, r.top, r.right - x - 26.0, h), 12.0, 550, fg, Align::Left);
            }
            (None, _) => self.gfx.text(label, inset(r, 4.0), 12.0, 550, fg, Align::Center),
        }
        self.hot(r, 0, HotKind::Button);
        self.take_click(r)
    }

    pub fn icon_button(&mut self, r: Rect, icon: char, style: Btn) -> bool {
        self.button_icon(r, Some(icon), "", style)
    }

    pub fn toggle_row(&mut self, r: Rect, label: &str, on: bool) -> bool {
        let hov = self.mouse_in(r);
        let th = self.th;
        self.gfx.fill_rr(r, 10.0, th.ov(if hov { 0.1 } else { 0.05 }));
        let h = r.bottom - r.top;
        self.gfx.text(label, rect(r.left + 12.0, r.top, r.right - r.left - 62.0, h), 12.0, 500, th.text(0.92), Align::Left);
        let sw = rect(r.right - 46.0, r.top + h / 2.0 - 9.0, 34.0, 18.0);
        self.switch(sw, on);
        self.hot(r, 0, HotKind::Button);
        self.take_click(r)
    }

    pub fn switch(&mut self, sw: Rect, on: bool) {
        let th = self.th;
        self.gfx.fill_rr(sw, 9.0, if on { th.acc(1.0) } else { th.ov(0.22) });
        let kx = if on { sw.right - 9.0 } else { sw.left + 9.0 };
        self.gfx.circle(kx, (sw.top + sw.bottom) / 2.0, 6.5, rgba([1.0, 1.0, 1.0], 1.0));
    }

    pub fn stepper(&mut self, r: Rect, label: &str, value: &str) -> i32 {
        let th = self.th;
        let h = r.bottom - r.top;
        self.gfx.fill_rr(r, 10.0, th.ov(0.05));
        self.gfx.text(label, rect(r.left + 12.0, r.top, r.right - r.left - 150.0, h), 12.0, 500, th.text(0.92), Align::Left);
        let bm = rect(r.right - 132.0, r.top + h / 2.0 - 13.0, 26.0, 26.0);
        let bp = rect(r.right - 34.0, r.top + h / 2.0 - 13.0, 26.0, 26.0);
        self.gfx.text(value, rect(bm.right, r.top, bp.left - bm.right, h), 12.0, 600, th.text(1.0), Align::Center);
        let mut d = 0;
        if self.icon_button(bm, '\u{E738}', Btn::Normal) {
            d = -1;
        }
        if self.icon_button(bp, '\u{E710}', Btn::Normal) {
            d = 1;
        }
        d
    }

    pub fn slider(&mut self, id: u32, r: Rect, v: f32) -> Option<f32> {
        let th = self.th;
        let cy = (r.top + r.bottom) / 2.0;
        let track = rect(r.left, cy - 2.5, r.right - r.left, 5.0);
        let hov = self.mouse_in(r) || self.ui.active == Some(id);
        self.gfx.fill_rr(track, 2.5, th.ov(0.18));
        let f = v.clamp(0.0, 1.0);
        let x = r.left + (r.right - r.left) * f;
        self.gfx.fill_rr(rect(r.left, cy - 2.5, (x - r.left).max(5.0), 5.0), 2.5, th.acc(1.0));
        self.gfx.circle(x, cy, if hov { 8.0 } else { 6.5 }, rgba([1.0, 1.0, 1.0], 1.0));
        self.hot(rect(r.left - 6.0, r.top, r.right - r.left + 12.0, r.bottom - r.top), id, HotKind::Slider);
        if self.ui.active == Some(id) {
            if let Some(m) = self.ui.mouse {
                let nv = ((m.0 - r.left) / (r.right - r.left)).clamp(0.0, 1.0);
                if (nv - v).abs() > 0.001 {
                    return Some(nv);
                }
            }
        } else if self.take_click(rect(r.left - 6.0, r.top, r.right - r.left + 12.0, r.bottom - r.top)) {
            let m = self.ui.mouse.unwrap_or((x, cy));
            return Some(((m.0 - r.left) / (r.right - r.left)).clamp(0.0, 1.0));
        }
        None
    }

    pub fn edit_text(&self, id: u32) -> String {
        self.edits.get(&id).map(|e| e.text.clone()).unwrap_or_default()
    }

    pub fn text_field(&mut self, id: u32, r: Rect, placeholder: &str, multiline: bool, password: bool) -> (bool, bool) {
        let th = self.th;
        let size = 13.0;
        let focused = self.ui.focus == Some(id);
        let hov = self.mouse_in(r);
        self.gfx.fill_rr(r, 10.0, th.ov(if focused { 0.1 } else if hov { 0.09 } else { 0.07 }));
        if focused {
            self.gfx.stroke_rr(inset(r, 0.5), 10.0, th.acc(0.9), 1.2);
        }
        self.hot(r, id, HotKind::Text);

        let mut click_local = None;
        if self.ui.enabled {
            if let Some(p) = self.ui.click {
                if contains(r, p) && self.in_clips(p) {
                    self.ui.click = None;
                    click_local = Some(p);
                    if !focused {
                        self.set_focus(Some(id));
                    }
                }
            }
        }
        let inner = Rect { left: r.left + 11.0, top: r.top + if multiline { 8.0 } else { 0.0 }, right: r.right - 11.0, bottom: r.bottom - if multiline { 8.0 } else { 0.0 } };
        let iw = inner.right - inner.left;
        let ih = inner.bottom - inner.top;

        let buf = self.edits.entry(id).or_insert_with(|| TextBuf::new(multiline));
        buf.multiline = multiline;
        let shown: String = if password { "•".repeat(buf.text.chars().count()) } else { buf.text.clone() };
        let caret_b = if password { buf.text[..buf.caret].chars().count() * "•".len() } else { buf.caret };
        let anchor_b = buf.anchor.map(|a| if password { buf.text[..a].chars().count() * "•".len() } else { a });
        let vmove = std::mem::take(&mut buf.vmove);
        let changed = buf.take_changed();
        let submitted = buf.take_submit();
        let mut scroll = buf.scroll;

        let Some(layout) = self.gfx.layout(&shown, if multiline { iw } else { 100000.0 }, size, 400, multiline) else {
            return (submitted, changed);
        };
        let to16 = |s: &str, b: usize| s[..b.min(s.len())].encode_utf16().count() as u32;
        let from16 = |s: &str, p: u32| -> usize {
            let mut n = 0u32;
            for (i, c) in s.char_indices() {
                if n >= p {
                    return i;
                }
                n += c.len_utf16() as u32;
            }
            s.len()
        };
        let line_h = size * 1.33;
        let y_text = if multiline { inner.top } else { inner.top + (ih - line_h) / 2.0 };
        let mut caret_b2 = caret_b;
        if let Some(p) = click_local {
            let lx = p.0 - inner.left + if multiline { 0.0 } else { scroll };
            let ly = p.1 - y_text + if multiline { scroll } else { 0.0 };
            let p16 = self.gfx.hit_at(&layout, lx, ly);
            caret_b2 = from16(&shown, p16);
        }
        if vmove != 0 {
            let (cx, cy, ch) = self.gfx.caret_at(&layout, to16(&shown, caret_b2));
            let p16 = self.gfx.hit_at(&layout, cx, cy + ch / 2.0 + vmove as f32 * ch);
            caret_b2 = from16(&shown, p16);
        }
        if caret_b2 != caret_b {
            let buf = self.edits.get_mut(&id).unwrap();
            let real = if password {
                let n = shown[..caret_b2].chars().count();
                buf.text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(buf.text.len())
            } else {
                caret_b2
            };
            if click_local.is_some() {
                buf.anchor = None;
            }
            buf.caret = real;
        }
        let (cx, cy, ch) = self.gfx.caret_at(&layout, to16(&shown, caret_b2));
        let ch = if ch > 0.0 { ch } else { line_h };
        if multiline {
            let total = self.gfx.layout_height(&layout);
            if focused {
                if cy - scroll < 0.0 {
                    scroll = cy;
                } else if cy + ch - scroll > ih {
                    scroll = cy + ch - ih;
                }
            }
            scroll = scroll.clamp(0.0, (total - ih).max(0.0));
            if let Some((p, d)) = self.ui.wheel {
                if contains(r, p) {
                    self.ui.wheel = None;
                    scroll = (scroll - d * 40.0).clamp(0.0, (total - ih).max(0.0));
                    self.request();
                }
            }
        } else if focused {
            if cx - scroll > iw - 2.0 {
                scroll = cx - iw + 2.0;
            } else if cx - scroll < 0.0 {
                scroll = cx;
            }
            scroll = scroll.max(0.0);
        } else {
            scroll = 0.0;
        }
        self.edits.get_mut(&id).unwrap().scroll = scroll;

        let (ox, oy) = if multiline { (inner.left, y_text - scroll) } else { (inner.left - scroll, y_text) };
        self.gfx.clip(Rect { left: inner.left - 1.0, top: r.top + 2.0, right: inner.right + 1.0, bottom: r.bottom - 2.0 });
        if focused {
            if let Some(a) = anchor_b {
                if a != caret_b2 {
                    let (s, e) = (a.min(caret_b2), a.max(caret_b2));
                    let (sx, sy, _) = self.gfx.caret_at(&layout, to16(&shown, s));
                    let (ex, ey, _) = self.gfx.caret_at(&layout, to16(&shown, e));
                    let sel = th.acc(0.35);
                    if (sy - ey).abs() < 1.0 {
                        self.gfx.fill_rect(Rect { left: ox + sx, top: oy + sy, right: ox + ex, bottom: oy + sy + ch }, sel);
                    } else {
                        self.gfx.fill_rect(Rect { left: ox + sx, top: oy + sy, right: inner.right, bottom: oy + sy + ch }, sel);
                        if ey - sy > ch * 1.5 {
                            self.gfx.fill_rect(Rect { left: inner.left, top: oy + sy + ch, right: inner.right, bottom: oy + ey }, sel);
                        }
                        self.gfx.fill_rect(Rect { left: inner.left, top: oy + ey, right: ox + ex, bottom: oy + ey + ch }, sel);
                    }
                }
            }
        }
        if shown.is_empty() {
            self.gfx.text(placeholder, Rect { left: inner.left, top: y_text, right: inner.right, bottom: y_text + line_h }, size, 400, th.muted(0.75), Align::Left);
        } else {
            self.gfx.draw_layout(&layout, ox, oy, th.text(1.0));
        }
        if focused && self.ui.caret_on {
            self.gfx.fill_rect(rect(ox + cx, oy + cy, 1.5, ch), th.acc(1.0));
        }
        self.gfx.unclip();
        (submitted, changed)
    }

    pub fn begin_scroll(&mut self, id: u32, r: Rect) -> f32 {
        self.hot(r, id, HotKind::Scroll);
        self.gfx.clip(r);
        self.ui.clips.push(r);
        let off = self.scrolls.get(&id).map(|s| s.0).unwrap_or(0.0);
        let px = (self.gfx.dpi / 96.0).max(1.0);
        let off = (off * px).round() / px;
        self.ui.scroll_offs.push(off);
        off
    }

    pub fn end_scroll(&mut self, id: u32, r: Rect, content_h: f32) {
        self.ui.clips.pop();
        self.ui.scroll_offs.pop();
        self.gfx.unclip();
        let vh = r.bottom - r.top;
        let max = (content_h - vh).max(0.0);
        let e = self.scrolls.entry(id).or_insert((0.0, 0.0));
        if let Some((p, d)) = self.ui.wheel {
            if contains(r, p) {
                self.ui.wheel = None;
                e.1 -= d * 56.0;
            }
        }
        e.1 = e.1.clamp(0.0, max);
        e.0 = e.0.clamp(0.0, max.max(e.0.min(max)));
        let (pos, target) = *e;
        if (pos - target).abs() > 0.3 {
            let dt = self.frame_dt.min(0.05);
            let np = pos + (target - pos) * (1.0 - (-dt * 16.0).exp());
            self.scrolls.insert(id, (np, target));
            self.set_continuous();
        } else if pos != target {
            self.scrolls.insert(id, (target, target));
        }
        if max > 0.0 {
            let th_h = (vh * vh / content_h).max(24.0);
            let pos = self.scrolls[&id].0;
            let ty = r.top + (vh - th_h) * (pos / max);
            let c = self.th.ov(0.25);
            self.gfx.fill_rr(rect(r.right - 4.0, ty, 3.0, th_h), 1.5, c);
        }
    }

    pub fn segmented(&mut self, r: Rect, items: &[&str], sel: usize) -> Option<usize> {
        let th = self.th;
        let h = r.bottom - r.top;
        self.gfx.fill_rr(r, h / 2.0, th.ov(0.07));
        let n = items.len().max(1) as f32;
        let w = (r.right - r.left - 6.0) / n;
        let off: f32 = self.ui.scroll_offs.iter().sum();
        let mut hsh: u32 = 2166136261;
        for it in items {
            for b in it.bytes() {
                hsh = (hsh ^ b as u32).wrapping_mul(16777619);
            }
        }
        let cy = (r.top + off).round() as i32;
        let key = 0x4000_0000 | ((hsh ^ (cy as u32).wrapping_mul(2654435761) ^ (r.left as u32).wrapping_mul(40503)) & 0x3fff_ffff);
        let target = sel as f32;
        let e = self.scrolls.entry(key).or_insert((target, target));
        e.1 = target;
        let dt = self.frame_dt.min(0.05);
        e.0 += (e.1 - e.0) * (1.0 - (-dt * 18.0).exp());
        let pos = e.0;
        if (pos - target).abs() > 0.002 {
            self.set_continuous();
        }
        let sr = rect(r.left + 3.0 + pos * w, r.top + 3.0, w, h - 6.0);
        self.gfx.fill_rr_grad(sr, (h - 6.0) / 2.0, th.acc(1.0), rgba(mix3(th.accent, [0.0, 0.0, 0.0], 0.18), 1.0));
        let mut out = None;
        for (i, it) in items.iter().enumerate() {
            let cr = rect(r.left + 3.0 + i as f32 * w, r.top + 3.0, w, h - 6.0);
            let on = i == sel;
            let hov = self.mouse_in(cr);
            if hov && !on {
                self.gfx.fill_rr(cr, (h - 6.0) / 2.0, th.ov(0.06));
            }
            let c = if on { th.on_acc() } else { th.text(if hov { 0.95 } else { 0.72 }) };
            self.gfx.text(it, cr, 12.0, if on { 650 } else { 550 }, c, Align::Center);
            self.hot(cr, 0, HotKind::Button);
            if self.take_click(cr) {
                out = Some(i);
            }
        }
        out
    }

    pub fn icon_tile(&mut self, r: Rect, glyph: char, colors: (u32, u32), alpha: f32) {
        let _ = colors;
        let c = rgba(self.th.icon(), alpha);
        let size = (r.bottom - r.top) * 0.62;
        if glyph == '\0' {
            let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
            self.ball(cx, cy, size * 0.48, c);
        } else {
            self.gfx.icon(glyph, r, size, c);
        }
    }

    pub fn ball(&mut self, cx: f32, cy: f32, rad: f32, c: Color) {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        self.gfx.ring(cx, cy, rad, c, (rad * 0.11).max(1.2));
        let pent = |px: f32, py: f32, pr: f32, rot: f32| -> Vec<(f32, f32)> {
            (0..6)
                .map(|i| {
                    let a = rot + (i % 5) as f32 * TAU / 5.0;
                    let (mut x, mut y) = (px + pr * a.cos(), py + pr * a.sin());
                    let (dx, dy) = (x - cx, y - cy);
                    let d = (dx * dx + dy * dy).sqrt();
                    let lim = rad * 0.93;
                    if d > lim {
                        x = cx + dx / d * lim;
                        y = cy + dy / d * lim;
                    }
                    (x, y)
                })
                .collect()
        };
        let pr = rad * 0.32;
        self.gfx.polygon(&pent(cx, cy, pr, -FRAC_PI_2), c);
        let lw = (rad * 0.1).max(1.0);
        for i in 0..5 {
            let dir = -FRAC_PI_2 + i as f32 * TAU / 5.0;
            let (ux, uy) = (dir.cos(), dir.sin());
            self.gfx.line(cx + pr * ux, cy + pr * uy, cx + rad * 0.6 * ux, cy + rad * 0.6 * uy, c, lw);
            let oc = rad * 0.88;
            self.gfx.polygon(&pent(cx + oc * ux, cy + oc * uy, rad * 0.28, dir + PI), c);
        }
    }

    pub fn reset_scroll(&mut self, id: u32) {
        self.scrolls.insert(id, (0.0, 0.0));
    }

    pub fn draw_tooltip(&mut self) {
        if let Some((s, r)) = self.ui.tooltip.take() {
            let w = self.gfx.measure(&s, 11.5, 500) + 18.0;
            let x = ((r.left + r.right) / 2.0 - w / 2.0).max(self.island.left + 4.0).min(self.island.right - w - 4.0);
            let y = r.bottom + 6.0;
            let box_ = rect(x, y, w, 24.0);
            let bg = if self.th.t.dark { rgba([0.08, 0.08, 0.1], 0.96) } else { rgba([1.0, 1.0, 1.0], 0.98) };
            self.gfx.fill_rr(box_, 8.0, bg);
            self.gfx.stroke_rr(box_, 8.0, self.th.ov(0.15), 1.0);
            let c = self.th.text(1.0);
            self.gfx.text(&s, box_, 11.5, 500, c, Align::Center);
        }
    }
}

pub fn hex3(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}

pub fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
