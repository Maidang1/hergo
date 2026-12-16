use super::{card, column, heading, muted, row, segmented_item, segmented_track};
use crate::state::{SettingsProps, UiAction, UiCommandSink, emit};
use gpui::{AnyElement, App, FontWeight, SharedString, Window, div, prelude::*, px};
use herdr_design::{Icon, Palette, herdr_theme_names, herdr_themes};

fn schemes(available: &[String]) -> Vec<String> {
    let mut names: Vec<String> = ["native", "herdr"]
        .into_iter()
        .chain(herdr_theme_names().iter().copied())
        .map(str::to_owned)
        .collect();
    for name in available {
        if !names.contains(name) && herdr_themes("", name).is_ok() {
            names.push(name.clone());
        }
    }
    names
}

fn label(name: &str) -> String {
    match name {
        "native" => "Morandi Native".into(),
        "herdr" => "Herdr Config".into(),
        _ => name
            .split('-')
            .map(|word| {
                let mut letters = word.chars();
                letters.next().map_or_else(String::new, |first| {
                    first.to_uppercase().collect::<String>() + letters.as_str()
                })
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn preview(name: &str, dark: bool) -> Palette {
    if name == "native" || name == "herdr" {
        return herdr_design::colors(dark);
    }
    herdr_themes("", name)
        .map(|themes| {
            if dark {
                themes.dark.colors
            } else {
                themes.light.colors
            }
        })
        .unwrap_or_else(|_| herdr_design::colors(dark))
}

fn scheme_card(name: String, props: &SettingsProps, sink: &UiCommandSink) -> AnyElement {
    let p = props.theme.palette;
    let palette = preview(&name, props.theme.is_dark);
    let selected = props.settings.color_scheme == name;
    let title: SharedString = label(&name).into();
    let enabled = !props.busy;
    let mut next = props.settings.clone();
    next.color_scheme.clone_from(&name);
    let key_next = next.clone();
    let click_sink = sink.clone();
    let key_sink = sink.clone();
    let surface = if props.theme.is_dark {
        p.shell
    } else {
        p.elevated
    };

    div()
        .id(format!("scheme-{name}"))
        .role(gpui::Role::Button)
        .aria_label(title.clone())
        .aria_selected(selected)
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(8.))
        .p(px(10.))
        .rounded(px(9.))
        .border_1()
        .border_color(if selected { p.accent } else { p.border })
        .bg(if selected {
            gpui::Hsla::from(p.accent.alpha(0.10))
        } else {
            surface.to_hsla()
        })
        .when(enabled, |el| {
            el.cursor_pointer()
                .tab_index(0)
                .when(!selected, |el| {
                    el.hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                })
                .focus_visible(move |d| d.border_color(p.focus))
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                emit(
                    &click_sink,
                    UiAction::UpdateSettings(next.clone()),
                    window,
                    cx,
                );
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                emit(
                    &key_sink,
                    UiAction::UpdateSettings(key_next.clone()),
                    window,
                    cx,
                );
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child(title),
                )
                .when(selected, |d| {
                    d.child(Icon::Check.svg(p.accent).size(px(13.)).flex_shrink_0())
                }),
        )
        .child(
            div()
                .flex()
                .h(px(34.))
                .w_full()
                .rounded(px(6.))
                .overflow_hidden()
                .border_1()
                .border_color(palette.border)
                .child(
                    div()
                        .w(px(18.))
                        .h_full()
                        .flex_shrink_0()
                        .bg(palette.shell.to_rgba())
                        .border_r_1()
                        .border_color(palette.border),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .bg(palette.content.to_rgba())
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(8.))
                        .children(
                            [
                                palette.accent,
                                palette.working,
                                palette.success,
                                palette.warning,
                                palette.danger,
                            ]
                            .into_iter()
                            .map(|color| div().size(px(12.)).rounded(px(3.)).bg(color.to_rgba())),
                        ),
                ),
        )
        .into_any_element()
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let modes = segmented_track(&props.theme).children(
        [("system", "System"), ("light", "Light"), ("dark", "Dark")]
            .into_iter()
            .map(|(mode, title)| {
                segmented_item(
                    props,
                    sink,
                    &format!("appearance-{mode}"),
                    title,
                    props.settings.window_theme == mode,
                    |s| s.window_theme = mode.into(),
                )
            }),
    );

    let all_schemes = schemes(&props.available_schemes);
    let mut grid = div().flex().flex_col().gap(px(10.)).w_full();
    for chunk in all_schemes.chunks(3) {
        let mut grid_row = div().flex().gap(px(10.)).w_full();
        for name in chunk {
            grid_row = grid_row.child(scheme_card(name.clone(), props, sink));
        }
        for _ in chunk.len()..3 {
            grid_row = grid_row.child(div().flex_1().min_w_0());
        }
        grid = grid.child(grid_row);
    }

    column()
        .gap_4()
        .child(
            card(&props.theme).child(
                row()
                    .justify_between()
                    .child(
                        column()
                            .gap_1()
                            .child(heading("Window appearance"))
                            .child(muted(
                                &props.theme,
                                "Follow macOS or force light / dark mode.",
                            )),
                    )
                    .child(modes),
            ),
        )
        .child(
            column()
                .gap_2()
                .child(heading("Color scheme"))
                .child(muted(
                    &props.theme,
                    "Morandi native colors and 26 built-in palettes, including Everforest, Flexoki, Ayu, and Monokai Pro.",
                ))
                .child(grid),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_themes_are_offered_once_and_unknown_names_are_filtered() {
        let names = schemes(&["nord".into(), "unknown".into()]);
        assert_eq!(names.len(), 28);
        assert_eq!(names.iter().filter(|n| *n == "nord").count(), 1);
        for name in herdr_theme_names() {
            assert!(names.iter().any(|n| n == name));
        }
    }
    #[test]
    fn readable_labels_and_native_previews() {
        assert_eq!(label("monokai-pro-light"), "Monokai Pro Light");
        assert_eq!(preview("native", false), herdr_design::colors(false));
        assert_ne!(preview("monokai-pro", true), preview("native", true));
    }
}
