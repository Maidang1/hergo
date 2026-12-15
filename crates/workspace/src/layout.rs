//! A space's arrangement: its split tree, which pane has focus, and whether
//! one pane is zoomed to fill the whole area.
//!
//! Geometry is computed in two steps. [`Layout::geometry`] lays the tree out
//! in a source area; [`Layout::project`] maps that into the DIP rectangle of a
//! window. In between, or after, a pointer position finds a divider.

use serde::{Deserialize, Serialize};

use crate::geometry::{
    self, DIVIDER_HIT_WIDTH, Direction, GeometryError, PaneRect, Projection, Rect, SplitRect,
    clamp_ratio, hit_split,
};
use crate::tree::{LayoutError, LayoutFingerprint, SplitNode, TreePath};

/// How a space shows its terminals.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Layout {
    /// The split tree. `None` while the space shows no terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<SplitNode>,
    /// The pane that has focus, when a pane does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<String>,
    /// The pane zoomed to fill the area, when one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoomed: Option<String>,
}

impl Layout {
    /// An arrangement with no panes.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// An arrangement showing one terminal, which has focus.
    #[must_use]
    pub fn single(terminal: impl Into<String>) -> Self {
        let terminal = terminal.into();
        Self {
            root: Some(SplitNode::pane(terminal.clone())),
            focused: Some(terminal),
            zoomed: None,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// Every pane's terminal, in reading order.
    #[must_use]
    pub fn panes(&self) -> Vec<&str> {
        self.root.as_ref().map_or_else(Vec::new, SplitNode::panes)
    }

    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.root.as_ref().map_or(0, SplitNode::pane_count)
    }

    #[must_use]
    pub fn contains(&self, terminal: &str) -> bool {
        self.root
            .as_ref()
            .is_some_and(|root| root.contains(terminal))
    }

    /// Checks that every pane names a terminal and none is shown twice.
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.root.as_ref().map_or(Ok(()), SplitNode::validate)
    }

    /// Which terminal sits where, as an exact structural identity.
    #[must_use]
    pub fn fingerprint(&self) -> LayoutFingerprint {
        LayoutFingerprint::of(self.root.as_ref())
    }

    /// The pane that has focus: the focused terminal when it is one of the
    /// panes, else the first pane.
    #[must_use]
    pub fn focus(&self) -> Option<&str> {
        let panes = self.panes();
        panes
            .iter()
            .copied()
            .find(|pane| Some(*pane) == self.focused.as_deref())
            .or_else(|| panes.first().copied())
    }

    #[must_use]
    pub fn is_zoomed(&self) -> bool {
        self.zoomed
            .as_deref()
            .is_some_and(|zoomed| self.contains(zoomed))
    }

    /// The panes on screen: only the zoomed pane while zoomed, else all.
    #[must_use]
    pub fn visible_panes(&self) -> Vec<&str> {
        match self
            .zoomed
            .as_deref()
            .filter(|zoomed| self.contains(zoomed))
        {
            Some(zoomed) => vec![zoomed],
            None => self.panes(),
        }
    }

    #[must_use]
    pub fn is_visible(&self, terminal: &str) -> bool {
        self.visible_panes().contains(&terminal)
    }

    /// Moves focus to a pane.
    ///
    /// While a pane is zoomed, only it is on screen. Focusing one of the
    /// hidden panes would leave nothing selected that the user can see, so
    /// the zoomed pane stays selected instead. Returns whether focus moved.
    pub fn set_focus(&mut self, terminal: &str) -> bool {
        if !self.contains(terminal) {
            return false;
        }
        let target = self
            .zoomed
            .as_deref()
            .filter(|_| !self.is_visible(terminal))
            .unwrap_or(terminal);
        if self.focused.as_deref() == Some(target) {
            return false;
        }
        self.focused = Some(target.to_owned());
        true
    }

    /// Zooms a pane to fill the area and focuses it.
    pub fn zoom(&mut self, terminal: &str) -> Result<(), LayoutError> {
        if !self.contains(terminal) {
            return Err(LayoutError::UnknownTerminal(terminal.to_owned()));
        }
        self.zoomed = Some(terminal.to_owned());
        self.focused = Some(terminal.to_owned());
        Ok(())
    }

    /// Restores the whole arrangement. Returns whether a zoom ended.
    pub fn unzoom(&mut self) -> bool {
        self.zoomed.take().is_some()
    }

    /// Zooms the focused pane, or restores the arrangement when a pane is
    /// zoomed. Returns whether anything changed.
    pub fn toggle_zoom(&mut self) -> bool {
        if self.is_zoomed() {
            return self.unzoom();
        }
        let Some(focus) = self.focus().map(str::to_owned) else {
            return false;
        };
        self.zoom(&focus).is_ok()
    }

    /// The pane next to the focused one in `direction`.
    #[must_use]
    pub fn neighbor(&self, direction: Direction) -> Option<String> {
        self.root.as_ref()?.neighbor(self.focus()?, direction)
    }

    /// Moves focus to the neighbouring pane. A zoom ends first, so that every
    /// pane can be reached. Returns whether focus moved.
    pub fn focus_neighbor(&mut self, direction: Direction) -> bool {
        let Some(neighbor) = self.neighbor(direction) else {
            return false;
        };
        self.zoomed = None;
        self.focused = Some(neighbor);
        true
    }

    /// Swaps the focused pane with its neighbor in `direction`. Ends zoom so
    /// both panes are visible and keeps focus on the moved pane.
    pub fn swap_neighbor(&mut self, direction: Direction) -> bool {
        let Some(focus) = self.focus().map(str::to_owned) else {
            return false;
        };
        let Some(target) = self.neighbor(direction) else {
            return false;
        };
        let swapped = self
            .root
            .as_mut()
            .is_some_and(|root| root.swap(&focus, &target).is_ok());
        if swapped {
            self.zoomed = None;
            self.focused = Some(focus);
        }
        swapped
    }

    /// Moves focus `delta` panes along reading order, wrapping at both ends.
    /// A zoom ends first. Returns whether focus moved.
    pub fn cycle_focus(&mut self, delta: isize) -> bool {
        let panes = self.panes();
        if panes.len() < 2 {
            return false;
        }
        let current = panes
            .iter()
            .position(|pane| Some(*pane) == self.focus())
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(panes.len() as isize) as usize;
        let target = panes[next].to_owned();
        self.zoomed = None;
        self.focused = Some(target);
        true
    }

    /// Shows `new_terminal` in a new pane toward `direction` from the pane
    /// showing `terminal`, and focuses the new pane. Returns the new pane's
    /// path.
    pub fn split(
        &mut self,
        terminal: &str,
        direction: Direction,
        new_terminal: impl Into<String>,
    ) -> Result<TreePath, LayoutError> {
        let new_terminal = new_terminal.into();
        if !self.contains(terminal) {
            return Err(LayoutError::UnknownTerminal(terminal.to_owned()));
        }
        let path = self
            .root
            .as_mut()
            .expect("a layout that contains a pane has a tree")
            .split_pane(
                terminal,
                direction,
                new_terminal.clone(),
                geometry::DEFAULT_RATIO,
            )?;
        // The new pane must be seen, whoever was zoomed before.
        self.zoomed = None;
        self.focused = Some(new_terminal);
        Ok(path)
    }

    /// Replaces `old_terminal` in place with `new_terminal`, updating focus
    /// and zoom if they referenced `old_terminal`.
    pub fn replace_pane(
        &mut self,
        old_terminal: &str,
        new_terminal: impl Into<String>,
    ) -> Result<(), LayoutError> {
        let new_terminal = new_terminal.into();
        if new_terminal.trim().is_empty() {
            return Err(LayoutError::EmptyTerminal);
        }
        if !self.contains(old_terminal) {
            return Err(LayoutError::UnknownTerminal(old_terminal.to_owned()));
        }
        if self
            .root
            .as_mut()
            .is_some_and(|root| root.replace_pane(old_terminal, &new_terminal))
        {
            if self.focused.as_deref() == Some(old_terminal) {
                self.focused = Some(new_terminal.clone());
            }
            if self.zoomed.as_deref() == Some(old_terminal) {
                self.zoomed = Some(new_terminal);
            }
        }
        Ok(())
    }

    /// Stops showing `terminal`. Its sibling pane takes over the area, and
    /// takes the focus when the removed pane had it.
    pub fn remove(&mut self, terminal: &str) -> Result<(), LayoutError> {
        if !self.contains(terminal) {
            return Err(LayoutError::UnknownTerminal(terminal.to_owned()));
        }
        let had_focus = self.focus() == Some(terminal);
        let successor = self.sibling(terminal);
        self.retain(|pane| pane != terminal);
        if let (true, Some(successor)) = (had_focus, successor)
            && self.contains(&successor)
        {
            self.focused = Some(successor);
        }
        Ok(())
    }

    /// The first pane of the subtree that fills the area `terminal` leaves.
    fn sibling(&self, terminal: &str) -> Option<String> {
        let root = self.root.as_ref()?;
        let path = root.find(terminal)?;
        if path.is_root() {
            return None;
        }
        let sibling = path
            .parent()
            .child(!path.last().expect("a non-root path has a last step"));
        root.resolve(&sibling)
            .and_then(|node| node.panes().first().map(|pane| (*pane).to_owned()))
    }

    /// Stops showing every pane for which `keep` returns `false`. Returns
    /// whether any pane was removed.
    pub fn retain(&mut self, keep: impl FnMut(&str) -> bool) -> bool {
        let before = self.fingerprint();
        let kept = self.root.as_mut().is_none_or(|root| root.retain(keep));
        if !kept {
            self.root = None;
        }
        self.normalize();
        self.fingerprint() != before
    }

    /// Drops focus and zoom that no longer name a pane, and gives focus to a
    /// pane when none has it. Returns whether anything changed.
    pub fn normalize(&mut self) -> bool {
        let before = self.clone();
        if self.root.is_none() {
            self.focused = None;
            self.zoomed = None;
        }
        if self
            .zoomed
            .as_deref()
            .is_some_and(|zoomed| !self.contains(zoomed))
        {
            self.zoomed = None;
        }
        self.focused = self.focus().map(str::to_owned);
        self != &before
    }

    /// The panes and dividers on screen, laid out in `area`.
    ///
    /// While zoomed only the zoomed pane is on screen, filling the area, and
    /// there are no dividers to drag.
    #[must_use]
    pub fn geometry(&self, area: Rect) -> (Vec<PaneRect>, Vec<SplitRect>) {
        match self
            .zoomed
            .as_deref()
            .filter(|zoomed| self.contains(zoomed))
        {
            Some(zoomed) => (
                vec![PaneRect {
                    pane_id: zoomed.to_owned(),
                    rect: area,
                }],
                Vec::new(),
            ),
            None => self
                .root
                .as_ref()
                .map_or_else(|| (Vec::new(), Vec::new()), |root| root.geometry(area)),
        }
    }

    /// Maps the panes and dividers on screen from `area` into `viewport`.
    pub fn project(&self, area: Rect, viewport: Rect) -> Result<Projection, GeometryError> {
        let (panes, splits) = self.geometry(area);
        geometry::project(area, &panes, &splits, viewport)
    }

    /// The divider within the grab band of `(x, y)`, among projected dividers.
    #[must_use]
    pub fn divider_at(&self, projected: &[SplitRect], x: f64, y: f64) -> Option<TreePath> {
        hit_split(projected, x, y, DIVIDER_HIT_WIDTH)
            .and_then(|split| TreePath::from_split_id(&split.id))
    }

    /// The split's ratio that puts its divider under `(x, y)`, where the
    /// coordinates are in the space of `area`.
    pub fn ratio_at(
        &self,
        path: &TreePath,
        area: Rect,
        x: f64,
        y: f64,
    ) -> Result<f64, LayoutError> {
        let root = self
            .root
            .as_ref()
            .ok_or_else(|| LayoutError::MissingNode(path.key()))?;
        let (_, splits) = root.geometry(area);
        let split = splits
            .iter()
            .find(|split| split.id == path.split_id())
            .ok_or_else(|| LayoutError::MissingNode(path.key()))?;
        geometry::ratio_at(split, x, y).ok_or(LayoutError::InvalidRatio { ratio: f64::NAN })
    }

    /// Sets the ratio of the split at `path`, keeping it within the range a
    /// divider can be dragged to.
    pub fn set_ratio(&mut self, path: &TreePath, ratio: f64) -> Result<(), LayoutError> {
        self.root
            .as_mut()
            .ok_or_else(|| LayoutError::MissingNode(path.key()))?
            .set_ratio(path, clamp_ratio(ratio))
    }

    /// Moves the divider at `path` so that it sits under `(x, y)`.
    pub fn drag_divider(
        &mut self,
        path: &TreePath,
        area: Rect,
        x: f64,
        y: f64,
    ) -> Result<(), LayoutError> {
        let ratio = self.ratio_at(path, area, x, y)?;
        self.set_ratio(path, ratio)
    }

    /// Moves the divider on `terminal`'s `direction` edge to give the pane
    /// `ratio` of its split. Returns the path of the divider that moved.
    pub fn resize(
        &mut self,
        terminal: &str,
        direction: Direction,
        ratio: f64,
    ) -> Result<TreePath, LayoutError> {
        let root = self
            .root
            .as_mut()
            .ok_or_else(|| LayoutError::UnknownTerminal(terminal.to_owned()))?;
        let path = root.split_for(terminal, direction)?;
        root.set_ratio(&path, clamp_ratio(ratio))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::SplitDirection;

    fn layout() -> Layout {
        Layout {
            root: Some(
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
                .unwrap(),
            ),
            focused: Some("b".into()),
            zoomed: None,
        }
    }

    #[test]
    fn an_empty_layout_has_no_panes_and_no_focus() {
        let layout = Layout::empty();
        assert!(layout.is_empty());
        assert_eq!(layout.panes(), Vec::<&str>::new());
        assert_eq!(layout.focus(), None);
        assert!(!layout.is_zoomed());
        assert_eq!(
            layout.geometry(Rect::from_size(100.0, 100.0)),
            (Vec::new(), Vec::new())
        );
        assert_eq!(layout.validate(), Ok(()));
        assert_eq!(layout.fingerprint().as_str(), "");
        assert_eq!(
            serde_json::to_value(Layout::empty()).unwrap(),
            serde_json::json!({}),
            "an empty layout stores nothing"
        );
    }

    #[test]
    fn a_single_pane_layout_focuses_its_pane() {
        let layout = Layout::single("t7");
        assert_eq!(layout.panes(), vec!["t7"]);
        assert_eq!(layout.focus(), Some("t7"));
        assert!(layout.contains("t7"));
        assert_eq!(layout.fingerprint().as_str(), "\"t7\"");
        assert_eq!(
            serde_json::to_value(&layout).unwrap(),
            serde_json::json!({"root": {"type": "pane", "pane_id": "t7"}, "focused": "t7"})
        );
    }

    #[test]
    fn focus_falls_back_to_the_first_pane_when_its_pane_is_gone() {
        let mut layout = layout();
        assert_eq!(layout.focus(), Some("b"));
        layout.focused = Some("missing".into());
        assert_eq!(layout.focus(), Some("a"));
        assert_eq!(layout.visible_panes(), vec!["a", "b", "c"]);
    }

    #[test]
    fn focus_moves_only_to_a_pane_that_exists() {
        let mut layout = layout();
        assert!(layout.set_focus("c"));
        assert_eq!(layout.focus(), Some("c"));
        assert!(!layout.set_focus("c"), "focus is already there");
        assert!(!layout.set_focus("missing"));
        assert_eq!(layout.focus(), Some("c"));
    }

    #[test]
    fn a_zoomed_pane_fills_the_area_and_hides_the_dividers() {
        let mut layout = layout();
        layout.set_focus("c");
        layout.zoom("c").unwrap();
        assert!(layout.is_zoomed());
        assert_eq!(layout.focus(), Some("c"));
        assert_eq!(layout.visible_panes(), vec!["c"]);
        assert!(layout.is_visible("c"));
        assert!(!layout.is_visible("a"));

        let area = Rect::new(0.0, 0.0, 400.0, 200.0);
        let (panes, splits) = layout.geometry(area);
        assert_eq!(
            panes,
            vec![PaneRect {
                pane_id: "c".into(),
                rect: area
            }]
        );
        assert!(splits.is_empty(), "there is nothing to drag while zoomed");
        assert_eq!(
            layout
                .project(area, Rect::new(10.0, 10.0, 800.0, 400.0))
                .unwrap()
                .panes[0]
                .rect,
            Rect::new(10.0, 10.0, 800.0, 400.0)
        );

        assert!(layout.toggle_zoom());
        assert!(!layout.is_zoomed());
        assert_eq!(
            layout.visible_panes(),
            vec!["a", "b", "c"],
            "the arrangement is restored"
        );
        assert_eq!(layout.focus(), Some("c"), "focus is kept");
        assert!(!layout.unzoom(), "unzooming twice changes nothing");
    }

    #[test]
    fn focus_on_a_hidden_pane_keeps_the_zoomed_pane_selected() {
        let mut layout = layout();
        layout.zoom("b").unwrap();
        assert!(
            !layout.set_focus("a"),
            "a hidden pane cannot take the selection"
        );
        assert_eq!(layout.focus(), Some("b"));
        assert!(!layout.set_focus("c"), "nor can another hidden pane");
        assert_eq!(layout.focus(), Some("b"));
    }

    #[test]
    fn zoom_needs_a_pane_of_the_layout() {
        let mut layout = layout();
        assert_eq!(
            layout.zoom("missing"),
            Err(LayoutError::UnknownTerminal("missing".into()))
        );
        assert!(!layout.is_zoomed());
        layout.zoomed = Some("missing".into());
        assert!(
            !layout.is_zoomed(),
            "a zoom that names no pane is not a zoom"
        );
        assert_eq!(layout.visible_panes(), vec!["a", "b", "c"]);
    }

    #[test]
    fn toggling_zoom_on_an_empty_layout_changes_nothing() {
        let mut layout = Layout::empty();
        assert!(!layout.toggle_zoom());
        assert!(!layout.focus_neighbor(Direction::Right));
        assert!(!layout.cycle_focus(1));
    }

    #[test]
    fn focus_moves_to_the_neighbour_and_ends_a_zoom() {
        // a fills the left half; b is top right, with c below it.
        let mut layout = layout();
        assert_eq!(layout.focus(), Some("b"));
        assert!(layout.focus_neighbor(Direction::Left));
        assert_eq!(layout.focus(), Some("a"));
        assert!(
            !layout.focus_neighbor(Direction::Up),
            "nothing is above the left column"
        );
        assert_eq!(layout.focus(), Some("a"));
        assert!(layout.focus_neighbor(Direction::Right));
        assert_eq!(layout.focus(), Some("b"));
        layout.zoom("b").unwrap();
        assert!(layout.focus_neighbor(Direction::Down));
        assert!(!layout.is_zoomed(), "moving focus reaches every pane");
        assert_eq!(layout.focus(), Some("c"));
    }
    #[test]
    fn focus_cycles_through_panes_in_reading_order() {
        let mut layout = layout();
        layout.set_focus("a");
        assert!(layout.cycle_focus(1));
        assert_eq!(layout.focus(), Some("b"));
        layout.cycle_focus(1);
        assert_eq!(layout.focus(), Some("c"));
        layout.cycle_focus(1);
        assert_eq!(layout.focus(), Some("a"), "the cycle wraps forward");
        layout.cycle_focus(-1);
        assert_eq!(layout.focus(), Some("c"), "and backward");
        layout.cycle_focus(isize::MIN);
        assert_eq!(layout.focus(), Some("a"), "an extreme step stays in bounds");
        layout.cycle_focus(4);
        assert_eq!(layout.focus(), Some("b"));
        layout.zoom("b").unwrap();
        layout.cycle_focus(1);
        assert!(!layout.is_zoomed(), "cycling reaches every pane");
        assert_eq!(layout.focus(), Some("c"));
        let mut single = Layout::single("t7");
        assert!(!single.cycle_focus(1));
    }
    #[test]
    fn splitting_adds_a_pane_that_takes_focus() {
        let mut layout = Layout::single("a");
        assert_eq!(layout.split("a", Direction::Right, "b").unwrap().key(), "1");
        assert_eq!(layout.panes(), vec!["a", "b"]);
        assert_eq!(layout.focus(), Some("b"));
        assert_eq!(layout.split("b", Direction::Down, "c").unwrap().key(), "11");
        assert_eq!(layout.panes(), vec!["a", "b", "c"]);
        assert_eq!(layout.focus(), Some("c"));
        assert_eq!(
            layout.split("a", Direction::Right, "a").unwrap_err(),
            LayoutError::DuplicateTerminal("a".into())
        );
        assert_eq!(
            layout.split("missing", Direction::Right, "d"),
            Err(LayoutError::UnknownTerminal("missing".into()))
        );
        assert_eq!(
            Layout::empty().split("", Direction::Right, "a"),
            Err(LayoutError::UnknownTerminal(String::new()))
        );
    }

    #[test]
    fn a_new_pane_is_seen_even_if_another_pane_was_zoomed() {
        let mut layout = layout();
        layout.zoom("a").unwrap();
        layout.split("a", Direction::Right, "d").unwrap();
        assert!(!layout.is_zoomed());
        assert!(layout.is_visible("d"));
        assert_eq!(layout.focus(), Some("d"));
    }

    #[test]
    fn removing_a_pane_lets_its_sibling_take_over_area_and_focus() {
        let mut layout = layout();
        layout.remove("b").unwrap();
        assert_eq!(layout.panes(), vec!["a", "c"]);
        assert_eq!(
            layout.focus(),
            Some("c"),
            "the sibling pane takes the focus"
        );
        assert_eq!(layout.fingerprint().as_str(), r#"right("a","c")"#);
        assert_eq!(layout.remove("c").unwrap(), ());
        assert_eq!(layout.focus(), Some("a"));
        layout.remove("a").unwrap();
        assert!(layout.is_empty());
        assert_eq!(layout.focus(), None);
        assert_eq!(
            layout.remove("a"),
            Err(LayoutError::UnknownTerminal("a".into()))
        );
    }

    #[test]
    fn removing_a_pane_without_focus_leaves_focus_alone() {
        let mut layout = layout();
        layout.remove("a").unwrap();
        assert_eq!(layout.focus(), Some("b"), "focus was on b and stays there");
        layout.remove("c").unwrap();
        assert_eq!(layout.panes(), vec!["b"]);
    }

    #[test]
    fn removing_a_zoomed_pane_ends_the_zoom() {
        let mut layout = layout();
        layout.zoom("c").unwrap();
        layout.remove("c").unwrap();
        assert!(!layout.is_zoomed());
        assert_eq!(layout.focus(), Some("b"));
    }

    #[test]
    fn retaining_panes_removes_the_rest_and_reports_a_change() {
        let mut layout = layout();
        assert!(!layout.retain(|_| true), "nothing was removed");
        assert!(layout.retain(|pane| pane != "b"));
        assert_eq!(layout.panes(), vec!["a", "c"]);
        assert!(layout.retain(|_| false));
        assert!(layout.is_empty());
        assert_eq!(layout.focus(), None);
    }

    #[test]
    fn normalize_repairs_focus_and_zoom_that_no_longer_apply() {
        let mut layout = layout();
        assert!(!layout.normalize());
        layout.focused = Some("gone".into());
        layout.zoomed = Some("gone".into());
        assert!(layout.normalize());
        assert_eq!(layout.focus(), Some("a"));
        assert!(!layout.is_zoomed());

        let mut empty = Layout::empty();
        empty.focused = Some("a".into());
        empty.zoomed = Some("a".into());
        assert!(empty.normalize());
        assert!(empty.focused.is_none() && empty.zoomed.is_none());
        assert!(!empty.normalize());
    }

    #[test]
    fn geometry_matches_the_tree_unless_zoomed() {
        let layout = layout();
        let area = Rect::new(0.0, 0.0, 400.0, 200.0);
        let (panes, splits) = layout.geometry(area);
        assert_eq!(panes.len(), 3);
        assert_eq!(splits.len(), 2);
        assert_eq!(splits[0].id, "root");
        assert_eq!(splits[1].id, "1");
        assert_eq!(
            layout.project(area, area).unwrap().splits[1].divider_position(),
            120.0
        );
    }

    #[test]
    fn a_pointer_finds_a_divider_and_drags_it() {
        let layout = layout();
        let area = Rect::new(0.0, 0.0, 400.0, 200.0);
        let viewport = Rect::new(0.0, 0.0, 800.0, 400.0);
        let projected = layout.project(area, viewport).unwrap();

        // The outer divider projects to x = 400 and spans the full height.
        assert_eq!(
            layout.divider_at(&projected.splits, 403.0, 200.0),
            Some(TreePath::new())
        );
        assert_eq!(
            layout.divider_at(&projected.splits, 397.0, 200.0),
            Some(TreePath::new())
        );
        assert_eq!(
            layout.divider_at(&projected.splits, 405.0, 200.0),
            None,
            "outside the 8 DIP band"
        );
        // The inner divider projects to y = 240 and spans x in [400, 800].
        assert_eq!(
            layout
                .divider_at(&projected.splits, 600.0, 243.0)
                .unwrap()
                .key(),
            "1"
        );
        assert_eq!(
            layout.divider_at(&projected.splits, 200.0, 243.0),
            None,
            "the inner divider does not reach the left pane"
        );
        assert!(
            layout
                .divider_at(&projected.splits, f64::NAN, 0.0)
                .is_none()
        );

        // A pointer in source coordinates gives the ratio that puts a divider under it.
        let root = TreePath::new();
        assert_eq!(layout.ratio_at(&root, area, 120.0, 0.0), Ok(0.3));
        let mut dragged = layout.clone();
        dragged.drag_divider(&root, area, 120.0, 50.0).unwrap();
        assert_eq!(dragged.ratio_at(&root, area, 120.0, 50.0), Ok(0.3));
        assert_eq!(
            dragged.fingerprint(),
            layout.fingerprint(),
            "dragging a divider does not change the structure"
        );
        assert_eq!(dragged.set_ratio(&root, 5.0).unwrap(), ());
        assert_eq!(
            dragged.ratio_at(&root, area, 360.0, 50.0),
            Ok(crate::geometry::MAX_RATIO)
        );
        assert_eq!(
            dragged.set_ratio(&root, f64::NAN),
            Ok(()),
            "a ratio that is not a number restarts from the middle"
        );
        assert_eq!(
            dragged.ratio_at(&root, area, 200.0, 50.0),
            Ok(crate::geometry::DEFAULT_RATIO)
        );
        assert_eq!(
            layout.ratio_at(&root, area, 200.0, 50.0),
            Ok(0.5),
            "the original layout was not changed"
        );
    }

    #[test]
    fn dragging_reports_a_divider_that_does_not_exist() {
        let layout = layout();
        let area = Rect::from_size(100.0, 100.0);
        assert_eq!(
            layout.ratio_at(&TreePath::parse("111").unwrap(), area, 1.0, 1.0),
            Err(LayoutError::MissingNode("111".into()))
        );
        assert_eq!(
            Layout::empty().ratio_at(&TreePath::new(), area, 1.0, 1.0),
            Err(LayoutError::MissingNode(String::new()))
        );
        assert_eq!(
            layout.divider_at(&layout.project(area, area).unwrap().splits, 1.0, 1.0),
            None
        );
    }

    #[test]
    fn resizing_moves_the_divider_on_the_requested_edge() {
        let mut layout = layout();
        assert_eq!(layout.resize("c", Direction::Left, 0.25).unwrap().key(), "");
        let (panes, _) = layout.geometry(Rect::from_size(100.0, 100.0));
        assert_eq!(panes[0].rect.width, 25.0);
        assert_eq!(layout.resize("c", Direction::Up, 0.5).unwrap().key(), "1");
        assert_eq!(
            layout.resize("a", Direction::Down, 0.5),
            Err(LayoutError::NoSplitOnAxis("a".into(), "down"))
        );
        // A ratio outside the drag range is brought to its edge, never refused: a
        // pointer can always go a little too far.
        assert_eq!(layout.resize("a", Direction::Right, 0.0).unwrap().key(), "");
        assert_eq!(
            layout.ratio_at(&TreePath::new(), Rect::from_size(100.0, 100.0), 1.0, 50.0),
            Ok(crate::geometry::MIN_RATIO)
        );
        assert_eq!(
            Layout::empty().resize("a", Direction::Right, 0.5),
            Err(LayoutError::UnknownTerminal("a".into()))
        );
    }

    #[test]
    fn swap_neighbor_swaps_focused_pane_and_clears_zoom() {
        let mut layout = layout();
        layout.zoom("a").unwrap();
        assert!(layout.is_zoomed());
        assert!(layout.swap_neighbor(Direction::Right));
        assert!(!layout.is_zoomed());
        assert_eq!(layout.focus(), Some("a"));
        assert_eq!(layout.panes(), vec!["b", "a", "c"]);
        assert!(!layout.swap_neighbor(Direction::Right));
    }
}
