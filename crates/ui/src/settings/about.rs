use super::{button, card, column, heading, muted, property, row};
use crate::state::{SettingsProps, UiAction, UiCommandSink};
use gpui::{AnyElement, App, Window, div, prelude::*, px};

const SHORTCUTS: &[(&str, &str)] = &[
    ("New workspace", "⌘⇧N"),
    ("New terminal", "⌘T"),
    ("Close pane", "⌘W"),
    ("Split vertical / horizontal", "⌘D / ⌘⇧D"),
    ("Previous / next pane", "⌘[ / ⌘]"),
    ("Focus pane by direction", "⌥⌘ + arrow"),
    ("Toggle sidebar", "⌘B"),
    ("Pane details", "⌘I"),
    ("Jump to attention", "⌘J"),
    ("Find in terminal", "⌘F"),
    ("Next / previous match", "⌘G / ⌘⇧G"),
    ("Clear terminal", "⌘K"),
    ("Command palette", "⌘P"),
    ("Settings", "⌘,"),
];

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let theme = &props.theme;
    column().child(card(theme).child(heading("Herdr UI"))
        .child(muted(theme, "A native terminal workspace for the hc core."))
        .child(property(theme, "UI version", env!("CARGO_PKG_VERSION")))
        .child(property(theme, "Core version", if props.core_runtime.version.is_empty() { "Not connected" } else { &props.core_runtime.version }))
        .child(muted(theme, "GPUI 0.3 · MIT license")))
        .child(
            card(theme)
                .child(heading("Keyboard shortcuts"))
                .children(SHORTCUTS.iter().map(|(label, key)| {
                    row()
                        .justify_between()
                        .py(px(2.))
                        .child(div().text_size(px(12.)).child((*label).to_owned()))
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(theme.palette.inset.to_rgba())
                                .border_1()
                                .border_color(theme.palette.border)
                                .text_size(px(11.))
                                .text_color(theme.palette.secondary)
                                .child(*key),
                        )
                }))
                .child(muted(
                    theme,
                    "Shown with macOS key symbols: ⌘ Command, ⌥ Option, ⇧ Shift. Prefix bindings follow the current key configuration.",
                ))
                .child(button(
                    "about-shortcuts",
                    "Open shortcut reference",
                    theme,
                    sink,
                    UiAction::ToggleShortcutPanel,
                    true,
                )),
        )
        .into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_have_unique_nonempty_labels() {
        let labels: std::collections::BTreeSet<_> = SHORTCUTS
            .iter()
            .map(|(label, key)| {
                assert!(!key.is_empty());
                *label
            })
            .collect();
        assert_eq!(labels.len(), SHORTCUTS.len());
    }
}
