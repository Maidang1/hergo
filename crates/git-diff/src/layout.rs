//! Render-independent rows. Line numbers are one-based; vector indices are zero-based.
use crate::{Error, MAX_OUTPUT, MAX_TEXT, Text};
use serde::{Deserialize, Serialize};

pub const MAX_DIFF_LINES: usize = 100_000;
const MAX_LCS_CELLS: usize = 4_000_000;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Unified,
    Split,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Context,
    Added,
    Removed,
    Hunk,
    Metadata,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_number: Option<usize>,
    pub new_number: Option<usize>,
    /// Text without its trailing newline, including an original CR if present.
    pub text: String,
    pub no_newline: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unified {
    pub lines: Vec<DiffLine>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitRow {
    pub left: Option<DiffLine>,
    pub right: Option<DiffLine>,
    pub header: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split {
    pub rows: Vec<SplitRow>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diff {
    pub unified: Unified,
    pub split: Split,
    pub notice: String,
    /// True when a very expensive edit region was represented as a replacement.
    /// All input text is still represented; only edit alignment is simplified.
    pub simplified: bool,
}

pub async fn build_diff(text: Text) -> Result<Diff, Error> {
    tokio::task::spawn_blocking(move || Diff::from_text(&text))
        .await
        .map_err(|_| Error::Worker)?
}
impl Diff {
    /// Synchronous form for callers already on a worker thread. Memory and edit
    /// work are bounded independently of the shapes of the two documents.
    pub fn from_text(text: &Text) -> Result<Self, Error> {
        let (unified, simplified) = if !text.patch.is_empty() {
            (parse_patch(&text.patch)?, false)
        } else {
            diff_lines(&text.old, &text.new)?
        };
        let split = unified.split();
        Ok(Self {
            unified,
            split,
            notice: text.notice.clone(),
            simplified,
        })
    }
}
impl Unified {
    pub fn split(&self) -> Split {
        let mut rows = Vec::new();
        let mut index = 0;
        while index < self.lines.len() {
            let line = &self.lines[index];
            match line.kind {
                LineKind::Context => rows.push(SplitRow {
                    left: Some(line.clone()),
                    right: Some(line.clone()),
                    header: None,
                }),
                LineKind::Hunk | LineKind::Metadata => rows.push(SplitRow {
                    header: Some(line.text.clone()),
                    ..SplitRow::default()
                }),
                LineKind::Added | LineKind::Removed => {
                    let mut left = Vec::new();
                    let mut right = Vec::new();
                    while index < self.lines.len() {
                        let line = &self.lines[index];
                        match line.kind {
                            LineKind::Removed => left.push(line.clone()),
                            LineKind::Added => right.push(line.clone()),
                            _ => break,
                        }
                        index += 1;
                    }
                    let length = left.len().max(right.len());
                    let mut left = left.into_iter();
                    let mut right = right.into_iter();
                    for _ in 0..length {
                        rows.push(SplitRow {
                            left: left.next(),
                            right: right.next(),
                            header: None,
                        });
                    }
                    continue;
                }
            }
            index += 1;
        }
        Split { rows }
    }
}
fn line(kind: LineKind, text: &str, old: Option<usize>, new: Option<usize>) -> DiffLine {
    DiffLine {
        kind,
        old_number: old,
        new_number: new,
        text: text.strip_suffix('\n').unwrap_or(text).into(),
        no_newline: !text.ends_with('\n'),
    }
}
fn diff_lines(old: &str, new: &str) -> Result<(Unified, bool), Error> {
    if old.len() > MAX_TEXT || new.len() > MAX_TEXT {
        return Err(Error::OutputLimit);
    }
    let old: Vec<_> = old.split_inclusive('\n').collect();
    let new: Vec<_> = new.split_inclusive('\n').collect();
    if old.len() + new.len() > MAX_DIFF_LINES {
        return Err(Error::OutputLimit);
    }
    let mut lines = Vec::new();
    let mut prefix = 0;
    while prefix < old.len().min(new.len()) && old[prefix] == new[prefix] {
        lines.push(line(
            LineKind::Context,
            old[prefix],
            Some(prefix + 1),
            Some(prefix + 1),
        ));
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (old.len() - prefix).min(new.len() - prefix)
        && old[old.len() - suffix - 1] == new[new.len() - suffix - 1]
    {
        suffix += 1;
    }
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    let cells = (a.len() + 1).saturating_mul(b.len() + 1);
    let simplified = !a.is_empty() && !b.is_empty() && cells > MAX_LCS_CELLS;
    if a.is_empty() || b.is_empty() || simplified {
        for (i, text) in a.iter().enumerate() {
            lines.push(line(LineKind::Removed, text, Some(prefix + i + 1), None));
        }
        for (i, text) in b.iter().enumerate() {
            lines.push(line(LineKind::Added, text, None, Some(prefix + i + 1)));
        }
    } else {
        let width = b.len() + 1;
        let mut lcs = vec![0u32; cells];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                lcs[i * width + j] = if a[i] == b[j] {
                    lcs[(i + 1) * width + j + 1] + 1
                } else {
                    lcs[(i + 1) * width + j].max(lcs[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                lines.push(line(
                    LineKind::Context,
                    a[i],
                    Some(prefix + i + 1),
                    Some(prefix + j + 1),
                ));
                i += 1;
                j += 1;
            } else if i < a.len()
                && (j == b.len() || lcs[(i + 1) * width + j] >= lcs[i * width + j + 1])
            {
                lines.push(line(LineKind::Removed, a[i], Some(prefix + i + 1), None));
                i += 1;
            } else {
                lines.push(line(LineKind::Added, b[j], None, Some(prefix + j + 1)));
                j += 1;
            }
        }
    }
    for i in 0..suffix {
        let oi = old.len() - suffix + i;
        let ni = new.len() - suffix + i;
        lines.push(line(LineKind::Context, old[oi], Some(oi + 1), Some(ni + 1)));
    }
    Ok((Unified { lines }, simplified))
}
fn parse_patch(patch: &str) -> Result<Unified, Error> {
    if patch.len() > MAX_OUTPUT {
        return Err(Error::OutputLimit);
    }
    let header =
        regex::Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").expect("constant regex");
    let mut lines: Vec<DiffLine> = Vec::new();
    let (mut old, mut new, mut old_left, mut new_left) = (0usize, 0usize, 0usize, 0usize);
    for text in patch.split_inclusive('\n') {
        if lines.len() >= MAX_DIFF_LINES {
            return Err(Error::OutputLimit);
        }
        if let Some(caps) = header.captures(text) {
            if old_left != 0 || new_left != 0 {
                return Err(Error::InvalidOutput);
            }
            old = caps[1].parse().map_err(|_| Error::InvalidOutput)?;
            new = caps[3].parse().map_err(|_| Error::InvalidOutput)?;
            old_left = caps
                .get(2)
                .map_or(Ok(1), |m| m.as_str().parse())
                .map_err(|_| Error::InvalidOutput)?;
            new_left = caps
                .get(4)
                .map_or(Ok(1), |m| m.as_str().parse())
                .map_err(|_| Error::InvalidOutput)?;
            old.checked_add(old_left).ok_or(Error::InvalidOutput)?;
            new.checked_add(new_left).ok_or(Error::InvalidOutput)?;
            lines.push(line(LineKind::Hunk, text, None, None));
        } else if text.starts_with("\\ No newline at end of file") {
            if let Some(last) = lines.last_mut() {
                last.no_newline = true;
            }
        } else if (old_left > 0 || new_left > 0) && text.starts_with(['+', '-', ' ']) {
            let kind = match text.as_bytes()[0] {
                b'+' => LineKind::Added,
                b'-' => LineKind::Removed,
                _ => LineKind::Context,
            };
            let mut old_number = None;
            let mut new_number = None;
            if kind != LineKind::Added {
                if old_left == 0 {
                    return Err(Error::InvalidOutput);
                }
                old_number = Some(old);
                old += 1;
                old_left -= 1;
            }
            if kind != LineKind::Removed {
                if new_left == 0 {
                    return Err(Error::InvalidOutput);
                }
                new_number = Some(new);
                new += 1;
                new_left -= 1;
            }
            lines.push(line(kind, &text[1..], old_number, new_number));
        } else {
            lines.push(line(LineKind::Metadata, text, None, None));
        }
    }
    if old_left != 0 || new_left != 0 {
        return Err(Error::InvalidOutput);
    }
    Ok(Unified { lines })
}
