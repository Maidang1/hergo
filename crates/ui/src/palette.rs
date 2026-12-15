//! Fuzzy command search, with a real text input and local keyboard selection.
use crate::{
    chrome::icon_button,
    state::{PaletteItem, PaletteProps, UiAction, UiCommandSink, emit},
};
use gpui::{
    AnyElement, App, Entity, FocusHandle, ScrollHandle, Subscription, Window, div, prelude::*, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use herdr_design::Icon;

/// Subsequence score. Consecutive letters and word starts outrank scattered matches.
/// Character indexing deliberately avoids byte offsets so non-ASCII commands work.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i64> {
    let query: Vec<char> = query.trim().to_lowercase().chars().collect();
    let text: Vec<char> = candidate.to_lowercase().chars().collect();
    if query.is_empty() {
        return Some(0);
    }
    if query.len() > text.len() {
        return None;
    }
    let mut previous: Vec<Option<i64>> = vec![None; text.len()];
    for (qi, letter) in query.iter().enumerate() {
        let mut row = vec![None; text.len()];
        let mut best_prefix: Option<i64> = None;
        for (i, ch) in text.iter().enumerate() {
            if i > 0
                && let Some(score) = previous[i - 1]
            {
                let score = score + i as i64 - 1;
                best_prefix = Some(best_prefix.map_or(score, |best| best.max(score)));
            }
            if letter != ch {
                continue;
            }
            let boundary = i == 0 || !text[i - 1].is_alphanumeric();
            let bonus = 10 + if boundary { 16 } else { 0 };
            row[i] = if qi == 0 {
                Some(bonus - i as i64)
            } else {
                let scattered = best_prefix.map(|score| score - i as i64);
                let adjacent = i
                    .checked_sub(1)
                    .and_then(|j| previous[j])
                    .map(|score| score + 20);
                scattered
                    .into_iter()
                    .chain(adjacent)
                    .max()
                    .map(|score| score + bonus)
            };
        }
        previous = row;
    }
    previous.into_iter().flatten().max().map(|score| {
        score
            + if query == text {
                100
            } else if text.starts_with(&query) {
                30
            } else {
                0
            }
            - (text.len() - query.len()) as i64
    })
}

/// Original order breaks ties; every query word must match at least one field.
pub fn filtered_items<'a>(items: &'a [PaletteItem], query: &str) -> Vec<&'a PaletteItem> {
    let tokens: Vec<_> = query.split_whitespace().collect();
    let mut scored: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let mut score = 0;
            for token in &tokens {
                score += [
                    (item.title.as_str(), 3),
                    (item.category.as_str(), 1),
                    (item.subtitle.as_str(), 1),
                    (item.keywords.as_str(), 1),
                    (item.shortcut.as_str(), 1),
                ]
                .into_iter()
                .filter_map(|(text, weight)| fuzzy_score(token, text).map(|s| s + 100 * weight))
                .max()?;
            }
            Some((index, score, item))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(_, _, item)| item).collect()
}

fn selection_after_step(selected: usize, len: usize, down: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let selected = selected.min(len - 1);
    if down {
        (selected + 1) % len
    } else if selected == 0 {
        len - 1
    } else {
        selected - 1
    }
}

struct PaletteState {
    input: Entity<InputState>,
    selected: usize,
    external_query: String,
    external_selected: usize,
    previous_focus: Option<FocusHandle>,
    items: Vec<PaletteItem>,
    sink: UiCommandSink,
    scroll: ScrollHandle,
    _input_subscription: Subscription,
}

fn close(sink: &UiCommandSink, focus: Option<&FocusHandle>, window: &mut Window, cx: &mut App) {
    if let Some(focus) = focus {
        focus.focus(window, cx);
    }
    emit(sink, UiAction::ClosePalette, window, cx);
}

pub fn render(
    props: &PaletteProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let p = props.theme.palette;
    let state = window.use_keyed_state("command-palette-state", cx, |window, cx| {
        let previous_focus = window.focused(cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search commands…")
                .default_value(props.query.clone())
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut PaletteState, input, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.selected = 0;
                    this.scroll.scroll_to_item(0);
                    emit(
                        &this.sink,
                        UiAction::SetPaletteQuery(input.read(cx).value().to_string()),
                        window,
                        cx,
                    );
                    cx.notify();
                }
            },
        );
        input.update(cx, |input, cx| input.focus(window, cx));
        PaletteState {
            input,
            selected: props.selected,
            external_query: props.query.clone(),
            external_selected: props.selected,
            previous_focus,
            items: props.items.clone(),
            sink: sink.clone(),
            scroll: ScrollHandle::new(),
            _input_subscription: subscription,
        }
    });
    state.update(cx, |state, cx| {
        state.items.clone_from(&props.items);
        state.sink = sink.clone();
        if state.external_query != props.query {
            state.external_query.clone_from(&props.query);
            if state.input.read(cx).value().as_ref() != props.query {
                state.input.update(cx, |input, cx| {
                    input.set_value(props.query.clone(), window, cx)
                });
            }
            state.selected = 0;
        }
        if state.external_selected != props.selected {
            state.external_selected = props.selected;
            state.selected = props.selected;
        }
    });
    let current = state.read(cx);
    let query = current.input.read(cx).value().to_string();
    let items = filtered_items(&props.items, &query);
    let selected = current.selected.min(items.len().saturating_sub(1));
    let input = current.input.clone();
    let scroll = current.scroll.clone();
    let previous_focus = current.previous_focus.clone();
    let mut results = div()
        .id("palette-results")
        .flex()
        .flex_col()
        .max_h(px(360.))
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .p(px(6.));
    for (index, item) in items.iter().enumerate() {
        let id = item.id.clone();
        let execute_sink = sink.clone();
        let previous_focus = previous_focus.clone();
        results = results.child(
            div()
                .id(("palette-command", index))
                .role(gpui::Role::ListBoxOption)
                .aria_label(item.title.clone())
                .aria_selected(index == selected)
                .when(index == selected, |d| d.aria_active_descendant())
                .flex()
                .items_center()
                .gap(px(10.))
                .w_full()
                .min_h(px(48.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(props.theme.shape.row))
                .cursor_pointer()
                .when(index == selected, |d| d.bg(gpui::Hsla::from(p.selected)))
                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(div().truncate().child(item.title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(p.secondary)
                                .child(if item.subtitle.is_empty() {
                                    item.category.clone()
                                } else {
                                    format!("{} · {}", item.category, item.subtitle)
                                }),
                        ),
                )
                .when(!item.shortcut.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.tertiary)
                            .child(item.shortcut.clone()),
                    )
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    close(&execute_sink, previous_focus.as_ref(), window, cx);
                    emit(
                        &execute_sink,
                        UiAction::PaletteExecute(id.clone()),
                        window,
                        cx,
                    );
                }),
        );
    }
    if items.is_empty() {
        results = results.child(
            div()
                .p(px(20.))
                .text_color(p.secondary)
                .child("No matching commands"),
        );
    }
    let keys = state.clone();
    let outside_sink = sink.clone();
    let outside_focus = previous_focus;
    let close_sink = sink.clone();
    let close_state = state.clone();
    let on_close: UiCommandSink = std::sync::Arc::new(move |_, window, cx| {
        let focus = close_state.read(cx).previous_focus.clone();
        close(&close_sink, focus.as_ref(), window, cx);
    });
    let panel = div()
        .id("command-palette")
        .flex()
        .flex_col()
        .w(px(560.))
        .max_w_full()
        .max_h_full()
        .rounded(px(props.theme.shape.dialog))
        .bg(gpui::Hsla::from(p.elevated))
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .overflow_hidden()
        .text_color(p.text)
        .text_size(px(13.))
        .capture_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "up" | "down" | "enter" | "escape") {
                return;
            }
            if keys.read(cx).input.read(cx).is_composing() {
                return;
            }
            keys.update(cx, |state, cx| {
                let query = state.input.read(cx).value();
                let matches = filtered_items(&state.items, query.as_ref());
                match key {
                    "up" | "down" => {
                        state.selected =
                            selection_after_step(state.selected, matches.len(), key == "down");
                        state.scroll.scroll_to_item(state.selected);
                        cx.notify();
                    }
                    "enter" => {
                        if let Some(item) =
                            matches.get(state.selected.min(matches.len().saturating_sub(1)))
                        {
                            let id = item.id.clone();
                            close(&state.sink, state.previous_focus.as_ref(), window, cx);
                            emit(&state.sink, UiAction::PaletteExecute(id), window, cx);
                        }
                    }
                    "escape" => close(&state.sink, state.previous_focus.as_ref(), window, cx),
                    _ => {}
                }
            });
            cx.stop_propagation();
            window.prevent_default();
        })
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(10.))
                .border_b_1()
                .border_color(p.border)
                .child(Icon::Search.svg(p.secondary).size(px(16.)))
                .child(div().flex_1().min_w_0().child(Input::new(&input)))
                .child(icon_button(
                    "palette-close",
                    Icon::X,
                    "Close command palette",
                    false,
                    UiAction::ClosePalette,
                    &props.theme,
                    &on_close,
                )),
        )
        .child(results)
        .child(
            div()
                .px(px(14.))
                .py(px(8.))
                .text_size(px(10.))
                .text_color(p.tertiary)
                .child(format!(
                    "{} commands · ↑ ↓ select · Enter run · Esc close",
                    items.len()
                )),
        );
    div()
        .id("palette-overlay")
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .flex()
        .items_start()
        .justify_center()
        .pt(px(64.))
        .px(px(16.))
        .pb(px(16.))
        .bg(gpui::Hsla::from(p.content_shadow))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            close(&outside_sink, outside_focus.as_ref(), window, cx);
        })
        .child(crate::motion::enter_slide_y(
            panel,
            "command-palette-enter",
            crate::motion::OVERLAY_ENTER,
            -8.0,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: &str, title: &str, category: &str, keywords: &str) -> PaletteItem {
        PaletteItem {
            id: id.into(),
            title: title.into(),
            category: category.into(),
            keywords: keywords.into(),
            subtitle: String::new(),
            shortcut: String::new(),
        }
    }
    #[test]
    fn exact_prefix_and_consecutive_matches_rank_first() {
        assert!(fuzzy_score("term", "term") > fuzzy_score("term", "terminal"));
        assert!(
            fuzzy_score("term", "terminal") > fuzzy_score("term", "the enormous remote machine")
        );
        assert!(fuzzy_score("nt", "New Terminal").is_some());
        assert_eq!(fuzzy_score("xyz", "Terminal"), None);
        assert_eq!(fuzzy_score("  ", "anything"), Some(0));
        assert_eq!(fuzzy_score("aaa", "aa"), None);
    }
    #[test]
    fn unicode_and_case_insensitive_queries_do_not_use_byte_offsets() {
        assert_eq!(fuzzy_score("CAFÉ", "café"), fuzzy_score("café", "CAFÉ"));
        assert!(fuzzy_score("终端", "新建终端").is_some());
        assert_eq!(fuzzy_score("端终", "新建终端"), None);
    }
    #[test]
    fn all_tokens_must_match_but_can_cross_fields() {
        let items = vec![
            item("a", "New Terminal", "Workspace", "shell"),
            item("b", "Find", "Terminal", "search"),
        ];
        assert_eq!(filtered_items(&items, "workspace shell")[0].id, "a");
        assert!(filtered_items(&items, "workspace search").is_empty());
        assert_eq!(
            filtered_items(&items, "")
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
    }
    #[test]
    fn title_matches_win_and_equal_scores_keep_original_order() {
        let items = vec![
            item("a", "Other", "", "find"),
            item("b", "Find", "", ""),
            item("c", "Find", "", ""),
        ];
        assert_eq!(
            filtered_items(&items, "find")
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>(),
            ["b", "c", "a"]
        );
    }
    #[test]
    fn selection_wraps_and_survives_empty_or_shrinking_results() {
        assert_eq!(selection_after_step(2, 3, true), 0);
        assert_eq!(selection_after_step(0, 3, false), 2);
        assert_eq!(selection_after_step(99, 0, false), 0);
        assert_eq!(selection_after_step(99, 2, true), 0);
    }
}
