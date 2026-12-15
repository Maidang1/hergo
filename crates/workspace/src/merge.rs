//! Combining two edits of the workspace document that were made at once.
//!
//! Two windows, or two devices, read the same version of [`STATE_DOC`]. Each
//! changes its copy. The first to write wins; the second's write is refused
//! with `conflict`. It then reads what was stored and has three documents:
//!
//! * the **base**: the version both started from,
//! * **ours**: the base with this side's edits,
//! * **theirs**: the base with the stored edits.
//!
//! [`merge`] combines them into one document to write over theirs. The rule
//! throughout: an edit made on one side is kept; when both sides changed the
//! same thing differently, the stored copy wins and the disagreement is
//! reported, so the app can tell the user what it chose.
//!
//! ```
//! use herdr_workspace::doc::{merge, Space, WorkspaceDoc};
//!
//! let mut base = WorkspaceDoc::new();
//! base.push_space(Space::single("a", "Before", "t1")).unwrap();
//! let mut ours = base.clone();
//! ours.space_mut("a").unwrap().name = "Renamed here".into();
//! let mut theirs = base.clone();
//! theirs.push_space(Space::single("b", "Added there", "t2")).unwrap();
//!
//! let (merged, report) = merge(&base, &ours, &theirs);
//! assert!(report.is_clean());
//! assert_eq!(merged.space("a").unwrap().name, "Renamed here");
//! assert!(merged.space("b").is_some());
//! ```

use crate::doc::{Space, Tab, WorkspaceDoc};
use crate::geometry::{DEFAULT_RATIO, Direction};
use crate::layout::Layout;
use crate::tree::{SplitNode, TreePath};

/// What a merge could not decide, and resolved in favour of the stored copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeConflict {
    /// Both sides changed one field of a space differently.
    SpaceField { id: String, field: &'static str },
    /// One side deleted a space whose fields the other side changed.
    EditedAfterDelete { id: String },
    /// Both sides rearranged the panes of a space differently. The stored
    /// arrangement is kept, and every pane only this side had is put back.
    Layout { id: String },
    /// Both sides dragged the same divider to different positions.
    Ratio { id: String, path: String },
    /// Both sides chose a different active space.
    ActiveSpace,
}

impl MergeConflict {
    /// A sentence explaining the choice, as shown to the user.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::SpaceField { id, field } => {
                format!("Both sides changed the {field} of space {id}; the stored one was kept.")
            }
            Self::EditedAfterDelete { id } => format!(
                "Space {id} was deleted on one side and changed on the other; the changed space was kept."
            ),
            Self::Layout { id } => format!(
                "Both sides rearranged the panes of space {id}; the stored arrangement was kept, with this side's added panes put back."
            ),
            Self::Ratio { id, path } => format!(
                "Both sides moved the same divider (at {path}) of space {id}; the stored position was kept."
            ),
            Self::ActiveSpace => {
                "Both sides chose a different active space; the stored choice was kept.".to_owned()
            }
        }
    }
}

/// The disagreements a merge resolved, in the order they were found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub conflicts: Vec<MergeConflict>,
}

impl MergeReport {
    /// Whether both sides never disagreed.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Combines this side's document with the stored one.
///
/// `base` is the version both started from, `ours` this side's edits, and
/// `theirs` the document as it is stored now. The result has the schema this
/// build writes and is normalized. Nothing from either side is dropped unless
/// the other side deleted it untouched.
#[must_use]
pub fn merge(
    base: &WorkspaceDoc,
    ours: &WorkspaceDoc,
    theirs: &WorkspaceDoc,
) -> (WorkspaceDoc, MergeReport) {
    let mut merged = WorkspaceDoc::new();
    let mut report = MergeReport::default();

    // Spaces come in the base's order, then the ones this side added, then
    // the ones the stored document added.
    let mut order: Vec<&str> = Vec::new();
    for doc in [base, ours, theirs] {
        for space in &doc.spaces {
            if !order.contains(&space.id.as_str()) {
                order.push(space.id.as_str());
            }
        }
    }

    for id in order {
        let merged_space = match (base.space(id), ours.space(id), theirs.space(id)) {
            // The same on both sides: nothing to choose.
            (_, Some(space), Some(other)) if space == other => Some(space.clone()),
            // Deleted on one side and untouched on the other: deleted.
            (Some(before), Some(space), None) if before == space => None,
            (Some(before), None, Some(space)) if before == space => None,
            // Deleted on one side and changed on the other: the changed space survives.
            (Some(_), Some(space), None) => {
                report
                    .conflicts
                    .push(MergeConflict::EditedAfterDelete { id: id.to_owned() });
                Some(space.clone())
            }
            (Some(_), None, Some(space)) => {
                report
                    .conflicts
                    .push(MergeConflict::EditedAfterDelete { id: id.to_owned() });
                Some(space.clone())
            }
            // Changed on one side and untouched on the other: the changed one.
            (Some(before), Some(space), Some(other)) if before == other => Some(space.clone()),
            (Some(before), Some(space), Some(other)) if before == space => Some(other.clone()),
            // Changed on both sides: field by field.
            (_, Some(space), Some(other)) => {
                Some(merge_space(base.space(id), space, other, &mut report))
            }
            // Added on one side only.
            (None, Some(space), None) | (None, None, Some(space)) => Some(space.clone()),
            (_, None, None) => None,
        };
        if let Some(space) = merged_space {
            merged.spaces.push(space);
        }
    }

    let (active, conflicted) = field(
        Some(&base.active_space),
        &ours.active_space,
        &theirs.active_space,
    );
    merged.active_space = active;
    if conflicted {
        report.conflicts.push(MergeConflict::ActiveSpace);
    }
    merged.normalize();
    (merged, report)
}

/// Resolves one field that both sides may have changed.
///
/// Returns the value to keep and whether the two sides disagreed. When they
/// do, the stored value is kept.
fn field<T: PartialEq + Clone>(base: Option<&T>, ours: &T, theirs: &T) -> (T, bool) {
    if ours == theirs {
        return (ours.clone(), false);
    }
    match base {
        Some(base) if base == theirs => (ours.clone(), false),
        Some(base) if base == ours => (theirs.clone(), false),
        _ => (theirs.clone(), true),
    }
}

/// Combines two changed copies of one space. The id is the same by
/// construction.
fn merge_space(
    base: Option<&Space>,
    ours: &Space,
    theirs: &Space,
    report: &mut MergeReport,
) -> Space {
    let mut merged = theirs.clone();

    let (name, conflicted) = field(base.map(|space| &space.name), &ours.name, &theirs.name);
    merged.name = name;
    if conflicted {
        report.conflicts.push(MergeConflict::SpaceField {
            id: ours.id.clone(),
            field: "name",
        });
    }

    let (custom_name, conflicted) = field(
        base.map(|space| &space.custom_name),
        &ours.custom_name,
        &theirs.custom_name,
    );
    merged.custom_name = custom_name;
    if conflicted {
        report.conflicts.push(MergeConflict::SpaceField {
            id: ours.id.clone(),
            field: "custom_name",
        });
    }

    let (machine, conflicted) = field(
        base.map(|space| &space.machine),
        &ours.machine,
        &theirs.machine,
    );
    merged.machine = machine;
    if conflicted {
        report.conflicts.push(MergeConflict::SpaceField {
            id: ours.id.clone(),
            field: "machine",
        });
    }

    let (worktree, conflicted) = field(
        base.map(|space| &space.worktree),
        &ours.worktree,
        &theirs.worktree,
    );
    merged.worktree = worktree;
    if conflicted {
        report.conflicts.push(MergeConflict::SpaceField {
            id: ours.id.clone(),
            field: "worktree",
        });
    }

    let mut conflicts = Vec::new();
    merged.layout = merge_layout(
        &ours.id,
        base.map(|space| &space.layout),
        &ours.layout,
        &theirs.layout,
        &mut conflicts,
    );
    merged.tabs = merge_tabs(
        &ours.id,
        base.map(|space| space.tabs.as_slice()).unwrap_or(&[]),
        &ours.tabs,
        &theirs.tabs,
        &mut conflicts,
    );
    let (active_tab, _) = field(
        base.map(|space| &space.active_tab),
        &ours.active_tab,
        &theirs.active_tab,
    );
    merged.active_tab = active_tab;
    report.conflicts.extend(conflicts);
    merged
}

fn merge_tabs(
    space_id: &str,
    base: &[Tab],
    ours: &[Tab],
    theirs: &[Tab],
    conflicts: &mut Vec<MergeConflict>,
) -> Vec<Tab> {
    if ours == theirs || base == ours {
        return theirs.to_vec();
    }
    if base == theirs {
        return ours.to_vec();
    }
    let mut result = theirs.to_vec();
    for otab in ours {
        if let Some(pos) = result.iter().position(|t| t.id == otab.id) {
            let btab = base.iter().find(|t| t.id == otab.id);
            result[pos].layout = merge_layout(
                space_id,
                btab.map(|t| &t.layout),
                &otab.layout,
                &result[pos].layout,
                conflicts,
            );
            let (name, _) = field(btab.map(|t| &t.name), &otab.name, &result[pos].name);
            result[pos].name = name;
        } else if !base.iter().any(|t| t.id == otab.id)
            && !result
                .iter()
                .any(|t| otab.layout.panes().iter().any(|p| t.layout.contains(p)))
        {
            result.push(otab.clone());
        }
    }
    result
}

/// Combines two changed layouts of one space.
///
/// The arrangement of panes is compared first, by structure only. If one side
/// rearranged panes, that arrangement is kept. If both did, the stored one is
/// kept and the panes only this side had are added back. Each divider's
/// position is then resolved on its own, wherever both sides still show the
/// same panes on both sides of it.
fn merge_layout(
    space: &str,
    base: Option<&Layout>,
    ours: &Layout,
    theirs: &Layout,
    conflicts: &mut Vec<MergeConflict>,
) -> Layout {
    let empty = Layout::empty();
    let base = base.unwrap_or(&empty);
    let (base_shape, ours_shape, theirs_shape) =
        (base.fingerprint(), ours.fingerprint(), theirs.fingerprint());

    let mut tree = if ours_shape == theirs_shape {
        // The same arrangement on both sides.
        ours.root.clone()
    } else if base_shape == ours_shape {
        // Only the stored side rearranged panes.
        theirs.root.clone()
    } else if base_shape == theirs_shape {
        // Only this side rearranged panes.
        ours.root.clone()
    } else {
        // Both sides rearranged panes, differently.
        let mut tree = theirs.root.clone();
        for terminal in ours.panes() {
            if !theirs.contains(terminal) {
                attach(&mut tree, terminal);
            }
        }
        conflicts.push(MergeConflict::Layout {
            id: space.to_owned(),
        });
        tree
    };

    if let Some(root) = tree.as_mut() {
        let snapshot_root = root.clone();
        for path in snapshot_root.split_paths() {
            let Some(crate::tree::SplitNode::Split {
                direction: merged_dir,
                first: merged_first,
                second: merged_second,
                ..
            }) = snapshot_root.resolve(&path)
            else {
                continue;
            };
            let first_panes = merged_first.panes();
            let second_panes = merged_second.panes();
            let ratio = |layout: &Layout| {
                aligned_ratio(layout, &path, *merged_dir, &first_panes, &second_panes)
            };
            let (ratio, conflicted) = ratios(ratio(base), ratio(ours), ratio(theirs));
            if conflicted {
                conflicts.push(MergeConflict::Ratio {
                    id: space.to_owned(),
                    path: path.key(),
                });
            }
            // The path was just listed from this tree, so it exists.
            let _ = root.set_ratio(&path, ratio);
        }
    }
    let mut merged = Layout {
        root: tree,
        focused: None,
        zoomed: None,
    };
    let (focused, _) = field(Some(&base.focused), &ours.focused, &theirs.focused);
    let (zoomed, _) = field(Some(&base.zoomed), &ours.zoomed, &theirs.zoomed);
    merged.focused = focused;
    merged.zoomed = zoomed;
    // Focus and zoom that name a pane the arrangement no longer has fall
    // back to a pane that is there.
    merged.normalize();
    merged
}

/// Puts a pane back into an arrangement, to the right of the last pane.
fn attach(tree: &mut Option<SplitNode>, terminal: &str) {
    match tree {
        None => *tree = Some(SplitNode::pane(terminal)),
        Some(root) => {
            let Some(last) = root.panes().last().map(|pane| (*pane).to_owned()) else {
                return;
            };
            // The last pane exists and the terminal is not in the tree yet,
            // so this cannot fail; a failure would leave the tree unchanged.
            let _ = root.split_pane(&last, Direction::Right, terminal, DEFAULT_RATIO);
        }
    }
}

/// A layout's ratio at `path`, when it has a split there in the same direction
/// dividing compatible sides (so adding/removing a pane inside one child keeps
/// the outer divider's identity).
fn aligned_ratio(
    layout: &Layout,
    path: &TreePath,
    merged_dir: crate::geometry::SplitDirection,
    merged_first: &[&str],
    merged_second: &[&str],
) -> Option<f64> {
    let crate::tree::SplitNode::Split {
        direction,
        ratio,
        first,
        second,
    } = layout.root.as_ref()?.resolve(path)?
    else {
        return None;
    };
    if *direction != merged_dir {
        return None;
    }
    let first_panes = first.panes();
    let second_panes = second.panes();
    let first_matches = first_panes.iter().any(|p| merged_first.contains(p))
        && !first_panes.iter().any(|p| merged_second.contains(p));
    let second_matches = second_panes.iter().any(|p| merged_second.contains(p))
        && !second_panes.iter().any(|p| merged_first.contains(p));
    (first_matches && second_matches).then_some(*ratio)
}

/// Resolves the position of one divider.
///
/// Both sides must have a comparable position for either to count. A side
/// whose arrangement differs below the divider says nothing about it.
fn ratios(base: Option<f64>, ours: Option<f64>, theirs: Option<f64>) -> (f64, bool) {
    match (base, ours, theirs) {
        // Both moved it to the same place, or only this side moved it.
        (Some(before), Some(ours), Some(theirs)) if ours == theirs || theirs == before => {
            (ours, false)
        }
        // Only the stored side moved it.
        (Some(before), Some(ours), Some(theirs)) if ours == before => (theirs, false),
        // Both moved it, differently.
        (Some(_), Some(_), Some(theirs)) => (theirs, true),
        // A split neither base knew: both chose a position.
        (None, Some(ours), Some(theirs)) if ours == theirs => (ours, false),
        (None, Some(_), Some(theirs)) => (theirs, true),
        // Only one side has the split.
        (_, Some(ours), None) => (ours, false),
        (_, None, Some(theirs)) => (theirs, false),
        _ => (DEFAULT_RATIO, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A space showing `panes` side by side.
    fn space(id: &str, name: &str, panes: &[&str]) -> Space {
        let mut layout = Layout::empty();
        let mut remaining = panes.iter();
        if let Some(first) = remaining.next() {
            layout = Layout::single(*first);
            for pane in remaining {
                let last = layout
                    .panes()
                    .last()
                    .copied()
                    .unwrap_or_default()
                    .to_owned();
                layout.split(&last, Direction::Right, *pane).unwrap();
            }
        }
        Space::new(id, name).with_layout(layout)
    }

    fn doc(spaces: Vec<Space>) -> WorkspaceDoc {
        let mut doc = WorkspaceDoc::new();
        for space in spaces {
            doc.push_space(space).unwrap();
        }
        doc
    }

    fn ratio(doc: &WorkspaceDoc, id: &str) -> f64 {
        doc.space(id)
            .unwrap()
            .layout
            .root
            .as_ref()
            .unwrap()
            .split_at(&[])
            .unwrap()
            .1
    }

    fn ids(doc: &WorkspaceDoc) -> Vec<&str> {
        doc.spaces().iter().map(|space| space.id.as_str()).collect()
    }

    fn base() -> WorkspaceDoc {
        doc(vec![
            space("api", "API", &["t1"]),
            space("web", "Web", &["t2", "t3"]),
        ])
    }

    fn drag(doc: &mut WorkspaceDoc, id: &str, ratio: f64) {
        doc.space_mut(id)
            .unwrap()
            .layout
            .set_ratio(&TreePath::new(), ratio)
            .unwrap();
    }

    #[test]
    fn the_helper_builds_the_fixture_the_tests_describe() {
        let base = base();
        assert_eq!(ids(&base), vec!["api", "web"]);
        assert_eq!(
            base.space("web").unwrap().layout.fingerprint().as_str(),
            r#"right("t2","t3")"#
        );
        assert_eq!(ratio(&base, "web"), DEFAULT_RATIO);
        assert_eq!(base.active_space.as_deref(), Some("api"));
    }

    #[test]
    fn edits_to_different_things_all_survive() {
        let base = base();
        let mut ours = base.clone();
        ours.space_mut("api").unwrap().name = "API v2".into();
        ours.push_space(space("scratch", "Scratch", &[])).unwrap();
        let mut theirs = base.clone();
        theirs.push_space(space("extra", "Extra", &["t9"])).unwrap();
        theirs.active_space = Some("web".into());

        let (merged, report) = merge(&base, &ours, &theirs);
        assert!(report.is_clean(), "{:?}", report.conflicts);
        assert_eq!(merged.space("api").unwrap().name, "API v2");
        assert_eq!(merged.space("extra").unwrap().layout.panes(), vec!["t9"]);
        assert_eq!(merged.space("scratch").unwrap().name, "Scratch");
        assert_eq!(merged.active_space.as_deref(), Some("web"));
        assert_eq!(
            ids(&merged),
            vec!["api", "web", "scratch", "extra"],
            "base order, then this side's additions, then the stored side's"
        );
        assert_eq!(merged.schema, crate::doc::SCHEMA);
        assert_eq!(merged.validate(), Ok(()));
    }

    #[test]
    fn the_side_that_changed_something_decides_it() {
        let base = base();
        let mut ours = base.clone();
        ours.space_mut("api").unwrap().name = "Renamed here".into();
        let (merged, report) = merge(&base, &ours, &base);
        assert!(report.is_clean());
        assert_eq!(merged, ours, "the stored document did not change");

        let mut theirs = base.clone();
        theirs.space_mut("api").unwrap().name = "Renamed there".into();
        let (merged, report) = merge(&base, &base, &theirs);
        assert!(report.is_clean());
        assert_eq!(merged, theirs, "this document did not change");
    }

    #[test]
    fn the_same_edit_on_both_sides_is_made_once() {
        let base = base();
        let mut ours = base.clone();
        ours.push_space(space("scratch", "Scratch", &[])).unwrap();
        let theirs = ours.clone();
        let (merged, report) = merge(&base, &ours, &theirs);
        assert!(report.is_clean());
        assert_eq!(merged, ours);
    }

    #[test]
    fn a_space_deleted_on_one_side_and_untouched_on_the_other_stays_deleted() {
        let base = base();
        let mut ours = base.clone();
        ours.remove_space("api");
        let (merged, report) = merge(&base, &ours, &base);
        assert!(report.is_clean());
        assert_eq!(ids(&merged), vec!["web"]);

        let mut theirs = base.clone();
        theirs.remove_space("web");
        let (merged, report) = merge(&base, &base, &theirs);
        assert!(report.is_clean());
        assert_eq!(ids(&merged), vec!["api"]);

        let mut both = ours.clone();
        both.remove_space("web");
        assert!(merge(&base, &ours, &both).0.spaces().is_empty());
        assert!(merge(&base, &both, &both.clone()).0.spaces().is_empty());
    }

    #[test]
    fn a_space_deleted_on_one_side_and_changed_on_the_other_is_kept() {
        let base = base();
        let mut ours = base.clone();
        ours.remove_space("api");
        let mut theirs = base.clone();
        theirs.space_mut("api").unwrap().name = "API v2".into();
        let (merged, report) = merge(&base, &ours, &theirs);
        assert_eq!(
            report.conflicts,
            vec![MergeConflict::EditedAfterDelete { id: "api".into() }]
        );
        assert_eq!(merged.space("api").unwrap().name, "API v2");

        // And the other way round.
        let (merged, report) = merge(&base, &theirs, &ours);
        assert_eq!(
            report.conflicts,
            vec![MergeConflict::EditedAfterDelete { id: "api".into() }]
        );
        assert_eq!(merged.space("api").unwrap().name, "API v2");
        assert!(
            report.conflicts[0]
                .describe()
                .contains("deleted on one side"),
            "{}",
            report.conflicts[0].describe()
        );
    }

    #[test]
    fn the_stored_copy_wins_when_both_sides_change_the_same_field_differently() {
        let base = base();
        let mut ours = base.clone();
        let api = ours.space_mut("api").unwrap();
        api.name = "Renamed here".into();
        api.machine = Some("laptop".into());
        let mut theirs = base.clone();
        theirs.space_mut("api").unwrap().name = "Renamed there".into();

        let (merged, report) = merge(&base, &ours, &theirs);
        assert_eq!(
            report.conflicts,
            vec![MergeConflict::SpaceField {
                id: "api".into(),
                field: "name"
            }]
        );
        assert_eq!(merged.space("api").unwrap().name, "Renamed there");
        assert_eq!(
            merged.space("api").unwrap().machine.as_deref(),
            Some("laptop"),
            "a field only one side changed follows that side"
        );
        assert!(!report.is_clean());
    }

    #[test]
    fn panes_added_on_one_side_arrive_in_the_merged_arrangement() {
        let base = base();
        let mut ours = base.clone();
        ours.space_mut("web")
            .unwrap()
            .layout
            .split("t3", Direction::Right, "t4")
            .unwrap();
        let (merged, report) = merge(&base, &ours, &base);
        assert!(report.is_clean());
        assert_eq!(
            merged.space("web").unwrap().layout.panes(),
            vec!["t2", "t3", "t4"]
        );

        let mut theirs = base.clone();
        theirs
            .space_mut("web")
            .unwrap()
            .layout
            .split("t2", Direction::Down, "t5")
            .unwrap();
        let (merged, report) = merge(&base, &base, &theirs);
        assert!(report.is_clean());
        assert_eq!(
            merged, theirs,
            "the stored side's new pane is not dropped because this side stood still"
        );
    }

    #[test]
    fn when_both_sides_rearrange_differently_nothing_added_is_lost() {
        let base = base();
        let mut ours = base.clone();
        ours.space_mut("web")
            .unwrap()
            .layout
            .split("t3", Direction::Right, "t4")
            .unwrap();
        let mut theirs = base.clone();
        theirs
            .space_mut("web")
            .unwrap()
            .layout
            .split("t2", Direction::Down, "t5")
            .unwrap();

        let (merged, report) = merge(&base, &ours, &theirs);
        assert_eq!(
            report.conflicts,
            vec![MergeConflict::Layout { id: "web".into() }]
        );
        let web = &merged.space("web").unwrap().layout;
        assert_eq!(
            web.panes(),
            vec!["t2", "t5", "t3", "t4"],
            "the stored arrangement, then this side's added pane"
        );
        assert_eq!(web.validate(), Ok(()));
        assert_eq!(merged.validate(), Ok(()));
        assert!(report.conflicts[0].describe().contains("rearranged"));
    }

    #[test]
    fn a_drag_on_one_side_and_a_new_pane_on_the_other_both_survive() {
        let base = base();
        let mut ours = base.clone();
        drag(&mut ours, "web", 0.3);
        let mut theirs = base.clone();
        theirs
            .space_mut("web")
            .unwrap()
            .layout
            .split("t3", Direction::Right, "t4")
            .unwrap();

        let (merged, report) = merge(&base, &ours, &theirs);
        assert!(report.is_clean(), "{:?}", report.conflicts);
        let web = &merged.space("web").unwrap().layout;
        assert_eq!(web.panes(), vec!["t2", "t3", "t4"]);
        assert_eq!(
            ratio(&merged, "web"),
            0.3,
            "the divider keeps the position this side dragged it to"
        );

        // The same two edits, seen from the other side.
        let (merged, report) = merge(&base, &theirs, &ours);
        assert!(report.is_clean(), "{:?}", report.conflicts);
        assert_eq!(
            merged.space("web").unwrap().layout.panes(),
            vec!["t2", "t3", "t4"]
        );
        assert_eq!(ratio(&merged, "web"), 0.3);
    }

    #[test]
    fn a_divider_moved_on_one_side_keeps_its_new_position() {
        let base = base();
        let mut ours = base.clone();
        drag(&mut ours, "web", 0.3);
        let (merged, report) = merge(&base, &ours, &base);
        assert!(report.is_clean());
        assert_eq!(ratio(&merged, "web"), 0.3);

        let mut theirs = base.clone();
        drag(&mut theirs, "web", 0.7);
        let (merged, report) = merge(&base, &base, &theirs);
        assert!(report.is_clean());
        assert_eq!(ratio(&merged, "web"), 0.7);
    }

    #[test]
    fn a_divider_moved_differently_on_both_sides_takes_the_stored_position() {
        let base = base();
        let mut ours = base.clone();
        drag(&mut ours, "web", 0.3);
        let mut theirs = base.clone();
        drag(&mut theirs, "web", 0.7);

        let (merged, report) = merge(&base, &ours, &theirs);
        assert_eq!(
            report.conflicts,
            vec![MergeConflict::Ratio {
                id: "web".into(),
                path: String::new()
            }]
        );
        assert_eq!(ratio(&merged, "web"), 0.7);
        assert!(report.conflicts[0].describe().contains("divider"));

        let mut same = base.clone();
        drag(&mut same, "web", 0.3);
        let (merged, report) = merge(&base, &ours, &same);
        assert!(report.is_clean(), "both sides chose the same position");
        assert_eq!(ratio(&merged, "web"), 0.3);
    }

    #[test]
    fn inner_dividers_are_resolved_one_by_one() {
        let base = doc(vec![space("web", "Web", &["t1", "t2", "t3"])]);
        let outer = TreePath::new();
        let inner = TreePath::parse("1").unwrap();
        let mut ours = base.clone();
        ours.space_mut("web")
            .unwrap()
            .layout
            .set_ratio(&inner, 0.2)
            .unwrap();
        let mut theirs = base.clone();
        theirs
            .space_mut("web")
            .unwrap()
            .layout
            .set_ratio(&outer, 0.8)
            .unwrap();
        let mut clash = base.clone();
        clash
            .space_mut("web")
            .unwrap()
            .layout
            .set_ratio(&inner, 0.9)
            .unwrap();

        let (merged, report) = merge(&base, &ours, &theirs);
        assert!(report.is_clean(), "{:?}", report.conflicts);
        let web = &merged.space("web").unwrap().layout;
        assert_eq!(
            web.root.as_ref().unwrap().split_at(&[]).unwrap().1,
            0.8,
            "the stored side moved the outer divider"
        );
        assert_eq!(
            web.root.as_ref().unwrap().split_at(&[true]).unwrap().1,
            0.2,
            "this side moved the inner one"
        );

        let (merged, report) = merge(&base, &ours, &clash);
        assert_eq!(
            report.conflicts,
            vec![MergeConflict::Ratio {
                id: "web".into(),
                path: "1".into()
            }]
        );
        assert_eq!(
            ratio(&merged, "web"),
            DEFAULT_RATIO,
            "a divider neither side touched stays put"
        );
        assert_eq!(
            merged
                .space("web")
                .unwrap()
                .layout
                .root
                .as_ref()
                .unwrap()
                .split_at(&[true])
                .unwrap()
                .1,
            0.9
        );
    }

    #[test]
    fn the_active_space_follows_the_side_that_changed_it() {
        let mut base = base();
        base.active_space = None;
        let mut ours = base.clone();
        ours.active_space = Some("web".into());
        let (merged, report) = merge(&base, &ours, &base);
        assert!(report.is_clean());
        assert_eq!(merged.active_space.as_deref(), Some("web"));

        let mut theirs = base.clone();
        theirs.active_space = Some("api".into());
        let (merged, report) = merge(&base, &ours, &theirs);
        assert_eq!(report.conflicts, vec![MergeConflict::ActiveSpace]);
        assert_eq!(
            merged.active_space.as_deref(),
            Some("api"),
            "the stored choice is kept"
        );
    }

    #[test]
    fn focus_and_zoom_that_no_longer_apply_fall_back_to_a_pane_that_does() {
        let base = base();
        let mut ours = base.clone();
        ours.space_mut("web").unwrap().layout.remove("t3").unwrap();
        let (merged, report) = merge(&base, &ours, &base);
        assert!(report.is_clean());
        assert_eq!(merged.space("web").unwrap().layout.focus(), Some("t2"));
        assert!(!merged.space("web").unwrap().layout.is_zoomed());

        let mut zoomed = base.clone();
        zoomed.space_mut("web").unwrap().layout.zoom("t3").unwrap();
        let (merged, _) = merge(&base, &zoomed, &base);
        assert_eq!(merged, zoomed, "a zoom made on one side is kept");
    }

    #[test]
    fn merging_changes_neither_input() {
        let base = base();
        let mut ours = base.clone();
        ours.space_mut("api").unwrap().name = "Here".into();
        let mut theirs = base.clone();
        theirs.space_mut("api").unwrap().name = "There".into();
        let before = (ours.clone(), theirs.clone());
        let _ = merge(&base, &ours, &theirs);
        assert_eq!((ours, theirs), before);
    }

    #[test]
    fn two_empty_documents_merge_into_an_empty_one() {
        let (merged, report) = merge(
            &WorkspaceDoc::new(),
            &WorkspaceDoc::new(),
            &WorkspaceDoc::new(),
        );
        assert!(report.is_clean());
        assert!(merged.spaces().is_empty());
        assert_eq!(merged.active_space, None);
    }
}
