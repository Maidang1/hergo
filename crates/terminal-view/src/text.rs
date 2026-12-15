//! A lossless mapping between searchable logical lines and terminal grid cells.
use alacritty_terminal::{
    event::EventListener,
    grid::Dimensions,
    index::{Column, Line, Point},
    term::{Term, cell::Flags},
};
use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub struct TextLine {
    pub text: String,
    /// One point for each Unicode scalar, including zero-width combining marks.
    pub points: Vec<Point>,
}
#[derive(Clone, Debug, Default)]
pub struct TextSnapshot {
    pub lines: Vec<TextLine>,
}
impl TextSnapshot {
    pub fn capture<T: EventListener>(term: &Term<T>) -> Self {
        Self::capture_rows(
            term,
            -(term.history_size() as i32),
            term.screen_lines() as i32 - 1,
        )
    }
    /// Only the logical line under the pointer; hover work is independent of
    /// the number of lines retained in scrollback.
    pub fn at_point<T: EventListener>(term: &Term<T>, point: Point) -> Self {
        let first = -(term.history_size() as i32);
        let last = term.screen_lines() as i32 - 1;
        let wraps = |row| {
            term.grid()[Point::new(Line(row), Column(term.columns() - 1))]
                .flags
                .contains(Flags::WRAPLINE)
        };
        let mut start = point.line.0;
        while start > first && wraps(start - 1) {
            start -= 1;
        }
        let mut end = point.line.0;
        while end < last && wraps(end) {
            end += 1;
        }
        Self::capture_rows(term, start, end)
    }
    fn capture_rows<T: EventListener>(term: &Term<T>, start: i32, end: i32) -> Self {
        let mut lines = Vec::new();
        let mut line = TextLine::default();
        for row in start..=end {
            for col in 0..term.columns() {
                let point = Point::new(Line(row), Column(col));
                let cell = &term.grid()[point];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                line.text.push(cell.c);
                line.points.push(point);
                if let Some(zero) = cell.zerowidth() {
                    for c in zero {
                        line.text.push(*c);
                        line.points.push(point);
                    }
                }
            }
            let wrap = term.grid()[Point::new(Line(row), Column(term.columns() - 1))]
                .flags
                .contains(Flags::WRAPLINE);
            if !wrap {
                line.text.truncate(line.text.trim_end().len());
                line.points.truncate(line.text.chars().count());
                lines.push(std::mem::take(&mut line));
            }
        }
        if !line.text.is_empty() {
            lines.push(line);
        }
        if lines.is_empty() {
            lines.push(TextLine::default());
        }
        Self { lines }
    }
    pub fn plain_text(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Converts a UTF-16 range to valid UTF-8 boundaries, expanding split surrogates.
pub fn utf8_range(text: &str, range: Range<usize>) -> Range<usize> {
    let mut units = 0;
    let mut start = text.len();
    let mut end = text.len();
    for (byte, c) in text.char_indices() {
        if units <= range.start && range.start < units + c.len_utf16() {
            start = byte;
        }
        if units < range.end && range.end <= units + c.len_utf16() {
            end = byte + c.len_utf8();
        }
        if units == range.end {
            end = byte;
        }
        units += c.len_utf16();
    }
    if range.is_empty() {
        end = start;
    }
    start..end.max(start)
}

#[derive(Clone, Debug, Default)]
pub struct InputBuffer {
    pub text: String,
    /// UTF-8 offsets internally. The platform interface uses UTF-16.
    pub selection: Range<usize>,
    pub reversed: bool,
    pub marked: Option<Range<usize>>,
}
impl InputBuffer {
    pub fn utf16(&self, range: Range<usize>) -> Range<usize> {
        self.text[..range.start].encode_utf16().count()
            ..self.text[..range.end].encode_utf16().count()
    }
    pub fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .map(|r| utf8_range(&self.text, r))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        self.text.replace_range(range.clone(), text);
        let end = range.start + text.len();
        self.marked = (marked && !text.is_empty()).then_some(range.start..end);
        self.selection = selected
            .map(|r| {
                let r = utf8_range(text, r);
                range.start + r.start..range.start + r.end
            })
            .unwrap_or(end..end);
        self.reversed = false;
    }
    pub fn set(&mut self, text: String, select_all: bool) {
        let end = text.len();
        *self = Self {
            text,
            selection: if select_all { 0..end } else { end..end },
            reversed: false,
            marked: None,
        };
    }
    pub fn backspace(&mut self) {
        if self.selection.is_empty() && self.selection.start > 0 {
            self.selection.start = self.text[..self.selection.start]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i);
        }
        self.replace(None, "", false, None);
    }
    pub fn move_cursor(&mut self, key: &str, extend: bool) {
        let (head, anchor) = if self.reversed {
            (self.selection.start, self.selection.end)
        } else {
            (self.selection.end, self.selection.start)
        };
        let next = match key {
            "home" => 0,
            "end" => self.text.len(),
            "left" if !extend && !self.selection.is_empty() => self.selection.start,
            "right" if !extend && !self.selection.is_empty() => self.selection.end,
            "left" => self.text[..head]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i),
            _ => self.text[head..]
                .chars()
                .next()
                .map_or(head, |c| head + c.len_utf8()),
        };
        self.reversed = extend && next < anchor;
        self.selection = if extend {
            anchor.min(next)..anchor.max(next)
        } else {
            next..next
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn composition_replaces_marked_text_and_surrogates() {
        let mut b = InputBuffer::default();
        b.replace(None, "中😀", true, Some(1..3));
        assert_eq!(b.utf16(b.selection.clone()), 1..3);
        assert_eq!(utf8_range(&b.text, 2..3), 3..7);
        b.replace(None, "中文", false, None);
        assert_eq!(b.text, "中文");
        assert!(b.marked.is_none());
        assert_eq!(b.utf16(b.selection.clone()), 2..2);
        b.backspace();
        assert_eq!(b.text, "中");
    }
    #[test]
    fn selection_extends_backwards_and_can_cross_its_anchor() {
        let mut b = InputBuffer::default();
        b.set("中😀x".into(), false);
        b.move_cursor("left", true);
        b.move_cursor("left", true);
        assert_eq!(&b.text[b.selection.clone()], "😀x");
        assert!(b.reversed);
        b.move_cursor("right", true);
        assert_eq!(&b.text[b.selection.clone()], "x");
        b.move_cursor("left", false);
        assert_eq!(b.selection, 7..7);
        b.replace(Some(500..900), "!", true, Some(100..200));
        assert_eq!(b.text, "中😀x!");
        assert_eq!(b.selection, b.text.len()..b.text.len());
    }
}
