use super::{Field, button, card, column, heading, muted, property, row, text_field};
use crate::state::{DialogKind, SettingsProps, UiAction, UiCommandSink, emit};
use gpui::{AnyElement, App, Window, prelude::*};
use herdr_workspace::machine::MachineInfo;

fn connection_label(machine: &MachineInfo) -> String {
    let transport = if machine.network {
        "Iroh network"
    } else if machine.via {
        "Command · --via"
    } else {
        "SSH"
    };
    format!(
        "{transport} · {} · {}{}",
        machine.target,
        machine.state,
        if machine.temporary {
            " · temporary"
        } else {
            ""
        }
    )
}
fn valid_name(value: &str) -> bool {
    !value.trim().is_empty()
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '/')
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = &props.theme;
    let mut machines = column().child(
        row()
            .flex_wrap()
            .child(button(
                "machines-add",
                "Add SSH / --via machine…",
                theme,
                sink,
                UiAction::OpenDialog(DialogKind::AddMachine),
                !props.busy,
            ))
            .child(button(
                "machines-refresh",
                "Refresh",
                theme,
                sink,
                UiAction::RefreshMachines,
                !props.busy,
            )),
    );
    if props.machines.is_empty() {
        machines = machines.child(muted(
            theme,
            if props.busy {
                "Loading machines…"
            } else {
                "No machines added. Connect an SSH host or add a --via command."
            },
        ));
    }
    for machine in &props.machines {
        let draft = window.use_keyed_state(
            gpui::SharedString::from(format!("machine-name-draft-{}", machine.name)),
            cx,
            |_, _| machine.name.clone(),
        );
        let target = draft.clone();
        let old_name = machine.name.clone();
        let sender = sink.clone();
        let submit_draft = draft.clone();
        let busy = props.busy;
        let field = text_field(
            Field {
                id: format!("machine-name-{}", machine.name),
                label: "Display name",
                value: &draft.read(cx).clone(),
                placeholder: "Machine name",
                disabled: props.busy,
                autofocus: false,
            },
            window,
            cx,
            move |value, _, cx| {
                target.update(cx, |draft, cx| {
                    *draft = value;
                    cx.notify();
                })
            },
            Some(std::rc::Rc::new(move |_, window, cx| {
                let new_name = submit_draft.read(cx).trim().to_owned();
                if !busy && valid_name(&new_name) && new_name != old_name {
                    emit(
                        &sender,
                        UiAction::RenameMachine {
                            old_name: old_name.clone(),
                            new_name,
                        },
                        window,
                        cx,
                    );
                }
            })),
        );
        let new_name = draft.read(cx).trim().to_owned();
        let can_rename = !props.busy && valid_name(&new_name) && new_name != machine.name;
        machines = machines.child(
            card(theme)
                .child(heading(machine.name.clone()))
                .child(muted(theme, connection_label(machine)))
                .child(property(
                    theme,
                    "Host / core version",
                    format!("{} · {}", machine.host, machine.version),
                ))
                .child(property(
                    theme,
                    "Session",
                    machine.session.clone().unwrap_or_else(|| "Default".into()),
                ))
                .when_some(machine.why.clone(), |el, why| {
                    el.child(muted(theme, why).text_color(theme.palette.warning))
                })
                .child(field)
                .when(!valid_name(&new_name), |el| {
                    el.child(
                        muted(theme, "Enter a nonempty name without spaces or slashes.")
                            .text_color(theme.palette.danger),
                    )
                })
                .child(
                    row()
                        .flex_wrap()
                        .child(button(
                            format!("machine-connect-{}", machine.name),
                            if machine.is_connected() {
                                "Reconnect"
                            } else {
                                "Connect"
                            },
                            theme,
                            sink,
                            UiAction::ConnectMachine(machine.name.clone()),
                            !props.busy,
                        ))
                        .child(button(
                            format!("machine-rename-{}", machine.name),
                            "Rename",
                            theme,
                            sink,
                            UiAction::RenameMachine {
                                old_name: machine.name.clone(),
                                new_name,
                            },
                            can_rename,
                        ))
                        .child(button(
                            format!("machine-remove-{}", machine.name),
                            "Remove",
                            theme,
                            sink,
                            UiAction::RemoveMachine(machine.name.clone()),
                            !props.busy,
                        )),
                ),
        );
    }
    let network = &props.network;
    let mut network_card = card(theme)
        .child(heading("Iroh network"))
        .child(muted(
            theme,
            if network.enabled {
                "Network enabled"
            } else {
                "No active network"
            },
        ))
        .child(property(
            theme,
            "Node ID",
            if network.node_id.is_empty() {
                "Not reported"
            } else {
                &network.node_id
            },
        ))
        .child(property(
            theme,
            "Role",
            if network.enabled {
                if network.admin { "Admin" } else { "Member" }
            } else {
                "Not joined"
            },
        ))
        .child(property(
            theme,
            "Relay",
            if network.relay_url.is_empty() {
                "Not reported"
            } else {
                &network.relay_url
            },
        ))
        .when(!network.relay_state.is_empty(), |el| {
            el.child(property(theme, "Relay state", network.relay_state.clone()))
        })
        .child(
            row()
                .flex_wrap()
                .child(button(
                    "network-login",
                    "Join with hosted login…",
                    theme,
                    sink,
                    UiAction::OpenDialog(DialogKind::HostedLogin),
                    !props.busy && !network.enabled,
                ))
                .child(button(
                    "network-relay",
                    "Set relay…",
                    theme,
                    sink,
                    UiAction::OpenDialog(DialogKind::SetNetworkRelay {
                        current: network.relay_url.clone(),
                    }),
                    !props.busy && network.enabled,
                ))
                .child(button(
                    "network-invite",
                    "Create invite…",
                    theme,
                    sink,
                    UiAction::OpenDialog(DialogKind::CreateNetworkInvite),
                    !props.busy,
                ))
                .child(button(
                    "network-copy-node",
                    "Copy node ID",
                    theme,
                    sink,
                    UiAction::CopyText(network.node_id.clone()),
                    !network.node_id.is_empty(),
                ))
                .child(button(
                    "network-leave",
                    "Leave network",
                    theme,
                    sink,
                    UiAction::LeaveNetwork,
                    !props.busy && network.enabled,
                )),
        );
    if network.members.is_empty() {
        network_card = network_card.child(muted(theme, "No network devices reported."));
    }
    for member in &network.members {
        let short_key: String = member.key.chars().take(12).collect();
        let mut role = if member.admin { "Admin" } else { "Member" }.to_owned();
        if member.is_self {
            role.push_str(" · this device");
        }
        if member.blocked {
            role.push_str(" · blocked");
        }
        let mut row_buttons = row();
        if !member.is_self {
            if network.admin && !member.blocked {
                row_buttons = row_buttons.child(button(
                    format!("network-access-{}", member.key),
                    "Access…",
                    theme,
                    sink,
                    UiAction::OpenDialog(DialogKind::DeviceAccess {
                        machine: member.key.clone(),
                        name: member.name.clone(),
                        inbound: if member.inbound.is_empty() {
                            "everyone".into()
                        } else {
                            member.inbound.clone()
                        },
                        outbound: if member.outbound.is_empty() {
                            "everyone".into()
                        } else {
                            member.outbound.clone()
                        },
                        admin: member.admin,
                    }),
                    !props.busy,
                ));
            }
            row_buttons = row_buttons.child(button(
                format!("network-block-{}", member.key),
                if member.blocked { "Unblock" } else { "Block" },
                theme,
                sink,
                UiAction::BlockMachine {
                    machine: member.key.clone(),
                    off: member.blocked,
                },
                !props.busy,
            ));
        }
        network_card = network_card.child(
            card(theme)
                .child(heading(member.name.clone()))
                .child(muted(theme, format!("{role} · key {short_key}")))
                .when(!member.inbound.is_empty(), |el| {
                    el.child(property(theme, "Inbound", member.inbound.clone()))
                })
                .when(!member.outbound.is_empty(), |el| {
                    el.child(property(theme, "Outbound", member.outbound.clone()))
                })
                .when_some(member.expires_at, |el, expiry| {
                    el.child(property(theme, "Expires at", expiry.to_string()))
                })
                .child(row_buttons),
        );
    }
    network_card = network_card.child(heading("Pending invites"));
    if network.invites.is_empty() {
        network_card = network_card.child(muted(theme, "No pending invites."));
    }
    for invite in &network.invites {
        network_card = network_card.child(
            column()
                .child(heading(invite.name.clone()))
                .child(muted(
                    theme,
                    if invite.ephemeral {
                        "Temporary device access"
                    } else {
                        "Persistent device access"
                    },
                ))
                .when_some(invite.expires_at, |el, expiry| {
                    el.child(muted(theme, format!("Expires at Unix timestamp {expiry}")))
                })
                .child(
                    row()
                        .child(button(
                            format!("invite-copy-{}", invite.id),
                            "Copy invite token",
                            theme,
                            sink,
                            UiAction::CopyText(invite.token.clone().unwrap_or_default()),
                            invite.token.as_ref().is_some_and(|token| !token.is_empty()),
                        ))
                        .child(button(
                            format!("invite-cancel-{}", invite.id),
                            "Cancel invite",
                            theme,
                            sink,
                            UiAction::CancelNetworkInvite(invite.id.clone()),
                            !props.busy,
                        )),
                ),
        );
    }
    column()
        .child(machines)
        .child(network_card)
        .into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transport_and_name_validation_are_explicit() {
        let mut machine = MachineInfo::new("build", "unreachable");
        machine.via = true;
        assert!(connection_label(&machine).starts_with("Command · --via"));
        machine.network = true;
        machine.temporary = true;
        assert!(connection_label(&machine).contains("Iroh network"));
        assert!(connection_label(&machine).contains("temporary"));
        for bad in ["", " ", "host/name", "a\nb"] {
            assert!(!valid_name(bad));
        }
        assert!(valid_name("build-server"));
    }
}
