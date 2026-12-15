//! A reference drawer uses configured entries, never a hard-coded keymap.
use crate::{
    chrome::icon_button,
    state::{ShortcutEntry, ShortcutPanelProps, UiAction, UiCommandSink, emit},
};
use gpui::{AnyElement, App, CursorStyle, FontWeight, Window, div, prelude::*, px};
use herdr_design::Icon;

fn grouped_entries<'a>(entries: &[&'a ShortcutEntry]) -> Vec<(&'a str, Vec<&'a ShortcutEntry>)> {
    let mut groups: Vec<(&'a str, Vec<&'a ShortcutEntry>)> = Vec::new();
    for &entry in entries {
        let category = if entry.category.is_empty() {
            "General"
        } else {
            &entry.category
        };
        if let Some((_, rows)) = groups.iter_mut().find(|(name, _)| *name == category) {
            rows.push(entry);
        } else {
            groups.push((category, vec![entry]));
        }
    }
    groups
}

/// Filters shortcut entries case-insensitively across action label, formatted shortcut,
/// raw shortcut pattern, and category name.
pub(crate) fn filter_entries<'a>(
    entries: &'a [ShortcutEntry],
    prefix: &str,
    query: &str,
) -> Vec<&'a ShortcutEntry> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|entry| {
            let formatted = shortcut_label(&entry.shortcut, prefix);
            entry.label.to_ascii_lowercase().contains(&needle)
                || entry.shortcut.to_ascii_lowercase().contains(&needle)
                || formatted.to_ascii_lowercase().contains(&needle)
                || entry.category.to_ascii_lowercase().contains(&needle)
        })
        .collect()
}

fn prefix_label(prefix: &str) -> String {
    if prefix.trim().is_empty() {
        return "Not configured".into();
    }
    prefix
        .split('+')
        .map(|part| {
            let part = part.trim();
            let mut chars = part.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn shortcut_label(shortcut: &str, prefix: &str) -> String {
    shortcut.replace("{prefix}", &prefix_label(prefix))
}

pub fn render(
    props: &ShortcutPanelProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let p = props.theme.palette;
    let filtered = filter_entries(&props.entries, &props.prefix, &props.filter);

    let mut content = div()
        .id("shortcut-panel-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(14.))
        .px(px(14.))
        .py(px(10.));

    for (category, entries) in grouped_entries(&filtered) {
        let mut group = div().flex().flex_col().gap(px(2.)).child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.secondary)
                .pb(px(4.))
                .child(category.to_ascii_uppercase()),
        );
        for entry in entries {
            group = group.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(26.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .truncate()
                            .child(entry.label.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(gpui::Hsla::from(p.inset))
                            .border_1()
                            .border_color(p.border)
                            .text_size(px(11.))
                            .text_color(p.secondary)
                            .child(shortcut_label(&entry.shortcut, &props.prefix)),
                    ),
            );
        }
        content = content.child(group);
    }

    if props.entries.is_empty() {
        content = content.child(
            div()
                .py(px(12.))
                .text_color(p.secondary)
                .child("No shortcuts configured"),
        );
    } else if filtered.is_empty() {
        content = content.child(
            div()
                .py(px(12.))
                .text_color(p.secondary)
                .child(format!("No bindings match \"{}\"", props.filter.trim())),
        );
    }

    let filter_sink = sink.clone();
    let clear_sink = sink.clone();
    let has_filter = !props.filter.is_empty();

    let mut filter_bar = div()
        .id("shortcut-filter-bar")
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(8.))
        .rounded(px(props.theme.shape.row))
        .bg(gpui::Hsla::from(p.inset))
        .border_1()
        .border_color(if props.filtering { p.accent } else { p.border })
        .cursor(CursorStyle::PointingHand)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            emit(&filter_sink, UiAction::ToggleShortcutFilter, window, cx)
        })
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if props.filtering {
                    p.accent
                } else {
                    p.secondary
                })
                .child("/"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .text_size(px(11.5))
                .text_color(if has_filter || props.filtering {
                    p.text
                } else {
                    p.secondary
                })
                .truncate()
                .child(if has_filter {
                    if props.filtering {
                        format!("{}|", props.filter)
                    } else {
                        props.filter.clone()
                    }
                } else if props.filtering {
                    "Type to filter…".to_owned()
                } else {
                    "Press / to filter actions & shortcuts…".to_owned()
                }),
        );

    if has_filter {
        filter_bar = filter_bar.child(
            div()
                .id("shortcut-filter-clear")
                .flex_shrink_0()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(4.))
                .bg(gpui::Hsla::from(p.shell))
                .border_1()
                .border_color(p.border)
                .text_size(px(10.))
                .text_color(p.secondary)
                .cursor(CursorStyle::PointingHand)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    emit(&clear_sink, UiAction::ClearShortcutFilter, window, cx);
                })
                .child("Clear"),
        );
    }

    crate::motion::enter_fade(
        div()
            .id("shortcut-reference")
            .flex()
            .flex_col()
            .w(px(344.))
            .max_w_full()
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .bg(gpui::Hsla::from(p.shell))
            .border_l_1()
            .border_color(p.border)
            .text_color(p.text)
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(38.))
                    .px(px(14.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.5))
                            .child("Keyboard Shortcuts"),
                    )
                    .child(icon_button(
                        "shortcuts-close",
                        Icon::X,
                        "Close (Esc)",
                        false,
                        UiAction::ToggleShortcutPanel,
                        &props.theme,
                        sink,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(10.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.secondary)
                                            .child("Prefix"),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .bg(gpui::Hsla::from(p.inset))
                                            .border_1()
                                            .border_color(p.border)
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.text)
                                            .child(prefix_label(&props.prefix)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.secondary)
                                    .child("/ filter · Ctrl+U clear"),
                            ),
                    )
                    .child(filter_bar),
            )
            .child(content),
        "shortcut-reference-enter",
        crate::motion::DRAWER_ENTER,
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(label: &str, shortcut: &str, category: &str) -> ShortcutEntry {
        ShortcutEntry {
            label: label.into(),
            shortcut: shortcut.into(),
            category: category.into(),
        }
    }

    #[test]
    fn groups_preserve_configuration_order() {
        let entries = [
            sample_entry("one", "{prefix} x", "Panes"),
            sample_entry("two", "{prefix} x", "Spaces"),
            sample_entry("three", "{prefix} x", "Panes"),
            sample_entry("four", "{prefix} x", ""),
        ];
        let all: Vec<&ShortcutEntry> = entries.iter().collect();
        let groups = grouped_entries(&all);
        assert_eq!(
            groups.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["Panes", "Spaces", "General"]
        );
        assert_eq!(
            groups[0]
                .1
                .iter()
                .map(|e| e.label.as_str())
                .collect::<Vec<_>>(),
            ["one", "three"]
        );
    }

    #[test]
    fn configured_prefix_is_formatted_without_inventing_bindings() {
        assert_eq!(prefix_label("ctrl+b"), "Ctrl + B");
        assert_eq!(shortcut_label("{prefix} x", "alt+a"), "Alt + A x");
        assert_eq!(shortcut_label("⌘K", "ctrl+b"), "⌘K");
        assert_eq!(prefix_label(""), "Not configured");
    }

    #[test]
    fn filter_entries_matches_label_shortcut_and_category_case_insensitively() {
        let entries = [
            sample_entry("Split right", "{prefix}  v", "Panes"),
            sample_entry("Toggle sidebar", "{prefix}  b", "Workspaces & Session"),
            sample_entry("New tab", "{prefix}  c", "Tabs"),
        ];
        assert_eq!(filter_entries(&entries, "ctrl+b", "").len(), 3);
        assert_eq!(
            filter_entries(&entries, "ctrl+b", "SIDEBAR")
                .iter()
                .map(|e| e.label.as_str())
                .collect::<Vec<_>>(),
            ["Toggle sidebar"]
        );
        assert_eq!(
            filter_entries(&entries, "ctrl+b", "tabs")
                .iter()
                .map(|e| e.label.as_str())
                .collect::<Vec<_>>(),
            ["New tab"]
        );
        assert_eq!(
            filter_entries(&entries, "ctrl+b", "ctrl + b  v")
                .iter()
                .map(|e| e.label.as_str())
                .collect::<Vec<_>>(),
            ["Split right"]
        );
        assert!(filter_entries(&entries, "ctrl+b", "nonexistent").is_empty());
    }
}
