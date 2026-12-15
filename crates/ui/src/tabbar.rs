//! Original Hergo integrated content toolbar: per-workspace tab pills on the left,
//! Git diff / single-pane controls / tab actions menu on the right.
use gpui::{
    AnyElement, App, FontWeight, MouseButton, Window, WindowControlArea, div, prelude::*, px,
};
use herdr_design::{Icon, MENU_PADDING, agent_mark};

use crate::{
    chrome::icon_button,
    state::{PaneViewCard, TabBarProps, UiAction, UiCommandSink, emit},
    status_mark,
};

fn single_pane_controls(
    card: &PaneViewCard,
    is_zoomed: bool,
    props: &TabBarProps,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = props.theme.palette;
    let mut row = div().flex().items_center().gap(px(2.)).flex_shrink_0();
    if let Some(agent) = &card.agent_name {
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(22.))
                .px(px(7.))
                .mr(px(2.))
                .rounded(px(6.))
                .bg(gpui::Hsla::from(p.accent.alpha(0.12)))
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.secondary)
                .when_some(agent_mark(agent), |d, mark| {
                    d.child(mark.into_element(props.theme.is_dark, px(12.), p.secondary))
                })
                .child(agent.clone()),
        );
    }
    let pane_id = &card.pane_id;
    let controls = [
        (
            "split-right",
            Icon::Columns2,
            "Split right",
            UiAction::SplitPane {
                pane_id: pane_id.clone(),
                direction: herdr_workspace::geometry::SplitDirection::Right,
            },
        ),
        (
            "split-down",
            Icon::PanelBottom,
            "Split down",
            UiAction::SplitPane {
                pane_id: pane_id.clone(),
                direction: herdr_workspace::geometry::SplitDirection::Down,
            },
        ),
        (
            "zoom",
            Icon::Maximize,
            if is_zoomed {
                "Restore pane"
            } else {
                "Zoom pane"
            },
            UiAction::ToggleZoom(Some(pane_id.clone())),
        ),
    ];
    for (key, icon, label, action) in controls {
        row = row.child(
            icon_button(
                format!("toolbar-pane-{key}"),
                icon,
                label,
                key == "zoom" && is_zoomed,
                action,
                &props.theme,
                sink,
            )
            .size(px(24.)),
        );
    }
    row = row.child(
        div()
            .w(px(1.))
            .h(px(14.))
            .mx(px(4.))
            .bg(gpui::Hsla::from(p.border)),
    );
    row.into_any_element()
}

pub fn render(
    props: &TabBarProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if props.zen_mode {
        return div().into_any_element();
    }
    let active_space = props.projection.active_space();
    let tabs = active_space.map(|s| s.tabs.as_slice()).unwrap_or(&[]);
    if tabs.is_empty() && props.sidebar_open {
        return div().into_any_element();
    }

    let p = props.theme.palette;
    let mut bar = div()
        .id("tab-toolbar")
        .relative()
        .flex()
        .items_center()
        .gap(px(4.))
        .h(px(38.))
        .w_full()
        .flex_shrink_0()
        .pl(px(10.))
        .pr(px(10.))
        .bg(gpui::Hsla::from(p.top))
        .border_b_1()
        .border_color(p.border)
        .text_size(px(13.));

    if !props.sidebar_open {
        if cfg!(target_os = "macos") {
            bar = bar.child(div().w(px(62.)).flex_shrink_0());
        }
        bar = bar.child(icon_button(
            "toolbar-show-sidebar",
            Icon::PanelLeft,
            "Show sidebar",
            false,
            UiAction::ToggleSidebar,
            &props.theme,
            sink,
        ));
    }

    let mut strip = div()
        .id("workspace-tabs-scroll")
        .flex()
        .items_center()
        .gap(px(2.))
        .flex_shrink_1()
        .min_w_0()
        .overflow_x_scroll();

    for (i, tab) in tabs.iter().enumerate() {
        if i > 0 && !tab.is_active && !tabs[i - 1].is_active {
            strip = strip.child(
                div()
                    .w(px(1.))
                    .h(px(12.))
                    .mx(px(2.))
                    .flex_shrink_0()
                    .bg(gpui::Hsla::from(p.border)),
            );
        }
        let select_sink = sink.clone();
        let close_sink = sink.clone();
        let id = tab.id.clone();
        let close_id = id.clone();
        let selected = tab.is_active;
        let active_bg = p.elevated;
        strip = strip.child(
            div()
                .id(format!("space-tab-{}", tab.id))
                .role(gpui::Role::Tab)
                .aria_selected(selected)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(26.))
                .pl(px(10.))
                .pr(px(4.))
                .flex_shrink_0()
                .rounded(px(6.))
                .border_1()
                .border_color(if selected {
                    gpui::Hsla::from(p.border)
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .focusable()
                .when(selected, |d| {
                    d.bg(gpui::Hsla::from(active_bg))
                        .when(!props.theme.is_dark, |d| {
                            d.shadow(vec![gpui::BoxShadow {
                                color: p.content_shadow.alpha(0.55).to_hsla(),
                                offset: gpui::point(px(0.), px(1.)),
                                blur_radius: px(2.),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                        })
                })
                .hover(move |d| d.bg(gpui::Hsla::from(if selected { active_bg } else { p.hover })))
                .when(tab.representative.is_some(), |d| {
                    d.child(status_mark::render(
                        tab.representative.as_ref(),
                        &props.theme,
                        cx,
                    ))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .max_w(px(164.))
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                                .text_color(if selected { p.text } else { p.secondary })
                                .child(tab.name.clone()),
                        )
                        .when_some(tab.detail.clone(), |d, detail| {
                            d.child(
                                div()
                                    .flex_shrink_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(if selected { p.secondary } else { p.tertiary })
                                    .child(format!("· {detail}")),
                            )
                        }),
                )
                .child(
                    div()
                        .id(format!("close-tab-{}", tab.id))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                        .child(
                            Icon::X
                                .svg(if selected {
                                    p.secondary
                                } else {
                                    p.tertiary.alpha(0.35)
                                })
                                .size(px(11.)),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            emit(
                                &close_sink,
                                UiAction::CloseTab(close_id.clone()),
                                window,
                                cx,
                            );
                        }),
                )
                .on_click(move |_, window, cx| {
                    emit(&select_sink, UiAction::SelectTab(id.clone()), window, cx)
                }),
        );
    }

    if !tabs.is_empty() {
        strip = strip.child(
            icon_button(
                "toolbar-new-tab",
                Icon::Plus,
                "New tab",
                false,
                UiAction::NewTabInSpace,
                &props.theme,
                sink,
            )
            .size(px(24.)),
        );
    }

    bar = bar.child(strip).child(
        div()
            .id("toolbar-drag-spacer")
            .flex_1()
            .min_w(px(16.))
            .h_full()
            .window_control_area(WindowControlArea::Drag),
    );

    if props.prefix_awaiting {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .h(px(20.))
                .px(px(7.))
                .mr(px(4.))
                .rounded_full()
                .bg(gpui::Hsla::from(p.warning.alpha(0.18)))
                .text_color(p.warning)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .child(props.prefix_label.clone()),
        );
    } else if props.resize_mode {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .h(px(20.))
                .px(px(7.))
                .mr(px(4.))
                .rounded_full()
                .bg(gpui::Hsla::from(p.accent.alpha(0.18)))
                .text_color(p.accent)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .child("Resize · h/j/k/l · Esc"),
        );
    }

    if !tabs.is_empty() {
        bar = bar.child(
            icon_button(
                "toolbar-changes",
                Icon::GitBranch,
                "Changes",
                props.changes_open,
                UiAction::ToggleChanges,
                &props.theme,
                sink,
            )
            .size(px(26.)),
        );
    }

    if !props.changes_open
        && let Some(card) = &props.single_pane
    {
        bar = bar.child(single_pane_controls(card, props.is_zoomed, props, sink));
    }

    if !tabs.is_empty() {
        bar = bar.child(
            icon_button(
                "toolbar-more-actions",
                Icon::Ellipsis,
                "Tab actions",
                props.tab_menu_open,
                UiAction::ToggleTabMenu,
                &props.theme,
                sink,
            )
            .size(px(26.)),
        );
    }

    bar.into_any_element()
}

pub fn render_popover(props: &TabBarProps, sink: &UiCommandSink) -> AnyElement {
    if !props.tab_menu_open || props.zen_mode {
        return div().into_any_element();
    }
    let p = props.theme.palette;
    let dismiss_sink = sink.clone();
    let active_space = props.projection.active_space();
    let active_tab = active_space.and_then(|s| s.tabs.iter().find(|t| t.is_active));
    let focused_pane = props
        .single_pane
        .as_ref()
        .map(|c| c.pane_id.clone())
        .or_else(|| active_space.and_then(|s| s.focused_pane.clone()));

    let mut primary: Vec<(&str, Icon, UiAction)> =
        vec![("New tab", Icon::Plus, UiAction::NewTabInSpace)];
    if let Some(tab) = active_tab {
        primary.push((
            "Rename tab",
            Icon::Pencil,
            UiAction::OpenDialog(crate::state::DialogKind::RenameTab {
                tab_id: tab.id.clone(),
                current_name: tab.name.clone(),
            }),
        ));
    }
    if let Some(pane_id) = focused_pane {
        primary.push((
            "Split right",
            Icon::Columns2,
            UiAction::SplitPane {
                pane_id: pane_id.clone(),
                direction: herdr_workspace::geometry::SplitDirection::Right,
            },
        ));
        primary.push((
            "Split down",
            Icon::PanelBottom,
            UiAction::SplitPane {
                pane_id,
                direction: herdr_workspace::geometry::SplitDirection::Down,
            },
        ));
    }
    if let Some(tab) = active_tab {
        primary.push(("Close tab", Icon::X, UiAction::CloseTab(tab.id.clone())));
    }

    let secondary: [(&str, Icon, UiAction); 4] = [
        (
            "Details inspector",
            Icon::PanelRight,
            UiAction::ToggleDetails,
        ),
        ("Reminders", Icon::Bell, UiAction::ToggleReminders),
        ("Command palette", Icon::Search, UiAction::OpenPalette),
        ("Zen mode", Icon::Maximize, UiAction::ToggleZen),
    ];

    let mut popover = div()
        .id("toolbar-tab-popover")
        .occlude()
        .absolute()
        .right(px(10.))
        .top(px(42.))
        .w(px(200.))
        .flex()
        .flex_col()
        .p(px(MENU_PADDING))
        .rounded(px(props.theme.shape.popover))
        .bg(gpui::Hsla::from(p.elevated))
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .text_color(p.text)
        .text_size(px(12.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

    let mut item_idx = 0_usize;
    for (label, icon, action) in primary {
        let item_sink = sink.clone();
        popover = popover.child(
            div()
                .id(("toolbar-popover-item", item_idx))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(props.theme.shape.menu_item))
                .cursor_pointer()
                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                .child(icon.svg(p.secondary).size(px(14.)))
                .child(label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    emit(&item_sink, UiAction::ToggleTabMenu, window, cx);
                    emit(&item_sink, action.clone(), window, cx);
                }),
        );
        item_idx += 1;
    }

    popover = popover.child(div().h(px(1.)).my(px(4.)).bg(gpui::Hsla::from(p.border)));

    for (label, icon, action) in secondary {
        let item_sink = sink.clone();
        popover = popover.child(
            div()
                .id(("toolbar-popover-item", item_idx))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(props.theme.shape.menu_item))
                .cursor_pointer()
                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                .child(icon.svg(p.secondary).size(px(14.)))
                .child(label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    emit(&item_sink, UiAction::ToggleTabMenu, window, cx);
                    emit(&item_sink, action.clone(), window, cx);
                }),
        );
        item_idx += 1;
    }

    div()
        .id("toolbar-popover-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            emit(&dismiss_sink, UiAction::ToggleTabMenu, window, cx);
        })
        .child(crate::motion::enter_slide_y(
            popover,
            "toolbar-tab-popover-enter",
            crate::motion::POPOVER_ENTER,
            -6.0,
        ))
        .into_any_element()
}
