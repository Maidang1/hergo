//! Read-only data model for workspace sidebar metadata.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// One pane as the collector sees it: identity only, never its content.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneSource {
    pub id: String,
    pub terminal_id: String,
}

/// One workspace whose Git metadata and listening ports are collected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSource {
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub panes: Vec<PaneSource>,
}

/// Everything the collector needs: a target and its workspaces in server order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub target_id: u64,
    pub workspaces: Vec<WorkspaceSource>,
}

/// A pane as published by the session snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneSnapshot {
    pub id: String,
    pub terminal_id: String,
    pub cwd: String,
}

/// A tab and its panes, in snapshot order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabSnapshot {
    pub id: String,
    pub panes: Vec<PaneSnapshot>,
}

/// A workspace and its tabs, in snapshot order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub id: String,
    pub checkout_path: String,
    pub machine: Option<String>,
    pub tabs: Vec<TabSnapshot>,
}

/// The session state handed to [`Collector::update`].
///
/// Only a fresh, ready snapshot is used; stale or connecting states are ignored
/// so the sidebar never shows metadata for a session it is no longer in sync
/// with.
///
/// [`Collector::update`]: crate::Collector::update
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublishedSnapshot {
    pub target_id: u64,
    pub stale: bool,
    /// Whether the session reached its ready state.
    pub ready: bool,
    pub workspaces: Vec<WorkspaceSnapshot>,
}

/// Local metadata for one workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub path: String,
    /// The checked-out branch. Empty when HEAD is detached or the folder is
    /// not a Git repository; a default branch name is never invented.
    pub branch: String,
    /// Host category: `none` (no repository established), `git`, `github` or
    /// `gitlab`. Credentials and repository URLs never leave the collector.
    pub remote: String,
    pub repo_root: String,
    pub ahead: usize,
    pub behind: usize,
    /// Whether the workspace is a Git repository on a branch.
    pub git_known: bool,
    /// Whether the listening ports are known to be complete.
    pub ports_known: bool,
    pub ports: Vec<u16>,
}

/// One workspace's metadata together with the fingerprint of its source.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// SHA-256 fingerprint of the [`WorkspaceSource`] this entry describes.
    ///
    /// An entry whose fingerprint and info equal the previously published
    /// entry can be reused as is, so unchanged workspaces need no
    /// re-assembly.
    pub fingerprint: String,
    pub info: Info,
}

/// The result of one collection, keyed by workspace id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Publication {
    pub target_id: u64,
    pub entries: BTreeMap<String, Entry>,
}

impl Publication {
    /// The entry published for `workspace_id`.
    pub fn get(&self, workspace_id: &str) -> Option<&Entry> {
        self.entries.get(workspace_id)
    }

    /// The entry whose fingerprint matches `fingerprint`.
    pub fn by_fingerprint(&self, fingerprint: &str) -> Option<&Entry> {
        self.entries
            .values()
            .find(|entry| entry.fingerprint == fingerprint)
    }
}

/// Builds the collector input. It uses server ordering, never this window's
/// selected pane: the workspace path is its checkout path, or the working
/// directory of its first pane that reports one.
pub fn build_source(snapshot: &PublishedSnapshot) -> Source {
    let mut source = Source {
        target_id: snapshot.target_id,
        workspaces: Vec::with_capacity(snapshot.workspaces.len()),
    };
    for workspace in &snapshot.workspaces {
        let mut item = WorkspaceSource {
            id: workspace.id.clone(),
            path: workspace.checkout_path.clone(),
            machine: workspace.machine.clone(),
            panes: Vec::new(),
        };
        for tab in &workspace.tabs {
            for pane in &tab.panes {
                if item.path.is_empty() && !pane.cwd.is_empty() {
                    item.path = pane.cwd.clone();
                }
                item.panes.push(PaneSource {
                    id: pane.id.clone(),
                    terminal_id: pane.terminal_id.clone(),
                });
            }
        }
        source.workspaces.push(item);
    }
    source
}

/// SHA-256 fingerprint of a workspace source.
///
/// The source is hashed in its canonical JSON form, so any change to the
/// workspace id, path or pane identities produces a different fingerprint,
/// while reordering nothing and editing nothing keeps it stable.
pub fn fingerprint(source: &WorkspaceSource) -> String {
    let data = serde_json::to_vec(source).unwrap_or_default();
    let digest = Sha256::digest(data);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
