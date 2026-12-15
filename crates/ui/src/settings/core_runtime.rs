use super::{button, card, column, heading, muted, property, row};
use crate::state::{SettingsProps, UiAction, UiCommandSink};
use gpui::{AnyElement, App, Window, prelude::*};

pub(crate) fn uptime(seconds: u64) -> String {
    let days = seconds / 86400;
    let hours = seconds / 3600 % 24;
    let minutes = seconds / 60 % 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m {}s", seconds % 60)
    }
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let info = &props.core_runtime;
    let theme = &props.theme;
    column()
        .child(
            card(theme)
                .child(heading(if info.connected {
                    "Core connected"
                } else {
                    "Core disconnected"
                }))
                .child(property(theme, "Version", shown(&info.version)))
                .child(property(
                    theme,
                    "Session",
                    if info.session.is_empty() {
                        "Default"
                    } else {
                        &info.session
                    },
                ))
                .child(property(theme, "Socket", shown(&info.socket_path)))
                .child(property(theme, "hc executable", shown(&info.hc_binary)))
                .child(property(theme, "Uptime", uptime(info.uptime_secs)))
                .child(property(
                    theme,
                    "Resources",
                    format!(
                        "{} terminals · {} machines",
                        info.terminal_count, info.machine_count
                    ),
                ))
                .when_some(info.last_error.clone(), |el, error| {
                    el.child(muted(theme, error).text_color(theme.palette.danger))
                }),
        )
        .child(
            row()
                .flex_wrap()
                .child(button(
                    "core-refresh",
                    "Refresh",
                    theme,
                    sink,
                    UiAction::RefreshCoreRuntime,
                    !props.busy,
                ))
                .child(button(
                    "core-reconnect",
                    "Reconnect",
                    theme,
                    sink,
                    UiAction::ReconnectCore,
                    !props.busy,
                ))
                .child(button(
                    "core-restart",
                    "Restart core",
                    theme,
                    sink,
                    UiAction::RestartCore,
                    !props.busy,
                ))
                .child(button(
                    "core-stop",
                    "Stop core",
                    theme,
                    sink,
                    UiAction::StopCore,
                    !props.busy && info.connected,
                )),
        )
        .child(muted(
            theme,
            "Stopping or restarting the core interrupts its current connections.",
        ))
        .into_any_element()
}
fn shown(value: &str) -> String {
    if value.is_empty() {
        "Not reported".into()
    } else {
        value.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uptime_formats_boundaries_without_overflow() {
        assert_eq!(uptime(59), "0m 59s");
        assert_eq!(uptime(3600), "1h 0m");
        assert_eq!(uptime(90061), "1d 1h 1m");
        assert!(!uptime(u64::MAX).is_empty());
    }
}
