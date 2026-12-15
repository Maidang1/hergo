use super::*;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[cfg(unix)]
use std::path::Path;

struct Repo {
    path: PathBuf,
}
impl Repo {
    fn empty() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "herdr-diff-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        let repo = Self { path };
        repo.git(&["init", "-b", "topic"]);
        repo
    }
    fn new(files: &[(&str, &[u8])]) -> Self {
        let repo = Self::empty();
        for (name, data) in files {
            repo.write(name, data);
        }
        repo.commit("first", &[], 1);
        repo
    }
    fn write(&self, name: &str, data: &[u8]) {
        let path = self.path.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn git(&self, args: &[&str]) -> String {
        self.git_input(args, "")
    }
    fn git_input(&self, args: &[&str], input: &str) -> String {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&self.path)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.path.join("absent-config"));
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    fn commit(&self, message: &str, parents: &[&str], time: usize) -> String {
        self.git(&["add", "--all"]);
        let tree = self.git(&["write-tree"]);
        let parents = parents
            .iter()
            .map(|hash| format!("parent {hash}\n"))
            .collect::<String>();
        let data = format!(
            "tree {tree}\n{parents}author Fixture <fixture@example.invalid> {time} +0000\ncommitter Fixture <fixture@example.invalid> {time} +0000\n\n{message}\n"
        );
        let hash = self.git_input(&["hash-object", "-t", "commit", "-w", "--stdin"], &data);
        self.git(&["update-ref", "refs/heads/topic", &hash]);
        hash
    }
    fn root(&self) -> &str {
        self.path.to_str().unwrap()
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
fn file<'a>(changes: &'a Changes, path: &str) -> &'a File {
    changes
        .files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("missing {path}: {:?}", changes.files))
}
async fn preview(changes: &Changes, path: &str) -> Text {
    read(&changes.request(file(changes, path))).await.unwrap()
}

#[tokio::test]
async fn staged_unstaged_untracked_and_ignored_preserve_index() {
    let repo = Repo::new(&[
        ("main.rs", b"old\n"),
        (".gitignore", b"ignored\n"),
        ("staged", b"old\n"),
    ]);
    repo.write("main.rs", b"staged\n");
    repo.write("staged", b"only staged\n");
    repo.git(&["add", "--", "main.rs", "staged"]);
    repo.write("main.rs", b"working\n");
    repo.write("new file", b"new\n");
    repo.write("ignored", b"ignored\n");
    let index = fs::read(repo.path.join(".git/index")).unwrap();
    let changes = list(&repo.path).await.unwrap();
    assert_eq!(changes.files.len(), 3);
    assert_eq!(file(&changes, "main.rs").added, 1);
    assert_eq!(file(&changes, "main.rs").removed, 1);
    let text = preview(&changes, "main.rs").await;
    assert_eq!(
        (text.old.as_str(), text.new.as_str()),
        ("old\n", "working\n")
    );
    assert_eq!(preview(&changes, "staged").await.new, "only staged\n");
    assert!(file(&changes, "new file").untracked);
    assert_eq!(preview(&changes, "new file").await.new, "new\n");
    assert_eq!(fs::read(repo.path.join(".git/index")).unwrap(), index);
}

#[tokio::test]
async fn rename_delete_and_literal_paths() {
    let (old, new) = if cfg!(windows) {
        ("old name", "new name")
    } else {
        ("old\tname", "new\nname")
    };
    let repo = Repo::new(&[
        (old, b"rename\n"),
        ("gone", b"deleted\n"),
        ("[ab].txt", b"literal\n"),
    ]);
    repo.git(&["mv", "--", old, new]);
    fs::remove_file(repo.path.join("gone")).unwrap();
    repo.write("[ab].txt", b"changed\n");
    let changes = list(&repo.path).await.unwrap();
    assert_eq!(changes.files.len(), 3);
    let renamed = file(&changes, new);
    assert_eq!(renamed.status, Status::Renamed);
    assert_eq!(renamed.old_path, old);
    let text = preview(&changes, new).await;
    assert_eq!(text.old, text.new);
    assert_eq!(preview(&changes, "gone").await.old, "deleted\n");
    assert_eq!(preview(&changes, "[ab].txt").await.new, "changed\n");
}

#[tokio::test]
async fn unborn_and_linked_worktree() {
    let empty = Repo::empty();
    empty.write("staged", b"first\n");
    empty.git(&["add", "--", "staged"]);
    empty.write("untracked", b"second\n");
    assert!(log(&empty.path).await.unwrap().is_empty());
    let changes = list(&empty.path).await.unwrap();
    assert_eq!(changes.files.len(), 2);
    assert_eq!(preview(&changes, "staged").await.new, "first\n");
    assert!(preview(&changes, "staged").await.old.is_empty());
    let repo = Repo::new(&[("file", b"old\n")]);
    let holder = Repo::empty();
    let linked = holder.path.join("linked");
    repo.git(&["worktree", "add", "-b", "linked", linked.to_str().unwrap()]);
    fs::write(linked.join("file"), "new\n").unwrap();
    let changes = list(&linked).await.unwrap();
    assert_eq!(preview(&changes, "file").await.new, "new\n");
    assert!(list(&repo.path).await.unwrap().files.is_empty());
}

#[tokio::test]
async fn history_and_root_commit_ignore_working_tree() {
    let repo = Repo::new(&[("file", b"one\n")]);
    let first = repo.git(&["rev-parse", "HEAD"]);
    repo.write("file", b"two\n");
    repo.write("added", b"new\n");
    let second = repo.commit("second change", &[&first], 2);
    repo.write("file", b"dirty\n");
    repo.write("untracked", b"dirty\n");
    let commits = log(&repo.path).await.unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(
        commits[0],
        Commit {
            hash: second.clone(),
            subject: "second change".into(),
            author: "Fixture".into(),
            time: 2
        }
    );
    let changes = list_commit(&repo.path, &second).await.unwrap();
    assert_eq!(changes.base, first);
    assert_eq!(changes.files.len(), 2);
    let text = preview(&changes, "file").await;
    assert_eq!((text.old.as_str(), text.new.as_str()), ("one\n", "two\n"));
    let changes = list_commit(&repo.path, &first).await.unwrap();
    assert_eq!(changes.files.len(), 1);
    assert_eq!(preview(&changes, "file").await.new, "one\n");
    assert!(list_commit(&repo.path, "HEAD").await.is_err());
    assert!(list_commit(&repo.path, &"c".repeat(40)).await.is_err());
}

#[tokio::test]
async fn merge_diff_uses_first_parent() {
    let repo = Repo::new(&[("file", b"base\n")]);
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("file", b"first parent\n");
    let first_parent = repo.commit("first parent", &[&base], 2);
    repo.write("file", b"second parent\n");
    let second_parent = repo.commit("second parent", &[&base], 3);
    repo.write("file", b"merge\n");
    let merge = repo.commit("merge", &[&first_parent, &second_parent], 4);
    let changes = list_commit(&repo.path, &merge).await.unwrap();
    assert_eq!(changes.base, first_parent);
    let text = preview(&changes, "file").await;
    assert_eq!(text.old, "first parent\n");
    assert_eq!(text.new, "merge\n");
}

#[tokio::test]
async fn history_is_limited_to_one_hundred() {
    let repo = Repo::new(&[]);
    let mut previous = repo.git(&["rev-parse", "HEAD"]);
    for i in 2..=102 {
        previous = repo.commit(&format!("commit {i}"), &[&previous], i);
    }
    let commits = log(&repo.path).await.unwrap();
    assert_eq!(commits.len(), MAX_COMMITS);
    assert_eq!(commits[0].hash, previous);
    assert_eq!(commits.last().unwrap().time, 3);
}

#[tokio::test]
async fn large_binary_and_non_utf8_previews_are_bounded() {
    let large = "unchanged line\n".repeat(80_000);
    let repo = Repo::new(&[("large", large.as_bytes()), ("binary-tracked", b"a\0b")]);
    repo.write("large", format!("{large}changed\n").as_bytes());
    repo.write("binary-tracked", b"x\0y");
    repo.write("binary", b"a\0b");
    repo.write("encoding", &[0xff, 0xfe]);
    repo.write("huge-untracked", &vec![b'x'; MAX_TEXT + 1]);
    let changes = list(&repo.path).await.unwrap();
    let text = preview(&changes, "large").await;
    assert!(text.old.is_empty() && text.new.is_empty());
    assert!(text.patch.contains("+changed"));
    assert!(text.patch.len() <= MAX_OUTPUT);
    let diff = Diff::from_text(&text).unwrap();
    assert!(
        diff.unified
            .lines
            .iter()
            .any(|line| line.kind == LineKind::Added && line.text == "changed")
    );
    for name in ["binary", "binary-tracked", "encoding", "huge-untracked"] {
        let text = preview(&changes, name).await;
        assert!(!text.notice.is_empty(), "{name}");
        assert!(text.old.is_empty() && text.new.is_empty() && text.patch.is_empty());
    }
    // A full replacement over the subprocess cap gives a notice without a patch.
    repo.write("large", &vec![b'z'; MAX_OUTPUT + 1]);
    let text = preview(&changes, "large").await;
    assert!(!text.notice.is_empty() && text.patch.is_empty());
}

#[tokio::test]
async fn path_boundaries_and_submodules() {
    let repo = Repo::new(&[("file", b"old\n")]);
    for path in [
        "../private",
        ".git/config",
        ".GIT/config",
        "a/../../private",
        "a\\..\\private",
        "",
        "/absolute",
        "nul\0path",
    ] {
        assert!(
            crate::git::local_path(repo.root(), path).await.is_err(),
            "{path:?}"
        );
    }
    let hash = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{hash},submodule"),
    ]);
    let tree = repo.git(&["write-tree"]);
    let data = format!(
        "tree {tree}\nparent {hash}\nauthor Fixture <f@example.invalid> 2 +0000\ncommitter Fixture <f@example.invalid> 2 +0000\n\nsubmodule\n"
    );
    let commit = repo.git_input(&["hash-object", "-t", "commit", "-w", "--stdin"], &data);
    let changes = list_commit(&repo.path, &commit).await.unwrap();
    assert!(
        preview(&changes, "submodule")
            .await
            .notice
            .contains("Submodule")
    );
    assert!(list("relative").await.is_err());
    assert!(list(std::env::temp_dir()).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn symlinks_are_previewed_as_link_text_and_parent_escape_is_rejected() {
    use std::os::unix::fs::symlink;
    let repo = Repo::new(&[]);
    let outside = Repo::new(&[("secret", b"secret contents")]);
    symlink(&outside.path, repo.path.join("escape")).unwrap();
    assert!(
        crate::git::local_path(repo.root(), "escape/secret")
            .await
            .is_err()
    );
    symlink(outside.path.join("secret"), repo.path.join("link")).unwrap();
    let changes = list(&repo.path).await.unwrap();
    let text = preview(&changes, "link").await;
    assert_eq!(Path::new(&text.new), outside.path.join("secret"));
    assert!(!text.new.contains("secret contents"));
}

#[cfg(unix)]
#[tokio::test]
async fn log_does_not_launch_signature_verification() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new(&[]);
    let tree = repo.git(&["write-tree"]);
    let signed = format!(
        "tree {tree}\nauthor Fixture <f@example.invalid> 1 +0000\ncommitter Fixture <f@example.invalid> 1 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n fake signature\n -----END PGP SIGNATURE-----\n\nsigned fixture\n"
    );
    let hash = repo.git_input(&["hash-object", "-t", "commit", "-w", "--stdin"], &signed);
    repo.git(&["update-ref", "refs/heads/topic", &hash]);
    repo.write(
        "gpg-sentinel",
        b"#!/bin/sh\ntouch \"$(dirname \"$0\")/gpg-was-called\"\nexit 1\n",
    );
    fs::set_permissions(
        repo.path.join("gpg-sentinel"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    repo.git(&["config", "log.showSignature", "true"]);
    repo.git(&[
        "config",
        "gpg.program",
        repo.path.join("gpg-sentinel").to_str().unwrap(),
    ]);
    assert_eq!(log(&repo.path).await.unwrap()[0].hash, hash);
    assert!(!repo.path.join("gpg-was-called").exists());
}

#[test]
fn layouts_preserve_line_numbers_newlines_and_unbalanced_replacements() {
    let diff = Diff::from_text(&Text {
        old: "same\nold\ntail\n".into(),
        new: "same\nnew\nextra\ntail".into(),
        ..Text::default()
    })
    .unwrap();
    let lines = &diff.unified.lines;
    assert_eq!(lines[0].kind, LineKind::Context);
    assert_eq!(lines[1].old_number, Some(2));
    assert!(
        lines
            .iter()
            .any(|line| line.new_number == Some(4) && line.no_newline)
    );
    assert_eq!(diff.split.rows.len(), 4);
    assert!(diff.split.rows[3].left.is_none());
    assert_eq!(diff.split.rows[1].left.as_ref().unwrap().text, "old");
    assert_eq!(diff.split.rows[1].right.as_ref().unwrap().text, "new");
    let empty = Diff::from_text(&Text::default()).unwrap();
    assert!(empty.unified.lines.is_empty() && empty.split.rows.is_empty());
}

#[test]
fn layout_matches_reconstruct_both_inputs_and_simplifies_expensive_regions() {
    let inputs = [
        "",
        "a",
        "a\n",
        "a\na\n",
        "b\na\nc\n",
        "a\n\nb\n",
        "😀\r\n尾",
    ];
    for old in inputs {
        for new in inputs {
            let diff = Diff::from_text(&Text {
                old: old.into(),
                new: new.into(),
                ..Text::default()
            })
            .unwrap();
            let reconstruct = |side| {
                diff.unified
                    .lines
                    .iter()
                    .filter(|l| l.kind != side)
                    .map(|l| format!("{}{}", l.text, if l.no_newline { "" } else { "\n" }))
                    .collect::<String>()
            };
            assert_eq!(reconstruct(LineKind::Added), old);
            assert_eq!(reconstruct(LineKind::Removed), new);
        }
    }
    let diff = Diff::from_text(&Text {
        old: "old\n".repeat(2100),
        new: "new\n".repeat(2100),
        ..Text::default()
    })
    .unwrap();
    assert!(diff.simplified);
    assert_eq!(diff.unified.lines.len(), 4200);
    assert!(
        Diff::from_text(&Text {
            old: "x".repeat(MAX_TEXT + 1),
            ..Text::default()
        })
        .is_err()
    );
}

#[tokio::test]
async fn async_layout_highlighting_and_search() {
    let text = Text {
        old: "fn old() {\n    let 世界 = 1;\n}\n".into(),
        new: "fn new() {\n    let 世界 = 2;\n}\n".into(),
        ..Text::default()
    };
    let diff = build_diff(text.clone()).await.unwrap();
    let styles = highlight("test.rs", text, HighlightTheme::Dark)
        .await
        .unwrap();
    assert!(!styles.old.truncated && !styles.new.truncated);
    assert_eq!(styles.new.lines.len(), 3);
    assert!(styles.new.lines[0].len() > 1);
    let search = Search::new("世界", SearchOptions::default()).unwrap();
    let results = search.unified(&diff.unified);
    assert_eq!(results.matches.len(), 2);
    for found in &results.matches {
        assert_eq!(
            &diff.unified.lines[found.row].text[found.range.clone()],
            "世界"
        );
    }
    assert_eq!(results.next(None, false), Some(0));
    assert_eq!(results.next(Some(0), true), Some(1));
    assert_eq!(search.split(&diff.split).matches.len(), 2);
    assert!(
        Search::new(
            "[",
            SearchOptions {
                regex: true,
                ..SearchOptions::default()
            }
        )
        .is_err()
    );
    assert!(
        Search::new("", SearchOptions::default())
            .unwrap()
            .unified(&diff.unified)
            .matches
            .is_empty()
    );
    let long = highlight_text("x.rs", &"x".repeat(5000), HighlightTheme::Dark).unwrap();
    assert!(long.truncated && long.lines[0].is_empty());
    let plain = highlight_text("file.unknownext", "hi\n", HighlightTheme::Light).unwrap();
    assert!(!plain.truncated);
}

#[test]
fn regex_search_smart_case_and_result_limit() {
    let diff = Diff::from_text(&Text {
        old: "Same\n".into(),
        new: "Same\nError error\n".into(),
        ..Text::default()
    })
    .unwrap();
    let find = |query, options| Search::new(query, options).unwrap().unified(&diff.unified);
    assert_eq!(find("error", SearchOptions::default()).matches.len(), 2);
    assert_eq!(find("Error", SearchOptions::default()).matches.len(), 1);
    assert_eq!(
        find(
            "same",
            SearchOptions {
                changed_only: true,
                ..SearchOptions::default()
            }
        )
        .matches
        .len(),
        0
    );
    assert_eq!(
        find(
            "E.*r",
            SearchOptions {
                regex: true,
                ..SearchOptions::default()
            }
        )
        .matches
        .len(),
        1
    );
    let diff = Diff::from_text(&Text {
        new: "x".repeat(MAX_SEARCH_MATCHES + 1),
        ..Text::default()
    })
    .unwrap();
    let results = Search::new("x", SearchOptions::default())
        .unwrap()
        .unified(&diff.unified);
    assert_eq!(results.matches.len(), MAX_SEARCH_MATCHES);
    assert!(results.truncated);
}

#[test]
fn patch_headers_and_missing_newline_are_modeled() {
    let text = Text { patch: "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1,2 @@\n-old\n+new\n+last\n\\ No newline at end of file\n".into(), ..Text::default() };
    let diff = Diff::from_text(&text).unwrap();
    let last = diff.unified.lines.last().unwrap();
    assert_eq!(last.new_number, Some(2));
    assert!(last.no_newline);
    assert!(
        diff.split
            .rows
            .iter()
            .any(|r| r.header.as_deref().is_some_and(|s| s.starts_with("@@")))
    );
    assert!(crate::git::parse_name_status(b"R100\0old\0").is_err());
    assert!(crate::git::parse_name_status(b"M\0\xff\0").is_err());
}

#[tokio::test]
async fn inherited_git_environment_cannot_redirect_requests() {
    const CHILD: &str = "HERDR_DIFF_ENVIRONMENT_CHILD";
    if let Some(path) = std::env::var_os(CHILD) {
        let changes = list(PathBuf::from(path)).await.unwrap();
        assert_eq!(preview(&changes, "file").await.new, "working\n");
        return;
    }
    // A separate test process keeps environment mutation out of parallel tests.
    let repo = Repo::new(&[("file", b"old\n")]);
    repo.write("file", b"working\n");
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::inherited_git_environment_cannot_redirect_requests",
        ])
        .env(CHILD, &repo.path)
        .env("GIT_DIR", "/not/this/repository")
        .env("GIT_WORK_TREE", "/not/this/worktree")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "diff.external")
        .env("GIT_CONFIG_VALUE_0", "must-not-run")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[tokio::test]
async fn remote_backend_lists_logs_and_reads_without_local_filesystem() {
    let head = "1111111111111111111111111111111111111111";
    let parent = "0000000000000000000000000000000000000000";
    let backend = GitBackend {
        is_remote: true,
        run_git: Arc::new(move |root, args| {
            Box::pin(async move {
                assert_eq!(root, "/srv/nonexistent-remote-repo");
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                match refs.as_slice() {
                    ["rev-parse", "--show-toplevel"] => {
                        Ok(b"/srv/nonexistent-remote-repo\n".to_vec())
                    }
                    ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"] => {
                        Ok(format!("{head}\n").into_bytes())
                    }
                    ["rev-parse", "--verify", "--quiet", p] if p.ends_with("^1") => {
                        Ok(format!("{parent}\n").into_bytes())
                    }
                    ["rev-parse", "--verify", "--quiet", p] if p.ends_with("^{commit}") => {
                        Ok(format!("{head}\n").into_bytes())
                    }
                    [
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        "-M",
                        "--name-status",
                        "-z",
                        ..,
                    ] => Ok(b"M\0src/lib.rs\0".to_vec()),
                    [
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        "-M",
                        "--numstat",
                        "-z",
                        ..,
                    ] => Ok(b"2\t1\tsrc/lib.rs\0".to_vec()),
                    ["ls-files", "--others", "--exclude-standard", "-z", "--"] => {
                        Ok(b"notes.txt\0".to_vec())
                    }
                    ["log", ..] => {
                        Ok(format!("{head}\0remote commit\0alice\01700000000\0").into_bytes())
                    }
                    ["cat-file", "-t", obj] if obj.ends_with(":src/lib.rs") => {
                        Ok(b"blob\n".to_vec())
                    }
                    ["cat-file", "-s", obj] if obj.ends_with(":src/lib.rs") => Ok(b"5\n".to_vec()),
                    ["cat-file", "blob", obj] if obj.ends_with(":src/lib.rs") => {
                        Ok(b"old;\n".to_vec())
                    }
                    other => panic!("unexpected git args: {other:?}"),
                }
            })
        }),
        read_working: Arc::new(|root, path| {
            Box::pin(async move {
                assert_eq!(root, "/srv/nonexistent-remote-repo");
                match path.as_str() {
                    "src/lib.rs" => Ok(WorkingFile::Text(b"new;\n".to_vec())),
                    "notes.txt" => Ok(WorkingFile::Text(b"todo\n".to_vec())),
                    _ => Err(Error::InvalidPath),
                }
            })
        }),
    };

    let changes = list_with(&backend, "/srv/nonexistent-remote-repo")
        .await
        .unwrap();
    assert_eq!(changes.files.len(), 2);
    assert_eq!(changes.files[0].path, "notes.txt");
    assert_eq!(changes.files[1].path, "src/lib.rs");

    let commits = log_with(&backend, "/srv/nonexistent-remote-repo")
        .await
        .unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].subject, "remote commit");

    let commit_changes = list_commit_with(&backend, "/srv/nonexistent-remote-repo", head)
        .await
        .unwrap();
    assert_eq!(commit_changes.files.len(), 1);

    let text = read_with(&backend, &changes.request(&changes.files[1]))
        .await
        .unwrap();
    assert_eq!(text.old, "old;\n");
    assert_eq!(text.new, "new;\n");

    let mut bad_req = changes.request(&changes.files[1]);
    bad_req.file.path = "../etc/passwd".into();
    assert!(matches!(
        read_with(&backend, &bad_req).await,
        Err(Error::InvalidPath)
    ));
}
