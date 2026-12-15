//! The workspace document: what a user expects to find again next launch.
//!
//! The core owns no layout. It stores one opaque JSON document per name, and
//! this app keeps its state in the one called [`STATE_DOC`]. The document
//! holds the spaces (named groups of terminals arranged in split trees), the
//! machine and checkout each space belongs to, and which space is active.
//!
//! Saving uses the core's optimistic concurrency. A document is read with
//! `doc.get`, which returns its version, and written with `doc.set`, which
//! succeeds only while that version is still current. When another window or
//! device wrote in between, the core answers `conflict`. The writer then
//! reads the stored document and combines the three copies with [`merge`],
//! so neither side's work is lost.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::layout::Layout;

pub use crate::merge::merge;

/// The name of the document this app keeps its state in.
pub const STATE_DOC: &str = "herdr-ui.state";

/// The most a document may occupy when serialized. The core refuses larger
/// ones, so a write that would be refused is reported before it is sent.
pub const MAX_DOC_BYTES: usize = 1024 * 1024;

/// The schema this build reads and writes.
pub const SCHEMA: u32 = 1;

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// Everything the app remembers between launches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceDoc {
    pub schema: u32,
    #[serde(default)]
    pub spaces: Vec<Space>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_space: Option<String>,
}

/// A named tab inside a workspace, holding its own split arrangement.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Tab {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub layout: Layout,
}

impl Tab {
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            layout: Layout::empty(),
        }
    }

    #[must_use]
    pub fn single(
        id: impl Into<String>,
        name: impl Into<String>,
        terminal: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            layout: Layout::single(terminal),
        }
    }
}

/// A named group of terminals on one machine, arranged in tabs of split trees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Space {
    /// A stable id. Spaces are merged and selected by it, never by name.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Whether `name` was explicitly set by the user (and should not track live CWD).
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_name: bool,
    /// The machine whose terminals the space shows: `None` on this core,
    /// else the name the core uses for the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// The checkout the space works in, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<Tab>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<String>,
}

/// A checkout of a repository that a space works in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    /// The checkout's directory.
    #[serde(default)]
    pub checkout_path: String,
    /// The directory of the repository's main checkout.
    #[serde(default)]
    pub repo_root: String,
    /// What tells two checkouts of the same repository apart when they are
    /// not at their usual location, such as a remote URL. Empty when unknown.
    #[serde(default)]
    pub repo_key: String,
    /// Whether this is a linked worktree rather than the main checkout.
    #[serde(rename = "is_linked_worktree", default)]
    pub linked: bool,
}

impl Worktree {
    #[must_use]
    pub fn new(checkout_path: impl Into<String>) -> Self {
        Self {
            checkout_path: checkout_path.into(),
            repo_root: String::new(),
            repo_key: String::new(),
            linked: false,
        }
    }

    /// Whether this worktree represents an explicit/pinned Git checkout or linked worktree
    /// rather than a transient initial-directory hint.
    #[must_use]
    pub fn is_pinned(&self) -> bool {
        self.linked || !self.repo_root.trim().is_empty() || !self.repo_key.trim().is_empty()
    }
}

/// Why a document could not be used.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DocError {
    #[error("the state document is not a JSON object")]
    NotAnObject,
    #[error(
        "the state document is written for schema {found}, and this build reads schema {expected}"
    )]
    UnsupportedSchema { found: u32, expected: u32 },
    #[error("the state document is malformed: {0}")]
    Malformed(String),
    #[error("the state document is inconsistent: {0}")]
    Inconsistent(String),
    #[error("the state document is {size} bytes, over the limit of {MAX_DOC_BYTES}")]
    TooLarge { size: usize },
}

/// What reading the document returned.
#[derive(Debug, Clone, PartialEq)]
pub enum DocLoad {
    /// The document has a value.
    Found { doc: WorkspaceDoc, version: u64 },
    /// The document was never written, or was deleted. The version is zero
    /// unless a value was written and then deleted.
    Absent { version: u64 },
}

/// A write of the document, prepared for `doc.set`.
///
/// The write succeeds only while the core still holds `version`. Otherwise
/// the core answers `conflict` and nothing is written.
#[derive(Debug, Clone, PartialEq)]
pub struct DocWrite {
    pub name: &'static str,
    /// The version the writer read and means to replace.
    pub version: u64,
    pub value: Value,
}

impl DocWrite {
    /// The parameters of the `doc.set` call.
    #[must_use]
    pub fn params(&self) -> Value {
        serde_json::json!({"name": self.name, "version": self.version, "value": self.value})
    }
}

impl Default for WorkspaceDoc {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDoc {
    /// A document with no spaces.
    #[must_use]
    pub fn new() -> Self {
        Self {
            schema: SCHEMA,
            spaces: Vec::new(),
            active_space: None,
        }
    }

    /// Reads what `doc.get` returned for [`STATE_DOC`].
    pub fn decode(version: u64, value: &Value) -> Result<DocLoad, DocError> {
        if value.is_null() {
            return Ok(DocLoad::Absent { version });
        }
        let object = value.as_object().ok_or(DocError::NotAnObject)?;
        let found = object.get("schema").and_then(Value::as_u64).unwrap_or(0) as u32;
        if found != SCHEMA {
            return Err(DocError::UnsupportedSchema {
                found,
                expected: SCHEMA,
            });
        }
        let mut doc: WorkspaceDoc = serde_json::from_value(value.clone())
            .map_err(|error| DocError::Malformed(error.to_string()))?;
        doc.validate()?;
        doc.normalize();
        Ok(DocLoad::Found { doc, version })
    }

    /// The document as the core stores it.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("a workspace document always serializes")
    }

    /// Prepares to write the document over version `version`.
    pub fn write(&self, version: u64) -> Result<DocWrite, DocError> {
        let value = self.to_value();
        let size = serde_json::to_vec(&value)
            .map_err(|error| DocError::Malformed(error.to_string()))?
            .len();
        if size > MAX_DOC_BYTES {
            return Err(DocError::TooLarge { size });
        }
        Ok(DocWrite {
            name: STATE_DOC,
            version,
            value,
        })
    }

    /// Checks what every reader of the document relies on: space ids are
    /// present and unique, every layout is well formed, and no terminal is
    /// shown by two spaces.
    pub fn validate(&self) -> Result<(), DocError> {
        let mut ids = BTreeSet::new();
        let mut owners = BTreeMap::new();
        for (index, space) in self.spaces.iter().enumerate() {
            if space.id.is_empty() {
                return Err(DocError::Inconsistent(format!(
                    "space {} has no id",
                    index + 1
                )));
            }
            if !ids.insert(space.id.as_str()) {
                return Err(DocError::Inconsistent(format!(
                    "two spaces share the id {:?}",
                    space.id
                )));
            }
            space.layout.validate().map_err(|error| {
                DocError::Inconsistent(format!(
                    "the layout of space {:?} is not valid: {error}",
                    space.name
                ))
            })?;
            let mut tab_ids = BTreeSet::new();
            for (t_index, tab) in space.tabs.iter().enumerate() {
                if tab.id.is_empty() {
                    return Err(DocError::Inconsistent(format!(
                        "tab {} of space {:?} has no id",
                        t_index + 1,
                        space.name
                    )));
                }
                if !tab_ids.insert(tab.id.as_str()) {
                    return Err(DocError::Inconsistent(format!(
                        "two tabs in space {:?} share the id {:?}",
                        space.name, tab.id
                    )));
                }
                tab.layout.validate().map_err(|error| {
                    DocError::Inconsistent(format!(
                        "the layout of tab {:?} in space {:?} is not valid: {error}",
                        tab.name, space.name
                    ))
                })?;
            }
            for terminal in space.all_panes() {
                if let Some(owner) = owners.insert(terminal, space.id.as_str()) {
                    return Err(DocError::Inconsistent(format!(
                        "terminal {terminal:?} is shown by spaces {owner:?} and {:?}",
                        space.id
                    )));
                }
            }
        }
        Ok(())
    }

    /// Repairs what can be repaired without losing anything: each layout's
    /// focus, and an active space that no longer exists. Returns whether
    /// anything changed.
    pub fn normalize(&mut self) -> bool {
        let before = self.clone();
        for space in &mut self.spaces {
            space.layout.normalize();
            for tab in &mut space.tabs {
                tab.layout.normalize();
            }
            if space.tabs.is_empty() {
                space.active_tab = None;
            } else if space
                .active_tab
                .as_deref()
                .is_none_or(|id| space.tabs.iter().all(|t| t.id != id))
            {
                space.active_tab = space.tabs.first().map(|t| t.id.clone());
            }
        }
        if self
            .active_space
            .as_deref()
            .is_none_or(|id| self.space(id).is_none())
        {
            self.active_space = self.spaces.first().map(|space| space.id.clone());
        }
        self != &before
    }

    #[must_use]
    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    #[must_use]
    pub fn space(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|space| space.id == id)
    }

    #[must_use]
    pub fn space_mut(&mut self, id: &str) -> Option<&mut Space> {
        self.spaces.iter_mut().find(|space| space.id == id)
    }

    #[must_use]
    pub fn space_index(&self, id: &str) -> Option<usize> {
        self.spaces.iter().position(|space| space.id == id)
    }

    /// Appends a space. Its id must not be in use.
    pub fn push_space(&mut self, space: Space) -> Result<(), DocError> {
        if self.space(&space.id).is_some() {
            return Err(DocError::Inconsistent(format!(
                "two spaces share the id {:?}",
                space.id
            )));
        }
        self.spaces.push(space);
        self.normalize();
        Ok(())
    }

    /// Removes a space. Returns it when it was there.
    pub fn remove_space(&mut self, id: &str) -> Option<Space> {
        let index = self.space_index(id)?;
        let removed = self.spaces.remove(index);
        self.normalize();
        Some(removed)
    }

    /// Moves a space to `position` in the list.
    pub fn move_space(&mut self, id: &str, position: usize) -> bool {
        let Some(index) = self.space_index(id) else {
            return false;
        };
        let position = position.min(self.spaces.len() - 1);
        if index == position {
            return false;
        }
        let space = self.spaces.remove(index);
        self.spaces.insert(position, space);
        true
    }

    /// The space showing a terminal.
    #[must_use]
    pub fn space_of(&self, terminal: &str) -> Option<&Space> {
        self.spaces
            .iter()
            .find(|space| space.contains_terminal(terminal))
    }

    #[must_use]
    pub fn contains_terminal(&self, terminal: &str) -> bool {
        self.space_of(terminal).is_some()
    }

    /// Every terminal the document shows, in the order the spaces list them.
    #[must_use]
    pub fn terminals(&self) -> Vec<&str> {
        self.spaces.iter().flat_map(Space::all_panes).collect()
    }
}

impl Space {
    /// A space with no terminals.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            custom_name: false,
            machine: None,
            worktree: None,
            layout: Layout::empty(),
            tabs: Vec::new(),
            active_tab: None,
        }
    }

    /// The same space with another arrangement.
    #[must_use]
    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }

    /// A space showing one terminal.
    #[must_use]
    pub fn single(
        id: impl Into<String>,
        name: impl Into<String>,
        terminal: impl Into<String>,
    ) -> Self {
        Self {
            layout: Layout::single(terminal),
            ..Self::new(id, name)
        }
    }

    /// Whether the space shows terminals on this core rather than on a
    /// machine the core has added.
    #[must_use]
    pub fn is_local(&self) -> bool {
        self.machine.as_deref().is_none_or(str::is_empty)
    }

    /// The active tab, if this space stores explicit tabs.
    #[must_use]
    pub fn active_tab_ref(&self) -> Option<&Tab> {
        let active = self.active_tab.as_deref();
        active
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .or_else(|| self.tabs.first())
    }

    /// The layout currently visible in this space (either the active tab's
    /// layout or the legacy single-layout field).
    #[must_use]
    pub fn active_layout(&self) -> &Layout {
        self.active_tab_ref()
            .map_or(&self.layout, |tab| &tab.layout)
    }

    /// Mutable access to the currently visible layout in this space.
    pub fn active_layout_mut(&mut self) -> &mut Layout {
        if self.tabs.is_empty() {
            return &mut self.layout;
        }
        let idx = self
            .active_tab
            .as_deref()
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
        &mut self.tabs[idx].layout
    }

    /// All terminal panes across every tab of this space.
    #[must_use]
    pub fn all_panes(&self) -> Vec<&str> {
        if self.tabs.is_empty() {
            self.layout.panes()
        } else {
            self.tabs
                .iter()
                .flat_map(|tab| tab.layout.panes())
                .collect()
        }
    }

    /// Whether any tab (or legacy layout) in this space displays `terminal`.
    #[must_use]
    pub fn contains_terminal(&self, terminal: &str) -> bool {
        if self.tabs.is_empty() {
            self.layout.contains(terminal)
        } else {
            self.tabs.iter().any(|tab| tab.layout.contains(terminal))
        }
    }

    /// Finds the tab displaying `terminal`, when explicit tabs are used.
    #[must_use]
    pub fn tab_of(&self, terminal: &str) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.layout.contains(terminal))
    }

    /// Promotes legacy `space.layout` into `tabs[0]` when migrating a single-layout space to tabs.
    pub fn ensure_tabs(&mut self) {
        if !self.tabs.is_empty() {
            return;
        }
        let layout = std::mem::take(&mut self.layout);
        if !layout.is_empty() {
            let id = format!("{}-tab-1", self.id);
            self.tabs.push(Tab {
                id: id.clone(),
                name: "1".into(),
                layout,
            });
            self.active_tab = Some(id);
        }
    }

    /// Appends a tab and activates it, migrating any single `space.layout` first.
    pub fn push_tab(&mut self, mut tab: Tab) {
        self.ensure_tabs();
        if tab.name.trim().is_empty() {
            tab.name = (self.tabs.len() + 1).to_string();
        }
        let id = tab.id.clone();
        tab.layout.normalize();
        self.tabs.push(tab);
        self.active_tab = Some(id);
    }

    /// Removes a tab by id, moving `active_tab` to a surviving neighbor.
    pub fn remove_tab(&mut self, tab_id: &str) -> Option<Tab> {
        let idx = self.tabs.iter().position(|t| t.id == tab_id)?;
        let removed = self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = None;
        } else if self.active_tab.as_deref() == Some(tab_id) {
            let next_idx = idx.min(self.tabs.len() - 1);
            self.active_tab = Some(self.tabs[next_idx].id.clone());
        }
        Some(removed)
    }

    /// Selects a tab by id.
    pub fn select_tab(&mut self, tab_id: &str) -> bool {
        if self.tabs.iter().any(|t| t.id == tab_id) {
            let changed = self.active_tab.as_deref() != Some(tab_id);
            self.active_tab = Some(tab_id.to_owned());
            return changed;
        }
        false
    }

    /// Cycles active tab by `delta` (`-1` / `+1`).
    pub fn cycle_tab(&mut self, delta: isize) -> bool {
        if self.tabs.len() < 2 {
            return false;
        }
        let current = self
            .active_tab
            .as_deref()
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(self.tabs.len() as isize) as usize;
        let id = self.tabs[next].id.clone();
        self.active_tab = Some(id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> WorkspaceDoc {
        let mut doc = WorkspaceDoc::new();
        doc.push_space(Space::single("api", "API", "t1")).unwrap();
        doc.push_space(Space::new("scratch", "Scratch")).unwrap();
        doc.active_space = Some("scratch".into());
        doc
    }

    fn ids(doc: &WorkspaceDoc) -> Vec<&str> {
        doc.spaces().iter().map(|space| space.id.as_str()).collect()
    }

    #[test]
    fn a_document_round_trips_through_json() {
        let doc = sample();
        let json = doc.to_value();
        assert_eq!(json["schema"], SCHEMA);
        assert_eq!(json["active_space"], "scratch");
        assert_eq!(json["spaces"][0]["layout"]["focused"], "t1");
        assert_eq!(
            json["spaces"][1]["layout"],
            serde_json::json!({}),
            "an empty layout stores nothing"
        );
        let DocLoad::Found {
            doc: loaded,
            version,
        } = WorkspaceDoc::decode(7, &json).unwrap()
        else {
            panic!("a written document is found");
        };
        assert_eq!(loaded, doc);
        assert_eq!(version, 7);
    }

    #[test]
    fn an_absent_document_is_not_an_error() {
        assert_eq!(
            WorkspaceDoc::decode(0, &Value::Null).unwrap(),
            DocLoad::Absent { version: 0 }
        );
        assert_eq!(
            WorkspaceDoc::decode(5, &Value::Null).unwrap(),
            DocLoad::Absent { version: 5 },
            "a deleted document keeps its version"
        );
    }

    #[test]
    fn a_document_from_another_schema_is_refused_rather_than_guessed_at() {
        let mut newer = sample().to_value();
        newer["schema"] = serde_json::json!(2);
        assert_eq!(
            WorkspaceDoc::decode(1, &newer),
            Err(DocError::UnsupportedSchema {
                found: 2,
                expected: SCHEMA
            })
        );
        let mut unversioned = sample().to_value();
        unversioned.as_object_mut().unwrap().remove("schema");
        assert_eq!(
            WorkspaceDoc::decode(1, &unversioned),
            Err(DocError::UnsupportedSchema {
                found: 0,
                expected: SCHEMA
            })
        );
    }

    #[test]
    fn a_malformed_document_names_the_problem() {
        assert_eq!(
            WorkspaceDoc::decode(1, &serde_json::json!("x")),
            Err(DocError::NotAnObject)
        );
        assert_eq!(
            WorkspaceDoc::decode(1, &serde_json::json!(3)),
            Err(DocError::NotAnObject)
        );
        let split_without_children = serde_json::json!({"schema": 1, "spaces": [{"id": "a", "layout": {"root": {"type": "split"}}}]});
        let error = WorkspaceDoc::decode(1, &split_without_children).unwrap_err();
        assert!(matches!(error, DocError::Malformed(_)), "{error}");
    }

    #[test]
    fn an_inconsistent_document_is_refused() {
        let read = |spaces: serde_json::Value| {
            WorkspaceDoc::decode(1, &serde_json::json!({"schema": 1, "spaces": spaces}))
        };
        assert_eq!(
            read(serde_json::json!([{"id": "a"}, {"id": "a"}])).unwrap_err(),
            DocError::Inconsistent("two spaces share the id \"a\"".into())
        );
        assert_eq!(
            read(serde_json::json!([{"name": "a"}])).unwrap_err(),
            DocError::Inconsistent("space 1 has no id".into())
        );
        let error = read(serde_json::json!([
            {"id": "a", "layout": {"root": {"type": "pane", "pane_id": "t1"}}},
            {"id": "b", "layout": {"root": {"type": "pane", "pane_id": "t1"}}}
        ]))
        .unwrap_err();
        assert_eq!(
            error,
            DocError::Inconsistent("terminal \"t1\" is shown by spaces \"a\" and \"b\"".into())
        );
    }

    #[test]
    fn reading_repairs_what_reading_can() {
        let stale = serde_json::json!({"schema": 1, "active_space": "gone", "spaces": [
            {"id": "a", "layout": {"root": {"type": "pane", "pane_id": "t1"}, "focused": "t9"}}
        ]});
        let DocLoad::Found { mut doc, .. } = WorkspaceDoc::decode(1, &stale).unwrap() else {
            panic!("a written document is found");
        };
        assert_eq!(doc.active_space.as_deref(), Some("a"));
        assert_eq!(doc.spaces[0].layout.focus(), Some("t1"));
        assert!(!doc.normalize(), "what reading repaired stays repaired");
    }

    #[test]
    fn spaces_are_found_by_id_and_never_by_name() {
        let doc = sample();
        assert_eq!(
            doc.space("api").map(|space| space.name.as_str()),
            Some("API")
        );
        assert_eq!(doc.space("API"), None);
        assert_eq!(doc.space_index("scratch"), Some(1));
        assert_eq!(doc.space_index("API"), None);
        assert!(doc.spaces()[0].is_local());
        assert_eq!(
            doc.space_of("t1").map(|space| space.id.as_str()),
            Some("api")
        );
        assert_eq!(doc.space_of("t2"), None);
        assert!(doc.contains_terminal("t1"));
        assert!(!doc.contains_terminal("t2"));
        assert_eq!(doc.terminals(), vec!["t1"]);
    }

    #[test]
    fn a_space_id_may_be_used_once() {
        let mut doc = sample();
        let error = doc.push_space(Space::new("api", "Other")).unwrap_err();
        assert_eq!(
            error,
            DocError::Inconsistent("two spaces share the id \"api\"".into())
        );
        assert_eq!(doc.spaces().len(), 2);
        doc.push_space(Space::new("api-2", "Other")).unwrap();
        assert_eq!(doc.spaces().len(), 3);
        assert_eq!(doc.validate(), Ok(()));
    }

    #[test]
    fn removing_the_active_space_activates_the_first_one() {
        let mut doc = sample();
        assert_eq!(
            doc.remove_space("scratch").map(|space| space.id),
            Some("scratch".into())
        );
        assert_eq!(doc.active_space.as_deref(), Some("api"));
        assert_eq!(doc.remove_space("scratch"), None);
        doc.remove_space("api").unwrap();
        assert_eq!(doc.active_space, None, "with no spaces, none is active");
        assert!(!doc.normalize());
    }

    #[test]
    fn spaces_move_within_the_list() {
        let mut doc = sample();
        doc.push_space(Space::new("third", "Third")).unwrap();
        assert!(doc.move_space("third", 0));
        assert_eq!(ids(&doc), vec!["third", "api", "scratch"]);
        assert!(
            !doc.move_space("third", 0),
            "moving to where a space already is changes nothing"
        );
        assert!(
            doc.move_space("api", 99),
            "a position past the end means the end"
        );
        assert_eq!(ids(&doc), vec!["third", "scratch", "api"]);
        assert!(!doc.move_space("missing", 0));
        assert_eq!(
            doc.active_space.as_deref(),
            Some("scratch"),
            "moving a space does not change which one is active"
        );
    }

    #[test]
    fn a_write_carries_the_version_it_expects_to_replace() {
        let doc = sample();
        let write = doc.write(12).unwrap();
        assert_eq!(write.name, STATE_DOC);
        assert_eq!(write.version, 12);
        assert_eq!(
            write.params(),
            serde_json::json!({"name": "herdr-ui.state", "version": 12, "value": doc.to_value()})
        );
    }

    #[test]
    fn a_document_too_large_for_the_core_is_reported_before_it_is_sent() {
        let mut doc = WorkspaceDoc::new();
        doc.push_space(Space::new("big", "x".repeat(MAX_DOC_BYTES)))
            .unwrap();
        let error = doc.write(1).unwrap_err();
        assert!(
            matches!(error, DocError::TooLarge { size } if size > MAX_DOC_BYTES),
            "{error}"
        );
    }

    #[test]
    fn a_worktree_reads_the_wire_names_the_go_client_wrote() {
        let worktree: Worktree = serde_json::from_str(
            r#"{"checkout_path":"/elsewhere","repo_root":"/repo","repo_key":"key","is_linked_worktree":true}"#,
        )
        .unwrap();
        assert_eq!(worktree.checkout_path, "/elsewhere");
        assert_eq!(worktree.repo_root, "/repo");
        assert_eq!(worktree.repo_key, "key");
        assert!(worktree.linked);
        assert_eq!(
            Worktree::new("/w"),
            Worktree {
                checkout_path: "/w".into(),
                repo_root: String::new(),
                repo_key: String::new(),
                linked: false
            }
        );
    }
}
