//! Dialog input contract: primary is the name, secondary is cwd/SSH target,
//! third is command/session. For NewWorkspace, toggle selects SSH and
//! selected_option is its machine; in local mode selected_option is a template.
//! A template preconfigured in DialogKind remains available for SSH workspaces.
use crate::{
    settings::{
        Field, button, column, control, heading, modal_focus, modal_navigation, modal_tab, muted,
        row, text_field,
    },
    state::{DialogKind, DialogState, UiAction, UiCommandSink, UiTheme, emit},
};
use gpui::{AnyElement, App, Entity, FocusHandle, SharedString, Window, div, prelude::*, px};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Inputs {
    primary: String,
    secondary: String,
    third: String,
    toggle: bool,
    option: Option<String>,
}
impl Inputs {
    fn from_state(state: &DialogState) -> Self {
        Self {
            primary: state.input.clone(),
            secondary: state.secondary_input.clone(),
            third: state.third_input.clone(),
            toggle: state.toggle,
            option: state.selected_option.clone(),
        }
    }
    fn action(&self) -> UiAction {
        UiAction::UpdateDialogInput {
            primary: self.primary.clone(),
            secondary: self.secondary.clone(),
            third: self.third.clone(),
            toggle: self.toggle,
            selected_option: self.option.clone(),
        }
    }
}
fn initial_inputs(state: &DialogState) -> Inputs {
    let mut inputs = Inputs::from_state(state);
    match &state.kind {
        Some(DialogKind::NewWorkspace {
            name,
            cwd,
            machine,
            template,
            command,
        }) => {
            if inputs.primary.is_empty() {
                inputs.primary.clone_from(name);
            }
            if inputs.secondary.is_empty() {
                inputs.secondary.clone_from(cwd);
            }
            if inputs.third.is_empty() {
                inputs.third.clone_from(command);
            }
            inputs.toggle |= machine.is_some();
            if inputs.option.is_none() {
                inputs
                    .option
                    .clone_from(if inputs.toggle { machine } else { template });
            }
        }
        Some(DialogKind::RenameWorkspace { current_name, .. }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current_name);
        }
        Some(DialogKind::RenameTab { current_name, .. }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current_name);
        }
        Some(DialogKind::RenamePane { current_title, .. }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current_title);
        }
        Some(DialogKind::SaveLayoutTemplate { suggested_name }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(suggested_name);
        }
        Some(DialogKind::SetNetworkRelay { current }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current);
        }
        Some(DialogKind::DeviceAccess {
            inbound,
            outbound,
            admin,
            ..
        }) => {
            if inputs.primary.is_empty() {
                inputs.primary.clone_from(inbound);
            }
            if inputs.secondary.is_empty() {
                inputs.secondary.clone_from(outbound);
            }
            inputs.toggle |= *admin;
        }
        _ => {}
    }
    inputs
}
fn validation(kind: &DialogKind, inputs: &Inputs) -> Option<&'static str> {
    if [&inputs.primary, &inputs.secondary, &inputs.third]
        .into_iter()
        .any(|v| v.contains(['\0', '\n', '\r']))
        || inputs
            .option
            .as_ref()
            .is_some_and(|v| v.contains(['\0', '\n', '\r']))
    {
        return Some("Use a single line without control characters.");
    }
    match kind {
        DialogKind::NewWorkspace { .. }
            if inputs.toggle && inputs.option.as_deref().is_none_or(|v| v.trim().is_empty()) =>
        {
            Some("Enter an SSH machine name.")
        }
        DialogKind::RenameWorkspace { .. }
        | DialogKind::RenameTab { .. }
        | DialogKind::SaveLayoutTemplate { .. }
        | DialogKind::CreateNetworkInvite
            if inputs.primary.trim().is_empty() =>
        {
            Some("Enter a name.")
        }
        DialogKind::AddMachine
            if inputs.primary.trim().is_empty() || inputs.secondary.trim().is_empty() =>
        {
            Some("Enter a machine name and connection target.")
        }
        DialogKind::AddMachine
            if inputs
                .primary
                .chars()
                .any(|c| c.is_whitespace() || c == '/') =>
        {
            Some("Machine names cannot contain spaces or slashes.")
        }
        DialogKind::SetNetworkRelay { .. }
            if inputs.primary.trim().is_empty()
                || !(inputs.primary.trim().starts_with("https://")
                    || inputs.primary.trim().starts_with("http://")) =>
        {
            Some("Enter an http:// or https:// relay URL.")
        }
        DialogKind::DeviceAccess { .. }
            if inputs.primary.trim().is_empty() || inputs.secondary.trim().is_empty() =>
        {
            Some("Enter both inbound and outbound access scopes.")
        }
        _ => None,
    }
}
fn title(kind: &DialogKind) -> (&'static str, &'static str) {
    match kind {
        DialogKind::NewWorkspace { .. } => ("New workspace", "Create workspace"),
        DialogKind::RenameWorkspace { .. } => ("Rename workspace", "Rename"),
        DialogKind::RenameTab { .. } => ("Rename tab", "Rename"),
        DialogKind::RenamePane { .. } => ("Rename pane", "Rename"),
        DialogKind::SaveLayoutTemplate { .. } => ("Save layout template", "Save template"),
        DialogKind::ConfirmClosePane { .. } => ("Close pane?", "Close pane"),
        DialogKind::ConfirmCloseWorkspace { .. } => ("Close workspace?", "Close workspace"),
        DialogKind::AddMachine => ("Add machine", "Add machine"),
        DialogKind::CreateNetworkInvite => ("Create network invite", "Create invite"),
        DialogKind::HostedLogin => ("Join with hosted login", "Start login"),
        DialogKind::SetNetworkRelay { .. } => ("Set self-hosted relay", "Set relay"),
        DialogKind::DeviceAccess { .. } => ("Device access", "Update access"),
    }
}

struct Form {
    inputs: Inputs,
    external: Inputs,
    kind: DialogKind,
    busy: bool,
    focus: FocusHandle,
}
#[derive(Clone, Copy)]
enum Slot {
    Primary,
    Secondary,
    Third,
    Option,
}

fn submit(form: &Entity<Form>, sink: &UiCommandSink, window: &mut Window, cx: &mut App) {
    let state = form.read(cx);
    if state.busy || validation(&state.kind, &state.inputs).is_some() {
        return;
    }
    let action = state.inputs.action();
    emit(sink, action, window, cx);
    emit(sink, UiAction::SubmitDialog, window, cx);
}

fn field(
    form: &Entity<Form>,
    slot: Slot,
    label: &str,
    placeholder: &str,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = form.read(cx);
    let value = match slot {
        Slot::Primary => &state.inputs.primary,
        Slot::Secondary => &state.inputs.secondary,
        Slot::Third => &state.inputs.third,
        Slot::Option => state.inputs.option.as_deref().unwrap_or(""),
    }
    .to_owned();
    let disabled = state.busy;
    let target = form.clone();
    let sender = sink.clone();
    let submit_form = form.clone();
    let submit_sink = sink.clone();
    let id = format!(
        "dialog-field-{}",
        match slot {
            Slot::Primary => "primary",
            Slot::Secondary => "secondary",
            Slot::Third => "third",
            Slot::Option => "option",
        }
    );
    let scope = gpui::SharedString::from(format!("dialog-inputs-{:?}", form.read(cx).kind));
    window.with_id(scope, |window| {
        text_field(
            Field {
                id,
                label,
                value: &value,
                placeholder,
                disabled,
                autofocus: matches!(slot, Slot::Primary),
            },
            window,
            cx,
            move |value, window, cx| {
                let action = target.update(cx, |form, cx| {
                    match slot {
                        Slot::Primary => form.inputs.primary = value,
                        Slot::Secondary => form.inputs.secondary = value,
                        Slot::Third => form.inputs.third = value,
                        Slot::Option => form.inputs.option = (!value.is_empty()).then_some(value),
                    }
                    cx.notify();
                    form.inputs.action()
                });
                emit(&sender, action, window, cx);
            },
            Some(Rc::new(move |_, window, cx| {
                submit(&submit_form, &submit_sink, window, cx)
            })),
        )
    })
}

pub fn render(
    state: &DialogState,
    theme: &UiTheme,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(kind) = &state.kind else {
        return div().into_any_element();
    };
    // Kind payload is stable for the lifetime of a dialog, including validation errors.
    let key = SharedString::from(format!("dialog-form-{kind:?}"));
    let focus = modal_focus(
        SharedString::from(format!("dialog-focus-{kind:?}")),
        window,
        cx,
    );
    let form = window.use_keyed_state(key, cx, |_, _| Form {
        inputs: initial_inputs(state),
        external: Inputs::from_state(state),
        kind: kind.clone(),
        busy: state.busy,
        focus,
    });
    form.update(cx, |form, _| {
        let external = Inputs::from_state(state);
        if form.external != external {
            form.inputs = external.clone();
            form.external = external;
        }
        form.busy = state.busy;
    });
    let inputs = form.read(cx).inputs.clone();
    let focus = form.read(cx).focus.clone();
    let (title, action_label) = title(kind);
    let mut body = column().id("dialog-body").min_h_0().overflow_y_scroll();
    match kind {
        DialogKind::NewWorkspace { template, .. } => {
            body = body.child(muted(
                theme,
                "Create a local or SSH workspace. Leave the command empty for the default shell.",
            ));
            let local_form = form.clone();
            let local_sink = sink.clone();
            let ssh_form = form.clone();
            let ssh_sink = sink.clone();
            body = body.child(
                row()
                    .child(
                        control(
                            "dialog-local",
                            "Local",
                            theme,
                            !state.busy,
                            move |window, cx| set_mode(&local_form, false, &local_sink, window, cx),
                        )
                        .when(!inputs.toggle, |el| el.bg(theme.palette.selected.to_rgba())),
                    )
                    .child(
                        control(
                            "dialog-ssh",
                            "SSH",
                            theme,
                            !state.busy,
                            move |window, cx| set_mode(&ssh_form, true, &ssh_sink, window, cx),
                        )
                        .when(inputs.toggle, |el| el.bg(theme.palette.selected.to_rgba())),
                    ),
            );
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Workspace name",
                    "Optional",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Working directory",
                    "Default directory",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Option,
                    if inputs.toggle {
                        "SSH machine"
                    } else {
                        "hc template"
                    },
                    if inputs.toggle {
                        "Saved machine name"
                    } else {
                        "Optional template name"
                    },
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Command",
                    "Default shell or template command",
                    sink,
                    window,
                    cx,
                ));
            if inputs.toggle
                && let Some(template) = template
            {
                body = body.child(muted(theme, format!("Template: {template}")));
            }
        }
        DialogKind::RenameWorkspace { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Workspace name",
                "Workspace name",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::RenameTab { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Tab name",
                "Tab name",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::RenamePane { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Pane title",
                "Empty restores automatic title",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::SaveLayoutTemplate { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Template name",
                "My layout",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::ConfirmClosePane { agent, .. } => {
            body = body.child(muted(
                theme,
                if agent.is_empty() {
                    "The pane will close and its running program will stop.".into()
                } else {
                    format!("{agent} will stop when this pane closes.")
                },
            ))
        }
        DialogKind::ConfirmCloseWorkspace {
            name, live_count, ..
        } => {
            body = body.child(muted(
                theme,
                format!("Close “{name}” and stop {live_count} running terminal(s)?"),
            ))
        }
        DialogKind::AddMachine => {
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Machine name",
                    "build-server",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    if inputs.toggle {
                        "Connection command (--via)"
                    } else {
                        "SSH target"
                    },
                    if inputs.toggle {
                        "Command that runs a shell remotely"
                    } else {
                        "user@host or SSH config host"
                    },
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Remote session",
                    "Default session",
                    sink,
                    window,
                    cx,
                ));
            body = body.child(toggle(
                &form,
                "Use a --via command",
                theme,
                sink,
                state.busy,
                inputs.toggle,
            ));
        }
        DialogKind::CreateNetworkInvite => {
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Invite name",
                    "Device name",
                    sink,
                    window,
                    cx,
                ))
                .child(toggle(
                    &form,
                    "Temporary device access",
                    theme,
                    sink,
                    state.busy,
                    inputs.toggle,
                ));
        }
        DialogKind::HostedLogin => {
            body = body
                .child(muted(
                    theme,
                    "Approve this device in your browser. Leave the name empty to use the default.",
                ))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Device name (optional)",
                    "This Mac",
                    sink,
                    window,
                    cx,
                ));
        }
        DialogKind::SetNetworkRelay { .. } => {
            body = body.child(muted(
                theme,
                "Replaces this network's self-hosted relay endpoint.",
            ));
            body = body.child(field(
                &form,
                Slot::Primary,
                "Relay URL",
                "https://relay.example",
                sink,
                window,
                cx,
            ));
        }
        DialogKind::DeviceAccess { name, .. } => {
            body = body
                .child(muted(theme, format!("Update access rules for “{name}”.")))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Inbound scope",
                    "everyone, nobody, or names/keys",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Outbound scope",
                    "everyone, off, or names/keys",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Extend expiry (optional)",
                    "e.g. 2h or 7d",
                    sink,
                    window,
                    cx,
                ))
                .child(toggle(
                    &form,
                    "Network admin",
                    theme,
                    sink,
                    state.busy,
                    inputs.toggle,
                ));
        }
    }
    if let Some(info) = state.info.as_deref() {
        body = body.child(muted(theme, info.to_owned()));
    }
    if let Some(error) = state.error.as_deref().or_else(|| validation(kind, &inputs)) {
        body = body.child(muted(theme, error.to_owned()).text_color(theme.palette.danger));
    }
    if state.busy {
        body = body.child(muted(theme, "Working…"));
    }
    let valid = !state.busy && validation(kind, &inputs).is_none();
    let submit_form = form.clone();
    let submit_sink = sink.clone();
    let keys_form = form.clone();
    let keys_sink = sink.clone();
    let backdrop_sink = sink.clone();
    let action_form = form.clone();
    let action_sink = sink.clone();
    let busy = state.busy;
    div()
        .id("dialog-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(gpui::rgba(0x00000080))
        .occlude()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if !busy {
                emit(&backdrop_sink, UiAction::CloseDialog, window, cx);
            }
        })
        .child(
            column()
                .id("dialog-modal")
                .role(gpui::Role::Dialog)
                .aria_label(title)
                .track_focus(&focus)
                .tab_group()
                .map(|el| {
                    modal_navigation(el, &focus, move |window, cx| {
                        if !action_form.read(cx).busy {
                            emit(&action_sink, UiAction::CloseDialog, window, cx);
                        }
                    })
                })
                .w(px(520.))
                .max_w_full()
                .max_h_full()
                .p_5()
                .bg(theme.palette.elevated.to_rgba())
                .text_color(theme.palette.text)
                .text_size(px(13.))
                .rounded(px(theme.shape.dialog))
                .border_1()
                .border_color(theme.palette.border)
                .on_click(|_, _, cx| cx.stop_propagation())
                .capture_key_down(
                    move |event, window, cx| match event.keystroke.key.as_str() {
                        "escape" => {
                            cx.stop_propagation();
                            if !keys_form.read(cx).busy {
                                emit(&keys_sink, UiAction::CloseDialog, window, cx);
                            }
                        }
                        "tab" => {
                            cx.stop_propagation();
                            let focus = keys_form.read(cx).focus.clone();
                            modal_tab(&focus, event.keystroke.modifiers.shift, window, cx);
                        }
                        _ => {}
                    },
                )
                // Inputs handle Enter through InputEvent after IME composition commits.
                // Stop its propagated action before it reaches the raw handler
                // below and submits the form a second time.
                .on_action(|_: &gpui_component::input::Enter, _, cx| cx.stop_propagation())
                .on_key_down({
                    let form = form.clone();
                    let sink = sink.clone();
                    move |event, window, cx| {
                        if event.keystroke.key == "enter" {
                            cx.stop_propagation();
                            submit(&form, &sink, window, cx);
                        }
                    }
                })
                .child(heading(title))
                .child(body)
                .child(
                    row()
                        .justify_end()
                        .child(button(
                            "dialog-cancel",
                            "Cancel · Esc",
                            theme,
                            sink,
                            UiAction::CloseDialog,
                            !state.busy,
                        ))
                        .child(control(
                            "dialog-submit",
                            action_label,
                            theme,
                            valid,
                            move |window, cx| submit(&submit_form, &submit_sink, window, cx),
                        )),
                ),
        )
        .into_any_element()
}

fn set_mode(
    form: &Entity<Form>,
    ssh: bool,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) {
    let action = form.update(cx, |form, cx| {
        if form.busy {
            return None;
        }
        if form.inputs.toggle != ssh {
            form.inputs.toggle = ssh;
            form.inputs.option = None;
        }
        cx.notify();
        Some(form.inputs.action())
    });
    if let Some(action) = action {
        emit(sink, action, window, cx);
    }
}
fn toggle(
    form: &Entity<Form>,
    label: &str,
    theme: &UiTheme,
    sink: &UiCommandSink,
    busy: bool,
    checked: bool,
) -> AnyElement {
    let form = form.clone();
    let sender = sink.clone();
    control(
        format!("dialog-toggle-{label}"),
        format!("{label}: {}", if checked { "On" } else { "Off" }),
        theme,
        !busy,
        move |window, cx| {
            let action = form.update(cx, |form, cx| {
                if form.busy {
                    return None;
                }
                form.inputs.toggle = !form.inputs.toggle;
                cx.notify();
                Some(form.inputs.action())
            });
            if let Some(action) = action {
                emit(&sender, action, window, cx);
            }
        },
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_action_preserves_all_fields_and_explicit_clears() {
        let inputs = Inputs {
            primary: "Build".into(),
            secondary: "/work".into(),
            third: "make test".into(),
            toggle: true,
            option: Some("remote".into()),
        };
        let UiAction::UpdateDialogInput {
            primary,
            secondary,
            third,
            toggle,
            selected_option,
        } = inputs.action()
        else {
            panic!("dialog edits must use UpdateDialogInput");
        };
        assert_eq!(
            (primary, secondary, third, toggle, selected_option),
            (
                "Build".into(),
                "/work".into(),
                "make test".into(),
                true,
                Some("remote".into())
            )
        );
        let cleared = Inputs::from_state(&DialogState::default());
        assert_eq!(cleared.option, None);
        assert!(!cleared.toggle);
        assert!(cleared.primary.is_empty());
    }

    #[test]
    fn all_dialog_kinds_have_actions_and_confirmation_needs_no_name() {
        let kinds = [
            DialogKind::NewWorkspace {
                name: String::new(),
                cwd: String::new(),
                machine: None,
                template: None,
                command: String::new(),
            },
            DialogKind::RenameWorkspace {
                space_id: "s1".into(),
                current_name: "Work".into(),
            },
            DialogKind::RenamePane {
                pane_id: "t1".into(),
                current_title: "Shell".into(),
            },
            DialogKind::SaveLayoutTemplate {
                suggested_name: "Layout".into(),
            },
            DialogKind::ConfirmClosePane {
                pane_id: "t1".into(),
                agent: "Agent".into(),
            },
            DialogKind::ConfirmCloseWorkspace {
                space_id: "s1".into(),
                name: "Work".into(),
                live_count: 2,
            },
            DialogKind::AddMachine,
            DialogKind::CreateNetworkInvite,
            DialogKind::HostedLogin,
            DialogKind::SetNetworkRelay {
                current: String::new(),
            },
            DialogKind::DeviceAccess {
                machine: "abc".into(),
                name: "Laptop".into(),
                inbound: "everyone".into(),
                outbound: "everyone".into(),
                admin: false,
            },
        ];
        for kind in &kinds {
            let (heading, action) = title(kind);
            assert!(!heading.is_empty() && !action.is_empty());
        }
        let mut inputs = Inputs::from_state(&DialogState::default());
        assert!(validation(&kinds[4], &inputs).is_none());
        assert!(validation(&kinds[5], &inputs).is_none());
        inputs.toggle = true;
        assert!(validation(&kinds[0], &inputs).is_some());
        inputs.option = Some("remote".into());
        assert!(validation(&kinds[0], &inputs).is_none());
    }

    #[test]
    fn seeds_payload_without_overwriting_explicit_inputs() {
        let state = DialogState {
            kind: Some(DialogKind::NewWorkspace {
                name: "Build".into(),
                cwd: "/src".into(),
                machine: Some("remote".into()),
                template: Some("agent".into()),
                command: "make".into(),
            }),
            input: "Custom".into(),
            ..Default::default()
        };
        let inputs = initial_inputs(&state);
        assert_eq!(inputs.primary, "Custom");
        assert_eq!(inputs.secondary, "/src");
        assert!(inputs.toggle);
        assert_eq!(inputs.option.as_deref(), Some("remote"));
    }
    #[test]
    fn validation_distinguishes_automatic_titles_and_required_names() {
        let inputs = initial_inputs(&DialogState::default());
        assert!(
            validation(
                &DialogKind::RenamePane {
                    pane_id: "t1".into(),
                    current_title: "x".into()
                },
                &inputs
            )
            .is_none()
        );
        assert!(validation(&DialogKind::CreateNetworkInvite, &inputs).is_some());
        assert!(validation(&DialogKind::AddMachine, &inputs).is_some());
        let mut invalid = inputs;
        invalid.primary = "bad\nname".into();
        assert!(
            validation(
                &DialogKind::SaveLayoutTemplate {
                    suggested_name: String::new()
                },
                &invalid
            )
            .is_some()
        );
    }
}
