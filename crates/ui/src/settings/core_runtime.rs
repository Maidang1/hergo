use super::{Field, button, card, column, heading, muted, property, row, text_field};
use crate::state::{SettingsProps, UiAction, UiCommandSink};
use gpui::{AnyElement, App, Window, prelude::*};
use herdr_core_client::CoreConfig;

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
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let info = &props.core_runtime;
    let theme = &props.theme;
    let linger_cmd = info
        .logout_linger_user
        .as_deref()
        .map(|user| format!("sudo loginctl enable-linger -- {user}"));
    let session_draft =
        window.use_keyed_state("core-session-draft", cx, |_, _| info.session.clone());
    let socket_draft = window.use_keyed_state("core-socket-draft", cx, |_, _| {
        info.core_config.socket.clone().unwrap_or_default()
    });
    let shell_draft = window.use_keyed_state("core-cfg-shell", cx, |_, _| {
        info.core_config
            .shell
            .as_ref()
            .map(|v| v.join(" "))
            .unwrap_or_default()
    });
    let draft_wait_draft = window.use_keyed_state("core-cfg-draft-wait", cx, |_, _| {
        info.core_config
            .draft_wait
            .map(|v| v.to_string())
            .unwrap_or_default()
    });
    let notes_quiet_draft = window.use_keyed_state("core-cfg-notes-quiet", cx, |_, _| {
        info.core_config
            .notes_quiet
            .map(|v| v.to_string())
            .unwrap_or_default()
    });
    let restore_screen_state = window.use_keyed_state("core-cfg-restore-screen", cx, |_, _| {
        info.core_config.restore_screen.unwrap_or(true)
    });
    let notes_state = window.use_keyed_state("core-cfg-notes", cx, |_, _| {
        info.core_config.notes.unwrap_or(true)
    });

    let mut summary_card = card(theme)
        .child(heading(if info.connected {
            "Core connected"
        } else {
            "Core disconnected"
        }))
        .child(property(
            theme,
            "Core identity",
            if info.core_name.is_empty() && info.core_id.is_empty() {
                "Not reported".into()
            } else if info.core_id.is_empty() {
                info.core_name.clone()
            } else if info.core_name.is_empty() {
                info.core_id.clone()
            } else {
                format!("{} ({})", info.core_name, info.core_id)
            },
        ))
        .child(property(theme, "Version", shown(&info.version)))
        .child(property(
            theme,
            "PID",
            if info.pid > 0 {
                info.pid.to_string()
            } else {
                "Not reported".into()
            },
        ))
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
        .when_some(info.installed_by.clone(), |el, by| {
            el.child(property(theme, "Installed by", by))
        })
        .when_some(info.login_session.as_ref(), |el, ls| {
            el.child(property(
                theme,
                "Login session",
                format!(
                    "{} · {}{}",
                    ls.id,
                    ls.user,
                    if ls.gui == Some(true) { " · GUI" } else { "" }
                ),
            ))
        })
        .child(property(theme, "Uptime", uptime(info.uptime_secs)))
        .child(property(
            theme,
            "Resources",
            format!(
                "{} live · {} finished · {} machines",
                info.live_count, info.finished_count, info.machine_count
            ),
        ));

    if !info.holders.is_empty() {
        let holder_summary = info
            .holders
            .iter()
            .map(|h| format!("pid {} ({})", h.pid, h.instance))
            .collect::<Vec<_>>()
            .join(", ");
        summary_card = summary_card.child(property(theme, "Active holders", holder_summary));
    }
    if info.keeps_running_after_logout == Some(false) {
        let mut warn = column().child(
            muted(
                theme,
                "Warning: systemd/logind may terminate this core after logout (linger disabled).",
            )
            .text_color(theme.palette.warning),
        );
        if let Some(cmd) = linger_cmd {
            warn = warn.child(row().child(muted(theme, cmd.clone())).child(button(
                "core-copy-linger",
                "Copy command",
                theme,
                sink,
                UiAction::CopyText(cmd),
                true,
            )));
        }
        summary_card = summary_card.child(warn);
    }
    if let Some(error) = info.last_error.clone() {
        summary_card = summary_card.child(muted(theme, error).text_color(theme.palette.danger));
    }

    let session_target = session_draft.clone();
    let socket_target = socket_draft.clone();
    let session_val = session_draft.read(cx).clone();
    let socket_val = socket_draft.read(cx).clone();
    let session_card = card(theme)
        .child(heading("Session target"))
        .child(muted(
            theme,
            "Switch this window to a different herdr-core session or Unix socket.",
        ))
        .child(text_field(
            Field {
                id: "core-session-input".into(),
                label: "Session name",
                value: &session_val,
                placeholder: "default",
                disabled: props.busy,
                autofocus: false,
            },
            window,
            cx,
            move |value, _, cx| {
                session_target.update(cx, |s, cx| {
                    *s = value;
                    cx.notify();
                });
            },
            None,
        ))
        .child(text_field(
            Field {
                id: "core-socket-input".into(),
                label: "Socket override (optional)",
                value: &socket_val,
                placeholder: "/run/user/.../hc.sock",
                disabled: props.busy,
                autofocus: false,
            },
            window,
            cx,
            move |value, _, cx| {
                socket_target.update(cx, |s, cx| {
                    *s = value;
                    cx.notify();
                });
            },
            None,
        ))
        .child(button(
            "core-switch-session",
            "Switch session",
            theme,
            sink,
            UiAction::SwitchCoreSession {
                session: session_val.trim().to_owned(),
                socket: {
                    let trimmed = socket_val.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_owned())
                },
            },
            !props.busy && (!session_val.trim().is_empty() || !socket_val.trim().is_empty()),
        ));

    let shell_target = shell_draft.clone();
    let draft_wait_target = draft_wait_draft.clone();
    let notes_quiet_target = notes_quiet_draft.clone();
    let restore_toggle = restore_screen_state.clone();
    let notes_toggle = notes_state.clone();
    let shell_val = shell_draft.read(cx).clone();
    let draft_wait_val = draft_wait_draft.read(cx).clone();
    let notes_quiet_val = notes_quiet_draft.read(cx).clone();
    let restore_on = *restore_screen_state.read(cx);
    let notes_on = *notes_state.read(cx);

    let parsed_shell = {
        let parts: Vec<String> = shell_val
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        (!parts.is_empty()).then_some(parts)
    };
    let parsed_cfg = CoreConfig {
        shell: parsed_shell,
        restore_screen: Some(restore_on),
        notes: Some(notes_on),
        draft_wait: draft_wait_val.trim().parse::<f64>().ok(),
        notes_quiet: notes_quiet_val.trim().parse::<f64>().ok(),
        socket: {
            let trimmed = socket_val.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        },
    };
    let cfg_card = card(theme)
        .child(heading("herdr-core config (config.toml)"))
        .child(text_field(
            Field {
                id: "core-cfg-shell-input".into(),
                label: "Default shell command",
                value: &shell_val,
                placeholder: "/bin/zsh -l",
                disabled: props.busy,
                autofocus: false,
            },
            window,
            cx,
            move |value, _, cx| {
                shell_target.update(cx, |s, cx| {
                    *s = value;
                    cx.notify();
                });
            },
            None,
        ))
        .child(text_field(
            Field {
                id: "core-cfg-draft-wait-input".into(),
                label: "Draft wait (seconds)",
                value: &draft_wait_val,
                placeholder: "e.g. 0.5",
                disabled: props.busy,
                autofocus: false,
            },
            window,
            cx,
            move |value, _, cx| {
                draft_wait_target.update(cx, |s, cx| {
                    *s = value;
                    cx.notify();
                });
            },
            None,
        ))
        .child(text_field(
            Field {
                id: "core-cfg-notes-quiet-input".into(),
                label: "Notes quiet window (seconds)",
                value: &notes_quiet_val,
                placeholder: "e.g. 2.0",
                disabled: props.busy,
                autofocus: false,
            },
            window,
            cx,
            move |value, _, cx| {
                notes_quiet_target.update(cx, |s, cx| {
                    *s = value;
                    cx.notify();
                });
            },
            None,
        ))
        .child(
            row()
                .flex_wrap()
                .child(
                    gpui::div()
                        .id("core-cfg-restore-click")
                        .px(gpui::px(10.))
                        .py(gpui::px(5.))
                        .rounded(gpui::px(6.))
                        .border_1()
                        .border_color(theme.palette.border)
                        .cursor_pointer()
                        .text_size(gpui::px(12.))
                        .child(if restore_on {
                            "Restore screen: On"
                        } else {
                            "Restore screen: Off"
                        })
                        .on_click(move |_, _, cx| {
                            restore_toggle.update(cx, |b, cx| {
                                *b = !*b;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    gpui::div()
                        .id("core-cfg-notes-click")
                        .px(gpui::px(10.))
                        .py(gpui::px(5.))
                        .rounded(gpui::px(6.))
                        .border_1()
                        .border_color(theme.palette.border)
                        .cursor_pointer()
                        .text_size(gpui::px(12.))
                        .child(if notes_on { "Notes: On" } else { "Notes: Off" })
                        .on_click(move |_, _, cx| {
                            notes_toggle.update(cx, |b, cx| {
                                *b = !*b;
                                cx.notify();
                            });
                        }),
                ),
        )
        .child(button(
            "core-cfg-save",
            "Save core config",
            theme,
            sink,
            UiAction::SaveCoreConfig(parsed_cfg),
            !props.busy,
        ));

    column()
        .child(summary_card)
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
                    "core-restart-fresh",
                    "Restart (fresh env)",
                    theme,
                    sink,
                    UiAction::RestartCoreFresh,
                    !props.busy,
                ))
                .child(button(
                    "core-update",
                    if info.updating {
                        "Updating core…"
                    } else {
                        "Update core"
                    },
                    theme,
                    sink,
                    UiAction::UpdateCore,
                    !props.busy && !info.updating,
                ))
                .child(button(
                    "core-schema",
                    "Inspect API schema",
                    theme,
                    sink,
                    UiAction::InspectApiSchema,
                    !props.busy && info.connected,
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
        .child(session_card)
        .child(cfg_card)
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
