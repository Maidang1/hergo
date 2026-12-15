use crate::{
    Changes, Commit, Error, File, MAX_COMMITS, MAX_TEXT, Request, Status, Text,
    command::{GitBackend, WorkingFile},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
    time::Duration,
};
use tokio::{fs, io::AsyncReadExt, time::timeout};

const LIST_TIMEOUT: Duration = Duration::from_secs(15);
fn utf8(bytes: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(bytes).map_err(|_| Error::InvalidOutput)
}
pub(crate) fn valid_revision(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn missing_revision(error: &Error) -> bool {
    matches!(error, Error::Git { code: Some(1), .. })
}
fn is_valid_abs_dir(dir: &str, remote: bool) -> bool {
    if dir.is_empty() || dir.contains('\0') {
        return false;
    }
    if remote {
        dir.starts_with('/')
            || (dir.len() >= 3
                && dir.as_bytes()[0].is_ascii_alphabetic()
                && dir.as_bytes()[1] == b':'
                && matches!(dir.as_bytes()[2], b'/' | b'\\'))
    } else {
        Path::new(dir).is_absolute()
    }
}

fn validate_relative_path(path: &str) -> Result<(), Error> {
    let relative = Path::new(path);
    if path.is_empty()
        || path.contains('\0')
        || path.starts_with(['/', '\\'])
        || relative.is_absolute()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        || path
            .split(['/', '\\'])
            .any(|part| part == ".." || part.eq_ignore_ascii_case(".git"))
    {
        return Err(Error::InvalidPath);
    }
    Ok(())
}

async fn run_git(backend: &GitBackend, root: &str, args: &[&str]) -> Result<Vec<u8>, Error> {
    let owned_args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    (backend.run_git)(root.to_owned(), owned_args).await
}

async fn toplevel(backend: &GitBackend, dir: &str) -> Result<String, Error> {
    if !is_valid_abs_dir(dir, backend.is_remote) {
        return Err(Error::InvalidRepository);
    }
    let out = run_git(backend, dir, &["rev-parse", "--show-toplevel"]).await?;
    let path = utf8(&out)?;
    let path = path.strip_suffix('\n').unwrap_or(path);
    let path = path.strip_suffix('\r').unwrap_or(path);
    if !is_valid_abs_dir(path, backend.is_remote) {
        return Err(Error::InvalidRepository);
    }
    Ok(path.into())
}
async fn empty_tree(backend: &GitBackend, root: &str) -> Result<String, Error> {
    // No -w: do not modify the object database, including unborn repositories.
    let out = run_git(backend, root, &["hash-object", "-t", "tree", "--stdin"]).await?;
    let hash = utf8(&out)?.trim();
    if !valid_revision(hash) {
        return Err(Error::InvalidOutput);
    }
    Ok(hash.into())
}

/// HEAD versus the working tree, including staged, unstaged and untracked files.
/// The base object id is pinned once; no index refresh or network access occurs.
pub async fn list(dir: impl AsRef<Path>) -> Result<Changes, Error> {
    let dir = dir.as_ref().to_str().ok_or(Error::InvalidPath)?;
    list_with(&GitBackend::local(), dir).await
}

pub async fn list_with(backend: &GitBackend, dir: &str) -> Result<Changes, Error> {
    timeout(LIST_TIMEOUT, async {
        let root = toplevel(backend, dir).await?;
        let base = match run_git(
            backend,
            &root,
            &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        )
        .await
        {
            Ok(out) => utf8(&out)?.trim().to_string(),
            Err(err) if missing_revision(&err) => empty_tree(backend, &root).await?,
            Err(err) => return Err(err),
        };
        let mut changes = Changes {
            root,
            base,
            ..Changes::default()
        };
        fill_diff(backend, &mut changes).await?;
        let out = run_git(
            backend,
            &changes.root,
            &["ls-files", "--others", "--exclude-standard", "-z", "--"],
        )
        .await?;
        let mut seen: BTreeSet<_> = changes.files.iter().map(|file| file.path.clone()).collect();
        for path in utf8(&out)?.split('\0').filter(|path| !path.is_empty()) {
            if seen.insert(path.to_string()) {
                changes.files.push(File {
                    path: path.into(),
                    status: Status::Untracked,
                    untracked: true,
                    ..File::default()
                });
            }
        }
        changes.files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    })
    .await
    .map_err(|_| Error::TimedOut)?
}

/// The newest 100 commits. Signature verification is explicitly disabled even
/// when a user's Git configuration enables log.showSignature.
pub async fn log(dir: impl AsRef<Path>) -> Result<Vec<Commit>, Error> {
    let dir = dir.as_ref().to_str().ok_or(Error::InvalidPath)?;
    log_with(&GitBackend::local(), dir).await
}

pub async fn log_with(backend: &GitBackend, dir: &str) -> Result<Vec<Commit>, Error> {
    timeout(LIST_TIMEOUT, async {
        let root = toplevel(backend, dir).await?;
        if let Err(err) = run_git(
            backend,
            &root,
            &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        )
        .await
        {
            return if missing_revision(&err) {
                Ok(Vec::new())
            } else {
                Err(err)
            };
        }
        // NUL-separated fields cannot collide with unit separators in subjects.
        let limit = MAX_COMMITS.to_string();
        let out = run_git(
            backend,
            &root,
            &[
                "log",
                "--no-show-signature",
                "-n",
                &limit,
                "--pretty=format:%H%x00%s%x00%an%x00%at%x00",
            ],
        )
        .await?;
        let fields: Vec<_> = out.split(|b| *b == 0).collect();
        let mut commits = Vec::new();
        for fields in fields.as_chunks::<4>().0 {
            let hash = utf8(fields[0])?.trim_matches(['\r', '\n']);
            if !valid_revision(hash) {
                return Err(Error::InvalidOutput);
            }
            let time = utf8(fields[3])?.parse::<i64>().unwrap_or(0).max(0);
            commits.push(Commit {
                hash: hash.into(),
                subject: one_line(&String::from_utf8_lossy(fields[1]), 200),
                author: one_line(&String::from_utf8_lossy(fields[2]), 80),
                time,
            });
        }
        Ok(commits)
    })
    .await
    .map_err(|_| Error::TimedOut)?
}
fn one_line(s: &str, limit: usize) -> String {
    s.chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .into()
}

/// Compares a commit with its first parent; root commits use the empty tree.
pub async fn list_commit(dir: impl AsRef<Path>, hash: &str) -> Result<Changes, Error> {
    let dir = dir.as_ref().to_str().ok_or(Error::InvalidPath)?;
    list_commit_with(&GitBackend::local(), dir, hash).await
}

pub async fn list_commit_with(
    backend: &GitBackend,
    dir: &str,
    hash: &str,
) -> Result<Changes, Error> {
    if !valid_revision(hash) {
        return Err(Error::InvalidRevision);
    }
    timeout(LIST_TIMEOUT, async {
        let root = toplevel(backend, dir).await?;
        let got = run_git(
            backend,
            &root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{hash}^{{commit}}"),
            ],
        )
        .await?;
        if utf8(&got)?.trim() != hash {
            return Err(Error::InvalidRevision);
        }
        let base = match run_git(
            backend,
            &root,
            &["rev-parse", "--verify", "--quiet", &format!("{hash}^1")],
        )
        .await
        {
            Ok(out) => utf8(&out)?.trim().to_string(),
            Err(err) if missing_revision(&err) => empty_tree(backend, &root).await?,
            Err(err) => return Err(err),
        };
        let mut changes = Changes {
            root,
            base,
            commit: hash.into(),
            files: Vec::new(),
        };
        fill_diff(backend, &mut changes).await?;
        Ok(changes)
    })
    .await
    .map_err(|_| Error::TimedOut)?
}
async fn fill_diff(backend: &GitBackend, changes: &mut Changes) -> Result<(), Error> {
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "-M",
        "--name-status",
        "-z",
        &changes.base,
    ];
    if !changes.commit.is_empty() {
        args.push(&changes.commit);
    }
    args.push("--");
    changes.files = parse_name_status(&run_git(backend, &changes.root, &args).await?)?;
    args[4] = "--numstat";
    apply_numstat(
        &mut changes.files,
        &run_git(backend, &changes.root, &args).await?,
    )?;
    changes.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(())
}
pub(crate) fn parse_name_status(out: &[u8]) -> Result<Vec<File>, Error> {
    let mut fields = utf8(out)?.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(code) = fields.next() {
        let path = fields
            .next()
            .filter(|s| !s.is_empty())
            .ok_or(Error::InvalidOutput)?;
        let mut file = File {
            path: path.into(),
            ..File::default()
        };
        file.status = match code.as_bytes().first() {
            Some(b'A') => Status::Added,
            Some(b'D') => Status::Deleted,
            Some(b'T') => Status::TypeChanged,
            Some(b'U') => Status::Unmerged,
            Some(b'M') => Status::Modified,
            Some(b'R' | b'C') => {
                file.old_path = file.path;
                file.path = fields
                    .next()
                    .filter(|s| !s.is_empty())
                    .ok_or(Error::InvalidOutput)?
                    .into();
                if code.starts_with('R') {
                    Status::Renamed
                } else {
                    Status::Copied
                }
            }
            _ => return Err(Error::InvalidOutput),
        };
        files.push(file);
    }
    Ok(files)
}
fn apply_numstat(files: &mut [File], bytes: &[u8]) -> Result<(), Error> {
    let by_path: BTreeMap<_, _> = files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.path.clone(), i))
        .collect();
    let mut fields = utf8(bytes)?.split_terminator('\0');
    while let Some(record) = fields.next() {
        let mut parts = record.splitn(3, '\t');
        let added = parts.next().ok_or(Error::InvalidOutput)?;
        let removed = parts.next().ok_or(Error::InvalidOutput)?;
        let mut path = parts.next().ok_or(Error::InvalidOutput)?;
        if path.is_empty() {
            fields.next().ok_or(Error::InvalidOutput)?;
            path = fields.next().ok_or(Error::InvalidOutput)?;
        }
        if let Some(&index) = by_path.get(path) {
            let file = &mut files[index];
            file.binary = added == "-" || removed == "-";
            if !file.binary {
                file.added = added.parse().map_err(|_| Error::InvalidOutput)?;
                file.removed = removed.parse().map_err(|_| Error::InvalidOutput)?;
            }
        }
    }
    Ok(())
}

pub async fn read(request: &Request) -> Result<Text, Error> {
    read_with(&GitBackend::local(), request).await
}

pub async fn read_with(backend: &GitBackend, request: &Request) -> Result<Text, Error> {
    timeout(Duration::from_secs(10), read_inner(backend, request))
        .await
        .map_err(|_| Error::TimedOut)?
}
async fn read_inner(backend: &GitBackend, req: &Request) -> Result<Text, Error> {
    if !is_valid_abs_dir(&req.root, backend.is_remote)
        || !valid_revision(&req.base)
        || (!req.commit.is_empty() && !valid_revision(&req.commit))
    {
        return Err(Error::InvalidRevision);
    }
    let old_path = if req.file.old_path.is_empty() {
        &req.file.path
    } else {
        &req.file.old_path
    };
    if backend.is_remote {
        validate_relative_path(&req.file.path)?;
        validate_relative_path(old_path)?;
    } else {
        local_path(&req.root, &req.file.path).await?;
        local_path(&req.root, old_path).await?;
    }
    if req.file.binary {
        return Ok(notice("Binary file. No text preview is available."));
    }
    let mut old = Vec::new();
    let mut new = Vec::new();
    let mut large = false;
    if !req.file.untracked && req.file.status != Status::Added {
        match read_blob(backend, &req.root, &req.base, old_path).await? {
            WorkingFile::Text(data) => old = data,
            WorkingFile::Large => large = true,
            WorkingFile::Other => {
                return Ok(notice("Submodule changes cannot be previewed as text."));
            }
        }
    }
    if req.file.status != Status::Deleted {
        let current = if req.commit.is_empty() {
            (backend.read_working)(req.root.clone(), req.file.path.clone()).await?
        } else {
            read_blob(backend, &req.root, &req.commit, &req.file.path).await?
        };
        match current {
            WorkingFile::Text(data) => new = data,
            WorkingFile::Large => large = true,
            WorkingFile::Other => {
                return Ok(notice(
                    "Submodule or special-file changes cannot be previewed as text.",
                ));
            }
        }
    }
    if old.contains(&0) || new.contains(&0) {
        return Ok(notice("Binary file. No text preview is available."));
    }
    if large {
        let mut text = notice("File exceeds 1 MiB. Showing its patch when available.");
        if !req.file.untracked {
            let mut args = vec![
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                &req.base,
            ];
            if !req.commit.is_empty() {
                args.push(&req.commit);
            }
            args.extend(["--", &req.file.path]);
            if !req.file.old_path.is_empty() {
                args.push(&req.file.old_path);
            }
            match run_git(backend, &req.root, &args).await {
                Ok(patch) if !patch.contains(&0) => {
                    if let Ok(patch) = String::from_utf8(patch) {
                        text.patch = patch;
                    }
                }
                Err(Error::TimedOut) => return Err(Error::TimedOut),
                _ => {}
            }
        }
        return Ok(text);
    }
    match (String::from_utf8(old), String::from_utf8(new)) {
        (Ok(old), Ok(new)) => Ok(Text {
            old,
            new,
            ..Text::default()
        }),
        _ => Ok(notice(
            "This file is not UTF-8 text. No preview is available.",
        )),
    }
}
fn notice(message: &str) -> Text {
    Text {
        notice: message.into(),
        ..Text::default()
    }
}
async fn read_blob(
    backend: &GitBackend,
    root: &str,
    rev: &str,
    path: &str,
) -> Result<WorkingFile, Error> {
    let object = format!("{rev}:{path}");
    if utf8(&run_git(backend, root, &["cat-file", "-t", &object]).await?)?.trim() != "blob" {
        return Ok(WorkingFile::Other);
    }
    let size = run_git(backend, root, &["cat-file", "-s", &object]).await?;
    let size: usize = utf8(&size)?
        .trim()
        .parse()
        .map_err(|_| Error::InvalidOutput)?;
    if size > MAX_TEXT {
        return Ok(WorkingFile::Large);
    }
    let data = run_git(backend, root, &["cat-file", "blob", &object]).await?;
    if data.len() > MAX_TEXT {
        return Ok(WorkingFile::Large);
    }
    Ok(WorkingFile::Text(data))
}
pub(crate) async fn local_path(root: &str, path: &str) -> Result<PathBuf, Error> {
    validate_relative_path(path)?;
    let relative = Path::new(path);
    let root = fs::canonicalize(root).await?;
    let full = root.join(relative);
    let mut parent = full.parent().ok_or(Error::InvalidPath)?;
    loop {
        match fs::canonicalize(parent).await {
            Ok(resolved) => {
                return if resolved.starts_with(&root) {
                    Ok(full)
                } else {
                    Err(Error::InvalidPath)
                };
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                parent = parent.parent().ok_or(Error::InvalidPath)?
            }
            Err(err) => return Err(err.into()),
        }
    }
}
pub(crate) async fn read_local_working(root: &str, relative: &Path) -> Result<WorkingFile, Error> {
    let path_str = relative.to_str().ok_or(Error::InvalidPath)?;
    let path = local_path(root, path_str).await?;
    let metadata = fs::symlink_metadata(&path).await?;
    if metadata.file_type().is_symlink() {
        let target = fs::read_link(&path).await?;
        return Ok(WorkingFile::Text(
            target.as_os_str().as_encoded_bytes().to_vec(),
        ));
    }
    if !metadata.is_file() {
        return Ok(WorkingFile::Other);
    }
    if metadata.len() > MAX_TEXT as u64 {
        return Ok(WorkingFile::Large);
    }
    let file = fs::File::open(&path).await?;
    let mut bytes = Vec::new();
    file.take((MAX_TEXT + 1) as u64)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > MAX_TEXT {
        Ok(WorkingFile::Large)
    } else {
        Ok(WorkingFile::Text(bytes))
    }
}
