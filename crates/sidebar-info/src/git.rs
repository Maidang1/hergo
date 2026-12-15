//! Local, read-only Git inspection. A missing or detached branch stays empty.
use std::path::Path;

use crate::{Info, command::CommandRunner};

pub async fn collect_git(path: &str, run: &CommandRunner) -> Info {
    let mut info = Info {
        path: path.into(),
        remote: "none".into(),
        ..Info::default()
    };
    if !Path::new(path).is_absolute() {
        return info;
    }
    if let Ok(out) = run("git", &["-C", path, "rev-parse", "--show-toplevel"]).await
        && let Some(root) = single_line(&out.data).filter(|s| Path::new(s).is_absolute())
    {
        info.repo_root = root.into();
        info.remote = "git".into();
    }
    if let Ok(out) = run(
        "git",
        &["-C", path, "symbolic-ref", "--quiet", "--short", "HEAD"],
    )
    .await
        && let Some(branch) = single_line(&out.data)
    {
        info.branch = branch.into();
        info.git_known = true;
        info.remote = "git".into();
    }
    if info.git_known
        && let Ok(out) = run(
            "git",
            &[
                "-C",
                path,
                "rev-list",
                "--left-right",
                "--count",
                "HEAD...@{upstream}",
            ],
        )
        .await
        && let Ok(text) = std::str::from_utf8(&out.data)
    {
        let counts: Vec<_> = text.split_whitespace().collect();
        if counts.len() == 2
            && let (Ok(ahead), Ok(behind)) = (counts[0].parse(), counts[1].parse())
        {
            info.ahead = ahead;
            info.behind = behind;
        }
    }
    if (info.git_known || !info.repo_root.is_empty())
        && let Ok(out) = run("git", &["-C", path, "config", "--get", "remote.origin.url"]).await
        && let Some(url) = single_line(&out.data)
    {
        info.remote = remote_kind(url).into();
    }
    info
}

fn single_line(bytes: &[u8]) -> Option<&str> {
    let value = std::str::from_utf8(bytes).ok()?.trim();
    (!value.is_empty() && !value.contains(['\r', '\n', '\0'])).then_some(value)
}

/// Only an exact host category is exposed, never credentials or the URL.
pub fn remote_kind(remote: &str) -> &'static str {
    let host = if let Some((_, rest)) = remote.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        authority
            .rsplit('@')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
    } else if let Some((prefix, _)) = remote.split_once(':') {
        prefix.rsplit('@').next().unwrap_or("")
    } else {
        ""
    };
    match host.to_ascii_lowercase().as_str() {
        "github.com" | "www.github.com" => "github",
        "gitlab.com" | "www.gitlab.com" => "gitlab",
        _ => "git",
    }
}
