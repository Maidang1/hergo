//! Read-only working tree/history browser with virtualized, searchable diff rows.
use crate::{
    settings::{Field, button, column, control, heading, muted, row, text_field},
    state::{ChangesProps, UiAction, UiCommandSink, UiTheme, emit},
};
use gpui::{
    AnyElement, App, Entity, FontStyle, FontWeight, HighlightStyle, ListHorizontalSizingBehavior,
    ScrollStrategy, StyledText, UniformListScrollHandle, Window, div, prelude::*, px,
};
use herdr_git_diff::{
    Commit, Diff, DiffLine, HighlightSpan, HighlightedDiff, Layout, LineKind, MAX_COMMITS, Search,
    SearchOptions, SearchResults, Side, Status,
};
use std::{collections::BTreeMap, ops::Range, rc::Rc};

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
fn line_spans<'a>(
    line: &DiffLine,
    side: Side,
    highlighted: Option<&'a HighlightedDiff>,
) -> &'a [HighlightSpan] {
    let Some(highlighted) = highlighted else {
        return &[];
    };
    let old = side == Side::Old || side == Side::Unified && line.kind == LineKind::Removed;
    let number = if old {
        line.old_number
    } else {
        line.new_number
    };
    let source = if old {
        &highlighted.old
    } else {
        &highlighted.new
    };
    number
        .and_then(|n| n.checked_sub(1))
        .and_then(|n| source.lines.get(n))
        .map_or(&[], Vec::as_slice)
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

/// Split overlapping syntax and search spans into ordered, non-overlapping UTF-8
/// ranges, as StyledText requires. Bad/stale spans degrade to plain text.
fn highlights(
    text: &str,
    syntax: &[HighlightSpan],
    matches: &[(Range<usize>, bool)],
    theme: &UiTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut boundaries = vec![0, text.len()];
    for range in syntax
        .iter()
        .map(|span| &span.range)
        .chain(matches.iter().map(|(range, _)| range))
    {
        if valid_range(text, range) {
            boundaries.extend([range.start, range.end]);
        }
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut syntax = syntax
        .iter()
        .filter(|span| valid_range(text, &span.range))
        .collect::<Vec<_>>();
    syntax.sort_by_key(|span| span.range.start);
    let mut syntax = syntax.into_iter().peekable();
    let mut matches = matches
        .iter()
        .filter(|(hit, _)| valid_range(text, hit))
        .collect::<Vec<_>>();
    matches.sort_by_key(|(hit, _)| hit.start);
    let mut matches = matches.into_iter().peekable();
    boundaries
        .windows(2)
        .filter_map(|pair| {
            let range = pair[0]..pair[1];
            if range.is_empty() {
                return None;
            }
            let mut style = HighlightStyle::default();
            while syntax
                .peek()
                .is_some_and(|span| span.range.end <= range.start)
            {
                syntax.next();
            }
            if let Some(span) = syntax
                .peek()
                .filter(|span| span.range.start <= range.start && span.range.end >= range.end)
            {
                style.color = Some(gpui::rgba(u32::from_be_bytes(span.foreground)).into());
                style.font_weight = span.bold.then_some(FontWeight::BOLD);
                style.font_style = span.italic.then_some(FontStyle::Italic);
                if span.underline {
                    style.underline = Some(gpui::UnderlineStyle {
                        thickness: px(1.),
                        color: style.color,
                        wavy: false,
                    });
                }
            }
            while matches
                .peek()
                .is_some_and(|(hit, _)| hit.end <= range.start)
            {
                matches.next();
            }
            if let Some((_, active)) = matches
                .peek()
                .filter(|(hit, _)| hit.start <= range.start && hit.end >= range.end)
            {
                style.background_color = Some(
                    if *active {
                        theme.palette.warning.alpha(0.45)
                    } else {
                        theme.palette.warning.alpha(0.22)
                    }
                    .into(),
                );
                style.color = Some(theme.palette.text.into());
                style.font_weight = Some(FontWeight::BOLD);
            }
            Some((range, style))
        })
        .collect()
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
    matches_by_row: BTreeMap<usize, Vec<usize>>,
    identity: String,
    scroll: UniformListScrollHandle,
}
fn navigate(
    state: &Entity<SearchView>,
    backwards: bool,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) {
    state.update(cx, |state, cx| {
        state.selected = state.results.next(state.selected, backwards);
        if let Some(found) = state
            .selected
            .and_then(|index| state.results.matches.get(index))
        {
            state
                .scroll
                .scroll_to_item(found.row, ScrollStrategy::Center);
        }
        cx.notify();
    });
    emit(sink, UiAction::StepDiffSearch(backwards), window, cx);
}

fn cell(
    props: &ChangesProps,
    line: &DiffLine,
    index: usize,
    side: Side,
    search: &SearchView,
) -> AnyElement {
    let theme = &props.theme;
    let (sign, color) = match line.kind {
        LineKind::Added => ("+", theme.palette.success),
        LineKind::Removed => ("−", theme.palette.danger),
        LineKind::Hunk | LineKind::Metadata => (" ", theme.palette.accent),
        LineKind::Context => (" ", theme.palette.secondary),
    };
    let hits: Vec<_> = search
        .matches_by_row
        .get(&index)
        .into_iter()
        .flatten()
        .filter_map(|&n| {
            search
                .results
                .matches
                .get(n)
                .filter(|hit| hit.side == side)
                .map(|hit| (hit.range.clone(), search.selected == Some(n)))
        })
        .collect();
    let old = line.old_number.map_or_else(String::new, |n| n.to_string());
    let new = line.new_number.map_or_else(String::new, |n| n.to_string());
    let numbers = if side == Side::Unified {
        format!("{old:>5} {new:>5}")
    } else if side == Side::Old {
        format!("{old:>5}")
    } else {
        format!("{new:>5}")
    };
    let text = StyledText::new(line.text.clone()).with_highlights(highlights(
        &line.text,
        line_spans(line, side, props.highlighted.as_deref()),
        &hits,
        theme,
    ));
    row()
        .gap_0()
        .h(px(24.))
        .min_w_0()
        .whitespace_nowrap()
        .when(
            matches!(line.kind, LineKind::Added | LineKind::Removed),
            |el| el.bg(color.alpha(0.10).to_rgba()),
        )
        .when(hits.iter().any(|(_, active)| *active), |el| {
            el.bg(theme.palette.warning.alpha(0.14).to_rgba())
        })
        .child(
            div()
                .px_2()
                .flex_shrink_0()
                .text_color(theme.palette.tertiary)
                .child(numbers),
        )
        .child(
            div()
                .w(px(16.))
                .flex_shrink_0()
                .text_color(color)
                .child(sign),
        )
        .child(div().child(text))
        .when(line.no_newline, |el| {
            el.child(muted(theme, "  ↵ No newline").px_2())
        })
        .into_any_element()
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
    let mut panel = column()
        .id("changes-panel")
        .gap_2()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_3()
        .bg(theme.palette.content.to_rgba())
        .text_color(theme.palette.text)
        .text_size(px(13.))
        .border_l_1()
        .border_color(theme.palette.border)
        .child(
            row()
                .justify_between()
                .child(heading("Changes"))
                .child(button(
                    "changes-refresh",
                    "Refresh",
                    theme,
                    sink,
                    UiAction::RefreshChanges,
                    !props.loading,
                ))
                .child(button(
                    "changes-close",
                    "Close",
                    theme,
                    sink,
                    UiAction::CloseChanges,
                    true,
                )),
        );
    let fade = |panel: gpui::Stateful<gpui::Div>| {
        crate::motion::enter_fade(panel, "changes-panel-enter", crate::motion::DRAWER_ENTER)
            .into_any_element()
    };
    if let Some(repo) = props.repo_dir.as_ref().filter(|repo| !repo.is_empty()) {
        let label = match props.repo_machine.as_deref() {
            Some(machine) if !machine.is_empty() => format!("{machine} · {repo}"),
            _ => repo.clone(),
        };
        panel = panel.child(muted(theme, label).truncate());
    } else {
        return fade(panel.child(muted(theme, "Select a workspace with a Git repository.")));
    }
    let history_rows = history(&props.commits).enumerate().map(|(index, commit)| {
        button(
            format!("changes-commit-{index}"),
            commit_label(commit),
            theme,
            sink,
            UiAction::SelectDiffCommit(Some(commit.hash.clone())),
            !props.loading,
        )
        .w_full()
        .when(props.selected_commit.as_ref() == Some(&commit.hash), |el| {
            el.bg(theme.palette.selected.to_rgba())
        })
    });
    panel = panel.child(
        column()
            .gap_1()
            .child(
                button(
                    "changes-working-tree",
                    "Working tree",
                    theme,
                    sink,
                    UiAction::SelectDiffCommit(None),
                    !props.loading,
                )
                .when(props.selected_commit.is_none(), |el| {
                    el.bg(theme.palette.selected.to_rgba())
                }),
            )
            .child(
                column()
                    .id("changes-history")
                    .max_h(px(112.))
                    .overflow_y_scroll()
                    .gap_1()
                    .child(muted(
                        theme,
                        format!(
                            "Recent history · {} commits",
                            props.commits.len().min(MAX_COMMITS)
                        ),
                    ))
                    .children(history_rows),
            ),
    );
    if props.loading {
        panel = panel.child(crate::motion::loading_row(
            theme.palette.secondary,
            theme.palette.secondary,
            "Loading changes…",
        ));
    }
    if let Some(error) = &props.error {
        return fade(
            panel
                .child(muted(theme, error.clone()).text_color(theme.palette.danger))
                .child(button(
                    "changes-retry",
                    "Retry",
                    theme,
                    sink,
                    UiAction::RefreshChanges,
                    !props.loading,
                )),
        );
    }
    if props.changes.files.is_empty() {
        return fade(if props.loading {
            panel.child(crate::motion::loading_row(
                theme.palette.secondary,
                theme.palette.secondary,
                "Reading repository…",
            ))
        } else {
            panel.child(muted(
                theme,
                if props.selected_commit.is_some() {
                    "This commit has no file changes."
                } else {
                    "Working tree is clean."
                },
            ))
        });
    }
    let files = column()
        .id("changes-files")
        .w(px(210.))
        .flex_shrink_0()
        .h_full()
        .overflow_y_scroll()
        .gap_1()
        .children(props.changes.files.iter().enumerate().map(|(index, file)| {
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
            button(
                format!("changes-file-{index}"),
                label,
                theme,
                sink,
                UiAction::SelectDiffFile(file.path.clone()),
                !props.loading,
            )
            .w_full()
            .when(props.selected_file.as_ref() == Some(&file.path), |el| {
                el.bg(theme.palette.selected.to_rgba())
            })
        }));
    let mut viewer = column()
        .flex_1()
        .h_full()
        .min_w_0()
        .min_h_0()
        .gap_2()
        .child(
            row()
                .child(
                    button(
                        "diff-unified",
                        "Unified",
                        theme,
                        sink,
                        UiAction::SetDiffLayout(Layout::Unified),
                        true,
                    )
                    .when(props.layout == Layout::Unified, |el| {
                        el.bg(theme.palette.selected.to_rgba())
                    }),
                )
                .child(
                    button(
                        "diff-split",
                        "Split",
                        theme,
                        sink,
                        UiAction::SetDiffLayout(Layout::Split),
                        true,
                    )
                    .when(props.layout == Layout::Split, |el| {
                        el.bg(theme.palette.selected.to_rgba())
                    }),
                )
                .child(button(
                    "diff-edit-file",
                    "Edit file…",
                    theme,
                    sink,
                    UiAction::OpenFileEditor {
                        machine: props.repo_machine.clone(),
                        path: props.selected_file.clone().unwrap_or_default(),
                        cwd: props.repo_dir.clone(),
                    },
                    props.selected_file.is_some(),
                )),
        );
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
    search.update(cx, |state, _| {
        if state.identity != identity || state.results != results {
            state.identity = identity;
            state.results = results;
            state.matches_by_row.clear();
            for (index, hit) in state.results.matches.iter().enumerate() {
                state.matches_by_row.entry(hit.row).or_default().push(index);
            }
            state.selected = state.results.next(None, false);
            if let Some(hit) = state
                .selected
                .and_then(|index| state.results.matches.get(index))
            {
                state.scroll.scroll_to_item(hit.row, ScrollStrategy::Center);
            }
        }
    });
    let target = sink.clone();
    let enter_sink = sink.clone();
    let enter_state = search.clone();
    let search_input = text_field(
        Field {
            id: "diff-query".into(),
            label: "Find in diff",
            value: &props.search_query,
            placeholder: "Search text · Enter / Shift+Enter",
            disabled: props.loading,
            autofocus: false,
        },
        window,
        cx,
        move |value, window, cx| emit(&target, UiAction::SetDiffSearchQuery(value), window, cx),
        Some(Rc::new(move |backwards, window, cx| {
            navigate(&enter_state, backwards, &enter_sink, window, cx)
        })),
    );
    let back_state = search.clone();
    let back_sink = sink.clone();
    let next_state = search.clone();
    let next_sink = sink.clone();
    let search_state = search.read(cx);
    let has_matches = !search_state.results.matches.is_empty();
    viewer = viewer.child(search_input).child(
        row()
            .child(control(
                "diff-search-prev",
                "Previous",
                theme,
                has_matches,
                move |window, cx| navigate(&back_state, true, &back_sink, window, cx),
            ))
            .child(control(
                "diff-search-next",
                "Next",
                theme,
                has_matches,
                move |window, cx| navigate(&next_state, false, &next_sink, window, cx),
            ))
            .child(muted(
                theme,
                count_label(&search_state.results, search_state.selected),
            ))
            .child(button(
                "diff-search-clear",
                "Clear",
                theme,
                sink,
                UiAction::SetDiffSearchQuery(String::new()),
                !props.search_query.is_empty(),
            )),
    );
    if let Some(diff) = &props.diff {
        if !diff.notice.is_empty() {
            viewer = viewer.child(muted(theme, diff.notice.clone()));
        }
        if diff.simplified {
            viewer = viewer.child(muted(
                theme,
                "Large edit: simplified alignment; all text is retained.",
            ));
        }
        if props
            .highlighted
            .as_ref()
            .is_some_and(|h| h.old.truncated || h.new.truncated)
        {
            viewer = viewer.child(muted(
                theme,
                "Some lines are displayed without syntax colors.",
            ));
        }
        let count = match props.layout {
            Layout::Unified => diff.unified.lines.len(),
            Layout::Split => diff.split.rows.len(),
        };
        if count == 0 {
            viewer = viewer.child(muted(theme, "No text diff is available for this file."));
        } else {
            let owned = Rc::new(props.clone());
            let scroll = search.read(cx).scroll.clone();
            let list = gpui::uniform_list("diff-lines", count, move |range, _, cx| {
                let state = search.read(cx);
                let diff = owned
                    .diff
                    .as_ref()
                    .expect("diff was checked before building rows");
                range
                    .map(|index| match owned.layout {
                        Layout::Unified => cell(
                            &owned,
                            &diff.unified.lines[index],
                            index,
                            Side::Unified,
                            state,
                        ),
                        Layout::Split => {
                            let split = &diff.split.rows[index];
                            if let Some(header) = &split.header {
                                return cell(
                                    &owned,
                                    &DiffLine {
                                        kind: LineKind::Hunk,
                                        old_number: None,
                                        new_number: None,
                                        text: header.clone(),
                                        no_newline: false,
                                    },
                                    index,
                                    Side::Unified,
                                    state,
                                );
                            }
                            row()
                                .h(px(24.))
                                .gap_0()
                                .min_w(px(800.))
                                .children(
                                    [
                                        (Side::Old, split.left.as_ref()),
                                        (Side::New, split.right.as_ref()),
                                    ]
                                    .into_iter()
                                    .map(|(side, line)| {
                                        div()
                                            .flex_1()
                                            .min_w(px(400.))
                                            .border_r_1()
                                            .border_color(owned.theme.palette.border)
                                            .when_some(line, |el, line| {
                                                el.child(cell(&owned, line, index, side, state))
                                            })
                                    }),
                                )
                                .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(&scroll)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .flex_1()
            .min_h_0()
            .font_family("monospace")
            .text_size(px(12.));
            viewer = viewer.child(list);
        }
    } else if props.loading {
        viewer = viewer.child(crate::motion::loading_row(
            theme.palette.secondary,
            theme.palette.secondary,
            "Loading diff…",
        ));
    } else {
        viewer = viewer.child(muted(
            theme,
            if props.selected_file.is_some() {
                "Diff not loaded. Refresh to retry."
            } else {
                "Select a file to inspect its changes."
            },
        ));
    }
    fade(
        panel.child(
            row()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(files)
                .child(viewer),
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
    fn syntax_and_search_ranges_are_nonoverlapping_and_utf8_safe() {
        let text = "a界b";
        let syntax = vec![HighlightSpan {
            range: 0..5,
            foreground: [1, 2, 3, 255],
            bold: false,
            italic: true,
            underline: false,
        }];
        let spans = highlights(
            text,
            &syntax,
            &[(1..4, true), (2..3, false), (8..9, false)],
            &UiTheme::default(),
        );
        assert_eq!(
            spans.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(),
            vec![0..1, 1..4, 4..5]
        );
        assert!(spans[1].1.background_color.is_some());
        assert_eq!(spans[0].1.font_style, Some(FontStyle::Italic));
    }
    #[test]
    fn removed_lines_use_old_document_line_numbers() {
        let span = HighlightSpan {
            range: 0..1,
            foreground: [1, 1, 1, 255],
            bold: false,
            italic: false,
            underline: false,
        };
        let diff = HighlightedDiff {
            old: herdr_git_diff::HighlightedText {
                lines: vec![vec![span]],
                truncated: false,
            },
            ..Default::default()
        };
        let line = DiffLine {
            kind: LineKind::Removed,
            old_number: Some(1),
            new_number: None,
            text: "x".into(),
            no_newline: false,
        };
        assert_eq!(line_spans(&line, Side::Unified, Some(&diff)).len(), 1);
        assert!(line_spans(&line, Side::New, Some(&diff)).is_empty());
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
}
