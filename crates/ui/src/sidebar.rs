//! Original Hergo frameless macOS sidebar rendered directly over `p.shell`.
use std::{
    cell::Cell,
    collections::BTreeMap,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{
    AnimationExt as _, AnyElement, App, Context, CursorStyle, FontWeight, Render, SharedString,
    SpringAnimation, Transformation, Window, WindowControlArea, div, prelude::*, px, radians,
    relative,
};
use gpui_component::tooltip::Tooltip;
use herdr_design::{Color, Icon, MENU_PADDING, Palette, agent_mark};
use herdr_sidebar_info::Entry;
use herdr_workspace::machine::{MachineInfo, MachineState};
use herdr_workspace::projection::{AgentFilter, AgentProjection, SpaceProjection};
use herdr_workspace::status::ProgramState;

use crate::{
    chrome::{icon_button, spinning_icon_button},
    settings::{Field, text_field},
    state::{
        AppUpdateStatus, ConnectionState, DialogKind, FinishedTerminalRow, SettingsSection,
        SidebarProps, UiAction, UiCommandSink, emit,
    },
    status_mark,
};

const DEFAULT_WIDTH: f32 = 248.;
const MIN_WIDTH: f32 = 220.;
const MAX_WIDTH: f32 = 320.;

pub fn clamp_width(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(MIN_WIDTH, MAX_WIDTH)
    } else {
        DEFAULT_WIDTH
    }
}

#[derive(Clone)]
struct SidebarDrag {
    width: f32,
    start_x: Rc<Cell<f32>>,
}

/// Resizing has no floating thumbnail; the pointer remains on the divider.
pub(crate) struct ResizePreview;
impl Render for ResizePreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(crate) fn info_summary(entry: &Entry) -> String {
    let i = &entry.info;
    let mut parts = Vec::new();
    if !i.branch.is_empty() {
        parts.push(i.branch.clone());
    } else if !i.path.is_empty() {
        parts.push(i.path.clone());
    }
    if i.ahead > 0 {
        parts.push(format!("↑{}", i.ahead));
    }
    if i.behind > 0 {
        parts.push(format!("↓{}", i.behind));
    }
    if let Some(port) = i.ports.first() {
        parts.push(if i.ports.len() > 1 {
            format!(":{port} +{}", i.ports.len() - 1)
        } else {
            format!(":{port}")
        });
    }
    parts.join(" · ")
}

fn agent_filter_label(filter: AgentFilter) -> &'static str {
    match filter {
        AgentFilter::All => "All",
        AgentFilter::NeedsAttention => "Attention",
        AgentFilter::Working => "Working",
        AgentFilter::ThisWorkspace => "Here",
    }
}

fn ports_summary(ports: &[u16]) -> String {
    match ports.first() {
        None => String::new(),
        Some(port) if ports.len() > 1 => format!(":{port} +{}", ports.len() - 1),
        Some(port) => format!(":{port}"),
    }
}

fn space_row(
    space: &SpaceProjection,
    props: &SidebarProps,
    sink: &UiCommandSink,
    cx: &App,
    indented: bool,
) -> AnyElement {
    let p = props.theme.palette;
    let selected = space.is_active;
    let fill = if props.theme.window_active {
        p.row_selected
    } else {
        p.selected
    };
    let click_sink = sink.clone();
    let menu_sink = sink.clone();
    let id = space.id.clone();
    let menu_id = id.clone();
    let info = props.sidebar_info.get(&space.id).map(|e| &e.info);
    let branch = info.map(|i| i.branch.as_str()).unwrap_or("");
    let ahead = info.map_or(0, |i| i.ahead);
    let behind = info.map_or(0, |i| i.behind);
    let ports = info.map(|i| ports_summary(&i.ports)).unwrap_or_default();

    let summary = props
        .sidebar_info
        .get(&space.id)
        .map(info_summary)
        .unwrap_or_else(|| {
            if !space.cwd.is_empty() {
                space.cwd.clone()
            } else {
                space
                    .worktree
                    .as_ref()
                    .map(|w| w.checkout_path.clone())
                    .unwrap_or_default()
            }
        });
    let tooltip = format!(
        "{} · {}{}",
        space.name,
        status_mark::label(space.representative.as_ref()),
        if summary.is_empty() {
            String::new()
        } else {
            format!("\n{summary}")
        }
    );

    let show_status = matches!(
        space.representative,
        Some(
            ProgramState::Working
                | ProgramState::Blocked
                | ProgramState::Error
                | ProgramState::Done
        )
    );
    let leading = if show_status {
        status_mark::render(space.representative.as_ref(), &props.theme, cx)
    } else {
        let dot_color = if selected {
            p.accent
        } else {
            p.tertiary.alpha(0.42)
        };
        div()
            .size(px(14.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(gpui::Hsla::from(dot_color)),
            )
            .into_any_element()
    };

    let two_line = !branch.is_empty() && (!ports.is_empty() || branch.len() > 12);
    let mut row = div()
        .id(format!("sidebar-space-{}", space.id))
        .flex()
        .w_full()
        .min_w_0()
        .pl(px(if indented { 18. } else { 8. }))
        .pr(px(8.))
        .rounded(px(7.))
        .cursor_pointer()
        .focusable()
        .when(selected, |d| d.bg(gpui::Hsla::from(fill)))
        .hover(move |d| d.bg(gpui::Hsla::from(if selected { fill } else { p.hover })))
        .focus_visible(move |d| d.border_2().border_color(p.focus))
        .role(gpui::Role::Button)
        .aria_label(tooltip.clone())
        .aria_selected(selected)
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx));

    if two_line {
        row = row
            .flex_col()
            .gap(px(2.))
            .py(px(5.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .w_full()
                    .min_w_0()
                    .child(leading)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                            .text_color(p.text)
                            .child(space.name.clone()),
                    )
                    .when(ahead > 0, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(p.success)
                                .child(format!("↑{ahead}")),
                        )
                    })
                    .when(behind > 0, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(p.warning)
                                .child(format!("↓{behind}")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .w_full()
                    .min_w_0()
                    .pl(px(20.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(p.tertiary)
                            .child(branch.to_owned()),
                    )
                    .when(!ports.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(p.success)
                                .child(Icon::Globe.svg(p.success).size(px(10.)))
                                .child(ports),
                        )
                    }),
            );
    } else {
        row = row
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .min_w(px(68.))
                    .truncate()
                    .text_size(px(13.))
                    .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                    .text_color(p.text)
                    .child(space.name.clone()),
            )
            .when(!branch.is_empty(), |d| {
                d.child(
                    div()
                        .flex_shrink_1()
                        .min_w_0()
                        .max_w(px((props.width * 0.30).clamp(48., 84.)))
                        .truncate()
                        .text_size(px(11.))
                        .text_color(p.tertiary)
                        .child(branch.to_owned()),
                )
            })
            .when(ahead > 0, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(p.success)
                        .child(format!("↑{ahead}")),
                )
            })
            .when(behind > 0, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(p.warning)
                        .child(format!("↓{behind}")),
                )
            })
            .when(!ports.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(p.success)
                        .child(Icon::Globe.svg(p.success).size(px(10.)))
                        .child(ports),
                )
            });
    }

    row.on_click(move |_, window, cx| {
        emit(&click_sink, UiAction::SelectSpace(id.clone()), window, cx)
    })
    .on_mouse_down(gpui::MouseButton::Right, move |event, window, cx| {
        cx.stop_propagation();
        emit(
            &menu_sink,
            UiAction::OpenSpaceContextMenu {
                space_id: menu_id.clone(),
                x: event.position.x.into(),
                y: event.position.y.into(),
            },
            window,
            cx,
        );
    })
    .into_any_element()
}

fn format_elapsed(status_ms: Option<u64>, now_ms: u64) -> Option<String> {
    let since = status_ms?;
    let secs = now_ms.saturating_sub(since) / 1000;
    if secs < 60 {
        Some(format!("{secs}s"))
    } else if secs < 3600 {
        Some(format!("{}m", secs / 60))
    } else {
        Some(format!("{}h", secs / 3600))
    }
}

fn matches_agent_query(query: &str, agent: &AgentProjection) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    if let Some((raw_key, raw_val)) = q.split_once('=') {
        let key = raw_key.trim();
        let val = raw_val.trim();
        if !key.is_empty() {
            return agent.labels.iter().any(|(k, v)| {
                k.to_ascii_lowercase() == key
                    && (val.is_empty() || v.to_ascii_lowercase().contains(val))
            });
        }
    }
    [
        agent.agent_name.as_str(),
        agent.title.as_str(),
        agent.space_name.as_deref().unwrap_or(""),
        agent.status_msg.as_str(),
        agent.cwd.as_str(),
    ]
    .iter()
    .any(|part| part.to_ascii_lowercase().contains(&q))
        || agent.labels.iter().any(|(k, v)| {
            k.to_ascii_lowercase().contains(&q) || v.to_ascii_lowercase().contains(&q)
        })
}

fn machine_status_badge(
    state: MachineState,
    why: Option<&str>,
    p: &Palette,
) -> (Color, &'static str, bool, bool) {
    match state {
        MachineState::Connected => (p.success, "Connected", true, false),
        MachineState::Connecting => (p.secondary, "Connecting…", false, true),
        MachineState::NeedsLogin => (p.warning, "Needs login", false, false),
        MachineState::NeedsUpdate => (p.warning, "Needs update", true, false),
        MachineState::InboundOnly => (p.accent, "Inbound only", true, false),
        MachineState::Blocked => (p.danger, "Blocked", false, false),
        MachineState::Unreachable | MachineState::Other(_) => {
            if why.is_some_and(|w| !w.is_empty()) {
                (p.warning, "Unreachable", false, false)
            } else {
                (p.warning, "Connection unavailable", false, false)
            }
        }
    }
}

fn agent_row(
    agent: &AgentProjection,
    grouped: bool,
    now_ms: u64,
    props: &SidebarProps,
    sink: &UiCommandSink,
    cx: &App,
) -> AnyElement {
    let p = props.theme.palette;
    let selected = props.selected_agent.as_deref() == Some(agent.address.as_str());
    let fill = if props.theme.window_active {
        p.row_selected
    } else {
        p.selected
    };
    let click_sink = sink.clone();
    let menu_sink = sink.clone();
    let address = agent.address.clone();
    let menu_address = address.clone();
    let status_text = status_mark::label(agent.program_state.as_ref()).to_owned();
    let status_tint = match agent.program_state.as_ref() {
        Some(ProgramState::Idle) | None => p.tertiary,
        other => status_mark::color(other, &p),
    };
    let indent = (agent.depth.min(4) as f32) * 12.0;
    let elapsed = format_elapsed(agent.status_ms, now_ms);
    let subline = if !agent.status_msg.trim().is_empty() {
        agent.status_msg.clone()
    } else if !grouped {
        agent
            .space_name
            .clone()
            .unwrap_or_else(|| "Unassigned".into())
    } else {
        String::new()
    };
    let tooltip = format!(
        "{} · {}\n{}\n{}",
        agent.title, status_text, agent.cwd, agent.status_msg
    );
    div()
        .id(format!("sidebar-agent-{}", agent.address))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .min_w_0()
        .pl(px(8. + indent))
        .pr(px(8.))
        .py(px(5.))
        .when(agent.depth > 0, |d| d.border_l_1().border_color(p.border))
        .rounded(px(props.theme.shape.row))
        .cursor_pointer()
        .focusable()
        .when(selected, |d| d.bg(gpui::Hsla::from(fill)))
        .hover(move |d| d.bg(gpui::Hsla::from(if selected { fill } else { p.hover })))
        .focus_visible(move |d| d.border_2().border_color(p.focus))
        .role(gpui::Role::Button)
        .aria_label(tooltip.clone())
        .aria_selected(selected)
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .when_some(agent_mark(&agent.agent_name), |d, mark| {
            d.child(mark.into_element(props.theme.is_dark, px(15.), p.secondary))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .child(agent.agent_name.clone()),
                        )
                        .when(agent.keep, |d| {
                            d.child(div().text_size(px(10.)).text_color(p.accent).child("keep"))
                        }),
                )
                .when(!subline.is_empty(), |d| {
                    d.child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(p.secondary)
                            .child(subline),
                    )
                })
                .when_some(agent.progress, |d, pct| {
                    let clamped = pct.min(100);
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .mt(px(2.))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(gpui::Hsla::from(p.border))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(f32::from(clamped) / 100.0))
                                            .rounded_full()
                                            .bg(gpui::Hsla::from(p.accent)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(p.tertiary)
                                    .child(format!("{clamped}%")),
                            ),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .flex_shrink_0()
                .child(status_mark::render(
                    agent.program_state.as_ref(),
                    &props.theme,
                    cx,
                ))
                .when(agent.first_message_error.is_some(), |d| {
                    d.child(
                        div()
                            .size(px(5.))
                            .rounded_full()
                            .bg(gpui::Hsla::from(p.danger)),
                    )
                })
                .when(agent.unread, |d| {
                    d.child(
                        div()
                            .size(px(5.))
                            .rounded_full()
                            .bg(gpui::Hsla::from(p.warning)),
                    )
                })
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(status_tint)
                        .child(match elapsed {
                            Some(e) => format!("{status_text} · {e}"),
                            None => status_text,
                        }),
                ),
        )
        .on_click(move |_, window, cx| {
            emit(
                &click_sink,
                UiAction::SelectAgent(address.clone()),
                window,
                cx,
            )
        })
        .on_mouse_down(gpui::MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            emit(
                &menu_sink,
                UiAction::OpenPaneContextMenu {
                    pane_id: menu_address.clone(),
                    x: event.position.x.into(),
                    y: event.position.y.into(),
                },
                window,
                cx,
            );
        })
        .into_any_element()
}

fn finished_terminal_row(
    row: &FinishedTerminalRow,
    props: &SidebarProps,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = props.theme.palette;
    let status = match (row.exit_code, row.signal, row.reason.as_deref()) {
        (Some(code), _, _) => format!("exit {code}"),
        (_, Some(sig), _) => format!("sig {sig}"),
        (_, _, Some(r)) => r.to_owned(),
        _ => "finished".to_owned(),
    };
    div()
        .id(format!("sidebar-finished-{}", row.address))
        .flex()
        .items_center()
        .gap(px(4.))
        .w_full()
        .min_w_0()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(props.theme.shape.row))
        .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(p.secondary)
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(10.5))
                        .text_color(p.tertiary)
                        .child(match row.machine.as_deref() {
                            Some(m) => format!("{m} · {status}"),
                            None => status,
                        }),
                ),
        )
        .child(icon_button(
            format!("fin-view-{}", row.address),
            Icon::File,
            "View output",
            false,
            UiAction::ReadTerminalOutput {
                address: row.address.clone(),
                lines: 2000,
            },
            &props.theme,
            sink,
        ))
        .child(icon_button(
            format!("fin-restart-{}", row.address),
            Icon::RotateCw,
            "Restart terminal",
            false,
            UiAction::RestartPane(row.address.clone()),
            &props.theme,
            sink,
        ))
        .child(icon_button(
            format!("fin-rm-{}", row.address),
            Icon::Trash2,
            "Remove terminal",
            false,
            UiAction::RemoveTerminal(row.address.clone()),
            &props.theme,
            sink,
        ))
        .into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MachineKind {
    Local,
    Ssh,
    Via,
    Network,
}

impl MachineKind {
    fn from_machine(machine: &MachineInfo) -> Self {
        if machine.network {
            Self::Network
        } else if machine.via || machine.temporary {
            Self::Via
        } else {
            Self::Ssh
        }
    }

    const fn icon(self) -> Icon {
        match self {
            Self::Local => Icon::Monitor,
            Self::Ssh => Icon::Server,
            Self::Via => Icon::Box,
            Self::Network => Icon::Network,
        }
    }
}

struct MachineGroup<'a> {
    machine: Option<String>,
    kind: MachineKind,
    title: String,
    dot_color: Color,
    status_label: &'static str,
    ready: bool,
    connecting: bool,
    spaces: Vec<&'a SpaceProjection>,
}

fn machine_header(
    group: &MachineGroup<'_>,
    collapsed: bool,
    props: &SidebarProps,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = props.theme.palette;
    let machine = group.machine.as_ref();
    let title = &group.title;
    let dot_color = group.dot_color;
    let status_label = group.status_label;
    let can_create = group.ready;
    let key = machine.cloned().unwrap_or_default();
    let toggle_sink = sink.clone();
    let toggle_key = key.clone();
    let icon = group.kind.icon();
    let disclosure = Icon::ChevronRight
        .svg(p.tertiary)
        .size(px(11.))
        .flex_shrink_0()
        .with_spring(
            SharedString::from(format!("machine-chevron-{key}")),
            SpringAnimation::new(crate::motion::CHEVRON_SPRING).to(if collapsed {
                0.0_f32
            } else {
                std::f32::consts::FRAC_PI_2
            }),
            |el, rad| el.with_transformation(Transformation::rotate(radians(rad))),
        );
    let action_btn = if can_create {
        icon_button(
            format!("machine-new-{key}"),
            Icon::Plus,
            format!("New workspace on {title}"),
            false,
            UiAction::CreateWorkspaceOnMachine(machine.cloned()),
            &props.theme,
            sink,
        )
        .size(px(23.))
    } else if let Some(name) = machine {
        spinning_icon_button(
            format!("machine-retry-{key}"),
            Icon::RotateCw,
            format!("Connect to {title}"),
            false,
            group.connecting,
            UiAction::ConnectMachine(name.clone()),
            &props.theme,
            sink,
        )
        .size(px(23.))
    } else {
        spinning_icon_button(
            format!("machine-retry-{key}"),
            Icon::RotateCw,
            "Reconnect core",
            false,
            group.connecting,
            UiAction::ReconnectCore,
            &props.theme,
            sink,
        )
        .size(px(23.))
    };

    div()
        .id(format!("sidebar-machine-row-{key}"))
        .flex()
        .items_center()
        .gap(px(2.))
        .h(px(26.))
        .w_full()
        .child(
            div()
                .id(format!("sidebar-machine-{key}"))
                .aria_label(format!("{title}, {status_label}"))
                .flex()
                .items_center()
                .gap(px(7.))
                .flex_1()
                .min_w_0()
                .h_full()
                .px(px(8.))
                .rounded(px(props.theme.shape.row))
                .cursor_pointer()
                .focusable()
                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                .text_color(p.secondary)
                .text_size(px(12.))
                .child(icon.svg(p.secondary).size(px(13.)).flex_shrink_0())
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .child(
                    div()
                        .size(px(6.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(gpui::Hsla::from(dot_color)),
                )
                .child(disclosure)
                .on_click(move |_, window, cx| {
                    emit(
                        &toggle_sink,
                        UiAction::ToggleMachineCollapsed(toggle_key.clone()),
                        window,
                        cx,
                    )
                }),
        )
        .child(action_btn)
        .into_any_element()
}

fn search_pill(
    props: &SidebarProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = props.theme.palette;
    if !props.filter_open && props.filter_query.is_empty() {
        let sink = sink.clone();
        return div()
            .id("sidebar-search-pill")
            .flex()
            .items_center()
            .gap(px(7.))
            .w_full()
            .h(px(29.))
            .px(px(10.))
            .rounded(px(7.))
            .bg(gpui::Hsla::from(if props.theme.is_dark {
                p.inset
            } else {
                p.elevated
            }))
            .border_1()
            .border_color(p.border)
            .cursor_pointer()
            .focusable()
            .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
            .text_size(px(12.))
            .text_color(p.tertiary)
            .child(Icon::Search.svg(p.tertiary).size(px(13.)).flex_shrink_0())
            .child(div().flex_1().child("Search"))
            .child(
                div()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(10.))
                    .text_color(p.tertiary.alpha(0.75))
                    .child("⌘K"),
            )
            .on_click(move |_, window, cx| emit(&sink, UiAction::ToggleSidebarFilter, window, cx))
            .into_any_element();
    }

    let change_sink = sink.clone();
    let clear_sink = sink.clone();
    let esc_sink = sink.clone();
    div()
        .id("sidebar-search-input-wrap")
        .flex()
        .items_center()
        .gap(px(4.))
        .w_full()
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                emit(&esc_sink, UiAction::ToggleSidebarFilter, window, cx);
            }
        })
        .child(div().flex_1().min_w_0().child(text_field(
            Field {
                id: "sidebar-filter-field".into(),
                label: "",
                value: &props.filter_query,
                placeholder: "Search spaces or agents",
                disabled: false,
                autofocus: true,
            },
            window,
            cx,
            move |value, window, cx| {
                emit(&change_sink, UiAction::SetSidebarFilter(value), window, cx)
            },
            None,
        )))
        .child(icon_button(
            "sidebar-filter-clear",
            Icon::X,
            "Clear search",
            false,
            UiAction::ToggleSidebarFilter,
            &props.theme,
            &clear_sink,
        ))
        .into_any_element()
}

pub fn render(
    props: &SidebarProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let p = props.theme.palette;
    let width = clamp_width(props.width);
    let query = props.filter_query.trim().to_ascii_lowercase();
    let matches_query = |parts: &[&str]| -> bool {
        query.is_empty()
            || parts
                .iter()
                .any(|s| s.to_ascii_lowercase().contains(&query))
    };

    let mut filtered_spaces: Vec<&SpaceProjection> = Vec::new();
    for space in &props.projection.spaces {
        let info_branch = props
            .sidebar_info
            .get(&space.id)
            .map(|e| e.info.branch.as_str())
            .unwrap_or("");
        let wt_path = space
            .worktree
            .as_ref()
            .map(|w| w.checkout_path.as_str())
            .unwrap_or("");
        if matches_query(&[&space.name, info_branch, &space.cwd, wt_path]) {
            filtered_spaces.push(space);
        }
    }

    // Group spaces into "This computer" + known remote machines (including empty/unreachable ones).
    let mut machine_buckets: Vec<MachineGroup<'_>> = Vec::new();
    let local_ready = matches!(props.connection, ConnectionState::Connected { .. });
    let local_spaces: Vec<&SpaceProjection> = filtered_spaces
        .iter()
        .copied()
        .filter(|s| s.machine.is_none())
        .collect();
    let local_connecting = matches!(
        props.connection,
        ConnectionState::Connecting | ConnectionState::Reconnecting { .. }
    );
    machine_buckets.push(MachineGroup {
        machine: None,
        kind: MachineKind::Local,
        title: "This computer".into(),
        dot_color: if local_ready { p.success } else { p.warning },
        status_label: if local_ready {
            "Connected"
        } else {
            "Connecting"
        },
        ready: local_ready,
        connecting: local_connecting,
        spaces: local_spaces,
    });

    let mut seen_machines: BTreeMap<String, usize> = BTreeMap::new();
    let mut sandbox_buckets: Vec<MachineGroup<'_>> = Vec::new();
    for m in &props.machines {
        let state = MachineState::parse(&m.state);
        let (color, label, ready, connecting) = machine_status_badge(state, m.why.as_deref(), &p);
        let spaces: Vec<&SpaceProjection> = filtered_spaces
            .iter()
            .copied()
            .filter(|s| s.machine.as_deref() == Some(m.name.as_str()))
            .collect();
        if query.is_empty() || !spaces.is_empty() || m.name.to_ascii_lowercase().contains(&query) {
            let group = MachineGroup {
                machine: Some(m.name.clone()),
                kind: MachineKind::from_machine(m),
                title: m.name.clone(),
                dot_color: color,
                status_label: label,
                ready,
                connecting,
                spaces,
            };
            if m.temporary {
                seen_machines.insert(m.name.clone(), usize::MAX);
                sandbox_buckets.push(group);
            } else {
                seen_machines.insert(m.name.clone(), machine_buckets.len());
                machine_buckets.push(group);
            }
        }
    }
    for space in &filtered_spaces {
        if let Some(name) = &space.machine
            && !seen_machines.contains_key(name)
        {
            let idx = machine_buckets.len();
            seen_machines.insert(name.clone(), idx);
            machine_buckets.push(MachineGroup {
                machine: Some(name.clone()),
                kind: MachineKind::Ssh,
                title: name.clone(),
                dot_color: p.success,
                status_label: "Connected",
                ready: true,
                connecting: false,
                spaces: vec![space],
            });
        }
    }

    let show_machine_groups =
        machine_buckets.len() > 1 || !props.machines.is_empty() || !local_ready;

    let mut spaces_el = div()
        .id("sidebar-spaces-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(2.));

    if show_machine_groups {
        for group in &machine_buckets {
            let key = group.machine.clone().unwrap_or_default();
            let collapsed = props.collapsed_machines.contains(&key) && query.is_empty();
            spaces_el = spaces_el.child(machine_header(group, collapsed, props, sink));
            if collapsed {
                continue;
            }
            if group.spaces.is_empty() {
                spaces_el = spaces_el.child(
                    div()
                        .pl(px(27.))
                        .py(px(2.))
                        .text_size(px(11.))
                        .text_color(p.tertiary)
                        .child(if group.ready {
                            "No workspaces"
                        } else {
                            group.status_label
                        }),
                );
            } else {
                for space in &group.spaces {
                    spaces_el = spaces_el.child(space_row(space, props, sink, cx, true));
                }
            }
        }
        if !sandbox_buckets.is_empty() {
            spaces_el = spaces_el.child(
                div()
                    .px(px(8.))
                    .pt(px(6.))
                    .pb(px(2.))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.tertiary)
                    .child("Temporary sandboxes"),
            );
            for group in &sandbox_buckets {
                let key = group.machine.clone().unwrap_or_default();
                let collapsed = props.collapsed_machines.contains(&key) && query.is_empty();
                spaces_el = spaces_el.child(machine_header(group, collapsed, props, sink));
                if !collapsed {
                    for space in &group.spaces {
                        spaces_el = spaces_el.child(space_row(space, props, sink, cx, true));
                    }
                }
            }
        }
    } else if filtered_spaces.is_empty() {
        spaces_el = spaces_el.child(
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(12.))
                .text_color(p.tertiary)
                .child("No matching spaces"),
        );
    } else {
        for space in filtered_spaces {
            spaces_el = spaces_el.child(space_row(space, props, sink, cx, false));
        }
    }

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let live_agents: Vec<&AgentProjection> = props
        .projection
        .filtered_agents(props.agent_filter)
        .into_iter()
        .filter(|a| a.is_live && !is_plain_untracked_shell(a) && matches_agent_query(&query, a))
        .collect();

    let mut agent_list = div()
        .id("sidebar-agents-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap(px(2.));

    if live_agents.is_empty() {
        agent_list = agent_list.child(
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(12.))
                .text_color(p.tertiary)
                .child("No agents"),
        );
    } else if props.agents_grouped {
        let mut by_space: Vec<(String, Vec<&AgentProjection>)> = Vec::new();
        for agent in &live_agents {
            let ws_name = agent
                .space_name
                .clone()
                .unwrap_or_else(|| "Unassigned".into());
            if let Some((_, rows)) = by_space.iter_mut().find(|(n, _)| n == &ws_name) {
                rows.push(agent);
            } else {
                by_space.push((ws_name, vec![agent]));
            }
        }
        for (ws_name, rows) in by_space {
            agent_list = agent_list.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(22.))
                    .px(px(8.))
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(p.tertiary)
                            .child(ws_name),
                    )
                    .when(rows.len() > 1, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.tertiary.alpha(0.75))
                                .child(rows.len().to_string()),
                        )
                    }),
            );
            for row in rows {
                agent_list = agent_list.child(agent_row(row, true, now_ms, props, sink, cx));
            }
        }
    } else {
        for row in &live_agents {
            agent_list = agent_list.child(agent_row(row, false, now_ms, props, sink, cx));
        }
    }

    let total_finished = props.finished_terminals.len() as u64 + props.hidden_finished;
    if total_finished > 0 {
        let fin_toggle_sink = sink.clone();
        agent_list = agent_list.child(
            div()
                .flex()
                .items_center()
                .h(px(24.))
                .px(px(6.))
                .mt(px(4.))
                .gap(px(4.))
                .child(
                    div()
                        .id("sidebar-finished-toggle")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(p.tertiary)
                        .child(
                            if props.finished_expanded {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            }
                            .svg(p.tertiary)
                            .size(px(11.)),
                        )
                        .child(if props.hidden_finished > 0 {
                            format!("Finished ({total_finished})")
                        } else {
                            format!("Finished ({})", props.finished_terminals.len())
                        })
                        .on_click(move |_, window, cx| {
                            emit(
                                &fin_toggle_sink,
                                UiAction::ToggleFinishedExpanded,
                                window,
                                cx,
                            )
                        }),
                )
                .when(!props.finished_terminals.is_empty(), |d| {
                    let clear_sink = sink.clone();
                    d.child(
                        div()
                            .id("sidebar-finished-clear-all")
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                            .text_size(px(10.5))
                            .text_color(p.tertiary)
                            .child("Clear all")
                            .on_click(move |_, window, cx| {
                                emit(
                                    &clear_sink,
                                    UiAction::RemoveAllFinishedTerminals,
                                    window,
                                    cx,
                                )
                            }),
                    )
                }),
        );
        if props.finished_expanded {
            for row in &props.finished_terminals {
                agent_list = agent_list.child(finished_terminal_row(row, props, sink));
            }
            if props.hidden_finished > 0 {
                agent_list = agent_list.child(
                    div()
                        .px(px(8.))
                        .py(px(2.))
                        .text_size(px(10.5))
                        .text_color(p.tertiary)
                        .child(format!("+{} older hidden", props.hidden_finished)),
                );
            }
        }
    }

    let attention_count = live_agents
        .iter()
        .filter(|a| {
            matches!(
                a.program_state,
                Some(ProgramState::Blocked | ProgramState::Error)
            )
        })
        .count();

    let start_x = Rc::new(Cell::new(0.));
    let drag = SidebarDrag { width, start_x };
    let resize_sink = sink.clone();
    let settings_sink = sink.clone();
    let attention_sink = sink.clone();
    let filter_cycle_sink = sink.clone();
    let grouped_sink = sink.clone();

    let footer = if let Some(update_label) = sidebar_update_pill_label(&props.app_update.status) {
        let update_sink = sink.clone();
        div()
            .flex()
            .items_center()
            .h(px(36.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(4.))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .id("sidebar-update")
                    .role(gpui::Role::Button)
                    .aria_label(update_label.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .bg(gpui::Hsla::from(p.accent.alpha(0.14)))
                    .hover(move |d| d.bg(gpui::Hsla::from(p.accent.alpha(0.22))))
                    .cursor_pointer()
                    .focusable()
                    .child(
                        div()
                            .size(px(6.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(gpui::Hsla::from(p.accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text)
                            .child(update_label),
                    )
                    .on_click(move |_, window, cx| {
                        emit(
                            &update_sink,
                            UiAction::OpenSettings(SettingsSection::About),
                            window,
                            cx,
                        )
                    }),
            )
            .child(icon_button(
                "sidebar-settings-icon",
                Icon::Settings,
                "Settings",
                false,
                UiAction::OpenSettings(SettingsSection::Appearance),
                &props.theme,
                sink,
            ))
            .child(icon_button(
                "sidebar-shortcuts",
                Icon::SquareCode,
                "Keyboard reference",
                false,
                UiAction::ToggleShortcutPanel,
                &props.theme,
                sink,
            ))
            .child(icon_button(
                "sidebar-more",
                Icon::Ellipsis,
                "Sidebar menu",
                props.sidebar_menu_open,
                UiAction::ToggleSidebarMenu,
                &props.theme,
                sink,
            ))
    } else {
        div()
            .flex()
            .items_center()
            .h(px(36.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(4.))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .id("sidebar-settings")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .focusable()
                    .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                    .text_size(px(12.))
                    .text_color(p.secondary)
                    .child(Icon::Settings.svg(p.secondary).size(px(14.)))
                    .child("Settings")
                    .on_click(move |_, window, cx| {
                        emit(
                            &settings_sink,
                            UiAction::OpenSettings(SettingsSection::Appearance),
                            window,
                            cx,
                        )
                    }),
            )
            .child(div().flex_1())
            .child(icon_button(
                "sidebar-shortcuts",
                Icon::SquareCode,
                "Keyboard reference",
                false,
                UiAction::ToggleShortcutPanel,
                &props.theme,
                sink,
            ))
            .child(icon_button(
                "sidebar-more",
                Icon::Ellipsis,
                "Sidebar menu",
                props.sidebar_menu_open,
                UiAction::ToggleSidebarMenu,
                &props.theme,
                sink,
            ))
    };

    let root = div()
        .id("workspace-sidebar")
        .relative()
        .flex()
        .flex_col()
        .w(px(width))
        .h_full()
        .min_h_0()
        .flex_shrink_0()
        .border_r_1()
        .border_color(p.border)
        .text_color(p.text)
        .text_size(px(12.))
        .child(
            // Traffic lights occupy the top-left of the sidebar cleanly on macOS.
            div()
                .id("sidebar-top-bar")
                .flex()
                .items_center()
                .h(px(38.))
                .flex_shrink_0()
                .px(px(10.))
                .window_control_area(WindowControlArea::Drag)
                .child(div().w(px(if cfg!(target_os = "macos") { 60. } else { 0. })))
                .child(div().flex_1())
                .child(icon_button(
                    "sidebar-hide",
                    Icon::PanelLeft,
                    "Hide sidebar",
                    false,
                    UiAction::ToggleSidebar,
                    &props.theme,
                    sink,
                )),
        )
        .child(
            div()
                .px(px(10.))
                .pt(px(2.))
                .pb(px(6.))
                .flex_shrink_0()
                .child(search_pill(props, sink, window, cx)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .px(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .flex_shrink_0()
                        .pl(px(6.))
                        .pr(px(2.))
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.secondary)
                                .child("Spaces"),
                        )
                        .when(!props.projection.spaces.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.tertiary.alpha(0.75))
                                    .child(props.projection.spaces.len().to_string()),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            icon_button(
                                "sidebar-new-space",
                                Icon::Plus,
                                "New workspace",
                                false,
                                UiAction::CreateWorkspaceOnMachine(None),
                                &props.theme,
                                sink,
                            )
                            .size(px(24.)),
                        ),
                )
                .child(spaces_el),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .pt(px(6.))
                .pb(px(6.))
                .px(px(10.))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .flex_shrink_0()
                        .pl(px(6.))
                        .pr(px(2.))
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.secondary)
                                .child("Agents"),
                        )
                        .when(!live_agents.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.tertiary.alpha(0.75))
                                    .child(live_agents.len().to_string()),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            icon_button(
                                "sidebar-spawn-agent",
                                Icon::Plus,
                                "Spawn agent",
                                false,
                                UiAction::OpenDialog(DialogKind::SpawnAgent {
                                    parent: None,
                                    template: None,
                                    machine: None,
                                    cwd: String::new(),
                                }),
                                &props.theme,
                                sink,
                            )
                            .size(px(22.)),
                        )
                        .when(attention_count > 0, |d| {
                            d.child(
                                div()
                                    .id("sidebar-agents-waiting")
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(gpui::Hsla::from(p.warning.alpha(0.14)))
                                    .text_color(p.warning)
                                    .text_size(px(11.))
                                    .cursor_pointer()
                                    .child(format!("{attention_count} waiting"))
                                    .on_click(move |_, window, cx| {
                                        emit(&attention_sink, UiAction::OpenAttention, window, cx)
                                    }),
                            )
                        })
                        .child(
                            div()
                                .id("sidebar-agent-filter-cycle")
                                .px(px(6.))
                                .py(px(2.))
                                .rounded_full()
                                .cursor_pointer()
                                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                                .text_size(px(11.))
                                .text_color(p.tertiary)
                                .child(agent_filter_label(props.agent_filter))
                                .on_click(move |_, window, cx| {
                                    emit(&filter_cycle_sink, UiAction::CycleAgentFilter, window, cx)
                                }),
                        )
                        .child(
                            div()
                                .id("sidebar-agent-sort-toggle")
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .px(px(6.))
                                .py(px(2.))
                                .rounded_full()
                                .cursor_pointer()
                                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                                .text_size(px(11.))
                                .text_color(p.tertiary)
                                .child(if props.agents_grouped {
                                    "Grouped"
                                } else {
                                    "Priority"
                                })
                                .child(Icon::ChevronDown.svg(p.tertiary).size(px(11.)))
                                .on_click(move |_, window, cx| {
                                    emit(&grouped_sink, UiAction::ToggleAgentsGrouped, window, cx)
                                }),
                        ),
                )
                .child(agent_list),
        )
        .child(footer)
        .child(
            div()
                .id("sidebar-resize")
                .absolute()
                .right(px(-4.))
                .top_0()
                .w(px(8.))
                .h_full()
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_drag(drag, |drag, _, window, cx| {
                    drag.start_x.set(window.mouse_position().x.into());
                    cx.new(|_| ResizePreview)
                })
                .on_drag_move::<SidebarDrag>(move |event, window, cx| {
                    let drag = event.drag(cx);
                    let width = clamp_width(
                        drag.width + f32::from(event.event.position.x) - drag.start_x.get(),
                    );
                    emit(&resize_sink, UiAction::SetSidebarWidth(width), window, cx);
                }),
        );

    root.into_any_element()
}

pub fn render_popover(props: &SidebarProps, sink: &UiCommandSink) -> AnyElement {
    if !props.sidebar_menu_open || !props.open {
        return div().into_any_element();
    }
    let p = props.theme.palette;
    let dismiss_sink = sink.clone();
    let menu_items: [(&str, Icon, Vec<UiAction>); 7] = [
        (
            "Settings",
            Icon::Settings,
            vec![UiAction::OpenSettings(SettingsSection::Appearance)],
        ),
        (
            "Check for Updates",
            Icon::Download,
            vec![
                UiAction::OpenSettings(SettingsSection::About),
                UiAction::CheckAppUpdates,
            ],
        ),
        (
            "New Workspace…",
            Icon::FolderPlus,
            vec![UiAction::OpenNewWorkspaceDialog { ssh: false }],
        ),
        (
            "Add SSH Machine…",
            Icon::Server,
            vec![UiAction::OpenNewWorkspaceDialog { ssh: true }],
        ),
        ("Command Palette", Icon::Search, vec![UiAction::OpenPalette]),
        (
            "Reconnect Core",
            Icon::RefreshCw,
            vec![UiAction::ReconnectCore],
        ),
        (
            "Changes & Git Diff",
            Icon::GitBranch,
            vec![UiAction::ToggleChanges],
        ),
    ];
    let mut popover = div()
        .id("sidebar-footer-popover")
        .occlude()
        .absolute()
        .left(px(10.))
        .bottom(px(42.))
        .w(px(210.))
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
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
    for (idx, (label, icon, actions)) in menu_items.into_iter().enumerate() {
        let item_sink = sink.clone();
        popover = popover.child(
            div()
                .id(("sidebar-popover-item", idx))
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
                    emit(&item_sink, UiAction::ToggleSidebarMenu, window, cx);
                    for action in &actions {
                        emit(&item_sink, action.clone(), window, cx);
                    }
                }),
        );
    }

    div()
        .id("sidebar-popover-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            emit(&dismiss_sink, UiAction::ToggleSidebarMenu, window, cx);
        })
        .child(crate::motion::enter_slide_bottom(
            popover,
            "sidebar-footer-popover-enter",
            crate::motion::POPOVER_ENTER,
            -6.0,
        ))
        .into_any_element()
}

fn is_plain_untracked_shell(agent: &AgentProjection) -> bool {
    agent.program_state.is_none()
        && matches!(
            agent.agent_name.trim().to_ascii_lowercase().as_str(),
            "zsh" | "bash" | "sh" | "fish" | "nu" | "dash" | "tcsh" | "ksh"
        )
}

pub(crate) fn sidebar_update_pill_label(status: &AppUpdateStatus) -> Option<String> {
    match status {
        AppUpdateStatus::Available(release) => Some(format!("Update v{}", release.version)),
        AppUpdateStatus::Downloading {
            downloaded,
            total: Some(total),
            ..
        } if *total > 0 => {
            let pct = (downloaded.saturating_mul(100) / *total).min(100);
            Some(format!("Downloading {pct}%"))
        }
        AppUpdateStatus::Downloading { .. } => Some("Downloading…".into()),
        AppUpdateStatus::Installing { .. } => Some("Installing…".into()),
        AppUpdateStatus::ReadyToRestart { .. } => Some("Restart to update".into()),
        AppUpdateStatus::Idle
        | AppUpdateStatus::Checking
        | AppUpdateStatus::UpToDate
        | AppUpdateStatus::Error { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_workspace::projection::AppProjection;
    #[test]
    fn widths_are_bounded_and_nonfinite_values_use_default() {
        assert_eq!(clamp_width(248.), 248.);
        assert_eq!(clamp_width(-10.), 220.);
        assert_eq!(clamp_width(500.), 320.);
        for n in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(clamp_width(n), 248.);
        }
    }
    #[test]
    fn metadata_never_invents_a_branch_or_ports() {
        let mut entry = Entry::default();
        assert_eq!(info_summary(&entry), "");
        entry.info.path = "/repo".into();
        entry.info.ahead = 2;
        entry.info.ports = vec![3000, 8080];
        assert_eq!(info_summary(&entry), "/repo · ↑2 · :3000 +1");
    }
    #[test]
    fn agent_tabs_include_unread_errors_and_active_workspace_only() {
        let agent = |address: &str, space: &str, state, unread| AgentProjection {
            address: address.into(),
            space_id: Some(space.into()),
            space_name: None,
            machine: None,
            title: address.into(),
            agent_name: "codex".into(),
            program_state: Some(state),
            status_kind: None,
            status_msg: String::new(),
            cwd: String::new(),
            is_live: true,
            unread,
            parent: None,
            depth: 0,
            children_count: 0,
            progress: None,
            turn: 0,
            status_ms: None,
            first_message_error: None,
            keep: false,
            labels: BTreeMap::new(),
            template: None,
            records_count: 0,
        };
        let projection = AppProjection {
            active_space_id: Some("a".into()),
            agents: vec![
                agent("1", "a", ProgramState::Working, false),
                agent("2", "b", ProgramState::Error, false),
                agent("3", "a", ProgramState::Done, true),
                agent("4", "b", ProgramState::Idle, false),
            ],
            ..Default::default()
        };
        let ids = |filter| {
            projection
                .filtered_agents(filter)
                .iter()
                .map(|a| a.address.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(AgentFilter::NeedsAttention), ["2", "3"]);
        assert_eq!(ids(AgentFilter::Working), ["1"]);
        assert_eq!(ids(AgentFilter::ThisWorkspace), ["1", "3"]);
        assert_eq!(ids(AgentFilter::All).len(), 4);
    }

    #[test]
    fn plain_untracked_shells_are_filtered_out_of_agents() {
        let mk = |name: &str, state| AgentProjection {
            address: "t1".into(),
            space_id: None,
            space_name: None,
            machine: None,
            title: name.into(),
            agent_name: name.into(),
            program_state: state,
            status_kind: None,
            status_msg: String::new(),
            cwd: String::new(),
            is_live: true,
            unread: false,
            parent: None,
            depth: 0,
            children_count: 0,
            progress: None,
            turn: 0,
            status_ms: None,
            first_message_error: None,
            keep: false,
            labels: BTreeMap::new(),
            template: None,
            records_count: 0,
        };
        assert!(is_plain_untracked_shell(&mk("zsh", None)));
        assert!(!is_plain_untracked_shell(&mk(
            "zsh",
            Some(ProgramState::Working)
        )));
        assert!(!is_plain_untracked_shell(&mk("claude-code", None)));
    }

    #[test]
    fn label_query_filters_agents_by_key_value() {
        let mut a = AgentProjection {
            address: "t1".into(),
            space_id: None,
            space_name: None,
            machine: None,
            title: "reviewer".into(),
            agent_name: "claude".into(),
            program_state: None,
            status_kind: None,
            status_msg: String::new(),
            cwd: String::new(),
            is_live: true,
            unread: false,
            parent: None,
            depth: 0,
            children_count: 0,
            progress: None,
            turn: 0,
            status_ms: None,
            first_message_error: None,
            keep: false,
            labels: BTreeMap::from([("role".into(), "reviewer".into())]),
            template: None,
            records_count: 0,
        };
        assert!(matches_agent_query("role=review", &a));
        assert!(matches_agent_query("role=", &a));
        assert!(!matches_agent_query("role=author", &a));
        assert!(matches_agent_query("claude", &a));
        a.labels.clear();
        assert!(!matches_agent_query("role=reviewer", &a));
    }

    #[test]
    fn machine_kind_maps_transports_to_semantic_icons() {
        assert_eq!(MachineKind::Local.icon(), Icon::Monitor);

        let ssh = MachineInfo::new("10.36.30.35", "connected");
        assert_eq!(MachineKind::from_machine(&ssh), MachineKind::Ssh);
        assert_eq!(MachineKind::from_machine(&ssh).icon(), Icon::Server);

        let mut via = MachineInfo::new("cage", "connected");
        via.via = true;
        assert_eq!(MachineKind::from_machine(&via), MachineKind::Via);
        assert_eq!(MachineKind::from_machine(&via).icon(), Icon::Box);

        let mut temp = MachineInfo::new("sandbox", "connected");
        temp.temporary = true;
        assert_eq!(MachineKind::from_machine(&temp), MachineKind::Via);
        assert_eq!(MachineKind::from_machine(&temp).icon(), Icon::Box);

        let mut net = MachineInfo::new("peer", "connected");
        net.network = true;
        net.via = true;
        assert_eq!(MachineKind::from_machine(&net), MachineKind::Network);
        assert_eq!(MachineKind::from_machine(&net).icon(), Icon::Network);
    }

    #[test]
    fn sidebar_update_pill_label_reflects_actionable_states() {
        let release = crate::state::UpdateReleaseInfo {
            version: "0.2.0".into(),
            tag_name: "rust-v0.2.0".into(),
            notes: None,
            release_url: "https://github.com/Maidang1/hergo/releases/tag/rust-v0.2.0".into(),
            asset_name: None,
            asset_size: None,
            published_date: None,
            can_install: true,
            install_unavailable_reason: None,
        };
        assert_eq!(sidebar_update_pill_label(&AppUpdateStatus::Idle), None);
        assert_eq!(sidebar_update_pill_label(&AppUpdateStatus::Checking), None);
        assert_eq!(sidebar_update_pill_label(&AppUpdateStatus::UpToDate), None);
        assert_eq!(
            sidebar_update_pill_label(&AppUpdateStatus::Error {
                message: "offline".into(),
                release_url: None,
            }),
            None
        );
        assert_eq!(
            sidebar_update_pill_label(&AppUpdateStatus::Available(release.clone())),
            Some("Update v0.2.0".into())
        );
        assert_eq!(
            sidebar_update_pill_label(&AppUpdateStatus::Downloading {
                release: release.clone(),
                downloaded: 50,
                total: Some(100),
            }),
            Some("Downloading 50%".into())
        );
        assert_eq!(
            sidebar_update_pill_label(&AppUpdateStatus::Downloading {
                release: release.clone(),
                downloaded: 50,
                total: None,
            }),
            Some("Downloading…".into())
        );
        assert_eq!(
            sidebar_update_pill_label(&AppUpdateStatus::Installing {
                release: release.clone(),
            }),
            Some("Installing…".into())
        );
        assert_eq!(
            sidebar_update_pill_label(&AppUpdateStatus::ReadyToRestart {
                release,
                restart_path: None,
            }),
            Some("Restart to update".into())
        );
    }
}
