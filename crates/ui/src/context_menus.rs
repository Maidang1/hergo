//! Targeted menus share the same typed commands as pane and workspace controls.
use crate::state::{ContextMenuKind, DialogKind, UiAction, UiCommandSink, UiTheme, emit};
use gpui::{AnyElement, App, FocusHandle, ScrollHandle, SharedString, Window, div, prelude::*, px};
use herdr_design::{Icon, MENU_PADDING};
use herdr_workspace::geometry::SplitDirection;

#[derive(Clone)]
struct MenuItem {
    label: &'static str,
    icon: Icon,
    actions: Vec<UiAction>,
    destructive: bool,
}

struct MenuState {
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    selected: usize,
    scroll: ScrollHandle,
}

fn dismiss_menu(
    sink: &UiCommandSink,
    previous_focus: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(focus) = previous_focus {
        focus.focus(window, cx);
    }
    emit(sink, UiAction::CloseContextMenu, window, cx);
}

fn menu_items(menu: &ContextMenuKind) -> Vec<MenuItem> {
    let mut items = Vec::new();
    let mut add = |label, icon, actions, destructive| {
        items.push(MenuItem {
            label,
            icon,
            actions,
            destructive,
        })
    };
    match menu {
        ContextMenuKind::Pane {
            pane_id,
            is_zoomed,
            is_live,
            ..
        } => {
            let id = pane_id.clone();
            add(
                "Focus pane",
                Icon::Terminal,
                vec![UiAction::FocusPane(id.clone())],
                false,
            );
            add(
                if *is_zoomed {
                    "Restore panes"
                } else {
                    "Zoom pane"
                },
                Icon::Maximize,
                vec![UiAction::ToggleZoom(Some(id.clone()))],
                false,
            );
            add(
                "Split right",
                Icon::Columns2,
                vec![UiAction::SplitPane {
                    pane_id: id.clone(),
                    direction: SplitDirection::Right,
                }],
                false,
            );
            add(
                "Split down",
                Icon::PanelBottom,
                vec![UiAction::SplitPane {
                    pane_id: id.clone(),
                    direction: SplitDirection::Down,
                }],
                false,
            );
            add(
                "Find…",
                Icon::Search,
                vec![UiAction::OpenFind(Some(id.clone()))],
                false,
            );
            add(
                "Copy mode",
                Icon::Copy,
                vec![UiAction::EnterCopyMode(Some(id.clone()))],
                false,
            );
            add(
                "Send message / keys…",
                Icon::Send,
                vec![UiAction::OpenDialog(DialogKind::SendToTerminal {
                    address: id.clone(),
                    is_blocked: false,
                    default_keys: false,
                })],
                false,
            );
            add(
                "Watch output / stop…",
                Icon::Bell,
                vec![UiAction::OpenDialog(DialogKind::WatchTerminal {
                    address: id.clone(),
                })],
                false,
            );
            add(
                "Spawn child agent…",
                Icon::Bot,
                vec![UiAction::OpenDialog(DialogKind::SpawnAgent {
                    parent: Some(id.clone()),
                    template: None,
                    machine: None,
                    cwd: String::new(),
                })],
                false,
            );
            add(
                "Toggle observer mode",
                Icon::Monitor,
                vec![UiAction::ToggleObservePane(id.clone())],
                false,
            );
            add(
                "View output…",
                Icon::File,
                vec![UiAction::ReadTerminalOutput {
                    address: id.clone(),
                    lines: 2000,
                }],
                false,
            );
            add(
                "Rename pane…",
                Icon::Pencil,
                vec![UiAction::OpenDialog(DialogKind::RenamePane {
                    pane_id: id.clone(),
                    current_title: String::new(),
                })],
                false,
            );
            add(
                "Details",
                Icon::PanelRight,
                vec![UiAction::FocusPane(id.clone()), UiAction::ToggleDetails],
                false,
            );
            add(
                "Clear terminal",
                Icon::RotateCw,
                vec![UiAction::ClearPane(id.clone())],
                false,
            );
            if !is_live {
                add(
                    "Restart terminal",
                    Icon::Power,
                    vec![UiAction::RestartPane(id.clone())],
                    false,
                );
            }
            add("Close pane", Icon::X, vec![UiAction::ClosePane(id)], true);
        }
        ContextMenuKind::Space { space_id, name, .. } => {
            let id = space_id.clone();
            add(
                "Open workspace",
                Icon::Folder,
                vec![UiAction::SelectSpace(id.clone())],
                false,
            );
            add(
                "New terminal",
                Icon::Plus,
                vec![
                    UiAction::SelectSpace(id.clone()),
                    UiAction::NewTerminalInSpace {
                        command: None,
                        template: None,
                    },
                ],
                false,
            );
            add(
                "Rename workspace…",
                Icon::Pencil,
                vec![UiAction::OpenDialog(DialogKind::RenameWorkspace {
                    space_id: id.clone(),
                    current_name: name.clone(),
                })],
                false,
            );
            add(
                "Move up",
                Icon::ChevronUp,
                vec![UiAction::MoveWorkspace {
                    space_id: id.clone(),
                    delta: -1,
                }],
                false,
            );
            add(
                "Move down",
                Icon::ChevronDown,
                vec![UiAction::MoveWorkspace {
                    space_id: id.clone(),
                    delta: 1,
                }],
                false,
            );
            add(
                "Show changes",
                Icon::GitBranch,
                vec![UiAction::SelectSpace(id.clone()), UiAction::ToggleChanges],
                false,
            );
            add(
                "Close workspace",
                Icon::X,
                vec![UiAction::DeleteWorkspace(id)],
                true,
            );
        }
    }
    items
}

fn fit_axis(position: f32, extent: f32, viewport: f32) -> f32 {
    let viewport = if viewport.is_finite() {
        viewport.max(0.)
    } else {
        0.
    };
    let max = (viewport - extent - MENU_PADDING).max(0.);
    if !position.is_finite() {
        return MENU_PADDING.min(max);
    }
    position.clamp(MENU_PADDING.min(max), max)
}

pub fn render(
    menu: Option<&ContextMenuKind>,
    theme: &UiTheme,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(menu) = menu else {
        return div().into_any_element();
    };
    let p = theme.palette;
    let (x, y, key) = match menu {
        ContextMenuKind::Pane { x, y, pane_id, .. } => (*x, *y, format!("pane-{pane_id}")),
        ContextMenuKind::Space { x, y, space_id, .. } => (*x, *y, format!("space-{space_id}")),
    };
    let state = window.use_keyed_state(format!("context-menu-state-{key}"), cx, |window, cx| {
        let previous_focus = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        MenuState {
            focus,
            previous_focus,
            selected: 0,
            scroll: ScrollHandle::new(),
        }
    });
    let items = menu_items(menu);
    let selected = state.read(cx).selected.min(items.len().saturating_sub(1));
    let previous_focus = state.read(cx).previous_focus.clone();
    let viewport = window.viewport_size();
    let width = 224_f32.min(f32::from(viewport.width));
    let height = items.len() as f32 * 30. + MENU_PADDING * 2. + 2.;
    let dismiss = sink.clone();
    let keys_sink = sink.clone();
    let keys_state = state.clone();
    let keys_items = items.clone();
    let mut panel = div()
        .id("context-menu")
        .role(gpui::Role::Menu)
        .absolute()
        .left(px(fit_axis(x, width, viewport.width.into())))
        .top(px(fit_axis(y, height, viewport.height.into())))
        .w(px(width))
        .max_h(viewport.height)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .p(px(MENU_PADDING))
        .rounded(px(theme.shape.popover))
        .bg(gpui::Hsla::from(p.elevated))
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .text_size(px(12.))
        .text_color(p.text)
        .track_focus(&state.read(cx).focus)
        .track_scroll(&state.read(cx).scroll)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .capture_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "up" | "down" | "home" | "end" | "enter" | "escape") {
                return;
            }
            let (actions, focus) = keys_state.update(cx, |state, cx| {
                let len = keys_items.len();
                state.selected = state.selected.min(len - 1);
                match key {
                    "up" => state.selected = (state.selected + len - 1) % len,
                    "down" => state.selected = (state.selected + 1) % len,
                    "home" => state.selected = 0,
                    "end" => state.selected = len - 1,
                    _ => {}
                }
                state.scroll.scroll_to_item(state.selected);
                cx.notify();
                (
                    (key == "enter").then(|| keys_items[state.selected].actions.clone()),
                    state.previous_focus.clone(),
                )
            });
            if key == "escape" || actions.is_some() {
                dismiss_menu(&keys_sink, focus.as_ref(), window, cx);
            }
            if let Some(actions) = actions {
                for action in actions {
                    emit(&keys_sink, action, window, cx);
                }
            }
            cx.stop_propagation();
            window.prevent_default();
        });
    for (index, item) in items.into_iter().enumerate() {
        let sink = sink.clone();
        let hover = state.clone();
        let previous_focus = previous_focus.clone();
        let color = if item.destructive { p.danger } else { p.text };
        panel = panel.child(
            div()
                .id(("context-menu-item", index))
                .role(gpui::Role::MenuItem)
                .aria_label(item.label)
                .when(index == selected, |d| d.aria_active_descendant())
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .flex_shrink_0()
                .px(px(8.))
                .rounded(px(theme.shape.menu_item))
                .cursor_pointer()
                .focusable()
                .text_color(color)
                .when(index == selected, |d| d.bg(gpui::Hsla::from(p.selected)))
                .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
                .focus_visible(move |d| d.bg(gpui::Hsla::from(p.selected)))
                .on_hover(move |hovered, _, cx| {
                    if *hovered {
                        hover.update(cx, |state, cx| {
                            state.selected = index;
                            cx.notify();
                        });
                    }
                })
                .child(item.icon.svg(color).size(px(14.)))
                .child(item.label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    dismiss_menu(&sink, previous_focus.as_ref(), window, cx);
                    for action in &item.actions {
                        emit(&sink, action.clone(), window, cx);
                    }
                }),
        );
    }
    div()
        .id("context-menu-overlay")
        .occlude()
        .absolute()
        .inset_0()
        .size_full()
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            dismiss_menu(&dismiss, previous_focus.as_ref(), window, cx);
        })
        .child(crate::motion::enter_slide_y(
            panel,
            SharedString::from(format!("context-menu-enter-{key}")),
            crate::motion::POPOVER_ENTER,
            -4.0,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menus_fit_edges_and_small_or_invalid_viewports() {
        assert_eq!(fit_axis(790., 224., 800.), 572.);
        assert_eq!(fit_axis(-100., 224., 800.), 4.);
        assert_eq!(fit_axis(f32::NAN, 224., 800.), 4.);
        assert_eq!(fit_axis(20., 224., 100.), 0.);
        assert_eq!(fit_axis(20., 224., f32::NAN), 0.);
    }
    #[test]
    fn new_terminal_selects_the_context_target_before_execution() {
        let items = menu_items(&ContextMenuKind::Space {
            space_id: "remote-space".into(),
            name: "Remote".into(),
            x: 0.,
            y: 0.,
        });
        let actions = &items
            .iter()
            .find(|i| i.label == "New terminal")
            .unwrap()
            .actions;
        assert!(matches!(&actions[0], UiAction::SelectSpace(id) if id == "remote-space"));
        assert!(matches!(actions[1], UiAction::NewTerminalInSpace { .. }));
    }
    #[test]
    fn restart_only_appears_for_exited_panes() {
        let menu = |is_live| ContextMenuKind::Pane {
            pane_id: "t1".into(),
            is_zoomed: false,
            is_live,
            x: 0.,
            y: 0.,
        };
        assert!(
            !menu_items(&menu(true))
                .iter()
                .any(|i| i.label == "Restart terminal")
        );
        assert!(
            menu_items(&menu(false))
                .iter()
                .any(|i| i.label == "Restart terminal")
        );
    }
    #[test]
    fn pane_menu_exposes_core_agent_and_observer_actions() {
        let items = menu_items(&ContextMenuKind::Pane {
            pane_id: "t7".into(),
            is_zoomed: false,
            is_live: true,
            x: 0.,
            y: 0.,
        });
        assert!(items.iter().any(|i| matches!(
            i.actions.as_slice(),
            [UiAction::OpenDialog(DialogKind::SendToTerminal { address, .. })] if address == "t7"
        )));
        assert!(items.iter().any(|i| matches!(
            i.actions.as_slice(),
            [UiAction::OpenDialog(DialogKind::WatchTerminal { address })] if address == "t7"
        )));
        assert!(items.iter().any(|i| matches!(
            i.actions.as_slice(),
            [UiAction::OpenDialog(DialogKind::SpawnAgent { parent: Some(parent), .. })] if parent == "t7"
        )));
        assert!(items.iter().any(|i| matches!(
            i.actions.as_slice(),
            [UiAction::ToggleObservePane(address)] if address == "t7"
        )));
        assert!(items.iter().any(|i| matches!(
            i.actions.as_slice(),
            [UiAction::ReadTerminalOutput { address, .. }] if address == "t7"
        )));
    }
}
