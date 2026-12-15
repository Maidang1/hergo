//! A read-only inspector of the focused terminal and collected workspace facts.
use crate::{
    settings::{button, card, column, heading, muted, property, row},
    state::{DetailsProps, UiAction, UiCommandSink},
};
use gpui::{AnyElement, App, Window, div, prelude::*, px};
use herdr_sidebar_info::Info;
use herdr_workspace::terminal::Terminal;

fn value(text: &str) -> String {
    if text.trim().is_empty() {
        "Not reported".into()
    } else {
        text.to_owned()
    }
}
fn pid_text(pid: Option<u32>) -> String {
    pid.filter(|pid| *pid > 0)
        .map_or_else(|| "Not reported".into(), |pid| pid.to_string())
}
fn ports_text(info: &Info) -> String {
    let mut ports = info.ports.clone();
    ports.sort_unstable();
    ports.dedup();
    let list = ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    match (list.is_empty(), info.ports_known) {
        (true, true) => "None".into(),
        (true, false) => "Not reported".into(),
        (false, true) => list,
        (false, false) => format!("{list} (partial)"),
    }
}
fn terminal_fields(terminal: &Terminal, local_name: &str) -> Vec<(&'static str, String)> {
    let cwd = terminal
        .foreground
        .as_ref()
        .map(|p| p.cwd.as_str())
        .filter(|cwd| !cwd.is_empty())
        .unwrap_or(&terminal.cwd);
    vec![
        ("Title", terminal.display_title().to_owned()),
        ("Address", terminal.address.clone()),
        (
            "Machine",
            terminal.machine().unwrap_or(local_name).to_owned(),
        ),
        ("PID", pid_text(terminal.pid)),
        ("State", terminal.state.clone()),
        ("Working directory", value(cwd)),
        ("Command", value(&terminal.argv.join(" "))),
        (
            "Screen",
            format!(
                "{} × {} · {}",
                terminal.cols,
                terminal.rows,
                value(&terminal.screen)
            ),
        ),
    ]
}
fn terminal_summary(terminal: &Terminal, local_name: &str) -> String {
    let mut lines = terminal_fields(terminal, local_name)
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>();
    if let Some(status) = &terminal.status {
        lines.push(format!("OSC 7501: {} · {}", status.state, status.msg));
    }
    if let Some(process) = &terminal.foreground {
        lines.push(format!(
            "Foreground: {} · PID {}\n{}\n{}",
            process.name,
            process.pid,
            process.argv.join(" "),
            process.cwd
        ));
    }
    lines.join("\n")
}

pub fn render(
    props: &DetailsProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let theme = &props.theme;
    let local_name = props
        .core_info
        .as_ref()
        .map(|core| core.name.as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Local core");
    let mut content = column()
        .id("details-content")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    if let Some(space_id) = &props.active_space_id {
        content = content.child(property(theme, "Workspace", space_id.clone()));
    }
    let terminal = props
        .focused_pane
        .as_deref()
        .and_then(|address| props.snapshot.terminal(address));
    if let Some(terminal) = terminal {
        content = content.child(
            card(theme)
                .child(heading("Terminal"))
                .children(
                    terminal_fields(terminal, local_name)
                        .into_iter()
                        .map(|(key, value)| property(theme, key, value)),
                )
                .when_some(terminal.exit_code, |el, code| {
                    el.child(property(theme, "Exit code", code.to_string()))
                })
                .when_some(terminal.reason.clone(), |el, reason| {
                    el.child(property(theme, "Reason", reason))
                })
                .child(property(
                    theme,
                    "Keep after loss",
                    if terminal.keep { "Yes" } else { "No" },
                )),
        );
        let mut status_card = card(theme).child(heading("Program status · OSC 7501"));
        if let Some(status) = &terminal.status {
            status_card = status_card
                .child(property(theme, "State", status.state.clone()))
                .child(property(theme, "Message", value(&status.msg)))
                .child(property(theme, "Program", value(&status.app)))
                .child(property(theme, "Task", value(&status.title)))
                .when_some(status.kind.clone(), |el, kind| {
                    el.child(property(theme, "Kind", kind))
                })
                .when_some(status.progress, |el, progress| {
                    el.child(property(theme, "Progress", format!("{progress}%")))
                });
        } else {
            status_card = status_card.child(muted(theme, "No status has been reported."));
        }
        for (id, record) in &terminal.records {
            status_card = status_card.child(property(
                theme,
                id,
                format!("{} · {}", record.state, record.msg),
            ));
        }
        content = content.child(status_card);
        let mut processes = card(theme).child(heading("Processes")).child(property(
            theme,
            "Shell PID",
            pid_text(terminal.pid),
        ));
        if let Some(process) = &terminal.foreground {
            processes = processes
                .child(property(theme, "Foreground", value(&process.name)))
                .child(property(
                    theme,
                    "Foreground PID",
                    if process.pid > 0 {
                        process.pid.to_string()
                    } else {
                        "Not reported".into()
                    },
                ))
                .child(property(theme, "Arguments", value(&process.argv.join(" "))))
                .child(property(theme, "Directory", value(&process.cwd)));
        } else {
            processes = processes.child(muted(theme, "No foreground process reported."));
        }
        content = content.child(processes).child(
            row()
                .flex_wrap()
                .child(button(
                    "details-interrupt",
                    "Interrupt",
                    theme,
                    sink,
                    UiAction::InterruptTerminal(terminal.address.clone()),
                    terminal.is_live(),
                ))
                .child(button(
                    "details-keep",
                    if terminal.keep {
                        "Stop keeping"
                    } else {
                        "Keep after loss"
                    },
                    theme,
                    sink,
                    UiAction::SetTerminalKeep {
                        address: terminal.address.clone(),
                        keep: !terminal.keep,
                    },
                    terminal.is_live(),
                ))
                .child(button(
                    "details-kill",
                    "Kill",
                    theme,
                    sink,
                    UiAction::KillTerminal(terminal.address.clone()),
                    terminal.is_live(),
                ))
                .child(button(
                    "details-restart",
                    "Restart",
                    theme,
                    sink,
                    UiAction::RestartPane(terminal.address.clone()),
                    true,
                ))
                .child(button(
                    "details-remove",
                    "Remove",
                    theme,
                    sink,
                    UiAction::RemoveTerminal(terminal.address.clone()),
                    true,
                ))
                .child(button(
                    "details-copy",
                    "Copy details",
                    theme,
                    sink,
                    UiAction::CopyText(terminal_summary(terminal, local_name)),
                    true,
                )),
        );
    } else {
        content = content.child(
            card(theme)
                .child(heading("No terminal selected"))
                .child(muted(
                    theme,
                    if props.focused_pane.is_some() {
                        "The selected terminal is no longer in the current snapshot."
                    } else {
                        "Focus a terminal to inspect its process and status."
                    },
                )),
        );
    }
    let mut git = card(theme).child(heading("Workspace metadata"));
    if let Some(entry) = &props.sidebar_entry {
        let info = &entry.info;
        git = git
            .child(property(theme, "Directory", value(&info.path)))
            .child(property(theme, "Repository", value(&info.repo_root)))
            .child(property(
                theme,
                "Branch",
                if info.branch.is_empty() {
                    "Not reported / detached HEAD".into()
                } else {
                    info.branch.clone()
                },
            ))
            .child(property(
                theme,
                "Ahead / behind",
                if info.git_known {
                    format!("↑ {} · ↓ {}", info.ahead, info.behind)
                } else {
                    "Not reported".into()
                },
            ))
            .child(property(theme, "Remote kind", value(&info.remote)))
            // The collector deliberately exposes no dirty flag or process tree.
            .child(property(
                theme,
                "Working tree dirty",
                "Not reported · see Changes",
            ))
            .child(property(theme, "Listening ports", ports_text(info)));
    } else {
        git = git.child(muted(theme, "Workspace metadata has not been collected."));
    }
    column()
        .id("details-panel")
        .w(px(360.))
        .max_w_full()
        .h_full()
        .p_4()
        .text_size(px(13.))
        .text_color(theme.palette.text)
        .bg(theme.palette.content.to_rgba())
        .border_l_1()
        .border_color(theme.palette.border)
        .child(
            row()
                .justify_between()
                .child(heading("Details"))
                .child(button(
                    "details-refresh",
                    "Refresh",
                    theme,
                    sink,
                    UiAction::RefreshDetails,
                    true,
                ))
                .child(button(
                    "details-close",
                    "Close",
                    theme,
                    sink,
                    UiAction::ToggleDetails,
                    true,
                )),
        )
        .child(content.child(git))
        .into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_is_different_from_empty_ports_and_zero_pid() {
        let mut info = Info::default();
        assert_eq!(ports_text(&info), "Not reported");
        info.ports_known = true;
        assert_eq!(ports_text(&info), "None");
        info.ports = vec![8080, 3000, 8080];
        assert_eq!(ports_text(&info), "3000, 8080");
        info.ports_known = false;
        assert_eq!(ports_text(&info), "3000, 8080 (partial)");
        assert_eq!(pid_text(Some(0)), "Not reported");
        assert_eq!(pid_text(Some(42)), "42");
    }
    #[test]
    fn copy_keeps_exact_address_and_remote_machine() {
        let terminal = Terminal::live("remote/t42");
        let fields = terminal_fields(&terminal, "Laptop");
        assert!(fields.contains(&("Machine", "remote".into())));
        assert!(terminal_summary(&terminal, "Laptop").contains("Address: remote/t42"));
    }
}
