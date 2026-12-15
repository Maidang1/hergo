//! Async, read-only Git history and diff loading with bounded previews.
//! [`Changes::request`] pins revisions when a user selects a file. CPU-heavy
//! layout and highlighting are available through [`build_diff`] and [`highlight`].
mod command;
mod git;
mod highlight;
mod layout;
mod model;
mod search;
pub use command::{GitBackend, WorkingFile};
pub use git::{list, list_commit, list_commit_with, list_with, log, log_with, read, read_with};
pub use highlight::*;
pub use layout::*;
pub use model::*;
pub use search::*;

#[cfg(test)]
mod tests;
