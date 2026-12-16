use super::{Field, text_field};
use crate::state::{
    DialogKind, NetworkMemberRow, SettingsProps, UiAction, UiCommandSink, UiTheme, emit,
};
use gpui::{AnyElement, App, Div, FontWeight, SharedString, Stateful, Window, div, prelude::*, px};
use herdr_design::{Color, Icon};
use herdr_workspace::machine::{MachineInfo, MachineState};
use std::{
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Primary,
    Secondary,
    Danger,
}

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

fn transport_label(machine: &MachineInfo) -> &'static str {
    if machine.network {
        "Iroh network"
    } else if machine.via {
        "--via"
    } else {
        "SSH"
    }
}

fn state_tone(theme: &UiTheme, state: &MachineState) -> Color {
    match state {
        MachineState::Connected => theme.palette.success,
        MachineState::Connecting => theme.palette.secondary,
        MachineState::Blocked => theme.palette.danger,
        MachineState::InboundOnly => theme.palette.accent,
        MachineState::NeedsLogin
        | MachineState::NeedsUpdate
        | MachineState::Unreachable
        | MachineState::Other(_) => theme.palette.warning,
    }
}

fn state_label(state: &MachineState) -> String {
    match state {
        MachineState::Connecting => "Connecting".into(),
        MachineState::Connected => "Connected".into(),
        MachineState::NeedsLogin => "Needs login".into(),
        MachineState::NeedsUpdate => "Needs update".into(),
        MachineState::Unreachable => "Unreachable".into(),
        MachineState::Blocked => "Blocked".into(),
        MachineState::InboundOnly => "Inbound only".into(),
        MachineState::Other(word) if word.trim().is_empty() => "Unknown".into(),
        MachineState::Other(word) => {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Unknown".into(),
            }
        }
    }
}

fn format_elapsed_since_ms(since_ms: u64) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let secs = now_ms.saturating_sub(since_ms) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

fn panel(theme: &UiTheme) -> Div {
    let surface = if theme.is_dark {
        theme.palette.shell
    } else {
        theme.palette.elevated
    };
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .rounded(px(12.))
        .bg(surface.to_rgba())
        .border_1()
        .border_color(theme.palette.border)
}

fn inset_panel(theme: &UiTheme) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .rounded(px(9.))
        .bg(theme.palette.inset.to_rgba())
        .border_1()
        .border_color(theme.palette.border)
}

fn icon_tile(icon: Icon, tint: Color, size: f32) -> Div {
    let glyph = if size >= 30. { 15. } else { 13. };
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .flex_shrink_0()
        .rounded(px(8.))
        .bg(gpui::Hsla::from(tint.alpha(0.13)))
        .border_1()
        .border_color(gpui::Hsla::from(tint.alpha(0.22)))
        .child(icon.svg(tint).size(px(glyph)))
}

fn badge(_theme: &UiTheme, label: impl Into<SharedString>, tint: Color) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
        .h(px(19.))
        .px(px(6.))
        .rounded(px(5.))
        .border_1()
        .border_color(gpui::Hsla::from(tint.alpha(0.24)))
        .bg(gpui::Hsla::from(tint.alpha(0.10)))
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tint)
        .child(label.into())
}

fn status_badge(_theme: &UiTheme, label: impl Into<SharedString>, tint: Color) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
        .h(px(22.))
        .px(px(8.))
        .rounded_full()
        .bg(gpui::Hsla::from(tint.alpha(0.12)))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tint)
        .child(div().size(px(5.)).rounded_full().bg(gpui::Hsla::from(tint)))
        .child(label.into())
}

#[allow(clippy::too_many_arguments)]
fn action_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon: Option<Icon>,
    kind: ButtonKind,
    theme: &UiTheme,
    sink: &UiCommandSink,
    action: UiAction,
    enabled: bool,
) -> Stateful<Div> {
    let p = theme.palette;
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    let (bg, border, fg, hover_bg, active_bg) = if !enabled {
        (p.inset, p.border, p.disabled, p.inset, p.inset)
    } else {
        match kind {
            ButtonKind::Primary => (
                p.accent,
                p.accent,
                p.accent.ink(),
                p.accent.mix(p.elevated, 0.16),
                p.accent.mix(p.elevated, 0.28),
            ),
            ButtonKind::Secondary => (p.inset, p.border, p.text, p.hover, p.pressed),
            ButtonKind::Danger => (
                p.inset,
                p.border,
                p.danger,
                p.danger.alpha(0.12),
                p.danger.alpha(0.18),
            ),
        }
    };
    let sink = sink.clone();
    let activate =
        Rc::new(move |window: &mut Window, cx: &mut App| emit(&sink, action.clone(), window, cx));
    let click = activate.clone();
    let keys = activate.clone();
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .when(!enabled, |el| el.aria_description("Unavailable"))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(7.))
        .border_1()
        .border_color(border)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .bg(gpui::Hsla::from(bg))
        .when(enabled, move |el| {
            el.cursor_pointer()
                .tab_index(0)
                .hover(move |s| s.bg(gpui::Hsla::from(hover_bg)))
                .active(move |s| s.bg(gpui::Hsla::from(active_bg)))
                .focus_visible(move |s| s.border_color(p.focus))
        })
        .when_some(icon, |el, icon| {
            el.child(icon.svg(fg).size(px(13.)).flex_shrink_0())
        })
        .child(label)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                click(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
}

fn section_header(
    theme: &UiTheme,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: AnyElement,
) -> AnyElement {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .flex_wrap()
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .flex_1()
                .min_w(px(220.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.secondary)
                        .child(subtitle.into()),
                ),
        )
        .child(trailing)
        .into_any_element()
}

fn detail_row(
    theme: &UiTheme,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    mono: bool,
) -> Div {
    let p = theme.palette;
    let value = div()
        .min_w_0()
        .truncate()
        .text_size(px(if mono { 11.5 } else { 12. }))
        .text_color(p.text)
        .when(mono, |el| el.font_family("monospace"))
        .child(value.into());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_w_0()
        .w_full()
        .px(px(12.))
        .py(px(7.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(p.secondary)
                .child(label.into()),
        )
        .child(value)
}

fn callout(_theme: &UiTheme, tone: Color, icon: Icon, body: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .w_full()
        .min_w_0()
        .p(px(10.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui::Hsla::from(tone.alpha(0.22)))
        .bg(gpui::Hsla::from(tone.alpha(0.09)))
        .child(icon.svg(tone).size(px(14.)).flex_shrink_0().mt(px(1.)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .flex_1()
                .min_w_0()
                .child(body),
        )
        .into_any_element()
}

fn notice_text(theme: &UiTheme, text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(px(11.5))
        .text_color(theme.palette.text)
        .child(text.into())
        .into_any_element()
}

fn sub_panel_header(theme: &UiTheme, title: impl Into<SharedString>, count: Option<usize>) -> Div {
    let p = theme.palette;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(14.))
        .py(px(11.))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(title.into()),
        )
        .when_some(count, |el, n| {
            el.child(badge(theme, n.to_string(), p.secondary))
        })
}

fn member_row(
    theme: &UiTheme,
    member: &NetworkMemberRow,
    admin: bool,
    busy: bool,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = theme.palette;
    let short_key: String = member.key.chars().take(12).collect();
    let mut role_parts = Vec::new();
    if !member.inbound.is_empty() {
        role_parts.push(format!("Inbound {}", member.inbound));
    }
    if !member.outbound.is_empty() {
        role_parts.push(format!("Outbound {}", member.outbound));
    }
    if let Some(expiry) = member.expires_at {
        role_parts.push(format!("Expires at Unix {expiry}"));
    }
    role_parts.push(format!("Key {short_key}"));
    let tone = if member.blocked {
        p.danger
    } else if member.is_self {
        p.accent
    } else {
        p.secondary
    };
    let mut badges = div().flex().items_center().gap(px(5.)).flex_shrink_0();
    badges = badges.child(badge(
        theme,
        if member.admin { "Admin" } else { "Member" },
        p.secondary,
    ));
    if member.is_self {
        badges = badges.child(badge(theme, "This device", p.accent));
    }
    if member.blocked {
        badges = badges.child(badge(theme, "Blocked", p.danger));
    }
    let mut buttons = div().flex().items_center().gap(px(6.)).flex_shrink_0();
    if !member.is_self {
        if admin && !member.blocked {
            buttons = buttons.child(action_button(
                format!("network-access-{}", member.key),
                "Access…",
                None,
                ButtonKind::Secondary,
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
                !busy,
            ));
        }
        buttons = buttons.child(action_button(
            format!("network-block-{}", member.key),
            if member.blocked { "Unblock" } else { "Block" },
            None,
            if member.blocked {
                ButtonKind::Secondary
            } else {
                ButtonKind::Danger
            },
            theme,
            sink,
            UiAction::BlockMachine {
                machine: member.key.clone(),
                off: member.blocked,
            },
            !busy,
        ));
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .w_full()
        .min_w_0()
        .px(px(14.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .flex_1()
                .min_w_0()
                .child(icon_tile(
                    if member.is_self {
                        Icon::Monitor
                    } else {
                        Icon::Server
                    },
                    tone,
                    28.,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .min_w_0()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .child(member.name.clone()),
                                )
                                .child(badges),
                        )
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_size(px(11.))
                                .text_color(p.secondary)
                                .child(role_parts.join(" · ")),
                        ),
                ),
        )
        .when(!member.is_self, |el| el.child(buttons))
        .into_any_element()
}

fn invite_row(
    theme: &UiTheme,
    invite: &crate::state::NetworkInviteRow,
    busy: bool,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = theme.palette;
    let mut info = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .min_w_0()
                .text_size(px(12.))
                .text_color(p.text)
                .child(format!(
                    "{} · inbound {} · outbound {}",
                    if invite.admin { "Admin" } else { "Member" },
                    invite.inbound,
                    invite.outbound
                )),
        );
    if let Some(expiry) = invite.invite_expires_at {
        info = info.child(
            div()
                .text_size(px(11.))
                .text_color(p.secondary)
                .child(format!("Invite expires at Unix {expiry}")),
        );
    }
    if let Some(expiry) = invite.expires_at_policy {
        info = info.child(
            div()
                .text_size(px(11.))
                .text_color(p.secondary)
                .child(format!("Access expires at Unix {expiry}")),
        );
    }
    if let Some(joined) = &invite.joined {
        info = info.child(
            div()
                .text_size(px(11.))
                .text_color(p.secondary)
                .child(format!("Joined: {joined}")),
        );
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .w_full()
        .min_w_0()
        .px(px(14.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text)
                                .child(format!("Invite {}", invite.id)),
                        )
                        .child(badge(theme, "Pending", p.warning)),
                )
                .child(info),
        )
        .child(action_button(
            format!("invite-cancel-{}", invite.id),
            "Cancel invite",
            None,
            ButtonKind::Danger,
            theme,
            sink,
            UiAction::CancelNetworkInvite(invite.id.clone()),
            !busy,
        ))
        .into_any_element()
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = &props.theme;
    let p = theme.palette;
    let machines_actions = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .flex_wrap()
        .child(action_button(
            "machines-add",
            "Add SSH / --via machine…",
            Some(Icon::Plus),
            ButtonKind::Primary,
            theme,
            sink,
            UiAction::OpenDialog(DialogKind::AddMachine),
            !props.busy,
        ))
        .child(action_button(
            "machines-refresh",
            "Refresh",
            Some(Icon::RefreshCw),
            ButtonKind::Secondary,
            theme,
            sink,
            UiAction::RefreshMachines,
            !props.busy,
        ));
    let machines_header = section_header(
        theme,
        "Machines",
        "SSH hosts and --via commands that run terminals on another computer.",
        machines_actions.into_any_element(),
    );

    let mut machines_list = div().flex().flex_col().gap(px(12.)).w_full().min_w_0();
    if props.machines.is_empty() {
        let body = if props.busy {
            div()
                .flex()
                .items_center()
                .justify_center()
                .py(px(28.))
                .child(crate::motion::loading_row(
                    p.secondary,
                    p.secondary,
                    "Loading machines…",
                ))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .py(px(28.))
                .px(px(20.))
                .child(icon_tile(Icon::Server, p.secondary, 32.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child("No machines yet"),
                )
                .child(
                    div()
                        .max_w(px(360.))
                        .text_center()
                        .text_size(px(11.5))
                        .text_color(p.secondary)
                        .child(
                            "Add an SSH host or a --via command to run terminals on another computer.",
                        ),
                )
                .into_any_element()
        };
        machines_list = machines_list.child(panel(theme).child(body));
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
        let machine_state = MachineState::parse(&machine.state);
        let needs_login = matches!(machine_state, MachineState::NeedsLogin);
        let needs_update = matches!(machine_state, MachineState::NeedsUpdate);
        let connected = machine.is_connected();
        let state_color = state_tone(theme, &machine_state);
        let host = if machine.host.is_empty() {
            "Not reported".to_owned()
        } else {
            machine.host.clone()
        };
        let host_version = if machine.version.is_empty() {
            host
        } else {
            format!("{host} · {}", machine.version)
        };
        let session = machine.session.clone().unwrap_or_else(|| "Default".into());

        let mut details = inset_panel(theme)
            .child(detail_row(
                theme,
                "Host / core version",
                host_version,
                false,
            ))
            .child(detail_row(theme, "Session", session, false));
        if let Some(since) = machine.since_ms {
            details = details.child(detail_row(
                theme,
                "Offline for",
                format_elapsed_since_ms(since),
                false,
            ));
        }

        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .w_full()
            .min_w_0()
            .px(px(16.))
            .pt(px(14.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_1()
                    .min_w_0()
                    .child(icon_tile(Icon::Server, state_color, 32.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .min_w_0()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.text)
                                            .child(machine.name.clone()),
                                    )
                                    .child(badge(theme, transport_label(machine), p.secondary))
                                    .when(machine.temporary, |el| {
                                        el.child(badge(theme, "Temporary", p.warning))
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(p.secondary)
                                    .child(machine.target.clone()),
                            ),
                    ),
            )
            .child(status_badge(
                theme,
                state_label(&machine_state),
                state_color,
            ));

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .min_w_0()
            .px(px(16.))
            .pb(px(14.))
            .child(details);

        if let Some(member) = &machine.shadows_network {
            body = body.child(callout(
                theme,
                p.warning,
                Icon::Network,
                notice_text(
                    theme,
                    format!(
                        "This SSH entry overrides network member {member} with the same core identity."
                    ),
                ),
            ));
        }
        if let Some(why) = &machine.why
            && !why.trim().is_empty()
        {
            body = body.child(callout(
                theme,
                p.warning,
                Icon::TriangleAlert,
                notice_text(theme, why.clone()),
            ));
        }
        if machine.keeps_running_after_logout == Some(false) {
            let mut text = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .min_w_0()
                .child(notice_text(
                    theme,
                    "Remote user linger is disabled, so the background core stops when you log out.",
                ));
            if let Some(user) = &machine.logout_linger_user {
                let cmd = format!("sudo loginctl enable-linger -- {user}");
                text = text.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .flex_wrap()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w(px(160.))
                                .h(px(28.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .bg(p.content.to_rgba())
                                .border_1()
                                .border_color(p.border)
                                .child(
                                    div()
                                        .truncate()
                                        .min_w_0()
                                        .font_family("monospace")
                                        .text_size(px(11.))
                                        .text_color(p.text)
                                        .child(cmd.clone()),
                                ),
                        )
                        .child(action_button(
                            format!("machine-linger-copy-{}", machine.name),
                            "Copy command",
                            Some(Icon::Copy),
                            ButtonKind::Secondary,
                            theme,
                            sink,
                            UiAction::CopyText(cmd),
                            true,
                        )),
                );
            }
            body = body.child(callout(
                theme,
                p.warning,
                Icon::TriangleAlert,
                text.into_any_element(),
            ));
        }

        let rename_row = div()
            .flex()
            .items_end()
            .gap(px(8.))
            .w_full()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(field))
            .child(action_button(
                format!("machine-rename-{}", machine.name),
                "Rename",
                None,
                ButtonKind::Secondary,
                theme,
                sink,
                UiAction::RenameMachine {
                    old_name: machine.name.clone(),
                    new_name,
                },
                can_rename,
            ));
        body = body.child(rename_row);
        if !valid_name(draft.read(cx).trim()) {
            body = body.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.danger)
                    .child("Use a nonempty name without spaces or slashes."),
            );
        }

        let mut left_actions = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .child(action_button(
                format!("machine-connect-{}", machine.name),
                if connected { "Reconnect" } else { "Connect" },
                Some(if connected {
                    Icon::RefreshCw
                } else {
                    Icon::Plug
                }),
                if connected {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Primary
                },
                theme,
                sink,
                UiAction::ConnectMachine(machine.name.clone()),
                !props.busy,
            ))
            .child(action_button(
                format!("machine-pull-doc-{}", machine.name),
                "Pull layout",
                None,
                ButtonKind::Secondary,
                theme,
                sink,
                UiAction::PullRemoteDoc(machine.name.clone()),
                !props.busy && connected,
            ))
            .child(action_button(
                format!("machine-push-doc-{}", machine.name),
                "Push layout",
                None,
                ButtonKind::Secondary,
                theme,
                sink,
                UiAction::PushRemoteDoc(machine.name.clone()),
                !props.busy && connected,
            ));
        if needs_login {
            left_actions = left_actions.child(action_button(
                format!("machine-login-{}", machine.name),
                "Login…",
                Some(Icon::UserCheck),
                ButtonKind::Primary,
                theme,
                sink,
                UiAction::LoginMachine(machine.name.clone()),
                !props.busy,
            ));
        }
        if needs_update {
            left_actions = left_actions.child(action_button(
                format!("machine-update-{}", machine.name),
                "Update core",
                Some(Icon::Download),
                ButtonKind::Primary,
                theme,
                sink,
                UiAction::UpdateMachineCore(machine.name.clone()),
                !props.busy,
            ));
        }
        if machine.shadows_network.is_some() {
            left_actions = left_actions.child(action_button(
                format!("machine-rm-ssh-{}", machine.name),
                "Remove SSH only",
                None,
                ButtonKind::Secondary,
                theme,
                sink,
                UiAction::RemoveMachineSshOnly(machine.name.clone()),
                !props.busy,
            ));
        }
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .flex_wrap()
            .w_full()
            .border_t_1()
            .border_color(p.border)
            .px(px(16.))
            .py(px(10.))
            .child(left_actions)
            .child(action_button(
                format!("machine-remove-{}", machine.name),
                "Remove",
                Some(Icon::Trash2),
                ButtonKind::Danger,
                theme,
                sink,
                UiAction::RemoveMachine(machine.name.clone()),
                !props.busy,
            ));

        machines_list = machines_list.child(
            panel(theme)
                .id(format!("machine-card-{}", machine.name))
                .aria_label(format!("{} · {}", machine.name, connection_label(machine)))
                .child(header)
                .child(body)
                .child(footer),
        );
    }

    let network = &props.network;
    let supports_network = props.core_runtime.supports("network.status");
    let network_trailing = if supports_network {
        status_badge(
            theme,
            if network.enabled {
                "Enabled"
            } else {
                "Not joined"
            },
            if network.enabled {
                p.success
            } else {
                p.secondary
            },
        )
        .into_any_element()
    } else {
        badge(theme, "Unavailable", p.secondary).into_any_element()
    };
    let network_header = section_header(
        theme,
        "Iroh network",
        "Connect remote cores through your private network without SSH.",
        network_trailing,
    );

    if !supports_network {
        let card =
            panel(theme)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(16.))
                        .py(px(14.))
                        .child(icon_tile(Icon::Network, p.secondary, 32.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .child("Not available"),
                                )
                                .child(div().text_size(px(11.5)).text_color(p.secondary).child(
                                    "This herdr-core build does not expose network.* methods.",
                                )),
                        ),
                )
                .into_any_element();
        return div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .w_full()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .min_w_0()
                    .child(machines_header)
                    .child(machines_list),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .min_w_0()
                    .child(network_header)
                    .child(card),
            )
            .into_any_element();
    }

    let role_text = if network.enabled {
        if network.admin { "Admin" } else { "Member" }
    } else {
        "Not joined"
    };
    let mut network_details = inset_panel(theme)
        .child(detail_row(
            theme,
            "Node ID",
            if network.node_id.is_empty() {
                "Not reported".to_owned()
            } else {
                network.node_id.clone()
            },
            true,
        ))
        .when_some(network.mode.clone(), |el, mode| {
            el.child(detail_row(theme, "Mode", mode, false))
        })
        .when_some(network.cloud_url.clone(), |el, url| {
            el.child(detail_row(theme, "Cloud URL", url, false))
        });
    if let Some(fp) = network.fingerprint.clone() {
        network_details = network_details.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .min_w_0()
                .w_full()
                .pl(px(12.))
                .pr(px(8.))
                .py(px(4.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .text_color(p.secondary)
                        .child("Fingerprint"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_1()
                        .min_w_0()
                        .justify_end()
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .font_family("monospace")
                                .text_size(px(11.5))
                                .text_color(p.text)
                                .child(fp.clone()),
                        )
                        .child(action_button(
                            "network-copy-fingerprint",
                            "Copy",
                            Some(Icon::Copy),
                            ButtonKind::Secondary,
                            theme,
                            sink,
                            UiAction::CopyText(fp),
                            true,
                        )),
                ),
        );
    }
    network_details = network_details.child(detail_row(theme, "Role", role_text, false));
    network_details = network_details.child(detail_row(
        theme,
        "Relay",
        if network.relay_url.is_empty() {
            "Not reported".to_owned()
        } else {
            network.relay_url.clone()
        },
        false,
    ));
    if !network.relays.is_empty() {
        network_details = network_details.child(detail_row(
            theme,
            "Relays",
            network.relays.join(", "),
            false,
        ));
    }
    if !network.relay_state.is_empty() {
        network_details = network_details.child(detail_row(
            theme,
            "Relay state",
            network.relay_state.clone(),
            false,
        ));
    }
    if let Some(state) = network.sync_state.clone() {
        network_details = network_details.child(detail_row(theme, "Sync state", state, false));
    }
    if let Some(exp) = network.ticket_exp {
        network_details = network_details.child(detail_row(
            theme,
            "Ticket expires",
            format!("Unix {exp}"),
            false,
        ));
    }

    let mut network_body = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .w_full()
        .min_w_0()
        .px(px(16.))
        .py(px(14.));
    if network.equivocated {
        network_body = network_body.child(callout(
            theme,
            p.danger,
            Icon::Shield,
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text)
                .child(
                    "Security warning: an equivocated core identity was detected on the network.",
                )
                .into_any_element(),
        ));
    }
    network_body = network_body
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(icon_tile(
                    Icon::Network,
                    if network.enabled {
                        p.accent
                    } else {
                        p.secondary
                    },
                    32.,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text)
                                .child("This core"),
                        )
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_size(px(11.5))
                                .text_color(p.secondary)
                                .child(if network.enabled {
                                    "Network enabled"
                                } else {
                                    "No active network"
                                }),
                        ),
                ),
        )
        .child(network_details);
    if let Some(err) = &network.sync_error
        && !err.trim().is_empty()
    {
        network_body = network_body.child(callout(
            theme,
            p.danger,
            Icon::TriangleAlert,
            notice_text(theme, format!("Sync error: {err}")),
        ));
    }
    for (local, net) in &network.shadowed {
        network_body = network_body.child(callout(
            theme,
            p.warning,
            Icon::Network,
            notice_text(
                theme,
                format!("Network member {net} is overridden by SSH machine {local}."),
            ),
        ));
    }

    let network_actions_left = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .flex_wrap()
        .flex_1()
        .min_w_0()
        .child(action_button(
            "network-login",
            "Join with hosted login…",
            Some(Icon::ExternalLink),
            ButtonKind::Primary,
            theme,
            sink,
            UiAction::OpenDialog(DialogKind::HostedLogin),
            !props.busy && !network.enabled,
        ))
        .child(action_button(
            "network-login-cancel",
            "Cancel login",
            None,
            ButtonKind::Secondary,
            theme,
            sink,
            UiAction::CancelHostedLogin,
            !props.busy && !network.enabled,
        ))
        .child(action_button(
            "network-relay",
            "Set relay…",
            None,
            ButtonKind::Secondary,
            theme,
            sink,
            UiAction::OpenDialog(DialogKind::SetNetworkRelay {
                current: network.relay_url.clone(),
            }),
            !props.busy && network.enabled,
        ))
        .child(action_button(
            "network-invite",
            "Create invite…",
            None,
            ButtonKind::Secondary,
            theme,
            sink,
            UiAction::OpenDialog(DialogKind::CreateNetworkInvite),
            !props.busy,
        ))
        .child(action_button(
            "network-copy-node",
            "Copy node ID",
            Some(Icon::Copy),
            ButtonKind::Secondary,
            theme,
            sink,
            UiAction::CopyText(network.node_id.clone()),
            !network.node_id.is_empty(),
        ));
    let network_footer = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .flex_wrap()
        .w_full()
        .border_t_1()
        .border_color(p.border)
        .px(px(16.))
        .py(px(10.))
        .child(network_actions_left)
        .child(action_button(
            "network-leave",
            "Leave network",
            None,
            ButtonKind::Danger,
            theme,
            sink,
            UiAction::LeaveNetwork,
            !props.busy && network.enabled,
        ));

    let mut devices_panel = panel(theme).child(sub_panel_header(
        theme,
        "Devices",
        Some(network.members.len()),
    ));
    if network.members.is_empty() {
        devices_panel = devices_panel.child(
            div()
                .px(px(14.))
                .pb(px(14.))
                .text_size(px(11.5))
                .text_color(p.secondary)
                .child("No network devices reported."),
        );
    } else {
        for (index, member) in network.members.iter().enumerate() {
            let mut row = div()
                .flex()
                .w_full()
                .min_w_0()
                .when(index > 0, |el| el.border_t_1().border_color(p.border));
            row = row.child(member_row(theme, member, network.admin, props.busy, sink));
            devices_panel = devices_panel.child(row);
        }
    }

    let mut invites_panel = panel(theme).child(sub_panel_header(
        theme,
        "Pending invites",
        Some(network.invites.len()),
    ));
    if network.invites.is_empty() {
        invites_panel = invites_panel.child(
            div()
                .px(px(14.))
                .pb(px(14.))
                .text_size(px(11.5))
                .text_color(p.secondary)
                .child("No pending invites."),
        );
    } else {
        for (index, invite) in network.invites.iter().enumerate() {
            let mut row = div()
                .flex()
                .w_full()
                .min_w_0()
                .when(index > 0, |el| el.border_t_1().border_color(p.border));
            row = row.child(invite_row(theme, invite, props.busy, sink));
            invites_panel = invites_panel.child(row);
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(24.))
        .w_full()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w_full()
                .min_w_0()
                .child(machines_header)
                .child(machines_list),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .w_full()
                .min_w_0()
                .child(network_header)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .w_full()
                        .min_w_0()
                        .child(panel(theme).child(network_body).child(network_footer))
                        .child(devices_panel)
                        .child(invites_panel),
                ),
        )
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
