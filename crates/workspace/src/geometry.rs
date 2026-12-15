//! Axis-aligned geometry shared by the layout tree, the DIP projection and
//! divider hit testing.
//!
//! Rectangles arrive in *source grid units*: server-visible pixels as exported
//! by the core. [`project`] maps them into *viewport DIP* for a window, and
//! [`hit_split`] decides which divider a pointer position is grabbing.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Width of the grab band around a divider, in DIP. A pointer anywhere within
/// `DIVIDER_HIT_WIDTH / 2` of a divider line can drag it.
pub const DIVIDER_HIT_WIDTH: f64 = 8.0;

/// Axis-aligned rectangle in source grid units or projected DIP.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The rectangle covering `width x height` DIP at the origin.
    pub const fn from_size(width: f64, height: f64) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// A rectangle is usable when every edge is finite and it encloses area.
    pub fn is_valid(&self) -> bool {
        let finite = |v: f64| v.is_finite();
        finite(self.x)
            && finite(self.y)
            && finite(self.width)
            && finite(self.height)
            && self.width > 0.0
            && self.height > 0.0
            && finite(self.right())
            && finite(self.bottom())
            && self.right() > self.x
            && self.bottom() > self.y
    }

    /// Whether `inner` is a valid rectangle lying entirely inside `self`.
    pub fn contains(&self, inner: Rect) -> bool {
        inner.is_valid()
            && inner.x >= self.x
            && inner.y >= self.y
            && inner.right() <= self.right()
            && inner.bottom() <= self.bottom()
    }
}

/// The two ways a split divides an area. `Right` places the first child on the
/// left and the second on the right (a vertical divider); `Down` stacks them
/// (a horizontal divider).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDirection {
    Right,
    Down,
}

impl SplitDirection {
    /// Parses the wire spelling (`"right"` / `"down"`).
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "right" => Some(Self::Right),
            "down" => Some(Self::Down),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Down => "down",
        }
    }
}

/// A direction a user can move focus or resize toward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    /// Parses the wire spelling (`"left"`, `"right"`, `"up"`, `"down"`).
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
        }
    }

    pub const ALL: [Direction; 4] = [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }

    /// The axis a split must be on for this direction to move or resize along
    /// it: horizontal movement crosses `Right` splits, vertical movement
    /// crosses `Down` splits.
    pub const fn split_axis(self) -> SplitDirection {
        match self {
            Self::Left | Self::Right => SplitDirection::Right,
            Self::Up | Self::Down => SplitDirection::Down,
        }
    }

    /// Whether this direction points at the *second* child of a split.
    pub const fn points_at_second(self) -> bool {
        matches!(self, Self::Right | Self::Down)
    }
}

/// A server-visible pane rectangle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneRect {
    pub pane_id: String,
    pub rect: Rect,
}

/// A server-visible split rectangle. The divider sits at `ratio` along the
/// split's axis, inside `rect`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitRect {
    pub id: String,
    pub direction: SplitDirection,
    pub ratio: f64,
    pub rect: Rect,
}

impl SplitRect {
    pub fn is_valid(&self) -> bool {
        !self.id.is_empty()
            && self.ratio.is_finite()
            && self.ratio > 0.0
            && self.ratio < 1.0
            && self.rect.is_valid()
    }

    /// The position of the divider line along the split's axis, in the
    /// coordinate space of [`SplitRect::rect`].
    pub fn divider_position(&self) -> f64 {
        match self.direction {
            SplitDirection::Right => self.rect.x + self.rect.width * self.ratio,
            SplitDirection::Down => self.rect.y + self.rect.height * self.ratio,
        }
    }
}

/// The result of projecting a tab's visible geometry into a viewport.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Projection {
    pub panes: Vec<PaneRect>,
    pub splits: Vec<SplitRect>,
}

/// Reasons a layout cannot be represented in a viewport.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GeometryError {
    #[error("invalid layout area or viewport")]
    InvalidAreaOrViewport,
    #[error("rectangle outside layout area")]
    OutsideArea,
    #[error("unrepresentable projected rectangle")]
    UnrepresentableRectangle,
    #[error("missing or duplicate pane ID")]
    InvalidPaneId,
    #[error("invalid or duplicate split")]
    InvalidSplit,
}

/// Cache of source edge to projected edge. Edges are keyed by their bit
/// pattern so that every rectangle sharing a source edge receives the exact
/// same projected edge; widths are then differences of shared edges and
/// neighbouring panes never round apart. `-0.0` and `+0.0` share a key.
#[derive(Default)]
struct EdgeCache(HashMap<u64, f64>);

impl EdgeCache {
    fn project(&mut self, value: f64, start: f64, size: f64, dest: f64, span: f64) -> f64 {
        let key = if value == 0.0 { 0 } else { value.to_bits() };
        if let Some(cached) = self.0.get(&key) {
            return *cached;
        }
        let projected = if value == start {
            dest
        } else if value == start + size {
            dest + span
        } else {
            dest + (value - start) / size * span
        };
        self.0.insert(key, projected);
        projected
    }
}

/// Maps all received visible geometry from `area` into `viewport`.
///
/// Shared edges are transformed exactly once and widths derived from those
/// edges, so adjacent panes stay flush at any scale. Every rectangle must lie
/// inside `area`; zero-sized source or viewport dimensions are rejected so a
/// hidden view can never attach.
pub fn project(
    area: Rect,
    panes: &[PaneRect],
    splits: &[SplitRect],
    viewport: Rect,
) -> Result<Projection, GeometryError> {
    if !area.is_valid() || !viewport.is_valid() {
        return Err(GeometryError::InvalidAreaOrViewport);
    }
    let mut edges_x = EdgeCache::default();
    let mut edges_y = EdgeCache::default();
    let mut project_rect = |r: Rect| -> Result<Rect, GeometryError> {
        if !area.contains(r) {
            return Err(GeometryError::OutsideArea);
        }
        let x1 = edges_x.project(r.x, area.x, area.width, viewport.x, viewport.width);
        let x2 = edges_x.project(r.right(), area.x, area.width, viewport.x, viewport.width);
        let y1 = edges_y.project(r.y, area.y, area.height, viewport.y, viewport.height);
        let y2 = edges_y.project(r.bottom(), area.y, area.height, viewport.y, viewport.height);
        let out = Rect::new(x1, y1, x2 - x1, y2 - y1);
        if !out.is_valid() {
            return Err(GeometryError::UnrepresentableRectangle);
        }
        Ok(out)
    };

    let mut out = Projection {
        panes: Vec::with_capacity(panes.len()),
        splits: Vec::with_capacity(splits.len()),
    };
    let mut seen_panes = std::collections::HashSet::new();
    for pane in panes {
        if pane.pane_id.is_empty() || !seen_panes.insert(pane.pane_id.as_str()) {
            return Err(GeometryError::InvalidPaneId);
        }
        out.panes.push(PaneRect {
            pane_id: pane.pane_id.clone(),
            rect: project_rect(pane.rect)?,
        });
    }
    let mut seen_splits = std::collections::HashSet::new();
    for split in splits {
        if !split.is_valid() || !seen_splits.insert(split.id.as_str()) {
            return Err(GeometryError::InvalidSplit);
        }
        let mut projected = split.clone();
        projected.rect = project_rect(split.rect)?;
        out.splits.push(projected);
    }
    Ok(out)
}

/// Finds the divider nearest to `(x, y)` within half of `hit_width`, or `None`
/// when no divider is close enough. The coordinate perpendicular to the
/// divider must lie on the divider's extent. Ties keep the earliest split in
/// input order so hit testing is stable between frames.
pub fn hit_split(projected: &[SplitRect], x: f64, y: f64, hit_width: f64) -> Option<&SplitRect> {
    if !x.is_finite() || !y.is_finite() || !hit_width.is_finite() || hit_width <= 0.0 {
        return None;
    }
    let reach = hit_width / 2.0;
    let mut best = f64::INFINITY;
    let mut hit = None;
    for split in projected {
        if !split.is_valid() {
            continue;
        }
        let r = split.rect;
        let distance = match split.direction {
            SplitDirection::Right => {
                if y < r.y || y > r.bottom() {
                    continue;
                }
                (x - split.divider_position()).abs()
            }
            SplitDirection::Down => {
                if x < r.x || x > r.right() {
                    continue;
                }
                (y - split.divider_position()).abs()
            }
        };
        if distance <= reach && distance < best {
            best = distance;
            hit = Some(split);
        }
    }
    hit
}

/// [`hit_split`] with the standard [`DIVIDER_HIT_WIDTH`] grab band.
pub fn hit_divider(projected: &[SplitRect], x: f64, y: f64) -> Option<&SplitRect> {
    hit_split(projected, x, y, DIVIDER_HIT_WIDTH)
}

/// The smallest share of an area a split's first child keeps. Herdr's resize
/// rules stop at the same bound, so a pane can never be dragged out of sight.
pub const MIN_RATIO: f64 = 0.1;
/// The largest share of an area a split's first child takes.
pub const MAX_RATIO: f64 = 0.9;
/// The share of an area a newly split pane receives.
pub const DEFAULT_RATIO: f64 = 0.5;

/// Whether a ratio can divide an area: finite and strictly between 0 and 1.
#[must_use]
pub fn is_valid_ratio(ratio: f64) -> bool {
    ratio.is_finite() && ratio > 0.0 && ratio < 1.0
}

/// Brings a ratio into the range a divider can be dragged to. A ratio that is
/// not a number restarts from the middle.
#[must_use]
pub fn clamp_ratio(ratio: f64) -> f64 {
    if !ratio.is_finite() {
        return DEFAULT_RATIO;
    }
    ratio.clamp(MIN_RATIO, MAX_RATIO)
}

/// Where a pointer falls along a split, as the ratio that would put the
/// divider under it. `x` and `y` are in the coordinate space of the split's
/// rectangle, so this works on source geometry and on projected DIP alike.
///
/// The ratio is clamped to the range a divider can be dragged to.
#[must_use]
pub fn ratio_at(split: &SplitRect, x: f64, y: f64) -> Option<f64> {
    if !split.rect.is_valid() || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let ratio = match split.direction {
        SplitDirection::Right => (x - split.rect.x) / split.rect.width,
        SplitDirection::Down => (y - split.rect.y) / split.rect.height,
    };
    Some(clamp_ratio(ratio))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect::new(x, y, width, height)
    }

    fn split(id: &str, direction: SplitDirection, ratio: f64, rect: Rect) -> SplitRect {
        SplitRect {
            id: id.to_owned(),
            direction,
            ratio,
            rect,
        }
    }

    #[test]
    fn valid_rectangles_have_finite_positive_extent() {
        assert!(rect(0.0, 0.0, 10.0, 10.0).is_valid());
        assert!(rect(-5.0, -5.0, 10.0, 10.0).is_valid());
        assert!(!rect(0.0, 0.0, 0.0, 10.0).is_valid(), "zero width");
        assert!(!rect(0.0, 0.0, 10.0, -1.0).is_valid(), "negative height");
        assert!(!rect(f64::NAN, 0.0, 10.0, 10.0).is_valid());
        assert!(!rect(0.0, 0.0, f64::INFINITY, 10.0).is_valid());
        // A finite pair whose sum overflows is not representable.
        assert!(!rect(f64::MAX, 0.0, f64::MAX, 10.0).is_valid());
    }

    #[test]
    fn contains_requires_a_valid_inner_rectangle() {
        let area = rect(10.0, 10.0, 100.0, 50.0);
        assert!(area.contains(rect(10.0, 10.0, 100.0, 50.0)));
        assert!(area.contains(rect(60.0, 10.0, 50.0, 50.0)));
        assert!(
            !area.contains(rect(9.0, 10.0, 100.0, 50.0)),
            "left overflow"
        );
        assert!(
            !area.contains(rect(10.0, 10.0, 100.0, 51.0)),
            "bottom overflow"
        );
        assert!(
            !area.contains(rect(20.0, 20.0, 0.0, 5.0)),
            "degenerate inner"
        );
    }

    #[test]
    fn project_scales_every_edge_by_the_same_factor() {
        let area = rect(0.0, 0.0, 200.0, 100.0);
        let panes = vec![
            PaneRect {
                pane_id: "a".into(),
                rect: rect(0.0, 0.0, 100.0, 100.0),
            },
            PaneRect {
                pane_id: "b".into(),
                rect: rect(100.0, 0.0, 100.0, 100.0),
            },
        ];
        let splits = vec![split(
            "s1",
            SplitDirection::Right,
            0.5,
            rect(0.0, 0.0, 200.0, 100.0),
        )];
        let out = project(area, &panes, &splits, rect(100.0, 50.0, 400.0, 200.0)).unwrap();
        assert_eq!(out.panes[0].rect, rect(100.0, 50.0, 200.0, 200.0));
        assert_eq!(out.panes[1].rect, rect(300.0, 50.0, 200.0, 200.0));
        assert_eq!(out.splits[0].rect, rect(100.0, 50.0, 400.0, 200.0));
        assert_eq!(out.splits[0].ratio, 0.5);
        // Shared edge is transformed once: no seam between neighbours.
        assert_eq!(out.panes[0].rect.right(), out.panes[1].rect.x);
    }

    #[test]
    fn project_pins_outer_edges_exactly_even_with_lossy_source_geometry() {
        // A source edge that is the area edge must land exactly on the viewport
        // edge rather than being recomputed through floating point scaling.
        let area = rect(3.0, 7.0, 333.0, 111.0);
        let panes = vec![
            PaneRect {
                pane_id: "top".into(),
                rect: rect(3.0, 7.0, 333.0, 55.0),
            },
            PaneRect {
                pane_id: "bottom".into(),
                rect: rect(3.0, 62.0, 333.0, 56.0),
            },
        ];
        let out = project(area, &panes, &[], rect(0.0, 0.0, 1000.0, 500.0)).unwrap();
        assert_eq!(out.panes[0].rect.x, 0.0);
        assert_eq!(out.panes[0].rect.y, 0.0);
        assert_eq!(out.panes[0].rect.right(), 1000.0);
        assert_eq!(out.panes[1].rect.bottom(), 500.0);
        assert_eq!(out.panes[1].rect.right(), 1000.0);
    }

    #[test]
    fn project_rejects_degenerate_area_or_viewport() {
        let panes = vec![PaneRect {
            pane_id: "a".into(),
            rect: rect(0.0, 0.0, 10.0, 10.0),
        }];
        let error = project(
            rect(0.0, 0.0, 0.0, 10.0),
            &panes,
            &[],
            rect(0.0, 0.0, 10.0, 10.0),
        );
        assert_eq!(error.unwrap_err(), GeometryError::InvalidAreaOrViewport);
        let error = project(
            rect(0.0, 0.0, 10.0, 10.0),
            &panes,
            &[],
            rect(0.0, 0.0, 10.0, 0.0),
        );
        assert_eq!(error.unwrap_err(), GeometryError::InvalidAreaOrViewport);
    }

    #[test]
    fn project_rejects_rectangles_outside_the_area() {
        let panes = vec![PaneRect {
            pane_id: "a".into(),
            rect: rect(5.0, 0.0, 10.0, 10.0),
        }];
        let error = project(
            rect(0.0, 0.0, 10.0, 10.0),
            &panes,
            &[],
            rect(0.0, 0.0, 10.0, 10.0),
        );
        assert_eq!(error.unwrap_err(), GeometryError::OutsideArea);
    }

    #[test]
    fn project_rejects_missing_or_duplicate_pane_ids() {
        let r = rect(0.0, 0.0, 5.0, 10.0);
        let area = rect(0.0, 0.0, 10.0, 10.0);
        let viewport = rect(0.0, 0.0, 10.0, 10.0);
        let empty = vec![PaneRect {
            pane_id: String::new(),
            rect: r,
        }];
        assert_eq!(
            project(area, &empty, &[], viewport).unwrap_err(),
            GeometryError::InvalidPaneId
        );
        let duplicate = vec![
            PaneRect {
                pane_id: "a".into(),
                rect: r,
            },
            PaneRect {
                pane_id: "a".into(),
                rect: rect(5.0, 0.0, 5.0, 10.0),
            },
        ];
        assert_eq!(
            project(area, &duplicate, &[], viewport).unwrap_err(),
            GeometryError::InvalidPaneId
        );
    }

    #[test]
    fn project_rejects_invalid_or_duplicate_splits() {
        let area = rect(0.0, 0.0, 10.0, 10.0);
        let viewport = rect(0.0, 0.0, 10.0, 10.0);
        let bad_ratio = vec![split("s", SplitDirection::Right, 1.0, area)];
        assert_eq!(
            project(area, &[], &bad_ratio, viewport).unwrap_err(),
            GeometryError::InvalidSplit
        );
        let no_id = vec![split("", SplitDirection::Right, 0.5, area)];
        assert_eq!(
            project(area, &[], &no_id, viewport).unwrap_err(),
            GeometryError::InvalidSplit
        );
        let duplicate = vec![
            split("s", SplitDirection::Right, 0.5, area),
            split("s", SplitDirection::Down, 0.5, area),
        ];
        assert_eq!(
            project(area, &[], &duplicate, viewport).unwrap_err(),
            GeometryError::InvalidSplit
        );
    }

    #[test]
    fn project_yields_an_independent_copy_of_the_input() {
        let area = rect(0.0, 0.0, 10.0, 10.0);
        let panes = vec![PaneRect {
            pane_id: "a".into(),
            rect: area,
        }];
        let splits = vec![split("s", SplitDirection::Right, 0.5, area)];
        let out = project(area, &panes, &splits, area).unwrap();
        assert_eq!(out.panes.len(), 1);
        assert_eq!(out.splits.len(), 1);
        assert_eq!(out.panes[0], panes[0]);
        assert_eq!(out.splits[0], splits[0]);
    }

    fn grid() -> (Vec<PaneRect>, Vec<SplitRect>) {
        let panes = vec![
            PaneRect {
                pane_id: "a".into(),
                rect: rect(0.0, 0.0, 100.0, 100.0),
            },
            PaneRect {
                pane_id: "b".into(),
                rect: rect(100.0, 0.0, 200.0, 100.0),
            },
            PaneRect {
                pane_id: "c".into(),
                rect: rect(100.0, 100.0, 100.0, 100.0),
            },
            PaneRect {
                pane_id: "d".into(),
                rect: rect(200.0, 100.0, 100.0, 100.0),
            },
        ];
        let splits = vec![
            split(
                "outer",
                SplitDirection::Right,
                1.0 / 3.0,
                rect(0.0, 0.0, 300.0, 200.0),
            ),
            split(
                "inner",
                SplitDirection::Down,
                0.5,
                rect(100.0, 0.0, 200.0, 200.0),
            ),
            split(
                "leaf",
                SplitDirection::Right,
                0.5,
                rect(100.0, 100.0, 200.0, 100.0),
            ),
        ];
        (panes, splits)
    }

    #[test]
    fn hit_split_finds_the_divider_under_the_pointer() {
        let (_, splits) = grid();
        // outer divider is x = 300/3 = 100, spanning y in [0, 200]
        assert_eq!(hit_divider(&splits, 100.0, 150.0).unwrap().id, "outer");
        assert_eq!(hit_divider(&splits, 103.9, 0.0).unwrap().id, "outer");
        assert_eq!(hit_divider(&splits, 96.1, 200.0).unwrap().id, "outer");
        // inner divider is y = 100, spanning x in [100, 300]
        assert_eq!(hit_divider(&splits, 250.0, 100.0).unwrap().id, "inner");
        // leaf divider is x = 200, spanning y in [100, 200]
        assert_eq!(hit_divider(&splits, 200.0, 150.0).unwrap().id, "leaf");
    }

    #[test]
    fn hit_split_uses_half_the_hit_width_on_each_side() {
        let (_, splits) = grid();
        // 4 DIP away from the outer divider is still inside the 8 DIP band.
        assert_eq!(hit_divider(&splits, 104.0, 150.0).unwrap().id, "outer");
        // Just past 4 DIP is outside it.
        assert!(hit_divider(&splits, 104.01, 150.0).is_none());
        assert!(hit_divider(&splits, 95.99, 150.0).is_none());
        // A wider custom band reaches further.
        assert_eq!(hit_split(&splits, 108.0, 150.0, 16.0).unwrap().id, "outer");
    }

    #[test]
    fn hit_split_requires_the_pointer_along_the_divider_extent() {
        let (_, splits) = grid();
        // x on the leaf divider but above its extent: falls through to inner
        // only if within its band; at y=50 nothing is within reach.
        assert!(hit_divider(&splits, 200.0, 50.0).is_none());
        // Outside the outer divider's vertical extent.
        assert!(hit_divider(&splits, 100.0, 205.0).is_none());
    }

    #[test]
    fn hit_split_returns_none_for_invalid_arguments() {
        let (_, splits) = grid();
        assert!(hit_split(&splits, f64::NAN, 100.0, 8.0).is_none());
        assert!(hit_split(&splits, 100.0, f64::INFINITY, 8.0).is_none());
        assert!(hit_split(&splits, 100.0, 100.0, 0.0).is_none());
        assert!(hit_split(&splits, 100.0, 100.0, -1.0).is_none());
        assert!(hit_split(&splits, 100.0, 100.0, f64::NAN).is_none());
        assert!(hit_divider(&[], 0.0, 0.0).is_none());
    }

    #[test]
    fn hit_split_ignores_invalid_splits() {
        let r = rect(0.0, 0.0, 100.0, 100.0);
        let splits = vec![
            split("bad-ratio", SplitDirection::Right, 1.5, r),
            split(
                "empty-id",
                SplitDirection::Right,
                0.5,
                rect(0.0, 0.0, 0.0, 10.0),
            ),
            split("", SplitDirection::Right, 0.5, r),
            split("good", SplitDirection::Right, 0.5, r),
        ];
        assert_eq!(hit_divider(&splits, 50.0, 50.0).unwrap().id, "good");
    }

    #[test]
    fn hit_split_breaks_ties_by_input_order() {
        let r = rect(0.0, 0.0, 100.0, 100.0);
        let first = split("first", SplitDirection::Right, 0.5, r);
        let second = split("second", SplitDirection::Right, 0.5, r);
        assert_eq!(
            hit_divider(&[first.clone(), second.clone()], 50.0, 50.0)
                .unwrap()
                .id,
            "first"
        );
        assert_eq!(
            hit_divider(&[second, first], 50.0, 50.0).unwrap().id,
            "second"
        );
        // Exactly equal distance keeps the first; strictly closer wins.
        let near = split("near", SplitDirection::Right, 0.5, r);
        let far = split("far", SplitDirection::Right, 0.45, r);
        assert_eq!(hit_divider(&[far, near], 50.0, 50.0).unwrap().id, "near");
    }

    #[test]
    fn hit_split_prefers_the_closest_of_two_crossing_dividers() {
        let r = rect(0.0, 0.0, 100.0, 100.0);
        let vertical = split("vertical", SplitDirection::Right, 0.5, r);
        let horizontal = split("horizontal", SplitDirection::Down, 0.5, r);
        assert_eq!(
            hit_divider(&[vertical.clone(), horizontal.clone()], 50.0, 53.0)
                .unwrap()
                .id,
            "vertical"
        );
        assert_eq!(
            hit_divider(&[vertical.clone(), horizontal.clone()], 53.0, 50.0)
                .unwrap()
                .id,
            "horizontal"
        );
        assert_eq!(
            hit_divider(&[vertical, horizontal], 50.0, 50.0).unwrap().id,
            "vertical"
        );
    }

    #[test]
    fn directions_round_trip_through_their_wire_spelling() {
        for direction in Direction::ALL {
            assert_eq!(Direction::parse(direction.as_str()), Some(direction));
            assert_eq!(direction.opposite().opposite(), direction);
        }
        assert_eq!(Direction::parse("diagonal"), None);
        assert_eq!(Direction::parse(""), None);
        assert_eq!(Direction::Left.split_axis(), SplitDirection::Right);
        assert_eq!(Direction::Right.split_axis(), SplitDirection::Right);
        assert_eq!(Direction::Up.split_axis(), SplitDirection::Down);
        assert_eq!(Direction::Down.split_axis(), SplitDirection::Down);
        assert!(!Direction::Left.points_at_second());
        assert!(Direction::Down.points_at_second());
        for split in [SplitDirection::Right, SplitDirection::Down] {
            assert_eq!(SplitDirection::parse(split.as_str()), Some(split));
        }
        assert_eq!(SplitDirection::parse("up"), None);
    }

    #[test]
    fn directions_serialize_in_snake_case() {
        assert_eq!(serde_json::to_string(&Direction::Up).unwrap(), "\"up\"");
        assert_eq!(
            serde_json::to_string(&SplitDirection::Down).unwrap(),
            "\"down\""
        );
        assert_eq!(
            serde_json::to_value(Rect::new(1.0, 2.0, 3.0, 4.0)).unwrap(),
            serde_json::json!({"x": 1.0, "y": 2.0, "width": 3.0, "height": 4.0})
        );
    }

    #[test]
    fn ratios_are_valid_only_between_zero_and_one() {
        assert!(is_valid_ratio(MIN_RATIO));
        assert!(is_valid_ratio(MAX_RATIO));
        assert!(is_valid_ratio(0.05));
        assert!(!is_valid_ratio(0.0));
        assert!(!is_valid_ratio(1.0));
        assert!(!is_valid_ratio(f64::NAN));
        assert!(!is_valid_ratio(f64::INFINITY));
    }

    #[test]
    fn a_pointer_maps_to_a_ratio_along_the_split() {
        let vertical = split(
            "v",
            SplitDirection::Right,
            0.5,
            rect(100.0, 0.0, 400.0, 200.0),
        );
        assert_eq!(
            ratio_at(&vertical, 150.0, 999.0),
            Some(0.125),
            "only the x position matters for a vertical divider"
        );
        assert_eq!(ratio_at(&vertical, 300.0, 0.0), Some(0.5));
        assert_eq!(ratio_at(&vertical, 360.0, 0.0), Some(0.65));

        let horizontal = split(
            "h",
            SplitDirection::Down,
            0.5,
            rect(0.0, 100.0, 200.0, 400.0),
        );
        assert_eq!(ratio_at(&horizontal, 999.0, 300.0), Some(0.5));
        assert_eq!(ratio_at(&horizontal, 0.0, 350.0), Some(0.625));
    }

    #[test]
    fn a_pointer_beyond_a_split_stops_at_the_drag_limits() {
        let vertical = split(
            "v",
            SplitDirection::Right,
            0.5,
            rect(0.0, 0.0, 100.0, 100.0),
        );
        assert_eq!(ratio_at(&vertical, -50.0, 0.0), Some(MIN_RATIO));
        assert_eq!(ratio_at(&vertical, 500.0, 0.0), Some(MAX_RATIO));
        assert_eq!(
            ratio_at(&vertical, 100.0, 0.0),
            Some(MAX_RATIO),
            "the far edge cannot swallow the second pane"
        );
        assert_eq!(
            ratio_at(
                &split("bad", SplitDirection::Right, 0.5, rect(0.0, 0.0, 0.0, 10.0)),
                5.0,
                0.0
            ),
            None
        );
        assert_eq!(ratio_at(&vertical, f64::NAN, 0.0), None);
        assert_eq!(ratio_at(&vertical, 0.0, f64::INFINITY), None);
    }

    #[test]
    fn split_rect_validity_and_divider_position() {
        let r = rect(10.0, 20.0, 100.0, 50.0);
        assert!(split("s", SplitDirection::Right, 0.25, r).is_valid());
        assert!(!split("", SplitDirection::Right, 0.25, r).is_valid());
        assert!(!split("s", SplitDirection::Right, 0.0, r).is_valid());
        assert!(!split("s", SplitDirection::Right, 1.0, r).is_valid());
        assert!(!split("s", SplitDirection::Right, f64::NAN, r).is_valid());
        assert_eq!(
            split("s", SplitDirection::Right, 0.25, r).divider_position(),
            35.0
        );
        assert_eq!(
            split("s", SplitDirection::Down, 0.5, r).divider_position(),
            45.0
        );
    }
}
