#[derive(Default, Clone)]
pub struct TextBuf {
    pub text: String,
    pub caret: usize,
    pub anchor: Option<usize>,
    pub multiline: bool,
    pub changed: bool,
    pub submitted: bool,
    pub scroll: f32,
    pub vmove: i32,
    pub follow: bool,
}

impl TextBuf {
    pub fn new(multiline: bool) -> Self {
        Self { multiline, ..Default::default() }
    }

    pub fn set(&mut self, s: &str) {
        self.text = s.to_string();
        self.caret = self.text.len();
        self.anchor = None;
        self.scroll = 0.0;
    }

    pub fn clear(&mut self) {
        self.set("");
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.caret {
            return None;
        }
        Some((a.min(self.caret), a.max(self.caret)))
    }

    pub fn selected_text(&self) -> String {
        self.selection().map(|(a, b)| self.text[a..b].to_string()).unwrap_or_default()
    }

    fn delete_sel(&mut self) -> bool {
        if let Some((a, b)) = self.selection() {
            self.text.replace_range(a..b, "");
            self.caret = a;
            self.anchor = None;
            self.changed = true;
            self.follow = true;
            return true;
        }
        self.anchor = None;
        false
    }

    pub fn insert(&mut self, s: &str) {
        self.delete_sel();
        let s = if self.multiline { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.replace(['\r', '\n'], " ") };
        self.text.insert_str(self.caret, &s);
        self.caret += s.len();
        self.changed = true;
        self.follow = true;
    }

    fn prev(&self, i: usize) -> usize {
        self.text[..i].char_indices().next_back().map(|(j, _)| j).unwrap_or(0)
    }

    fn next(&self, i: usize) -> usize {
        self.text[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(i)
    }

    fn word_left(&self, i: usize) -> usize {
        let s = &self.text[..i];
        let t = s.trim_end_matches(|c: char| !c.is_alphanumeric());
        let t = t.trim_end_matches(|c: char| c.is_alphanumeric());
        t.len()
    }

    fn word_right(&self, i: usize) -> usize {
        let s = &self.text[i..];
        let skip_word = s.len() - s.trim_start_matches(|c: char| c.is_alphanumeric()).len();
        let rest = &s[skip_word..];
        let skip_space = rest.len() - rest.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
        i + skip_word + skip_space
    }

    fn line_start(&self, i: usize) -> usize {
        if !self.multiline {
            return 0;
        }
        self.text[..i].rfind('\n').map(|j| j + 1).unwrap_or(0)
    }

    fn line_end(&self, i: usize) -> usize {
        if !self.multiline {
            return self.text.len();
        }
        self.text[i..].find('\n').map(|j| i + j).unwrap_or(self.text.len())
    }

    fn mv(&mut self, to: usize, shift: bool) {
        if shift {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
        self.caret = to;
        self.follow = true;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> bool {
        match vk {
            0x08 => {
                if !self.delete_sel() && self.caret > 0 {
                    let p = if ctrl { self.word_left(self.caret) } else { self.prev(self.caret) };
                    self.text.replace_range(p..self.caret, "");
                    self.caret = p;
                    self.changed = true;
                    self.follow = true;
                }
            }
            0x2E => {
                if !self.delete_sel() && self.caret < self.text.len() {
                    let n = if ctrl { self.word_right(self.caret) } else { self.next(self.caret) };
                    self.text.replace_range(self.caret..n, "");
                    self.changed = true;
                    self.follow = true;
                }
            }
            0x25 => {
                let to = if let (Some((a, _)), false) = (self.selection(), shift) {
                    a
                } else if ctrl {
                    self.word_left(self.caret)
                } else {
                    self.prev(self.caret)
                };
                self.mv(to, shift);
            }
            0x27 => {
                let to = if let (Some((_, b)), false) = (self.selection(), shift) {
                    b
                } else if ctrl {
                    self.word_right(self.caret)
                } else {
                    self.next(self.caret)
                };
                self.mv(to, shift);
            }
            0x24 => {
                let to = if ctrl { 0 } else { self.line_start(self.caret) };
                self.mv(to, shift);
            }
            0x23 => {
                let to = if ctrl { self.text.len() } else { self.line_end(self.caret) };
                self.mv(to, shift);
            }
            0x26 | 0x28 if self.multiline => {
                if shift && self.anchor.is_none() {
                    self.anchor = Some(self.caret);
                } else if !shift {
                    self.anchor = None;
                }
                self.vmove += if vk == 0x26 { -1 } else { 1 };
                self.follow = true;
            }
            0x0D => {
                if self.multiline && !ctrl {
                    self.insert("\n");
                } else {
                    self.submitted = true;
                }
            }
            0x41 if ctrl => self.select_all(),
            0x43 if ctrl => {
                let s = self.selected_text();
                if !s.is_empty() {
                    crate::clip::set_text(&s);
                }
            }
            0x58 if ctrl => {
                let s = self.selected_text();
                if !s.is_empty() {
                    crate::clip::set_text(&s);
                    self.delete_sel();
                }
            }
            0x56 if ctrl => {
                if let Some(s) = crate::clip::get_text() {
                    self.insert(&s);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn char_in(&mut self, c: char) {
        if c >= ' ' && c != '\u{7f}' {
            let mut b = [0u8; 4];
            self.insert(c.encode_utf8(&mut b));
        }
    }

    pub fn take_submit(&mut self) -> bool {
        std::mem::take(&mut self.submitted)
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }
}
