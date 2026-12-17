use crate::{Error, MAX_DIFF_LINES, MAX_TEXT, Text};
use std::{
    ops::Range,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};
use syntect::{
    easy::HighlightLines,
    highlighting::{FontStyle, ThemeSet},
    parsing::SyntaxSet,
};

const MAX_HIGHLIGHT_LINE: usize = 4096;
const HIGHLIGHT_BUDGET: Duration = Duration::from_secs(2);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HighlightTheme {
    Light,
    #[default]
    Dark,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    /// UTF-8 byte range within one line, excluding its trailing newline.
    pub range: Range<usize>,
    pub foreground: [u8; 4],
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightedText {
    pub lines: Vec<Vec<HighlightSpan>>,
    /// The remainder is plain text after a long line, parse failure or budget.
    pub truncated: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightedDiff {
    pub old: HighlightedText,
    pub new: HighlightedText,
}

/// Highlight both sides independently, retaining multiline syntax state for
/// each document. Unknown file extensions fall back to plain text.
pub async fn highlight(
    path: impl Into<String>,
    text: Text,
    theme: HighlightTheme,
) -> Result<HighlightedDiff, Error> {
    let path = path.into();
    tokio::task::spawn_blocking(move || {
        Ok(HighlightedDiff {
            old: highlight_text(&path, &text.old, theme)?,
            new: highlight_text(&path, &text.new, theme)?,
        })
    })
    .await
    .map_err(|_| Error::Worker)?
}
/// Highlights one text in a syntax named by `language`, returning spans whose
/// ranges are byte offsets into `text`. Used by diff viewers that ask for
/// syntax per hunk.
pub fn highlight_ranges(language: &str, text: &str, theme: HighlightTheme) -> Vec<HighlightSpan> {
    if text.len() > MAX_TEXT {
        return Vec::new();
    }
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    let syntaxes = SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
    let themes = THEMES.get_or_init(ThemeSet::load_defaults);
    let syntax = syntaxes
        .find_syntax_by_token(language)
        .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
    let name = match theme {
        HighlightTheme::Light => "InspiredGitHub",
        HighlightTheme::Dark => "base16-ocean.dark",
    };
    let Some(theme) = themes.themes.get(name) else {
        return Vec::new();
    };
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut spans = Vec::new();
    let start = Instant::now();
    let mut line_start = 0usize;
    for line in text.split_inclusive('\n') {
        if line.len() > MAX_HIGHLIGHT_LINE || start.elapsed() > HIGHLIGHT_BUDGET {
            break;
        }
        let Ok(regions) = highlighter.highlight_line(line, syntaxes) else {
            break;
        };
        let visible = line.strip_suffix('\n').unwrap_or(line).len();
        let mut offset = 0;
        for (style, token) in regions {
            let end = (offset + token.len()).min(visible);
            if offset < end {
                spans.push(HighlightSpan {
                    range: line_start + offset..line_start + end,
                    foreground: [
                        style.foreground.r,
                        style.foreground.g,
                        style.foreground.b,
                        style.foreground.a,
                    ],
                    bold: style.font_style.contains(FontStyle::BOLD),
                    italic: style.font_style.contains(FontStyle::ITALIC),
                    underline: style.font_style.contains(FontStyle::UNDERLINE),
                });
            }
            offset += token.len();
        }
        line_start += line.len();
    }
    spans
}

/// Synchronous worker-thread entry point. The async entry point is [`highlight`].
pub fn highlight_text(
    path: &str,
    text: &str,
    theme: HighlightTheme,
) -> Result<HighlightedText, Error> {
    if text.len() > MAX_TEXT || text.lines().count() > MAX_DIFF_LINES {
        return Err(Error::OutputLimit);
    }
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    let syntaxes = SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
    let themes = THEMES.get_or_init(ThemeSet::load_defaults);
    let extension = Path::new(path)
        .extension()
        .and_then(|p| p.to_str())
        .unwrap_or("");
    let filename = Path::new(path)
        .file_name()
        .and_then(|p| p.to_str())
        .unwrap_or("");
    let syntax = syntaxes
        .find_syntax_by_extension(filename)
        .or_else(|| syntaxes.find_syntax_by_extension(extension))
        .or_else(|| {
            text.lines()
                .next()
                .filter(|line| line.len() <= MAX_HIGHLIGHT_LINE)
                .and_then(|line| syntaxes.find_syntax_by_first_line(line))
        })
        .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
    let name = match theme {
        HighlightTheme::Light => "InspiredGitHub",
        HighlightTheme::Dark => "base16-ocean.dark",
    };
    let theme = themes.themes.get(name).ok_or(Error::InvalidOutput)?;
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut result = HighlightedText::default();
    let start = Instant::now();
    for line in text.split_inclusive('\n') {
        if line.len() > MAX_HIGHLIGHT_LINE || start.elapsed() > HIGHLIGHT_BUDGET {
            result.truncated = true;
        }
        if result.truncated {
            result.lines.push(Vec::new());
            continue;
        }
        let Ok(regions) = highlighter.highlight_line(line, syntaxes) else {
            result.truncated = true;
            result.lines.push(Vec::new());
            continue;
        };
        let visible = line.strip_suffix('\n').unwrap_or(line).len();
        let mut offset = 0;
        let mut spans = Vec::new();
        for (style, token) in regions {
            let end = (offset + token.len()).min(visible);
            if offset < end {
                spans.push(HighlightSpan {
                    range: offset..end,
                    foreground: [
                        style.foreground.r,
                        style.foreground.g,
                        style.foreground.b,
                        style.foreground.a,
                    ],
                    bold: style.font_style.contains(FontStyle::BOLD),
                    italic: style.font_style.contains(FontStyle::ITALIC),
                    underline: style.font_style.contains(FontStyle::UNDERLINE),
                });
            }
            offset += token.len();
        }
        result.lines.push(spans);
    }
    Ok(result)
}
