//! Vi navigation over an immutable snapshot; incoming DATA never changes it.
use crate::find::{Match, find_matches};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyOutcome {
    pub exit: bool,
    pub copy: bool,
}
#[derive(Clone, Debug)]
pub struct CopyMode {
    pub lines: Vec<String>,
    pub row: usize,
    pub col: usize,
    pub anchor: Option<(usize, usize)>,
    pub linewise: bool,
    pub query: String,
    pub reverse: bool,
    pub editing_search: bool,
    pub found: Option<Match>,
    pub top: usize,
}
impl CopyMode {
    pub fn new(text: &str) -> Self {
        let lines: Vec<_> = text
            .replace("\r\n", "\n")
            .split('\n')
            .map(str::to_owned)
            .collect();
        Self {
            row: lines.len() - 1,
            col: 0,
            lines,
            anchor: None,
            linewise: false,
            query: String::new(),
            reverse: false,
            editing_search: false,
            found: None,
            top: 0,
        }
    }
    fn clamp(&mut self) {
        self.row = self.row.min(self.lines.len() - 1);
        self.col = self
            .col
            .min(self.lines[self.row].chars().count().saturating_sub(1));
    }
    pub fn ensure_visible(&mut self, rows: usize) {
        if self.row < self.top {
            self.top = self.row;
        }
        if self.row >= self.top + rows {
            self.top = self.row.saturating_sub(rows.saturating_sub(1));
        }
    }
    pub fn key(&mut self, key: &str) -> CopyOutcome {
        match key {
            "q" => {
                return CopyOutcome {
                    exit: true,
                    copy: false,
                };
            }
            "escape" | "esc" => {
                if self.anchor.is_some() || !self.query.is_empty() {
                    self.anchor = None;
                    self.query.clear();
                    self.found = None;
                } else {
                    return CopyOutcome {
                        exit: true,
                        copy: false,
                    };
                }
            }
            "enter" | "y" => {
                return CopyOutcome {
                    exit: true,
                    copy: self.anchor.is_some() || self.found.is_some(),
                };
            }
            "h" | "left" => self.col = self.col.saturating_sub(1),
            "l" | "right" => self.col += 1,
            "k" | "up" => self.row = self.row.saturating_sub(1),
            "j" | "down" => self.row += 1,
            "pageup" | "ctrl-b" => self.row = self.row.saturating_sub(15),
            "pagedown" | "ctrl-f" => self.row += 15,
            "ctrl-u" => self.row = self.row.saturating_sub(7),
            "ctrl-d" => self.row += 7,
            "0" | "home" => self.col = 0,
            "$" | "end" => self.col = self.lines[self.row].chars().count().saturating_sub(1),
            "^" => {
                self.col = self.lines[self.row]
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count()
            }
            "g" => self.row = 0,
            "G" => self.row = self.lines.len() - 1,
            "v" | "space" | "V" => {
                self.anchor = Some((self.row, self.col));
                self.linewise = key == "V";
            }
            "/" | "?" => {
                self.editing_search = true;
                self.reverse = key == "?";
            }
            "n" => self.search(self.reverse),
            "N" => self.search(!self.reverse),
            "w" | "b" | "e" | "W" | "B" | "E" => self.word(key),
            "{" | "}" => {
                let delta = if key == "{" { -1 } else { 1 };
                self.row =
                    (self.row as isize + delta).clamp(0, self.lines.len() as isize - 1) as usize;
                while self.row > 0
                    && self.row < self.lines.len() - 1
                    && !self.lines[self.row].trim().is_empty()
                {
                    self.row = (self.row as isize + delta) as usize;
                }
                self.col = 0;
            }
            _ => {}
        }
        self.clamp();
        CopyOutcome::default()
    }
    pub fn selection(&self, row: usize) -> Option<Range<usize>> {
        let Some(anchor) = self.anchor else {
            return self
                .found
                .as_ref()
                .filter(|m| m.line == row)
                .map(|m| m.chars.clone());
        };
        let cursor = (self.row, self.col);
        let (a, b) = if anchor <= cursor {
            (anchor, cursor)
        } else {
            (cursor, anchor)
        };
        if row < a.0 || row > b.0 {
            return None;
        }
        let n = self.lines[row].chars().count();
        let lo = if !self.linewise && row == a.0 {
            a.1.min(n)
        } else {
            0
        };
        let hi = if !self.linewise && row == b.0 {
            (b.1 + 1).min(n)
        } else {
            n
        };
        Some(lo..hi.max(lo))
    }
    pub fn selected_text(&self) -> String {
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                self.selection(i)
                    .map(|r| l.chars().skip(r.start).take(r.len()).collect::<String>())
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn search(&mut self, reverse: bool) {
        let matches = find_matches(&self.lines, &self.query);
        let p = (self.row, self.col);
        self.found = if reverse {
            matches
                .iter()
                .rev()
                .find(|m| (m.line, m.chars.start) < p)
                .or(matches.last())
        } else {
            matches
                .iter()
                .find(|m| (m.line, m.chars.start) > p)
                .or(matches.first())
        }
        .cloned();
        if let Some(m) = &self.found {
            self.row = m.line;
            self.col = m.chars.start;
        }
    }
    fn word(&mut self, key: &str) {
        let chars: Vec<_> = self.lines.join("\n").chars().collect();
        if chars.is_empty() {
            return;
        }
        let mut pos = (self.lines[..self.row]
            .iter()
            .map(|l| l.chars().count() + 1)
            .sum::<usize>()
            + self.col)
            .min(chars.len() - 1);
        let big = key.chars().next().unwrap().is_uppercase();
        let class = |c: char| {
            if c.is_whitespace() {
                0
            } else if big || c.is_alphanumeric() || c == '_' {
                1
            } else {
                2
            }
        };
        match key.to_lowercase().as_str() {
            "b" => {
                pos = pos.saturating_sub(1);
                while pos > 0 && class(chars[pos]) == 0 {
                    pos -= 1;
                }
                while pos > 0 && class(chars[pos - 1]) == class(chars[pos]) {
                    pos -= 1;
                }
            }
            "w" => {
                let c = class(chars[pos]);
                while pos < chars.len() - 1 && class(chars[pos]) == c {
                    pos += 1;
                }
                while pos < chars.len() - 1 && class(chars[pos]) == 0 {
                    pos += 1;
                }
            }
            _ => {
                pos = (pos + 1).min(chars.len() - 1);
                while pos < chars.len() - 1 && class(chars[pos]) == 0 {
                    pos += 1;
                }
                while pos < chars.len() - 1 && class(chars[pos + 1]) == class(chars[pos]) {
                    pos += 1;
                }
            }
        }
        self.row = 0;
        while self.row < self.lines.len() - 1 && pos > self.lines[self.row].chars().count() {
            pos -= self.lines[self.row].chars().count() + 1;
            self.row += 1;
        }
        self.col = pos;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vi_selection_reverse_linewise_and_escape() {
        let mut s = CopyMode::new("one two\n中文😀\nlast");
        s.key("g");
        s.key("w");
        assert_eq!((s.row, s.col), (0, 4));
        s.key("v");
        s.key("b");
        assert_eq!(s.selected_text(), "one t");
        s.key("esc");
        assert!(s.anchor.is_none());
        assert!(s.key("esc").exit);
        s.key("j");
        s.key("V");
        s.key("j");
        assert_eq!(s.selected_text(), "中文😀\nlast");
        assert!(s.key("y").copy);
    }
    #[test]
    fn search_wraps_and_can_be_yanked_without_selection() {
        let mut s = CopyMode::new("Foo\nx foo");
        s.query = "foo".into();
        s.search(false);
        assert_eq!((s.row, s.col), (1, 2));
        assert_eq!(s.selected_text(), "foo");
        s.search(false);
        assert_eq!((s.row, s.col), (0, 0));
        s.search(true);
        assert_eq!((s.row, s.col), (1, 2));
        assert!(s.key("enter").copy);
    }
    #[test]
    fn empty_and_wide_text_never_splits_utf8() {
        let mut s = CopyMode::new("中😀好");
        s.key("v");
        s.key("l");
        assert_eq!(s.selected_text(), "中😀");
        let mut s = CopyMode::new("");
        for k in ["w", "b", "e", "$", "G", "j", "l"] {
            s.key(k);
        }
        assert_eq!((s.row, s.col), (0, 0));
    }
}
