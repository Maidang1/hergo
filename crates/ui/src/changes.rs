//! Read-only working tree/history browser with a virtualized diff surface.
use crate::{
    settings::{Field, heading, text_field},
    state::{ChangesProps, UiAction, UiCommandSink, UiTheme, emit},
};
use gpui::{
    AnyElement, App, CursorStyle, Entity, Font, FontFallbacks, FontStyle, FontWeight,
    HighlightStyle, SharedString, Stateful, Window, div, font, prelude::*, px,
};
use gpui_component::diff::{
    Diff as ComponentDiff, DiffDecoration, DiffFile, DiffGutterMarker, DiffHoverHighlight,
    DiffHunkSeparator, DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffSpanHighlight,
    DiffState,
};
use herdr_design::{Color, Icon};
use herdr_git_diff::{
    Commit, Diff, File as GitFile, HighlightSpan, HighlightTheme, Layout, LineKind, MAX_COMMITS,
    Search, SearchMatch, SearchOptions, SearchResults, Side, Status,
};
use std::{
    cell::Cell,
    collections::HashMap,
    ops::Range,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const DEFAULT_WIDTH: f32 = 720.;
const MIN_WIDTH: f32 = 420.;
const MAX_WIDTH: f32 = 1100.;

pub(crate) fn clamp_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(MIN_WIDTH, MAX_WIDTH)
    } else {
        DEFAULT_WIDTH
    }
}

/// Monospace face for code and metadata, matching the terminal's configured font.
pub(crate) fn mono_family(family: &str) -> SharedString {
    let family = family.trim();
    if !family.is_empty() {
        family.to_owned().into()
    } else if cfg!(target_os = "macos") {
        "Menlo".into()
    } else {
        "monospace".into()
    }
}

fn mono_font(family: &str) -> Font {
    let mut font = font(mono_family(family));
    font.fallbacks = Some(FontFallbacks::from_fonts(vec![
        "MapleMono-CN".into(),
        "Maple Mono CN".into(),
        "MesloLGS NF".into(),
        "JetBrainsMono Nerd Font".into(),
        "Hack Nerd Font".into(),
        "DejaVu Sans Mono for Powerline".into(),
        "SF Mono".into(),
        "Menlo".into(),
        "PingFang SC".into(),
        "Apple Color Emoji".into(),
    ]));
    font
}

#[derive(Clone)]
struct ChangesDrag {
    width: f32,
    start_x: Rc<Cell<f32>>,
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Added => "A",
        Status::Deleted => "D",
        Status::Renamed => "R",
        Status::Untracked => "?",
        Status::Copied => "C",
        Status::TypeChanged => "T",
        Status::Unmerged => "U",
        Status::Modified => "M",
    }
}
fn commit_label(commit: &Commit) -> String {
    format!(
        "{} · {} · {}",
        commit.hash.chars().take(8).collect::<String>(),
        commit.subject,
        commit.author
    )
}
fn history(commits: &[Commit]) -> impl Iterator<Item = &Commit> {
    commits.iter().take(MAX_COMMITS)
}
fn count_label(results: &SearchResults, selected: Option<usize>) -> String {
    let count = results.matches.len();
    let current = selected
        .filter(|index| *index < count)
        .map_or(0, |index| index + 1);
    format!(
        "{current} / {count}{}",
        if results.truncated { "+" } else { "" }
    )
}
fn valid_range(text: &str, range: &Range<usize>) -> bool {
    range.start < range.end
        && range.end <= text.len()
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end)
}

fn query_matches(query: &str, text: &str) -> bool {
    if query.chars().any(char::is_uppercase) {
        query == text
    } else {
        query.to_lowercase() == text.to_lowercase()
    }
}

fn search_results(
    query: &str,
    layout: Layout,
    diff: Option<&Diff>,
    supplied: Option<&SearchResults>,
) -> SearchResults {
    if query.is_empty() {
        return SearchResults::default();
    }
    let Some(diff) = diff else {
        return SearchResults::default();
    };
    // Discard coordinates from the other layout or a previous file. Fall back to
    // a bounded text search until the controller publishes fresh results.
    if let Some(results) = supplied {
        let valid = results.matches.iter().all(|hit| {
            let text = match (layout, hit.side) {
                (Layout::Unified, Side::Unified) => diff
                    .unified
                    .lines
                    .get(hit.row)
                    .map(|line| line.text.as_str()),
                (Layout::Split, Side::Old) => diff
                    .split
                    .rows
                    .get(hit.row)
                    .and_then(|row| row.left.as_ref())
                    .map(|line| line.text.as_str()),
                (Layout::Split, Side::New) => diff
                    .split
                    .rows
                    .get(hit.row)
                    .and_then(|row| row.right.as_ref())
                    .map(|line| line.text.as_str()),
                _ => None,
            };
            text.is_some_and(|text| {
                valid_range(text, &hit.range) && query_matches(query, &text[hit.range.clone()])
            })
        });
        if valid {
            return results.clone();
        }
    }
    Search::new(query, SearchOptions::default())
        .map(|search| match layout {
            Layout::Unified => search.unified(&diff.unified),
            Layout::Split => search.split(&diff.split),
        })
        .unwrap_or_default()
}

#[derive(Default)]
struct SearchView {
    selected: Option<usize>,
    results: SearchResults,
    positions: Vec<Option<DiffLinePosition>>,
    identity: String,
}

fn navigate(
    state: &Entity<SearchView>,
    diff: &Entity<DiffState>,
    backwards: bool,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) {
    let target = state.update(cx, |state, cx| {
        state.selected = state.results.next(state.selected, backwards);
        cx.notify();
        state
            .selected
            .and_then(|index| state.positions.get(index).cloned().flatten())
    });
    if let Some(position) = target {
        diff.update(cx, |diff, cx| diff.scroll_to_line(position, cx));
    }
    emit(sink, UiAction::StepDiffSearch(backwards), window, cx);
}

fn status_color(theme: &UiTheme, status: Status) -> Color {
    let p = &theme.palette;
    match status {
        Status::Added => p.success,
        Status::Deleted | Status::Unmerged => p.danger,
        Status::Renamed | Status::Copied | Status::Untracked => p.accent,
        Status::TypeChanged | Status::Modified => p.warning,
    }
}

fn short_hash(hash: &str) -> String {
    hash.chars().take(7).collect()
}

fn relative_time(time: i64, now: i64) -> String {
    if time <= 0 {
        return String::new();
    }
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    let secs = now.saturating_sub(time).max(0);
    if secs < MINUTE {
        "just now".into()
    } else if secs < HOUR {
        format!("{}m ago", secs / MINUTE)
    } else if secs < DAY {
        format!("{}h ago", secs / HOUR)
    } else if secs < 30 * DAY {
        format!("{}d ago", secs / DAY)
    } else if secs < 365 * DAY {
        format!("{}mo ago", secs / (30 * DAY))
    } else {
        format!("{}y ago", secs / (365 * DAY))
    }
}

fn status_badge(theme: &UiTheme, status: Status, untracked: bool) -> gpui::Div {
    let label = if untracked { "?" } else { status_label(status) };
    let color = status_color(theme, status);
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(18.))
        .flex_shrink_0()
        .rounded(px(4.))
        .bg(color.alpha(0.16).to_rgba())
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(label.to_owned())
}

fn stats(theme: &UiTheme, added: usize, removed: usize, mono: &Font) -> gpui::Div {
    let p = &theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
        .text_size(px(11.))
        .font(mono.clone())
        .child(div().text_color(p.success).child(format!("+{added}")))
        .child(div().text_color(p.danger).child(format!("−{removed}")))
}

fn icon_control(
    id: &str,
    icon: Icon,
    label: &str,
    enabled: bool,
    spinning: bool,
    theme: &UiTheme,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let p = theme.palette;
    let tint = if enabled { p.secondary } else { p.disabled };
    let hover = p.hover;
    let pressed = p.pressed;
    let focus = p.focus;
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id(id.to_owned())
        .role(gpui::Role::Button)
        .aria_label(label.to_owned())
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .flex_shrink_0()
        .rounded(px(6.))
        .border_1()
        .border_color(gpui::transparent_black())
        .text_color(tint)
        .when(enabled, move |d| {
            d.cursor_pointer()
                .tab_index(0)
                .hover(move |s| s.bg(gpui::Hsla::from(hover)))
                .active(move |s| s.bg(gpui::Hsla::from(pressed)))
                .focus_visible(move |s| s.border_color(gpui::Hsla::from(focus)))
        })
        .child(if spinning {
            crate::motion::spinner(tint, px(13.)).into_any_element()
        } else {
            icon.svg(tint).size(px(14.)).into_any_element()
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn selectable(
    id: String,
    aria_label: String,
    selected: bool,
    enabled: bool,
    theme: &UiTheme,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let p = theme.palette;
    let fill = p.selected;
    let hover = p.hover;
    let pressed = p.pressed;
    let focus = p.focus;
    let accent = p.accent.alpha(0.35);
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(aria_label)
        .aria_selected(selected)
        .rounded(px(6.))
        .border_1()
        .border_color(if selected {
            gpui::Hsla::from(accent)
        } else {
            gpui::transparent_black()
        })
        .when(selected, move |d| d.bg(gpui::Hsla::from(fill)))
        .when(enabled, move |d| {
            d.cursor_pointer()
                .tab_index(0)
                .hover(move |s| s.bg(gpui::Hsla::from(if selected { fill } else { hover })))
                .active(move |s| s.bg(gpui::Hsla::from(if selected { fill } else { pressed })))
                .focus_visible(move |s| s.border_color(gpui::Hsla::from(focus)))
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn accent_button(
    id: &str,
    label: &str,
    enabled: bool,
    theme: &UiTheme,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let p = theme.palette;
    let ink = p.accent.ink();
    let hover = p.accent.mix(p.text, 0.14);
    let focus = p.focus;
    let disabled_bg = p.inset;
    let disabled_text = p.disabled;
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id(id.to_owned())
        .role(gpui::Role::Button)
        .aria_label(label.to_owned())
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(gpui::transparent_black())
        .bg(if enabled {
            p.accent.to_rgba()
        } else {
            disabled_bg.to_rgba()
        })
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if enabled { ink } else { disabled_text })
        .when(enabled, move |d| {
            d.cursor_pointer()
                .tab_index(0)
                .hover(move |s| s.bg(hover.to_rgba()))
                .focus_visible(move |s| s.border_color(gpui::Hsla::from(focus)))
        })
        .child(label.to_owned())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn edit_button(
    theme: &UiTheme,
    enabled: bool,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let p = theme.palette;
    let tint = if enabled { p.secondary } else { p.disabled };
    let text = if enabled { p.text } else { p.disabled };
    let border = p.border;
    let inset = p.inset;
    let hover = p.hover;
    let focus = p.focus;
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id("diff-edit-file")
        .role(gpui::Role::Button)
        .aria_label("Edit file…")
        .flex()
        .items_center()
        .gap(px(5.))
        .h(px(24.))
        .px(px(8.))
        .flex_shrink_0()
        .rounded(px(5.))
        .border_1()
        .border_color(border)
        .bg(inset.to_rgba())
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text)
        .when(enabled, move |d| {
            d.cursor_pointer()
                .tab_index(0)
                .hover(move |s| s.bg(gpui::Hsla::from(hover)))
                .focus_visible(move |s| s.border_color(gpui::Hsla::from(focus)))
        })
        .child(Icon::Pencil.svg(tint).size(px(11.)))
        .child("Edit file…")
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn segmented(theme: &UiTheme) -> gpui::Div {
    let p = &theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .flex_shrink_0()
        .rounded(px(7.))
        .bg(p.inset.to_rgba())
        .border_1()
        .border_color(p.border)
}

fn segment(
    id: &str,
    label: &str,
    selected: bool,
    enabled: bool,
    theme: &UiTheme,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let p = theme.palette;
    let hover = p.hover;
    let focus = p.focus;
    let text = if selected { p.text } else { p.secondary };
    let disabled = p.disabled;
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id(id.to_owned())
        .role(gpui::Role::Button)
        .aria_label(label.to_owned())
        .aria_selected(selected)
        .flex()
        .items_center()
        .justify_center()
        .h(px(22.))
        .px(px(9.))
        .rounded(px(5.))
        .border_1()
        .border_color(gpui::transparent_black())
        .text_size(px(11.5))
        .font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if !enabled { disabled } else { text })
        .when(selected, move |d| {
            d.bg(gpui::Hsla::from(p.elevated))
                .border_color(gpui::Hsla::from(p.border))
        })
        .when(enabled, move |d| {
            d.cursor_pointer()
                .tab_index(0)
                .when(!selected, move |d| {
                    d.hover(move |s| s.bg(gpui::Hsla::from(hover)))
                })
                .focus_visible(move |s| s.border_color(gpui::Hsla::from(focus)))
        })
        .child(label.to_owned())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn toggle_chip(
    id: &str,
    label: &str,
    selected: bool,
    enabled: bool,
    theme: &UiTheme,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    let p = theme.palette;
    let selected_fill = p.accent.alpha(0.14);
    let border = p.accent.alpha(0.30);
    let text = if selected { p.accent } else { p.secondary };
    let disabled = p.disabled;
    let hover = p.hover;
    let focus = p.focus;
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id(id.to_owned())
        .role(gpui::Role::Button)
        .aria_label(label.to_owned())
        .aria_selected(selected)
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px(px(8.))
        .flex_shrink_0()
        .rounded(px(5.))
        .border_1()
        .border_color(if selected {
            gpui::Hsla::from(border)
        } else {
            gpui::transparent_black()
        })
        .when(selected, move |d| d.bg(gpui::Hsla::from(selected_fill)))
        .text_size(px(11.5))
        .font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if enabled { text } else { disabled })
        .when(enabled, move |d| {
            d.cursor_pointer()
                .tab_index(0)
                .hover(move |s| {
                    s.bg(gpui::Hsla::from(if selected {
                        selected_fill
                    } else {
                        hover
                    }))
                })
                .focus_visible(move |s| s.border_color(gpui::Hsla::from(focus)))
        })
        .child(label.to_owned())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn loading_state(theme: &UiTheme, text: &str) -> gpui::Div {
    let p = &theme.palette;
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_1()
        .min_h_0()
        .child(crate::motion::loading_row(
            p.secondary,
            p.secondary,
            text.to_owned(),
        ))
}

fn empty_state(theme: &UiTheme, icon: Icon, color: Color, title: &str, body: &str) -> gpui::Div {
    let p = &theme.palette;
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .p(px(24.))
        .text_center()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(40.))
                .rounded_full()
                .bg(color.alpha(0.12).to_rgba())
                .child(icon.svg(color).size(px(18.))),
        )
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(title.to_owned()),
        )
        .child(
            div()
                .max_w(px(320.))
                .text_size(px(12.))
                .text_color(p.secondary)
                .child(body.to_owned()),
        )
}

fn notice(theme: &UiTheme, icon: Icon, text: &str, color: Color) -> gpui::Div {
    let p = &theme.palette;
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .mx(px(12.))
        .mb(px(6.))
        .px(px(8.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(color.alpha(0.10).to_rgba())
        .border_1()
        .border_color(color.alpha(0.20).to_rgba())
        .text_size(px(11.5))
        .text_color(p.secondary)
        .child(icon.svg(color).size(px(12.)).flex_shrink_0())
        .child(div().min_w_0().child(text.to_owned()))
}

fn plain_notice(theme: &UiTheme, text: &str) -> gpui::Div {
    let p = &theme.palette;
    div()
        .mx(px(12.))
        .mb(px(6.))
        .px(px(8.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(p.inset.to_rgba())
        .text_size(px(11.5))
        .text_color(p.secondary)
        .child(text.to_owned())
}

fn line_position(
    path: &SharedString,
    layout: Layout,
    diff: &Diff,
    hit: &SearchMatch,
) -> Option<DiffLinePosition> {
    let (side, number) = match (layout, hit.side) {
        (Layout::Unified, Side::Unified) => {
            let line = diff.unified.lines.get(hit.row)?;
            match line.kind {
                LineKind::Removed => (DiffSide::Original, line.old_number?),
                LineKind::Added | LineKind::Context => (DiffSide::Modified, line.new_number?),
                LineKind::Hunk | LineKind::Metadata => return None,
            }
        }
        (Layout::Unified, Side::Old) => {
            let line = diff.unified.lines.get(hit.row)?;
            (DiffSide::Original, line.old_number?)
        }
        (Layout::Unified, Side::New) => {
            let line = diff.unified.lines.get(hit.row)?;
            (DiffSide::Modified, line.new_number?)
        }
        (Layout::Split, Side::Old) => {
            let line = diff.split.rows.get(hit.row)?.left.as_ref()?;
            (DiffSide::Original, line.old_number?)
        }
        (Layout::Split, Side::New) => {
            let line = diff.split.rows.get(hit.row)?.right.as_ref()?;
            (DiffSide::Modified, line.new_number?)
        }
        (Layout::Split, Side::Unified) => return None,
    };
    Some(DiffLinePosition::new(path.clone(), side, number))
}

fn search_positions(
    path: &SharedString,
    layout: Layout,
    diff: &Diff,
    results: &SearchResults,
) -> Vec<Option<DiffLinePosition>> {
    results
        .matches
        .iter()
        .map(|hit| line_position(path, layout, diff, hit))
        .collect()
}

/// Rebuilds a unified Git patch from the parsed diff so gpui-component's diff
/// viewer can own presentation, selection and scrolling.
fn patch_for(file: &GitFile, diff: &Diff) -> String {
    let mut patch = String::new();
    let structured = diff
        .unified
        .lines
        .iter()
        .any(|line| matches!(line.kind, LineKind::Hunk | LineKind::Metadata));
    if !structured {
        let old_path = if file.old_path.is_empty() {
            &file.path
        } else {
            &file.old_path
        };
        let added = file.untracked || file.status == Status::Added;
        let deleted = file.status == Status::Deleted;
        if added {
            patch.push_str("--- /dev/null\n");
            patch.push_str(&format!("+++ b/{}\n", file.path));
        } else if deleted {
            patch.push_str(&format!("--- a/{old_path}\n"));
            patch.push_str("+++ /dev/null\n");
        } else {
            patch.push_str(&format!("--- a/{old_path}\n"));
            patch.push_str(&format!("+++ b/{}\n", file.path));
        }
        let old_count = diff
            .unified
            .lines
            .iter()
            .filter(|line| line.kind != LineKind::Added)
            .count();
        let new_count = diff
            .unified
            .lines
            .iter()
            .filter(|line| line.kind != LineKind::Removed)
            .count();
        if old_count > 0 || new_count > 0 {
            let old_start = usize::from(old_count > 0);
            let new_start = usize::from(new_count > 0);
            patch.push_str(&format!(
                "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
            ));
        }
    }
    for line in &diff.unified.lines {
        match line.kind {
            LineKind::Added => {
                patch.push('+');
                patch.push_str(&line.text);
            }
            LineKind::Removed => {
                patch.push('-');
                patch.push_str(&line.text);
            }
            LineKind::Context => {
                patch.push(' ');
                patch.push_str(&line.text);
            }
            LineKind::Hunk | LineKind::Metadata => patch.push_str(&line.text),
        }
        patch.push('\n');
        if line.no_newline {
            patch.push_str("\\ No newline at end of file\n");
        }
    }
    patch
}

fn syntax_highlighter(
    dark: bool,
) -> impl Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync + 'static {
    move |language, text| {
        herdr_git_diff::highlight_ranges(
            language,
            text,
            if dark {
                HighlightTheme::Dark
            } else {
                HighlightTheme::Light
            },
        )
        .into_iter()
        .map(|span: HighlightSpan| {
            let color: gpui::Hsla = gpui::rgba(u32::from_be_bytes(span.foreground)).into();
            let style = HighlightStyle {
                color: Some(color),
                font_weight: span.bold.then_some(FontWeight::BOLD),
                font_style: span.italic.then_some(FontStyle::Italic),
                underline: span.underline.then_some(gpui::UnderlineStyle {
                    thickness: px(1.),
                    color: Some(color),
                    wavy: false,
                }),
                ..Default::default()
            };
            (span.range, style)
        })
        .collect()
    }
}

struct DiffHost {
    state: Entity<DiffState>,
    identity: String,
    dark: bool,
    error: Option<String>,
    soft_wrap: bool,
    all_lines: bool,
}

fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (format!("{dir}/"), name.to_owned()),
        None => (String::new(), path.to_owned()),
    }
}

fn sidebar(props: &ChangesProps, sink: &UiCommandSink, now: i64) -> gpui::Div {
    let theme = &props.theme;
    let p = &theme.palette;
    let mono = mono_font(&props.font_family);
    let enabled = !props.loading;
    let working_selected = props.selected_commit.is_none();
    let working_count = props.changes.files.len();
    let working_sink = sink.clone();
    let working = selectable(
        "changes-working-tree".into(),
        "Working tree".into(),
        working_selected,
        enabled,
        theme,
        move |window, cx| emit(&working_sink, UiAction::SelectDiffCommit(None), window, cx),
    )
    .flex()
    .items_center()
    .gap(px(8.))
    .w_full()
    .h(px(34.))
    .px(px(8.))
    .child(
        Icon::CircleDot
            .svg(if working_selected {
                p.accent
            } else {
                p.tertiary
            })
            .size(px(14.))
            .flex_shrink_0(),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if working_selected {
                p.text
            } else {
                p.secondary
            })
            .truncate()
            .child("Working tree"),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .h(px(18.))
            .min_w(px(20.))
            .px(px(5.))
            .rounded_full()
            .bg(p.inset.to_rgba())
            .text_size(px(10.5))
            .font(mono.clone())
            .text_color(p.secondary)
            .child(working_count.to_string()),
    );
    let files_count = props.changes.files.len();
    let mut files_list = div()
        .id("changes-files")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(8.))
        .pb(px(4.))
        .gap(px(1.));
    for (index, file) in props.changes.files.iter().enumerate() {
        let selected = props.selected_file.as_ref() == Some(&file.path);
        let name = if file.old_path.is_empty() {
            file.path.clone()
        } else {
            format!("{} → {}", file.old_path, file.path)
        };
        let label = format!(
            "{}  {name}\n+{} −{}{}",
            if file.untracked {
                "?"
            } else {
                status_label(file.status)
            },
            file.added,
            file.removed,
            if file.binary { " · binary" } else { "" }
        );
        let (dir, base) = split_path(&file.path);
        let subtitle = if !file.old_path.is_empty() {
            format!("from {}", file.old_path)
        } else {
            dir
        };
        let path = file.path.clone();
        let click_sink = sink.clone();
        files_list = files_list.child(
            selectable(
                format!("changes-file-{index}"),
                label,
                selected,
                enabled,
                theme,
                move |window, cx| {
                    emit(
                        &click_sink,
                        UiAction::SelectDiffFile(path.clone()),
                        window,
                        cx,
                    )
                },
            )
            .flex()
            .items_center()
            .gap(px(7.))
            .w_full()
            .px(px(7.))
            .py(px(5.))
            .child(status_badge(theme, file.status, file.untracked))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(0.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font(mono.clone())
                            .text_size(px(11.5))
                            .text_color(if selected { p.text } else { p.secondary })
                            .truncate()
                            .child(base),
                    )
                    .when(!subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(10.))
                                .text_color(p.tertiary)
                                .truncate()
                                .child(subtitle),
                        )
                    }),
            )
            .child(if file.binary {
                div()
                    .flex_shrink_0()
                    .text_size(px(9.5))
                    .text_color(p.tertiary)
                    .child("bin")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .flex_shrink_0()
                    .font(mono.clone())
                    .text_size(px(10.))
                    .child(
                        div()
                            .text_color(p.success)
                            .child(format!("+{}", file.added)),
                    )
                    .child(
                        div()
                            .text_color(p.danger)
                            .child(format!("−{}", file.removed)),
                    )
                    .into_any_element()
            }),
        );
    }
    let commit_count = props.commits.len().min(MAX_COMMITS);
    let mut list = div()
        .id("changes-history")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(8.))
        .pb(px(8.))
        .gap(px(1.));
    for (index, commit) in history(&props.commits).enumerate() {
        let selected = props.selected_commit.as_ref() == Some(&commit.hash);
        let hash = commit.hash.clone();
        let row_sink = sink.clone();
        let when = relative_time(commit.time, now);
        let meta = if when.is_empty() {
            commit.author.clone()
        } else {
            format!("{} · {}", commit.author, when)
        };
        list = list.child(
            selectable(
                format!("changes-commit-{index}"),
                commit_label(commit),
                selected,
                enabled,
                theme,
                move |window, cx| {
                    emit(
                        &row_sink,
                        UiAction::SelectDiffCommit(Some(hash.clone())),
                        window,
                        cx,
                    )
                },
            )
            .flex()
            .flex_col()
            .gap(px(1.))
            .w_full()
            .px(px(8.))
            .py(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font(mono.clone())
                            .text_size(px(10.5))
                            .text_color(if selected { p.accent } else { p.tertiary })
                            .child(short_hash(&commit.hash)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(if selected { p.text } else { p.secondary })
                            .truncate()
                            .child(commit.subject.clone()),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(p.tertiary)
                    .truncate()
                    .child(meta),
            ),
        );
    }
    if commit_count == 0 {
        list = list.child(
            div()
                .px(px(8.))
                .py(px(8.))
                .text_size(px(11.5))
                .text_color(p.tertiary)
                .child("No commits yet"),
        );
    }
    div()
        .flex()
        .flex_col()
        .w(px(224.))
        .flex_shrink_0()
        .h_full()
        .min_h_0()
        .bg(p.shell.to_rgba())
        .border_r_1()
        .border_color(p.border)
        .child(
            div()
                .flex()
                .flex_col()
                .p(px(8.))
                .flex_shrink_0()
                .child(working),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(14.))
                .pt(px(6.))
                .pb(px(4.))
                .flex_shrink_0()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.tertiary)
                        .child("FILES"),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.tertiary)
                        .child(format!("{files_count} files")),
                ),
        )
        .when(files_count == 0, |d| {
            d.child(
                div()
                    .px(px(14.))
                    .pb(px(6.))
                    .text_size(px(11.5))
                    .text_color(p.tertiary)
                    .child("No changed files"),
            )
        })
        .when(files_count > 0, |d| d.child(files_list))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(14.))
                .pt(px(6.))
                .pb(px(4.))
                .flex_shrink_0()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.tertiary)
                        .child("HISTORY"),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.tertiary)
                        .child(format!("{commit_count} commits")),
                ),
        )
        .child(list)
}

pub fn render(
    props: &ChangesProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let theme = &props.theme;
    let p = &theme.palette;
    let mono = mono_font(&props.font_family);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let repo_label = props
        .repo_dir
        .as_deref()
        .filter(|repo| !repo.is_empty())
        .map(|repo| match props.repo_machine.as_deref() {
            Some(machine) if !machine.is_empty() => format!("{machine} · {repo}"),
            _ => repo.to_owned(),
        });
    let width = clamp_width(props.width);
    let start_x = Rc::new(Cell::new(0.));
    let drag = ChangesDrag { width, start_x };
    let resize_sink = sink.clone();
    let refresh_sink = sink.clone();
    let close_sink = sink.clone();
    let panel = div()
        .id("changes-panel")
        .relative()
        .flex()
        .flex_col()
        .when(props.fullscreen, |d| d.flex_1().w_full().min_w_0())
        .when(!props.fullscreen, |d| {
            d.w(px(width))
                .max_w_full()
                .flex_shrink_0()
                .border_l_1()
                .border_color(p.border)
        })
        .h_full()
        .bg(p.content.to_rgba())
        .text_color(p.text)
        .text_size(px(13.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(12.))
                .py(px(9.))
                .flex_shrink_0()
                .bg(p.shell.to_rgba())
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(28.))
                                .flex_shrink_0()
                                .rounded(px(7.))
                                .bg(p.accent.alpha(0.14).to_rgba())
                                .child(Icon::GitBranch.svg(p.accent).size(px(15.))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .flex_1()
                                .min_w_0()
                                .child(heading("Changes"))
                                .when_some(repo_label.clone(), |d, label| {
                                    d.child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.tertiary)
                                            .truncate()
                                            .child(label),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .flex_shrink_0()
                        .child(crate::chrome::icon_button(
                            "changes-fullscreen",
                            Icon::Maximize,
                            if props.fullscreen {
                                "Exit fullscreen"
                            } else {
                                "Fullscreen"
                            },
                            props.fullscreen,
                            UiAction::ToggleChangesFullscreen,
                            theme,
                            sink,
                        ))
                        .child(icon_control(
                            "changes-refresh",
                            Icon::RefreshCw,
                            "Refresh",
                            !props.loading,
                            props.loading,
                            theme,
                            move |window, cx| {
                                emit(&refresh_sink, UiAction::RefreshChanges, window, cx)
                            },
                        ))
                        .child(icon_control(
                            "changes-close",
                            Icon::X,
                            "Close",
                            true,
                            false,
                            theme,
                            move |window, cx| emit(&close_sink, UiAction::CloseChanges, window, cx),
                        )),
                ),
        )
        .when(!props.fullscreen, move |panel| {
            panel.child(
                div()
                    .id("changes-resize")
                    .absolute()
                    .left(px(-4.))
                    .top_0()
                    .w(px(8.))
                    .h_full()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_drag(drag, |drag, _, window, cx| {
                        drag.start_x.set(window.mouse_position().x.into());
                        cx.new(|_| crate::sidebar::ResizePreview)
                    })
                    .on_drag_move::<ChangesDrag>(move |event, window, cx| {
                        let drag = event.drag(cx);
                        let width = clamp_width(
                            drag.width - (f32::from(event.event.position.x) - drag.start_x.get()),
                        );
                        emit(&resize_sink, UiAction::SetChangesWidth(width), window, cx);
                    }),
            )
        });
    let fade = |panel: gpui::Stateful<gpui::Div>| {
        crate::motion::enter_fade(panel, "changes-panel-enter", crate::motion::DRAWER_ENTER)
            .into_any_element()
    };
    if let Some(error) = &props.error {
        let retry_sink = sink.clone();
        return fade(
            panel.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .p(px(24.))
                    .text_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(40.))
                            .rounded_full()
                            .bg(p.danger.alpha(0.12).to_rgba())
                            .child(Icon::TriangleAlert.svg(p.danger).size(px(18.))),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child("Couldn't load Git data"),
                    )
                    .child(
                        div()
                            .max_w(px(380.))
                            .text_size(px(12.))
                            .text_color(p.danger)
                            .child(error.clone()),
                    )
                    .child(accent_button(
                        "changes-retry",
                        "Retry",
                        !props.loading,
                        theme,
                        move |window, cx| emit(&retry_sink, UiAction::RefreshChanges, window, cx),
                    )),
            ),
        );
    }
    if repo_label.is_none() {
        return fade(panel.child(empty_state(
            theme,
            Icon::Folder,
            p.secondary,
            "No Git repository",
            "Select a workspace with a Git repository to review changes.",
        )));
    }
    let mut right = div().flex().flex_col().flex_1().min_w_0().min_h_0();
    if props.changes.files.is_empty() {
        right = right.child(if props.loading {
            loading_state(theme, "Loading changes…")
        } else if props.selected_commit.is_some() {
            empty_state(
                theme,
                Icon::File,
                p.secondary,
                "No changes in this commit",
                "This commit does not modify any files.",
            )
        } else {
            empty_state(
                theme,
                Icon::Check,
                p.success,
                "Working tree is clean",
                "No staged, unstaged, or untracked changes.",
            )
        });
    } else {
        let selected_file = props
            .selected_file
            .as_deref()
            .and_then(|path| props.changes.files.iter().find(|f| f.path == path));
        let diff_host = window.use_keyed_state("changes-diff-host", cx, |_, cx| {
            let state =
                cx.new(|cx| DiffState::new(Vec::<DiffFile>::new(), cx).with_context_lines(Some(3)));
            DiffHost {
                state,
                identity: String::new(),
                dark: false,
                error: None,
                soft_wrap: false,
                all_lines: false,
            }
        });
        let diff_state = diff_host.read(cx).state.clone();
        let path = selected_file.map(|file| SharedString::from(file.path.clone()));
        let diff_identity = match (props.diff.as_deref(), selected_file) {
            (Some(_), Some(file)) => format!(
                "{}:{}:{}",
                file.path,
                props.selected_commit.as_deref().unwrap_or(""),
                props.generation
            ),
            _ => String::new(),
        };
        if let (Some(diff), Some(file)) = (props.diff.as_deref(), selected_file) {
            let identity_changed = diff_host.read(cx).identity != diff_identity;
            let dark_changed = diff_host.read(cx).dark != theme.is_dark;
            if identity_changed {
                let count = match props.layout {
                    Layout::Unified => diff.unified.lines.len(),
                    Layout::Split => diff.split.rows.len(),
                };
                let (files, error) = if count == 0 {
                    (Vec::new(), None)
                } else {
                    let patch = patch_for(file, diff);
                    match DiffFile::parse(&patch) {
                        Ok(files) => (files, None),
                        Err(err) => (Vec::new(), Some(err.to_string())),
                    }
                };
                let dark = theme.is_dark;
                diff_host.update(cx, |host, _| {
                    host.identity = diff_identity;
                    host.dark = dark;
                    host.error = error;
                });
                diff_state.update(cx, |state, cx| {
                    state.set_syntax_highlighter(syntax_highlighter(dark), cx);
                    state.set_files(files, cx);
                });
            } else if dark_changed {
                let dark = theme.is_dark;
                diff_host.update(cx, |host, _| {
                    host.dark = dark;
                });
                diff_state.update(cx, |state, cx| {
                    state.set_syntax_highlighter(syntax_highlighter(dark), cx);
                });
            }
            let mode = match props.layout {
                Layout::Unified => DiffMode::Unified,
                Layout::Split => DiffMode::Split,
            };
            if diff_state.read(cx).mode() != mode {
                diff_state.update(cx, |state, cx| state.set_mode(mode, cx));
            }
        }
        let (host_soft_wrap, host_all_lines) = {
            let host = diff_host.read(cx);
            (host.soft_wrap, host.all_lines)
        };
        if let Some(file) = selected_file {
            let edit_sink = sink.clone();
            let action = UiAction::OpenFileEditor {
                machine: props.repo_machine.clone(),
                path: file.path.clone(),
                cwd: props.repo_dir.clone(),
            };
            let wrap_host = diff_host.clone();
            let all_host = diff_host.clone();
            let all_state = diff_state.clone();
            right = right.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .pt(px(11.))
                    .pb(px(8.))
                    .child(status_badge(theme, file.status, file.untracked))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font(mono.clone())
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .truncate()
                                    .child(file.path.clone()),
                            )
                            .when(!file.old_path.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font(mono.clone())
                                        .text_size(px(11.))
                                        .text_color(p.tertiary)
                                        .truncate()
                                        .child(format!("from {}", file.old_path)),
                                )
                            }),
                    )
                    .child(if file.binary {
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(p.inset.to_rgba())
                            .text_size(px(10.5))
                            .text_color(p.secondary)
                            .child("binary")
                    } else {
                        stats(theme, file.added, file.removed, &mono)
                    })
                    .child(toggle_chip(
                        "diff-soft-wrap",
                        "Wrap",
                        host_soft_wrap,
                        !props.loading,
                        theme,
                        move |_window, cx| {
                            wrap_host.update(cx, |host, _| {
                                host.soft_wrap = !host.soft_wrap;
                            });
                            cx.refresh_windows();
                        },
                    ))
                    .child(toggle_chip(
                        "diff-all-lines",
                        "All lines",
                        host_all_lines,
                        !props.loading,
                        theme,
                        move |_window, cx| {
                            all_host.update(cx, |host, _| {
                                host.all_lines = !host.all_lines;
                            });
                            let all = all_host.read(cx).all_lines;
                            all_state.update(cx, |state, cx| {
                                state.set_context_lines(if all { None } else { Some(3) }, cx)
                            });
                            cx.refresh_windows();
                        },
                    ))
                    .child(edit_button(theme, !props.loading, move |window, cx| {
                        emit(&edit_sink, action.clone(), window, cx)
                    })),
            );
        }
        let search = window.use_keyed_state("diff-search-state", cx, |_, _| SearchView::default());
        let results = search_results(
            &props.search_query,
            props.layout,
            props.diff.as_deref(),
            props.search_results.as_deref(),
        );
        let identity = format!(
            "{:?}/{:?}/{:?}/{:?}/{}",
            props.repo_dir,
            props.selected_commit,
            props.selected_file,
            props.layout,
            props.search_query
        );
        let positions = match (path.as_ref(), props.diff.as_deref()) {
            (Some(path), Some(diff)) => search_positions(path, props.layout, diff, &results),
            _ => Vec::new(),
        };
        let scroll_to = search.update(cx, |state, _| {
            if state.identity != identity || state.results != results {
                state.identity = identity;
                state.results = results;
                state.positions = positions;
                state.selected = state.results.next(None, false);
                return state
                    .selected
                    .and_then(|index| state.positions.get(index).cloned().flatten());
            }
            None
        });
        if let Some(position) = scroll_to {
            diff_state.update(cx, |state, cx| state.scroll_to_line(position, cx));
        }
        let input_sink = sink.clone();
        let enter_sink = sink.clone();
        let enter_state = search.clone();
        let enter_diff = diff_state.clone();
        let search_input = text_field(
            Field {
                id: "diff-query".into(),
                label: "",
                value: &props.search_query,
                placeholder: "Find in diff · Enter / Shift+Enter",
                disabled: props.loading,
                autofocus: false,
            },
            window,
            cx,
            move |value, window, cx| {
                emit(&input_sink, UiAction::SetDiffSearchQuery(value), window, cx)
            },
            Some(Rc::new(move |backwards, window, cx| {
                navigate(
                    &enter_state,
                    &enter_diff,
                    backwards,
                    &enter_sink,
                    window,
                    cx,
                )
            })),
        );
        let unified_sink = sink.clone();
        let split_sink = sink.clone();
        let back_sink = sink.clone();
        let back_state = search.clone();
        let back_diff = diff_state.clone();
        let next_sink = sink.clone();
        let next_state = search.clone();
        let next_diff = diff_state.clone();
        let clear_sink = sink.clone();
        let prev_change_state = diff_state.clone();
        let next_change_state = diff_state.clone();
        let search_state = search.read(cx);
        let has_matches = !search_state.results.matches.is_empty();
        let has_changes = props.diff.as_deref().is_some_and(|diff| {
            diff.unified
                .lines
                .iter()
                .any(|line| matches!(line.kind, LineKind::Added | LineKind::Removed))
        });
        right = right.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .pb(px(8.))
                .child(
                    segmented(theme)
                        .child(segment(
                            "diff-unified",
                            "Unified",
                            props.layout == Layout::Unified,
                            true,
                            theme,
                            move |window, cx| {
                                emit(
                                    &unified_sink,
                                    UiAction::SetDiffLayout(Layout::Unified),
                                    window,
                                    cx,
                                )
                            },
                        ))
                        .child(segment(
                            "diff-split",
                            "Split",
                            props.layout == Layout::Split,
                            true,
                            theme,
                            move |window, cx| {
                                emit(
                                    &split_sink,
                                    UiAction::SetDiffLayout(Layout::Split),
                                    window,
                                    cx,
                                )
                            },
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .flex_shrink_0()
                        .child(icon_control(
                            "diff-prev-change",
                            Icon::ChevronLeft,
                            "Previous change",
                            has_changes,
                            false,
                            theme,
                            move |_window, cx| {
                                prev_change_state.update(cx, |state, cx| {
                                    state.previous_change(cx);
                                });
                                cx.refresh_windows();
                            },
                        ))
                        .child(icon_control(
                            "diff-next-change",
                            Icon::ChevronRight,
                            "Next change",
                            has_changes,
                            false,
                            theme,
                            move |_window, cx| {
                                next_change_state.update(cx, |state, cx| {
                                    state.next_change(cx);
                                });
                                cx.refresh_windows();
                            },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(100.))
                        .max_w(px(220.))
                        .child(search_input),
                )
                .when(!props.search_query.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(p.inset.to_rgba())
                            .text_size(px(10.5))
                            .font(mono.clone())
                            .text_color(p.secondary)
                            .child(count_label(&search_state.results, search_state.selected)),
                    )
                })
                .child(icon_control(
                    "diff-search-prev",
                    Icon::ChevronUp,
                    "Previous",
                    has_matches,
                    false,
                    theme,
                    move |window, cx| {
                        navigate(&back_state, &back_diff, true, &back_sink, window, cx)
                    },
                ))
                .child(icon_control(
                    "diff-search-next",
                    Icon::ChevronDown,
                    "Next",
                    has_matches,
                    false,
                    theme,
                    move |window, cx| {
                        navigate(&next_state, &next_diff, false, &next_sink, window, cx)
                    },
                ))
                .child(icon_control(
                    "diff-search-clear",
                    Icon::X,
                    "Clear",
                    !props.search_query.is_empty(),
                    false,
                    theme,
                    move |window, cx| {
                        emit(
                            &clear_sink,
                            UiAction::SetDiffSearchQuery(String::new()),
                            window,
                            cx,
                        )
                    },
                )),
        );
        let span_highlights: Vec<DiffSpanHighlight> = search_state
            .positions
            .iter()
            .enumerate()
            .filter_map(|(index, position)| {
                let position = position.clone()?;
                let hit = search_state.results.matches.get(index)?;
                let active = search_state.selected == Some(index);
                let background = if active {
                    p.warning.alpha(0.45)
                } else {
                    p.warning.alpha(0.22)
                };
                Some(
                    DiffSpanHighlight::new(position, hit.range.clone())
                        .with_background(gpui::Hsla::from(background))
                        .with_foreground(gpui::Hsla::from(p.text)),
                )
            })
            .collect();
        if let Some(diff) = &props.diff {
            if !diff.notice.is_empty() {
                right = right.child(notice(theme, Icon::TriangleAlert, &diff.notice, p.warning));
            }
            if diff.simplified {
                right = right.child(plain_notice(
                    theme,
                    "Large edit: simplified alignment; all text is retained.",
                ));
            }
            if let Some(error) = diff_host.read(cx).error.clone() {
                right = right.child(notice(
                    theme,
                    Icon::TriangleAlert,
                    &format!("Diff could not be displayed: {error}"),
                    p.danger,
                ));
            } else {
                let count = match props.layout {
                    Layout::Unified => diff.unified.lines.len(),
                    Layout::Split => diff.split.rows.len(),
                };
                if count == 0 {
                    right = right.child(empty_state(
                        theme,
                        Icon::File,
                        p.secondary,
                        "No text diff",
                        "This file has no displayable text changes.",
                    ));
                } else if let Some(path) = path.as_ref() {
                    let mut decorations = Vec::new();
                    if let Some(index) = search_state.selected
                        && let Some(position) = search_state.positions.get(index).cloned().flatten()
                    {
                        decorations.push(
                            DiffDecoration::new(DiffLineRange::new(
                                position.path().clone(),
                                position.side(),
                                position.line(),
                                position.line(),
                            ))
                            .with_background(gpui::Hsla::from(p.warning.alpha(0.10))),
                        );
                    }
                    let mut copy_lines: HashMap<DiffLinePosition, SharedString> = HashMap::new();
                    for line in &diff.unified.lines {
                        if copy_lines.len() >= 4000 {
                            break;
                        }
                        let position = match line.kind {
                            LineKind::Added => line.new_number.map(|number| {
                                DiffLinePosition::new(path.clone(), DiffSide::Modified, number)
                            }),
                            LineKind::Removed => line.old_number.map(|number| {
                                DiffLinePosition::new(path.clone(), DiffSide::Original, number)
                            }),
                            _ => None,
                        };
                        if let Some(position) = position {
                            copy_lines
                                .entry(position)
                                .or_insert_with(|| SharedString::from(line.text.clone()));
                        }
                    }
                    let markers: Vec<DiffGutterMarker> = copy_lines
                        .keys()
                        .map(|position| {
                            let side = match position.side() {
                                DiffSide::Original => "old",
                                DiffSide::Modified => "new",
                            };
                            DiffGutterMarker::new(
                                format!(
                                    "diff-copy-line-{}-{side}-{}",
                                    position.path(),
                                    position.line()
                                ),
                                position.clone(),
                            )
                            .with_label("Copy line")
                        })
                        .collect();
                    let marker_lines = Rc::new(copy_lines);
                    let marker_sink = sink.clone();
                    let marker_tint = p.tertiary;
                    let marker_hover = p.hover;
                    let marker_text = p.text;
                    let marker_focus = p.focus;
                    let diff_view = ComponentDiff::new(&diff_state)
                        .header_visible(false)
                        .sticky_header(false)
                        .hunk_separator(DiffHunkSeparator::Simple)
                        .soft_wrap(host_soft_wrap)
                        .hover_highlight(DiffHoverHighlight::Line)
                        .span_highlights(span_highlights)
                        .decorations(decorations)
                        .gutter_markers(markers)
                        .render_gutter_marker(move |marker, _window, _cx| {
                            let position = marker.position().clone();
                            let line = marker_lines.get(&position).cloned().unwrap_or_default();
                            let sink = marker_sink.clone();
                            div()
                                .id(marker.id().clone())
                                .role(gpui::Role::Button)
                                .aria_label(marker.label().clone())
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(18.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_color(marker_tint)
                                .hover(move |d| {
                                    d.bg(gpui::Hsla::from(marker_hover)).text_color(marker_text)
                                })
                                .focus_visible(move |d| d.border_1().border_color(marker_focus))
                                .child(Icon::Copy.svg(marker_tint).size(px(11.)))
                                .on_click(move |_, window, cx| {
                                    emit(&sink, UiAction::CopyText(line.to_string()), window, cx);
                                })
                        })
                        .border_0()
                        .bg(p.content.to_rgba());
                    right = right.child(div().flex().flex_1().min_h_0().min_w_0().child(diff_view));
                }
            }
        } else if props.loading || props.diff_loading {
            right = right.child(loading_state(theme, "Loading diff…"));
        } else {
            right = right.child(empty_state(
                theme,
                Icon::File,
                p.secondary,
                "Diff not loaded",
                "Select a file or refresh to try again.",
            ));
        }
    }
    fade(
        panel.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(sidebar(props, sink, now))
                .child(right),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_recover_from_stale_file_query_and_layout_results() {
        let diff = Diff::from_text(&herdr_git_diff::Text {
            old: "before\n".into(),
            new: "AFTER\n".into(),
            ..Default::default()
        })
        .unwrap();
        let old_results = Search::new("before", SearchOptions::default())
            .unwrap()
            .unified(&diff.unified);
        let after = search_results("after", Layout::Unified, Some(&diff), Some(&old_results));
        assert_eq!(after.matches.len(), 1);
        assert_eq!(after.matches[0].row, 1);
        let split = search_results("after", Layout::Split, Some(&diff), Some(&after));
        assert_eq!(split.matches.len(), 1);
        assert_eq!(split.matches[0].side, Side::New);
        assert!(
            search_results("", Layout::Split, Some(&diff), Some(&split))
                .matches
                .is_empty()
        );
        assert!(
            search_results("after", Layout::Split, None, Some(&split))
                .matches
                .is_empty()
        );
        assert!(!query_matches("After", "AFTER"));
        assert!(query_matches("after", "AFTER"));
    }

    #[test]
    fn history_is_limited_and_hash_truncation_is_unicode_safe() {
        let commits = vec![
            Commit {
                hash: "abcdef123456".into(),
                subject: "修复".into(),
                author: "A".into(),
                time: 0
            };
            105
        ];
        assert_eq!(history(&commits).count(), 100);
        assert_eq!(commit_label(&commits[0]), "abcdef12 · 修复 · A");
        let strange = Commit {
            hash: "界界界界界界界界界".into(),
            ..Default::default()
        };
        assert!(commit_label(&strange).starts_with("界界界界界界界界 ·"));
        assert_eq!(
            [
                Status::Modified,
                Status::Added,
                Status::Deleted,
                Status::Renamed,
                Status::Untracked
            ]
            .map(status_label),
            ["M", "A", "D", "R", "?"]
        );
    }
    #[test]
    fn patches_round_trip_through_the_diff_component_parser() {
        let make = |old: &str, new: &str, file: GitFile| {
            let diff = Diff::from_text(&herdr_git_diff::Text {
                old: old.into(),
                new: new.into(),
                ..Default::default()
            })
            .unwrap();
            let patch = patch_for(&file, &diff);
            let files = DiffFile::parse(&patch).expect("patch parses");
            assert!(!files.is_empty());
            (diff, patch, files)
        };
        let added = make(
            "",
            "a\nb\n",
            GitFile {
                path: "new.txt".into(),
                status: Status::Added,
                ..Default::default()
            },
        );
        assert!(added.1.contains("--- /dev/null"));
        assert_eq!(
            line_position(
                &"new.txt".into(),
                Layout::Unified,
                &added.0,
                &SearchMatch {
                    row: 0,
                    side: Side::Unified,
                    range: 0..1
                }
            ),
            Some(DiffLinePosition::new("new.txt", DiffSide::Modified, 1))
        );
        let modified = make(
            "one\ntwo\nthree\n",
            "one\n2\nthree\n",
            GitFile {
                path: "file.rs".into(),
                ..Default::default()
            },
        );
        assert_eq!(modified.2[0].additions(), 1);
        assert_eq!(modified.2[0].deletions(), 1);
        let removed_row = modified
            .0
            .unified
            .lines
            .iter()
            .position(|line| line.kind == LineKind::Removed)
            .unwrap();
        assert_eq!(
            line_position(
                &"file.rs".into(),
                Layout::Unified,
                &modified.0,
                &SearchMatch {
                    row: removed_row,
                    side: Side::Unified,
                    range: 0..1
                }
            ),
            Some(DiffLinePosition::new("file.rs", DiffSide::Original, 2))
        );
        let deleted = make(
            "gone\n",
            "",
            GitFile {
                path: "old.txt".into(),
                status: Status::Deleted,
                ..Default::default()
            },
        );
        assert!(deleted.1.contains("+++ /dev/null"));
        assert_eq!(deleted.2[0].deletions(), 1);
        // Unterminated final lines keep their marker through the round-trip.
        let no_newline = make(
            "keep\nlast",
            "keep\nlast",
            GitFile {
                path: "none.txt".into(),
                ..Default::default()
            },
        );
        assert!(no_newline.1.contains("\\ No newline at end of file"));
        // An untracked empty file has no lines and must not emit an empty hunk.
        let empty_diff = Diff::from_text(&herdr_git_diff::Text::default()).unwrap();
        let empty_patch = patch_for(
            &GitFile {
                path: "empty.html".into(),
                status: Status::Untracked,
                untracked: true,
                ..Default::default()
            },
            &empty_diff,
        );
        assert!(!empty_patch.contains("@@"));
        // A non-empty untracked file parses as an added file.
        let untracked = make(
            "",
            "<html>\n</html>\n",
            GitFile {
                path: "docs/agent-tree-sidebar.html".into(),
                status: Status::Untracked,
                untracked: true,
                ..Default::default()
            },
        );
        assert!(untracked.1.contains("--- /dev/null"));
        assert_eq!(untracked.2[0].additions(), 2);
    }
    #[test]
    fn search_counts_and_navigation_wrap() {
        let results = SearchResults {
            matches: vec![herdr_git_diff::SearchMatch {
                row: 8,
                side: Side::Unified,
                range: 0..1,
            }],
            truncated: true,
        };
        assert_eq!(count_label(&results, None), "0 / 1+");
        assert_eq!(count_label(&results, Some(8)), "0 / 1+");
        assert_eq!(results.next(Some(0), true), Some(0));
        assert_eq!(count_label(&results, Some(0)), "1 / 1+");
        assert_eq!(count_label(&SearchResults::default(), None), "0 / 0");
    }
    #[test]
    fn commit_metadata_is_compact_and_relative() {
        assert_eq!(short_hash("abcdef123456"), "abcdef1");
        assert_eq!(short_hash("界界界界界界界界"), "界界界界界界界");
        assert_eq!(relative_time(0, 1_000_000), "");
        assert_eq!(relative_time(1_000_000, 1_000_030), "just now");
        assert_eq!(relative_time(1_000_000, 1_000_060), "1m ago");
        assert_eq!(relative_time(1_000_000, 1_003_600), "1h ago");
        assert_eq!(relative_time(1_000_000, 1_086_400), "1d ago");
        assert_eq!(relative_time(1_000_000, 1_000_000 + 90 * 86_400), "3mo ago");
        assert_eq!(relative_time(1_000_000, 1_000_000 + 400 * 86_400), "1y ago");
        // Future timestamps clamp to "just now" rather than producing a negative age.
        assert_eq!(relative_time(2_000_000, 1_000_000), "just now");
    }
    #[test]
    fn panel_width_is_clamped() {
        assert_eq!(clamp_width(DEFAULT_WIDTH), DEFAULT_WIDTH);
        assert_eq!(clamp_width(10.), MIN_WIDTH);
        assert_eq!(clamp_width(5000.), MAX_WIDTH);
        assert_eq!(clamp_width(f32::NAN), DEFAULT_WIDTH);
    }
}
