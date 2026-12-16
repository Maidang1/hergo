use crate::text::TextSnapshot;
use regex::{Regex, RegexBuilder};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub chars: Range<usize>,
}

fn compile(query: &str) -> Option<Regex> {
    if query.is_empty() {
        return None;
    }
    RegexBuilder::new(&regex::escape(query))
        .case_insensitive(!query.chars().any(char::is_uppercase))
        .build()
        .ok()
}

fn collect_matches<'a>(re: &Regex, lines: impl Iterator<Item = &'a str>) -> Vec<Match> {
    let mut matches = Vec::new();
    for (line, text) in lines.enumerate() {
        let mut byte = 0;
        let mut char_offset = 0;
        while byte < text.len() {
            let Some(m) = re.find_at(text, byte) else {
                break;
            };
            let start = char_offset + text[byte..m.start()].chars().count();
            matches.push(Match {
                line,
                chars: start..start + m.as_str().chars().count(),
            });
            byte = m.start() + text[m.start()..].chars().next().unwrap().len_utf8();
            char_offset = start + 1;
        }
    }
    matches
}

/// Literal smart-case search, including overlapping matches. Regex is only
/// used for Unicode case folding; metacharacters in the query are escaped.
pub fn find_matches(lines: &[String], query: &str) -> Vec<Match> {
    let Some(re) = compile(query) else {
        return Vec::new();
    };
    collect_matches(&re, lines.iter().map(String::as_str))
}

#[derive(Clone, Debug, Default)]
pub struct FindState {
    pub open: bool,
    pub query: String,
    pub matches: Vec<Match>,
    pub selected: Option<usize>,
    pub(crate) snapshot: TextSnapshot,
    pub(crate) revision: u64,
    matcher: Option<(String, Regex)>,
}
impl FindState {
    pub fn search(&mut self, snapshot: TextSnapshot, query: String) {
        let same = self.query == query;
        let previous = self.selected.and_then(|i| self.matches.get(i)).cloned();
        let reuse = self
            .matcher
            .as_ref()
            .is_some_and(|(cached, _)| cached == &query);
        if !reuse {
            self.matcher = compile(&query).map(|re| (query.clone(), re));
        }
        self.query = query;
        self.matches = match &self.matcher {
            Some((_, re)) => collect_matches(re, snapshot.lines.iter().map(|l| l.text.as_str())),
            None => Vec::new(),
        };
        self.selected = if same {
            previous.and_then(|p| self.matches.iter().position(|m| *m == p))
        } else {
            None
        }
        .or_else(|| self.matches.len().checked_sub(1));
        self.snapshot = snapshot;
        self.revision = self.revision.wrapping_add(1);
    }
    /// Enter goes toward older output; Shift+Enter toward newer output.
    pub fn step(&mut self, newer: bool) {
        if self.matches.is_empty() {
            self.selected = None;
            return;
        }
        let n = self.matches.len();
        let i = self.selected.unwrap_or(n - 1);
        self.selected = Some(if newer { (i + 1) % n } else { (i + n - 1) % n });
    }
    pub fn count_label(&self) -> String {
        if self.query.is_empty() {
            String::new()
        } else {
            format!(
                "{}/{}",
                self.selected.map_or(0, |i| i + 1),
                self.matches.len()
            )
        }
    }
    pub fn close(&mut self) {
        self.open = false;
        self.matches.clear();
        self.selected = None;
        self.revision = self.revision.wrapping_add(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_smart_case_overlapping_unicode() {
        let lines = vec!["中😀 Foo foo aaaa [x]".into()];
        let m = find_matches(&lines, "foo");
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].chars, 3..6);
        assert_eq!(find_matches(&lines, "Foo").len(), 1);
        assert_eq!(find_matches(&lines, "aaa").len(), 2);
        assert_eq!(find_matches(&lines, "[x]").len(), 1);
        assert!(find_matches(&lines, "").is_empty());
    }
    #[test]
    fn next_is_older_and_wraps() {
        let mut s = FindState {
            query: "x".into(),
            matches: find_matches(&["x x x".into()], "x"),
            selected: Some(2),
            ..Default::default()
        };
        s.step(false);
        assert_eq!(s.selected, Some(1));
        s.step(true);
        assert_eq!(s.count_label(), "3/3");
        s.step(true);
        assert_eq!(s.selected, Some(0));
        s.close();
        assert_eq!(s.query, "x");
        assert!(s.matches.is_empty());
    }
}
