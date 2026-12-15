use crate::{Error, LineKind, Split, Unified};
use regex::{Regex, RegexBuilder};
use std::ops::Range;

pub const MAX_SEARCH_MATCHES: usize = 10_000;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchCase {
    Sensitive,
    Insensitive,
    #[default]
    Smart,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub regex: bool,
    pub case: SearchCase,
    pub changed_only: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Unified,
    Old,
    New,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    /// Zero-based unified line or split row index.
    pub row: usize,
    pub side: Side,
    /// UTF-8 byte offsets into the row's text, safe to slice directly.
    pub range: Range<usize>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub matches: Vec<SearchMatch>,
    pub truncated: bool,
}
impl SearchResults {
    /// Wraparound navigation. `None` starts at the first/last match.
    pub fn next(&self, selected: Option<usize>, backwards: bool) -> Option<usize> {
        let len = self.matches.len();
        if len == 0 {
            return None;
        }
        match selected.filter(|n| *n < len) {
            None => Some(if backwards { len - 1 } else { 0 }),
            Some(n) => Some(if backwards {
                (n + len - 1) % len
            } else {
                (n + 1) % len
            }),
        }
    }
}
pub struct Search {
    expression: Option<Regex>,
    changed_only: bool,
}
impl Search {
    pub fn new(query: &str, options: SearchOptions) -> Result<Self, Error> {
        if query.len() > 4096 {
            return Err(Error::OutputLimit);
        }
        if query.is_empty() {
            return Ok(Self {
                expression: None,
                changed_only: options.changed_only,
            });
        }
        let insensitive = match options.case {
            SearchCase::Sensitive => false,
            SearchCase::Insensitive => true,
            SearchCase::Smart => !query.chars().any(char::is_uppercase),
        };
        let pattern = if options.regex {
            query.to_string()
        } else {
            regex::escape(query)
        };
        let expression = RegexBuilder::new(&pattern)
            .case_insensitive(insensitive)
            .size_limit(1 << 20)
            .dfa_size_limit(1 << 20)
            .build()?;
        Ok(Self {
            expression: Some(expression),
            changed_only: options.changed_only,
        })
    }
    fn add(
        &self,
        result: &mut SearchResults,
        row: usize,
        side: Side,
        kind: LineKind,
        text: &str,
    ) -> bool {
        if self.changed_only && !matches!(kind, LineKind::Added | LineKind::Removed) {
            return true;
        }
        let Some(expression) = &self.expression else {
            return true;
        };
        for found in expression.find_iter(text) {
            if result.matches.len() == MAX_SEARCH_MATCHES {
                result.truncated = true;
                return false;
            }
            result.matches.push(SearchMatch {
                row,
                side,
                range: found.range(),
            });
        }
        true
    }
    pub fn unified(&self, diff: &Unified) -> SearchResults {
        let mut result = SearchResults::default();
        for (row, line) in diff.lines.iter().enumerate() {
            if !self.add(&mut result, row, Side::Unified, line.kind, &line.text) {
                break;
            }
        }
        result
    }
    pub fn split(&self, diff: &Split) -> SearchResults {
        let mut result = SearchResults::default();
        'rows: for (row, line) in diff.rows.iter().enumerate() {
            for (side, line) in [(Side::Old, &line.left), (Side::New, &line.right)] {
                if let Some(line) = line
                    && !self.add(&mut result, row, side, line.kind, &line.text)
                {
                    break 'rows;
                }
            }
        }
        result
    }
}
