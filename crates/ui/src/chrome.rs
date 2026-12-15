//! Window titlebar and connection feedback. Controls dispatch through the window sink.
use gpui::{
    AnyElement, App, Div, ElementId, Stateful, Window, WindowControlArea, div, prelude::*, px,
};
use gpui_component::tooltip::Tooltip;
use herdr_design::Icon;

use crate::state::{
    ChromeProps, ConnectionState, SettingsSection, UiAction, UiCommandSink, UiTheme, emit,
};

/// Shared compact control, with a stable identity and keyboard/hover affordances.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<String>,
    selected: bool,
    action: UiAction,
    theme: &UiTheme,
    sink: &UiCommandSink,
) -> Stateful<Div> {
    spinning_icon_button(id, icon, label, selected, false, action, theme, sink)
}

/// Shared compact control whose icon optionally spins continuously.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spinning_icon_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<String>,
    selected: bool,
    spinning: bool,
    action: UiAction,
    theme: &UiTheme,
    sink: &UiCommandSink,
) -> Stateful<Div> {
    let p = theme.palette;
    let label = label.into();
    let sink = sink.clone();
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .flex_shrink_0()
        .rounded(px(6.))
        .cursor_pointer()
        .focusable()
        .text_color(if selected { p.text } else { p.secondary })
        .when(selected, |d| d.bg(gpui::Hsla::from(p.selected)))
        .hover(move |d| {
            d.bg(gpui::Hsla::from(if selected {
                p.selected
            } else {
                p.hover
            }))
        })
        .active(move |d| d.bg(gpui::Hsla::from(p.pressed)))
        .focus_visible(move |d| d.border_2().border_color(p.focus))
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .child(
            icon.svg(if selected { p.text } else { p.secondary })
                .size(px(14.))
                .when(spinning, |svg| {
                    svg.with_timed_transformation(crate::motion::spin())
                }),
        )
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            emit(&sink, action.clone(), window, cx);
        })
}

pub fn connection_banner(
    connection: &ConnectionState,
    theme: &UiTheme,
    sink: &UiCommandSink,
) -> Option<AnyElement> {
    let p = theme.palette;
    let (message, retry, connecting) = match connection {
        ConnectionState::Connected { .. } => return None,
        ConnectionState::Connecting => ("Connecting to core…".to_owned(), false, true),
        ConnectionState::Reconnecting { reason } => {
            (format!("Reconnecting · {reason}"), true, true)
        }
        ConnectionState::Offline { reason } => (format!("Offline · {reason}"), true, false),
    };
    let color = if matches!(connection, ConnectionState::Offline { .. }) {
        p.danger
    } else {
        p.warning
    };
    let leading = if connecting {
        crate::motion::spinner(color, px(14.)).into_any_element()
    } else {
        Icon::Plug.svg(color).size(px(14.)).into_any_element()
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(p.border)
            .bg(gpui::Hsla::from(color.alpha(0.12)))
            .text_color(color)
            .text_size(px(12.))
            .child(leading)
            .child(div().flex_1().min_w_0().child(message))
            .when(retry, |d| {
                d.child(spinning_icon_button(
                    "chrome-reconnect",
                    Icon::RefreshCw,
                    "Reconnect to core",
                    false,
                    connecting,
                    UiAction::ReconnectCore,
                    theme,
                    sink,
                ))
            })
            .into_any_element(),
    )
}

#[allow(dead_code)]
pub fn render(
    props: &ChromeProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let p = props.theme.palette;
    let mut bar = div()
        .id("chrome-titlebar")
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(40.))
        .w_full()
        .flex_shrink_0()
        .pr(px(8.))
        .pl(px(if cfg!(target_os = "macos") { 80. } else { 8. }))
        .text_size(px(12.));
    bar = bar.child(icon_button(
        "chrome-sidebar",
        Icon::PanelLeft,
        "Toggle sidebar",
        props.sidebar_open,
        UiAction::ToggleSidebar,
        &props.theme,
        sink,
    ));
    let picker_sink = sink.clone();
    bar = bar.child(
        div()
            .id("chrome-workspace")
            .role(gpui::Role::Button)
            .aria_label("Choose workspace or command")
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(26.))
            .px(px(10.))
            .min_w_0()
            .max_w(px(260.))
            .rounded_full()
            .bg(gpui::Hsla::from(p.inset))
            .cursor_pointer()
            .focusable()
            .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
            .child(Icon::Folder.svg(p.secondary).size(px(13.)).flex_shrink_0())
            .child(div().truncate().child(if props.space_name.is_empty() {
                "No workspace".to_owned()
            } else {
                props.space_name.clone()
            }))
            .when_some(props.machine_name.clone(), |d, machine| {
                d.child(
                    div()
                        .text_color(p.secondary)
                        .truncate()
                        .child(format!("· {machine}")),
                )
            })
            .child(
                Icon::ChevronDown
                    .svg(p.tertiary)
                    .size(px(11.))
                    .flex_shrink_0(),
            )
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                emit(&picker_sink, UiAction::OpenPalette, window, cx);
            }),
    );
    bar = bar.child(
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .flex_shrink_0()
            .child(div().size(px(6.)).rounded_full().bg(gpui::Hsla::from(
                if props.live_count > 0 {
                    p.success
                } else {
                    p.idle
                },
            )))
            .child(format!("{} live", props.live_count)),
    );
    if props.attention_count > 0 {
        let sink = sink.clone();
        bar = bar.child(
            div()
                .id("chrome-attention")
                .px(px(8.))
                .py(px(3.))
                .rounded_full()
                .bg(gpui::Hsla::from(p.warning.alpha(0.14)))
                .text_color(p.warning)
                .cursor_pointer()
                .focusable()
                .child(format!("{} need attention", props.attention_count))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    emit(&sink, UiAction::OpenAttention, window, cx);
                }),
        );
    }
    for (show, label) in [
        (props.prefix_awaiting, "Prefix · awaiting key"),
        (props.resize_mode, "Resize · arrows / Esc"),
    ] {
        if show {
            bar = bar.child(
                div()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(gpui::Hsla::from(p.warning.alpha(0.14)))
                    .text_color(p.warning)
                    .child(label),
            );
        }
    }
    bar = bar.child(
        div()
            .id("chrome-drag-region")
            .flex_1()
            .h_full()
            .window_control_area(WindowControlArea::Drag),
    );
    for (id, icon, label, active, action) in [
        (
            "details",
            Icon::PanelRight,
            "Details".to_owned(),
            props.details_open,
            UiAction::ToggleDetails,
        ),
        (
            "changes",
            Icon::GitBranch,
            "Changes".to_owned(),
            props.changes_open,
            UiAction::ToggleChanges,
        ),
        (
            "reminders",
            Icon::Bell,
            format!("Reminders ({})", props.reminder_count),
            props.reminders_open,
            UiAction::ToggleReminders,
        ),
        (
            "shortcuts",
            Icon::SquareCode,
            "Keyboard shortcuts".to_owned(),
            props.shortcuts_open,
            UiAction::ToggleShortcutPanel,
        ),
        (
            "settings",
            Icon::Settings,
            "Settings".to_owned(),
            false,
            UiAction::OpenSettings(SettingsSection::Appearance),
        ),
        (
            "zen",
            Icon::Maximize,
            "Toggle zen mode".to_owned(),
            props.zen_mode,
            UiAction::ToggleZen,
        ),
    ] {
        bar = bar.child(icon_button(
            format!("chrome-{id}"),
            icon,
            label,
            active,
            action,
            &props.theme,
            sink,
        ));
    }
    let mut root = div()
        .flex()
        .flex_col()
        .w_full()
        .flex_shrink_0()
        .bg(gpui::Hsla::from(p.top))
        .text_color(p.text)
        .child(bar);
    if let Some(banner) = connection_banner(&props.connection, &props.theme, sink) {
        root = root.child(banner);
    }
    root.into_any_element()
}
