//! Link detection keeps byte ranges so callers can map UTF-8 back to grid cells.
use regex::Regex;
use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    Path {
        path: PathBuf,
        line: Option<u32>,
        column: Option<u32>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub bytes: Range<usize>,
    pub target: LinkTarget,
}

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:https?://|file://|mailto:|www\.)[^\s<>\"']+|(?:~?/|\.{1,2}/)[\p{L}\p{N}_@.+-]+(?:/[\p{L}\p{N}_@.+-]+)*(?::\d+(?::\d+)?)?|[\p{L}\p{N}_@.+-]+(?:/[\p{L}\p{N}_@.+-]+)+(?::\d+(?::\d+)?)?|[\p{L}\p{N}_-]+\.[A-Za-z][A-Za-z0-9]*(?::\d+(?::\d+)?)?"#).unwrap()
});

pub fn detect_links(text: &str, cwd: &Path, home: Option<&Path>) -> Vec<Link> {
    TOKENS
        .find_iter(text)
        .filter_map(|m| {
            let value = trim_link(m.as_str());
            let target = if value.starts_with("www.") {
                LinkTarget::Url(format!("https://{value}"))
            } else if value.contains("://") || value.starts_with("mailto:") {
                LinkTarget::Url(value.into())
            } else {
                let (path, line, column) = path_location(value);
                let path = if let Some(suffix) = path.strip_prefix("~/") {
                    home?.join(suffix)
                } else if Path::new(path).is_absolute() {
                    PathBuf::from(path)
                } else {
                    cwd.join(path)
                };
                LinkTarget::Path { path, line, column }
            };
            Some(Link {
                bytes: m.start()..m.start() + value.len(),
                target,
            })
        })
        .collect()
}
fn trim_link(mut value: &str) -> &str {
    loop {
        let Some(last) = value.chars().next_back() else {
            return value;
        };
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' | ']' | '}' => {
                let open = match last {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                value.matches(last).count() > value.matches(open).count()
            }
            _ => false,
        };
        if !trim {
            return value;
        }
        value = &value[..value.len() - last.len_utf8()];
    }
}
fn path_location(value: &str) -> (&str, Option<u32>, Option<u32>) {
    if let Some((prefix, last)) = value.rsplit_once(':')
        && let Ok(last) = last.parse()
    {
        if let Some((path, line)) = prefix.rsplit_once(':')
            && let Ok(line) = line.parse()
        {
            return (path, Some(line), Some(last));
        }
        return (prefix, Some(last), None);
    }
    (value, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls_and_relative_locations_have_exact_ranges() {
        let text = "中 (https://example.com/a_(b)). src/main.rs:12:3 ../README.md ~/x/y";
        let links = detect_links(text, Path::new("/repo"), Some(Path::new("/home/me")));
        assert_eq!(links.len(), 4);
        assert_eq!(&text[links[0].bytes.clone()], "https://example.com/a_(b)");
        assert_eq!(
            links[1].target,
            LinkTarget::Path {
                path: "/repo/src/main.rs".into(),
                line: Some(12),
                column: Some(3)
            }
        );
        assert_eq!(
            links[3].target,
            LinkTarget::Path {
                path: "/home/me/x/y".into(),
                line: None,
                column: None
            }
        );
        assert!(detect_links("just words 42", Path::new("/"), None).is_empty());
        assert_eq!(trim_link("https://host/a[b])."), "https://host/a[b]");
        let links = detect_links("/tmp ./README ../目录", Path::new("/repo"), None);
        assert_eq!(links.len(), 3);
        assert_eq!(
            links[0].target,
            LinkTarget::Path {
                path: "/tmp".into(),
                line: None,
                column: None
            }
        );
    }
}
