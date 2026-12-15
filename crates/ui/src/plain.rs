//! A single terminal with no workspace chrome or padding around its viewport.
use crate::{
    settings::{button, column, heading, muted, row},
    state::{ConnectionState, PlainProps, UiAction, UiCommandSink},
};
use gpui::{AnyElement, App, Window, div, prelude::*, px};
use herdr_design::Icon;

fn connection_message(connection: &ConnectionState) -> Option<String> {
    match connection {
        ConnectionState::Connected { .. } => None,
        ConnectionState::Connecting => Some("Connecting to core…".into()),
        ConnectionState::Reconnecting { reason } => Some(format!("Reconnecting to core… {reason}")),
        ConnectionState::Offline { reason } => Some(format!("Core offline · {reason}")),
    }
}

pub fn render(
    props: &PlainProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if let Some(terminal) = &props.terminal {
        window.use_keyed_state(
            gpui::SharedString::from(format!("plain-focus-{:?}", terminal.entity_id())),
            cx,
            |window, cx| {
                terminal.update(cx, |terminal, cx| terminal.focus(window, cx));
            },
        );
    }
    let theme = &props.theme;
    let mut view = column()
        .id("plain-terminal")
        .gap_0()
        .size_full()
        .overflow_hidden()
        .bg(theme.palette.content.to_rgba())
        .text_color(theme.palette.text)
        .text_size(px(13.))
        .child(
            row()
                .px_3()
                .py_2()
                .flex_shrink_0()
                .bg(theme.palette.top.to_rgba())
                .child(
                    column()
                        .gap_0()
                        .flex_1()
                        .overflow_hidden()
                        .child(div().truncate().child(if props.title.is_empty() {
                            "Plain terminal".into()
                        } else {
                            props.title.clone()
                        }))
                        .child(muted(theme, props.cwd.clone()).truncate()),
                )
                .child(
                    muted(theme, if props.is_live { "Running" } else { "Exited" }).text_color(
                        if props.is_live {
                            theme.palette.success
                        } else {
                            theme.palette.secondary
                        },
                    ),
                )
                .child(button(
                    "plain-restart",
                    "Restart Shell",
                    theme,
                    sink,
                    UiAction::PlainRestartShell,
                    true,
                ))
                .child(button(
                    "plain-full-app",
                    "Open Full App",
                    theme,
                    sink,
                    UiAction::PlainOpenFullApp,
                    true,
                )),
        )
        .when_some(connection_message(&props.connection), |el, message| {
            let connecting = matches!(
                props.connection,
                ConnectionState::Connecting | ConnectionState::Reconnecting { .. }
            );
            let leading = if connecting {
                crate::motion::spinner(theme.palette.warning, px(14.)).into_any_element()
            } else {
                Icon::Plug
                    .svg(theme.palette.warning)
                    .size(px(14.))
                    .into_any_element()
            };
            el.child(
                row()
                    .px_3()
                    .py_2()
                    .bg(theme.palette.warning.alpha(0.12).to_rgba())
                    .child(leading)
                    .child(muted(theme, message).flex_1())
                    .child(button(
                        "plain-reconnect",
                        "Reconnect",
                        theme,
                        sink,
                        UiAction::ReconnectCore,
                        !matches!(props.connection, ConnectionState::Connecting),
                    )),
            )
        });
    if let Some(terminal) = &props.terminal {
        view = view.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(terminal.clone()),
        );
    } else {
        view = view.child(
            column()
                .flex_1()
                .items_center()
                .justify_center()
                .when(props.is_live, |d| {
                    d.child(crate::motion::spinner(theme.palette.secondary, px(20.)))
                })
                .child(heading(if props.is_live {
                    "Attaching terminal…"
                } else {
                    "Shell has exited"
                }))
                .child(muted(
                    theme,
                    if props.is_live {
                        "The terminal will appear when the connection is ready."
                    } else {
                        "Use Restart Shell to start a new session."
                    },
                )),
        );
    }
    view.into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_banner_preserves_failure_reason() {
        assert_eq!(
            connection_message(&ConnectionState::Connected {
                core: Default::default(),
                version: "1".into()
            }),
            None
        );
        assert!(
            connection_message(&ConnectionState::Offline {
                reason: "Socket unavailable".into()
            })
            .unwrap()
            .contains("Socket unavailable")
        );
        assert!(
            connection_message(&ConnectionState::Reconnecting {
                reason: "Retrying".into()
            })
            .unwrap()
            .contains("Retrying")
        );
    }
}
