use serde::{Deserialize, Serialize};

pub const MAX_TEXT: usize = 1 << 20;
pub const MAX_OUTPUT: usize = 4 << 20;
pub const MAX_COMMITS: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    Untracked,
    #[default]
    Modified,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub old_path: String,
    pub status: Status,
    pub added: usize,
    pub removed: usize,
    pub untracked: bool,
    pub binary: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub root: String,
    pub base: String,
    /// Empty for working-tree changes, otherwise a pinned full commit id.
    pub commit: String,
    pub files: Vec<File>,
}
impl Changes {
    pub fn request(&self, file: &File) -> Request {
        Request {
            root: self.root.clone(),
            base: self.base.clone(),
            commit: self.commit.clone(),
            file: file.clone(),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub time: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub root: String,
    pub base: String,
    pub commit: String,
    pub file: File,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    pub old: String,
    pub new: String,
    pub patch: String,
    pub notice: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("select a workspace with a local Git repository")]
    InvalidRepository,
    #[error("invalid or missing commit")]
    InvalidRevision,
    #[error("file is outside the working tree or is Git metadata")]
    InvalidPath,
    #[error("Git is not installed or is not on PATH")]
    GitUnavailable,
    #[error("git {command} failed (exit {code:?})")]
    Git { command: String, code: Option<i32> },
    #[error("Git output is too large to display")]
    OutputLimit,
    #[error("Git request timed out")]
    TimedOut,
    #[error("invalid Git output")]
    InvalidOutput,
    #[error("this file type cannot be previewed as text")]
    UnsupportedFile,
    // Do not expose subprocess stderr or OS paths in user-facing errors.
    #[error("could not read local file or command output")]
    Io(#[from] std::io::Error),
    #[error("diff worker failed")]
    Worker,
    #[error("invalid search expression: {0}")]
    Search(#[from] regex::Error),
}
