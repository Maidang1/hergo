//! The split tree: how a space arranges its terminals.
//!
//! A [`SplitNode`] is a binary tree. A leaf is a pane that shows one
//! terminal; a split divides its area between a first and a second child, to
//! the left of or above each other. A [`TreePath`] names a node by the
//! children it descends through: `false` for the first child, `true` for the
//! second.
//!
//! The JSON form is Herdr's `LayoutNode`, so a tree exported by Herdr or saved
//! as a layout template decodes here unchanged:
//!
//! ```json
//! {"type":"split","direction":"right","ratio":0.5,
//!  "first":{"type":"pane","pane_id":"t1"},
//!  "second":{"type":"pane","pane_id":"t2"}}
//! ```
//!
//! Herdr checks an imported tree for shared and cyclic nodes. An owned tree
//! cannot alias itself: every node has exactly one owner, so that whole class
//! of malformed input cannot be built here.

use std::collections::BTreeSet;
use std::fmt;
use std::mem;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::geometry::{
    DEFAULT_RATIO, Direction, PaneRect, Rect, SplitDirection, SplitRect, is_valid_ratio,
};

/// Why a tree operation could not be done.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum LayoutError {
    #[error("path {0} descends through a pane, not a split")]
    PathThroughPane(String),
    #[error("path {0} does not lead to a node")]
    MissingNode(String),
    #[error("a pane has an empty terminal address")]
    EmptyTerminal,
    #[error("terminal {0:?} is shown by two panes")]
    DuplicateTerminal(String),
    #[error("terminal {0:?} is not in the layout")]
    UnknownTerminal(String),
    #[error("a split ratio must be finite and between 0 and 1, not {ratio}")]
    InvalidRatio { ratio: f64 },
    #[error("a split must divide right or down")]
    MissingDirection,
    #[error("a split needs exactly two children")]
    MissingChild,
    #[error("{0:?} is not a layout node type")]
    UnknownNodeType(String),
    #[error("a pane cannot have children")]
    PaneWithChildren,
    #[error("terminal {0:?} has no split on its {1} axis")]
    NoSplitOnAxis(String, &'static str),
}

/// Where a node sits in a [`SplitNode`]: the choices made from the root,
/// `false` for the first child and `true` for the second.
///
/// Its string form spells those choices as `0` and `1`, so the root is `""`
/// and the second child of the root's first child is `"01"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TreePath(Vec<bool>);

impl TreePath {
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    #[must_use]
    pub fn from_bits(bits: impl IntoIterator<Item = bool>) -> Self {
        Self(bits.into_iter().collect())
    }

    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The string form: `0` for each first child, `1` for each second child.
    #[must_use]
    pub fn key(&self) -> String {
        self.0
            .iter()
            .map(|second| if *second { '1' } else { '0' })
            .collect()
    }

    /// Reads the string form written by [`TreePath::key`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        let valid = key.bytes().all(|byte| byte == b'0' || byte == b'1');
        valid.then(|| Self(key.bytes().map(|byte| byte == b'1').collect()))
    }

    /// The path of this node's parent. The root is its own parent.
    #[must_use]
    pub fn parent(&self) -> Self {
        let mut parent = self.clone();
        parent.0.pop();
        parent
    }

    /// The path of this node's first or second child.
    #[must_use]
    pub fn child(&self, second: bool) -> Self {
        let mut child = self.clone();
        child.0.push(second);
        child
    }

    pub fn push(&mut self, second: bool) {
        self.0.push(second);
    }

    pub fn pop(&mut self) {
        self.0.pop();
    }

    /// The identifier a divider carries in a [`SplitRect`]. Identifiers must
    /// not be empty, so the root split is named `root`. Every other split is
    /// named by its key, which is never `root`.
    #[must_use]
    pub fn split_id(&self) -> String {
        if self.is_root() {
            "root".to_owned()
        } else {
            self.key()
        }
    }

    /// Reads the identifier written by [`TreePath::split_id`].
    #[must_use]
    pub fn from_split_id(id: &str) -> Option<Self> {
        match id {
            "root" => Some(Self::new()),
            // The empty key is the root's path key, but never a divider's id.
            other if !other.is_empty() => Self::parse(other),
            _ => None,
        }
    }
}

impl Deref for TreePath {
    type Target = [bool];

    fn deref(&self) -> &[bool] {
        &self.0
    }
}

impl DerefMut for TreePath {
    fn deref_mut(&mut self) -> &mut [bool] {
        &mut self.0
    }
}

impl AsRef<[bool]> for TreePath {
    fn as_ref(&self) -> &[bool] {
        &self.0
    }
}

impl From<&[bool]> for TreePath {
    fn from(bits: &[bool]) -> Self {
        Self(bits.to_vec())
    }
}

impl From<Vec<bool>> for TreePath {
    fn from(bits: Vec<bool>) -> Self {
        Self(bits)
    }
}

impl fmt::Display for TreePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key())
    }
}

impl Serialize for TreePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.key())
    }
}

impl<'de> Deserialize<'de> for TreePath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Self::parse(&key).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid split path {key:?}: expected only 0 and 1"))
        })
    }
}

/// Structural identity of a tree: which terminal sits where.
///
/// Two trees have the same fingerprint exactly when they hold the same
/// terminals arranged the same way. Split ratios are left out, so dragging a
/// divider never looks like a structural change, and a result computed for one
/// arrangement is never applied to another.
///
/// The fingerprint is the arrangement itself in a canonical form, such as
/// `right("t1",down("t2","t3"))`, rather than a hash of it. Equality is then
/// exact by construction, and a mismatch is readable in a log.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutFingerprint(String);

impl LayoutFingerprint {
    /// The fingerprint of a tree. A tree without panes has the empty
    /// fingerprint.
    #[must_use]
    pub fn of(root: Option<&SplitNode>) -> Self {
        let mut canonical = String::new();
        if let Some(root) = root {
            root.write_canonical(&mut canonical);
        }
        Self(canonical)
    }

    /// The canonical form of the arrangement.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LayoutFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One node of a space's arrangement.
#[derive(Debug, Clone, PartialEq)]
pub enum SplitNode {
    /// A pane showing one terminal, by its address.
    Pane { terminal: String },
    /// An area divided between two children.
    Split {
        direction: SplitDirection,
        /// The first child's share of the area.
        ratio: f64,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

/// The JSON form, as Herdr writes a `LayoutNode`.
#[derive(Serialize)]
struct WireRef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pane_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<SplitDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first: Option<&'a SplitNode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    second: Option<&'a SplitNode>,
}

#[derive(Deserialize)]
struct WireOwned {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    pane_id: String,
    #[serde(default)]
    direction: Option<SplitDirection>,
    #[serde(default)]
    ratio: Option<f64>,
    #[serde(default)]
    first: Option<Box<SplitNode>>,
    #[serde(default)]
    second: Option<Box<SplitNode>>,
}

impl Serialize for SplitNode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let wire = match self {
            Self::Pane { terminal } => WireRef {
                kind: "pane",
                pane_id: terminal,
                direction: None,
                ratio: None,
                first: None,
                second: None,
            },
            Self::Split {
                direction,
                ratio,
                first,
                second,
            } => WireRef {
                kind: "split",
                pane_id: "",
                direction: Some(*direction),
                ratio: Some(*ratio),
                first: Some(first.as_ref()),
                second: Some(second.as_ref()),
            },
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SplitNode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_wire(WireOwned::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl SplitNode {
    /// A pane showing one terminal.
    #[must_use]
    pub fn pane(terminal: impl Into<String>) -> Self {
        Self::Pane {
            terminal: terminal.into(),
        }
    }

    /// A split giving `ratio` of the area to the first child. The ratio must
    /// be finite and strictly between 0 and 1; [`crate::geometry::clamp_ratio`]
    /// brings a dragged ratio into the range the UI allows.
    pub fn split(
        direction: SplitDirection,
        ratio: f64,
        first: Self,
        second: Self,
    ) -> Result<Self, LayoutError> {
        if !is_valid_ratio(ratio) {
            return Err(LayoutError::InvalidRatio { ratio });
        }
        Ok(Self::Split {
            direction,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
        })
    }

    fn from_wire(wire: WireOwned) -> Result<Self, LayoutError> {
        match wire.kind.as_str() {
            "pane" => {
                if wire.first.is_some() || wire.second.is_some() {
                    return Err(LayoutError::PaneWithChildren);
                }
                if wire.pane_id.is_empty() {
                    return Err(LayoutError::EmptyTerminal);
                }
                Ok(Self::Pane {
                    terminal: wire.pane_id,
                })
            }
            "split" => {
                // A template may leave the ratio out: an even split is meant.
                Self::split(
                    wire.direction.ok_or(LayoutError::MissingDirection)?,
                    wire.ratio.unwrap_or(DEFAULT_RATIO),
                    *wire.first.ok_or(LayoutError::MissingChild)?,
                    *wire.second.ok_or(LayoutError::MissingChild)?,
                )
            }
            other => Err(LayoutError::UnknownNodeType(other.to_owned())),
        }
    }

    #[must_use]
    pub fn is_pane(&self) -> bool {
        matches!(self, Self::Pane { .. })
    }

    /// The terminal a pane shows.
    #[must_use]
    pub fn terminal(&self) -> Option<&str> {
        match self {
            Self::Pane { terminal } => Some(terminal),
            Self::Split { .. } => None,
        }
    }

    /// A split's direction, ratio and children.
    #[must_use]
    pub fn as_split(&self) -> Option<(SplitDirection, f64, &Self, &Self)> {
        match self {
            Self::Pane { .. } => None,
            Self::Split {
                direction,
                ratio,
                first,
                second,
            } => Some((*direction, *ratio, first, second)),
        }
    }

    /// Every pane's terminal, in reading order: first children before second.
    #[must_use]
    pub fn panes(&self) -> Vec<&str> {
        let mut panes = Vec::with_capacity(self.pane_count());
        self.for_each_pane(&mut |_, terminal| panes.push(terminal));
        panes
    }

    #[must_use]
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Pane { .. } => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    /// How many splits lie on the longest path from the root to a pane.
    #[must_use]
    pub fn depth(&self) -> usize {
        match self {
            Self::Pane { .. } => 0,
            Self::Split { first, second, .. } => 1 + first.depth().max(second.depth()),
        }
    }

    #[must_use]
    pub fn contains(&self, terminal: &str) -> bool {
        match self {
            Self::Pane { terminal: shown } => shown == terminal,
            Self::Split { first, second, .. } => {
                first.contains(terminal) || second.contains(terminal)
            }
        }
    }

    /// Replaces the first pane showing `old` with `new`, returning whether any
    /// pane matched.
    pub fn replace_pane(&mut self, old: &str, new: &str) -> bool {
        match self {
            Self::Pane { terminal } if terminal == old => {
                *terminal = new.to_owned();
                true
            }
            Self::Pane { .. } => false,
            Self::Split { first, second, .. } => {
                first.replace_pane(old, new) || second.replace_pane(old, new)
            }
        }
    }

    /// Calls `visit` for every pane with its path, in reading order.
    pub fn for_each_pane<'a>(&'a self, visit: &mut dyn FnMut(&TreePath, &'a str)) {
        self.walk_panes(&mut TreePath::new(), visit);
    }

    fn walk_panes<'a>(&'a self, path: &mut TreePath, visit: &mut dyn FnMut(&TreePath, &'a str)) {
        match self {
            Self::Pane { terminal } => visit(path, terminal),
            Self::Split { first, second, .. } => {
                path.push(false);
                first.walk_panes(path, visit);
                path.pop();
                path.push(true);
                second.walk_panes(path, visit);
                path.pop();
            }
        }
    }

    /// Checks that every pane names a terminal and none is shown twice.
    pub fn validate(&self) -> Result<(), LayoutError> {
        let mut seen = BTreeSet::new();
        let mut result = Ok(());
        self.for_each_pane(&mut |_, terminal| {
            if result.is_err() {
                return;
            }
            result = if terminal.is_empty() {
                Err(LayoutError::EmptyTerminal)
            } else if !seen.insert(terminal) {
                Err(LayoutError::DuplicateTerminal(terminal.to_owned()))
            } else {
                Ok(())
            };
        });
        result
    }

    /// The node at `path`.
    #[must_use]
    pub fn resolve(&self, path: &[bool]) -> Option<&Self> {
        let mut node = self;
        for &second in path {
            node = match node {
                Self::Pane { .. } => return None,
                Self::Split {
                    first,
                    second: other,
                    ..
                } => {
                    if second {
                        other
                    } else {
                        first
                    }
                }
            };
        }
        Some(node)
    }

    /// The node at `path`, to change.
    pub fn resolve_mut(&mut self, path: &[bool]) -> Option<&mut Self> {
        let mut node = self;
        for &second in path {
            node = match node {
                Self::Pane { .. } => return None,
                Self::Split {
                    first,
                    second: other,
                    ..
                } => {
                    if second {
                        other
                    } else {
                        first
                    }
                }
            };
        }
        Some(node)
    }

    /// The split at `path`, if there is one.
    #[must_use]
    pub fn split_at(&self, path: &[bool]) -> Option<(SplitDirection, f64)> {
        self.resolve(path).and_then(|node| {
            node.as_split()
                .map(|(direction, ratio, _, _)| (direction, ratio))
        })
    }

    /// Where a terminal is shown.
    #[must_use]
    pub fn find(&self, terminal: &str) -> Option<TreePath> {
        let mut found = None;
        self.for_each_pane(&mut |path, shown| {
            if found.is_none() && shown == terminal {
                found = Some(path.clone());
            }
        });
        found
    }

    /// The paths of every split, outermost first.
    #[must_use]
    pub fn split_paths(&self) -> Vec<TreePath> {
        let mut paths = Vec::new();
        self.collect_splits(&mut TreePath::new(), &mut paths);
        paths
    }

    fn collect_splits(&self, path: &mut TreePath, paths: &mut Vec<TreePath>) {
        if let Self::Split { first, second, .. } = self {
            paths.push(path.clone());
            path.push(false);
            first.collect_splits(path, paths);
            path.pop();
            path.push(true);
            second.collect_splits(path, paths);
            path.pop();
        }
    }

    /// The divider to drag to resize `terminal` toward `direction`.
    ///
    /// The divider on the requested edge is preferred: the nearest ancestor
    /// split on that axis that has the pane on that side of it. Only when the
    /// pane has no such split does the divider on its other edge serve, as
    /// Herdr's own resize rules do.
    pub fn split_for(&self, terminal: &str, direction: Direction) -> Result<TreePath, LayoutError> {
        let axis = direction.split_axis();
        let path = self
            .find(terminal)
            .ok_or_else(|| LayoutError::UnknownTerminal(terminal.to_owned()))?;
        // Toward the left or the top, the pane is the divider's second child.
        let wants_second = matches!(direction, Direction::Left | Direction::Up);
        for second in [wants_second, !wants_second] {
            for depth in (0..path.len()).rev() {
                if self
                    .split_at(&path[..depth])
                    .is_some_and(|(split, _)| split == axis)
                    && path[depth] == second
                {
                    return Ok(path[..depth].into());
                }
            }
        }
        Err(LayoutError::NoSplitOnAxis(
            terminal.to_owned(),
            axis.as_str(),
        ))
    }

    /// Sets the ratio of the split at `path`.
    pub fn set_ratio(&mut self, path: &[bool], ratio: f64) -> Result<(), LayoutError> {
        let node = self
            .resolve_mut(path)
            .ok_or_else(|| LayoutError::MissingNode(TreePath::from(path).key()))?;
        match node {
            Self::Split { ratio: slot, .. } => {
                if !is_valid_ratio(ratio) {
                    return Err(LayoutError::InvalidRatio { ratio });
                }
                *slot = ratio;
                Ok(())
            }
            Self::Pane { .. } => Err(LayoutError::PathThroughPane(TreePath::from(path).key())),
        }
    }

    /// Replaces the pane showing `terminal` with a split that also shows
    /// `new_terminal`. The new pane goes toward `direction`: below or to the
    /// right of the existing pane, or, for up and left, before it. Returns
    /// the path of the new pane.
    pub fn split_pane(
        &mut self,
        terminal: &str,
        direction: Direction,
        new_terminal: impl Into<String>,
        ratio: f64,
    ) -> Result<TreePath, LayoutError> {
        let new_terminal = new_terminal.into();
        let path = self
            .find(terminal)
            .ok_or_else(|| LayoutError::UnknownTerminal(terminal.to_owned()))?;
        if self.contains(&new_terminal) {
            return Err(LayoutError::DuplicateTerminal(new_terminal));
        }
        if !is_valid_ratio(ratio) {
            return Err(LayoutError::InvalidRatio { ratio });
        }
        let node = self
            .resolve_mut(&path)
            .ok_or_else(|| LayoutError::MissingNode(path.key()))?;
        let existing = mem::replace(node, Self::pane_for_swap());
        let new = Self::Pane {
            terminal: new_terminal,
        };
        let (first, second) = if direction.points_at_second() {
            (existing, new)
        } else {
            (new, existing)
        };
        *node = Self::split(direction.split_axis(), ratio, first, second)?;
        Ok(path.child(direction.points_at_second()))
    }

    /// Stops showing `terminal`. The split that held its pane collapses, so
    /// the sibling pane takes over the whole area.
    ///
    /// Returns `false` when the pane removed was the only one. There is then no
    /// split to collapse and the tree is left as it was; the caller drops it.
    pub fn remove(&mut self, terminal: &str) -> Result<bool, LayoutError> {
        let path = self
            .find(terminal)
            .ok_or_else(|| LayoutError::UnknownTerminal(terminal.to_owned()))?;
        if path.is_root() {
            return Ok(false);
        }
        let parent_path = path.parent();
        let second_child = *path.last().expect("a non-root path has a last step");
        let parent = self
            .resolve_mut(&parent_path)
            .ok_or_else(|| LayoutError::MissingNode(parent_path.key()))?;
        let survivor = match parent {
            Self::Split { first, second, .. } => {
                let sibling = if second_child { first } else { second };
                mem::replace(sibling.as_mut(), Self::pane_for_swap())
            }
            Self::Pane { .. } => return Err(LayoutError::PathThroughPane(parent_path.key())),
        };
        *parent = survivor;
        Ok(true)
    }

    /// Exchanges the terminals two panes show.
    pub fn swap(&mut self, first: &str, second: &str) -> Result<(), LayoutError> {
        if first == second {
            return Ok(());
        }
        let first_path = self
            .find(first)
            .ok_or_else(|| LayoutError::UnknownTerminal(first.to_owned()))?;
        let second_path = self
            .find(second)
            .ok_or_else(|| LayoutError::UnknownTerminal(second.to_owned()))?;
        // The addresses are moved out before either pane changes, so neither
        // pane ever shows the other's terminal by mistake.
        let a = self.take_terminal(&first_path)?;
        let b = self.take_terminal(&second_path)?;
        self.set_terminal(&first_path, b)?;
        self.set_terminal(&second_path, a)
    }

    /// Shows `replacement` everywhere `terminal` was shown.
    pub fn replace_terminal(&mut self, terminal: &str, replacement: impl Into<String>) {
        self.replace_all(terminal, &replacement.into());
    }

    fn replace_all(&mut self, terminal: &str, replacement: &str) {
        match self {
            Self::Pane { terminal: shown } => {
                if shown == terminal {
                    shown.clear();
                    shown.push_str(replacement);
                }
            }
            Self::Split { first, second, .. } => {
                first.replace_all(terminal, replacement);
                second.replace_all(terminal, replacement);
            }
        }
    }

    /// Stops showing every terminal for which `keep` returns `false`.
    ///
    /// Returns `false` when nothing is left to show. The tree is then left as
    /// it was, and the caller drops it.
    pub fn retain(&mut self, keep: impl FnMut(&str) -> bool) -> bool {
        match self.pruned(keep) {
            Some(pruned) => {
                *self = pruned;
                true
            }
            None => false,
        }
    }

    /// A copy that shows only the terminals for which `keep` returns `true`.
    /// A split that loses a child gives its whole area to the other; one that
    /// loses both is gone. `None` when no pane is kept.
    #[must_use]
    pub fn pruned(&self, mut keep: impl FnMut(&str) -> bool) -> Option<Self> {
        self.pruned_by(&mut keep)
    }

    // The predicate is passed as a trait object so recursion does not nest the
    // generic type: `&mut F` becomes `&mut &mut F` becomes `&mut &mut &mut F`.
    fn pruned_by(&self, keep: &mut dyn FnMut(&str) -> bool) -> Option<Self> {
        match self {
            Self::Pane { terminal } => keep(terminal).then(|| self.clone()),
            Self::Split {
                direction,
                ratio,
                first,
                second,
            } => {
                let first = first.pruned_by(keep);
                let second = second.pruned_by(keep);
                match (first, second) {
                    (Some(first), Some(second)) => Some(Self::Split {
                        direction: *direction,
                        ratio: *ratio,
                        first: Box::new(first),
                        second: Box::new(second),
                    }),
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (None, None) => None,
                }
            }
        }
    }

    fn take_terminal(&mut self, path: &TreePath) -> Result<String, LayoutError> {
        let key = path.key();
        match self.resolve_mut(path) {
            Some(Self::Pane { terminal }) => Ok(mem::take(terminal)),
            Some(Self::Split { .. }) => Err(LayoutError::PathThroughPane(key)),
            None => Err(LayoutError::MissingNode(key)),
        }
    }

    fn set_terminal(&mut self, path: &TreePath, terminal: String) -> Result<(), LayoutError> {
        let key = path.key();
        match self.resolve_mut(path) {
            Some(Self::Pane { terminal: slot }) => {
                *slot = terminal;
                Ok(())
            }
            Some(Self::Split { .. }) => Err(LayoutError::PathThroughPane(key)),
            None => Err(LayoutError::MissingNode(key)),
        }
    }

    /// A pane with no terminal, used only as a stand-in while a node is moved.
    fn pane_for_swap() -> Self {
        Self::Pane {
            terminal: String::new(),
        }
    }

    /// The pane rectangles and dividers of the tree laid out in `area`.
    ///
    /// Siblings share their edge exactly: the edge is computed once and both
    /// rectangles are cut at it, so neighbouring panes never leave a seam
    /// however `area` is later scaled.
    #[must_use]
    pub fn geometry(&self, area: Rect) -> (Vec<PaneRect>, Vec<SplitRect>) {
        let mut panes = Vec::with_capacity(self.pane_count());
        let mut splits = Vec::new();
        self.layout(area, &mut TreePath::new(), &mut panes, &mut splits);
        (panes, splits)
    }

    fn layout(
        &self,
        area: Rect,
        path: &mut TreePath,
        panes: &mut Vec<PaneRect>,
        splits: &mut Vec<SplitRect>,
    ) {
        match self {
            Self::Pane { terminal } => panes.push(PaneRect {
                pane_id: terminal.clone(),
                rect: area,
            }),
            Self::Split {
                direction,
                ratio,
                first,
                second,
            } => {
                let (a, b) = divide(area, *direction, *ratio);
                splits.push(SplitRect {
                    id: path.split_id(),
                    direction: *direction,
                    ratio: *ratio,
                    rect: area,
                });
                path.push(false);
                first.layout(a, path, panes, splits);
                path.pop();
                path.push(true);
                second.layout(b, path, panes, splits);
                path.pop();
            }
        }
    }

    /// The pane nearest to `terminal` in `direction`, by the geometry of the
    /// tree in a unit square.
    ///
    /// A candidate must lie wholly on that side of the pane and must overlap it
    /// along the other axis. The closest wins; of equally close candidates the
    /// one overlapping most, then the nearest by centre, then the first in
    /// reading order.
    #[must_use]
    pub fn neighbor(&self, terminal: &str, direction: Direction) -> Option<String> {
        const TOLERANCE: f64 = 1e-9;
        let (panes, _) = self.geometry(Rect::from_size(1.0, 1.0));
        let source = panes.iter().find(|pane| pane.pane_id == terminal)?.rect;
        let center = |rect: Rect| match direction {
            Direction::Left | Direction::Right => rect.y + rect.height / 2.0,
            Direction::Up | Direction::Down => rect.x + rect.width / 2.0,
        };
        // How far the two rectangles overlap along the axis the move does not
        // travel.
        let overlap = |a: (f64, f64), b: (f64, f64)| (a.1.min(b.1) - a.0.max(b.0)).max(0.0);

        let mut best: Option<((f64, f64, f64), &str)> = None;
        for candidate in &panes {
            if candidate.pane_id == terminal {
                continue;
            }
            let rect = candidate.rect;
            let (gap, shared) = match direction {
                Direction::Left => (
                    source.x - rect.right(),
                    overlap((source.y, source.bottom()), (rect.y, rect.bottom())),
                ),
                Direction::Right => (
                    rect.x - source.right(),
                    overlap((source.y, source.bottom()), (rect.y, rect.bottom())),
                ),
                Direction::Up => (
                    source.y - rect.bottom(),
                    overlap((source.x, source.right()), (rect.x, rect.right())),
                ),
                Direction::Down => (
                    rect.y - source.bottom(),
                    overlap((source.x, source.right()), (rect.x, rect.right())),
                ),
            };
            if gap < -TOLERANCE || shared <= TOLERANCE {
                continue;
            }
            let score = (gap.max(0.0), -shared, (center(source) - center(rect)).abs());
            if best.is_none_or(|(best, _)| score < best) {
                best = Some((score, candidate.pane_id.as_str()));
            }
        }
        best.map(|(_, terminal)| terminal.to_owned())
    }

    fn write_canonical(&self, out: &mut String) {
        match self {
            Self::Pane { terminal } => write_quoted(terminal, out),
            Self::Split {
                direction,
                first,
                second,
                ..
            } => {
                out.push_str(direction.as_str());
                out.push('(');
                first.write_canonical(out);
                out.push(',');
                second.write_canonical(out);
                out.push(')');
            }
        }
    }
}

/// Cuts `area` at `ratio` along the split's axis. Both parts are cut at the
/// same edge, so they meet without a gap or an overlap.
#[must_use]
pub fn divide(area: Rect, direction: SplitDirection, ratio: f64) -> (Rect, Rect) {
    match direction {
        SplitDirection::Right => {
            let cut = area.x + area.width * ratio;
            (
                Rect::new(area.x, area.y, cut - area.x, area.height),
                Rect::new(cut, area.y, area.right() - cut, area.height),
            )
        }
        SplitDirection::Down => {
            let cut = area.y + area.height * ratio;
            (
                Rect::new(area.x, area.y, area.width, cut - area.y),
                Rect::new(area.x, cut, area.width, area.bottom() - cut),
            )
        }
    }
}

/// Quotes a terminal address for the canonical fingerprint form, escaping
/// the two characters that would otherwise make it ambiguous.
fn write_quoted(terminal: &str, out: &mut String) {
    out.push('"');
    for character in terminal.chars() {
        if character == '"' || character == '\\' {
            out.push('\\');
        }
        out.push(character);
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::clamp_ratio;

    /// `right(a, down(b, c))`.
    fn tree() -> SplitNode {
        SplitNode::split(
            SplitDirection::Right,
            0.5,
            SplitNode::pane("a"),
            SplitNode::split(
                SplitDirection::Down,
                0.6,
                SplitNode::pane("b"),
                SplitNode::pane("c"),
            )
            .unwrap(),
        )
        .unwrap()
    }

    /// `right(right(a, b), c)`, the tree the Herdr resize tests use.
    fn nested() -> SplitNode {
        SplitNode::split(
            SplitDirection::Right,
            0.5,
            SplitNode::split(
                SplitDirection::Right,
                0.5,
                SplitNode::pane("a"),
                SplitNode::pane("b"),
            )
            .unwrap(),
            SplitNode::pane("c"),
        )
        .unwrap()
    }

    fn path(key: &str) -> TreePath {
        TreePath::parse(key).unwrap()
    }

    #[test]
    fn a_tree_reads_in_order_and_knows_its_shape() {
        let root = tree();
        assert_eq!(root.panes(), vec!["a", "b", "c"]);
        assert_eq!(root.pane_count(), 3);
        assert_eq!(root.depth(), 2);
        assert!(root.contains("c"));
        assert!(!root.contains("d"));
        assert_eq!(root.terminal(), None);
        assert_eq!(SplitNode::pane("a").terminal(), Some("a"));
        assert_eq!(SplitNode::pane("a").depth(), 0);
        assert_eq!(root.split_paths(), vec![path(""), path("1")]);
    }

    #[test]
    fn a_single_pane_is_its_own_root() {
        let root = SplitNode::pane("t7");
        assert_eq!(root.panes(), vec!["t7"]);
        assert!(root.is_pane());
        assert_eq!(root.find("t7"), Some(path("")));
        assert_eq!(root.find("t8"), None);
        assert_eq!(root.split_paths(), Vec::<TreePath>::new());
    }

    #[test]
    fn every_pane_is_visited_with_its_path() {
        let root = tree();
        let mut visited = Vec::new();
        root.for_each_pane(&mut |path, terminal| visited.push((path.key(), terminal.to_owned())));
        assert_eq!(
            visited,
            vec![
                ("0".into(), "a".to_owned()),
                ("10".into(), "b".to_owned()),
                ("11".into(), "c".to_owned())
            ]
        );
    }

    #[test]
    fn paths_resolve_to_nodes() {
        let root = tree();
        assert_eq!(
            root.resolve(&[]),
            Some(&root),
            "the root is the outer split"
        );
        assert_eq!(root.split_at(&[]), Some((SplitDirection::Right, 0.5)));
        assert_eq!(root.resolve(&[false]).unwrap().terminal(), Some("a"));
        assert_eq!(root.resolve(&[true, false]).unwrap().terminal(), Some("b"));
        assert_eq!(root.resolve(&[true, true]).unwrap().terminal(), Some("c"));
        assert_eq!(root.resolve(&[false, true]), None, "a pane has no children");
        assert_eq!(root.resolve(&[true, true, false]), None);
        assert_eq!(root.split_at(&[true]), Some((SplitDirection::Down, 0.6)));
        assert_eq!(root.split_at(&[true, true]), None, "a pane is not a split");

        let mut root = root;
        *root.resolve_mut(&[true, false]).unwrap() = SplitNode::pane("b2");
        assert_eq!(root.resolve(&[true, false]).unwrap().terminal(), Some("b2"));
        assert_eq!(root.resolve_mut(&[false, false]), None);
    }
    #[test]
    fn tree_paths_round_trip_through_their_keys() {
        assert_eq!(path("").key(), "");
        assert_eq!(path("01").key(), "01");
        assert_eq!(path("01"), TreePath::from_bits([false, true]));
        assert_eq!(path("10").parent(), path("1"));
        assert_eq!(path("").parent(), path(""));
        assert_eq!(path("1").child(false).key(), "10");
        assert_eq!(path("1").child(true).key(), "11");
        assert!(path("").is_root());
        assert_eq!(path("01").len(), 2);
        assert!(path("01")[1]);
        assert_eq!(TreePath::parse("012"), None);
        assert_eq!(TreePath::parse("abc"), None);
        assert_eq!(TreePath::parse(" 0"), None);
        assert_eq!(path("10").to_string(), "10");
        assert_eq!(path("").split_id(), "root");
        assert_eq!(path("10").split_id(), "10");
        assert_eq!(TreePath::from_split_id("root"), Some(path("")));
        assert_eq!(TreePath::from_split_id("10"), Some(path("10")));
        assert_eq!(
            TreePath::from_split_id(""),
            None,
            "an empty identifier names nothing"
        );
        assert_eq!(TreePath::from_split_id("root0"), None);
    }

    #[test]
    fn tree_paths_serialize_as_their_keys() {
        assert_eq!(serde_json::to_string(&path("011")).unwrap(), "\"011\"");
        assert_eq!(
            serde_json::from_str::<TreePath>("\"10\"").unwrap(),
            path("10")
        );
        let error = serde_json::from_str::<TreePath>("\"2\"").unwrap_err();
        assert!(error.to_string().contains("invalid split path"), "{error}");
    }

    #[test]
    fn a_tree_reads_and_writes_herdr_layout_nodes() {
        let json = r#"{"type":"split","direction":"right","ratio":0.5,"first":{"type":"pane","pane_id":"a"},"second":{"type":"split","direction":"down","ratio":0.6,"first":{"type":"pane","pane_id":"b"},"second":{"type":"pane","pane_id":"c"}}}"#;
        let root: SplitNode = serde_json::from_str(json).unwrap();
        assert_eq!(root, tree());
        assert_eq!(serde_json::to_string(&root).unwrap(), json);
        assert_eq!(
            serde_json::to_string(&SplitNode::pane("t7")).unwrap(),
            r#"{"type":"pane","pane_id":"t7"}"#
        );
    }

    #[test]
    fn a_tree_stays_itself_through_json() {
        let round: SplitNode =
            serde_json::from_value(serde_json::to_value(nested()).unwrap()).unwrap();
        assert_eq!(round, nested());
        let layout = crate::layout::Layout::single("t1");
        let round: crate::layout::Layout =
            serde_json::from_value(serde_json::to_value(&layout).unwrap()).unwrap();
        assert_eq!(round, layout);
    }

    #[test]
    fn malformed_trees_are_rejected_with_the_reason() {
        let decode = |json: &str| {
            serde_json::from_str::<SplitNode>(json)
                .unwrap_err()
                .to_string()
        };
        assert!(
            decode(r#"{"type":"pane"}"#).contains("empty terminal"),
            "a pane needs a terminal"
        );
        assert!(
            decode(r#"{"type":"pane","pane_id":"a","first":{"type":"pane","pane_id":"b"}}"#)
                .contains("cannot have children")
        );
        assert!(decode(r#"{"type":"split","direction":"right","ratio":0.5,"first":{"type":"pane","pane_id":"a"}}"#).contains("two children"));
        assert!(decode(r#"{"type":"split","ratio":0.5,"first":{"type":"pane","pane_id":"a"},"second":{"type":"pane","pane_id":"b"}}"#).contains("right or down"));
        assert!(decode(r#"{"type":"split","direction":"up","ratio":0.5,"first":{"type":"pane","pane_id":"a"},"second":{"type":"pane","pane_id":"b"}}"#).contains("unknown variant"), "an unknown direction is refused");
        assert!(decode(r#"{"type":"split","direction":"right","ratio":1.5,"first":{"type":"pane","pane_id":"a"},"second":{"type":"pane","pane_id":"b"}}"#).contains("between 0 and 1"));
        assert!(decode(r#"{"type":"tab","pane_id":"a"}"#).contains("not a layout node type"));
    }

    #[test]
    fn a_template_may_leave_the_ratio_out() {
        let root: SplitNode = serde_json::from_str(
            r#"{"type":"split","direction":"down","first":{"type":"pane","pane_id":"a"},"second":{"type":"pane","pane_id":"b"}}"#,
        )
        .unwrap();
        assert_eq!(
            root.split_at(&[]),
            Some((SplitDirection::Down, DEFAULT_RATIO))
        );
    }

    #[test]
    fn a_split_needs_a_usable_ratio() {
        assert!(matches!(
            SplitNode::split(
                SplitDirection::Right,
                1.0,
                SplitNode::pane("a"),
                SplitNode::pane("b")
            ),
            Err(LayoutError::InvalidRatio { ratio: 1.0 })
        ));
        assert!(
            SplitNode::split(
                SplitDirection::Right,
                f64::NAN,
                SplitNode::pane("a"),
                SplitNode::pane("b")
            )
            .is_err()
        );
        assert!(
            SplitNode::split(
                SplitDirection::Right,
                0.0,
                SplitNode::pane("a"),
                SplitNode::pane("b")
            )
            .is_err()
        );
        assert!(
            SplitNode::split(
                SplitDirection::Right,
                0.25,
                SplitNode::pane("a"),
                SplitNode::pane("b")
            )
            .is_ok()
        );
    }

    #[test]
    fn a_tree_rejects_a_terminal_shown_twice() {
        let mut root = tree();
        assert_eq!(root.validate(), Ok(()));
        root.replace_terminal("c", "a");
        assert_eq!(
            root.validate(),
            Err(LayoutError::DuplicateTerminal("a".into()))
        );
        root.replace_terminal("a", "");
        assert_eq!(root.validate(), Err(LayoutError::EmptyTerminal));
    }

    #[test]
    fn the_fingerprint_ignores_ratios_and_everything_else_that_matters() {
        let root = tree();
        let fingerprint = LayoutFingerprint::of(Some(&root));
        assert_eq!(fingerprint.as_str(), r#"right("a",down("b","c"))"#);
        assert_eq!(fingerprint.to_string(), r#"right("a",down("b","c"))"#);

        let mut copy = root.clone();
        copy.resolve_mut(&[true])
            .unwrap()
            .set_ratio(&[], 0.7)
            .unwrap();
        assert_eq!(
            LayoutFingerprint::of(Some(&copy)),
            fingerprint,
            "a ratio is not part of the structure"
        );

        copy.replace_terminal("c", "d");
        assert_ne!(
            LayoutFingerprint::of(Some(&copy)),
            fingerprint,
            "a pane's identity is"
        );

        let mut reordered = root.clone();
        reordered.swap("a", "c").unwrap();
        assert_ne!(
            LayoutFingerprint::of(Some(&reordered)),
            fingerprint,
            "which pane is where is part of the structure"
        );

        let stacked = SplitNode::split(
            SplitDirection::Down,
            0.5,
            SplitNode::pane("a"),
            SplitNode::pane("b"),
        )
        .unwrap();
        let side_by_side = SplitNode::split(
            SplitDirection::Right,
            0.5,
            SplitNode::pane("a"),
            SplitNode::pane("b"),
        )
        .unwrap();
        assert_ne!(
            LayoutFingerprint::of(Some(&stacked)),
            LayoutFingerprint::of(Some(&side_by_side)),
            "the direction of a split is part of the structure"
        );
        assert_eq!(
            LayoutFingerprint::of(Some(&root)),
            fingerprint,
            "the original was not changed"
        );
    }

    #[test]
    fn a_fingerprint_quotes_the_characters_that_would_make_it_ambiguous() {
        let root = SplitNode::split(
            SplitDirection::Right,
            0.5,
            SplitNode::pane("a,b(c)"),
            SplitNode::pane("x\"y\\z"),
        )
        .unwrap();
        let fingerprint = LayoutFingerprint::of(Some(&root)).as_str().to_owned();
        assert_eq!(fingerprint, r#"right("a,b(c)","x\"y\\z")"#);
        let other = SplitNode::split(
            SplitDirection::Right,
            0.5,
            SplitNode::pane("a"),
            SplitNode::pane("b(c),x\"y\\z"),
        )
        .unwrap();
        assert_ne!(LayoutFingerprint::of(Some(&other)).as_str(), fingerprint);
        assert_eq!(LayoutFingerprint::of(None).as_str(), "");
        assert_eq!(
            LayoutFingerprint::of(Some(&SplitNode::pane("t7"))).as_str(),
            "\"t7\""
        );
    }

    #[test]
    fn resize_prefers_the_requested_edge_and_falls_back_to_the_other() {
        let root = nested();
        for (pane, direction, want) in [
            ("b", Direction::Right, ""),
            ("b", Direction::Left, "0"),
            ("c", Direction::Right, ""),
            ("a", Direction::Left, "0"),
            ("a", Direction::Right, "0"),
            ("c", Direction::Left, ""),
        ] {
            assert_eq!(
                root.split_for(pane, direction).unwrap().key(),
                want,
                "{pane} toward {direction:?}"
            );
        }
        for direction in Direction::ALL {
            assert_eq!(
                root.split_for("missing", direction),
                Err(LayoutError::UnknownTerminal("missing".into()))
            );
        }
    }

    #[test]
    fn resize_reports_a_missing_axis_instead_of_guessing() {
        let root = tree();
        assert_eq!(root.split_for("c", Direction::Up).unwrap().key(), "1");
        assert_eq!(root.split_for("c", Direction::Left).unwrap().key(), "");
        assert_eq!(
            root.split_for("a", Direction::Down),
            Err(LayoutError::NoSplitOnAxis("a".into(), "down"))
        );
        assert_eq!(
            root.split_for("b", Direction::Left).unwrap().key(),
            "",
            "the root divider is on the left of the right column"
        );
    }

    #[test]
    fn ratios_change_in_place() {
        let mut root = tree();
        root.set_ratio(&[true], 0.25).unwrap();
        assert_eq!(root.split_at(&[true]), Some((SplitDirection::Down, 0.25)));
        assert_eq!(root.set_ratio(&[], 0.9).unwrap(), ());
        assert_eq!(
            root.panes(),
            vec!["a", "b", "c"],
            "the structure is untouched"
        );
        assert_eq!(
            root.set_ratio(&[true], 1.0),
            Err(LayoutError::InvalidRatio { ratio: 1.0 })
        );
        assert_eq!(
            root.set_ratio(&[true, false], 0.5),
            Err(LayoutError::PathThroughPane("10".into()))
        );
        assert_eq!(
            root.set_ratio(&[true, true, false], 0.5),
            Err(LayoutError::MissingNode("110".into()))
        );
    }

    #[test]
    fn a_pane_splits_and_the_new_pane_lands_toward_the_direction() {
        let mut root = SplitNode::pane("a");
        assert_eq!(
            root.split_pane("a", Direction::Right, "b", 0.5)
                .unwrap()
                .key(),
            "1"
        );
        assert_eq!(root.split_at(&[]), Some((SplitDirection::Right, 0.5)));
        assert_eq!(root.panes(), vec!["a", "b"]);

        let mut root = SplitNode::pane("a");
        assert_eq!(
            root.split_pane("a", Direction::Up, "b", 0.5).unwrap().key(),
            "0"
        );
        assert_eq!(root.split_at(&[]), Some((SplitDirection::Down, 0.5)));
        assert_eq!(root.panes(), vec!["b", "a"], "the new pane goes above");

        let mut root = SplitNode::pane("a");
        assert_eq!(
            root.split_pane("a", Direction::Left, "b", 0.5)
                .unwrap()
                .key(),
            "0"
        );
        assert_eq!(root.split_at(&[]), Some((SplitDirection::Right, 0.5)));

        let mut root = tree();
        assert_eq!(
            root.split_pane("b", Direction::Down, "d", 0.3)
                .unwrap()
                .key(),
            "101"
        );
        assert_eq!(root.panes(), vec!["a", "b", "d", "c"]);
    }

    #[test]
    fn splitting_refuses_what_would_break_the_tree() {
        let mut root = tree();
        assert_eq!(
            root.split_pane("b", Direction::Right, "c", 0.5),
            Err(LayoutError::DuplicateTerminal("c".into()))
        );
        assert_eq!(
            root.split_pane("b", Direction::Right, "d", 1.0),
            Err(LayoutError::InvalidRatio { ratio: 1.0 })
        );
        assert_eq!(
            root.split_pane("missing", Direction::Right, "d", 0.5),
            Err(LayoutError::UnknownTerminal("missing".into()))
        );
        assert_eq!(
            root.panes(),
            vec!["a", "b", "c"],
            "a refused split leaves the tree alone"
        );
        assert_eq!(root.validate(), Ok(()));
    }

    #[test]
    fn removing_a_pane_collapses_its_split() {
        let mut root = tree();
        assert_eq!(root.remove("c"), Ok(true));
        assert_eq!(root.panes(), vec!["a", "b"]);
        assert_eq!(
            root.split_paths(),
            vec![path("")],
            "the split that held one pane is gone"
        );
        assert_eq!(
            root.resolve(&[true]).unwrap().terminal(),
            Some("b"),
            "the sibling takes over the area"
        );

        assert_eq!(root.remove("b"), Ok(true));
        assert_eq!(root.panes(), vec!["a"]);
        assert_eq!(
            root.remove("a"),
            Ok(false),
            "the last pane cannot collapse into anything"
        );
        assert_eq!(
            root.panes(),
            vec!["a"],
            "and is left for the caller to drop"
        );
        assert_eq!(
            root.remove("missing"),
            Err(LayoutError::UnknownTerminal("missing".into()))
        );
    }

    #[test]
    fn removing_a_nested_pane_keeps_the_outer_split() {
        let mut root = nested();
        assert_eq!(root.remove("b"), Ok(true));
        assert_eq!(
            root.split_paths(),
            vec![path("")],
            "the inner split collapsed"
        );
        assert_eq!(root.panes(), vec!["a", "c"]);
        assert_eq!(root.split_at(&[]), Some((SplitDirection::Right, 0.5)));
    }

    #[test]
    fn retain_drops_every_pane_that_fails_the_test() {
        let mut root = tree();
        assert!(root.retain(|terminal| terminal != "a"));
        assert_eq!(root.panes(), vec!["b", "c"]);
        assert_eq!(
            root.split_at(&[]),
            Some((SplitDirection::Down, 0.6)),
            "the remaining split keeps its ratio"
        );
        assert!(!root.retain(|_| false), "nothing is left to show");
        assert_eq!(
            root.panes(),
            vec!["b", "c"],
            "the tree is left as it was for the caller to drop"
        );
        assert!(root.retain(|_| true));
    }

    #[test]
    fn pruning_keeps_the_shape_of_what_survives() {
        let root = nested();
        let only_b = root.pruned(|terminal| terminal == "b").unwrap();
        assert_eq!(only_b, SplitNode::pane("b"));

        let left_column = root.pruned(|terminal| terminal != "c").unwrap();
        assert_eq!(
            left_column.split_at(&[]),
            Some((SplitDirection::Right, 0.5))
        );
        assert_eq!(
            left_column.panes(),
            vec!["a", "b"],
            "a split that loses a child goes away"
        );
        assert_eq!(
            root.panes(),
            vec!["a", "b", "c"],
            "pruning does not touch the original"
        );

        let without_a = root.pruned(|terminal| terminal != "a").unwrap();
        assert_eq!(
            without_a.split_paths(),
            vec![path("")],
            "the outer split survives"
        );
        assert_eq!(without_a.panes(), vec!["b", "c"]);
        assert_eq!(root.pruned(|_| false), None);
    }

    #[test]
    fn swapping_exchanges_two_panes_and_nothing_else() {
        let mut root = tree();
        root.swap("a", "c").unwrap();
        assert_eq!(root.panes(), vec!["c", "b", "a"]);
        assert_eq!(
            LayoutFingerprint::of(Some(&root)).as_str(),
            r#"right("c",down("b","a"))"#
        );
        root.swap("a", "a").unwrap();
        assert_eq!(root.panes(), vec!["c", "b", "a"]);
        assert_eq!(
            root.swap("a", "missing"),
            Err(LayoutError::UnknownTerminal("missing".into()))
        );
        assert_eq!(root.panes(), vec!["c", "b", "a"]);
        assert_eq!(
            root.validate(),
            Ok(()),
            "a swap never duplicates a terminal"
        );
    }

    #[test]
    fn geometry_cuts_every_split_at_a_shared_edge() {
        let (panes, splits) = tree().geometry(Rect::new(10.0, 20.0, 400.0, 200.0));
        let rect = |pane: &str| panes.iter().find(|p| p.pane_id == pane).unwrap().rect;
        assert_eq!(rect("a"), Rect::new(10.0, 20.0, 200.0, 200.0));
        assert_eq!(rect("b"), Rect::new(210.0, 20.0, 200.0, 120.0));
        assert_eq!(rect("c"), Rect::new(210.0, 140.0, 200.0, 80.0));
        assert_eq!(
            rect("a").right(),
            rect("b").x,
            "neighbours meet without a seam"
        );
        assert_eq!(rect("b").bottom(), rect("c").y);
        assert_eq!(rect("c").bottom(), 220.0);
        assert_eq!(rect("b").right(), 410.0);

        assert_eq!(splits.len(), 2);
        assert_eq!(
            splits[0].id, "root",
            "a divider needs an identifier that is not empty"
        );
        assert_eq!(splits[0].rect, Rect::new(10.0, 20.0, 400.0, 200.0));
        assert_eq!(
            splits[0].divider_position(),
            210.0,
            "the divider is where the two panes meet"
        );
        assert_eq!(splits[1].id, "1");
        assert_eq!(splits[1].direction, SplitDirection::Down);
        assert_eq!(splits[1].divider_position(), 140.0);

        let (single, no_splits) = SplitNode::pane("t7").geometry(Rect::new(1.0, 2.0, 3.0, 4.0));
        assert_eq!(
            single,
            vec![PaneRect {
                pane_id: "t7".into(),
                rect: Rect::new(1.0, 2.0, 3.0, 4.0)
            }]
        );
        assert!(no_splits.is_empty());
    }

    #[test]
    fn dividing_cuts_at_the_ratio_and_the_parts_fill_the_area() {
        let area = Rect::new(10.0, 20.0, 100.0, 50.0);
        let (a, b) = divide(area, SplitDirection::Right, 0.25);
        assert_eq!((a.width, b.width, b.x), (25.0, 75.0, 35.0));
        assert_eq!(
            (a.y, a.height, b.y, b.height),
            (20.0, 50.0, 20.0, 50.0),
            "a right split divides the width only"
        );
        assert_eq!(a.right(), b.x, "the parts meet at the cut");

        let (a, b) = divide(area, SplitDirection::Down, 0.8);
        assert_eq!((a.height, b.height, b.y), (40.0, 10.0, 60.0));
        assert_eq!(
            (a.x, a.width, b.x, b.width),
            (10.0, 100.0, 10.0, 100.0),
            "a down split divides the height only"
        );
        assert_eq!(a.bottom(), b.y);
    }
    #[test]
    fn moving_focus_finds_the_pane_in_the_direction() {
        let root = tree();
        assert_eq!(
            root.neighbor("a", Direction::Right).as_deref(),
            Some("b"),
            "the nearest pane that overlaps wins"
        );
        assert_eq!(
            root.neighbor("a", Direction::Down),
            None,
            "nothing is below the left column"
        );
        assert_eq!(root.neighbor("a", Direction::Left), None);
        assert_eq!(root.neighbor("a", Direction::Up), None);
        assert_eq!(root.neighbor("b", Direction::Left).as_deref(), Some("a"));
        assert_eq!(root.neighbor("c", Direction::Left).as_deref(), Some("a"));
        assert_eq!(root.neighbor("b", Direction::Down).as_deref(), Some("c"));
        assert_eq!(root.neighbor("c", Direction::Up).as_deref(), Some("b"));
        assert_eq!(root.neighbor("b", Direction::Up), None);
        assert_eq!(root.neighbor("c", Direction::Right), None);
        assert_eq!(root.neighbor("missing", Direction::Right), None);
    }

    #[test]
    fn moving_focus_prefers_the_closest_pane_then_the_one_that_overlaps_most() {
        // A wide pane on the left, two narrow panes on the right of it.
        let root = SplitNode::split(
            SplitDirection::Right,
            0.5,
            SplitNode::pane("wide"),
            SplitNode::split(
                SplitDirection::Down,
                0.5,
                SplitNode::pane("top"),
                SplitNode::pane("bottom"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            root.neighbor("wide", Direction::Right).as_deref(),
            Some("top"),
            "both are equally close; the first in reading order wins"
        );
        assert_eq!(
            root.neighbor("top", Direction::Left).as_deref(),
            Some("wide")
        );
        assert_eq!(
            root.neighbor("bottom", Direction::Left).as_deref(),
            Some("wide")
        );
    }

    #[test]
    fn moving_focus_skips_a_pane_that_does_not_overlap() {
        // Two stacked panes on the left, one tall pane on the right, and a
        // pane below them all that does not line up with the top one.
        let root = SplitNode::split(
            SplitDirection::Down,
            0.5,
            SplitNode::split(
                SplitDirection::Right,
                0.5,
                SplitNode::split(
                    SplitDirection::Down,
                    0.5,
                    SplitNode::pane("top"),
                    SplitNode::pane("mid"),
                )
                .unwrap(),
                SplitNode::pane("tall"),
            )
            .unwrap(),
            SplitNode::pane("below"),
        )
        .unwrap();
        assert_eq!(
            root.neighbor("top", Direction::Right).as_deref(),
            Some("tall")
        );
        assert_eq!(
            root.neighbor("tall", Direction::Left).as_deref(),
            Some("top"),
            "an exact tie goes to the first pane in reading order"
        );
        assert_eq!(
            root.neighbor("below", Direction::Up).as_deref(),
            Some("mid")
        );
        assert_eq!(
            root.neighbor("top", Direction::Down).as_deref(),
            Some("mid")
        );
    }

    #[test]
    fn clamping_brings_a_ratio_into_the_range_the_ui_allows() {
        assert_eq!(clamp_ratio(0.5), 0.5);
        assert_eq!(clamp_ratio(0.01), crate::geometry::MIN_RATIO);
        assert_eq!(clamp_ratio(0.99), crate::geometry::MAX_RATIO);
        assert_eq!(clamp_ratio(f64::NAN), DEFAULT_RATIO);
        assert_eq!(
            clamp_ratio(f64::INFINITY),
            DEFAULT_RATIO,
            "a ratio that is not a number restarts from the middle"
        );
        assert_eq!(clamp_ratio(3.0), crate::geometry::MAX_RATIO);
    }
}
